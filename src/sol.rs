//! Sol des tiles (E-01), en logique pure : une classe par case de 2 m,
//! calculée au chargement depuis l'occupation du sol, les bâtiments et les
//! sentiers de la tile ; rien n'est stocké.
//!
//! Le shader (`sol.wesl`) lit la classe des quatre cases voisines et mélange
//! leurs teintes et leurs grains (`modeles/sol.p24t`, publication d'assets) :
//! comme un éditeur de carte qui peint par calques, l'occupation d'abord, puis
//! le sol urbain et les sentiers par-dessus ; la roche des pentes vient de
//! l'inclinaison de la surface, dans le shader. Les routes et les voies ferrées
//! sont des rubans posés sur le sol (module `routes`, C-09).

use beta1_common::tile::codes::{OCC_FOREIGN, OCC_FORESHORE, OCC_SALT, OCC_SEA, OCC_WATER};
use beta1_common::tile::sections::{Bitmap, Building, Network, Road};

/// Chemin du tableau de grain dans la publication d'assets.
pub const CHEMIN: &str = "modeles/sol.p24t";
/// Couches attendues : 0 herbe, 1 terre, 2 sous-bois, 3 lande, 4 sable,
/// 5 roche, 6 asphalte, 7 pavés.
pub const COUCHES: u32 = 8;
/// Cases par côté (2 m).
pub const COTE: usize = 500;
/// Pas d'une case (m).
const PAS: f32 = 2.0;
/// Sol urbain (pavés) jusqu'à cette distance des bâtiments (cases).
const URBAIN: usize = 2;

/// Classes du sol, dans l'ordre de [`CLASSES`].
pub mod classe {
    /// Prairie, champ.
    pub const PRAIRIE: u8 = 0;
    /// Forêt, bois, haie.
    pub const FORET: u8 = 1;
    /// Lande.
    pub const LANDE: u8 = 2;
    /// Verger, vigne.
    pub const VERGER: u8 = 3;
    /// Estran, plage.
    pub const SABLE: u8 = 4;
    /// Roche : posée par le shader sur les fortes pentes, selon l'inclinaison
    /// de la surface (une classe par case dessinerait un pointillé sur les falaises).
    pub const ROCHE: u8 = 5;
    /// Route revêtue.
    pub const ASPHALTE: u8 = 6;
    /// Sol urbain autour des bâtiments.
    pub const PAVES: u8 = 7;
    /// Chemin, sentier, route empierrée.
    pub const TERRE: u8 = 8;
    /// Voie ferrée.
    pub const BALLAST: u8 = 9;
    /// Eau douce.
    pub const EAU: u8 = 10;
    /// Mer, eau salée.
    pub const MER: u8 = 11;
    /// Étranger (gris).
    pub const ETRANGER: u8 = 12;
}

/// Rendu d'une classe : teinte sRGB, couche du grain, force du grain (0 à 1),
/// taille réelle d'une répétition du grain (m).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rendu {
    /// Teinte sRGB.
    pub teinte: [u8; 3],
    /// Couche de `sol.p24t`.
    pub couche: u8,
    /// Force du grain.
    pub force: f32,
    /// Répétition du grain (m).
    pub echelle: f32,
}

const fn r(teinte: [u8; 3], couche: u8, force: f32, echelle: f32) -> Rendu {
    Rendu { teinte, couche, force, echelle }
}

/// Rendu de chaque classe, dans l'ordre des codes de [`classe`] : teintes de la
/// carte d'état-major (C-02), pour que le relief prolonge la carte de loin.
pub const CLASSES: [Rendu; 13] = [
    r([104, 118, 86], 0, 0.9, 3.0),
    r([66, 88, 62], 2, 0.9, 4.0),
    r([112, 112, 84], 3, 0.8, 12.0),
    r([98, 116, 80], 3, 0.8, 8.0),
    r([176, 164, 130], 4, 0.8, 8.0),
    r([122, 118, 108], 5, 0.9, 6.0),
    r([72, 74, 76], 6, 0.8, 4.0),
    r([118, 114, 106], 7, 0.8, 3.0),
    r([120, 104, 80], 1, 0.8, 3.0),
    r([100, 94, 86], 5, 0.9, 2.0),
    r([70, 96, 120], 1, 0.15, 8.0),
    r([54, 70, 84], 1, 0.1, 8.0),
    r([90, 90, 90], 1, 0.0, 8.0),
];

/// Classe d'une case d'occupation.
fn de_occupation(o: u8) -> u8 {
    if o & (OCC_SEA | OCC_SALT) != 0 {
        classe::MER
    } else if o & OCC_FORESHORE != 0 {
        classe::SABLE
    } else if o & OCC_WATER != 0 {
        classe::EAU
    } else {
        match o & 15 {
            1..=5 | 9 | 10 => classe::FORET,
            6 => classe::LANDE,
            7 | 8 => classe::VERGER,
            OCC_FOREIGN => classe::ETRANGER,
            _ => classe::PRAIRIE,
        }
    }
}

