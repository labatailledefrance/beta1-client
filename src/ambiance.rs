//! Bruits de fond sans boucle audible : le vent, fabriqué en continu, et les nappes (ressac, houle,
//! pluie, oiseaux, foule, incendie), un enregistrement court dont on enchaîne des morceaux pris
//! au hasard, en fondu. Relire un fichier de quelques secondes bout à bout s'entend : le
//! raccord claque et l'oreille reconnaît le motif.

use std::num::NonZero;
use std::sync::Arc;
use std::time::Duration;

use bevy::asset::Asset;
use bevy::audio::{AudioSource, ChannelCount, Decodable, SampleRate, Source};
use bevy::reflect::TypePath;

/// Échantillons par seconde du vent.
const CADENCE: SampleRate = NonZero::new(44_100).unwrap();
/// Durée d'un morceau de nappe (s), fondus compris, si l'enregistrement est assez long.
const MORCEAU: f32 = 8.0;
/// Durée d'un fondu entre deux morceaux (s), si l'enregistrement est assez long.
const FONDU: f32 = 2.0;

/// Tirage pseudo-aléatoire (xorshift64) : de la variété, sans exigence de qualité.
#[derive(Debug, Clone, Copy)]
struct Alea(u64);

impl Alea {
    fn suivant(&mut self) -> u64 {
        let mut x = self.0.max(1);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// Réel dans [0, 1[.
    fn part(&mut self) -> f32 {
        (self.suivant() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Grandeur qui glisse d'une valeur tirée au hasard à la suivante, sans période.
#[derive(Debug, Clone, Copy)]
struct Glissement {
    de: f32,
    vers: f32,
    /// Avance dans le glissement en cours (0 à 1) et pas par échantillon.
    t: f32,
    pas: f32,
    /// Durées des glissements (s).
    durees: (f32, f32),
}

impl Glissement {
    fn new(alea: &mut Alea, durees: (f32, f32)) -> Self {
        let mut g = Glissement { de: 0.0, vers: alea.part(), t: 1.0, pas: 0.0, durees };
        g.tourner(alea);
        g
    }
    fn tourner(&mut self, alea: &mut Alea) {
        let duree = self.durees.0 + (self.durees.1 - self.durees.0) * alea.part();
        (self.de, self.vers, self.t) = (self.vers, alea.part(), 0.0);
        self.pas = 1.0 / (duree * CADENCE.get() as f32);
    }
    /// Valeur suivante, entre 0 et 1.
    fn suivant(&mut self, alea: &mut Alea) -> f32 {
        self.t += self.pas;
        if self.t >= 1.0 {
            self.tourner(alea);
        }
        self.de + (self.vers - self.de) * self.t * self.t * (3.0 - 2.0 * self.t)
    }
}

/// Le vent : un souffle sans fin, dont la force et le timbre varient lentement.
#[derive(Asset, TypePath, Debug, Clone, Copy)]
pub struct Vent {
    /// Graine du tirage.
    pub graine: u64,
}

/// Échantillons du vent.
pub struct Souffle {
    alea: Alea,
    force: Glissement,
    timbre: Glissement,
    /// États des filtres : deux passe-bas en cascade, un passe-haut.
    bas: [f32; 2],
    haut: f32,
}

impl Iterator for Souffle {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let bruit = self.alea.part() * 2.0 - 1.0;
        let force = self.force.suivant(&mut self.alea);
        let timbre = self.timbre.suivant(&mut self.alea);
        // Coupure de 180 à 520 Hz : un vent sourd, qui ne siffle pas.
        let k = std::f32::consts::TAU * (180.0 + 340.0 * timbre) / CADENCE.get() as f32;
        self.bas[0] += k * (bruit - self.bas[0]);
        self.bas[1] += k * (self.bas[0] - self.bas[1]);
        // Sous 60 Hz, rien : un grondement fatigue sans s'entendre.
        self.haut += 0.0085 * (self.bas[1] - self.haut);
        Some((self.bas[1] - self.haut) * (0.11 + 0.2 * force))
    }
}

impl Source for Souffle {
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
        None
    }
}

impl Decodable for Vent {
    type Decoder = Souffle;
    fn decoder(&self) -> Souffle {
        let mut alea = Alea(self.graine);
        Souffle {
            force: Glissement::new(&mut alea, (3.0, 8.0)),
            timbre: Glissement::new(&mut alea, (4.0, 11.0)),
            alea,
            bas: [0.0; 2],
            haut: 0.0,
        }
    }
}

/// Un enregistrement décodé, joué sans fin par morceaux.
#[derive(Asset, TypePath, Clone)]
pub struct Nappe {
    /// Échantillons, voies entrelacées.
    ondes: Arc<[f32]>,
    voies: ChannelCount,
    cadence: SampleRate,
    /// Graine du tirage.
    graine: u64,
}

impl Nappe {
    /// Décode `source` ; `None` si elle est trop courte pour être enchaînée (moins d'une seconde).
    pub fn new(source: &AudioSource, graine: u64) -> Option<Nappe> {
        let d = source.decoder();
        let (voies, cadence) = (d.channels(), d.sample_rate());
        Nappe::brute(d.collect(), voies, cadence, graine)
    }

    fn brute(ondes: Arc<[f32]>, voies: ChannelCount, cadence: SampleRate, graine: u64) -> Option<Nappe> {
        let trames = ondes.len() / usize::from(voies.get());
        (trames >= cadence.get() as usize).then_some(Nappe { ondes, voies, cadence, graine })
    }
}

/// Échantillons d'une nappe : le morceau en cours et, pendant le fondu, le suivant.
pub struct Morceaux {
    nappe: Nappe,
    alea: Alea,
    /// Longueurs d'un morceau et d'un fondu (trames).
    morceau: usize,
    fondu: usize,
    /// Début, dans l'enregistrement, du morceau en cours et du suivant.
    debuts: [usize; 2],
    /// Trame dans le morceau en cours, et voie à rendre.
    trame: usize,
    voie: usize,
}

impl Morceaux {
    fn trames(&self) -> usize {
        self.nappe.ondes.len() / usize::from(self.nappe.voies.get())
    }
    fn tirer(&mut self) -> usize {
        (self.alea.suivant() % (self.trames() - self.morceau + 1) as u64) as usize
    }
    fn onde(&self, trame: usize) -> f32 {
        self.nappe.ondes.get(trame * usize::from(self.nappe.voies.get()) + self.voie).copied().unwrap_or(0.0)
    }
}

impl Iterator for Morceaux {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let reste = self.morceau - self.trame;
        let mut x = self.onde(self.debuts[0] + self.trame);
        if reste <= self.fondu {
            // Fondu à puissance constante : le volume ne creuse pas entre deux morceaux.
            let t = 1.0 - reste as f32 / self.fondu as f32;
            let (entre, sort) = (t * std::f32::consts::FRAC_PI_2).sin_cos();
            x = x * sort + self.onde(self.debuts[1] + self.fondu - reste) * entre;
        }
        self.voie += 1;
        if self.voie == usize::from(self.nappe.voies.get()) {
            self.voie = 0;
            self.trame += 1;
            if self.trame == self.morceau {
                self.debuts = [self.debuts[1], self.tirer()];
                self.trame = self.fondu;
            }
        }
        Some(x)
    }
}

impl Source for Morceaux {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        self.nappe.voies
    }
    fn sample_rate(&self) -> SampleRate {
        self.nappe.cadence
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Decodable for Nappe {
    type Decoder = Morceaux;
    fn decoder(&self) -> Morceaux {
        let trames = self.ondes.len() / usize::from(self.voies.get());
        let cadence = self.cadence.get() as f32;
        // Enregistrement court : des morceaux des trois quarts, pour que leur début varie.
        let morceau = ((MORCEAU * cadence) as usize).min(trames * 3 / 4).max(4);
        let fondu = ((FONDU * cadence) as usize).min(morceau / 3).max(1);
        let alea = Alea(self.graine);
        let mut m = Morceaux { nappe: self.clone(), alea, morceau, fondu, debuts: [0; 2], trame: 0, voie: 0 };
        m.debuts = [m.tirer(), m.tirer()];
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn efficace(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn le_vent_varie_sans_se_repeter_ni_claquer() {
        let s = CADENCE.get() as usize;
        let v: Vec<f32> = Vent { graine: 7 }.decoder().take(60 * s).collect();
        let e = efficace(&v);
        // Discret : loin sous les tirs et les moteurs.
        assert!((0.005..0.02).contains(&e), "{e}");
        // Aucun saut d'un échantillon au suivant.
        assert!(v.windows(2).all(|x| (x[1] - x[0]).abs() < 0.01));
        // Il va et vient, seconde après seconde, et ne s'éteint jamais.
        let parts: Vec<f32> = v.chunks(s).map(efficace).collect();
        let (min, max) = parts.iter().fold((f32::MAX, 0.0f32), |(a, b), &x| (a.min(x), b.max(x)));
        assert!(min > 0.2 * max && max > 1.4 * min, "{min} {max}");
        // Aucun décalage de 2 à 20 s ne le superpose à lui-même.
        for d in 2..20 {
            let (a, b) = (&v[..20 * s], &v[d * s..(d + 20) * s]);
            let correlation = a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() / a.len() as f32 / (e * e);
            assert!(correlation.abs() < 0.2, "{d} s : {correlation}");
        }
    }

    #[test]
    fn une_nappe_enchaine_sans_raccord() {
        // Un son qui finit loin de là où il commence : en boucle brute, il claquerait.
        let cadence = NonZero::new(1000).unwrap();
        let onde = |k: usize| 0.5 * (k as f32 / 6000.0) + 0.1 * (k as f32 * 0.05).sin();
        let ondes: Arc<[f32]> = (0..6000).flat_map(|k| [onde(k), -onde(k)]).collect();
        let n = Nappe::brute(ondes, NonZero::new(2).unwrap(), cadence, 3).unwrap();
        let v: Vec<f32> = n.decoder().take(2 * 60_000).collect();
        assert_eq!(v.len(), 120_000, "sans fin");
        for t in v.chunks(2).collect::<Vec<_>>().windows(2) {
            assert!((t[1][0] - t[0][0]).abs() < 0.02, "{t:?}");
            assert!((t[0][0] + t[0][1]).abs() < 1e-6, "les voies restent à leur place");
        }
        // Trop court pour être enchaîné.
        assert!(Nappe::brute([0.0; 500].into(), NonZero::new(1).unwrap(), cadence, 3).is_none());
    }
}
