//! P-27 : grondement d'une explosion nucléaire (G-05), synthétisé, sans enregistrement : joué à
//! l'arrivée du choc à la caméra (le son voyage avec lui : d'abord le silence). Le tonnerre (A-11) en est un plus court,
//! sans vent.
//!
//! - **Claquement** du front : bruit large bande, bref ; l'air absorbe les aigus avec la distance
//!   (coupure de 6 kHz à 1 km, vers 150 Hz au-delà de 40 km).
//! - **Coup sourd** : une basse qui glisse de 55 à 35 Hz et s'éteint en quelques secondes.
//! - **Rugissement du vent** : bruit grave dont la force suit le vent de Brode à cette distance
//!   (`beta1_common::nucleaire::Explosion::vent`), phase positive puis vent de retour.
//! - **Roulement** : les échos sur le relief, bruit très grave modulé lentement, d'autant plus long
//!   qu'on est loin.

use std::num::NonZero;
use std::time::Duration;

use bevy::asset::Asset;
use bevy::audio::{ChannelCount, Decodable, SampleRate, Source};
use bevy::reflect::TypePath;

use beta1_common::nucleaire::Explosion;

/// Vitesse du son (m/s).
pub(crate) const SON: f32 = 340.0;

/// Échantillons par seconde.
const CADENCE: SampleRate = NonZero::new(44_100).unwrap();
/// Durée du grondement d'une explosion nucléaire (s).
const DUREE: f32 = 75.0;
/// Pas de la table des enveloppes (s).
const PAS: f32 = 0.01;

/// Un grondement entendu à `distance` m (au sol) du point zéro.
#[derive(Asset, TypePath, Debug, Clone, Copy)]
pub struct Grondement {
    pub kt: f32,
    pub hauteur: f32,
    pub distance: f32,
    pub graine: u64,
}

/// Le tonnerre d'un éclair tombé à `distance` m.
#[derive(Asset, TypePath, Debug, Clone, Copy)]
pub struct Tonnerre {
    pub distance: f32,
    pub graine: u64,
}

impl Tonnerre {
    /// Force à laquelle on l'entend.
    pub fn gain(&self) -> f32 {
        0.8 / (1.0 + self.distance / 2500.0)
    }
}

/// Échantillons du grondement.
pub struct Echantillons {
    alea: u64,
    /// Durée du son (s).
    duree: f32,
    /// Échantillon courant.
    k: u64,
    /// Vent relatif (de −1 à 1), une valeur par `PAS`.
    vent: Vec<f32>,
    coupure: f32,
    roulement: f32,
    /// États des filtres (passe-bas).
    claque: [f32; 2],
    rugit: [f32; 2],
    roule: [f32; 2],
    /// Modulation lente du roulement.
    module: f32,
    module_vers: f32,
}

impl Echantillons {
    /// Un son de `duree` s sous le vent `vent` : claquement coupé à `coupure` Hz, échos qui s'éteignent en `roulement` s.
    fn new(graine: u64, duree: f32, vent: Vec<f32>, coupure: f32, roulement: f32) -> Echantillons {
        Echantillons {
            alea: graine | 1,
            duree,
            k: 0,
            vent,
            coupure,
            roulement,
            claque: [0.0; 2],
            rugit: [0.0; 2],
            roule: [0.0; 2],
            module: 0.6,
            module_vers: 0.6,
        }
    }

    fn bruit(&mut self) -> f32 {
        let mut x = self.alea.max(1);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.alea = x;
        (x >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

/// Passe-bas à deux pôles en cascade, coupure `f` Hz.
fn passe_bas(etat: &mut [f32; 2], x: f32, f: f32) -> f32 {
    let k = (std::f32::consts::TAU * f / CADENCE.get() as f32).min(1.0);
    etat[0] += k * (x - etat[0]);
    etat[1] += k * (etat[0] - etat[1]);
    etat[1]
}

impl Iterator for Echantillons {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let t = self.k as f32 / CADENCE.get() as f32;
        if t > self.duree {
            return None;
        }
        self.k += 1;
        let b = self.bruit();
        // Claquement : montée en 3 ms, chute en 50 ms, traîne d'une demi-seconde.
        let env_claque = (1.0 - (-t / 0.003).exp()) * ((-t / 0.05).exp() + 0.3 * (-t / 0.5).exp());
        let claque = passe_bas(&mut self.claque, b, self.coupure) * env_claque * 1.4;
        // Coup sourd.
        let f0 = 35.0 + 20.0 * (-t / 1.5).exp();
        let coup = (std::f32::consts::TAU * f0 * t).sin() * (-t / 1.8).exp() * (1.0 - (-t / 0.01).exp()) * 0.7;
        // Vent : la table, interpolée.
        let x = t / PAS;
        let i = (x as usize).min(self.vent.len().saturating_sub(2));
        let f = x - i as f32;
        let v = self.vent.get(i).copied().unwrap_or(0.0) * (1.0 - f) + self.vent.get(i + 1).copied().unwrap_or(0.0) * f;
        let b2 = self.bruit();
        let rugit = passe_bas(&mut self.rugit, b2, 300.0 + 500.0 * v.abs()) * v.abs().powf(0.7) * 1.1;
        // Roulement : très grave, modulé lentement (les échos arrivent par vagues).
        if self.k.is_multiple_of(4410) {
            self.module_vers = 0.3 + 0.7 * (self.bruit() * 0.5 + 0.5);
        }
        self.module += (self.module_vers - self.module) * 0.0002;
        let b3 = self.bruit();
        let env_roule = (1.0 - (-t / 0.4).exp()) * (-t / self.roulement).exp();
        let roule = passe_bas(&mut self.roule, b3, 140.0) * env_roule * self.module * 2.2;
        Some(((claque + coup + rugit + roule) * 0.9).tanh())
    }
}

impl Source for Echantillons {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        ChannelCount::MIN
    }
    fn sample_rate(&self) -> SampleRate {
        CADENCE
    }
    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f32(self.duree))
    }
}

