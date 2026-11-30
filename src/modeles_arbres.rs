//! Modèles d'arbres (B-04, E-01) : `modeles/arbres.p24a` de la publication
//! d'assets, produit par `blender/arbres.py` (beta1-assets) depuis des
//! modèles d'essences de France. Logique pure, testée en natif.
//!
//! Chaque modèle a une hauteur de 1, le pied à l'origine, +Z en haut, et
//! trois niveaux de détail en triangles à couleur par face : 0 le modèle
//! (quelques centaines de triangles), 1 et 2 les enveloppes de ses morceaux
//! (une centaine, une vingtaine). Le client les met à l'échelle de chaque
//! arbre ; pour une essence, il tire un modèle parmi ceux du fichier, comme
//! un tirage dans un pool, pondéré selon la région forestière du département
//! ([`Region`] : pins des Landes, sapins et épicéas des montagnes, arbres
//! tropicaux de l'outre-mer…).

use crate::arbres::Essence;
use crate::relief::lineaire;

/// Chemin du fichier dans la publication d'assets.
pub const CHEMIN: &str = "modeles/arbres.p24a";
/// Niveaux de détail par modèle.
pub const NIVEAUX: usize = 3;
/// Modèles au plus, triangles par niveau au plus (garde-fous d'un fichier venu du réseau).
const MODELES_MAX: u32 = 256;
const TRIANGLES_MAX: u32 = 20_000;

/// Un niveau de détail : maillage indexé. Sommets soudés aux niveaux 1 et 2
/// (couleur moyenne des faces voisines : un tiers des sommets d'une soupe de
/// triangles), une couleur par face au niveau 0. Le fragment shader recalcule
/// une normale plate par face (`arbres.wesl`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Niveau {
    pub positions: Vec<[f32; 3]>,
    /// Couleur linéaire.
    pub couleurs: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

