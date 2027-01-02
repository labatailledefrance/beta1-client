//! Itinéraires réels de la sélection : le client demande au serveur ceux des unités au
//! sol choisies ([`ClientMessage::Suivre`]), le serveur les renvoie quand ils changent
//! (nouveau trajet, détour, échec, arrivée) et le client retire lui-même les pas franchis
//! en plaçant l'unité sur la polyligne.
//!
//! Comme un abonnement à un flux d'événements : on déclare ce qu'on veut suivre, on ne
//! reçoit que les changements, et l'état courant se déduit du dernier événement et de la
//! position de l'unité.

use std::collections::BTreeMap;

use beta1_common::geo::Pos;
use beta1_common::protocol::{
    AeronefVue, ClientMessage, EtatItineraire, ItineraireVue, MAX_SUIVIES, NavireVue, Parcours, PointItineraire,
    UniteVue,
};

use crate::selection::Selection;

/// Itinéraire reçu d'une unité suivie.
#[derive(Debug, Clone, PartialEq)]
pub struct ItineraireRecu {
    /// État.
    pub etat: EtatItineraire,
    /// Position de l'unité à la réception : départ du premier segment.
    pub depart: Pos,
    /// Points restants à la réception, l'arrivée en dernier.
    pub points: Vec<PointItineraire>,
    /// Suite de son parcours : les points de passage après celui-ci (D-02).
    pub suite: Parcours,
}

impl ItineraireRecu {
    /// Itinéraire `i` reçu quand l'unité était en `depart` (le premier point s'il n'est pas connu).
    pub fn new(i: ItineraireVue, depart: Option<Pos>) -> ItineraireRecu {
        // Sans point ni position (aucun itinéraire, unité hors de vue), le départ ne sert pas.
        let nulle = Pos { tile: beta1_common::geo::TileId { ix: 0, iy: 0 }, local: [0.0, 0.0] };
        let depart = depart.or_else(|| i.points.first().map(|p| p.pos)).unwrap_or(nulle);
        ItineraireRecu { etat: i.etat, depart, points: i.points, suite: i.suite }
    }

    /// Ce qui reste depuis `pos` ; `None` sans itinéraire prêt.
    pub fn restant(&self, pos: Pos) -> Option<Restant> {
        (self.etat == EtatItineraire::Pret).then(|| restant(self.depart, &self.points, pos)).flatten()
    }
}

/// Reste d'un itinéraire depuis la position courante de l'unité.
#[derive(Debug, Clone, PartialEq)]
pub struct Restant {
    /// Polyligne de la position de l'unité à l'arrivée.
    pub trace: Vec<Pos>,
    /// Longueur (m).
    pub distance: f32,
    /// Durée (s) aux vitesses des segments ; `None` si l'un d'eux est à vitesse nulle.
    pub secondes: Option<f32>,
}

