//! Unités extrapolées entre deux états du serveur.
//!
//! Le serveur envoie les unités à 10 Hz, sans leur vitesse ; le ping et la
//! gigue espacent les réceptions. Sans rien faire, un soldat qui marche
//! avance par sauts. Comme un client NTP qui estime la dérive de l'horloge
//! entre deux synchronisations, on estime la vitesse de chaque unité sur ses
//! deux derniers états, et on la fait avancer à cette vitesse jusqu'à l'état
//! suivant ([`ESTIME_MAX`] au plus). L'unité affichée rejoint en douceur sa
//! position estimée ; au-delà de [`SAUT`], elle y saute.

use std::collections::BTreeMap;

use beta1_common::geo::Pos;
use beta1_common::protocol::{TICKS_PER_SECOND, U_EN_MARCHE, UniteVue};

/// Durée au plus de l'estime après le dernier état (s) : au-delà, l'unité attend.
pub const ESTIME_MAX: f32 = 0.5;
/// Vitesse au-delà de laquelle l'écart n'est pas un déplacement (téléportation, déploiement) (m/s).
pub const VITESSE_MAX: f32 = 30.0;
/// Écart au-delà duquel l'unité affichée saute à sa position (m).
pub const SAUT: f32 = 10.0;
/// Rappel de l'unité affichée vers sa position estimée (par seconde).
pub const RAPPEL: f32 = 12.0;

/// Horloge du serveur vue du client : décalage entre l'heure locale et celle des
/// ticks. Comme NTP, on retient le plus petit décalage observé (le paquet le moins
/// retardé) et on le laisse remonter lentement (dérive des horloges, route plus
/// longue). L'âge d'un état se compte alors sur l'horloge du serveur, pas sur la
/// réception : la gigue du réseau ne fait plus sauter les unités extrapolées.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HorlogeServeur {
    decalage: Option<f32>,
}

/// Remontée du décalage vers une réception plus tardive, par état reçu.
const REMONTEE: f32 = 0.02;

impl HorlogeServeur {
    /// Un état du `tick` reçu à l'heure locale `local` (s).
    pub fn recevoir(&mut self, local: f32, tick: u64) {
        let d = local - tick as f32 / TICKS_PER_SECOND as f32;
        self.decalage = Some(match self.decalage {
            Some(x) if d >= x => x + (d - x) * REMONTEE,
            _ => d,
        });
    }

    /// Âge (s) de l'état du `tick` à l'heure locale `local`.
    pub fn age(&self, local: f32, tick: u64) -> f32 {
        self.decalage.map_or(0.0, |x| local - (tick as f32 / TICKS_PER_SECOND as f32 + x))
    }
}

/// Suivi d'une unité.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Suivi {
    /// Position du dernier état.
    pos: Pos,
    /// Vitesse estimée (m/s).
    vitesse: [f32; 2],
    /// Position affichée.
    affichee: Pos,
}

/// Vitesse au-delà de laquelle l'écart d'un aéronef n'est pas un vol (m/s).
pub const VITESSE_MAX_AERONEF: f32 = 150.0;
/// Écart au-delà duquel un aéronef affiché saute à sa position (m).
pub const SAUT_AERONEF: f32 = 50.0;

/// Unités suivies, par numéro.
#[derive(Debug)]
pub struct Extrapolation {
    suivis: BTreeMap<u32, Suivi>,
    tick: Option<u64>,
    vitesse_max: f32,
    saut: f32,
}

/// Pour les unités au sol.
impl Default for Extrapolation {
    fn default() -> Self {
        Extrapolation { suivis: BTreeMap::new(), tick: None, vitesse_max: VITESSE_MAX, saut: SAUT }
    }
}

impl Extrapolation {
    /// Pour les aéronefs : plus vite, sauts plus grands.
    pub fn aeronefs() -> Extrapolation {
        Extrapolation { vitesse_max: VITESSE_MAX_AERONEF, saut: SAUT_AERONEF, ..Default::default() }
    }

    /// Nouvel état reçu au `tick` du serveur ; les unités absentes sont oubliées.
    pub fn recevoir(&mut self, tick: u64, unites: &[UniteVue]) {
        if self.tick == Some(tick) {
            return;
        }
        let dt = self.tick.map(|t| tick.saturating_sub(t) as f32 / TICKS_PER_SECOND as f32);
        self.tick = Some(tick);
        let mut suivis = BTreeMap::new();
        for u in unites {
            let suivi = match (self.suivis.get(&u.numero), dt) {
                (Some(s), Some(dt)) if dt > 0.0 => {
                    let d = s.pos.vector_to(u.pos);
                    let v = [d[0] / dt, d[1] / dt];
                    let marche =
                        u.drapeaux & U_EN_MARCHE != 0 && (v[0] * v[0] + v[1] * v[1]).sqrt() <= self.vitesse_max;
                    Suivi { pos: u.pos, vitesse: if marche { v } else { [0.0; 2] }, affichee: s.affichee }
                }
                (Some(s), _) => Suivi { pos: u.pos, vitesse: [0.0; 2], affichee: s.affichee },
                (None, _) => Suivi { pos: u.pos, vitesse: [0.0; 2], affichee: u.pos },
            };
            suivis.insert(u.numero, suivi);
        }
        self.suivis = suivis;
    }

