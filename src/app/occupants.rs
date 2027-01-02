//! Ceux qu'on voit à bord (E-01) : l'équipage et les passagers d'un véhicule ouvert ou d'un canot, chacun à la place que
//! lui donne l'affichage du serveur, dans sa posture. Un passager a le personnage de son type quand on le connaît (celui
//! d'un véhicule suivi), sinon celui de la place. De loin, on ne les voit plus, comme le détail du modèle.
//!
//! Analogie : le véhicule est un rack, ses places des emplacements ; on y monte un équipement par emplacement occupé.

use std::collections::HashMap;

use beta1_common::affichage::GenreModele;
use beta1_common::affichage::sieges::Siege;

use super::dessin::modele_unite;
use super::*;
use crate::fantassins::{FantassinsRes, Geste, PoseFantassin, PosesFantassins};
use crate::state::StateRes;
use crate::vehicules::{LOIN, PoseVehicule, PosesVehicules};

/// Les places occupées, chacune avec le rang de son passager : celles de l'équipage (`None`), s'il en a encore un, puis
/// une par passager.
fn occupees(sieges: &[Siege], equipage: bool, passagers: usize) -> impl Iterator<Item = (&Siege, Option<usize>)> {
    let equipage = sieges.iter().filter(move |s| equipage && !s.passager).map(|s| (s, None));
    let assis = sieges.iter().filter(|s| s.passager).take(passagers).enumerate().map(|(k, s)| (s, Some(k)));
    equipage.chain(assis)
}

/// Où est une place du véhicule `p`, et vers où elle regarde (cap, rad) avant qu'il ne penche.
fn placer(p: &PoseVehicule, s: &Siege) -> (Vec3, f32) {
    let ici = Vec3::from(s.position.map(|x| f32::from(x) / 100.0));
    (p.centre + p.rotation() * ici, p.cap - f32::from(s.cap).to_radians())
}

/// Assoit les occupants des véhicules et des canots posés à cette image (après `dessiner`, avant les fantassins).
pub(super) fn asseoir(
    state: Res<StateRes>,
    vehicules: Res<PosesVehicules>,
    cameras: Query<&Transform, (With<Camera3d>, With<CameraPrincipale>)>,
    fantassins: Res<FantassinsRes>,
    mut poses: ResMut<PosesFantassins>,
) {
    let state = &state.0;
    let (Some(c), Some(a)) = (&state.catalogue, &state.affichage) else { return };
    let camera = cameras.single().map_or(Vec3::ZERO, |t| t.translation);
    // Ni une charge à l'élingue, ni un modèle grossi pour être vu de loin.
    let seul = |p: &&PoseVehicule| p.voiture == 0 && p.vol.is_none() && p.orientation.is_none() && p.echelle <= 1.0;
    let pres = |p: &&PoseVehicule| p.centre.distance(camera) < LOIN * crate::options::part_des_modeles();
    let poses_pres: HashMap<u32, &PoseVehicule> =
        vehicules.0.iter().filter(seul).filter(pres).map(|p| (p.numero, p)).collect();
    if poses_pres.is_empty() {
        return;
    }
    let unites = state.unites.iter().filter_map(|u| {
        let id = c.unites().get(usize::from(u.genre)).map(|t| &t.id)?;
        let v = u.vehicule.as_ref()?;
        // Équipage mordu, et personne pour le remplacer : le véhicule est vide.
        Some((u.numero, a.sieges(GenreModele::Unite, id), (!v.sans_conducteur, usize::from(v.passagers))))
    });
    let navires = state.navires.iter().filter_map(|n| {
        let id = c.navires().get(usize::from(n.genre)).map(|t| &t.id)?;
        Some((n.numero, a.sieges(GenreModele::Navire, id), (true, usize::from(n.unites))))
    });
    for (numero, sieges, (equipage, passagers)) in unites.chain(navires).filter(|x| !x.1.is_empty()) {
        let Some(p) = poses_pres.get(&numero) else { continue };
        let connus = state.passagers.get(&numero);
        for (place, (s, rang)) in (1..).zip(occupees(sieges, equipage, passagers)) {
            let genre = rang.and_then(|k| connus?.get(k)).map(|x| x.genre);
            let sien = genre.and_then(|g| modele_unite(state, g)).filter(|m| fantassins.monte(m));
            let modele = sien.unwrap_or(&s.personnage);
            if fantassins.monte(modele) {
                let (pieds, cap) = placer(p, s);
                let geste = Geste::ABord(s.posture);
                let (modele, penche) = (modele.to_owned(), p.penche);
                poses.0.push(PoseFantassin { numero, place, modele, pieds, cap, pente: 0.0, penche, geste });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn siege(passager: bool, position: [i16; 3], cap: u16) -> Siege {
        Siege { passager, posture: 0, cap, position, personnage: "soldat".into() }
    }

    #[test]
    fn l_equipage_puis_les_passagers_dans_l_ordre() {
        let s = [siege(false, [0; 3], 0), siege(true, [1; 3], 0), siege(true, [2; 3], 0)];
        let vus = |equipage, n| occupees(&s, equipage, n).map(|(s, k)| (s.position[0], k)).collect::<Vec<_>>();
        assert_eq!(vus(true, 0), [(0, None)]);
        assert_eq!(vus(true, 1), [(0, None), (1, Some(0))]);
        // Un passager de plus que de places visibles ne se voit pas.
        assert_eq!(vus(true, 5), [(0, None), (1, Some(0)), (2, Some(1))]);
        assert!(vus(false, 0).is_empty(), "son équipage a été mordu");
    }

    #[test]
    fn la_place_tourne_avec_le_vehicule() {
        // Cap au nord : l'avant du modèle vers +Y, sa gauche vers -X.
        let nord = std::f32::consts::FRAC_PI_2;
        let vehicule = PoseVehicule::new(1, String::new(), Vec3::new(10.0, 20.0, 5.0), nord);
        let (p, cap) = placer(&vehicule, &siege(false, [100, 50, 80], 90));
        assert!(p.distance(Vec3::new(9.5, 21.0, 5.8)) < 1e-4, "{p}");
        // Tourné d'un quart vers sa droite : il regarde vers l'est.
        assert!(cap.abs() < 1e-5, "{cap}");
        // Le véhicule penche d'un quart de tour vers l'est : ce qui était en haut est à l'est.
        let penche = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let (p, _) = placer(&PoseVehicule { penche, ..vehicule }, &siege(false, [0, 0, 80], 0));
        assert!(p.distance(Vec3::new(10.8, 20.0, 5.0)) < 1e-4, "{p}");
    }
}
