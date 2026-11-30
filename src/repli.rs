//! Repli face à la limite de débit du serveur de données (C-04, H-05, H-06) :
//! sur un 429 (ou un 503), plus aucune requête nouvelle pendant une attente
//! exponentielle avec un peu d'aléa, ou le `Retry-After` du serveur s'il est
//! plus long — le même repli qu'un client d'API poli ou qu'un pair TCP en
//! congestion. Les requêtes refusées pendant une pause déjà en cours ne
//! l'allongent pas : une rafale refusée d'un coup ne compte qu'une fois.
//!
//! Logique pure, testée en natif ; l'horloge et l'aléa viennent de l'appelant.

/// Première attente (s).
pub const BASE: f64 = 1.0;
/// Attente maximale (s), `Retry-After` compris.
pub const MAX: f64 = 30.0;

/// État du repli.
#[derive(Debug, Default, Clone)]
pub struct Repli {
    /// Pauses successives sans succès entre elles.
    echecs: u32,
    /// Fin de la pause en cours (s).
    jusqu_a: f64,
}

impl Repli {
    /// Le serveur refuse : pause (s) jusqu'à la reprise. `alea` dans [0, 1[.
    pub fn sature(&mut self, maintenant: f64, retry_after: Option<f64>, alea: f64) -> f64 {
        if self.en_pause(maintenant) {
            return self.jusqu_a - maintenant;
        }
        let exp = BASE * f64::from(1u32 << self.echecs.min(5));
        // Aléa de ±25 % : des clients refusés ensemble ne reviennent pas ensemble.
        let d = (exp * (0.75 + 0.5 * alea.clamp(0.0, 1.0))).max(retry_after.unwrap_or(0.0)).min(MAX);
        self.echecs = self.echecs.saturating_add(1);
        self.jusqu_a = maintenant + d;
        d
    }

    /// Une réponse servie : la prochaine pause repart de la plus courte.
    pub fn reussi(&mut self, maintenant: f64) {
        if !self.en_pause(maintenant) {
            self.echecs = 0;
        }
    }

    pub fn en_pause(&self, maintenant: f64) -> bool {
        maintenant < self.jusqu_a
    }

    /// Secondes avant la reprise (0 hors pause).
    pub fn reste(&self, maintenant: f64) -> f64 {
        (self.jusqu_a - maintenant).max(0.0)
    }
}

/// Lit un `Retry-After` en secondes (la forme en date n'est pas utilisée par l'ingress).
pub fn retry_after(valeur: &str) -> Option<f64> {
    valeur.trim().parse::<u32>().ok().map(f64::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exponentiel_borne() {
        let mut r = Repli::default();
        let mut t = 0.0;
        let mut pauses = Vec::new();
        for _ in 0..8 {
            let d = r.sature(t, None, 0.5);
            pauses.push(d);
            assert!(r.en_pause(t) && !r.en_pause(t + d));
            t += d;
        }
        assert_eq!(pauses, [1.0, 2.0, 4.0, 8.0, 16.0, 30.0, 30.0, 30.0]);
    }

    #[test]
    fn rafale_comptee_une_fois() {
        let mut r = Repli::default();
        assert_eq!(r.sature(0.0, None, 0.5), 1.0);
        // Vingt refus de la même rafale : même fin de pause.
        for _ in 0..20 {
            assert_eq!(r.sature(0.2, None, 0.9), 0.8);
        }
        assert_eq!(r.sature(1.0, None, 0.5), 2.0);
    }

    #[test]
    fn succes_et_retry_after() {
        let mut r = Repli::default();
        r.sature(0.0, None, 0.5);
        // Un succès arrivé pendant la pause (requête partie avant) ne la remet pas à zéro.
        r.reussi(0.5);
        assert_eq!(r.sature(1.0, None, 0.5), 2.0);
        r.reussi(3.0);
        assert_eq!(r.sature(3.0, None, 0.5), 1.0);
        // Retry-After plus long : respecté, dans la limite de MAX.
        assert_eq!(r.sature(10.0, Some(7.0), 0.5), 7.0);
        assert_eq!(r.reste(12.0), 5.0);
        assert_eq!(r.sature(20.0, Some(3600.0), 0.0), MAX);
        // Aléa : entre 75 % et 125 % de l'attente.
        let mut r = Repli::default();
        assert_eq!(r.sature(0.0, None, 0.0), 0.75);
        assert_eq!(retry_after(" 12 "), Some(12.0));
        assert_eq!(retry_after("Wed, 21 Oct 2026 07:28:00 GMT"), None);
    }
}
