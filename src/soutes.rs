//! Soutes des navires (G-01, D-02), en logique pure : ce que ceux qu'on a choisis ont pour eux, carburant et obus, et
//! ce que leur canon atteint.
//!
//! En haute mer, le serveur compte la traversée d'avance : le carburant qu'il donne est celui de l'arrivée.

use std::collections::BTreeSet;

use beta1_common::catalogue::{Catalogue, TypeNavire};
use beta1_common::geo::Pos;
use beta1_common::protocol::{CaleVue, NavireVue};

use crate::commandement::distance;
use crate::nombres::milliers;
use crate::state::ClientState;

/// Les soutes des navires choisis, en mots, pour leur panneau.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Etat {
    /// « Carburant : 63 %, environ 12 600 km » ; de plusieurs, le plus à court.
    pub carburant: Option<String>,
    /// Il est sous le seuil de l'alerte.
    pub bas: bool,
    /// « Obus de canon : 340 sur 400 ».
    pub obus: Option<String>,
    /// L'un d'eux attend un plein pour traverser.
    pub attend: bool,
    /// Et ses réservoirs sont pleins : aucun plein n'y suffira.
    pub trop_loin: bool,
}

/// Les soutes des navires choisis ; `None` : aucun n'a de carburant ni de canon, ou on n'en sait rien.
pub fn etat(s: &ClientState, choisis: &BTreeSet<u32>) -> Option<Etat> {
    let c = s.catalogue.as_ref()?;
    let genre = |n: u32| c.navires().get(usize::from(s.genre_navire(n)?));
    let liste: Vec<(&CaleVue, &TypeNavire)> = choisis.iter().filter_map(|n| s.cales.get(n).zip(genre(*n))).collect();
    let part = |x: &CaleVue| f32::from(x.carburant.unwrap_or(u8::MAX)) / 255.0;
    let moteurs = liste.iter().filter_map(|(x, t)| Some((*x, t.propulsion.filter(|_| x.carburant.is_some())?)));
    let court = moteurs.clone().min_by(|a, b| part(a.0).total_cmp(&part(b.0)).then(a.0.numero.cmp(&b.0.numero)));
    let carburant = court.map(|(x, p)| {
        let quand = if s.haute_mer.traversee(x.numero).is_some_and(|t| t.au_large) { " à l'arrivée" } else { "" };
        let pourcent = (part(x) * 100.0).round();
        let loin = distance(p.autonomie(p.reservoir * part(x)) as f32);
        let plusieurs = if moteurs.clone().count() > 1 { ", le plus à court" } else { "" };
        format!("Carburant{quand} : {pourcent} %, environ {loin}{plusieurs}")
    });
    let canons = liste.iter().filter_map(|(x, t)| Some((u64::from(x.obus?), u64::from(t.canon?.dotation))));
    let (obus, dotation) = canons.fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let e = Etat {
        carburant,
        bas: court.is_some_and(|(x, p)| part(x) < p.seuil_bas),
        obus: (dotation > 0).then(|| format!("Obus de canon : {} sur {}", milliers(obus), milliers(dotation))),
        attend: liste.iter().any(|(x, _)| x.attend),
        trop_loin: liste.iter().any(|(x, _)| x.attend && x.carburant == Some(u8::MAX)),
    };
    (e.carburant.is_some() || e.obus.is_some()).then_some(e)
}

/// Ce que fait un navire choisi qui n'a pas de quoi traverser, quand il n'est pas déjà en haute mer.
pub fn attente(e: Option<&Etat>) -> Option<(&'static str, String)> {
    let e = e.filter(|e| e.attend)?;
    let quoi =
        if e.trop_loin { "trop loin pour ses réservoirs, même pleins" } else { "attend un plein pour traverser" };
    Some(("Haute mer", quoi.to_owned()))
}

