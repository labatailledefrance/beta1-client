//! Poches de survivants (A-10, C-02) : ce qu'on en écrit sur la carte, en logique pure.
//!
//! Le scénario en donne la place et le nom, le serveur l'état : combien ils sont, et jusqu'à quand leur stock
//! les nourrit.

use beta1_common::catalogue::Scenario;
use beta1_common::lieux::Lieu;
use beta1_common::protocol::{EtatPoche, PocheVue, TICKS_PER_SECOND};

/// Rang, dans le scénario, de la poche que montre ce lieu de la carte.
pub fn rang(scenario: &Scenario, lieu: &Lieu) -> Option<usize> {
    scenario.poches.iter().position(|p| p.site.nom == lieu.nom && p.site.position.distance(lieu.pos) < 1.0)
}

/// Combien ils sont, en mots.
fn gens(p: &PocheVue) -> String {
    format!("{} survivant{}", p.survivants, if p.survivants > 1 { "s" } else { "" })
}

/// Ceux qui se tiennent encore dans le bâtiment `batiment` (son identifiant), en mots ; sortis ou secourus,
/// ce sont des colons comme les autres.
pub fn retranches(scenario: Option<&Scenario>, poches: &[PocheVue], batiment: u64, tick: u64) -> Option<String> {
    let rang = scenario?.poches.iter().position(|p| p.batiment == batiment)?;
    let p = poches.get(rang).filter(|p| p.etat == EtatPoche::Tient)?;
    Some(format!("Retranchés : {}, {}", gens(p), reste(p.jusqu_au.saturating_sub(tick))))
}

/// Étiquette d'une poche : son nom, puis où elle en est.
pub fn etiquette(nom: &str, p: &PocheVue, tick: u64) -> String {
    let gens = gens(p);
    match p.etat {
        EtatPoche::Tient => format!("{nom}\n{gens}, {}", reste(p.jusqu_au.saturating_sub(tick))),
        EtatPoche::Sortie => format!("{nom}\n{gens}, sortis sans vivres"),
        EtatPoche::Secourue => format!("{nom}\nsecourus"),
        EtatPoche::Perdue => format!("{nom}\nplus personne"),
    }
}

/// Ce que leur stock les nourrit encore, en mots : « vivres pour 12 jours », « vivres pour 5 h ».
fn reste(ticks: u64) -> String {
    let heures = ticks / (u64::from(TICKS_PER_SECOND) * 3_600);
    match heures {
        0 => "vivres pour moins d'une heure".to_owned(),
        1..48 => format!("vivres pour {heures} h"),
        _ => format!("vivres pour {} jours", heures / 24),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_poche_dit_ou_elle_en_est() {
        let heures = |h: u64| h * 3_600 * u64::from(TICKS_PER_SECOND);
        let dit =
            |etat, survivants, h| etiquette("Chambord", &PocheVue { etat, survivants, jusqu_au: 100 + heures(h) }, 100);
        assert_eq!(dit(EtatPoche::Tient, 80, 20 * 24), "Chambord\n80 survivants, vivres pour 20 jours");
        assert_eq!(dit(EtatPoche::Tient, 1, 47), "Chambord\n1 survivant, vivres pour 47 h");
        assert_eq!(dit(EtatPoche::Tient, 80, 0), "Chambord\n80 survivants, vivres pour moins d'une heure");
        assert_eq!(dit(EtatPoche::Sortie, 80, 0), "Chambord\n80 survivants, sortis sans vivres");
        assert_eq!(dit(EtatPoche::Secourue, 80, 5), "Chambord\nsecourus");
        assert_eq!(dit(EtatPoche::Perdue, 0, 0), "Chambord\nplus personne");
        // Le stock déjà épuisé, l'état pas encore reçu.
        let p = PocheVue { etat: EtatPoche::Tient, survivants: 80, jusqu_au: 50 };
        assert_eq!(etiquette("Chambord", &p, 100), "Chambord\n80 survivants, vivres pour moins d'une heure");
    }
}
