//! Bâtiments des tiles (B-02, P-08), en logique pure : hauteurs et matériaux de repli, maillage par
//! morceaux de 250 m, détail d'un bâtiment proche.
//!
//! Rien n'est stocké : la tile donne l'emprise et quelques attributs de la BD TOPO, le client en
//! tire le maillage au chargement, toujours le même (graine = identifiant du bâtiment). Comme un
//! `helm template` : les values viennent de la tile, le template est ici.
//!
//! Un bâtiment s'étudie d'abord ([`etude`] : corps, famille, toit, teintes), puis se dessine selon la
//! distance et son état :
//!
//! - de loin ([`masse`]), murs et toit seuls ; fenêtres, portes et vitrines viennent du shader
//!   ([`facade`]) ;
//! - de près ([`detail`]), le modèle de sa famille ([`habitat`], [`usages`], [`natures`],
//!   [`edifices`]) : baies percées, menuiseries, couverture, abandon ;
//! - soufflé ou effondré ([`ruine`]), avec ses gravats au sol ([`gravats`]).
//!
//! Le bâtiment d'un lieu à occuper ([`vocation`] : gare, port, hôpital, base…) a son propre modèle ([`lieux`]), de près
//! comme de loin : on le reconnaît sans lire la carte.
//!
//! Teintes : style régional du département de la tile (B-02), reçu du serveur dans l'affichage
//! (`beta1_common::affichage`), une teinte tirée par bâtiment et par matériau.
//!
//! Les bâtiments sont opaques et rien ne montre ce qu'ils cachent (C-06) : ni transparence, ni
//! silhouette d'unité ou de zombie ; on déplace la caméra pour voir.

mod corps;
mod couverture;
pub mod detail;
mod edifices;
mod etude;
mod famille;
pub mod gravats;
mod habitat;
mod lettres;
mod lieux;
mod masse;
pub mod matiere;
mod natures;
mod ouvertures;
mod ruine;
mod silhouettes;
mod toits;
mod trousse;
mod usages;
mod vegetation;
mod vocation;

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::affichage::{MURS, Style, TOITS, Teinte};
use beta1_common::batiment::emprise;
use beta1_common::geo::TileId;
use beta1_common::protocol::BATIMENT_EFFONDRE;
use beta1_common::tile::sections::{Building, Place};

use crate::relief::{Maillage, Sol, lineaire};
use detail::Detail;
use etude::{Etude, Lieu};
use famille::Famille;
use gravats::{Eboulis, Gravats};
use vocation::{Choix, Sieges};
pub use vocation::{LieuDit, Vocation};

/// Côté d'un morceau (m) : la tile de 1 km en 4 × 4 (B-02, rendu en morceaux fusionnés).
pub const MORCEAU: f32 = 250.0;
/// Morceaux par tile.
pub const MORCEAUX: usize = 16;
/// Hauteur d'un niveau (m), pour les étages.
const ETAGE: f32 = 3.0;
/// Hauteur maximale du soubassement (m) : au-delà, le bâtiment s'enfonce dans la pente.
const SOCLE_MAX: f32 = 3.0;
/// Enfouissement des murs sous le sol le plus bas (m).
const ENFOUI: f32 = 1.5;
/// Toit plat sous cette hauteur de toit connue (m).
const TOIT_PLAT: f32 = 0.5;

/// Part des pièces allumées la nuit, là où la région a le courant (G-04) : les lampes restées allumées.
pub const ALLUMEES: f32 = 0.18;

/// Code de façade d'un mur, lu par le shader (`facade.wesl`) dans `uv_b` :
/// x = graine du bâtiment (11 bits), plus 2 048 fois les drapeaux ; y = case
/// de la porte, plus 256 fois la gouttière en demi-niveaux (1,5 m, au plus
/// 127) au-dessus du rez-de-chaussée. Chaque composante reste sous 32 768 : interpolée sur le
/// triangle, une valeur constante dérive de quelques millionièmes de sa
/// grandeur ; un code de plusieurs millions changerait d'une unité d'un pixel
/// à l'autre (graine et drapeaux tirés au hasard : du bruit). Le shader arrondit.
pub mod facade {
    /// Le mur porte des fenêtres.
    pub const FENETRES: u32 = 1;
    /// Commerce au rez-de-chaussée : vitrines.
    pub const COMMERCE: u32 = 2;
    /// La porte du bâtiment est sur ce mur, à la case donnée.
    pub const PORTE: u32 = 4;
    /// Vitres soufflées (P-27) : toutes les fenêtres et vitrines brisées.
    pub const BRISEES: u32 = 8;
    /// Pas de porte sur ce mur.
    pub const SANS_PORTE: u32 = 255;

    /// Code `uv_b` d'un mur.
    pub fn code(graine: u64, gouttiere_m: f32, porte: Option<u32>, drapeaux: u32) -> [f32; 2] {
        let demi = (gouttiere_m / 1.5).floor().clamp(0.0, 127.0) as u32;
        let case = porte.map_or(SANS_PORTE, |c| c.min(SANS_PORTE - 1));
        let d = drapeaux | if porte.is_some() { PORTE } else { 0 };
        [((graine & 2047) as u32 + 2048 * d) as f32, (case + 256 * demi) as f32]
    }

    /// Décode un code `uv_b` : graine, gouttière (m, au demi-niveau), case de la porte, drapeaux.
    pub fn decoder(c: [f32; 2]) -> (u32, f32, u32, u32) {
        let (x, y) = (c[0].round() as u32, c[1].round() as u32);
        (x & 2047, (y >> 8) as f32 * 1.5, y & 255, x >> 11)
    }

    /// Couleur des volets d'un bâtiment, parmi les `n` de son style : le tirage de `facade.wesl`,
    /// pour qu'ils n'en changent pas quand on approche.
    pub fn volets(graine: u64, n: usize) -> usize {
        let hache = |x: u32| {
            let v = x.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
            let w = ((v >> ((v >> 28) + 4)) ^ v).wrapping_mul(277_803_737);
            (w >> 22) ^ w
        };
        let h = hache(hache((graine & 2047) as u32) ^ hache(4 * 83_492_791));
        let part = (h & 0xFFFF) as f32 / 65_536.0;
        ((part * n as f32) as usize).min(3).min(n.saturating_sub(1))
    }
}