/// Centre de la case `(i, j)` (m, repère de la tile).
fn centre(i: usize, j: usize) -> [f32; 2] {
    [i as f32 * PAS - 500.0 + 1.0, j as f32 * PAS - 500.0 + 1.0]
}

/// Cases du rectangle englobant `[a, b]` (m), bornées à la tile.
fn cases(a: [f32; 2], b: [f32; 2]) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let c = |v: f32| ((v + 500.0) / PAS).floor().clamp(0.0, COTE as f32) as usize;
    let d = |v: f32| (((v + 500.0) / PAS).ceil() as i64).clamp(0, COTE as i64) as usize;
    (c(a[0])..d(b[0]), c(a[1])..d(b[1]))
}

/// Peint `k` sur les cases à moins de `demi` m du segment `p`–`q`.
fn trait_epais(g: &mut [u8], p: [f32; 2], q: [f32; 2], demi: f32, k: u8, sauf_eau: bool) {
    let (is, js) =
        cases([p[0].min(q[0]) - demi, p[1].min(q[1]) - demi], [p[0].max(q[0]) + demi, p[1].max(q[1]) + demi]);
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let l2 = (dx * dx + dy * dy).max(1e-6);
    for j in js {
        for i in is.clone() {
            let c = centre(i, j);
            let t = (((c[0] - p[0]) * dx + (c[1] - p[1]) * dy) / l2).clamp(0.0, 1.0);
            let (ex, ey) = (c[0] - p[0] - t * dx, c[1] - p[1] - t * dy);
            let cellule = &mut g[j * COTE + i];
            if ex * ex + ey * ey <= demi * demi && !(sauf_eau && matches!(*cellule, classe::EAU | classe::MER)) {
                *cellule = k;
            }
        }
    }
}

