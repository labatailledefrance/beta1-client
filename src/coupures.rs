//! Couche « Coupures » (B-05, C-02) : ce qui arrête les convois, marqué sur la carte et sur le relief.
//! Un pont détruit est barré d'un sautoir, un pont endommagé d'un trait, un cratère qui coupe une route
//! cerné deux fois, une voie ferrée coupée d'un signe égal, une épave en travers d'un tiret : la forme le dit, sans la
//! couleur.

use bevy::platform::collections::HashSet;
use bevy::prelude::*;

use beta1_common::geo::{Pos, TILE_SIZE};
use beta1_common::protocol::PONT_DETRUIT;

use crate::app::{GlobeRes, VueRes, sol};
use crate::calques::{Calques, Couche};
use crate::crateres::Coupures;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Marques des coupures.
pub struct CoupuresPlugin;

impl Plugin for CoupuresPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, dessiner.in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Rayon d'une marque (pixels).
const PIXELS: f32 = 8.0;

/// Ce que dit une marque.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Marque {
    /// Un cratère coupe la route aux véhicules à roues.
    Route,
    /// Pont endommagé : fermé aux plus lourds.
    PontEndommage,
    /// Pont détruit : fermé à tous.
    PontDetruit,
    /// Voie ferrée coupée : aucun train n'y passe.
    Voie,
    /// Une épave barre la route à tous.
    Epave,
}

/// Marques des coupures reçues ; un cratère qui n'arrête personne n'en a pas.
fn marques(coupures: &Coupures) -> impl Iterator<Item = (Pos, Marque)> + '_ {
    coupures.iter().flat_map(|(t, c)| {
        let en = move |local: [f32; 2]| Pos { tile: *t, local };
        let routes = c.crateres.iter().filter(|x| x.coupe).map(move |x| (en(x.local), Marque::Route));
        let ponts = c.ponts.iter().map(move |p| {
            (en(p.local), if p.etat == PONT_DETRUIT { Marque::PontDetruit } else { Marque::PontEndommage })
        });
        let voies = crate::crateres::voies(coupures, *t).map(|p| (p, Marque::Voie));
        let epaves = c.barrages.iter().map(move |&local| (en(local), Marque::Epave));
        routes.chain(ponts).chain(voies).chain(epaves)
    })
}

/// Une seule marque de chaque sorte par carreau de `cote` mètres : de haut, une rue barrée de cinquante épaves n'est
/// qu'une tache. Les carreaux tiennent au sol : une marque ne saute pas quand la caméra glisse.
fn espacees(marques: impl Iterator<Item = (Pos, Marque)>, cote: f32) -> impl Iterator<Item = (Pos, Marque)> {
    let mut pris = HashSet::new();
    marques.filter(move |&(p, marque)| {
        let carreau = [(p.tile.ix, p.local[0]), (p.tile.iy, p.local[1])]
            .map(|(i, l)| ((f64::from(i) * f64::from(TILE_SIZE) + f64::from(l)) / f64::from(cote)).floor() as i64);
        pris.insert((carreau, marque))
    })
}

/// Dessine les marques proches de l'écran.
fn dessiner(
    c: Res<Calques>,
    (vue, globe, state, terrain): (Res<VueRes>, Res<GlobeRes>, Res<StateRes>, Res<Terrain>),
    fenetres: Query<&Window>,
    mut gizmos: Gizmos,
) {
    let (true, Some(v), Ok(f), false) = (c.montre(Couche::Coupures), &vue.0, fenetres.single(), globe.actif()) else {
        return;
    };
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let r = (PIXELS * v.echelle).max(3.0);
    let portee = f.width().max(f.height()) * v.echelle * 2.0;
    let couleur = crate::charte::alerte();
    let proches =
        marques(&state.0.coupures).filter(|(p, _)| p.tile.zone() == v.zone() && p.distance(v.centre) <= portee);
    for (p, marque) in espacees(proches, r) {
        let m = sol(v, relief, p);
        gizmos.circle(Isometry3d::from_translation(m), r, couleur).resolution(16);
        if crate::accessibilite::contraste() {
            gizmos.circle(Isometry3d::from_translation(m), r * 1.15, Color::BLACK).resolution(16);
        }
        let bras = r * std::f32::consts::FRAC_1_SQRT_2;
        let mut trait_ = |x: f32| gizmos.line(m - Vec3::new(x, bras, 0.0), m + Vec3::new(x, bras, 0.0), couleur);
        match marque {
            Marque::PontDetruit => {
                trait_(bras);
                trait_(-bras);
            }
            Marque::PontEndommage => trait_(bras),
            Marque::Route => {
                gizmos.circle(Isometry3d::from_translation(m), r * 0.5, couleur).resolution(12);
            }
            Marque::Voie | Marque::Epave => {
                let mut tiret =
                    |y: f32| gizmos.line(m + Vec3::new(-bras, y, 0.0), m + Vec3::new(bras, y, 0.0), couleur);
                if marque == Marque::Voie {
                    tiret(-r / 3.0);
                    tiret(r / 3.0);
                } else {
                    tiret(0.0);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::geo::TileId;
    use beta1_common::protocol::{CoupuresTile, CratereVue, PONT_ENDOMMAGE, PontVue};

    use super::*;

    #[test]
    fn une_marque_par_coupure_pas_par_cratere() {
        let tile = TileId { ix: 146, iy: 6837 };
        let cratere = |x: f32, coupe| CratereVue { local: [x, 0.0], rayon: 3.7, coupe };
        let pont = |x: f32, etat| PontVue { local: [x, 0.0], etat, tabliers: Vec::new() };
        let c = CoupuresTile {
            tile,
            crateres: vec![cratere(1.0, true), cratere(2.0, false)],
            ponts: vec![pont(3.0, PONT_DETRUIT), pont(4.0, PONT_ENDOMMAGE)],
            voies: vec![[5.0, 0.0]],
            epaves_degagees: vec![3],
            barrages: vec![[6.0, 0.0]],
        };
        let v: Vec<_> = marques(&[(tile, c)].into()).map(|(p, m)| (p.local[0], m)).collect();
        let ponts = [(3.0, Marque::PontDetruit), (4.0, Marque::PontEndommage)];
        assert_eq!(v, [(1.0, Marque::Route), ponts[0], ponts[1], (5.0, Marque::Voie), (6.0, Marque::Epave)]);
    }

    #[test]
    fn de_haut_les_marques_ne_se_couvrent_pas() {
        let en = |x: f32| Pos { tile: TileId { ix: 146, iy: 6837 }, local: [x, 0.0] };
        let rue: Vec<_> =
            (0..50).map(|i| (en(i as f32 * 4.0), Marque::Epave)).chain([(en(0.0), Marque::Voie)]).collect();
        assert_eq!(espacees(rue.iter().copied(), 3.0).count(), 51, "de près, toutes");
        let vues: Vec<_> = espacees(rue.into_iter(), 100.0).collect();
        assert_eq!(vues, [(en(0.0), Marque::Epave), (en(100.0), Marque::Epave), (en(0.0), Marque::Voie)]);
    }
}
