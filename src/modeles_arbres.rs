//! Modèles d'arbres (B-04, E-01) : `modeles/arbres.p24a` de la publication
//! d'assets, produit par `blender/arbres.py` (beta1-assets), et leurs textures
//! `modeles/arbres.p24t`. Logique pure, testée en natif.
//!
//! Les arbres sont modélisés par le projet (format v3 ; le v2 n'a pas de couches d'hiver) : branches en tubes
//! lisses, feuillage en cartes découpées dont les normales sont celles d'une
//! enveloppe arrondie (la houppe s'éclaire comme un volume), textures peintes.
//! Chaque modèle a une hauteur de 1, le pied à l'origine, +Z en haut, et trois
//! niveaux de détail (près, moyen, loin) ; chaque sommet porte sa normale, son
//! uv et sa couche de texture (écorce opaque ou feuillage découpé). Chaque
//! essence a sa version brûlée (même squelette, sans feuillage), désignée par
//! son rang. Le feuillage d'une essence à feuilles caduques désigne ses couches d'hiver, rameaux nus et houppe nue
//! ([`crate::saisons`]). Le client met chaque arbre à l'échelle ; pour une essence, il tire
//! un modèle parmi ceux du fichier, comme un tirage dans un pool, pondéré selon
//! la région forestière du département ([`Region`] : pins des Landes, sapins et
//! épicéas des montagnes, oliviers du Midi, arbres tropicaux de l'outre-mer…).

use beta1_common::catalogue::Essence;

/// Chemin du fichier des modèles dans la publication d'assets.
pub const CHEMIN: &str = "modeles/arbres.p24a";
/// Chemin des textures (tableau P24T, une couche par écorce ou feuillage).
pub const CHEMIN_TEXTURES: &str = "modeles/arbres.p24t";
/// Niveaux de détail par modèle.
pub const NIVEAUX: usize = 3;
/// Versions du format lues.
const VERSIONS: [u32; 2] = [2, 3];
/// Garde-fous d'un fichier venu du réseau : modèles, couches, sommets et
/// triangles par niveau, coordonnées de texture.
const MODELES_MAX: u32 = 256;
/// Celle des saisons du shader aussi (`arbres_plat.wesl`).
pub const COUCHES_MAX: u32 = 128;
const SOMMETS_MAX: u32 = 60_000;
const TRIANGLES_MAX: u32 = 60_000;
const UV_MAX: f32 = 1000.0;
/// Rang de version brûlée absent, de couche d'hiver absente.
const SANS_BRULE: u16 = 0xFFFF;
const SANS_HIVER: u8 = 0xFF;

/// Un niveau de détail : maillage indexé. Arbres : normales, uv et couche de
/// texture par sommet (`couleurs` vide) ; véhicules et constructions : une
/// couleur par sommet (`normales`, `uv`, `couches` vides).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Niveau {
    pub positions: Vec<[f32; 3]>,
    /// Couleur linéaire.
    pub couleurs: Vec<[f32; 4]>,
    /// Normales unitaires (arbres).
    pub normales: Vec<[f32; 3]>,
    /// Coordonnées de texture, (0, 0) en haut à gauche d'une couche, répétées (arbres).
    pub uv: Vec<[f32; 2]>,
    /// Couche de texture de chaque sommet (arbres).
    pub couches: Vec<u8>,
    /// Demi-côté de la carte de feuillage de chaque sommet, posé en son centre ; 0 : le sommet est à sa place, sur le bois
    /// ou une palme (arbres ; vide : aucune carte).
    pub cartes: Vec<f32>,
    /// Part de la lumière que le houppier prend à chaque sommet : le fond et le dessous sont sombres (arbres ; vide : aucune).
    pub ombres: Vec<f32>,
    pub indices: Vec<u32>,
}

