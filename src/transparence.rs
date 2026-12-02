//! Lisibilité en ville (C-06) : les bâtiments entre la caméra et les unités
//! sont tramés, pour qu'aucune unité ne disparaisse derrière un mur.
//!
//! Comme un pare-feu qui laisse passer une liste de flux, le shader des façades
//! (`facade.wesl`, et `facade_prepasse.wesl` pour la profondeur) reçoit une
//! liste courte de « trous » : pour chacun, un tube de la caméra à l'unité ;
//! tout fragment de bâtiment dans un tube, devant l'unité, ne garde qu'un pixel
//! sur quatre. Rien n'est remaillé (P-08 : refaire un morceau coûte 10 à 30 ms) ;
//! les ombres ne changent pas.

use bevy::prelude::*;

use beta1_common::geo::Pos;

use crate::app::{Extrapolees, SelectionRes, StateRes, VueRes};
use crate::rendu::MatBatiment;
use crate::terrain::Terrain;

/// Trous au plus (taille du tableau d'uniformes du shader).
pub const TROUS: usize = 16;
/// Échelle (m par pixel) au-delà de laquelle on ne troue plus : bâtiments trop petits.
const ECHELLE_MAX: f32 = 3.0;
/// Distance au point visé (m) au-delà de laquelle une unité n'a pas de trou.
const PORTEE: f32 = 1_500.0;
/// Rayon d'un trou : au moins ce nombre de mètres…
const RAYON_MIN: f32 = 4.0;
/// … ou ce nombre de pixels à l'écran, de loin.
const RAYON_PIXELS: f32 = 14.0;
/// Hauteur visée au-dessus du sol (m) : le milieu d'un soldat ou d'un véhicule.
const HAUTEUR: f32 = 1.2;

/// Unités qui reçoivent un trou : les choisies d'abord, puis les plus proches du
/// point visé, [`TROUS`] au plus ; rayon selon l'échelle.
pub fn choisir(centre: Pos, echelle: f32, unites: &[(Pos, bool)]) -> Vec<(Pos, f32)> {
    if echelle > ECHELLE_MAX {
        return Vec::new();
    }
    let rayon = RAYON_MIN.max(RAYON_PIXELS * echelle);
    let mut proches: Vec<(bool, f32, Pos)> = unites
        .iter()
        .filter_map(|&(p, choisie)| {
            let d = p.distance(centre);
            (d <= PORTEE).then_some((!choisie, d, p))
        })
        .collect();
    proches.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    proches.into_iter().take(TROUS).map(|(_, _, p)| (p, rayon)).collect()
}

/// Plugin : trous recalculés à chaque image, après la pose des unités.
pub struct TransparencePlugin;

impl Plugin for TransparencePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, percer);
    }
}

/// Écrit les trous dans les matériaux des bâtiments, seulement s'ils ont changé.
fn percer(
    state: Res<StateRes>,
    ex: Res<Extrapolees>,
    sel: Res<SelectionRes>,
    vue: Res<VueRes>,
    terrain: Res<Terrain>,
    mut mats: ResMut<Assets<MatBatiment>>,
) {
    let mut trous = [Vec4::ZERO; TROUS];
    let mut nombre = 0;
    if let Some(v) = &vue.0 {
        let unites: Vec<(Pos, bool)> = state
            .0
            .unites
            .iter()
            .map(|u| (ex.position(u.numero).unwrap_or(u.pos), sel.selection.0.contains(&u.numero)))
            .collect();
        for (t, (p, r)) in trous.iter_mut().zip(choisir(v.centre, v.echelle, &unites)) {
            let s = crate::app::sol(v, Some(&terrain), p);
            *t = Vec4::new(s.x, s.y, s.z + HAUTEUR, r);
            nombre += 1;
        }
    }
    let n = Vec4::new(nombre as f32, 0.0, 0.0, 0.0);
    let ids: Vec<_> = mats.ids().collect();
    for id in ids {
        let a_jour = mats.get(id).is_some_and(|m| m.extension.nombre_trous == n && m.extension.trous == trous);
        if !a_jour && let Some(mut m) = mats.get_mut(id) {
            m.extension.trous = trous;
            m.extension.nombre_trous = n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    fn pos(x: f32) -> Pos {
        Pos { tile: TileId { ix: 146, iy: 6839 }, local: [x, 0.0] }
    }

    #[test]
    fn choisies_d_abord_puis_les_plus_proches() {
        let mut unites: Vec<(Pos, bool)> = (0..30).map(|k| (pos(k as f32 * 10.0), false)).collect();
        unites.push((pos(400.0), true));
        let t = choisir(pos(0.0), 0.2, &unites);
        assert_eq!(t.len(), TROUS);
        assert_eq!(t[0].0, pos(400.0), "la choisie d'abord, même loin");
        assert_eq!(t[1].0, pos(0.0));
        assert!(t.iter().all(|&(_, r)| r == RAYON_MIN));
    }

    #[test]
    fn rayon_selon_l_echelle_et_rien_de_loin() {
        let u = [(pos(0.0), false), (pos(-499.0), false)];
        assert_eq!(choisir(pos(0.0), 1.0, &u)[0].1, 14.0);
        assert!(choisir(pos(0.0), 5.0, &u).is_empty(), "carte : pas de bâtiments en 3D");
        // Point visé à 1,4 km de la première unité, 1,9 km de la seconde.
        let loin = Pos { tile: TileId { ix: 147, iy: 6839 }, local: [400.0, 0.0] };
        assert_eq!(choisir(loin, 1.0, &u), vec![(pos(0.0), 14.0)], "au-delà de 1,5 km : pas de trou");
    }
}
