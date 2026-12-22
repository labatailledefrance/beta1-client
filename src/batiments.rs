//! Bâtiments des tiles (B-02, P-08), en logique pure : hauteur et matériaux,
//! forme du toit, maillage par morceaux de 250 m. Porté de P-26
//! (`client/scene.rs`) et de P-08 (`batiment.rs`), sans les monuments écrits
//! à la main.
//!
//! Rien n'est stocké : la tile donne l'emprise et quelques attributs de la
//! BD TOPO, le client en tire le maillage au chargement, toujours le même
//! (graine = identifiant du bâtiment). Comme un `helm template` : les values
//! viennent de la tile, le template est ici.
//!
//! Teintes : style régional du département de la tile (B-02), reçu du
//! serveur dans l'affichage (`beta1_common::affichage`), une teinte tirée par
//! bâtiment et par matériau ; fenêtres, portes et vitrines dessinées par le shader
//! ([`facade`]).
//!
//! Les bâtiments sont opaques et rien ne montre ce qu'ils cachent (C-06) : ni transparence, ni
//! silhouette d'unité ou de zombie ; on déplace la caméra pour voir.

use std::collections::BTreeMap;

use beta1_common::affichage::{MURS, Style, TOITS, Teinte};
use beta1_common::tile::sections::Building;

use crate::grain;
use crate::relief::{Maillage, Sol, lineaire};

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
}

// Codes de la BD TOPO (`codes::USAGES`, `codes::BUILDING_NATURES`), dans l'ordre du format.
const RESIDENTIEL: u8 = 0;
const INDIFFERENCIE: u8 = 1;
const ANNEXE: u8 = 2;
const COMMERCE: u8 = 3;
const INDUSTRIEL: u8 = 4;
const SPORTIF: u8 = 5;
const RELIGIEUX: u8 = 6;
const AGRICOLE: u8 = 7;
const SILO: u8 = 6;
const TOUR: u8 = 8;
const FORT: u8 = 11;
const PHARE: u8 = 14;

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

/// Aire (m²) d'un anneau.
fn aire(r: &[[f32; 2]]) -> f32 {
    signee(r).abs()
}

/// Aire signée (positive : sens direct).
fn signee(r: &[[f32; 2]]) -> f32 {
    let n = r.len();
    (0..n).map(|k| r[k][0] * r[(k + 1) % n][1] - r[(k + 1) % n][0] * r[k][1]).sum::<f32>() / 2.0
}

/// Aire de l'emprise extérieure d'un bâtiment (m²) : le calcul du serveur.
use beta1_common::batiment::{emprise, point_de_porte};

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
        let (m, t) = b.materials.map_or((None, None), |(m, t)| {
            (
                principal(m).filter(|m| usize::from(*m) < MURS.len()),
                principal(t).filter(|t| usize::from(*t) < TOITS.len()),
            )
        });
        let tirer = |v: &[u8], k: u64| if v.is_empty() { 0 } else { v[(hacher(g ^ k) % v.len() as u64) as usize] };
        (m.unwrap_or_else(|| tirer(&self.murs, 1)), t.unwrap_or_else(|| tirer(&self.toits, 2)))
    }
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

/// Rectangle englobant orienté d'aire minimale (sur les directions des arêtes) :
/// centre, axe long, demi-longueur, demi-largeur.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Obb {
    c: [f32; 2],
    a: [f32; 2],
    l: f32,
    w: f32,
}

impl Obb {
    fn new(pts: &[[f32; 2]]) -> Obb {
        let mut best: Option<(f32, Obb)> = None;
        for k in 0..pts.len() {
            let (p, q) = (pts[k], pts[(k + 1) % pts.len()]);
            let l = (q[0] - p[0]).hypot(q[1] - p[1]);
            if l < 0.5 {
                continue;
            }
            let a = [(q[0] - p[0]) / l, (q[1] - p[1]) / l];
            let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
            for s in pts {
                let (u, v) = (s[0] * a[0] + s[1] * a[1], -s[0] * a[1] + s[1] * a[0]);
                u0 = u0.min(u);
                u1 = u1.max(u);
                v0 = v0.min(v);
                v1 = v1.max(v);
            }
            let surface = (u1 - u0) * (v1 - v0);
            if best.as_ref().is_none_or(|b| surface < b.0) {
                let (uc, vc) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
                let c = [uc * a[0] - vc * a[1], uc * a[1] + vc * a[0]];
                let (hl, hw) = ((u1 - u0) / 2.0, (v1 - v0) / 2.0);
                let o = if hl >= hw { Obb { c, a, l: hl, w: hw } } else { Obb { c, a: [-a[1], a[0]], l: hw, w: hl } };
                best = Some((surface, o));
            }
        }
        best.map_or(Obb { c: pts[0], a: [1.0, 0.0], l: 1.0, w: 1.0 }, |b| b.1)
    }