    /// Avance l'affichage : `age` s depuis la réception du dernier état, `pas` s depuis l'image précédente.
    pub fn avancer(&mut self, age: f32, pas: f32) {
        let t = age.clamp(0.0, ESTIME_MAX);
        let k = 1.0 - (-pas.max(0.0) * RAPPEL).exp();
        for s in self.suivis.values_mut() {
            let cible = s.pos.offset([s.vitesse[0] * t, s.vitesse[1] * t]);
            let d = s.affichee.vector_to(cible);
            s.affichee = if (d[0] * d[0] + d[1] * d[1]).sqrt() > self.saut {
                cible
            } else {
                s.affichee.offset([d[0] * k, d[1] * k])
            };
        }
    }

    /// Position affichée de l'unité `numero`.
    pub fn position(&self, numero: u32) -> Option<Pos> {
        self.suivis.get(&numero).map(|s| s.affichee)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    fn unite(x: f32, drapeaux: u8) -> UniteVue {
        UniteVue {
            numero: 3,
            genre: 0,
            pos: BREST.offset([x, 0.0]),
            cap: 0,
            drapeaux,
            but: None,
            vehicule: None,
            munitions: None,
        }
    }

    fn x(e: &Extrapolation) -> f32 {
        BREST.vector_to(e.position(3).unwrap())[0]
    }

    #[test]
    fn avance_a_la_vitesse_estimee() {
        let mut e = Extrapolation::default();
        e.recevoir(100, &[unite(0.0, U_EN_MARCHE)]);
        assert_eq!(x(&e), 0.0);
        // 2 ticks (0,1 s) plus tard, 0,15 m plus loin : 1,5 m/s.
        e.recevoir(102, &[unite(0.15, U_EN_MARCHE)]);
        for _ in 0..60 {
            e.avancer(0.1, 1.0 / 60.0);
        }
        assert!((x(&e) - 0.30).abs() < 0.01, "{}", x(&e));
        // L'estime s'arrête à ESTIME_MAX.
        for _ in 0..120 {
            e.avancer(2.0, 1.0 / 60.0);
        }
        assert!((x(&e) - (0.15 + 1.5 * ESTIME_MAX)).abs() < 0.01, "{}", x(&e));
        // Le même état reçu deux fois ne change rien.
        e.recevoir(102, &[unite(0.15, U_EN_MARCHE)]);
        e.avancer(2.0, 1.0);
        assert!((x(&e) - 0.9).abs() < 0.01);
    }

    #[test]
    fn immobile_saut_et_oubli() {
        let mut e = Extrapolation::default();
        e.recevoir(10, &[unite(0.0, 0)]);
        // Sans le drapeau de marche, pas d'estime (recul d'une poussée, glissement).
        e.recevoir(12, &[unite(0.2, 0)]);
        for _ in 0..60 {
            e.avancer(0.4, 1.0 / 60.0);
        }
        assert!((x(&e) - 0.2).abs() < 0.01);
        // Trop vite pour un déplacement : pas de vitesse, et l'affichage saute.
        e.recevoir(14, &[unite(50.0, U_EN_MARCHE)]);
        e.avancer(0.1, 1.0 / 60.0);
        assert_eq!(x(&e), 50.0);
        e.recevoir(16, &[]);
        assert_eq!(e.position(3), None);
    }

    #[test]
    fn horloge_sans_gigue() {
        let mut h = HorlogeServeur::default();
        // États tous les 2 ticks (0,1 s), reçus avec 30 à 80 ms de retard selon le paquet.
        let retards = [0.05, 0.03, 0.08, 0.04, 0.03, 0.07, 0.03, 0.06];
        for (k, r) in retards.iter().enumerate() {
            let tick = 1000 + 2 * k as u64;
            let local = 10.0 + 0.1 * k as f32 + r;
            h.recevoir(local, tick);
        }
        // L'âge suit le temps du serveur, à 30 ms près (le retard le plus court), sans la gigue.
        let tick = 1014;
        let depart = 10.0 + 0.7;
        for t in [0.0f32, 0.02, 0.05] {
            let age = h.age(depart + 0.03 + t, tick);
            assert!((age - t).abs() < 0.005, "{age} au lieu de {t}");
        }
    }
}
