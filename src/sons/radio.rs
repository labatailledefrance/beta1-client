//! Radio : un ordre donné part sur les ondes, et l'unité en accuse réception un instant plus tard. Des ordres en rafale
//! n'ont qu'une réponse, après le dernier : on ne parle pas sur les autres.

/// Bruits d'un ordre qui part, puis d'une réponse : autant de variantes, tirées au hasard, jamais deux fois la même de suite.
const VARIANTES: u64 = 4;
/// Une voix étouffée par la bande étroite des ondes : plus fort que les autres bruits de l'interface.
pub(super) const VOLUME: f32 = 0.8;
/// L'unité répond entre ces délais (s) après l'ordre.
const REPONSE: (f32, f32) = (0.45, 1.1);
/// Silence (s) entre deux réponses.
const SILENCE: f32 = 3.0;

/// Bruit d'un ordre dans une publication d'avant ceux de la radio.
const A_DEFAUT: &str = "interface-ordre";

/// Ce que la radio a dit, et ce qu'elle doit encore dire.
#[derive(Default)]
pub(super) struct Radio {
    /// Dernières variantes : l'ordre, la réponse.
    dites: [u64; 2],
    /// Heure (s) de la réponse attendue, et fin du silence qui suit la dernière.
    reponse: Option<f32>,
    silence: f32,
}

/// Tous ses bruits, à demander avant le premier ordre.
pub(super) fn bruits() -> impl Iterator<Item = String> {
    ["ordre", "recu"].into_iter().flat_map(|q| (0..VARIANTES).map(move |k| format!("radio-{q}-{k}")))
}

impl Radio {
    /// Ce qu'on entend à l'instant `maintenant` (s), par ordre de préférence : l'`ordre` donné à cette image, ou la réponse à
    /// un ordre d'avant ; `tirage` : du hasard.
    pub(super) fn dire(&mut self, maintenant: f32, ordre: bool, tirage: u64) -> Option<Vec<String>> {
        if ordre {
            if self.reponse.is_some() || maintenant >= self.silence {
                let part = (tirage >> 32) as f32 / u32::MAX as f32;
                self.reponse = Some(maintenant + REPONSE.0 + (REPONSE.1 - REPONSE.0) * part);
            }
            return Some(vec![self.variante(0, "ordre", tirage), A_DEFAUT.to_owned()]);
        }
        self.reponse.take_if(|t| *t <= maintenant)?;
        self.silence = maintenant + SILENCE;
        Some(vec![self.variante(1, "recu", tirage)])
    }

    /// Une variante de ce bruit, autre que la précédente.
    fn variante(&mut self, quoi: usize, nom: &str, tirage: u64) -> String {
        self.dites[quoi] = (self.dites[quoi] + 1 + tirage % (VARIANTES - 1)) % VARIANTES;
        format!("radio-{nom}-{}", self.dites[quoi])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Heures (s) des réponses à des ordres donnés à ces heures, au pas de 10 ms.
    fn reponses(ordres: &[f32]) -> Vec<f32> {
        let mut r = Radio::default();
        let mut donnes = ordres.iter().copied().peekable();
        let mut dites = Vec::new();
        for k in 0..2000u32 {
            let t = k as f32 / 100.0;
            let ordre = donnes.next_if(|o| *o <= t).is_some();
            let dit = r.dire(t, ordre, u64::from(k).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            assert!(!ordre || dit.as_ref().is_some_and(|d| d[0].starts_with("radio-ordre-")), "chaque ordre s'entend");
            if !ordre && let Some(d) = dit {
                assert!(d[0].starts_with("radio-recu-"));
                dites.push(t);
            }
        }
        dites
    }

    #[test]
    fn une_rafale_n_a_qu_une_reponse_apres_le_dernier_ordre() {
        let seul = reponses(&[1.0]);
        assert_eq!(seul.len(), 1);
        assert!((1.0 + REPONSE.0..=1.01 + REPONSE.1).contains(&seul[0]), "{seul:?}");
        let rafale = reponses(&[1.0, 1.3, 1.6, 1.9]);
        assert!(rafale.len() == 1 && rafale[0] > 1.9, "{rafale:?}");
        // Un ordre dans le silence qui suit une réponse n'en a pas ; plus tard, si.
        assert_eq!(reponses(&[1.0, 3.5]).len(), 1);
        assert_eq!(reponses(&[1.0, 8.0, 15.0]).len(), 3);
    }

    #[test]
    fn jamais_deux_fois_le_meme_bruit_de_suite() {
        let mut r = Radio::default();
        let noms: Vec<String> = (0..40)
            .filter_map(|k: u64| r.dire(0.0, true, k.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
            .map(|d| d.into_iter().next().unwrap_or_default())
            .collect();
        assert!(noms.windows(2).all(|n| n[0] != n[1]), "{noms:?}");
        let connus: Vec<String> = bruits().collect();
        assert!(noms.iter().all(|n| connus.contains(n)));
        assert!(connus[..4].iter().all(|n| noms.contains(n)), "toutes servent");
    }
}
