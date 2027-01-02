//! Sol des tiles (E-01), en logique pure : une classe par case de 2 m,
//! calculée au chargement depuis l'occupation du sol, les bâtiments et les
//! sentiers de la tile ; rien n'est stocké.
//!
//! Le shader (`sol.wesl`) lit la classe des quatre cases voisines et mélange
//! leurs teintes et leurs matières ([`crate::matieres`]) :
//! comme un éditeur de carte qui peint par calques, l'occupation d'abord, puis
//! le sol urbain et les sentiers par-dessus ; la roche des pentes vient de
//! l'inclinaison de la surface, dans le shader. Les routes et les voies ferrées
//! sont des rubans posés sur le sol (module `routes`, C-09).

use beta1_common::tile::codes::{OCC_FOREIGN, OCC_FORESHORE, OCC_SALT, OCC_SEA, OCC_WATER};
use beta1_common::tile::sections::{Bitmap, Building, Network};
use beta1_common::voies::{sous_route, sous_voie_ferree};

use crate::batiments::matiere::Mat;
use crate::matieres::sols;

/// Cases par côté (2 m).
pub const COTE: usize = beta1_common::tile::sections::GRID;
/// Pas d'une case (m).
pub const PAS: f32 = beta1_common::emprise::CASE;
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

/// Rendu d'une classe : sa teinte, et sa matière ou un aplat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rendu {
    /// Teinte sRGB.
    pub teinte: [u8; 3],
    /// Couche de sa matière.
    pub couche: u8,
    /// Force de son dessin ; nulle, la classe est un aplat.
    pub force: f32,
    /// Rugosité d'un aplat, de 0 (miroir) à 1 (mat).
    pub rugosite: f32,
    /// Motifs appareillés, comme des pavés : ils se répètent sans décalage.
    pub appareil: bool,
}

const fn matiere(teinte: [u8; 3], couche: u8, force: f32) -> Rendu {
    Rendu { teinte, couche, force, rugosite: 1.0, appareil: couche == Mat::Pave as u8 }
}

const fn aplat(teinte: [u8; 3], rugosite: f32) -> Rendu {
    Rendu { teinte, couche: sols::TERRE, force: 0.0, rugosite, appareil: false }
}

/// Rendu de chaque classe, dans l'ordre des codes de [`classe`] : teintes de la
/// carte d'état-major (C-02), pour que le relief prolonge la carte de loin.
pub const CLASSES: [Rendu; 13] = [
    matiere([104, 118, 86], sols::HERBE, 0.9),
    matiere([74, 84, 60], sols::SOUS_BOIS, 0.9),
    matiere([112, 112, 84], sols::LANDE, 0.9),
    matiere([98, 116, 80], sols::HERBE, 0.9),
    matiere([176, 164, 130], sols::SABLE, 1.0),
    matiere([122, 118, 108], sols::ROCHE, 1.0),
    matiere([86, 87, 88], sols::ENROBE, 1.0),
    matiere([118, 114, 106], Mat::Pave as u8, 0.9),
    matiere([120, 104, 80], sols::TERRE, 1.0),
    matiere([100, 94, 86], sols::BALLAST, 1.0),
    aplat([56, 72, 78], 0.3),
    aplat([54, 70, 84], 0.3),
    aplat([90, 90, 90], 1.0),
];

/// Classe d'une case d'occupation.
pub fn de_occupation(o: u8) -> u8 {
    if o & OCC_SEA != 0 {
        classe::MER
    } else if o & OCC_FORESHORE != 0 {
        classe::SABLE
    } else if o & (OCC_WATER | OCC_SALT) != 0 {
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
pub fn centre(i: usize, j: usize) -> [f32; 2] {
    [i as f32 * PAS - 500.0 + 1.0, j as f32 * PAS - 500.0 + 1.0]
}

/// Cases du rectangle englobant `[a, b]` (m), bornées à la tile.
fn cases(a: [f32; 2], b: [f32; 2]) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let c = |v: f32| ((v + 500.0) / PAS).floor().clamp(0.0, COTE as f32) as usize;
    let d = |v: f32| (((v + 500.0) / PAS).ceil() as i64).clamp(0, COTE as i64) as usize;
    (c(a[0])..d(b[0]), c(a[1])..d(b[1]))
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

/// Cases dont le centre est dans le polygone `poly` (contour, puis cours).
pub fn couvertes(poly: &[Vec<[f32; 2]>]) -> impl Iterator<Item = usize> + '_ {
    let (mut a, mut z) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in poly.first().into_iter().flatten() {
        a = [a[0].min(p[0]), a[1].min(p[1])];
        z = [z[0].max(p[0]), z[1].max(p[1])];
    }
    let (is, js) = cases(a, z);
    let toutes = js.flat_map(move |j| is.clone().map(move |i| (i, j)));
    toutes.filter(|&(i, j)| dedans(centre(i, j), poly)).map(|(i, j)| j * COTE + i)
}

/// Classe de chaque case de 2 m (`COTE × COTE`, ligne 0 au sud).
pub fn classes(occupation: Option<&[u8]>, bats: &[Building], reseau: Option<&Network>) -> Vec<u8> {
    let mut g: Vec<u8> = match occupation {
        Some(o) if o.len() == COTE * COTE => o.iter().map(|&v| de_occupation(v)).collect(),
        _ => vec![classe::MER; COTE * COTE],
    };
    // Sol urbain : les bâtiments et leurs abords, sur la prairie seulement.
    let mut bati = vec![false; COTE * COTE];
    for k in bats.iter().flat_map(|b| &b.polygons).flat_map(|p| couvertes(p)) {
        bati[k] = true;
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
    for r in reseau.iter().flat_map(|n| &n.roads).filter(|r| matches!(r.nature, 7 | 8)) {
        let classe = if r.nature == 7 { classe::TERRE } else { classe::ASPHALTE };
        sous_route(r, |k| {
            if !matches!(g[k], classe::EAU | classe::MER) {
                g[k] = classe;
            }
        });
    }
    g
}

/// Cases d'une route revêtue ou d'une voie ferrée au sol.
pub fn voies(reseau: Option<&Network>) -> Bitmap {
    let mut words = vec![0u64; (COTE * COTE).div_ceil(64)];
    let mut poser = |k: usize| words[k >> 6] |= 1 << (k & 63);
    if let Some(n) = reseau {
        n.railways.iter().for_each(|v| sous_voie_ferree(v, &mut poser));
        n.roads.iter().filter(|r| !matches!(r.nature, 5..=7)).for_each(|r| sous_route(r, &mut poser));
    }
    Bitmap { words }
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
        // Route : un ruban posé dessus (C-09), rien de peint au sol.
        assert_eq!(g[case(0.0, -100.0)], classe::PRAIRIE);
        // Rien ne se pose sur la chaussée (3 m de part et d'autre de son axe) ; à côté, sur un sentier
        // ou sous un pont, si.
        let v = voies(Some(&reseau));
        let sur = |x: f32, y: f32| v.get(case(x, y) % COTE, case(x, y) / COTE);
        assert!(sur(0.0, -100.0) && sur(0.0, -102.5) && !sur(0.0, -106.0));
        assert!(!sur(0.0, -200.0) && !sur(0.0, -150.0));
        // Sentier : terre ; route sur un pont : rien au sol.
        assert_eq!(g[case(0.0, -200.0)], classe::TERRE);
        assert_eq!(g[case(0.0, -150.0)], classe::PRAIRIE);
    }

    #[test]
    fn sans_occupation() {
        assert_eq!(classes(None, &[], None)[0], classe::MER);
    }
}