    /// Coordonnées (u le long de l'axe, v en travers) depuis le centre.
    fn uv(&self, p: [f32; 2]) -> (f32, f32) {
        let d = [p[0] - self.c[0], p[1] - self.c[1]];
        (d[0] * self.a[0] + d[1] * self.a[1], -d[0] * self.a[1] + d[1] * self.a[0])
    }
}

/// Forme du toit (P-08, sans la mansarde pour l'instant).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forme {
    /// Toit plat.
    Plat,
    /// Deux pans, faîtage sur l'axe long.
    Deux,
    /// Quatre pans (croupes).
    Quatre,
}

/// Toit : fonction affine par morceaux sur le rectangle englobant orienté.
#[derive(Debug, Clone, Copy)]
struct Toit {
    o: Obb,
    f: Forme,
    z0: f32,
    dz: f32,
}

impl Toit {
    /// Altitude du toit au point `p`.
    fn z(&self, p: [f32; 2]) -> f32 {
        let (u, v) = self.o.uv(p);
        match self.f {
            Forme::Plat => self.z0,
            Forme::Deux => self.z0 + self.dz * (1.0 - v.abs() / self.o.w).max(0.0),
            Forme::Quatre => self.z0 + (self.dz / self.o.w * (self.o.w - v.abs()).min(self.o.l - u.abs())).max(0.0),
        }
    }
    /// Droites de pli, α u + β v + γ = 0 : faîtage et arêtiers.
    fn plis(&self) -> Vec<[f32; 3]> {
        let r = self.o.l - self.o.w;
        match self.f {
            Forme::Plat => vec![],
            Forme::Deux => vec![[0.0, 1.0, 0.0]],
            Forme::Quatre => vec![[0.0, 1.0, 0.0], [1.0, 1.0, r], [1.0, -1.0, r], [1.0, 1.0, -r], [1.0, -1.0, -r]],
        }
    }
    fn cote(&self, d: &[f32; 3], p: [f32; 2]) -> f32 {
        let (u, v) = self.o.uv(p);
        d[0] * u + d[1] * v + d[2]
    }
}

impl Maillage {
    /// Polygone convexe plan, normale tournée du côté de `vers`.
    fn face(&mut self, pts: &[[f32; 3]], vers: [f32; 3], c: [f32; 4]) {
        let a = pts[0];
        let mut n = [0.0f32; 3];
        for k in 1..pts.len() - 1 {
            let (u, v) = (sub(pts[k], a), sub(pts[k + 1], a));
            let x = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            n = [n[0] + x[0], n[1] + x[1], n[2] + x[2]];
        }
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if l < 1e-6 {
            return;
        }
        let retour = n[0] * vers[0] + n[1] * vers[1] + n[2] * vers[2] < 0.0;
        let s = if retour { -1.0 / l } else { 1.0 / l };
        let n = [n[0] * s, n[1] * s, n[2] * s];
        let i0 = self.positions.len() as u32;
        for p in pts {
            self.positions.push(*p);
            self.normales.push(n);
            self.couleurs.push(c);
            // Toit : repère en mètres de la tile, pour le grain.
            self.uv.push([p[0], p[1]]);
            self.uv_b.push([0.0, 0.0]);
        }
        for k in 1..pts.len() as u32 - 1 {
            if retour {
                self.indices.extend_from_slice(&[i0, i0 + k + 1, i0 + k]);
            } else {
                self.indices.extend_from_slice(&[i0, i0 + k, i0 + k + 1]);
            }
        }
    }