// Codes de la BD TOPO (`codes::USAGES`), dans l'ordre du format.
const RESIDENTIEL: u8 = 0;
const ANNEXE: u8 = 2;
const COMMERCE: u8 = 3;
const INDUSTRIEL: u8 = 4;
const SPORTIF: u8 = 5;
const RELIGIEUX: u8 = 6;
const AGRICOLE: u8 = 7;

/// Bit de l'état montré : le bâtiment a brûlé (carcasse noircie, P-27).
pub const BRULE: u8 = 4;

/// Matériau principal (premier chiffre du code des fichiers fonciers repris par
/// la BD TOPO ; à vérifier) : murs 1 pierre, 2 meulière, 3 béton, 4 brique,
/// 5 aggloméré, 6 bois ; toits 1 tuile, 2 ardoise, 3 zinc ou tôle, 4 béton.
/// 0, 9 et les codes illisibles : inconnu.
pub fn principal(code: u8) -> Option<u8> {
    let c = if code >= 10 { code / 10 } else { code };
    (1..=8).contains(&c).then_some(c)
}

/// Hachage d'un identifiant (splitmix64) : la graine d'un bâtiment.
pub fn hacher(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Classe d'emprise (P-08) : < 20, < 100, < 500, < 2 000 m², au-delà.
fn classe(a: f32) -> u8 {
    [20.0, 100.0, 500.0, 2000.0].iter().position(|s| a < *s).unwrap_or(4) as u8
}

/// Repli d'une tile : médianes des hauteurs connues (P-08) et matériaux
/// connus, tirés pour les bâtiments qui n'en ont pas (B-02). Ne dépend que du
/// contenu de la tile : même résultat quel que soit l'ordre de génération.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Repli {
    par_classe: BTreeMap<(u8, u8), f32>,
    par_usage: BTreeMap<u8, f32>,
    murs: Vec<u8>,
    toits: Vec<u8>,
}

impl Repli {
    /// Depuis les bâtiments d'une tile.
    pub fn new(bats: &[Building]) -> Repli {
        let mut c: BTreeMap<(u8, u8), Vec<u32>> = BTreeMap::new();
        let mut u: BTreeMap<u8, Vec<u32>> = BTreeMap::new();
        let (mut murs, mut toits) = (Vec::new(), Vec::new());
        for b in bats {
            if let Some(h) = b.height_dm.filter(|h| *h >= 10) {
                c.entry((b.usage1, classe(emprise(b)))).or_default().push(h);
                u.entry(b.usage1).or_default().push(h);
            }
            if let Some((m, t)) = b.materials {
                murs.extend(principal(m).filter(|m| usize::from(*m) < MURS.len()));
                toits.extend(principal(t).filter(|t| usize::from(*t) < TOITS.len()));
            }
        }
        let mediane = |mut v: Vec<u32>| {
            v.sort_unstable();
            (v.len() >= 5).then(|| v[v.len() / 2] as f32 / 10.0)
        };
        Repli {
            par_classe: c.into_iter().filter_map(|(k, v)| Some((k, mediane(v)?))).collect(),
            par_usage: u.into_iter().filter_map(|(k, v)| Some((k, mediane(v)?))).collect(),
            murs,
            toits,
        }
    }

    /// Hauteur à la gouttière (m) : BD TOPO, sinon étages, sinon médiane de la
    /// tile (même usage et classe d'emprise, puis même usage), sinon une constante par usage.
    pub fn hauteur(&self, b: &Building) -> f32 {
        if let Some(h) = b.height_dm.filter(|h| *h >= 10) {
            return h as f32 / 10.0;
        }
        if let Some(e) = b.floors.filter(|e| *e > 0) {
            return e as f32 * ETAGE;
        }
        if let Some(h) = self.par_classe.get(&(b.usage1, classe(emprise(b)))).or_else(|| self.par_usage.get(&b.usage1))
        {
            return *h;
        }
        if b.light {
            return 2.5;
        }
        match b.usage1 {
            RESIDENTIEL | COMMERCE => 7.0,
            ANNEXE => 3.0,
            INDUSTRIEL | SPORTIF => 8.0,
            RELIGIEUX => 12.0,
            AGRICOLE => 6.0,
            _ => 5.0,
        }
    }

    /// Matériaux (murs, toit) : ceux du bâtiment, sinon tirés, toujours les
    /// mêmes, parmi ceux connus de la tile ; 0 si la tile n'en connaît aucun.
    pub fn materiaux(&self, b: &Building, g: u64) -> (u8, u8) {
        let (m, t) = materiaux_connus(b);
        let tirer = |v: &[u8], k: u64| if v.is_empty() { 0 } else { v[(hacher(g ^ k) % v.len() as u64) as usize] };
        (m.unwrap_or_else(|| tirer(&self.murs, 1)), t.unwrap_or_else(|| tirer(&self.toits, 2)))
    }
}

/// Matériaux (murs, toit) que la BD TOPO donne au bâtiment lui-même.
pub(crate) fn materiaux_connus(b: &Building) -> (Option<u8>, Option<u8>) {
    b.materials.map_or((None, None), |(m, t)| {
        (principal(m).filter(|m| usize::from(*m) < MURS.len()), principal(t).filter(|t| usize::from(*t) < TOITS.len()))
    })
}

/// Teinte tirée dans une liste du style, toujours la même pour un bâtiment.
fn teinte(l: &[Teinte], g: u64, k: u64) -> Teinte {
    if l.is_empty() { [128, 128, 128] } else { l[(hacher(g ^ k) % l.len() as u64) as usize] }
}

/// Couleur linéaire, variée de ±13 % par bâtiment.
fn varier(c: [u8; 3], g: u64, k: u64) -> [f32; 4] {
    let f = 0.87 + (hacher(g ^ k) % 100) as f32 / 100.0 * 0.26;
    [lineaire(c[0]) * f, lineaire(c[1]) * f, lineaire(c[2]) * f, 1.0]
}

