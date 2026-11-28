//! Couche de densité : une image de 20 × 20 pixels par tile, un pixel par case
//! de 50 m, rouge d'autant plus opaque que la case est peuplée (logique pure).
//!
//! Les cases à moins de `masque` mètres du centre de la vue sont transparentes :
//! les zombies y sont déjà dessinés un par un.

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{CASE_DENSITE, CASES_DENSITE};

/// Niveau qui donne l'opacité maximale (≈ 1 000 zombies par case de 50 m).
const NIVEAU_PLEIN: f32 = 80.0;
/// Opacité maximale.
const OPACITE_MAX: f32 = 0.85;

/// Pixels RGBA (sRGB) de la tile `tile`, ligne du haut (nord) en premier.
pub fn pixels(tile: TileId, niveaux: &[u8], centre: Pos, masque: f32) -> Vec<u8> {
    let c = CASES_DENSITE;
    let mut px = vec![0u8; c * c * 4];
    for j in 0..c {
        for i in 0..c {
            let Some(&v) = niveaux.get(j * c + i) else { continue };
            if v == 0 {
                continue;
            }
            let milieu = [(i as f32 + 0.5) * CASE_DENSITE - 500.0, (j as f32 + 0.5) * CASE_DENSITE - 500.0];
            if centre.distance(Pos { tile, local: milieu }) < masque {
                continue;
            }
            let a = (f32::from(v) / NIVEAU_PLEIN).min(1.0) * OPACITE_MAX;
            // Image : ligne 0 en haut, donc au nord.
            let k = ((c - 1 - j) * c + i) * 4;
            px[k..k + 4].copy_from_slice(&[217, 51, 38, (a * 255.0).round() as u8]);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    const BREST: TileId = TileId { ix: 146, iy: 6839 };

    #[test]
    fn nord_en_haut_et_masque() {
        let mut n = vec![0u8; 400];
        n[0] = 80; // sud-ouest
        n[399] = 40; // nord-est
        let loin = Pos { tile: TileId { ix: 0, iy: 0 }, local: [0.0, 0.0] };
        let p = pixels(BREST, &n, loin, 1000.0);
        // Sud-ouest : dernière ligne, premier pixel, opacité maximale.
        let so = (19 * 20) * 4;
        assert_eq!(p[so + 3], (OPACITE_MAX * 255.0).round() as u8);
        // Nord-est : première ligne, dernier pixel, moitié.
        assert_eq!(p[19 * 4 + 3], (0.5 * OPACITE_MAX * 255.0).round() as u8);
        // Vue centrée sur la case sud-ouest, masque de 100 m : elle disparaît, l'autre reste.
        let centre = Pos { tile: BREST, local: [-475.0, -475.0] };
        let p = pixels(BREST, &n, centre, 100.0);
        assert_eq!(p[so + 3], 0);
        assert!(p[19 * 4 + 3] > 0);
    }
}