    /// Mur vertical de `a` à `b`, extérieur à droite, du pied `z0` au haut `za`, `zb` ;
    /// repère de façade : travées `ua` à `ub`, niveaux depuis `rdc`, code `code`.
    #[allow(clippy::too_many_arguments)]
    fn mur(
        &mut self,
        a: [f32; 2],
        b: [f32; 2],
        z0: f32,
        za: f32,
        zb: f32,
        c: [f32; 4],
        (ua, ub, rdc): (f32, f32, f32),
        code: [f32; 2],
    ) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        if l < 1e-3 {
            return;
        }
        let n = [dy / l, -dx / l, 0.0];
        let i = self.positions.len() as u32;
        for (p, u) in [([a[0], a[1], z0], ua), ([b[0], b[1], z0], ub), ([b[0], b[1], zb], ub), ([a[0], a[1], za], ua)] {
            self.positions.push(p);
            self.normales.push(n);
            self.couleurs.push(c);
            self.uv.push([u, (p[2] - rdc) / ETAGE]);
            self.uv_b.push(code);
        }
        self.indices.extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Forme et hauteur du toit (m) d'une partie de bâtiment.
fn forme(b: &Building, toit: u8, o: &Obb, surface: f32) -> (Forme, f32) {
    let tour = matches!(b.nature, SILO | TOUR | FORT | PHARE);
    let plat = toit == 4 || b.roof_dm.is_some_and(|h| (h as f32) / 10.0 < TOIT_PLAT);
    if tour || plat || surface < 14.0 {
        return (Forme::Plat, 0.0);
    }
    // Emprise proche d'un rectangle : toit à pans ; sinon croupes douces.
    let plein = surface / (4.0 * o.l * o.w).max(1.0);
    let (f, mut dz) = if plein > 0.6 {
        (
            if o.l / o.w < 1.5 && hacher(b.id ^ 7).is_multiple_of(2) { Forme::Quatre } else { Forme::Deux },
            (o.w * 0.85).min(8.0),
        )
    } else {
        (Forme::Quatre, (o.w * 0.5).min(5.0))
    };
    if let Some(h) = b.roof_dm {
        dz = (h as f32 / 10.0).min(o.w * 1.7).min(14.0);
    } else if toit == 3 {
        // Zinc et tôle : pentes douces.
        dz *= 0.5;
    }
    (f, dz)
}

/// Tirage dans [0, 1[ pour un bâtiment et un point : le même pour deux murs qui partagent un coin.
fn alea_point(g: u64, p: [f32; 2]) -> f32 {
    let k = (u64::from(p[0].to_bits()) << 32) | u64::from(p[1].to_bits());
    (hacher(g ^ hacher(k)) >> 40) as f32 / (1u64 << 24) as f32
}

/// Assombrit une couleur (suie), alpha (couche du grain) gardé.
fn suie(c: [f32; 4], k: f32) -> [f32; 4] {
    [c[0] * k, c[1] * k, c[2] * k, c[3]]
}

/// Bit de l'état montré : le bâtiment a brûlé (carcasse noircie, P-27).
pub const BRULE: u8 = 4;

/// Ajoute un bâtiment au maillage, posé sur `sol` (repère de la tile), dans l'état `etat` après
/// un souffle (P-27, `beta1_common::protocol::BATIMENT_*`) : intact ; vitres soufflées ; toit
/// arraché et façade éventrée (pignons debout, intérieur noirci à nu) ; effondré (pans de murs
/// déchiquetés autour d'un tas de gravats) ; plus [`BRULE`] : noirci par le feu.
pub fn batiment(m: &mut Maillage, b: &Building, repli: &Repli, sol: &Sol, style: &Style, etat: u8) {
    let brule = etat & BRULE != 0;
    let etat = etat & 3;
    let g = hacher(b.id);
    let (mat_mur, mat_toit) = repli.materiaux(b, g);
    let teinte_toit = teinte(&style.toits[usize::from(mat_toit)], g, 9);
    // L'alpha porte la couche du grain (`grain::alpha`), relue par le shader.
    let mut mur = varier(teinte(&style.murs[usize::from(mat_mur)], g, 5), g, 1);
    mur[3] = grain::alpha(grain::couche_mur(mat_mur), false);
    let mut toit_c = varier(teinte_toit, g, 2);
    toit_c[3] = grain::alpha(grain::couche_toit(mat_toit, teinte_toit, false), true);
    let mut terrasse = mur;
    terrasse[3] = grain::alpha(grain::couche_toit(mat_toit, teinte_toit, true), true);
    let h = repli.hauteur(b);
    // Éventré : murs noircis ; effondré : gravats gris de poussière.
    let mur = match etat {
        0 | 1 => mur,
        2 => suie(mur, 0.62),
        _ => {
            // Gravats : la teinte du mur, ternie de poussière et de suie.
            let gris = 0.18 * (mur[0] + mur[1] + mur[2]) / 3.0;
            [mur[0] * 0.38 + gris, mur[1] * 0.36 + gris, mur[2] * 0.33 + gris, mur[3]]
        }
    };
    // Brûlé : la suie du feu par-dessus.
    let mur = if brule { suie(mur, 0.45) } else { mur };
    let mut gravats = mur;
    gravats[3] = grain::alpha(grain::couche_mur(mat_mur), true);
    let mut charbon = suie(mur, 0.2);
    charbon[3] = terrasse[3];
    // Fenêtres : logements, commerces, bâti indifférencié ; pas les annexes, hangars, tours ni églises.
    let fenetres = !b.light && b.nature == 0 && matches!(b.usage1, RESIDENTIEL | INDIFFERENCIE | COMMERCE);
    let fenetres = fenetres && etat < 3;
    let mut drapeaux = if fenetres { facade::FENETRES } else { 0 };
    if fenetres && (b.usage1 == COMMERCE || b.usage2 == COMMERCE) {
        drapeaux |= facade::COMMERCE;
    }
    if fenetres && etat >= 1 {
        drapeaux |= facade::BRISEES;
    }
    let porte = point_de_porte(b);
    // Largeur visée d'une travée (style) : chaque mur en compte un nombre entier.
    let travee = f32::from(style.facade.travee_dm) / 10.0;
    for poly in &b.polygons {
        let Some(ext) = poly.first().filter(|r| r.len() >= 3) else { continue };
        let sols: Vec<f32> = ext.iter().map(|p| sol.altitude(*p)).collect();
        let bas = sols.iter().copied().fold(f32::MAX, f32::min);
        let haut = sols.iter().copied().fold(f32::MIN, f32::max);
        let rdc = bas + (haut - bas).min(SOCLE_MAX);
        let o = Obb::new(ext);
        let surface = aire(ext);
        let (f, dz) = forme(b, mat_toit, &o, surface);
        let t = Toit { o, f, z0: (bas + h).max(rdc + 2.2), dz };
        // Effondré : le tas de gravats, en croupes douces, d'environ un quart de la hauteur.
        let tas = Toit { o, f: Forme::Quatre, z0: rdc + 0.3, dz: (h * 0.28).clamp(0.8, 6.0).min(o.w * 0.9) };
        let plis = if etat >= 3 { Vec::new() } else { t.plis() };
        // Murs : extérieur en sens direct, trous en sens inverse ; coupés aux plis du toit.
        for (k, anneau) in poly.iter().enumerate() {
            let mut an = anneau.clone();
            if (signee(&an) > 0.0) != (k == 0) {
                an.reverse();
            }
            for i in 0..an.len() {
                let (a, bb) = (an[i], an[(i + 1) % an.len()]);
                let mut ts = vec![0.0f32, 1.0];
                for d in &plis {
                    let (fa, fb) = (t.cote(d, a), t.cote(d, bb));
                    if fa * fb < 0.0 {
                        ts.push(fa / (fa - fb));
                    }
                }
                ts.sort_by(f32::total_cmp);
                // Un nombre entier de travées par mur ; trop court : sans fenêtres.
                let l = (bb[0] - a[0]).hypot(bb[1] - a[1]);
                let tr = (l / travee).round();
                let d = if tr >= 1.0 { drapeaux } else { 0 };
                let case =
                    porte.and_then(|p| sur_segment(p, a, bb)).map(|s| ((s * tr) as u32).min(tr.max(1.0) as u32 - 1));
                let code = facade::code(g, t.z0 - rdc, case, d);
                for w in ts.windows(2) {
                    let pt = |s: f32| [a[0] + (bb[0] - a[0]) * s, a[1] + (bb[1] - a[1]) * s];
                    let (q0, q1) = (pt(w[0]), pt(w[1]));
                    if etat >= 3 {
                        // Pans de murs déchiquetés, de 0,5 à 2,5 m.
                        let z = |q: [f32; 2]| rdc + 0.5 + 2.0 * alea_point(g, q);
                        m.mur(q0, q1, bas - ENFOUI, z(q0), z(q1), mur, (tr * w[0], tr * w[1], rdc), code);
                        continue;
                    }
                    m.mur(q0, q1, bas - ENFOUI, t.z(q0), t.z(q1), mur, (tr * w[0], tr * w[1], rdc), code);
                    if etat == 2 {
                        // Sans toit, l'intérieur se voit : la face intérieure du mur, noircie.
                        m.mur(q1, q0, rdc, t.z(q1), t.z(q0), charbon, (0.0, 0.0, rdc), [0.0, 0.0]);
                    }
                }
            }
        }
        // Toit : triangulation de l'emprise (trous compris), triangles coupés le long des plis.
        let mut plat = Vec::new();
        let mut trous = Vec::new();
        for (k, anneau) in poly.iter().enumerate() {
            if k > 0 {
                trous.push(plat.len() / 2);
            }
            for p in anneau {
                plat.push(f64::from(p[0]));
                plat.push(f64::from(p[1]));
            }
        }
        let Ok(tri) = earcutr::earcut(&plat, &trous, 2) else { continue };
        let pt = |i: usize| [plat[2 * i] as f32, plat[2 * i + 1] as f32];
        let mut morceaux: Vec<Vec<[f32; 2]>> =
            tri.as_chunks::<3>().0.iter().map(|c| c.iter().map(|i| pt(*i)).collect()).collect();
        for d in &plis {
            let mut out = Vec::with_capacity(morceaux.len() * 2);
            for p in morceaux {
                for s in [1.0, -1.0] {
                    let mut r = Vec::new();
                    for k in 0..p.len() {
                        let (a, bb) = (p[k], p[(k + 1) % p.len()]);
                        let (fa, fb) = (t.cote(d, a) * s, t.cote(d, bb) * s);
                        if fa >= 0.0 {
                            r.push(a);
                        }
                        if fa * fb < 0.0 {
                            let x = fa / (fa - fb);
                            r.push([a[0] + (bb[0] - a[0]) * x, a[1] + (bb[1] - a[1]) * x]);
                        }
                    }
                    if r.len() >= 3 {
                        out.push(r);
                    }
                }
            }
            morceaux = out;
        }
        // Toit plat sans matériau de toiture connu : couleur du mur (terrasse).
        let c = if f == Forme::Plat && mat_toit == 0 { terrasse } else { toit_c };
        match etat {
            // Toit arraché : le dernier plancher, à nu et noirci, sous le haut des murs.
            2 => {
                let z = (t.z0 - 2.5).max(rdc + 0.3);
                for p in morceaux {
                    let q: Vec<[f32; 3]> = p.iter().map(|p| [p[0], p[1], z]).collect();
                    m.face(&q, [0.0, 0.0, 1.0], charbon);
                }
            }
            // Effondré : le tas, coupé le long de ses propres plis.
            3 => {
                let mut tri: Vec<Vec<[f32; 2]>> = morceaux;
                for d in &tas.plis() {
                    let mut out = Vec::with_capacity(tri.len() * 2);
                    for p in tri {
                        for s in [1.0, -1.0] {
                            let mut r = Vec::new();
                            for k in 0..p.len() {
                                let (a, bb) = (p[k], p[(k + 1) % p.len()]);
                                let (fa, fb) = (tas.cote(d, a) * s, tas.cote(d, bb) * s);
                                if fa >= 0.0 {
                                    r.push(a);
                                }
                                if fa * fb < 0.0 {
                                    let x = fa / (fa - fb);
                                    r.push([a[0] + (bb[0] - a[0]) * x, a[1] + (bb[1] - a[1]) * x]);
                                }
                            }
                            if r.len() >= 3 {
                                out.push(r);
                            }
                        }
                    }
                    tri = out;
                }
                // Bosselé : chaque sommet levé ou abaissé (le même pour les faces qui le partagent),
                // et une teinte par face, de la poussière claire aux débris noircis.
                for (n, p) in tri.into_iter().enumerate() {
                    let q: Vec<[f32; 3]> = p
                        .iter()
                        .map(|p| [p[0], p[1], (tas.z(*p) + 1.2 * (alea_point(g ^ 3, *p) - 0.5)).max(rdc + 0.1)])
                        .collect();
                    let k = 0.7 + 0.5 * ((hacher(g ^ n as u64) >> 40) as f32 / (1u64 << 24) as f32);
                    m.face(&q, [0.0, 0.0, 1.0], suie(gravats, k));
                }
            }
            _ => {
                for p in morceaux {
                    let q: Vec<[f32; 3]> = p.iter().map(|p| [p[0], p[1], t.z(*p)]).collect();
                    m.face(&q, [0.0, 0.0, 1.0], c);
                }
            }
        }
    }
}

/// Abscisse relative (0..1) de `p` sur le segment `a`–`b`, s'il y est (à 5 cm près).
fn sur_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> Option<f32> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    if l2 < 1e-6 {
        return None;
    }
    let s = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2;
    let ecart = ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / l2.sqrt();
    ((-1e-3..=1.0 + 1e-3).contains(&s) && ecart < 0.05).then_some(s.clamp(0.0, 1.0))
}

