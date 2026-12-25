//! Ordres d'un clic droit, en logique pure : ce que les domaines y changent selon ce qui est sous le clic.

use beta1_common::protocol::Consigne;

/// Ordres d'un clic : les unités, leur consigne.
pub type Ordres = Vec<(Vec<u32>, Consigne)>;

/// Donne à ceux qui allaient se rendre au point du clic et qui en sont capables (`peut`) la consigne qu'appelle ce qui
/// est sous le clic (`consigne`, demandée seulement quand l'un d'eux en est capable ; `None` : rien ne s'y prête) ; les
/// autres gardent leur ordre.
pub fn detourner(ordres: &mut Ordres, peut: impl Fn(u32) -> bool, consigne: impl FnOnce() -> Option<Consigne>) {
    let y_vont = |o: &Consigne| matches!(o, Consigne::Rejoindre { .. });
    let envoyes = ordres.iter().filter(|(_, o)| y_vont(o)).flat_map(|(n, _)| n.iter().copied());
    let capables: Vec<u32> = envoyes.filter(|n| peut(*n)).collect();
    if capables.is_empty() {
        return;
    }
    let Some(consigne) = consigne() else { return };
    for (numeros, _) in ordres.iter_mut().filter(|(_, o)| y_vont(o)) {
        numeros.retain(|n| !capables.contains(n));
    }
    ordres.retain(|(numeros, _)| !numeros.is_empty());
    ordres.push((capables, consigne));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;

    #[test]
    fn les_capables_changent_d_ordre_les_autres_gardent_le_leur() {
        let y_aller = |n: &[u32]| (n.to_vec(), Consigne::Rejoindre { but: BREST });
        let clic = |convient: bool| {
            let mut o = vec![y_aller(&[1, 2]), (vec![4], Consigne::Embarquer { vehicule: 9 }), y_aller(&[6])];
            detourner(&mut o, |n| n % 2 == 0, || convient.then_some(Consigne::Tenir));
            o
        };
        let embarque = (vec![4], Consigne::Embarquer { vehicule: 9 });
        assert_eq!(clic(false), [y_aller(&[1, 2]), embarque.clone(), y_aller(&[6])]);
        assert_eq!(clic(true), [y_aller(&[1]), embarque, (vec![2, 6], Consigne::Tenir)]);
        // Personne n'en est capable : on ne regarde même pas ce qui est sous le clic.
        let mut o = vec![y_aller(&[1])];
        detourner(&mut o, |_| false, || unreachable!("personne n'en est capable"));
        assert_eq!(o, [y_aller(&[1])]);
    }
}