impl Niveau {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }

    /// Replie chaque carte de feuillage sur son centre : `arbres.wesl` la redresse face à la caméra, où qu'elle soit. Une
    /// carte fixe se voyait de biais, en un trait. Une palme n'est pas une carte : elle garde sa forme.
    fn replier(&mut self, genres: &[Genre]) {
        let coins: Vec<usize> = {
            let feuille = |k: usize| genres.get(usize::from(self.couches[k])) == Some(&Genre::Feuillage);
            let carte = |k: usize| self.uv[k..k + 4] == COINS && (k..k + 4).all(feuille);
            let mut k = 0;
            std::iter::from_fn(|| {
                while k + 4 <= self.uv.len() {
                    let ici = k;
                    k += if carte(ici) { 4 } else { 1 };
                    if k == ici + 4 {
                        return Some(ici);
                    }
                }
                None
            })
            .collect()
        };
        if coins.len() < HOUPPIER {
            return;
        }
        // La boîte du houppier, et deux sommets qu'aucun triangle ne lie : le maillage garde sa boîte, pour le tri par vue.
        let feuilles = || coins.iter().flat_map(|&k| &self.positions[k..k + 4]);
        let (bas, haut) = feuilles().fold(([f32::MAX; 3], [f32::MIN; 3]), |(b, h), p| {
            ([0, 1, 2].map(|i| b[i].min(p[i])), [0, 1, 2].map(|i| h[i].max(p[i])))
        });
        self.cartes = vec![0.0; self.positions.len()];
        for &k in &coins {
            let [a, b, c] = [self.positions[k], self.positions[k + 1], self.positions[k + 2]];
            let cote = [0, 1, 2].map(|i| (b[i] - a[i]).powi(2)).iter().sum::<f32>().sqrt();
            self.positions[k..k + 4].fill([0, 1, 2].map(|i| (a[i] + c[i]) / 2.0));
            self.cartes[k..k + 4].fill(cote / 2.0);
        }
        self.ombres = self.positions.iter().map(|&p| ombre(p, bas, haut)).collect();
        for p in [bas, haut] {
            self.positions.push(p);
            self.normales.push([0.0, 0.0, 1.0]);
            self.uv.push([0.0; 2]);
            self.couches.push(0);
            self.cartes.push(0.0);
            self.ombres.push(0.0);
        }
    }
}

/// Repère des quatre coins d'une carte de feuillage, dans l'ordre de `blender/arbres.py`.
const COINS: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
/// Un houppier a au moins ce nombre de cartes ; en deçà, ce sont les éventails d'un palmier, qui tiennent à leur tige.
const HOUPPIER: usize = 20;

/// Part de la lumière que prend à un point le houppier de boîte `bas`, `haut` : rien à son bord, en haut ; presque tout au
/// fond.
fn ombre(p: [f32; 3], bas: [f32; 3], haut: [f32; 3]) -> f32 {
    let d = [0, 1, 2].map(|i| (2.0 * p[i] - bas[i] - haut[i]) / (haut[i] - bas[i]).max(1e-3));
    let bord = d.iter().map(|x| x * x).sum::<f32>().sqrt();
    let jour = ((bord - 0.3) / 0.6).clamp(0.0, 1.0);
    (1.0 - 0.65 * jour - 0.35 * (d[2] * 0.5 + 0.5)).clamp(0.0, 1.0)
}

/// Codes de modèle d'`arbres.p24a` : les cinq essences du semis ([`Essence`]),
/// puis arbre de forêt tropicale, palmier et arbre brûlé (feu, A-06).
pub const TROPICAL: u8 = 5;
pub const PALMIER: u8 = 6;
pub const BRULE: u8 = 7;
const CODES: usize = 8;

/// Genre d'une couche de texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    /// Écorce, opaque.
    Ecorce,
    /// Feuillage, découpé (transparence en tout ou rien).
    Feuillage,
    /// Hiver d'un feuillage, découpé : ses rameaux nus et les tirages de ses feuilles, aucun sommet ne la porte.
    Hiver,
}

/// Feuillage qui tombe l'hiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caduc<'a> {
    /// Nom du modèle, celui de l'essence.
    pub nom: &'a str,
    /// Sa couche de feuillage.
    pub couche: u8,
    /// Ses couches d'hiver : rameaux nus d'une carte de feuillage, houppe nue d'une silhouette.
    pub hiver: [u8; 2],
}

/// Silhouette d'un modèle, pour les arbres lointains : cartes croisées à la
/// texture de son feuillage, comme un imposteur (un décor peint vu de loin).
/// Repère du modèle (hauteur 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Silhouette {
    /// Couche de son feuillage (la plus employée).
    pub couche: u8,
    /// Bas et haut de la houppe.
    pub bas: f32,
    pub haut: f32,
    /// Rayon de la houppe.
    pub rayon: f32,
    /// Couche de l'écorce, si le tronc se voit sous une houppe haute (palmiers).
    pub tronc: Option<u8>,
}

/// Un modèle : code, nom (celui de `blender/arbres.py`), version brûlée, niveaux.
#[derive(Debug, Clone, PartialEq)]
pub struct Modele {
    pub code: u8,
    pub nom: String,
    /// Rang de sa version brûlée, s'il en a une.
    pub brule: Option<u16>,
    pub niveaux: [Niveau; NIVEAUX],
    /// Silhouette ; aucune sans feuillage (arbres brûlés : niveau 2 de loin aussi).
    pub silhouette: Option<Silhouette>,
}

/// Houppe sous ce point (part de la hauteur) : tronc dessiné dans la silhouette.
const HOUPPE_HAUTE: f32 = 0.45;