/// Emprise (m²) et hauteur (m) à partir desquelles un bâtiment se voit au-delà de 7 km.
const EMPRISE_LOIN: f32 = 100.0;
const HAUTEUR_LOIN: f32 = 12.0;

/// Bâtiment gardé au loin : ni construction légère, et assez grand ou assez
/// haut pour compter dans le paysage (immeubles, fermes, églises, hangars) ;
/// les annexes et les abris disparaissent.
pub fn lointain(b: &Building, repli: &Repli) -> bool {
    !b.light && (emprise(b) >= EMPRISE_LOIN || repli.hauteur(b) >= HAUTEUR_LOIN)
}

/// Morceau (0..16, ligne 0 au sud) d'un bâtiment : celui de son premier point.
pub fn morceau(b: &Building) -> usize {
    let p = b.polygons.first().and_then(|p| p.first()).and_then(|r| r.first()).copied().unwrap_or([0.0, 0.0]);
    let q = |x: f32| (((x + 500.0) / MORCEAU) as i32).clamp(0, 3) as usize;
    q(p[1]) * 4 + q(p[0])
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
}

impl Bati {
    /// Depuis les bâtiments d'une tile.
    pub fn new(bats: Vec<Building>) -> Bati {
        let repli = Repli::new(&bats);
        let mut morceaux: [Vec<u32>; MORCEAUX] = Default::default();
        for (k, b) in bats.iter().enumerate() {
            morceaux[morceau(b)].push(k as u32);
        }
        Bati { bats, repli, morceaux }
    }