/// Distance de `p` au segment `a`–`b`, et la fraction de `a` à `b` du point le plus proche.
fn au_segment(a: Pos, b: Pos, p: Pos) -> (f32, f32) {
    let (ab, ap) = (a.vector_to(b), a.vector_to(p));
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 0.0 { ((ap[0] * ab[0] + ap[1] * ab[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (ap[0] - ab[0] * t, ap[1] - ab[1] * t);
    ((dx * dx + dy * dy).sqrt(), t)
}

/// Reste de l'itinéraire `depart` → `points` pour une unité en `pos` : elle est sur le
/// segment le plus proche (le premier en cas d'égalité), le reste commence au bout de
/// celui-ci. `None` sans point.
pub fn restant(depart: Pos, points: &[PointItineraire], pos: Pos) -> Option<Restant> {
    let fin = points.last()?.pos;
    let sommet = |i: usize| if i == 0 { depart } else { points[i - 1].pos };
    // Segment i : du sommet i au point i, parcouru à la vitesse du point i.
    let (mut meilleur, mut d_min) = (0, f32::INFINITY);
    for (i, p) in points.iter().enumerate() {
        let (d, _) = au_segment(sommet(i), p.pos, pos);
        if d < d_min {
            (meilleur, d_min) = (i, d);
        }
    }
    let mut trace = Vec::with_capacity(points.len() - meilleur + 1);
    trace.push(pos);
    let (mut distance, mut secondes, mut de) = (0.0, Some(0.0), pos);
    for p in &points[meilleur..] {
        let l = de.distance(p.pos);
        distance += l;
        let v = p.vitesse_ms();
        secondes = secondes.and_then(|s| (v > 0.0).then(|| s + l / v));
        trace.push(p.pos);
        de = p.pos;
    }
    debug_assert_eq!(trace.last().copied(), Some(fin));
    Some(Restant { trace, distance, secondes })
}

/// Unités à suivre pour la sélection : les unités au sol, les aéronefs, les navires et les trains choisis, par numéro
/// croissant, [`MAX_SUIVIES`] au plus. Un aéronef posé sans passagers aussi : il a peut-être du fret, que le serveur ne dit
/// que de ceux qu'on suit. Puis, s'il reste de la place, les `autres` dont on veut la cargaison sans les avoir choisis.
pub fn a_suivre(
    sel: &Selection,
    (unites, aeronefs): (&[UniteVue], &[AeronefVue]),
    (navires, trains): (&[NavireVue], &[u32]),
    autres: &[u32],
) -> Vec<u32> {
    let numeros = unites.iter().map(|u| u.numero).chain(navires.iter().map(|n| n.numero));
    let numeros = numeros.chain(aeronefs.iter().map(|a| a.numero));
    let numeros = numeros.chain(trains.iter().copied());
    let mut n: Vec<u32> = numeros.filter(|n| sel.0.contains(n)).collect();
    n.sort_unstable();
    n.dedup();
    n.truncate(MAX_SUIVIES);
    for x in autres {
        if n.len() < MAX_SUIVIES && !n.contains(x) {
            n.push(*x);
        }
    }
    n.sort_unstable();
    n
}

/// Abonnement en cours : la liste envoyée au serveur.
#[derive(Debug, Default)]
pub struct Abonnement {
    envoye: Option<Vec<u32>>,
}

impl Abonnement {
    /// Message à envoyer si la liste `voulue` diffère de la dernière envoyée.
    pub fn message(&mut self, voulue: Vec<u32>) -> Option<ClientMessage> {
        if self.envoye.as_ref() == Some(&voulue) {
            return None;
        }
        self.envoye = Some(voulue.clone());
        Some(ClientMessage::Suivre { unites: voulue })
    }

    /// Liste envoyée (vide avant le premier envoi).
    pub fn suivies(&self) -> &[u32] {
        self.envoye.as_deref().unwrap_or_default()
    }

    /// Connexion perdue : tout est à renvoyer.
    pub fn oublier(&mut self) {
        self.envoye = None;
    }
}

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
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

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

    fn unite(numero: u32, pos: Pos) -> UniteVue {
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
    fn suivies_et_abonnement() {
        let sel = Selection([3, 1, 40, 2].into_iter().collect());
        let unites: Vec<UniteVue> = (0..40).map(|n| unite(n, BREST)).collect();
        // 40 n'est pas une unité au sol vue (aéronef, chantier) : pas suivie.
        assert_eq!(a_suivre(&sel, (&unites, &[]), (&[], &[]), &[]), vec![1, 2, 3]);
        // Un aéronef posé, vide : il a peut-être du fret.
        let pose = |n| crate::selection::tests::nh90(n, [0.0, 0.0], beta1_common::protocol::PhaseVol::Pose);
        assert_eq!(a_suivre(&sel, (&[], &[pose(3), pose(40), pose(41)]), (&[], &[]), &[]), vec![3, 40]);
        // Un camion près de lui, qu'on n'a pas choisi : une fois, et jamais à la place d'un choisi.
        assert_eq!(a_suivre(&sel, (&[], &[pose(3)]), (&[], &[]), &[7, 3, 1, 7]), vec![1, 3, 7]);
        let tout = Selection((0..100).collect());
        assert_eq!(a_suivre(&tout, (&unites, &[]), (&[], &[]), &[200]), (0..MAX_SUIVIES as u32).collect::<Vec<_>>());
        let mut a = Abonnement::default();
        assert_eq!(a.message(vec![1, 2]), Some(ClientMessage::Suivre { unites: vec![1, 2] }));
        assert_eq!(a.message(vec![1, 2]), None);
        assert_eq!(a.suivies(), &[1, 2]);
        a.oublier();
        assert!(a.message(vec![1, 2]).is_some());
        assert_eq!(a.message(vec![]), Some(ClientMessage::Suivre { unites: vec![] }));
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