/// Emprise (m²) et hauteur (m) à partir desquelles un bâtiment se voit au-delà de 7 km.
const EMPRISE_LOIN: f32 = 100.0;
const HAUTEUR_LOIN: f32 = 12.0;

/// Bâtiment gardé au loin : ni construction légère, et assez grand ou assez
/// haut pour compter dans le paysage (immeubles, fermes, églises, hangars) ;
/// les annexes et les abris disparaissent.
fn lointain(b: &Building, repli: &Repli) -> bool {
    !b.light && (emprise(b) >= EMPRISE_LOIN || repli.hauteur(b) >= HAUTEUR_LOIN)
}

/// Morceau (0..16, ligne 0 au sud) d'un bâtiment : celui de son premier point.
pub fn morceau(b: &Building) -> usize {
    let p = b.polygons.first().and_then(|p| p.first()).and_then(|r| r.first()).copied().unwrap_or([0.0, 0.0]);
    let q = |x: f32| (((x + 500.0) / MORCEAU) as i32).clamp(0, 3) as usize;
    q(p[1]) * 4 + q(p[0])
}

/// Écart (m) sous lequel deux bâtiments se touchent.
const MITOYEN: f32 = 0.6;

/// Paires de bâtiments voisins (`i`, `j`), dans les deux sens, triées : celles dont les boîtes se
/// touchent, à [`MITOYEN`] près. Un balayage d'ouest en est ne compare que ceux qui se recouvrent.
fn voisinage(bats: &[Building]) -> Vec<(u32, u32)> {
    let mut boites: Vec<([f32; 4], u32)> = Vec::with_capacity(bats.len());
    for (k, b) in bats.iter().enumerate() {
        let points = b.polygons.iter().filter_map(|p| p.first()).flatten();
        let [x0, x1, y0, y1] = points.fold([f32::MAX, f32::MIN, f32::MAX, f32::MIN], |[a, b, c, d], p| {
            [a.min(p[0]), b.max(p[0]), c.min(p[1]), d.max(p[1])]
        });
        if x0 <= x1 {
            boites.push(([x0, x1 + MITOYEN, y0, y1 + MITOYEN], k as u32));
        }
    }
    boites.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]).then(a.1.cmp(&b.1)));
    let mut out = Vec::new();
    for (k, (a, i)) in boites.iter().enumerate() {
        for (b, j) in boites[k + 1..].iter().take_while(|(b, _)| b[0] <= a[1]) {
            if a[2] <= b[3] && b[2] <= a[3] {
                out.extend([(*i, *j), (*j, *i)]);
            }
        }
    }
    out.sort_unstable();
    out
}

/// D'où un bâtiment se montre en détail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Portee {
    /// Centre de l'emprise (m, repère de la tile).
    pub centre: [f32; 2],
    /// Rayon de l'emprise (m).
    pub rayon: f32,
    /// Portée (m) à partir du bord de l'emprise, au réglage ordinaire : un hangar se détaille de
    /// plus loin qu'une remise, une église de plus loin encore.
    pub portee: f32,
}

/// Portées ordinaires (m) d'un bâtiment, et d'un édifice remarquable.
const PORTEE: f32 = 300.0;
const PORTEE_EDIFICE: f32 = 1200.0;

/// Portée d'un édifice haut de `h` m.
fn portee_d_edifice(h: f32) -> f32 {
    PORTEE_EDIFICE * (h / 15.0).clamp(0.7, 2.0)
}

fn portee(b: &Building, repli: &Repli) -> Portee {
    let r = b.polygons.iter().filter_map(|p| p.first()).flatten();
    let n = r.clone().count().max(1) as f32;
    let centre = r.clone().fold([0.0, 0.0], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n]);
    let rayon = r.map(|p| (p[0] - centre[0]).hypot(p[1] - centre[1])).fold(0.0, f32::max);
    let portee = if Famille::de_nature(b.nature).is_some_and(Famille::remarquable) {
        portee_d_edifice(repli.hauteur(b))
    } else {
        PORTEE * (emprise(b).sqrt() / 12.0).clamp(0.6, 1.6)
    };
    Portee { centre, rayon, portee }
}

/// Bâtiments d'une tile, prêts à mailler morceau par morceau.
#[derive(Debug, Clone)]
pub struct Bati {
    /// Bâtiments de la tile.
    pub bats: Vec<Building>,
    /// Repli de la tile.
    pub repli: Repli,
    /// Indices des bâtiments de chaque morceau.
    pub morceaux: [Vec<u32>; MORCEAUX],
    /// Portée du détail de chaque bâtiment.
    pub portees: Vec<Portee>,
    /// La plus grande de ces portées.
    pub portee_max: f32,
    /// Paires de voisins, triées.
    voisins: Vec<(u32, u32)>,
    /// Bâtiments des lieux à occuper.
    sieges: Sieges,
    /// Bâtiments habillés par un monument, croissants : son modèle les remplace tant qu'ils sont debout.
    habilles: Vec<u32>,
}

/// Ce que montre un morceau.
#[derive(Debug, Clone, Copy, Default)]
pub struct Montre<'a> {
    /// Le bâti lointain seul ([`lointain`]).
    pub loin: bool,
    /// État de chaque bâtiment de la tile ; vide : tous intacts.
    pub etats: &'a [u8],
    /// Bâtiments montrés en détail, absents du morceau ; triés.
    pub sauf: &'a [u32],
    /// Gravats des bâtiments effondrés du morceau ([`Bati::gravats`]) ; de loin, sans.
    pub gravats: Option<&'a BTreeMap<u32, Gravats>>,
}

impl Bati {
    /// Depuis les bâtiments d'une tile.
    pub fn new(bats: Vec<Building>) -> Bati {
        let repli = Repli::new(&bats);
        let mut morceaux: [Vec<u32>; MORCEAUX] = Default::default();
        for (k, b) in bats.iter().enumerate() {
            morceaux[morceau(b)].push(k as u32);
        }
        let portees: Vec<Portee> = bats.iter().map(|b| portee(b, &repli)).collect();
        let portee_max = portees.iter().map(|p| p.portee).fold(0.0, f32::max);
        let (voisins, sieges, habilles) = (voisinage(&bats), Sieges::default(), Vec::new());
        Bati { bats, repli, morceaux, portees, portee_max, voisins, sieges, habilles }
    }

