//! Entretien des aéronefs (LOCATIONS, bases aériennes), en logique pure : ce qui leur reste de vol avant qu'il soit dû, et
//! les ordres qu'un aéronef à bout, ou avarié (G-05), refuse, comme le serveur en juge.

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::protocol::{AeronefVue, Consigne, PhaseVol};

/// Pourquoi il ne part pas : à bout de potentiel, avarié.
const DU: &str = "Entretien dû : l'envoyer à une base aérienne tenue, ou sur un navire";
const AVARIE: &str = "Avarié : pour le réparer, l'envoyer à une base aérienne tenue, ou sur un navire";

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

/// Posé, à bout ou avarié : il ne va plus que là où on l'entretient et le répare. Pourquoi.
fn retenu(a: &AeronefVue) -> Option<&'static str> {
    let pourquoi = if crate::cellules::avarie(a) { Some(AVARIE) } else { (a.potentiel == 0).then_some(DU) };
    pourquoi.filter(|_| a.phase == PhaseVol::Pose)
}

/// Retire des ordres les aéronefs que le serveur garderait au sol ; pourquoi, s'il y en avait. `base(p)` : on entretient
/// les aéronefs en `p`.
pub fn filtrer(
    ordres: &mut [(Vec<u32>, Consigne)],
    aeronefs: &[AeronefVue],
    base: impl Fn(Pos) -> bool,
) -> Option<&'static str> {
    let dus: Vec<(u32, &str)> = aeronefs.iter().filter_map(|a| Some((a.numero, retenu(a)?))).collect();
    let mut pourquoi = None;
    for (numeros, consigne) in ordres.iter_mut() {
        let permis = match *consigne {
            // Sur un navire : y apponter.
            Consigne::Tenir | Consigne::Debarquer | Consigne::Embarquer { .. } => true,
            Consigne::Rejoindre { but } => base(but),
            _ => false,
        };
        if !permis {
            numeros.retain(|n| {
                let du = dus.iter().find(|x| x.0 == *n).map(|x| x.1);
                pourquoi = pourquoi.or(du);
                du.is_none()
            });
        }
    }
    pourquoi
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
        assert_eq!(juger(Consigne::Rejoindre { but: loin }), (vec![2, 3], Some(DU)));
        assert_eq!(juger(Consigne::Rejoindre { but: BREST }), (vec![1, 2, 3], None));
        assert_eq!(juger(Consigne::Embarquer { vehicule: 40 }), (vec![1, 2, 3], None));
        // Avarié, de même ; en vol, il finit ce qu'il fait.
        let avarie = |phase| AeronefVue { perte: 200, ..a(4, 200, phase) };
        let juger = |phase| {
            let mut o = [(vec![4], Consigne::Rejoindre { but: loin })];
            (filtrer(&mut o, &[avarie(phase)], base), o[0].0.len())
        };
        assert_eq!(juger(PhaseVol::Pose), (Some(AVARIE), 0));
        assert_eq!(juger(PhaseVol::Croisiere), (None, 1));
        assert_eq!(phrase(0.0), "entretien dû");
        assert!(phrase(7200.0).starts_with("entretien dans "));
    }
}
