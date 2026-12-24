//! Ce que le feu et l'eau laissent au sol (A-06), en bandes posées sur le relief : le **sol brûlé**
//! noircit, l'**eau** l'assombrit tant qu'il n'a pas séché, le **retardant** y laisse une trace rouge.
//! On voit ainsi où la ligne qui arrête le feu est faite.

use beta1_common::protocol::{FeuTile, Plages};
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use super::tirage;
use crate::relief::Sol;

/// Longueur d'un pan (cases de 2 m).
const PAN: u32 = 5;
/// Hauteur des bandes au-dessus du relief (m) : le brûlé, l'eau par-dessus, puis le retardant.
const HAUTEUR_BRULE: f32 = 0.25;
const HAUTEUR_EAU: f32 = 0.3;
const HAUTEUR_RETARDANT: f32 = 0.35;

/// Bandes d'un maillage.
#[derive(Default)]
struct Bandes {
    positions: Vec<[f32; 3]>,
    couleurs: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Bandes {
    /// Par ligne, chaque plage de cases en pans de [`PAN`] cases, à `hauteur` m du relief ;
    /// `couleur` : celle d'un pan, d'après son tirage (0 à 1).
    fn poser(&mut self, cases: &Plages, sol: &Sol, hauteur: f32, couleur: impl Fn(f32) -> [f32; 4]) {
        for &(a, b) in &cases.0 {
            let mut k = a;
            while k < b {
                // Pan : jusqu'à PAN cases, sans changer de ligne.
                let fin_ligne = (k / 500 + 1) * 500;
                let f = (k + PAN).min(b).min(fin_ligne);
                let (j, i0, i1) = (k / 500, k % 500, (f - 1) % 500 + 1);
                let y = j as f32 * 2.0 - 500.0;
                let (x0, x1) = (i0 as f32 * 2.0 - 500.0, i1 as f32 * 2.0 - 500.0);
                let base = self.positions.len() as u32;
                for (x, yy) in [(x0, y), (x1, y), (x1, y + 2.0), (x0, y + 2.0)] {
                    let z = sol.altitude([x.clamp(-499.9, 499.9), yy.clamp(-499.9, 499.9)]);
                    self.positions.push([x, yy, z + hauteur]);
                }
                self.couleurs.extend([couleur(tirage(u64::from(k))); 4]);
                self.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
                k = f;
            }
        }
    }

    fn maillage(self) -> Option<Mesh> {
        let n = self.positions.len();
        (n > 0).then(|| {
            Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
                .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 0.0, 1.0]; n])
                .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.couleurs)
                .with_inserted_indices(Indices::U32(self.indices))
        })
    }
}

/// Sol brûlé : opaque.
pub(super) fn brule(etat: &FeuTile, sol: &Sol) -> Option<Mesh> {
    let mut b = Bandes::default();
    b.poser(&etat.brulees, sol, HAUTEUR_BRULE, |u| {
        let g = 0.035 + 0.03 * u;
        [g, g * 0.92, g * 0.85, 1.0]
    });
    b.maillage()
}

/// Sol mouillé et trace de retardant : un voile, le sol se voit dessous.
pub(super) fn mouille(etat: &FeuTile, sol: &Sol) -> Option<Mesh> {
    let mut b = Bandes::default();
    b.poser(&etat.mouillees, sol, HAUTEUR_EAU, |u| [0.02, 0.026, 0.034, 0.4 + 0.1 * u]);
    b.poser(&etat.retardant, sol, HAUTEUR_RETARDANT, |u| [0.45 + 0.1 * u, 0.05, 0.03, 0.55]);
    b.maillage()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feux::tests::plat;
    use crate::state::sans_feu;
    use beta1_common::geo::TileId;

    #[test]
    fn pans_sans_changer_de_ligne() {
        // Une plage qui déborde sur la ligne suivante : deux lignes, pans de 5 cases au plus.
        let cases = Plages(vec![(497, 503)]);
        let e = FeuTile { brulees: cases.clone(), ..sans_feu(TileId { ix: 0, iy: 0 }) };
        // 497..500 (3 cases) puis 500..503 (3 cases) : deux pans, 8 sommets.
        assert_eq!(brule(&e, &plat()).unwrap().count_vertices(), 8);
        assert!(mouille(&e, &plat()).is_none(), "ni eau ni retardant");
        // L'eau et le retardant, dans un même voile ; rien de brûlé.
        let e = FeuTile { mouillees: cases.clone(), retardant: cases, ..sans_feu(TileId { ix: 0, iy: 0 }) };
        assert_eq!(mouille(&e, &plat()).unwrap().count_vertices(), 16);
        assert!(brule(&e, &plat()).is_none());
    }
}
