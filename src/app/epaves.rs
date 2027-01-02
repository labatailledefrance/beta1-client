//! Épaves d'aéronefs (G-05) : leur modèle, noirci et affaissé sur le flanc, là où ils se sont écrasés ou ont été détruits.
//! Un décor : on ne les choisit pas, et la carte ne les montre pas.

use beta1_common::affichage::GenreModele;
use beta1_common::geo::cap_radians;
use beta1_common::protocol::EpaveVue;

use super::dessin::{Modeles, modele_de};
use super::*;
use crate::state::ClientState;
use crate::vehicules::{EPAVE, PoseVehicule};

/// Au-delà de cette distance (m) du point visé, une épave ne se dessine pas.
const LOIN: f32 = 6_000.0;
/// Ce dont elle repose sur le sol (m) : elle en suit la pente.
const APPUI: [f32; 2] = [10.0, 5.0];

/// Celles qu'on voit depuis `centre`.
fn en_vue(epaves: &[EpaveVue], centre: Pos) -> impl Iterator<Item = &EpaveVue> {
    epaves.iter().filter(move |e| e.pos.distance(centre) < LOIN)
}

/// Les épaves autour du point visé, sur le relief ; sans son modèle, une épave ne se voit pas.
pub(super) fn dessiner(v: &Vue, relief: Option<&Terrain>, state: &ClientState, modeles: &mut Modeles) {
    if relief.is_none() {
        return;
    }
    let types = state.catalogue.as_ref().map_or(&[][..], |c| c.aeronefs());
    for e in en_vue(&state.epaves, v.centre) {
        let id = types.get(usize::from(e.genre)).map(|t| t.id.as_str());
        let modele = modele_de(state, GenreModele::Aeronef, id).filter(|m| modeles.vehicules.a_modele(m));
        let Some(modele) = modele else { continue };
        let cap = cap_radians(e.cap);
        let (releve, penche) = pose_au_sol(relief, APPUI, e.pos, cap);
        let centre = pied(v, relief, e.pos) + Vec3::Z * releve;
        modeles.poses.push(PoseVehicule { voiture: EPAVE, penche, ..PoseVehicule::new(e.numero, modele, centre, cap) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;

    #[test]
    fn seules_les_epaves_proches_se_dessinent() {
        let e = |numero, x| EpaveVue { numero, genre: 0, pos: BREST.offset([x, 0.0]), cap: 0 };
        let toutes = [e(1, 0.0), e(4, 5_900.0), e(9, 6_100.0)];
        assert_eq!(en_vue(&toutes, BREST).map(|e| e.numero).collect::<Vec<_>>(), [1, 4]);
    }
}