    /// Reconnaît les bâtiments qu'un monument habille (B-02), d'après leurs identifiants.
    pub fn avec_monuments(mut self, ids: &BTreeSet<u64>) -> Bati {
        self.habilles = (0u32..).zip(&self.bats).filter(|(_, b)| ids.contains(&b.id)).map(|(i, _)| i).collect();
        self
    }

    /// Bâtiments habillés par un monument, croissants.
    pub fn habilles(&self) -> &[u32] {
        &self.habilles
    }

    /// Un monument se montre à la place du bâtiment `i`, dans cet état : effondré, il laisse ses gravats comme un autre.
    pub fn habille(&self, i: u32, etat: u8) -> bool {
        etat & 3 != BATIMENT_EFFONDRE && self.habilles.binary_search(&i).is_ok()
    }

    /// Reconnaît les bâtiments des lieux à occuper : ses mairies parmi les emprises `places` de la tile, les autres
    /// d'après les `lieux` de la carte qui y sont. Un monument garde son modèle : les reconnaître d'abord
    /// ([`Bati::avec_monuments`]).
    pub fn avec_lieux(mut self, places: &[Place], lieux: &[LieuDit]) -> Bati {
        let choix = Choix { bats: &self.bats, portees: &self.portees, habilles: &self.habilles, places };
        self.sieges = Sieges::choisir(&choix, lieux);
        for i in self.sieges.rangs().filter(|i| self.sieges.vocation(*i) != Some(Vocation::Mairie)) {
            let h = self.repli.hauteur(&self.bats[i as usize]);
            let p = &mut self.portees[i as usize].portee;
            *p = p.max(portee_d_edifice(h));
            self.portee_max = self.portee_max.max(*p);
        }
        self
    }

    /// Un bâtiment seul qui sert un lieu : celui de l'encyclopédie.
    pub fn avec_vocation(self, v: Option<Vocation>) -> Bati {
        Bati { sieges: v.map(Sieges::seul).unwrap_or_default(), ..self }
    }

    /// Ce qu'est le bâtiment `i` : son nom, et le bâtiment type de l'encyclopédie qui lui ressemble ([`Famille::fiche`]).
    pub fn genre(&self, i: u32, sol: &Sol, style: &Style) -> Option<(&'static str, &'static str)> {
        self.etudier(i, sol, style).first().map(|e| e.f.fiche())
    }

    /// Le bâtiment `i` est une mairie.
    pub fn est_mairie(&self, i: u32) -> bool {
        self.sieges.vocation(i) == Some(Vocation::Mairie)
    }

    /// Place, dans la tile, du lieu à occuper que sert le bâtiment `i`.
    pub fn lieu(&self, i: u32) -> Option<[f32; 2]> {
        self.sieges.lieu(i)
    }

    /// Le bâtiment qui sert le lieu placé en `pos`.
    pub fn du_lieu(&self, pos: [f32; 2]) -> Option<u32> {
        self.sieges.de(pos)
    }

    /// Où se plante le mât d'un lieu sur le toit de son bâtiment `i`, debout (m, repère de la tile).
    pub fn pied_du_mat(&self, i: u32, sol: &Sol, style: &Style) -> Option<[f32; 3]> {
        let etudes = self.etudier(i, sol, style);
        let e = etudes.iter().max_by(|a, b| a.b.surface().total_cmp(&b.b.surface()))?;
        Some(lieux::pied_du_mat(&e.b, &e.t))
    }

    /// Bâtiment gardé au loin : assez grand ([`lointain`]), ou un lieu à occuper.
    pub fn lointain(&self, i: u32) -> bool {
        self.sieges.vocation(i).is_some() || lointain(&self.bats[i as usize], &self.repli)
    }

