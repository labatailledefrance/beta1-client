//! Couche de densité : une image de 20 × 20 pixels par tile, un pixel par case
//! de 50 m, opaque, du rouge sombre (quelques zombies) à l'orange vif (une
//! foule), en logique pure. Affichée sur la carte seulement, pas en vue au sol.
//!
//! Les cases à moins de `masque` mètres du centre de la vue sont transparentes :
//! les zombies y sont déjà dessinés un par un.

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{CASE_DENSITE, CASES_DENSITE};

/// Au-delà de cette échelle (m par pixel), plus de zombies individuels : la densité partout.
pub(crate) const ECHELLE_FOULE: f32 = 5.0;

/// Niveau du haut de la rampe (≈ 4 000 zombies par case de 50 m : 8 niveaux par doublement).
const NIVEAU_PLEIN: f32 = 96.0;
/// Couleur au premier zombie (rouge sombre), et au haut de la rampe (orange vif).
const COULEUR: [[f32; 3]; 2] = [[110.0, 20.0, 15.0], [245.0, 110.0, 40.0]];
/// Rampe pour daltoniens : du pourpre sombre à l'ambre, de luminance croissante et loin du
/// vert du sol pour les trois formes de daltonisme (comme les rampes « inferno », « plasma »).
pub const COULEUR_DALTONIEN: [[f32; 3]; 2] = [[90.0, 25.0, 120.0], [250.0, 200.0, 50.0]];

/// Rampe des densités, pour daltoniens ou non.
pub fn rampe(daltonisme: bool) -> [[f32; 3]; 2] {
    if daltonisme { COULEUR_DALTONIEN } else { COULEUR }
}

/// Couleur RGBA d'un niveau non nul, opaque : le territoire tenu par les zombies se lit d'un coup d'œil.
pub fn couleur(v: u8) -> [u8; 4] {
    let t = (f32::from(v) / NIVEAU_PLEIN).min(1.0);
    let m = |a: f32, b: f32| (a + (b - a) * t).round() as u8;
    let [a, b] = rampe(crate::accessibilite::daltonisme());
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]), 255]
}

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
            // Image : ligne 0 en haut, donc au nord.
            let k = ((c - 1 - j) * c + i) * 4;
            px[k..k + 4].copy_from_slice(&couleur(v));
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
        n[0] = 200; // sud-ouest
        n[399] = 48; // nord-est
        let loin = Pos { tile: TileId { ix: 0, iy: 0 }, local: [0.0, 0.0] };
        let p = pixels(BREST, &n, loin, 1000.0);
        // Sud-ouest : dernière ligne, premier pixel, haut de la rampe.
        let so = (19 * 20) * 4;
        assert_eq!(p[so..so + 4], couleur(255));
        assert_eq!(p[so + 3], 255, "opaque");
        // Nord-est : première ligne, dernier pixel, milieu de la rampe, opaque aussi.
        assert_eq!(p[19 * 4..19 * 4 + 4], couleur(48));
        assert_eq!(p[19 * 4 + 3], 255);
        assert!(couleur(1)[0] < couleur(48)[0] && couleur(48)[0] < couleur(96)[0], "de plus en plus vif");
        // Vue centrée sur la case sud-ouest, masque de 100 m : elle disparaît, l'autre reste.
        let centre = Pos { tile: BREST, local: [-475.0, -475.0] };
        let p = pixels(BREST, &n, centre, 100.0);
        assert_eq!(p[so + 3], 0);
        assert!(p[19 * 4 + 3] > 0);
    }
}