impl Niveau {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Codes de modèle d'`arbres.p24a` : les cinq essences du semis ([`Essence`]),
/// puis arbre de forêt tropicale, palmier et arbre brûlé (feu, A-06).
pub const TROPICAL: u8 = 5;
pub const PALMIER: u8 = 6;
pub const BRULE: u8 = 7;
const CODES: usize = 8;

/// Un modèle : code, nom (celui du manifeste de beta1-assets, sans l'auteur), niveaux.
#[derive(Debug, Clone, PartialEq)]
pub struct Modele {
    pub code: u8,
    pub nom: String,
    pub niveaux: [Niveau; NIVEAUX],
}

/// Modèles du fichier, et rangs des modèles de chaque essence.
#[derive(Debug, Clone, Default)]
pub struct Modeles {
    pub modeles: Vec<Modele>,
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
            ("hevea", 2),
            ("noyer-bresil", 2),
            ("macassar", 2),
            ("balsa", 1),
            ("corymbia", 2),
            ("arbre-tropical", 3),
            ("cocotier", 1),
            ("palmier-royal", 1),
        ];
        match (self, essence) {
            (Tropicale, Feuillu | Conifere) => TROPICAUX,
            (Tropicale, Peuplier) => &[("palmier-royal", 1), ("cocotier", 1)],
            (Tropicale, Fruitier) => &[("bananier", 3), ("cocotier", 1)],
            (Tropicale, Buisson) => &[("palmier-eventail", 2), ("arbuste", 1)],
            (Atlantique, Feuillu) => &[
                ("chene", 5),
                ("hetre", 2),
                ("hetre-large", 1),
                ("frene", 2),
                ("bouleau", 2),
                ("sycomore", 1),
                ("orme", 1),
            ],
            (Atlantique, Conifere) => &[("pin", 3), ("sapin", 1), ("epicea", 1)],
            (Landes, Feuillu) => &[("chene", 5), ("bouleau", 1)],
            (Landes, Conifere) => &[("pin", 1)],
            (Montagne, Feuillu) => {
                &[("hetre", 4), ("hetre-large", 2), ("sycomore", 2), ("frene", 1), ("bouleau", 1), ("chene", 1)]
            }
            (Montagne, Conifere) => &[("sapin", 4), ("epicea", 4), ("pin", 1)],
            (Mediterranee, Feuillu) => &[("chene", 6), ("frene", 1), ("orme", 1)],
            (Mediterranee, Conifere) => &[("pin", 1)],
            (Boreale, Feuillu) => &[("bouleau", 3), ("sycomore", 1)],
            (Boreale, Conifere) => &[("sapin", 1), ("epicea", 1)],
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
    fn u32(&mut self) -> Result<u32, String> {
        let o = self.octets(4)?;
        Ok(u32::from_le_bytes([o[0], o[1], o[2], o[3]]))
    }
}

/// Soupe de triangles → maillage indexé : sommets soudés (`souder`) ou non.
fn indexer(pos: &[[f32; 3]], cols: &[[f32; 4]], souder: bool) -> Niveau {
    let mut n = Niveau::default();
    if !souder {
        for (t, c) in pos.as_chunks::<3>().0.iter().zip(cols) {
            for p in t {
                n.indices.push(n.positions.len() as u32);
                n.positions.push(*p);
                n.couleurs.push(*c);
            }
        }
        return n;
    }
    let mut vus: std::collections::HashMap<[u32; 3], u32> = std::collections::HashMap::new();
    let mut sommes: Vec<([f32; 3], f32)> = Vec::new();
    for (t, c) in pos.as_chunks::<3>().0.iter().zip(cols) {
        for p in t {
            let cle = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
            let i = *vus.entry(cle).or_insert_with(|| {
                n.positions.push(*p);
                sommes.push(([0.0; 3], 0.0));
                (n.positions.len() - 1) as u32
            });
            let s = &mut sommes[i as usize];
            for k in 0..3 {
                s.0[k] += c[k];
            }
            s.1 += 1.0;
            n.indices.push(i);
        }
    }
    n.couleurs = sommes.iter().map(|(s, k)| [s[0] / k, s[1] / k, s[2] / k, 1.0]).collect();
    n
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
        if version != 1 {
            return Err(format!("arbres.p24a : version {version} inconnue"));
        }
        let n = l.u32()?;
        if n == 0 || n > MODELES_MAX {
            return Err(format!("arbres.p24a : {n} modèles"));
        }
        let mut m = Modeles::default();
        for _ in 0..n {
            let code = l.u8()?;
            if usize::from(code) >= CODES {
                return Err(format!("arbres.p24a : code de modèle {code} inconnu"));
            }
            let ln = usize::from(l.u8()?);
            let nom = String::from_utf8_lossy(l.octets(ln)?).into_owned();
            let mut niveaux: [Niveau; NIVEAUX] = Default::default();
            for (k, niv) in niveaux.iter_mut().enumerate() {
                let t = l.u32()?;
                if t == 0 || t > TRIANGLES_MAX {
                    return Err(format!("arbres.p24a : {nom}, niveau {k} : {t} triangles"));
                }
                let t = t as usize;
                let brut = l.octets(t * 36)?;
                let mut pos = Vec::with_capacity(t * 3);
                for p in brut.as_chunks::<12>().0 {
                    let f = |j: usize| f32::from_le_bytes([p[j], p[j + 1], p[j + 2], p[j + 3]]);
                    let v = [f(0), f(4), f(8)];
                    // Hauteur 1, pied à l'origine : une marge, pas davantage.
                    if !v.iter().all(|x| x.is_finite() && x.abs() <= 2.0) {
                        return Err(format!("arbres.p24a : {nom}, sommet hors du modèle"));
                    }
                    pos.push(v);
                }
                let cols: Vec<[f32; 4]> = l
                    .octets(t * 3)?
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| [lineaire(c[0]), lineaire(c[1]), lineaire(c[2]), 1.0])
                    .collect();
                *niv = indexer(&pos, &cols, k > 0);
            }
            m.pools[code as usize].push(m.modeles.len() as u16);
            m.modeles.push(Modele { code, nom, niveaux });
        }
        if l.i != b.len() {
            return Err("arbres.p24a : octets en trop".into());
        }
        Ok(m)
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

