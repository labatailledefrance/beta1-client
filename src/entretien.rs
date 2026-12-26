//! Entretien des aéronefs (LOCATIONS, bases aériennes), en logique pure : ce qui leur reste de vol avant qu'il soit dû, et
//! les ordres qu'un aéronef à bout refuse, comme le serveur en juge.

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::protocol::{AeronefVue, Consigne, PhaseVol};

/// Pourquoi il ne part pas.
pub const DU: &str = "Entretien dû : l'envoyer à une base aérienne tenue, ou sur un navire";

/// Temps de vol (s) qui reste à `a` avant son entretien ; `None` : il s'en passe.
pub fn reste(c: Option<&Catalogue>, a: &AeronefVue) -> Option<f32> {
    let e = c?.aeronefs().get(usize::from(a.genre))?.entretien.as_ref()?;
    Some(e.intervalle * f32::from(a.potentiel) / f32::from(u8::MAX))
}

/// Ce que la carte d'un aéronef en dit, pour celui à qui il reste le moins : `reste` (s).
pub fn phrase(reste: f32) -> String {
    if reste > 0.0 {
        format!("entretien dans {} de vol", crate::nombres::duree(reste))
    } else {
        "entretien dû".to_owned()
    }
}

/// Posé et à bout : il ne va plus que là où on l'entretient.
fn a_bout(a: &AeronefVue) -> bool {
    a.potentiel == 0 && a.phase == PhaseVol::Pose
}

/// Retire des ordres les aéronefs à bout que le serveur garderait au sol ; vrai s'il y en avait. `base(p)` : on entretient
/// les aéronefs en `p`.
pub fn filtrer(ordres: &mut [(Vec<u32>, Consigne)], aeronefs: &[AeronefVue], base: impl Fn(Pos) -> bool) -> bool {
    let dus: Vec<u32> = aeronefs.iter().filter(|a| a_bout(a)).map(|a| a.numero).collect();
    if dus.is_empty() {
        return false;
    }
    let mut retenus = false;
    for (numeros, consigne) in ordres.iter_mut() {
        let permis = match *consigne {
            // Sur un navire : y apponter.
            Consigne::Tenir | Consigne::Debarquer | Consigne::Embarquer { .. } => true,
            Consigne::Rejoindre { but } => base(but),
            _ => false,
        };
        if !permis {
            let avant = numeros.len();
            numeros.retain(|n| !dus.contains(n));
            retenus |= numeros.len() < avant;
        }
    }
    retenus
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;
    use crate::selection::tests::nh90;

    #[test]
    fn a_bout_il_ne_va_qu_a_une_base() {
        let a = |numero, potentiel, phase| AeronefVue { potentiel, ..nh90(numero, [0.0, 0.0], phase) };
        let aeronefs = [a(1, 0, PhaseVol::Pose), a(2, 1, PhaseVol::Pose), a(3, 0, PhaseVol::Croisiere)];
        let loin = BREST.offset([5000.0, 0.0]);
        let base = |p: Pos| p.distance(BREST) < 1000.0;
        let juger = |consigne| {
            let mut o = [(vec![1, 2, 3], consigne)];
            let retenus = filtrer(&mut o, &aeronefs, base);
            (o[0].0.clone(), retenus)
        };
        assert_eq!(juger(Consigne::Rejoindre { but: loin }), (vec![2, 3], true));
        assert_eq!(juger(Consigne::Rejoindre { but: BREST }), (vec![1, 2, 3], false));
        assert_eq!(juger(Consigne::Embarquer { vehicule: 40 }), (vec![1, 2, 3], false));
        assert_eq!(phrase(0.0), "entretien dû");
        assert!(phrase(7200.0).starts_with("entretien dans "));
    }
}
