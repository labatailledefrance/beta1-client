//! Heure du serveur vue du client : une date continue, entre deux ticks reçus.

use beta1_common::protocol::TICKS_PER_SECOND;

/// Remontée du décalage vers une réception plus tardive, par état reçu.
const REMONTEE: f64 = 0.02;

/// Heure du serveur (s) à ce tick.
pub fn secondes(tick: u64) -> f64 {
    tick as f64 / TICKS_PER_SECOND as f64
}

/// Horloge du serveur vue du client : décalage entre l'heure locale et celle des
/// ticks. Comme NTP, on retient le plus petit décalage observé (le paquet le moins
/// retardé) et on le laisse remonter lentement (dérive des horloges, route plus
/// longue) : la gigue du réseau ne fait pas bouger l'instant affiché.
///
/// En `f64` : la partie dure des mois, et en `f32` une date n'est plus juste qu'au dixième de seconde en deux semaines.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HorlogeServeur {
    decalage: Option<f64>,
}

impl HorlogeServeur {
    /// Un état du `tick` reçu à l'heure locale `local` (s).
    pub fn recevoir(&mut self, local: f32, tick: u64) {
        let d = f64::from(local) - secondes(tick);
        self.decalage = Some(match self.decalage {
            Some(x) if d >= x => x + (d - x) * REMONTEE,
            _ => d,
        });
    }

    /// Heure du serveur (s, celle des ticks) à l'heure locale `local`.
    pub fn maintenant(&self, local: f32) -> Option<f64> {
        self.decalage.map(|x| f64::from(local) - x)
    }

    /// Âge (s) de l'état du `tick` à l'heure locale `local`.
    pub fn age(&self, local: f32, tick: u64) -> f32 {
        self.maintenant(local).map_or(0.0, |m| (m - secondes(tick)) as f32)
    }
}
