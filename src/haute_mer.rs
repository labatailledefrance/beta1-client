//! Haute mer (G-01), en logique pure : les navires qui passent d'un territoire à un autre, hors de toute tile.
//!
//! Le serveur ne décrit une traversée que quand elle change (départ, ordre, arrivée) : il donne la route et la
//! vitesse, et le client y fait avancer le navire lui-même. Comme un colis suivi par son plan de transport : on
//! sait où il est sans qu'il ait à le redire.

use std::collections::BTreeSet;

use beta1_common::geo::Pos;
use beta1_common::geodesie::{self, Geo};
use beta1_common::protocol::{EnMer, TICKS_PER_SECOND, TraverseeVue};

/// Pas du tracé d'une route (m) : le long d'un grand cercle, un trait plus court ne s'y distingue pas de l'arc.
const PAS: f64 = 100_000.0;

/// Les traversées, au dernier message, et le tick où elles ont été relevées.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HauteMer {
    tick: u64,
    navires: Vec<TraverseeVue>,
    /// Revenus de haute mer, dont le serveur n'a pas encore redonné la position.
    revenus: BTreeSet<u32>,
}

impl HauteMer {
    /// Reçoit toutes les traversées, relevées au tick `tick`.
    pub fn recevoir(&mut self, tick: u64, navires: Vec<TraverseeVue>) {
        let avant = std::mem::replace(&mut self.navires, navires);
        self.tick = tick;
        let partis: BTreeSet<u32> = self.au_large().map(|t| t.numero).collect();
        self.revenus.extend(avant.iter().filter(|t| t.au_large).map(|t| t.numero));
        self.revenus.retain(|n| !partis.contains(n));
    }

    /// Une liste entière de positions est arrivée : les navires revenus y sont.
    pub fn positions_recues(&mut self) {
        self.revenus.clear();
    }

    /// La traversée du navire `numero` : en cours, ou à venir s'il va encore prendre le large.
    pub fn traversee(&self, numero: u32) -> Option<&TraverseeVue> {
        self.navires.iter().find(|t| t.numero == numero)
    }

    /// Navires en haute mer : ils ne sont dans aucune tile.
    pub fn au_large(&self) -> impl Iterator<Item = &TraverseeVue> {
        self.navires.iter().filter(|t| t.au_large)
    }

    /// Navires que le serveur ne montre que par leur traversée, ou dont elle vient de finir.
    pub fn numeros(&self) -> impl Iterator<Item = u32> + '_ {
        self.au_large().map(|t| t.numero).chain(self.revenus.iter().copied())
    }

    /// Où en est une traversée au tick `tick`.
    pub fn avancee(&self, t: &TraverseeVue, tick: u64) -> EnMer {
        t.apres(tick.saturating_sub(self.tick) as f64 / f64::from(TICKS_PER_SECOND))
    }

    /// Ce qui reste d'une route au tick `tick`, jusqu'au but : des points assez serrés pour suivre les grands
    /// cercles.
    pub fn trace(&self, t: &TraverseeVue, tick: u64) -> Vec<Geo> {
        let m = self.avancee(t, tick);
        let suite = t.etapes.iter().skip(m.suivante).map(|e| e.geo()).chain(t.but.and_then(geodesie::geo_de));
        let mut trace = vec![m.pos];
        for g in suite.filter(|_| t.but.is_some()) {
            let de = trace[trace.len() - 1];
            let n = (geodesie::distance(de, g) / PAS).ceil().max(1.0) as u32;
            trace.extend((1..=n).map(|k| geodesie::entre(de, g, f64::from(k) / f64::from(n))));
        }
        trace
    }
}

/// Le navire en `de` doit prendre la haute mer pour aller en `a` : les tiles n'y mènent pas.
pub fn separes(c: Option<&beta1_common::catalogue::Catalogue>, de: Pos, a: Pos) -> bool {
    c.and_then(|c| c.oceans()).is_some_and(|o| o.separes(de, a))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::protocol::EtapeMer;

    pub(crate) const IROISE: Geo = Geo { lat: 48.35, lon: -5.9 };
    pub(crate) const ANTILLES: Geo = Geo { lat: 16.7, lon: -60.4 };

    /// De l'Iroise aux Antilles, à 10 m/s.
    pub(crate) fn traversee(numero: u32, au_large: bool) -> TraverseeVue {
        TraverseeVue {
            numero,
            genre: 0,
            rang: 0,
            au_large,
            but: geodesie::dans_zone(1, Geo { lat: 14.6, lon: -61.1 }),
            unites: 120,
            embarcations: 2,
            tonnes: 1_254,
            colons: 0,
            convoi: None,
            etapes: vec![EtapeMer::new(IROISE, 10.0), EtapeMer::new(ANTILLES, 10.0)],
        }
    }

    #[test]
    fn un_navire_avance_sans_message() {
        let mut m = HauteMer::default();
        m.recevoir(1_000, vec![traversee(7, true), traversee(8, false)]);
        let heure = 3_600 * u64::from(TICKS_PER_SECOND);
        let ou = |n: u32, tick: u64| m.avancee(m.traversee(n).unwrap(), tick);
        assert!((geodesie::distance(ou(7, 1_000 + heure).pos, IROISE) - 36_000.0).abs() < 5.0);
        assert!(ou(7, 1_000 + heure).distance < ou(7, 1_000).distance);
        // Celui-ci n'a pas encore pris le large.
        assert_eq!(ou(8, 1_000 + heure).pos, ou(8, 1_000).pos);
        assert_eq!(m.au_large().map(|t| t.numero).collect::<Vec<_>>(), [7]);
    }

    #[test]
    fn la_route_suit_le_grand_cercle_jusqu_au_but() {
        let mut m = HauteMer::default();
        m.recevoir(0, vec![traversee(7, true)]);
        let t = m.traversee(7).unwrap();
        let trace = m.trace(t, 0);
        assert!(geodesie::distance(trace[0], IROISE) < 5.0);
        assert!(trace.windows(2).all(|w| geodesie::distance(w[0], w[1]) <= PAS * 1.001));
        let but = t.but.and_then(geodesie::geo_de).unwrap();
        assert!(geodesie::distance(trace[trace.len() - 1], but) < 5.0);
        // Stoppé, il n'a plus de route.
        m.recevoir(0, vec![TraverseeVue { but: None, ..traversee(7, true) }]);
        assert_eq!(m.trace(m.traversee(7).unwrap(), 500).len(), 1);
    }

    #[test]
    fn un_navire_revenu_reste_connu_jusqu_a_sa_position() {
        let mut m = HauteMer::default();
        m.recevoir(0, vec![traversee(7, true), traversee(8, false)]);
        assert_eq!(m.numeros().collect::<Vec<_>>(), [7]);
        m.recevoir(50, vec![traversee(8, false)]);
        assert_eq!(m.numeros().collect::<Vec<_>>(), [7]);
        // Il repart avant : une seule fois.
        m.recevoir(60, vec![traversee(7, true)]);
        assert_eq!(m.numeros().collect::<Vec<_>>(), [7]);
        m.recevoir(70, Vec::new());
        m.positions_recues();
        assert_eq!(m.numeros().count(), 0);
    }
}
