//! Itinéraires réels de la sélection : le client demande au serveur ceux des unités au
//! sol choisies ([`crate::suivi`]), le serveur les renvoie quand ils changent
//! (nouveau trajet, détour, échec, arrivée) et le client retire lui-même les pas franchis
//! en plaçant l'unité sur la polyligne.
//!
//! Comme un abonnement à un flux d'événements : on déclare ce qu'on veut suivre, on ne
//! reçoit que les changements, et l'état courant se déduit du dernier événement et de la
//! position de l'unité.

use std::collections::BTreeMap;

use beta1_common::geo::Pos;
use beta1_common::protocol::{EtatItineraire, NavireVue, UniteVue};

use crate::state::{ItineraireRecu, Restant};

/// Où en est l'itinéraire d'une sélection qui rejoint un but.
#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    /// Pas d'itinéraire connu (aéronefs, unités pas encore suivies) : ligne droite.
    Droite,
    /// Au moins une unité attend son calcul.
    Calcul,
    /// Au moins une unité n'a pas de chemin vers son but.
    Aucune,
    /// Itinéraires prêts : celui de l'unité la plus longue à arriver.
    Reelle(Restant),
}

/// Route de la sélection : `unites` sont les unités au sol choisies qui ont un but,
/// `aeronefs` dit s'il y a aussi des aéronefs (leur trajet est droit).
pub fn route(unites: &[&UniteVue], aeronefs: bool, itineraires: &BTreeMap<u32, ItineraireRecu>) -> Route {
    if aeronefs || unites.is_empty() {
        return Route::Droite;
    }
    la_plus_longue(unites.iter().map(|u| (u.numero, u.pos)), itineraires)
}

/// Route de navires choisis qui vont quelque part : comme [`route`], sans aéronefs.
pub fn route_des_navires(navires: &[&NavireVue], itineraires: &BTreeMap<u32, ItineraireRecu>) -> Route {
    if navires.is_empty() {
        return Route::Droite;
    }
    la_plus_longue(navires.iter().map(|n| (n.numero, n.pos)), itineraires)
}

/// Celle du plus long à arriver, parmi des unités (numéro, position) ; un calcul en cours ou un
/// échec l'emporte.
fn la_plus_longue(unites: impl Iterator<Item = (u32, Pos)>, itineraires: &BTreeMap<u32, ItineraireRecu>) -> Route {
    let mut pire: Option<Restant> = None;
    for (numero, pos) in unites {
        let Some(i) = itineraires.get(&numero) else { return Route::Droite };
        match i.etat {
            EtatItineraire::Echec => return Route::Aucune,
            // Arrivée ou ordre retiré, pas encore vu dans l'état des unités.
            EtatItineraire::Aucun => continue,
            EtatItineraire::Calcul => return Route::Calcul,
            EtatItineraire::Pret => {}
        }
        let Some(r) = i.restant(pos) else { continue };
        let plus_long = |a: &Restant, b: &Restant| match (a.secondes, b.secondes) {
            (Some(x), Some(y)) => x > y,
            (None, Some(_)) => true,
            (Some(_), None) => false,
            (None, None) => a.distance > b.distance,
        };
        if pire.as_ref().is_none_or(|p| plus_long(&r, p)) {
            pire = Some(r);
        }
    }
    pire.map_or(Route::Droite, Route::Reelle)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::state::restant;
    use beta1_common::geo::TileId;
    use beta1_common::protocol::PointItineraire;

    const BREST: Pos = Pos { tile: TileId { ix: 145, iy: 6838 }, local: [0.0, 0.0] };

    fn pt(x: f32, y: f32, v: f32) -> PointItineraire {
        PointItineraire::new(BREST.offset([x, y]), v)
    }

    #[test]
    fn reste_depuis_le_segment_le_plus_proche() {
        // Départ en (0, 0), puis (100, 0) à 2 m/s, (100, 100) à 1 m/s.
        let points = [pt(100.0, 0.0, 2.0), pt(100.0, 100.0, 1.0)];
        let r = restant(BREST, &points, BREST.offset([50.0, 1.0])).unwrap();
        assert_eq!(r.trace.len(), 3);
        assert!((r.distance - (50.0_f32.hypot(1.0) + 100.0)).abs() < 0.01, "{}", r.distance);
        assert!((r.secondes.unwrap() - (50.0_f32.hypot(1.0) / 2.0 + 100.0)).abs() < 0.01);
        // Sur le second segment : le premier point est franchi.
        let r = restant(BREST, &points, BREST.offset([99.0, 40.0])).unwrap();
        assert_eq!(r.trace.len(), 2);
        assert!((r.distance - 60.0_f32.hypot(1.0)).abs() < 0.01);
        // Arrivée : il ne reste que le dernier point.
        let r = restant(BREST, &points, BREST.offset([100.0, 100.0])).unwrap();
        assert!(r.distance < 0.01);
        assert!(restant(BREST, &[], BREST).is_none());
    }

    #[test]
    fn vitesse_nulle_sans_duree() {
        let points = [pt(10.0, 0.0, 0.0), pt(20.0, 0.0, 1.0)];
        let r = restant(BREST, &points, BREST).unwrap();
        assert_eq!(r.secondes, None);
        assert!((r.distance - 20.0).abs() < 0.01);
    }

    pub(crate) fn unite(numero: u32, pos: Pos) -> UniteVue {
        UniteVue {
            numero,
            genre: 0,
            pos,
            cap: 0,
            drapeaux: 0,
            but: Some(BREST.offset([100.0, 100.0])),
            vehicule: None,
            munitions: [None; 4],
            secondee: false,
            tourelle: None,
            sante: None,
            tache: Default::default(),
        }
    }

    #[test]
    fn route_de_la_selection() {
        let (a, b) = (unite(1, BREST), unite(2, BREST.offset([0.0, 50.0])));
        let pret = |points: Vec<PointItineraire>| ItineraireRecu {
            etat: EtatItineraire::Pret,
            depart: BREST,
            points,
            suite: Default::default(),
        };
        let mut its = BTreeMap::new();
        assert_eq!(route(&[&a, &b], false, &its), Route::Droite);
        its.insert(1, pret(vec![pt(100.0, 0.0, 1.0), pt(100.0, 100.0, 1.0)]));
        its.insert(
            2,
            ItineraireRecu { etat: EtatItineraire::Calcul, depart: BREST, points: vec![], suite: Default::default() },
        );
        assert_eq!(route(&[&a, &b], false, &its), Route::Calcul);
        its.insert(
            2,
            ItineraireRecu { etat: EtatItineraire::Echec, depart: BREST, points: vec![], suite: Default::default() },
        );
        assert_eq!(route(&[&a, &b], false, &its), Route::Aucune);
        // La plus longue à arriver : b va droit à 100 m, a fait 200 m.
        its.insert(
            2,
            ItineraireRecu {
                etat: EtatItineraire::Pret,
                depart: b.pos,
                points: vec![pt(100.0, 100.0, 1.0)],
                suite: Default::default(),
            },
        );
        match route(&[&a, &b], false, &its) {
            Route::Reelle(r) => assert!((r.distance - 200.0).abs() < 0.01, "{}", r.distance),
            r => panic!("{r:?}"),
        }
        assert_eq!(route(&[&a, &b], true, &its), Route::Droite);
    }
}
