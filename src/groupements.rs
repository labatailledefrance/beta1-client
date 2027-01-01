//! Groupements tactiques (D-01) : des unités de toute provenance, réunies par les joueurs sous un nom, à côté de
//! l'organigramme. Logique pure : ce que le serveur en dit, et les ordres qui les changent. Le volet est dans
//! [`crate::interface`].

use std::collections::{BTreeSet, HashMap};

use beta1_common::protocol::{
    Consigne, GroupementVue, MAX_GROUPEMENTS, MAX_UNITES_GROUPEMENT, MAX_UNITES_ORDRE, Regroupement, nom_valide,
};

/// Les groupements, par numéro, et celui de chaque unité.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Groupements {
    liste: Vec<GroupementVue>,
    de: HashMap<u32, u32>,
    version: u64,
}

impl Groupements {
    /// Reçoit la liste entière.
    pub fn recevoir(&mut self, liste: Vec<GroupementVue>) {
        self.de = liste.iter().flat_map(|g| g.unites.cases().map(|u| (u, g.numero))).collect();
        self.liste = liste;
        self.version += 1;
    }

    /// Change à chaque liste reçue.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Tous, par numéro.
    pub fn tous(&self) -> &[GroupementVue] {
        &self.liste
    }

    pub fn get(&self, numero: u32) -> Option<&GroupementVue> {
        self.liste.iter().find(|g| g.numero == numero)
    }

    /// Ses unités.
    pub fn unites(&self, numero: u32) -> BTreeSet<u32> {
        self.get(numero).map_or_else(BTreeSet::new, |g| g.unites.cases().collect())
    }

    /// Celui de cette unité.
    pub fn de(&self, unite: u32) -> Option<u32> {
        self.de.get(&unite).copied()
    }

    /// Celui dont sont toutes ces unités.
    pub fn commun(&self, unites: &BTreeSet<u32>) -> Option<&GroupementVue> {
        let n = self.de(*unites.first()?)?;
        unites.iter().all(|u| self.de(*u) == Some(n)).then(|| self.get(n))?
    }

    /// Pourquoi ces unités ne peuvent pas rejoindre le groupement de ce nom ; `None` : elles le peuvent.
    pub fn refus(&self, unites: &BTreeSet<u32>, nom: &str) -> Option<String> {
        if !nom_valide(nom) {
            return Some("Il lui faut un nom".to_owned());
        }
        let la = self.liste.iter().find(|g| g.nom == nom);
        if la.is_none() && self.liste.len() >= MAX_GROUPEMENTS {
            return Some(format!("{MAX_GROUPEMENTS} groupements au plus : en dissoudre un d'abord"));
        }
        let total = la.map_or(0, |g| g.unites.len() as usize)
            + unites.iter().filter(|u| la.is_none_or(|g| !g.unites.contient(**u))).count();
        (total > MAX_UNITES_GROUPEMENT)
            .then(|| format!("{MAX_UNITES_GROUPEMENT} unités au plus par groupement : il en aurait {total}"))
    }
}

/// Les ordres qui font rejoindre à ces unités le groupement de ce nom, créé au besoin : un ordre ne s'adresse qu'à
/// [`MAX_UNITES_ORDRE`] unités.
pub fn rejoindre(unites: &BTreeSet<u32>, nom: &str) -> Vec<(Vec<u32>, Consigne)> {
    par_paquets(unites, &Regroupement::Rejoindre { nom: nom.to_owned() })
}

/// Ceux qui les font quitter le leur.
pub fn quitter(unites: &BTreeSet<u32>) -> Vec<(Vec<u32>, Consigne)> {
    par_paquets(unites, &Regroupement::Quitter)
}

fn par_paquets(unites: &BTreeSet<u32>, geste: &Regroupement) -> Vec<(Vec<u32>, Consigne)> {
    let tous: Vec<u32> = unites.iter().copied().collect();
    tous.chunks(MAX_UNITES_ORDRE).map(|v| (v.to_vec(), Consigne::Grouper(geste.clone()))).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::protocol::Plages;

    use super::*;

    pub(crate) fn groupement(numero: u32, nom: &str, unites: impl IntoIterator<Item = u32>) -> GroupementVue {
        GroupementVue { numero, nom: nom.to_owned(), unites: Plages::depuis(unites) }
    }

    fn ens(v: impl IntoIterator<Item = u32>) -> BTreeSet<u32> {
        v.into_iter().collect()
    }

    #[test]
    fn le_groupement_d_une_selection() {
        let mut g = Groupements::default();
        g.recevoir(vec![groupement(1, "Armada", [1, 2, 900]), groupement(4, "Brest", [3])]);
        let commun = |v: &[u32]| g.commun(&ens(v.iter().copied())).map(|x| x.numero);
        assert_eq!([commun(&[1, 900]), commun(&[1, 3]), commun(&[1, 7]), commun(&[])], [Some(1), None, None, None]);
        assert_eq!((g.de(3), g.de(7), g.unites(1)), (Some(4), None, ens([1, 2, 900])));
        g.recevoir(vec![]);
        assert_eq!((g.de(3), g.version()), (None, 2));
    }

    #[test]
    fn un_groupement_a_500_unites_au_plus() {
        let mut g = Groupements::default();
        g.recevoir(vec![groupement(1, "Armada", 0..300)]);
        assert_eq!(g.refus(&ens(300..500), "Armada"), None);
        assert_eq!(g.refus(&ens(100..500), "Armada"), None, "celles qui y sont déjà ne comptent qu'une fois");
        assert!(g.refus(&ens(300..501), "Armada").is_some_and(|x| x.contains("501")));
        assert_eq!(g.refus(&ens(300..501), "Brest"), None);
        assert!(g.refus(&ens([1]), " ").is_some());
    }

    #[test]
    fn au_dela_d_un_ordre_il_en_part_plusieurs() {
        let v = rejoindre(&ens(0..500), "Armada");
        assert_eq!(v.iter().map(|x| x.0.len()).collect::<Vec<_>>(), [MAX_UNITES_ORDRE, 500 - MAX_UNITES_ORDRE]);
        assert!(v.iter().all(|x| x.1 == Consigne::Grouper(Regroupement::Rejoindre { nom: "Armada".into() })));
        assert_eq!(quitter(&ens([4])), [(vec![4], Consigne::Grouper(Regroupement::Quitter))]);
    }
}