    /// Maillage du morceau `k`, aux teintes de `style` ; `loin` : le bâti
    /// lointain seul ([`lointain`]).
    /// Maillage du morceau `k`, chaque bâtiment dans son état (`etats`, ordre des bâtiments ; vide :
    /// tous intacts).
    pub fn mailler(&self, k: usize, sol: &Sol, style: &Style, loin: bool, etats: &[u8]) -> Maillage {
        let liste = self.morceaux.get(k).map_or(&[][..], |v| &v[..]);
        self.mailler_ces(liste.iter().map(|&i| (i, etats.get(i as usize).copied().unwrap_or(0))), sol, style, loin)
    }

    /// Maillage des bâtiments donnés (indice, état).
    pub fn mailler_ces(
        &self,
        liste: impl Iterator<Item = (u32, u8)>,
        sol: &Sol,
        style: &Style,
        loin: bool,
    ) -> Maillage {
        let mut m = Maillage::default();
        for (i, etat) in liste {
            let b = &self.bats[i as usize];
            if !loin || lointain(b, &self.repli) {
                batiment(&mut m, b, &self.repli, sol, style, etat);
            }
        }
        m
    }

    /// Centre de chaque bâtiment (m, repère de la tile) : moyenne de son premier contour.
    pub fn centres(&self) -> Vec<[f32; 2]> {
        self.bats
            .iter()
            .map(|b| {
                let r = b.polygons.first().and_then(|p| p.first()).map_or(&[][..], |r| &r[..]);
                let n = r.len().max(1) as f32;
                r.iter().fold([0.0, 0.0], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n])
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::affichage::{Affichage, Contenu, DEFAUT};

    /// Affichage d'essai : un style par défaut, une teinte par matériau.
    pub fn affichage() -> Affichage {
        let s = Style {
            id: DEFAUT.into(),
            departements: Vec::new(),
            murs: [0u8, 1, 2, 3, 4, 5, 6].map(|k| vec![[k * 20, 0, 0]]),
            toits: [0u8, 1, 2, 3, 4].map(|k| vec![[0, k * 20, 0]]),
            facade: beta1_common::affichage::Facade::default(),
        };
        Affichage::new(Contenu { styles: vec![s], modeles: Vec::new(), marquage: Default::default() })
            .unwrap_or_else(|_| panic!())
    }

    fn style() -> Style {
        affichage().style("D029").clone()
    }
    use beta1_common::tile::relief::Nodes;

    fn plat_a(z_cm: i32) -> Sol {
        let mut r = Nodes::new(2);
        r.cm.iter_mut().for_each(|v| *v = z_cm);
        Sol::new(&r, None).unwrap_or_else(|| panic!())
    }

    fn bat(id: u64, ext: Vec<[f32; 2]>) -> Building {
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

    fn rect(x: f32, y: f32, l: f32, w: f32) -> Vec<[f32; 2]> {
        vec![[x, y], [x + l, y], [x + l, y + w], [x, y + w]]
    }

    fn zmax(m: &Maillage) -> f32 {
        m.positions.iter().map(|p| p[2]).fold(f32::MIN, f32::max)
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
        let r = Repli::new(std::slice::from_ref(&b));
        let maille = |etat| {
            let mut m = Maillage::default();
            batiment(&mut m, &b, &r, &sol, &style(), etat);
            m
        };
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
    fn maison_a_deux_pans() {
        let sol = plat_a(1000);
        let mut b = bat(1, rect(0.0, 0.0, 20.0, 10.0));
        b.roof_dm = Some(40);
        let r = Repli::new(std::slice::from_ref(&b));
        let mut m = Maillage::default();
        batiment(&mut m, &b, &r, &sol, &style(), 0);
        assert_eq!(m.positions.len(), m.normales.len());
        assert_eq!(m.positions.len(), m.couleurs.len());
        assert_eq!(m.indices.len() % 3, 0);
        // Gouttière à 10 + 9 m, faîtage 4 m plus haut ; murs enfouis de 1,5 m.
        let toit = 10.0 + 9.0 + 4.0;
        let forme = forme(&b, 2, &Obb::new(&rect(0.0, 0.0, 20.0, 10.0)), 200.0).0;
        assert!(forme == Forme::Deux || forme == Forme::Quatre);
        assert!((zmax(&m) - toit).abs() < 1e-3, "{}", zmax(&m));
        assert!(m.positions.iter().all(|p| p[2] >= 10.0 - ENFOUI - 1e-3));
        // Normales unitaires ; faces du toit tournées vers le haut.
        for (p, n) in m.positions.iter().zip(&m.normales) {
            assert!(((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() - 1.0).abs() < 1e-3);
            if p[2] > 19.5 {
                assert!(n[2] >= -1e-3);
            }
        }
        // Teintes du style : murs de brique (rouge seul), toit d'ardoise (vert seul).
        for (n, c) in m.normales.iter().zip(&m.couleurs) {
            if n[2].abs() < 1e-3 {
                assert!(c[0] > 0.0 && c[1] == 0.0 && c[2] == 0.0, "{c:?}");
            } else if n[2] > 0.1 {
                assert!(c[0] == 0.0 && c[1] > 0.0 && c[2] == 0.0, "{c:?}");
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
        let r = Repli::new(std::slice::from_ref(&b));
        let mut m = Maillage::default();
        batiment(&mut m, &b, &r, &sol, &style(), 0);
        assert_eq!((m.uv.len(), m.uv_b.len()), (m.positions.len(), m.positions.len()));
        let mut portes = 0;
        for ((p, n), (uv, code)) in m.positions.iter().zip(&m.normales).zip(m.uv.iter().zip(&m.uv_b)) {
            if n[2].abs() > 1e-3 {
                continue;
            }
            let (_, gouttiere, case, d) = facade::decoder(*code);
            assert!(d & facade::FENETRES != 0 && (gouttiere - 9.0).abs() < 1.5);
            // Niveaux depuis le rez-de-chaussée (sol plat à 0 m), travées entières.
            assert!((uv[1] - p[2] / 3.0).abs() < 1e-4);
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
        let r = Repli::new(std::slice::from_ref(&b));
        let mut m = Maillage::default();
        batiment(&mut m, &b, &r, &sol, &style(), 0);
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
        assert!(!bati.mailler(10, &sol, &style(), false, &[]).indices.is_empty());
        assert!(bati.mailler(0, &sol, &style(), false, &[]).indices.is_empty());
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
        let (pres, loin) = (bati.mailler(k, &sol, &style(), false, &[]), bati.mailler(k, &sol, &style(), true, &[]));
        assert!(!loin.indices.is_empty() && loin.indices.len() < pres.indices.len());
    }
}