/// Le point `c` est-il dans le polygone (anneaux, pair-impair) ?
fn dedans(c: [f32; 2], anneaux: &[Vec<[f32; 2]>]) -> bool {
    let mut d = false;
    for r in anneaux {
        let n = r.len();
        for k in 0..n {
            let (a, b) = (r[k], r[(k + 1) % n]);
            if (a[1] > c[1]) != (b[1] > c[1]) && c[0] < a[0] + (c[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                d = !d;
            }
        }
    }
    d
}

/// Largeur (m) d'une route : celle de la BD TOPO, sinon selon sa nature.
fn largeur(nature: u8, width_dm: u32) -> f32 {
    if width_dm > 0 {
        return (width_dm as f32 / 10.0).max(1.5);
    }
    match nature {
        0 | 1 => 10.0,
        5 | 6 => 3.0,
        7 => 1.5,
        _ => 5.0,
    }
}

/// Classe de chaque case de 2 m (`COTE × COTE`, ligne 0 au sud).
pub fn classes(occupation: Option<&[u8]>, bats: &[Building], reseau: Option<&Network>) -> Vec<u8> {
    let mut g: Vec<u8> = match occupation {
        Some(o) if o.len() == COTE * COTE => o.iter().map(|&v| de_occupation(v)).collect(),
        _ => vec![classe::MER; COTE * COTE],
    };
    // Sol urbain : les bâtiments et leurs abords, sur la prairie seulement.
    let mut bati = vec![false; COTE * COTE];
    for b in bats {
        for poly in &b.polygons {
            let Some(ext) = poly.first() else { continue };
            let (mut a, mut z) = ([f32::MAX; 2], [f32::MIN; 2]);
            for p in ext {
                a = [a[0].min(p[0]), a[1].min(p[1])];
                z = [z[0].max(p[0]), z[1].max(p[1])];
            }
            let (is, js) = cases(a, z);
            for j in js {
                for i in is.clone() {
                    if dedans(centre(i, j), poly) {
                        bati[j * COTE + i] = true;
                    }
                }
            }
        }
    }
    // Dilatation séparable : lignes, puis colonnes.
    let mut lignes = vec![false; COTE * COTE];
    for j in 0..COTE {
        for i in 0..COTE {
            let (i0, i1) = (i.saturating_sub(URBAIN), (i + URBAIN).min(COTE - 1));
            lignes[j * COTE + i] = bati[j * COTE + i0..=j * COTE + i1].iter().any(|b| *b);
        }
    }
    for j in 0..COTE {
        let (j0, j1) = (j.saturating_sub(URBAIN), (j + URBAIN).min(COTE - 1));
        for i in 0..COTE {
            if g[j * COTE + i] == classe::PRAIRIE && (j0..=j1).any(|y| lignes[y * COTE + i]) {
                g[j * COTE + i] = classe::PAVES;
            }
        }
    }
    // Sentiers et escaliers, au sol : les routes et les voies ferrées sont des rubans (C-09).
    if let Some(n) = reseau {
        peindre_routes(&mut g, n, |r| matches!(r.nature, 7 | 8), false);
    }
    g
}

/// Classes où les arbres ne poussent pas sur les routes ni les voies ferrées au sol : celles du
/// sol, routes et voies peintes par-dessus (elles sont des rubans à l'écran, C-09).
pub fn sous_les_arbres(classes: &[u8], reseau: Option<&Network>) -> Vec<u8> {
    let mut g = classes.to_vec();
    if let Some(n) = reseau
        && g.len() == COTE * COTE
    {
        peindre_routes(&mut g, n, |_| true, true);
    }
    g
}

/// Cases d'une route revêtue ou d'une voie ferrée au sol, d'après les classes de [`sous_les_arbres`].
pub fn voies(sous_les_arbres: &[u8]) -> Bitmap {
    let mut words = vec![0u64; (COTE * COTE).div_ceil(64)];
    for (k, &c) in sous_les_arbres.iter().enumerate() {
        if matches!(c, classe::ASPHALTE | classe::BALLAST)
            && let Some(w) = words.get_mut(k >> 6)
        {
            *w |= 1 << (k & 63);
        }
    }
    Bitmap { words }
}

/// Peint les routes au sol de `n` que retient `garder`, et ses voies ferrées si `voies`.
fn peindre_routes(g: &mut [u8], n: &Network, garder: impl Fn(&Road) -> bool, voies: bool) {
    if voies {
        for v in n.railways.iter().filter(|v| v.level == 0) {
            let demi = (3.0 + 4.5 * f32::from(v.tracks.max(1) - 1)) / 2.0;
            for w in v.points.windows(2) {
                trait_epais(g, [w[0][0], w[0][1]], [w[1][0], w[1][1]], demi, classe::BALLAST, true);
            }
        }
    }
    for r in n.roads.iter().filter(|r| r.level == 0 && !r.fictive && garder(r)) {
        let k = if matches!(r.nature, 5..=7) { classe::TERRE } else { classe::ASPHALTE };
        // Une case touchée dès que la route la frôle : sinon un sentier de 1,5 m disparaît.
        let demi = largeur(r.nature, r.width_dm) / 2.0 + 0.5;
        for w in r.points.windows(2) {
            trait_epais(g, [w[0][0], w[0][1]], [w[1][0], w[1][1]], demi, k, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::tile::sections::Road;

    fn case(x: f32, y: f32) -> usize {
        let c = |v: f32| ((v + 500.0) / PAS) as usize;
        c(y) * COTE + c(x)
    }

    #[test]
    fn calques() {
        let mut occ = vec![0u8; COTE * COTE];
        // Forêt au nord-est, mer au sud-ouest.
        occ[case(300.0, 300.0)] = 1;
        occ[case(-300.0, -300.0)] = OCC_SEA;
        let bat = Building {
            id: 1,
            nature: 0,
            usage1: 0,
            usage2: 254,
            light: false,
            height_dm: None,
            floors: None,
            dwellings: None,
            roof_dm: None,
            materials: None,
            door: None,
            polygons: vec![vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]]],
        };
        let route = |nature, width_dm, level, y: f32| Road {
            id: 1,
            nature,
            importance: 3,
            level,
            width_dm,
            points: vec![[-200.0, y, 0.0], [200.0, y, 0.0]],
            ..Road::default()
        };
        let reseau = Network {
            roads: vec![route(2, 60, 0, -100.0), route(7, 0, 0, -200.0), route(2, 60, 1, -150.0)],
            railways: vec![],
        };
        let g = classes(Some(&occ), &[bat], Some(&reseau));
        assert_eq!(g.len(), COTE * COTE);
        assert_eq!(g[case(300.0, 300.0)], classe::FORET);
        assert_eq!(g[case(-300.0, -300.0)], classe::MER);
        assert_eq!(g[case(100.0, 100.0)], classe::PRAIRIE);
        // Bâtiment et ses abords : pavés.
        assert_eq!(g[case(5.0, 5.0)], classe::PAVES);
        assert_eq!(g[case(13.0, 5.0)], classe::PAVES);
        assert_eq!(g[case(20.0, 5.0)], classe::PRAIRIE);
        // Route : un ruban posé dessus (C-09), rien de peint au sol ; peinte pour les arbres
        // (asphalte sur 3 m de part et d'autre, pas au-delà), pas sur un pont.
        assert_eq!(g[case(0.0, -100.0)], classe::PRAIRIE);
        let a = sous_les_arbres(&g, Some(&reseau));
        assert_eq!(a[case(0.0, -100.0)], classe::ASPHALTE);
        assert_eq!(a[case(0.0, -102.5)], classe::ASPHALTE);
        assert_eq!(a[case(0.0, -106.0)], classe::PRAIRIE);
        assert_eq!(a[case(0.0, -150.0)], classe::PRAIRIE);
        // Rien ne se pose sur la chaussée ; à côté, si.
        let v = voies(&a);
        let sur = |x: f32, y: f32| v.get(case(x, y) % COTE, case(x, y) / COTE);
        assert!(sur(0.0, -100.0) && sur(0.0, -102.5) && !sur(0.0, -106.0) && !sur(0.0, -200.0));
        // Sentier : terre ; route sur un pont : rien au sol.
        assert_eq!(g[case(0.0, -200.0)], classe::TERRE);
        assert_eq!(g[case(0.0, -150.0)], classe::PRAIRIE);
    }

    #[test]
    fn sans_occupation() {
        assert_eq!(classes(None, &[], None)[0], classe::MER);
    }
}
