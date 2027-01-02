//! Tas de corps (A-16) : le serveur ne tient qu'un compteur par case de 10 m
//! (message `Corps`) ; le client en tire, avec une graine, la place de chaque
//! corps, comme il tire les façades des bâtiments de quelques octets. Même
//! compteur, même graine : même tas, chez tous les joueurs et d'une visite à
//! l'autre. Analogie : le serveur stocke un nombre de blocs occupés, pas les
//! blocs ; l'affichage les reconstitue.
//!
//! Un tas est un monticule : un corps seul est à plat ; à plusieurs, ils
//! s'étalent sur un disque qui grandit comme la racine du nombre, plus hauts au
//! centre. Dessinés par `foule` (dernière image de l'animation de mort).

use beta1_common::geo::{Pos, TileId};

/// Corps dessinés au plus par case (au-delà, le tas ne grandit plus à l'écran).
pub const MAX_PAR_CASE: u16 = 48;
/// Corps de tas dessinés au plus, les cases les plus proches du point visé d'abord.
pub const MAX_CORPS: usize = 3_000;
/// Distance au point visé (m) au-delà de laquelle les tas ne sont pas dessinés.
pub const PORTEE: f32 = 600.0;
/// Côté d'une case (m) et cases par côté de tile.
const CASE: f32 = beta1_common::protocol::CASE_CORPS;
const CASES: u16 = beta1_common::protocol::CASES_CORPS as u16;

/// Un corps d'un tas : où, hauteur au-dessus du sol (m), cap (rad), graine (variante, teinte).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CorpsTas {
    pub pos: Pos,
    pub hauteur: f32,
    pub cap: f32,
    pub graine: u32,
}

/// Case de 10 m d'une position (indice `j * 100 + i` du message `Corps`).
pub fn case_de(p: Pos) -> Option<u16> {
    let i = ((p.local[0] + 500.0) / CASE).floor();
    let j = ((p.local[1] + 500.0) / CASE).floor();
    let dans = |x: f32| (0.0..f32::from(CASES)).contains(&x);
    (dans(i) && dans(j)).then(|| j as u16 * CASES + i as u16)
}

/// Centre d'une case.
pub fn centre(tile: TileId, case: u16) -> Pos {
    let (i, j) = (case % CASES, case / CASES);
    Pos { tile, local: [-500.0 + (f32::from(i) + 0.5) * CASE, -500.0 + (f32::from(j) + 0.5) * CASE] }
}

/// SplitMix64 : un nombre pseudo-aléatoire par entrée, sans état.
fn melange(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// Réel dans [0, 1) tiré de `h` (24 bits à partir du bit `decalage`).
fn unite(h: u64, decalage: u32) -> f32 {
    ((h >> decalage) & 0xff_ffff) as f32 / 16_777_216.0
}

/// Les `n` corps d'une case (au plus [`MAX_PAR_CASE`]), toujours les mêmes pour la même case.
pub fn generer(tile: TileId, case: u16, n: u16) -> Vec<CorpsTas> {
    let n = n.min(MAX_PAR_CASE);
    if n == 0 {
        return Vec::new();
    }
    let base = melange((u64::from(tile.ix as u32) << 40) ^ (u64::from(tile.iy as u32) << 16) ^ u64::from(case));
    let c = centre(tile, case);
    // Centre du tas : dans la case, à 2 m au moins du bord.
    let cx = c.local[0] + (unite(base, 0) - 0.5) * (CASE - 4.0);
    let cy = c.local[1] + (unite(base, 24) - 0.5) * (CASE - 4.0);
    let racine = f32::from(n).sqrt();
    let rayon = (0.9 * racine).min(4.5);
    let haut = 0.12 * (racine - 1.0);
    (0..n)
        .map(|k| {
            let h = melange(base ^ u64::from(k).wrapping_mul(0x1000_0001));
            // Second tirage : cap et graine, indépendants de la place.
            let h2 = melange(h);
            let r = if n == 1 { 0.0 } else { rayon * unite(h, 0).sqrt() };
            let a = unite(h, 24) * std::f32::consts::TAU;
            CorpsTas {
                pos: Pos { tile, local: [cx + r * a.cos(), cy + r * a.sin()] },
                hauteur: if n == 1 { 0.0 } else { haut * (1.0 - r / rayon) },
                cap: unite(h2, 0) * std::f32::consts::TAU,
                graine: (h2 >> 40) as u32,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: TileId = TileId { ix: 146, iy: 6839 };

    #[test]
    fn case_et_centre_se_repondent() {
        for case in [0, 99, 100, 5_050, 9_999] {
            assert_eq!(case_de(centre(T, case)), Some(case));
        }
        assert_eq!(case_de(Pos { tile: T, local: [-500.0, -500.0] }), Some(0));
        assert_eq!(case_de(Pos { tile: T, local: [499.9, -489.9] }), Some(199));
        assert_eq!(case_de(Pos { tile: T, local: [500.0, 0.0] }), None, "hors de la tile");
    }

    #[test]
    fn meme_case_meme_tas() {
        assert_eq!(generer(T, 1234, 9), generer(T, 1234, 9));
        assert_ne!(generer(T, 1234, 9), generer(T, 1235, 9));
        assert_ne!(generer(T, 1234, 9), generer(TileId { ix: 147, iy: 6839 }, 1234, 9));
    }

    #[test]
    fn caps_varies() {
        let caps: Vec<f32> = generer(T, 77, 40).iter().map(|k| k.cap).collect();
        let (min, max) = caps.iter().fold((f32::MAX, f32::MIN), |(a, b), &c| (a.min(c), b.max(c)));
        assert!(min < 1.0 && max > 5.0, "caps de tout le tour : {min} à {max}");
    }

    #[test]
    fn tas_dans_sa_case_plus_haut_au_centre() {
        let c = centre(T, 4_242);
        let tas = generer(T, 4_242, 500);
        assert_eq!(tas.len(), usize::from(MAX_PAR_CASE), "borné à l'écran");
        for k in &tas {
            assert!((k.pos.local[0] - c.local[0]).abs() <= 7.5 && (k.pos.local[1] - c.local[1]).abs() <= 7.5);
            assert!((0.0..=0.12 * (48f32.sqrt() - 1.0)).contains(&k.hauteur));
        }
        assert!(tas.iter().any(|k| k.hauteur > 0.4), "un monticule");
        let seul = generer(T, 4_242, 1);
        assert_eq!((seul.len(), seul[0].hauteur), (1, 0.0));
        assert!(generer(T, 4_242, 0).is_empty());
    }
}