    /// Fichier minimal de modèles nommés : (code, nom).
    pub fn fichier_noms(modeles: &[(u8, &str)]) -> Vec<u8> {
        let mut b = b"P24A".to_vec();
        b.extend(1u32.to_le_bytes());
        b.extend((modeles.len() as u32).to_le_bytes());
        let s = [[0.3f32, 0.0, 0.2], [-0.2, 0.25, 0.2], [-0.2, -0.25, 0.2], [0.0, 0.0, 1.0]];
        let faces = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        for &(e, nom) in modeles {
            b.push(e);
            b.push(nom.len() as u8);
            b.extend(nom.as_bytes());
            for _ in 0..NIVEAUX {
                b.extend((faces.len() as u32).to_le_bytes());
                for f in faces {
                    for i in f {
                        for x in s[i] {
                            b.extend(x.to_le_bytes());
                        }
                    }
                }
                for k in 0..faces.len() {
                    b.extend([40, 80 + k as u8 * 10, 30]);
                }
            }
        }
        b
    }

    #[test]
    fn lecture_et_soudure() {
        let m = Modeles::lire(&fichier(&[0, 1, 0, 4])).unwrap();
        assert_eq!(m.modeles.len(), 4);
        assert_eq!(m.modeles[1].code, Essence::Conifere as u8);
        let fin = &m.modeles[0].niveaux[0];
        assert_eq!((fin.triangles(), fin.positions.len()), (4, 12));
        // Soudés : 4 sommets pour 4 triangles, couleur moyenne des faces voisines.
        let loin = &m.modeles[0].niveaux[2];
        assert_eq!((loin.triangles(), loin.positions.len()), (4, 4));
        assert!(loin.couleurs.iter().all(|c| c[3] == 1.0 && c[1] > c[0]));
        assert!(loin.indices.iter().all(|&i| (i as usize) < loin.positions.len()));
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
            (1, "pin"),
            (1, "sapin"),
            (1, "epicea"),
            (TROPICAL, "hevea"),
            (PALMIER, "cocotier"),
            (3, "pommier"),
            (3, "bananier"),
            (BRULE, "mort"),
        ]))
        .unwrap();
        let tirages =
            |e, r| -> Vec<&str> { (0..400).map(|g| m.modeles[m.choisir(e, g, r) as usize].nom.as_str()).collect() };
        // Landes : que des pins ; montagne : surtout sapins et épicéas.
        assert!(tirages(Essence::Conifere, Region::Landes).iter().all(|n| *n == "pin"));
        let mont = tirages(Essence::Conifere, Region::Montagne);
        assert!(mont.iter().filter(|n| **n != "pin").count() > 300);
        // Outre-mer : arbres tropicaux et palmiers, jamais de chêne ; bananiers pour les fruitiers.
        let trop = tirages(Essence::Feuillu, Region::Tropicale);
        assert!(trop.iter().all(|n| ["hevea", "cocotier"].contains(n)), "{trop:?}");
        assert!(trop.contains(&"hevea") && trop.contains(&"cocotier"));
        assert!(tirages(Essence::Fruitier, Region::Tropicale).iter().all(|n| ["bananier", "cocotier"].contains(n)));
        // Métropole : jamais de modèle tropical ni brûlé.
        let atl = tirages(Essence::Feuillu, Region::Atlantique);
        assert!(atl.iter().all(|n| ["chene", "hetre"].contains(n)));
        assert_eq!(m.de_code(BRULE), [9]);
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
        let mut ess = bon.clone();
        ess[12] = 9;
        assert!(Modeles::lire(&ess).is_err(), "code inconnu");
        let mut n = bon.clone();
        n[8..12].copy_from_slice(&100_000u32.to_le_bytes());
        assert!(Modeles::lire(&n).is_err(), "trop de modèles");
        let mut loin = bon.clone();
        // Premier x du premier triangle : très loin du modèle.
        let i = 12 + 2 + 2 + 4;
        loin[i..i + 4].copy_from_slice(&1e6f32.to_le_bytes());
        assert!(Modeles::lire(&loin).is_err(), "sommet hors du modèle");
        assert!(Modeles::lire(b"").is_err());
    }
}