/// Silhouette d'un modèle d'après son niveau le plus fin : boîte du feuillage,
/// couche de feuillage et d'écorce les plus employées.
fn silhouette(n: &Niveau, genres: &[Genre]) -> Option<Silhouette> {
    let mut comptes = vec![0u32; genres.len()];
    for &c in &n.couches {
        comptes[usize::from(c)] += 1;
    }
    let plus = |g: Genre| {
        (0..genres.len()).filter(|&c| genres[c] == g && comptes[c] > 0).max_by_key(|&c| comptes[c]).map(|c| c as u8)
    };
    let couche = plus(Genre::Feuillage)?;
    let (mut bas, mut haut, mut rayon) = (f32::MAX, f32::MIN, 0.0f32);
    for (p, &c) in n.positions.iter().zip(&n.couches) {
        if genres[usize::from(c)] == Genre::Feuillage {
            bas = bas.min(p[2]);
            haut = haut.max(p[2]);
            rayon = rayon.max(p[0].hypot(p[1]));
        }
    }
    (haut > bas && rayon > 0.0).then(|| Silhouette {
        couche,
        bas,
        haut,
        rayon,
        tronc: if bas > HOUPPE_HAUTE { plus(Genre::Ecorce) } else { None },
    })
}

/// Modèles du fichier, genres des couches de texture, et rangs des modèles de chaque essence.
#[derive(Debug, Clone, Default)]
pub struct Modeles {
    pub modeles: Vec<Modele>,
    /// Côté d'une couche de texture (px).
    pub cote: u32,
    pub genres: Vec<Genre>,
    /// Couches d'hiver de chaque couche ; aucune : elle ne change pas.
    hivers: Vec<Option<[u8; 2]>>,
    pools: [Vec<u16>; CODES],
}

/// Région forestière d'un département : elle pondère les modèles tirés pour
/// chaque essence (la BD TOPO dit feuillu ou conifère, pas quelle espèce).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Region {
    /// Reste de la métropole : chênes et hêtres, pins et quelques sapins.
    #[default]
    Atlantique,
    /// Massif des Landes de Gascogne : pin maritime.
    Landes,
    /// Alpes, Pyrénées, Massif central, Jura, Vosges : sapins, épicéas, hêtres.
    Montagne,
    /// Pourtour méditerranéen et Corse : pins, chênes.
    Mediterranee,
    /// Antilles, Guyane, La Réunion, Mayotte.
    Tropicale,
    /// Saint-Pierre-et-Miquelon : sapins, épicéas, bouleaux.
    Boreale,
}

impl Region {
    /// Région d'un code de département du MANIFESTE (`D040`, `D02A`, `D974`).
    pub fn de(departement: &str) -> Region {
        match departement.strip_prefix('D').unwrap_or(departement) {
            "033" | "040" | "047" => Region::Landes,
            "004" | "005" | "009" | "015" | "019" | "023" | "025" | "038" | "039" | "043" | "048" | "063" | "064"
            | "065" | "067" | "068" | "073" | "074" | "088" | "090" => Region::Montagne,
            "006" | "011" | "013" | "02A" | "02B" | "030" | "034" | "066" | "083" | "084" => Region::Mediterranee,
            "971" | "972" | "973" | "974" | "976" => Region::Tropicale,
            "975" => Region::Boreale,
            _ => Region::Atlantique,
        }
    }

    /// Modèles (noms) et poids pour une essence ; vide : tous les modèles de l'essence, à parts égales.
    fn poids(self, essence: Essence) -> &'static [(&'static str, u32)] {
        use Essence::*;
        use Region::*;
        const TROPICAUX: &[(&str, u32)] = &[
            ("arbre_foret", 4),
            ("fromager", 2),
            ("manguier", 2),
            ("flamboyant", 1),
            ("cocotier", 1),
            ("palmier_royal", 1),
        ];
        match (self, essence) {
            (Tropicale, Feuillu | Conifere) => TROPICAUX,
            (Tropicale, Peuplier) => &[("palmier_royal", 1), ("cocotier", 1)],
            (Tropicale, Fruitier) => &[("bananier", 3), ("manguier", 1), ("cocotier", 1)],
            (Tropicale, Buisson) => &[("palmier_eventail", 1)],
            (Atlantique, Feuillu) => {
                &[("chene", 5), ("hetre", 2), ("frene", 2), ("chataignier", 2), ("bouleau", 1), ("tilleul", 1)]
            }
            (Atlantique, Conifere) => &[("pin_sylvestre", 2), ("pin_maritime", 1), ("sapin", 1), ("epicea", 1)],
            (Landes, Feuillu) => &[("chene", 5), ("bouleau", 1)],
            (Landes, Conifere) => &[("pin_maritime", 1)],
            (Montagne, Feuillu) => &[("hetre", 4), ("frene", 1), ("tilleul", 1), ("bouleau", 1), ("chene", 1)],
            (Montagne, Conifere) => &[("sapin", 4), ("epicea", 4), ("pin_sylvestre", 1)],
            (Mediterranee, Feuillu) => &[("chene", 6), ("platane", 1), ("frene", 1)],
            (Mediterranee, Conifere) => &[("pin_maritime", 2), ("pin_sylvestre", 1)],
            (Mediterranee, Fruitier) => &[("olivier", 4), ("pommier", 1)],
            (Atlantique | Landes | Montagne, Fruitier) => &[("pommier", 3), ("poirier", 2)],
            (Boreale, Feuillu) => &[("bouleau", 3)],
            (Boreale, Conifere) => &[("sapin", 1), ("epicea", 1)],
            (_, Buisson) => &[("noisetier", 1)],
            _ => &[],
        }
    }
}

