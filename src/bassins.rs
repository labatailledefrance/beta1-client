//! Bassins des ports (LOCATIONS, ports) : un navire trop long pour les quais d'un port, ou trop profond pour l'eau qu'il
//! y a, reste au mouillage, servi par des chalands, à une part du débit ([`beta1_common::catalogue::Bassin`]).
//!
//! Le serveur en décide à chaque seconde ; le client refait son calcul pour dire pourquoi, et jusqu'à quand.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Acces, Escale, TypeNavire};
use beta1_common::geo::Pos;
use beta1_common::marees::{Arguments, Constantes, Marees};

use crate::ciel::{date_locale, heure_locale};

/// Au-delà de ce délai (ms), on n'annonce plus l'heure où l'eau suffira : deux jours.
const HORIZON: i64 = 48 * 3_600_000;
/// Marnage (m) en dessous duquel on ne parle pas de la marée.
const MARNAGE_SENSIBLE: f32 = 0.5;

/// La mer, à cette heure ; sans marées, ou sans heure, elle est à son plus bas.
#[derive(Clone, Copy, Default)]
pub struct Mer<'a> {
    pub marees: Option<&'a Marees>,
    /// Heure UTC (ms).
    pub heure: Option<i64>,
}

impl<'a> Mer<'a> {
    /// Marée d'un port en `p` : celle de la côte la plus proche.
    fn a(&self, p: Pos) -> Option<(&'a Marees, &'a Constantes)> {
        let m = self.marees?;
        Some((m, m.cote(p)?))
    }
}

/// Où se met un navire arrêté dans un port ; un train, dans sa gare, est toujours à quai.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    AQuai,
    /// Au mouillage : les quais sont trop courts.
    TropLong,
    /// Au mouillage : pas assez d'eau avant ce moment, en mots ; `None` : pas d'ici [`HORIZON`].
    TropProfond(Option<String>),
}

impl Place {
    /// Celle d'un navire de type `t` à l'escale `e`, dans un port en `p`.
    pub fn new(e: &Escale, t: &TypeNavire, p: Pos, mer: Mer) -> Place {
        let ici = mer.a(p).zip(mer.heure);
        let acces = match e.acces(t, 0.0) {
            Acces::TropProfond => e.acces(t, ici.map_or(0.0, |((m, c), ms)| m.eau(c, &Arguments::new(ms)) as f32)),
            autre => autre,
        };
        let quand = || {
            let ((m, c), ms) = ici?;
            let eau = e.bassin?.eau(t);
            // Plus que la plus haute mer : inutile de chercher.
            let jamais = eau > marnage(c);
            let q = (!jamais).then(|| m.attente(c, f64::from(eau), ms, ms + HORIZON)).flatten()?;
            let zone = p.tile.zone();
            let (jour, heure) = (date_locale(zone, q), heure_locale(zone, q));
            Some(if jour == date_locale(zone, ms) { heure } else { format!("{jour} à {heure}") })
        };
        match acces {
            Acces::AQuai => Place::AQuai,
            Acces::TropLong => Place::TropLong,
            Acces::TropProfond => Place::TropProfond(quand()),
        }
    }

    /// Part du débit et des passages de l'escale qu'on y trouve.
    pub fn part(&self, e: &Escale) -> f32 {
        e.part(match self {
            Place::AQuai => Acces::AQuai,
            Place::TropLong => Acces::TropLong,
            Place::TropProfond(_) => Acces::TropProfond,
        })
    }

    /// Un navire qui a cette place dans le port `port`, en mots.
    pub fn dire(&self, port: &str) -> String {
        match self {
            Place::AQuai => format!("À quai : {port}"),
            Place::TropLong => format!("Au mouillage : {port}, quais trop courts pour lui"),
            Place::TropProfond(Some(q)) => format!("Au mouillage : {port}, trop peu d'eau avant {q}"),
            Place::TropProfond(None) => format!("Au mouillage : {port}, trop peu d'eau d'ici deux jours"),
        }
    }
}

/// Plus fort marnage de la tile de `c` (m).
fn marnage(c: &Constantes) -> f32 {
    f32::from(c.plus_haute.saturating_sub(c.plus_basse)) / 100.0
}

