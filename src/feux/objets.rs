//! Objets en feu (A-06) : constructions et dépôts que le serveur dit brûler, avec la végétation de leur tile. Des
//! flammes sur leur étendue, des braises et une fumée qui part du sol ; ils comptent pour leurs cases dans la lueur, le
//! bruit et la fumée d'un incendie.

use std::collections::BTreeMap;
use std::f32::consts::TAU;

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::FeuTile;

use super::{BRAISE, DEPART_FUMEE, Elements, FLAMME, FUMEE, centre, hacher, tirage};
use crate::relief::Sol;

/// Flammes au plus des objets d'une tile.
const FLAMMES_MAX: usize = 4000;
/// Rayon où un clic cherche un objet en feu, au plus, autour de ses flammes (m).
const RAYON_CLIC: f32 = 30.0;

/// Un objet brûle à `rayon` m du point `p` (celui du clic, borné).
pub(crate) fn sous(feux: &BTreeMap<TileId, FeuTile>, p: Pos, rayon: f32) -> bool {
    let en_feu = |(&tile, f): (&TileId, &FeuTile)| {
        f.objets.iter().any(|o| {
            let c = Pos { tile, local: centre(o.case) };
            c.distance(p) <= f32::from(o.rayon) + rayon.min(RAYON_CLIC)
        })
    };
    feux.iter().any(en_feu)
}

/// Flammes, braises et fumée des objets en feu d'une tile.
pub(super) fn embraser(etat: &FeuTile, sol: &Sol, feu: &mut Elements, fumee: &mut Elements) {
    let mut flammes = 0;
    for o in &etat.objets {
        if flammes >= FLAMMES_MAX {
            return;
        }
        let u = |k: u64| tirage(hacher(u64::from(o.case)) ^ k);
        let (c, r) = (centre(o.case), f32::from(o.rayon));
        let z = sol.altitude(c);
        let n = (1.5 * r).ceil().clamp(3.0, 12.0) as u64;
        for k in 0..n {
            let (a, d) = (TAU * u(k), 0.8 * r * u(16 + k).sqrt());
            let p = [c[0] + d * a.cos(), c[1] + d * a.sin()];
            let taille = r.clamp(2.5, 6.0) * (1.0 + 0.6 * u(32 + k));
            feu.ajouter([p[0], p[1], sol.altitude(p)], taille, u(48 + k), FLAMME, 1.0, 0.0);
        }
        flammes += n as usize;
        feu.ajouter([c[0], c[1], z + 2.0], 0.4, u(64), BRAISE, 1.0, 20.0 + 25.0 * u(65));
        for k in 0..2 {
            let taille = 8.0 + 2.5 * r * (0.8 + 0.4 * u(66 + k));
            let pied = [c[0], c[1], z + 2.0 - DEPART_FUMEE];
            fumee.ajouter(pied, taille, u(68 + k), FUMEE, 0.8, 120.0 + 120.0 * u(70 + k));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feux::case;
    use crate::state::sans_feu;
    use beta1_common::protocol::ObjetEnFeu;

    const T: TileId = TileId { ix: 175, iy: 6825 };

    #[test]
    fn un_clic_trouve_l_objet_en_feu() {
        let objets = vec![ObjetEnFeu { case: case([100.0, 50.0]), rayon: 4 }];
        let etat = FeuTile { objets, ..sans_feu(T) };
        assert_eq!(crate::fumee::objets(&etat).collect::<Vec<_>>(), [(centre(case([100.0, 50.0])), 13)]);
        let feux = BTreeMap::from([(T, etat)]);
        let en = |x| Pos { tile: T, local: [x, 50.0] };
        assert!(sous(&feux, en(104.0), 0.5));
        assert!(!sous(&feux, en(120.0), 0.5));
        assert!(sous(&feux, en(120.0), 25.0), "vu de haut");
        assert!(!sous(&feux, en(160.0), 500.0), "borné");
    }
}