/// Lecteur borné : toute lecture hors du fichier est une erreur.
struct Lecteur<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Lecteur<'a> {
    fn octets(&mut self, n: usize) -> Result<&'a [u8], String> {
        let fin = self.i.checked_add(n).filter(|&f| f <= self.b.len()).ok_or("arbres.p24a tronqué")?;
        let s = &self.b[self.i..fin];
        self.i = fin;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.octets(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let o = self.octets(2)?;
        Ok(u16::from_le_bytes([o[0], o[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let o = self.octets(4)?;
        Ok(u32::from_le_bytes([o[0], o[1], o[2], o[3]]))
    }
}

/// Réel petit-boutiste à l'octet `j` de `o`.
fn f32_a(o: &[u8], j: usize) -> f32 {
    f32::from_le_bytes([o[j], o[j + 1], o[j + 2], o[j + 3]])
}

/// Lit un niveau : sommets de 24 octets (position f32 × 3, normale i8 × 3
/// snorm, couche u8, uv f32 × 2), puis indices u32 de triangles.
fn niveau(l: &mut Lecteur, nom: &str, k: usize, couches: usize) -> Result<Niveau, String> {
    let (s, i) = (l.u32()?, l.u32()?);
    if s == 0 || s > SOMMETS_MAX || i == 0 || i % 3 != 0 || i / 3 > TRIANGLES_MAX {
        return Err(format!("arbres.p24a : {nom}, niveau {k} : {s} sommets, {i} indices"));
    }
    let mut n = Niveau::default();
    for o in l.octets(s as usize * 24)?.as_chunks::<24>().0 {
        let p = [f32_a(o, 0), f32_a(o, 4), f32_a(o, 8)];
        // Hauteur 1, pied à l'origine : une marge, pas davantage.
        if !p.iter().all(|x| x.is_finite() && x.abs() <= 2.0) {
            return Err(format!("arbres.p24a : {nom}, sommet hors du modèle"));
        }
        let q = [o[12], o[13], o[14]].map(|c| f32::from(c as i8) / 127.0);
        let long = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt();
        let normale = if long > 1e-3 { q.map(|c| c / long) } else { [0.0, 0.0, 1.0] };
        let couche = o[15];
        if usize::from(couche) >= couches {
            return Err(format!("arbres.p24a : {nom}, couche {couche} inconnue"));
        }
        let uv = [f32_a(o, 16), f32_a(o, 20)];
        if !uv.iter().all(|x| x.is_finite() && x.abs() <= UV_MAX) {
            return Err(format!("arbres.p24a : {nom}, uv hors bornes"));
        }
        n.positions.push(p);
        n.normales.push(normale);
        n.couches.push(couche);
        n.uv.push(uv);
    }
    n.indices = l.octets(i as usize * 4)?.as_chunks::<4>().0.iter().map(|o| u32::from_le_bytes(*o)).collect();
    if n.indices.iter().any(|&x| x >= s) {
        return Err(format!("arbres.p24a : {nom}, niveau {k} : indice hors des sommets"));
    }
    Ok(n)
}

/// Lit les couches d'hiver de chaque couche : les rameaux nus de toutes, puis leurs houppes nues.
fn hivers(l: &mut Lecteur, genres: &[Genre]) -> Result<Vec<Option<[u8; 2]>>, String> {
    let (rameaux, houppes) = (l.octets(genres.len())?, l.octets(genres.len())?);
    let paires = rameaux.iter().zip(houppes).zip(genres);
    paires
        .map(|((&r, &h), genre)| {
            if (r, h) == (SANS_HIVER, SANS_HIVER) {
                return Ok(None);
            }
            let hiver = |c: u8| genres.get(usize::from(c)) == Some(&Genre::Hiver);
            let bon = *genre == Genre::Feuillage && hiver(r) && hiver(h);
            bon.then_some(Some([r, h])).ok_or_else(|| format!("arbres.p24a : couches d'hiver {r} et {h}"))
        })
        .collect()
}

impl Modeles {
    /// Lit `arbres.p24a` ; refuse tout fichier incohérent (le réseau ne choisit
    /// ni la taille des tableaux ni les valeurs).
    pub fn lire(b: &[u8]) -> Result<Modeles, String> {
        let mut l = Lecteur { b, i: 0 };
        if l.octets(4)? != b"P24A" {
            return Err("arbres.p24a : signature inconnue".into());
        }
        let version = l.u32()?;
        if !VERSIONS.contains(&version) {
            return Err(format!("arbres.p24a : version {version} inconnue"));
        }
        let cote = l.u32()?;
        let nc = l.u32()?;
        if !cote.is_power_of_two() || cote > 4096 || nc == 0 || nc > COUCHES_MAX {
            return Err(format!("arbres.p24a : {nc} couches de {cote} px"));
        }
        let genres = l
            .octets(nc as usize)?
            .iter()
            .map(|g| match g {
                0 => Ok(Genre::Ecorce),
                1 => Ok(Genre::Feuillage),
                2 => Ok(Genre::Hiver),
                _ => Err(format!("arbres.p24a : genre de couche {g} inconnu")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let hivers = if version == 2 { vec![None; genres.len()] } else { hivers(&mut l, &genres)? };
        let n = l.u32()?;
        if n == 0 || n > MODELES_MAX {
            return Err(format!("arbres.p24a : {n} modèles"));
        }
        let mut m = Modeles { cote, genres, hivers, ..Default::default() };
        for _ in 0..n {
            let code = l.u8()?;
            if usize::from(code) >= CODES {
                return Err(format!("arbres.p24a : code de modèle {code} inconnu"));
            }
            let ln = usize::from(l.u8()?);
            let nom = String::from_utf8_lossy(l.octets(ln)?).into_owned();
            let brule = l.u16()?;
            if brule != SANS_BRULE && u32::from(brule) >= n {
                return Err(format!("arbres.p24a : {nom}, version brûlée {brule} hors du fichier"));
            }
            let mut niveaux: [Niveau; NIVEAUX] = Default::default();
            for (k, niv) in niveaux.iter_mut().enumerate() {
                *niv = niveau(&mut l, &nom, k, m.genres.len())?;
            }
            m.pools[code as usize].push(m.modeles.len() as u16);
            let silhouette = silhouette(&niveaux[0], &m.genres);
            niveaux.iter_mut().for_each(|n| n.replier(&m.genres));
            m.modeles.push(Modele { code, nom, brule: (brule != SANS_BRULE).then_some(brule), niveaux, silhouette });
        }
        if l.i != b.len() {
            return Err("arbres.p24a : octets en trop".into());
        }
        Ok(m)
    }

    /// Feuillages qui tombent l'hiver : ceux des modèles dont la couche a les siennes.
    pub fn caducs(&self) -> impl Iterator<Item = Caduc<'_>> {
        self.modeles.iter().filter_map(|m| {
            let couche = m.silhouette?.couche;
            let hiver = (*self.hivers.get(usize::from(couche))?)?;
            Some(Caduc { nom: &m.nom, couche, hiver })
        })
    }

    /// Modèle brûlé de `modele` : sa version brûlée, sinon un arbre brûlé tiré par `graine`.
    pub fn brule(&self, modele: u16, graine: u32) -> Option<u16> {
        self.modeles.get(usize::from(modele)).and_then(|m| m.brule).or_else(|| {
            let morts = self.de_code(BRULE);
            (!morts.is_empty()).then(|| morts[graine as usize % morts.len()])
        })
    }

    /// Modèle d'une essence tiré par `graine` dans la région `region`, selon
    /// les poids de la région (modèles absents du fichier ignorés) ; à défaut,
    /// un modèle de l'essence, puis un feuillu, puis le premier.
    pub fn choisir(&self, essence: Essence, graine: u32, region: Region) -> u16 {
        // Tirage décorrélé des autres usages de la graine (largeur, phase).
        let t = (crate::batiments::hacher(u64::from(graine) ^ 0x5EED_A4B4) >> 32) as u32;
        let ponderes: Vec<(u16, u32)> = region
            .poids(essence)
            .iter()
            .filter_map(|(nom, p)| Some((self.modeles.iter().position(|m| m.nom == *nom)? as u16, *p)))
            .collect();
        let total: u32 = ponderes.iter().map(|(_, p)| p).sum();
        if total > 0 {
            let mut r = t % total;
            for (i, p) in &ponderes {
                if r < *p {
                    return *i;
                }
                r -= p;
            }
        }
        let pool = &self.pools[essence as usize];
        let pool = if pool.is_empty() { &self.pools[Essence::Feuillu as usize] } else { pool };
        if pool.is_empty() { 0 } else { pool[t as usize % pool.len()] }
    }

    /// Modèles d'un code (`BRULE` : arbres brûlés, pour le feu).
    pub fn de_code(&self, code: u8) -> &[u16] {
        self.pools.get(usize::from(code)).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Fichier minimal : un modèle par essence de `essences`, chaque niveau un
    /// tétraèdre (4 triangles) de hauteur 1.
    pub fn fichier(essences: &[u8]) -> Vec<u8> {
        let noms: Vec<String> = (0..essences.len()).map(|k| format!("m{k}")).collect();
        let v: Vec<(u8, &str)> = essences.iter().zip(&noms).map(|(e, n)| (*e, n.as_str())).collect();
        fichier_noms(&v)
    }

    /// Fichier minimal de modèles nommés : (code, nom) ; deux couches (écorce, feuillage),
    /// sans version brûlée désignée.
    pub fn fichier_noms(modeles: &[(u8, &str)]) -> Vec<u8> {
        let v: Vec<(u8, &str, u16)> = modeles.iter().map(|&(c, n)| (c, n, SANS_BRULE)).collect();
        fichier_complet(&v)
    }

    /// Fichier minimal : (code, nom, rang de la version brûlée).
    pub fn fichier_complet(modeles: &[(u8, &str, u16)]) -> Vec<u8> {
        let mut b = b"P24A".to_vec();
        b.extend(2u32.to_le_bytes());
        b.extend(4u32.to_le_bytes());
        b.extend(2u32.to_le_bytes());
        b.extend([0u8, 1]);
        b.extend((modeles.len() as u32).to_le_bytes());
        let s = [[0.3f32, 0.0, 0.2], [-0.2, 0.25, 0.2], [-0.2, -0.25, 0.2], [0.0, 0.0, 1.0]];
        let faces = [[0u32, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        for &(e, nom, brule) in modeles {
            b.push(e);
            b.push(nom.len() as u8);
            b.extend(nom.as_bytes());
            b.extend(brule.to_le_bytes());
            for _ in 0..NIVEAUX {
                b.extend((s.len() as u32).to_le_bytes());
                b.extend((faces.len() as u32 * 3).to_le_bytes());
                for (k, p) in s.iter().enumerate() {
                    for x in p {
                        b.extend(x.to_le_bytes());
                    }
                    // Normale vers le haut, couche : écorce au premier sommet, feuillage ailleurs.
                    b.extend([0, 0, 127, u8::from(k > 0)]);
                    b.extend(0.5f32.to_le_bytes());
                    b.extend((k as f32).to_le_bytes());
                }
                for f in faces {
                    for i in f {
                        b.extend(i.to_le_bytes());
                    }
                }
            }
        }
        b
    }

    #[test]
    fn lecture() {
        let m = Modeles::lire(&fichier(&[0, 1, 0, 4])).unwrap();
        assert_eq!(m.modeles.len(), 4);
        assert_eq!((m.cote, m.genres.as_slice()), (4, [Genre::Ecorce, Genre::Feuillage].as_slice()));
        assert_eq!(m.modeles[1].code, Essence::Conifere as u8);
        let n = &m.modeles[0].niveaux[2];
        assert_eq!((n.triangles(), n.positions.len()), (4, 4));
        assert_eq!((n.normales.len(), n.uv.len(), n.couches.len()), (4, 4, 4));
        assert!(n.couleurs.is_empty());
        assert_eq!(n.couches, [0, 1, 1, 1]);
        assert_eq!(n.uv[3], [0.5, 3.0]);
        assert!(n.normales.iter().all(|v| ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() - 1.0).abs() < 1e-4));
        assert!(n.indices.iter().all(|&i| (i as usize) < n.positions.len()));
        // Silhouette : boîte des sommets de feuillage (couche 1), houppe basse : pas de tronc.
        let sil = m.modeles[0].silhouette.unwrap();
        assert_eq!((sil.couche, sil.bas, sil.haut, sil.tronc), (1, 0.2, 1.0, None));
        assert!((sil.rayon - 0.2f32.hypot(0.25)).abs() < 1e-6);
    }

    /// Un houppier de `n` cartes d'un mètre, au bout d'un tronc d'un sommet, puis une palme.
    fn houppier(n: usize) -> Niveau {
        let mut v = Niveau { positions: vec![[0.0; 3]], uv: vec![[0.5, 0.0]], couches: vec![0], ..Default::default() };
        for k in 0..n {
            let (x, z) = (k as f32 * 0.1, 0.5 + k as f32 * 0.01);
            v.positions.extend([[x, 0.0, z], [x + 1.0, 0.0, z], [x + 1.0, 0.0, z + 1.0], [x, 0.0, z + 1.0]]);
            v.uv.extend(COINS);
            v.couches.extend([1; 4]);
        }
        v.positions.extend([[9.0, 0.0, 1.0]; 3]);
        v.uv.extend([[0.0, 0.0], [0.5, 0.0], [1.0, 0.0]]);
        v.couches.extend([1; 3]);
        v.normales = vec![[0.0, 0.0, 1.0]; v.positions.len()];
        v
    }

    #[test]
    fn les_cartes_de_feuillage_se_replient_sur_leur_centre() {
        let genres = [Genre::Ecorce, Genre::Feuillage];
        let mut n = houppier(30);
        n.replier(&genres);
        assert_eq!(n.positions[1..5], [[0.5, 0.0, 1.0]; 4]);
        assert_eq!((n.cartes[0], n.cartes[1], n.cartes[120]), (0.0, 0.5, 0.5));
        assert_eq!((n.positions[121], n.cartes[121]), ([9.0, 0.0, 1.0], 0.0), "la palme reste");
        assert_eq!(n.positions[124..], [[0.0, 0.0, 0.5], [3.9, 0.0, 1.79]], "la boîte d'avant");
        let tailles = [n.normales.len(), n.uv.len(), n.couches.len(), n.cartes.len(), n.ombres.len()];
        assert_eq!(tailles, [n.positions.len(); 5]);
        // Trop peu de cartes : un palmier, laissé tel quel.
        let mut palmier = houppier(14);
        palmier.replier(&genres);
        assert_eq!(palmier, houppier(14));
    }

    #[test]
    fn le_fond_du_houppier_est_sombre() {
        let o = |p| ombre(p, [-1.0, -1.0, 0.0], [1.0, 1.0, 2.0]);
        let (fond, cime, flanc, dessous) =
            (o([0.0, 0.0, 1.0]), o([0.0, 0.0, 2.0]), o([1.0, 0.0, 1.0]), o([0.0, 0.0, 0.0]));
        assert!(cime < 0.01 && cime < flanc && flanc < dessous && dessous < fond, "{cime} {flanc} {dessous} {fond}");
    }

    /// Le fichier `v2` au format v3 : deux couches d'hiver de plus, désignées par `hiver` pour le feuillage.
    pub fn en_v3(v2: &[u8], hiver: [u8; 2]) -> Vec<u8> {
        let mut b = v2[..4].to_vec();
        b.extend(3u32.to_le_bytes());
        b.extend(&v2[8..12]);
        b.extend(4u32.to_le_bytes());
        b.extend([0, 1, 2, 2]);
        for c in hiver {
            b.extend([SANS_HIVER, c, SANS_HIVER, SANS_HIVER]);
        }
        b.extend(&v2[18..]);
        b
    }

    #[test]
    fn couches_d_hiver() {
        let v2 = fichier_noms(&[(0, "chene"), (1, "sapin")]);
        assert_eq!(Modeles::lire(&v2).unwrap().caducs().count(), 0, "format v2 : pas de saisons");
        let m = Modeles::lire(&en_v3(&v2, [2, 3])).unwrap();
        assert_eq!(m.genres[2..], [Genre::Hiver, Genre::Hiver]);
        // Les deux modèles du fichier d'essai partagent leur couche de feuillage.
        assert_eq!(m.caducs().next(), Some(Caduc { nom: "chene", couche: 1, hiver: [2, 3] }));
        assert_eq!(Modeles::lire(&en_v3(&v2, [SANS_HIVER; 2])).unwrap().caducs().count(), 0);
        // Une couche d'hiver est une couche du fichier, de ce genre ; les deux vont ensemble.
        for faux in [[2, 9], [0, 3], [2, 1], [SANS_HIVER, 3]] {
            assert!(Modeles::lire(&en_v3(&v2, faux)).is_err(), "{faux:?}");
        }
    }

    #[test]
    fn pools() {
        let m = Modeles::lire(&fichier(&[0, 1, 0, 4])).unwrap();
        let r = Region::Atlantique;
        let feuillus: std::collections::BTreeSet<u16> = (0..50).map(|g| m.choisir(Essence::Feuillu, g, r)).collect();
        assert_eq!(feuillus, [0, 2].into());
        assert_eq!(m.choisir(Essence::Buisson, 7, r), 3);
        // Pas de peuplier dans ce fichier : un feuillu.
        assert!([0, 2].contains(&m.choisir(Essence::Peuplier, 3, r)));
    }

    #[test]
    fn versions_brulees() {
        let m = Modeles::lire(&fichier_complet(&[
            (0, "chene", 1),
            (BRULE, "chene_brule", SANS_BRULE),
            (1, "sapin", 3),
            (BRULE, "sapin_brule", SANS_BRULE),
            (4, "noisetier", SANS_BRULE),
        ]))
        .unwrap();
        assert_eq!(m.brule(0, 5), Some(1));
        assert_eq!(m.brule(2, 5), Some(3));
        // Sans version désignée : un arbre brûlé du fichier.
        assert!([1, 3].contains(&m.brule(4, 5).unwrap()));
        assert_eq!(m.de_code(BRULE), [1, 3]);
        // Rang hors du fichier : refusé.
        assert!(Modeles::lire(&fichier_complet(&[(0, "chene", 9)])).is_err());
    }

    #[test]
    fn regions() {
        assert_eq!(Region::de("D040"), Region::Landes);
        assert_eq!(Region::de("D074"), Region::Montagne);
        assert_eq!(Region::de("D02A"), Region::Mediterranee);
        assert_eq!(Region::de("D973"), Region::Tropicale);
        assert_eq!(Region::de("D975"), Region::Boreale);
        assert_eq!(Region::de("D029"), Region::Atlantique);
        let m = Modeles::lire(&fichier_noms(&[
            (0, "chene"),
            (0, "hetre"),
            (1, "pin_maritime"),
            (1, "sapin"),
            (1, "epicea"),
            (TROPICAL, "arbre_foret"),
            (PALMIER, "cocotier"),
            (3, "pommier"),
            (3, "bananier"),
            (3, "olivier"),
            (BRULE, "mort"),
        ]))
        .unwrap();
        let tirages =
            |e, r| -> Vec<&str> { (0..400).map(|g| m.modeles[m.choisir(e, g, r) as usize].nom.as_str()).collect() };
        // Landes : que des pins maritimes ; montagne : surtout sapins et épicéas.
        assert!(tirages(Essence::Conifere, Region::Landes).iter().all(|n| *n == "pin_maritime"));
        let mont = tirages(Essence::Conifere, Region::Montagne);
        assert!(mont.iter().filter(|n| **n != "pin_maritime").count() > 300);
        // Outre-mer : arbres tropicaux et palmiers, jamais de chêne ; bananiers pour les fruitiers.
        let trop = tirages(Essence::Feuillu, Region::Tropicale);
        assert!(trop.iter().all(|n| ["arbre_foret", "cocotier"].contains(n)), "{trop:?}");
        assert!(trop.contains(&"arbre_foret") && trop.contains(&"cocotier"));
        assert!(tirages(Essence::Fruitier, Region::Tropicale).iter().all(|n| ["bananier", "cocotier"].contains(n)));
        // Midi : surtout des oliviers.
        let midi = tirages(Essence::Fruitier, Region::Mediterranee);
        assert!(midi.iter().filter(|n| **n == "olivier").count() > 250);
        // Métropole : jamais de modèle tropical ni brûlé.
        let atl = tirages(Essence::Feuillu, Region::Atlantique);
        assert!(atl.iter().all(|n| ["chene", "hetre"].contains(n)));
        assert_eq!(m.de_code(BRULE), [10]);
    }

    #[test]
    fn refus() {
        let bon = fichier(&[0]);
        assert!(Modeles::lire(&bon).is_ok());
        assert!(Modeles::lire(&bon[..bon.len() - 1]).is_err(), "tronqué");
        let mut trop = bon.clone();
        trop.push(0);
        assert!(Modeles::lire(&trop).is_err(), "octets en trop");
        let mut sig = bon.clone();
        sig[0] = b'X';
        assert!(Modeles::lire(&sig).is_err());
        let mut v1 = bon.clone();
        v1[4..8].copy_from_slice(&1u32.to_le_bytes());
        assert!(Modeles::lire(&v1).is_err(), "version 1");
        let mut genre = bon.clone();
        genre[17] = 3;
        assert!(Modeles::lire(&genre).is_err(), "genre de couche inconnu");
        // En-tête : 4 + 4 + 4 + 4 + 2 couches + 4 = 22 ; puis code, longueur, nom (2), brûlé (2).
        let mut ess = bon.clone();
        ess[22] = 9;
        assert!(Modeles::lire(&ess).is_err(), "code inconnu");
        let mut n = bon.clone();
        n[18..22].copy_from_slice(&100_000u32.to_le_bytes());
        assert!(Modeles::lire(&n).is_err(), "trop de modèles");
        // Premier sommet du premier niveau : après code, longueur, nom, brûlé, sommets, indices.
        let s0 = 22 + 1 + 1 + 2 + 2 + 4 + 4;
        let mut loin = bon.clone();
        loin[s0..s0 + 4].copy_from_slice(&1e6f32.to_le_bytes());
        assert!(Modeles::lire(&loin).is_err(), "sommet hors du modèle");
        let mut couche = bon.clone();
        couche[s0 + 15] = 2;
        assert!(Modeles::lire(&couche).is_err(), "couche inconnue");
        let mut uv = bon.clone();
        uv[s0 + 16..s0 + 20].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Modeles::lire(&uv).is_err(), "uv non fini");
        // Premier indice du premier niveau : hors des 4 sommets.
        let i0 = s0 + 4 * 24;
        let mut ind = bon.clone();
        ind[i0..i0 + 4].copy_from_slice(&4u32.to_le_bytes());
        assert!(Modeles::lire(&ind).is_err(), "indice hors des sommets");
        assert!(Modeles::lire(b"").is_err());
    }
}