/// L'eau qu'il y a aux quais d'un port.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eau {
    /// Tirant d'eau qu'il admet à cette heure (m).
    pub profondeur: f32,
    /// Elle monte, ou elle descend ; `None` : une mer presque sans marée.
    pub monte: Option<bool>,
}

/// L'eau aux quais de l'escale `e`, dans un port en `p`, à cette heure ; `None` : il n'a pas de limite.
pub fn eau(e: &Escale, p: Pos, mer: Mer) -> Option<Eau> {
    let tirant = e.bassin?.tirant;
    let Some(((m, c), ms)) = mer.a(p).zip(mer.heure).filter(|((_, c), _)| marnage(c) >= MARNAGE_SENSIBLE) else {
        return Some(Eau { profondeur: tirant, monte: None });
    };
    let a = |ms| m.eau(c, &Arguments::new(ms)) as f32;
    let ici = a(ms);
    Some(Eau { profondeur: tirant + ici, monte: Some(a(ms + 600_000) > ici) })
}

/// Ce qui retiendra au mouillage, à l'escale `e` d'un port en `p`, l'un de ces navires ; `None` : ils y viennent tous à
/// quai, à toute heure.
pub fn reserve(e: &Escale, navires: &[&TypeNavire], p: Pos, mer: Mer) -> Option<&'static str> {
    let trop_long = navires.iter().any(|t| e.acces(t, f32::INFINITY) == Acces::TropLong);
    let eau = e.bassin.map_or(0.0, |b| navires.iter().map(|t| b.eau(t)).fold(0.0, f32::max));
    let marnage = mer.a(p).map_or(0.0, |(_, c)| marnage(c));
    if trop_long {
        Some("quais trop courts")
    } else if eau > marnage {
        Some("trop peu profond")
    } else {
        (eau > 0.0).then_some("à quai à marée haute")
    }
}

/// Places des navires au port, à la minute : chercher l'heure de la marée à chaque état reçu coûterait pour rien.
#[derive(Default)]
pub struct Places {
    minute: i64,
    /// Par navire : son port, et sa place.
    connues: BTreeMap<u32, (Pos, Place)>,
}

impl Places {
    /// Place du navire `numero`, de type `t`, à l'escale `e` d'un port en `p`.
    pub fn de(&mut self, numero: u32, (e, p): (&Escale, Pos), t: &TypeNavire, mer: Mer) -> Place {
        let minute = mer.heure.unwrap_or_default().div_euclid(60_000);
        if minute != self.minute {
            *self = Places { minute, connues: BTreeMap::new() };
        }
        if let Some((_, place)) = self.connues.get(&numero).filter(|x| x.0 == p) {
            return place.clone();
        }
        let place = Place::new(e, t, p, mer);
        // Les marées ne sont pas encore lues : rien à retenir.
        if mer.marees.is_some() {
            self.connues.insert(numero, (p, place.clone()));
        }
        place
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, avec_navires};
    use beta1_common::catalogue::Bassin;

    /// Marée d'une tile : la seule onde M2, de 2 m, autour du niveau moyen.
    fn marees() -> Marees {
        let m2 = beta1_common::marees::onde_par_nom("M2").unwrap() as u8;
        let (tile, ondes) = (BREST.tile, vec![(2000, 0)]);
        let c = Constantes { tile, niveau_moyen: 0, plus_haute: 210, plus_basse: -210, ondes };
        Marees::new(vec![m2], vec![c]).unwrap()
    }

    /// Une escale de 60 unités par minute, à 1 500 m, qui a des grues, avec ces quais.
    pub(crate) fn escale(bassin: Option<Bassin>) -> Escale {
        Escale { portee: 1_500.0, debit: 100.0, levage: 20.0, passages: 60.0, rail: false, bassin }
    }

    /// Quais de 120 m et de 4 m d'eau ; la moitié du débit au mouillage.
    pub(crate) const COURTS: Bassin = Bassin { longueur: 120.0, tirant: 4.0, chalands: 0.5 };