impl Decodable for Grondement {
    type Decoder = Echantillons;
    fn decoder(&self) -> Echantillons {
        let e = Explosion::new(self.kt, self.hauteur);
        let d = self.distance.max(0.0);
        let ta = e.arrivee(d);
        let crete = e.vent_crete(d).max(0.1);
        let vent =
            (0..=(DUREE / PAS) as usize).map(|k| (e.vent(d, ta + k as f32 * PAS) / crete).clamp(-1.0, 1.0)).collect();
        let coupure = (6000.0 * (1000.0 / d.max(1000.0)).powf(1.4)).clamp(150.0, 6000.0);
        Echantillons::new(self.graine, DUREE, vent, coupure, 6.0 + d / 2500.0)
    }
}

impl Decodable for Tonnerre {
    type Decoder = Echantillons;
    fn decoder(&self) -> Echantillons {
        // Sec tout près, sourd de loin ; les échos durent d'autant plus que l'éclair est loin.
        let d = self.distance.max(0.0);
        let coupure = (6000.0 * 300.0 / d.max(300.0)).clamp(150.0, 6000.0);
        let roulement = 2.0 + d / 4000.0;
        Echantillons::new(self.graine, 5.0 * roulement, Vec::new(), coupure, roulement)
    }
}

/// Gain du grondement à `distance` m : plein jusqu'à quelques kilomètres, puis décroissant ; encore
/// fort à 50 km (en vrai : plus de 150 dB).
pub fn gain(distance: f32) -> f32 {
    (1.2 / (1.0 + distance / 15_000.0)).clamp(0.12, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grondement_borne_et_fini() {
        let g = Grondement { kt: 300.0, hauteur: 1500.0, distance: 5000.0, graine: 7 };
        let mut n = 0usize;
        let mut max = 0.0f32;
        for x in g.decoder() {
            assert!(x.is_finite());
            max = max.max(x.abs());
            n += 1;
        }
        assert_eq!(n, (DUREE * CADENCE.get() as f32) as usize + 1);
        assert!(max > 0.3 && max <= 1.0, "amplitude {max}");
    }

    /// Proche, il claque ; de loin, il roule, plus longtemps et moins fort. Il s'éteint avant sa fin.
    #[test]
    fn tonnerre_proche_et_lointain() {
        let efficace = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt();
        let [proche, loin] = [500.0, 12_000.0].map(|distance| Tonnerre { distance, graine: 5 });
        let [p, l] = [proche, loin].map(|t| t.decoder().collect::<Vec<f32>>());
        assert!(p.iter().chain(&l).all(|x| x.is_finite() && x.abs() <= 1.0));
        assert!(l.len() > p.len() && proche.gain() > 3.0 * loin.gain());
        // Les aigus : ce qui change d'un échantillon au suivant, dans le claquement.
        let aigus = |v: &[f32]| efficace(&v[..4000].windows(2).map(|x| x[1] - x[0]).collect::<Vec<_>>());
        assert!(aigus(&p) > 3.0 * aigus(&l), "{} {}", aigus(&p), aigus(&l));
        for v in [&p, &l] {
            assert!(efficace(&v[v.len() - 4000..]) < 0.1 * efficace(&v[..40_000]));
        }
    }

    /// Écrit des WAV d'écoute (`LBDF_P27_WAV=dossier`), avec le silence d'avant le choc.
    #[test]
    #[ignore]
    fn ecrire_wav() {
        let Ok(dossier) = std::env::var("LBDF_P27_WAV") else { return };
        for (nom, d) in [("5km", 5000.0), ("27km-brest", 27_000.0), ("70km-ouessant", 70_000.0)] {
            let e = Explosion::tna();
            let silence = e.arrivee(d).min(25.0);
            let g = Grondement { kt: 300.0, hauteur: 1500.0, distance: d, graine: 11 };
            let mut ech: Vec<i16> = vec![0; (silence * CADENCE.get() as f32) as usize];
            ech.extend(g.decoder().map(|x| (x * gain(d) * 32_000.0) as i16));
            let mut w = Vec::new();
            let n = (ech.len() * 2) as u32;
            w.extend_from_slice(b"RIFF");
            w.extend_from_slice(&(36 + n).to_le_bytes());
            w.extend_from_slice(b"WAVEfmt ");
            w.extend_from_slice(&16u32.to_le_bytes());
            w.extend_from_slice(&1u16.to_le_bytes());
            w.extend_from_slice(&1u16.to_le_bytes());
            w.extend_from_slice(&CADENCE.get().to_le_bytes());
            w.extend_from_slice(&(CADENCE.get() * 2).to_le_bytes());
            w.extend_from_slice(&2u16.to_le_bytes());
            w.extend_from_slice(&16u16.to_le_bytes());
            w.extend_from_slice(b"data");
            w.extend_from_slice(&n.to_le_bytes());
            for s in ech {
                w.extend_from_slice(&s.to_le_bytes());
            }
            std::fs::write(format!("{dossier}/grondement-{nom}.wav"), w).unwrap();
        }
    }
}