    /// Étude du bâtiment `i`, une par emprise.
    fn etudier<'a>(&'a self, i: u32, sol: &'a Sol, style: &'a Style) -> Vec<Etude<'a>> {
        let lieu = Lieu { repli: &self.repli, sol, style };
        let debut = self.voisins.partition_point(|v| v.0 < i);
        let autres = self.voisins[debut..].iter().take_while(|v| v.0 == i).map(|v| &self.bats[v.1 as usize]);
        lieu.etudier(&self.bats[i as usize], &lieu.voisins(autres), self.sieges.vocation(i))
    }

    /// Maillage du morceau `k`, aux teintes de `style`.
    pub fn mailler(&self, k: usize, sol: &Sol, style: &Style, montre: &Montre<'_>) -> Maillage {
        let liste = self.morceaux.get(k).map_or(&[][..], |v| &v[..]);
        let visibles = liste.iter().filter(|i| montre.sauf.binary_search(i).is_err());
        let visibles = visibles.filter(|i| !montre.loin || self.lointain(**i));
        let etat = |i: u32| montre.etats.get(i as usize).copied().unwrap_or(0);
        let visibles = visibles.filter(|i| !self.habille(**i, etat(**i)));
        let au_sol = |i: &u32| montre.gravats.is_some_and(|g| g.contains_key(i));
        let (ruines, debout): (Vec<u32>, Vec<u32>) = visibles.copied().partition(au_sol);
        let mut m = self.mailler_ces(debout.into_iter().map(|i| (i, etat(i))), sol, style);
        for (i, g) in ruines.iter().filter_map(|i| Some((*i, montre.gravats?.get(i)?))) {
            m.joindre(g.degager(self.mailler_ces([(i, etat(i))].into_iter(), sol, style)));
            if let Some(e) = self.etudier(i, sol, style).first() {
                g.etaler(&mut m, &self.bats[i as usize], sol, ruine::gravats(e, etat(i)));
            }
        }
        m
    }

    /// Gravats des bâtiments effondrés du morceau `k` de la tile `tile`, par rang ; `etats` : l'état
    /// de chaque bâtiment (vide : tous intacts).
    pub fn gravats(&self, k: usize, tile: TileId, etats: &[u8], eboulis: &Eboulis) -> BTreeMap<u32, Gravats> {
        let effondre = |i: &&u32| etats.get(**i as usize).is_some_and(|e| e & 3 == BATIMENT_EFFONDRE);
        let liste = self.morceaux.get(k).map_or(&[][..], |v| &v[..]);
        liste.iter().filter(effondre).map(|&i| (i, eboulis.gravats(tile, &self.bats, i))).collect()
    }

    /// Maillage des bâtiments donnés (indice, état), vus de loin. L'état suit le souffle (P-27,
    /// `beta1_common::protocol::BATIMENT_*`) : intact, vitres soufflées, éventré, effondré, plus
    /// [`BRULE`].
    pub fn mailler_ces(&self, liste: impl Iterator<Item = (u32, u8)>, sol: &Sol, style: &Style) -> Maillage {
        let mut m = Maillage::default();
        for (i, etat) in liste {
            for e in self.etudier(i, sol, style) {
                if detail::montrable(etat) { masse::masse(&mut m, &e, etat) } else { ruine::ruine(&mut m, &e, etat) }
            }
        }
        m
    }

    /// Le bâtiment `i` vu de près, dans un état [`detail::montrable`].
    pub fn detailler(&self, i: u32, sol: &Sol, style: &Style, etat: u8) -> Detail {
        detail::detailler(&self.etudier(i, sol, style), etat)
    }

    /// Centre de chaque bâtiment (m, repère de la tile).
    pub fn centres(&self) -> Vec<[f32; 2]> {
        self.portees.iter().map(|p| p.centre).collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::affichage::{Affichage, Contenu, DEFAUT};
    use beta1_common::tile::relief::Nodes;

    /// Affichage d'essai : un style par défaut, une teinte par matériau.
    pub fn affichage() -> Affichage {
        avec_lieux(Vec::new())
    }

    /// Le même, qui décrit ces catégories de lieux.
    pub fn avec_lieux(lieux: Vec<beta1_common::affichage::lieux::CategorieLieux>) -> Affichage {
        Affichage::new(contenu(lieux)).unwrap_or_else(|_| panic!())
    }

    /// Le contenu de cet affichage.
    pub fn contenu(lieux: Vec<beta1_common::affichage::lieux::CategorieLieux>) -> Contenu {
        let s = Style {
            id: DEFAUT.into(),
            departements: Vec::new(),
            murs: [0u8, 1, 2, 3, 4, 5, 6].map(|k| vec![[k * 20, 0, 0]]),
            toits: [0u8, 1, 2, 3, 4].map(|k| vec![[0, k * 20, 0]]),
            facade: Default::default(),
            habitat: Default::default(),
        };
        Contenu {
            styles: vec![s],
            modeles: Vec::new(),
            marquage: Default::default(),
            grands_ouvrages: Vec::new(),
            monuments: Vec::new(),
            mobilier: Vec::new(),
            civils: None,
            lieux,
            sieges: Vec::new(),
            bruits: Vec::new(),
            saisons: Vec::new(),
            signes: Vec::new(),
            tutoriels: crate::tutoriels::tests::exemples(),
        }
    }

    pub(crate) fn style() -> Style {
        affichage().style("D029").clone()
    }

    /// Sol plat, à `z_cm` (cm).
    pub fn plat_a(z_cm: i32) -> Sol {
        let mut r = Nodes::new(2);
        r.cm.iter_mut().for_each(|v| *v = z_cm);
        Sol::new(&r, None).unwrap_or_else(|| panic!())
    }

    /// Maison de brique et d'ardoise, haute de 9 m.
    pub fn bat(id: u64, ext: Vec<[f32; 2]>) -> Building {
        Building {
            id,
            nature: 0,
            usage1: RESIDENTIEL,
            usage2: 254,
            light: false,
            height_dm: Some(90),
            floors: None,
            dwellings: None,
            roof_dm: None,
            materials: Some((4, 2)),
            door: None,
            polygons: vec![vec![ext]],
        }
    }

    /// Contour d'un rectangle, en sens direct.
    pub fn rect(x: f32, y: f32, l: f32, w: f32) -> Vec<[f32; 2]> {
        vec![[x, y], [x + l, y], [x + l, y + w], [x, y + w]]
    }

    /// Un bâtiment seul, vu de loin.
    fn seul(b: &Building, sol: &Sol, etat: u8) -> Maillage {
        Bati::new(vec![b.clone()]).mailler_ces([(0, etat)].into_iter(), sol, &style())
    }

    fn zmax(m: &Maillage) -> f32 {
        m.positions.iter().map(|p| p[2]).fold(f32::MIN, f32::max)
    }

    #[test]
    fn batiments_types_de_l_encyclopedie() {
        let (sol, style) = (plat_a(0), style());
        for e in crate::exemples::BATIMENTS {
            let (b, vocation, _) = crate::exemples::batiment(e.id).unwrap_or_else(|| panic!("{}", e.id));
            let bati = Bati::new(vec![b]).avec_vocation(vocation);
            let famille = bati.etudier(0, &sol, &style)[0].f;
            assert_eq!(famille == Famille::Mairie, e.id == "mairie", "{}", e.id);
            assert_eq!(
                matches!(famille, Famille::Lieu(_)),
                vocation.is_some_and(|v| v != Vocation::Mairie),
                "{}",
                e.id
            );
            assert!(vocation.is_none() || famille.fiche().1 == e.id, "{}", e.id);
            assert!(!bati.detailler(0, &sol, &style, 0).plein.positions.is_empty(), "{} : sans maillage", e.id);
        }
    }

    #[test]
    fn codes_et_hachage() {
        assert_eq!(principal(4), Some(4));
        assert_eq!(principal(41), Some(4));
        assert_eq!(principal(0), None);
        assert_eq!(principal(9), None);
        assert_eq!(principal(255), None);
        assert_eq!(hacher(1), hacher(1));
        assert_ne!(hacher(1), hacher(2));
        assert_eq!(classe(10.0), 0);
        assert_eq!(classe(3000.0), 4);
    }

    #[test]
    fn souffle_vitres_toit_gravats() {
        let sol = plat_a(1000);
        let mut b = bat(1, rect(0.0, 0.0, 20.0, 10.0));
        b.roof_dm = Some(40);
        let maille = |etat| seul(&b, &sol, etat);
        let (intact, vitres, eventre, effondre) = (maille(0), maille(1), maille(2), maille(3));
        // Vitres soufflées : la même géométrie, le drapeau des vitres brisées sur les murs.
        assert_eq!(intact.positions, vitres.positions);
        let brisees = |m: &Maillage| m.uv_b.iter().any(|c| facade::decoder(*c).3 & facade::BRISEES != 0);
        assert!(!brisees(&intact) && brisees(&vitres) && brisees(&eventre));
        // Éventré : pignons debout, plus de pente de toit, l'intérieur noirci 2,5 m sous la gouttière.
        assert!((zmax(&eventre) - zmax(&intact)).abs() < 1e-3);
        assert!(eventre.normales.iter().all(|n| n[2] < 1e-3 || n[2] > 0.999));
        assert!(eventre.positions.iter().any(|p| (p[2] - (10.0 + 9.0 - 2.5)).abs() < 1e-3));
        // Effondré : un tas bas, aucun point au-dessus de 2,5 m + le tas.
        assert!(zmax(&effondre) < 10.0 + 2.5 + 0.3 + 6.0 + 1e-3);
        assert!(zmax(&effondre) < zmax(&intact) - 5.0);
        assert!(!brisees(&effondre));
    }

    #[test]
    fn gravats_au_sol_et_cases_degagees() {
        let (sol, style, t) = (plat_a(1000), style(), TileId { ix: 146, iy: 6837 });
        let bati = Bati::new(vec![bat(1, rect(0.0, 0.0, 20.0, 10.0)), bat(2, rect(40.0, 0.0, 20.0, 10.0))]);
        let etats = [BATIMENT_EFFONDRE | BRULE, 2];
        let maille = |eboulis: &Eboulis| {
            let g = bati.gravats(10, t, &etats, eboulis);
            (bati.mailler(10, &sol, &style, &Montre { etats: &etats, gravats: Some(&g), ..Montre::default() }), g)
        };
        let ouest = |m: &Maillage| m.positions.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        // Le seul effondré, sur son emprise et une case autour (30 % de 9 m).
        let mut eboulis = Eboulis { etalement: Some(0.3), ..Eboulis::default() };
        let (m, g) = maille(&eboulis);
        assert_eq!(g.keys().copied().collect::<Vec<_>>(), [0]);
        assert_eq!((g[&0].cases.len(), ouest(&m)), (12 * 7, -2.0));
        // Tout dégagé : il ne reste que l'autre bâtiment.
        let cases = beta1_common::protocol::Plages::depuis(g[&0].cases.iter().map(|c| c.1));
        eboulis.degagees = std::sync::Arc::new([(t, cases)].into());
        assert!(ouest(&maille(&eboulis).0) > 39.0);
        // Sans règle au catalogue : le tas de la ruine seul.
        assert!(ouest(&maille(&Eboulis::default()).0) >= -1e-3);
    }

    /// Un monument remplace le bâtiment qu'il habille ; effondré, ses gravats paraissent.
    #[test]
    fn batiment_habille_par_un_monument() {
        let (sol, style) = (plat_a(1000), style());
        let bats = || vec![bat(1, rect(0.0, 0.0, 20.0, 10.0)), bat(2, rect(40.0, 0.0, 20.0, 10.0))];
        let bati = Bati::new(bats()).avec_monuments(&[1, 9].into());
        assert_eq!(bati.habilles(), [0]);
        let maille = |b: &Bati, etats: &[u8]| b.mailler(10, &sol, &style, &Montre { etats, ..Montre::default() });
        let ouest = |m: &Maillage| m.positions.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        assert!(ouest(&maille(&bati, &[])) > 39.0 && ouest(&maille(&bati, &[2, 0])) > 39.0);
        let effondre = [BATIMENT_EFFONDRE | BRULE, 0];
        assert_eq!(maille(&bati, &effondre).positions, maille(&Bati::new(bats()), &effondre).positions);
    }

    #[test]
    fn maison_a_deux_pans() {
        let sol = plat_a(1000);
        let mut b = bat(1, rect(0.0, 0.0, 20.0, 10.0));
        b.roof_dm = Some(40);
        let m = seul(&b, &sol, 0);
        assert_eq!(m.positions.len(), m.normales.len());
        assert_eq!(m.positions.len(), m.couleurs.len());
        assert_eq!(m.indices.len() % 3, 0);
        // Gouttière à 10 + 9 m, faîtage 4 m plus haut ; murs enfouis de 1,5 m.
        let toit = 10.0 + 9.0 + 4.0;
        assert!((zmax(&m) - toit).abs() < 1e-3, "{}", zmax(&m));
        assert!(m.positions.iter().all(|p| p[2] >= 10.0 - ENFOUI - 1e-3));
        // Normales unitaires ; faces du toit tournées vers le haut.
        for (p, n) in m.positions.iter().zip(&m.normales) {
            assert!(((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() - 1.0).abs() < 1e-3);
            if p[2] > 19.5 {
                assert!(n[2] >= -1e-3);
            }
        }
        // Teintes du style, passées : murs de brique (rouge), toit d'ardoise (vert, taché de mousse).
        for (n, c) in m.normales.iter().zip(&m.couleurs) {
            if n[2].abs() < 1e-3 {
                assert!(c[0] > 5.0 * c[1] && c[1] == c[2], "{c:?}");
            } else if n[2] > 0.1 {
                assert!(c[1] > c[0] && c[1] > c[2], "{c:?}");
            }
        }
        // Triangles des murs tournés vers l'extérieur (le centre est en 10, 5).
        for t in m.indices.as_chunks::<3>().0 {
            let n = m.normales[t[0] as usize];
            if n[2].abs() < 1e-3 {
                let p = m.positions[t[0] as usize];
                let vers = [p[0] - 10.0, p[1] - 5.0];
                assert!(n[0] * vers[0] + n[1] * vers[1] > 0.0, "{p:?} {n:?}");
            }
        }
    }

    #[test]
    fn repere_et_code_de_facade() {
        let c = facade::code(0x1234_5678, 9.0, Some(2), facade::FENETRES);
        assert_eq!(facade::decoder(c), (0x678, 9.0, 2, facade::FENETRES | facade::PORTE));
        let haut = facade::code(u64::MAX, 800.0, None, 7);
        assert_eq!(facade::decoder(haut), (2047, 190.5, facade::SANS_PORTE, 7));
        assert!(haut[0] < 32768.0 && haut[1] < 32768.0);
        let sol = plat_a(0);
        let mut b = bat(3, rect(0.0, 0.0, 20.0, 10.0));
        // Porte sur la première arête (0, 0) → (20, 0), à 5 m.
        b.door = Some((0, 40));
        let m = seul(&b, &sol, 0);
        assert_eq!((m.uv.len(), m.uv_b.len()), (m.positions.len(), m.positions.len()));
        let mut portes = 0;
        for ((p, n), (uv, code)) in m.positions.iter().zip(&m.normales).zip(m.uv.iter().zip(&m.uv_b)) {
            if n[2].abs() > 1e-3 {
                continue;
            }
            let (_, gouttiere, case, d) = facade::decoder(*code);
            assert!(d & facade::FENETRES != 0 && (gouttiere - 9.0).abs() < 1.5);
            // Trois niveaux de 2,9 m depuis le rez-de-chaussée (sol plat à 0 m), travées entières.
            assert!((uv[1] - p[2] / 2.9).abs() < 1e-4);
            if d & facade::PORTE != 0 {
                // 20 m : 7 travées ; 5 m depuis le coin → case 1.
                assert_eq!((case, p[1].abs() < 1e-3), (1, true));
                portes += 1;
            }
        }
        assert_eq!(portes, 4, "les quatre sommets du mur de la porte");
    }

    #[test]
    fn toit_plat_et_cour() {
        let sol = plat_a(0);
        let mut b = bat(2, rect(-50.0, -50.0, 40.0, 40.0));
        // Toit de béton et cour au milieu.
        b.materials = Some((3, 4));
        b.polygons[0].push(rect(-40.0, -40.0, 20.0, 20.0).into_iter().rev().collect());
        let m = seul(&b, &sol, 0);
        assert!((zmax(&m) - 9.0).abs() < 1e-3);
        // Aire du toit = 1 600 - 400 m².
        let mut a = 0.0;
        for t in m.indices.as_chunks::<3>().0 {
            let [p, q, s] = [0, 1, 2].map(|k| m.positions[t[k] as usize]);
            if m.normales[t[0] as usize][2] > 0.99 {
                a += ((q[0] - p[0]) * (s[1] - p[1]) - (q[1] - p[1]) * (s[0] - p[0])) / 2.0;
            }
        }
        assert!((a - 1200.0).abs() < 0.5, "{a}");
    }

    #[test]
    fn volets_tires_comme_le_shader() {
        // Toutes les couleurs servent, à peu près autant ; une seule couleur, ou aucune.
        let mut n = [0; 3];
        (0..2048).for_each(|g| n[facade::volets(g, 3)] += 1);
        assert!(n.iter().all(|k| (560..810).contains(k)), "{n:?}");
        assert_eq!((facade::volets(7, 1), facade::volets(7, 0)), (0, 0));
        assert_eq!(facade::volets(5, 3), facade::volets(5 + 2048, 3), "onze bits de graine, comme le code du mur");
    }

    #[test]
    fn repli_et_morceaux() {
        let mut bats: Vec<Building> = (0..6).map(|k| bat(k, rect(k as f32 * 30.0, 0.0, 10.0, 8.0))).collect();
        for (k, b) in bats.iter_mut().enumerate() {
            b.height_dm = Some(60 + 10 * k as u32);
        }
        let mut sans = bat(9, rect(-400.0, 300.0, 10.0, 8.0));
        sans.height_dm = None;
        sans.materials = None;
        bats.push(sans.clone());
        let r = Repli::new(&bats);
        // Médiane des six hauteurs connues de la même classe : 9 m.
        assert!((r.hauteur(&sans) - 9.0).abs() < 1e-3);
        sans.floors = Some(4);
        assert!((r.hauteur(&sans) - 12.0).abs() < 1e-3);
        // Matériaux tirés parmi ceux de la tile : brique et ardoise.
        assert_eq!(r.materiaux(&sans, 123), (4, 2));
        assert_eq!(Repli::default().materiaux(&sans, 123), (0, 0));
        let bati = Bati::new(bats);
        assert_eq!(bati.morceaux.iter().map(Vec::len).sum::<usize>(), 7);
        assert_eq!(morceau(&sans), 3 * 4);
        assert_eq!(bati.morceaux[2 * 4 + 2].len(), 6);
        let sol = plat_a(0);
        let tout = bati.mailler(10, &sol, &style(), &Montre::default());
        assert!(!tout.indices.is_empty());
        assert!(bati.mailler(0, &sol, &style(), &Montre::default()).indices.is_empty());
        // Un bâtiment montré en détail quitte son morceau.
        let sauf = bati.mailler(10, &sol, &style(), &Montre { sauf: &[2], ..Montre::default() });
        assert!(sauf.indices.len() < tout.indices.len());
    }

    #[test]
    fn bati_lointain() {
        let r = Repli::default();
        let mut petit = bat(1, rect(0.0, 0.0, 8.0, 8.0));
        petit.height_dm = Some(60);
        assert!(!lointain(&petit, &r), "abri de 64 m² et 6 m : écarté");
        let mut haut = petit.clone();
        haut.height_dm = Some(150);
        assert!(lointain(&haut, &r), "tour de 15 m : gardée");
        let grand = bat(2, rect(0.0, 0.0, 12.0, 10.0));
        assert!(lointain(&grand, &r), "120 m² : gardé");
        let mut hangar = grand.clone();
        hangar.light = true;
        assert!(!lointain(&hangar, &r), "construction légère : écartée");
        // Au loin, le morceau ne garde que le grand bâtiment.
        let mut bats = vec![petit, grand];
        bats[1].polygons = vec![vec![rect(20.0, 0.0, 12.0, 10.0)]];
        let bati = Bati::new(bats);
        let k = morceau(&bati.bats[0]);
        assert_eq!(k, morceau(&bati.bats[1]));
        let sol = plat_a(0);
        let maille = |loin| bati.mailler(k, &sol, &style(), &Montre { loin, ..Montre::default() });
        let (pres, loin) = (maille(false), maille(true));
        assert!(!loin.indices.is_empty() && loin.indices.len() < pres.indices.len());
    }

    #[test]
    fn voisins_et_portees() {
        let maison = |id, x| bat(id, rect(x, 0.0, 6.0, 9.0));
        let mut eglise = bat(4, rect(100.0, 0.0, 30.0, 12.0));
        eglise.nature = 2;
        let bati = Bati::new(vec![maison(1, 12.0), maison(2, 0.0), maison(3, 6.2), eglise]);
        assert_eq!(bati.voisins, [(0, 2), (1, 2), (2, 0), (2, 1)]);
        let p = &bati.portees;
        assert!((p[0].centre[0] - 15.0).abs() < 1e-3 && (p[0].rayon - 5.408).abs() < 1e-2);
        assert!(p[3].portee > 2.0 * p[0].portee, "une église se détaille de plus loin");
    }

    #[test]
    fn de_pres_et_de_loin_meme_hauteur() {
        let sol = plat_a(1000);
        for (l, w) in [(12.0, 9.0), (20.0, 10.0), (9.0, 14.0)] {
            let mut b = bat(5, rect(0.0, 0.0, l, w));
            b.roof_dm = Some(40);
            let bati = Bati::new(vec![b.clone()]);
            let (loin, pres) = (seul(&b, &sol, 0), bati.detailler(0, &sol, &style(), 0));
            // Souches et faîtières dépassent seules du toit vu de loin.
            let ecart = zmax(&pres.plein) - zmax(&loin);
            assert!((-0.05..2.5).contains(&ecart), "{l} × {w} : {ecart}");
        }
    }

    /// Un lieu à occuper a la même silhouette de près et de loin, et son mât est planté sur son toit.
    #[test]
    fn lieux_de_pres_et_de_loin() {
        let (sol, st) = (plat_a(1000), style());
        // De brique sous un toit, de béton sous une terrasse : une mairie a deux modèles.
        let materiaux = [(4, 2), (3, 4)];
        for (v, m) in Vocation::TOUTES.into_iter().flat_map(|v| materiaux.map(|m| (v, m))) {
            for (l, w) in [(9.0, 7.0), (34.0, 20.0)] {
                let b = Building { materials: Some(m), ..bat(5, rect(0.0, 0.0, l, w)) };
                let bati = Bati::new(vec![b]).avec_vocation(Some(v));
                assert_eq!(bati.etudier(0, &sol, &st)[0].f.vocation(), Some(v));
                let loin = bati.mailler_ces([(0, 0)].into_iter(), &sol, &st);
                let pres = bati.detailler(0, &sol, &st, 0);
                let (zl, zp) = (zmax(&loin), zmax(&pres.plein));
                assert!((zl - zp).abs() < 1.5 && zl > 10.0 + 9.0 + 3.0, "{v:?} {l} × {w} : {zl} de loin, {zp} de près");
                assert!(loin.indices.len() < pres.plein.indices.len() && loin.indices.len() / 3 < 12_000, "{v:?}");
                let n = loin.positions.len();
                assert_eq!([loin.normales.len(), loin.couleurs.len(), loin.uv.len(), loin.uv_b.len()], [n; 4]);
                // La matière se relit en couche de toit.
                assert!(loin.couleurs.iter().all(|c| (0.0..1.0).contains(&c[3])), "{v:?}");
                let [x, y, z] = bati.pied_du_mat(0, &sol, &st).unwrap();
                assert!(x > 0.0 && x < l && y > 0.0 && y < w && (18.9..32.0).contains(&z), "{v:?} : {x} {y} {z}");
                // Effondré, il n'en reste qu'un tas.
                assert!(zmax(&bati.mailler_ces([(0, 3)].into_iter(), &sol, &st)) < zl - 5.0, "{v:?}");
            }
        }
    }

    /// Le phare garde sa tour et sa lanterne, le moulin ses ailes.
    #[test]
    fn phare_et_moulin_de_loin() {
        let sol = plat_a(0);
        let large = |m: &Maillage, z: std::ops::Range<f32>| {
            let c = |k: usize| m.positions.iter().map(|p| p[k]).sum::<f32>() / m.positions.len() as f32;
            let (x, y) = (c(0), c(1));
            let points = m.positions.iter().filter(|p| z.contains(&p[2]));
            points.map(|p| (p[0] - x).hypot(p[1] - y)).fold(0.0f32, f32::max)
        };
        let mut vus = Vec::new();
        for id in ["phare", "moulin"] {
            let (b, ..) = crate::exemples::batiment(id).unwrap_or_else(|| panic!("{id}"));
            let (loin, pres) = (seul(&b, &sol, 0), Bati::new(vec![b]).detailler(0, &sol, &style(), 0));
            let ecart = zmax(&pres.plein) - zmax(&loin);
            assert!((-0.2..2.5).contains(&ecart), "{id} : {ecart}");
            vus.push(loin);
        }
        let (pied, lanterne) = (large(&vus[0], -9.0..2.0), large(&vus[0], 21.0..30.0));
        assert!(lanterne > 0.8 && lanterne < 0.8 * pied, "phare : {pied} m au pied, {lanterne} m en haut");
        let (fut, ailes) = (large(&vus[1], -9.0..1.0), large(&vus[1], 9.0..20.0));
        assert!(ailes > 1.2 * fut, "moulin : {fut} m au pied, {ailes} m d'ailes");
    }
}