    #[test]
    fn l_eau_des_quais_suit_la_maree() {
        let (e, marees) = (escale(Some(COURTS)), marees());
        let depart = 1_800_000_000_000;
        let basse = marees.extremes(BREST.tile, depart, depart + 86_400_000).iter().find(|x| !x.2).unwrap().0;
        let a = |heure| eau(&e, BREST, Mer { marees: Some(&marees), heure: Some(heure) }).unwrap();
        let (creux, plein) = (a(basse), a(basse + 6 * 3_600_000));
        assert!(creux.profondeur >= COURTS.tirant && creux.profondeur < COURTS.tirant + 0.5, "{creux:?}");
        assert!(plein.profondeur > creux.profondeur + 3.0, "{plein:?}");
        assert_eq!((a(basse + 3_600_000).monte, a(basse - 3_600_000).monte), (Some(true), Some(false)));
        // Sans marées, l'eau de la plus basse mer ; sans bassin, aucune limite.
        assert_eq!(eau(&e, BREST, Mer::default()), Some(Eau { profondeur: COURTS.tirant, monte: None }));
        assert_eq!(eau(&escale(None), BREST, Mer::default()), None);
    }

    #[test]
    fn au_mouillage_jusqu_a_la_maree() {
        let navire = |longueur, tirant_eau| TypeNavire { longueur, tirant_eau, ..avec_navires().navires()[1].clone() };
        let (e, marees) = (escale(Some(COURTS)), marees());
        let depart = 1_800_000_000_000;
        let basse = marees.extremes(BREST.tile, depart, depart + 86_400_000).iter().find(|x| !x.2).unwrap().0;
        let mer = |heure| Mer { marees: Some(&marees), heure: Some(heure) };
        let place = |t: &TypeNavire, heure| Place::new(&e, t, BREST, mer(heure));
        assert_eq!(place(&navire(100.0, 3.0), basse), Place::AQuai);
        assert_eq!(place(&navire(130.0, 3.0), basse), Place::TropLong);
        // Deux mètres de plus que la basse mer : il les attend, et les a quelques heures après.
        let profond = navire(100.0, 6.0);
        let Place::TropProfond(Some(quand)) = place(&profond, basse) else { panic!("il y a assez d'eau") };
        assert!(quand.contains(" h "), "{quand}");
        assert_eq!(place(&profond, basse + 5 * 3_600_000), Place::AQuai);
        // Plus que n'en donne aucune marée, ou sans marées.
        assert_eq!(place(&navire(100.0, 9.0), basse), Place::TropProfond(None));
        assert_eq!(Place::new(&e, &profond, BREST, Mer::default()), Place::TropProfond(None));
        assert_eq!((Place::AQuai.part(&e), Place::TropLong.part(&e)), (1.0, 0.5));
        assert_eq!(
            Place::TropProfond(Some("14 h 20".into())).dire("Brest"),
            "Au mouillage : Brest, trop peu d'eau avant 14 h 20"
        );
        // Ce qu'on en dit avant de l'y envoyer.
        let dit = |t: &[&TypeNavire], e: &Escale| reserve(e, t, BREST, mer(basse));
        let petit = navire(100.0, 3.0);
        assert_eq!(dit(&[&petit], &e), None);
        assert_eq!(dit(&[&petit, &profond], &e), Some("à quai à marée haute"));
        assert_eq!(dit(&[&navire(100.0, 9.0)], &e), Some("trop peu profond"));
        assert_eq!(dit(&[&navire(130.0, 9.0)], &e), Some("quais trop courts"));
        assert_eq!(dit(&[&navire(130.0, 9.0)], &escale(None)), None);
    }

    #[test]
    fn une_place_est_revue_chaque_minute() {
        let marees = marees();
        let depart = 1_800_000_000_000;
        let pleine = marees.extremes(BREST.tile, depart, depart + 86_400_000).iter().find(|x| x.2).unwrap().0;
        let (e, mut places) = (escale(Some(COURTS)), Places::default());
        let t = TypeNavire { longueur: 100.0, tirant_eau: 6.0, ..avec_navires().navires()[1].clone() };
        let mut a = |marees, heure| places.de(7, (&e, BREST), &t, Mer { marees, heure: Some(heure) });
        assert_eq!(a(None, pleine), Place::TropProfond(None));
        assert_eq!(a(Some(&marees), pleine), Place::AQuai);
        assert!(matches!(a(Some(&marees), pleine + 6 * 3_600_000), Place::TropProfond(Some(_))));
    }
}