/// Navires choisis qui ont un canon : (numéro, où il est, portée minimale, portée maximale).
pub fn canons(c: &Catalogue, navires: &[NavireVue], choisis: &BTreeSet<u32>) -> Vec<(u32, Pos, f32, f32)> {
    let portees = |genre: u16| {
        let arme = c.navires().get(usize::from(genre))?.canon?.arme;
        c.armes().get(usize::from(arme.0))?.indirect.map(|i| (i.portee_min, i.portee_max))
    };
    let choisi = navires.iter().filter(|n| choisis.contains(&n.numero));
    choisi.filter_map(|n| portees(n.genre).map(|(min, max)| (n.numero, n.pos, min, max))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{avec_navires, n};
    use beta1_common::catalogue::{CanonNaval, Contenu, IdArme, IdRessource, Propulsion};

    /// Un ferry (1) de 1 000 km d'autonomie, armé d'un canon qui porte de 1 à 30 km.
    fn catalogue() -> Catalogue {
        let armes = crate::state::tests::catalogue_artillerie();
        let mut navires = avec_navires().navires().to_vec();
        let moteurs =
            Propulsion { carburant: IdRessource(0), reservoir: 50_000.0, consommation: 0.05, seuil_bas: 0.25 };
        navires[1].propulsion = Some(moteurs);
        navires[1].canon = Some(CanonNaval { arme: IdArme(1), dotation: 400 });
        Catalogue::new(Contenu { navires, ..armes.contenu().clone() }).unwrap()
    }

    fn soute(numero: u32, carburant: u8, obus: u16, attend: bool) -> (u32, CaleVue) {
        (numero, CaleVue { numero, carburant: Some(carburant), obus: Some(obus), attend, ..CaleVue::default() })
    }

    #[test]
    fn carburant_et_obus_des_navires_choisis() {
        let mut s = ClientState { catalogue: Some(catalogue()), ..ClientState::default() };
        s.navires = vec![n(1, 0, 0.0), n(2, 1, 100.0), n(3, 1, 200.0)];
        s.cales = [soute(2, 204, 340, false), soute(3, 51, 60, true)].into();
        let choix = |n: &[u32]| n.iter().copied().collect::<BTreeSet<u32>>();
        assert_eq!(etat(&s, &choix(&[1])), None, "le serveur n'en dit rien");
        let un = etat(&s, &choix(&[2])).unwrap();
        assert_eq!(un.carburant.as_deref(), Some("Carburant : 80 %, environ 800 km"));
        assert_eq!(un.obus.as_deref(), Some("Obus de canon : 340 sur 400"));
        assert!(!un.bas && attente(Some(&un)).is_none());
        // De plusieurs, celui qui en a le moins.
        let deux = etat(&s, &choix(&[2, 3])).unwrap();
        assert_eq!(deux.carburant.as_deref(), Some("Carburant : 20 %, environ 200 km, le plus à court"));
        assert_eq!(deux.obus.as_deref(), Some("Obus de canon : 400 sur 800"));
        assert!(deux.bas && attente(Some(&deux)).is_some_and(|x| x.1.starts_with("attend un plein")));
        s.cales.insert(3, soute(3, u8::MAX, 60, true).1);
        assert!(attente(etat(&s, &choix(&[3])).as_ref()).is_some_and(|x| x.1.starts_with("trop loin")));
        // En haute mer, c'est celui de l'arrivée.
        let traversee = crate::haute_mer::tests::traversee(2, true);
        s.haute_mer.recevoir(0, vec![beta1_common::protocol::TraverseeVue { genre: 1, ..traversee }]);
        s.navires.clear();
        let e = etat(&s, &choix(&[2])).unwrap();
        assert_eq!(e.carburant.as_deref(), Some("Carburant à l'arrivée : 80 %, environ 800 km"));
    }

    #[test]
    fn les_canons_des_navires_choisis() {
        let flotte = [n(1, 0, 0.0), n(2, 1, 100.0), n(3, 1, 200.0)];
        let choix: BTreeSet<u32> = [1, 2].into();
        assert_eq!(canons(&catalogue(), &flotte, &choix), [(2, flotte[1].pos, 1000.0, 30_000.0)]);
        assert!(canons(&avec_navires(), &flotte, &choix).is_empty(), "aucun n'est armé");
    }
}
