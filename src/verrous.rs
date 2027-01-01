//! Contrôle exclusif d'un régiment ou d'un groupement tactique (H-03) : ce que le serveur en dit, et de quel régiment est la
//! sélection. Logique pure ;
//! les boutons sont dans [`crate::interface`].

use std::collections::{BTreeSet, HashMap};

use beta1_common::catalogue::Echelon;
use beta1_common::protocol::{CibleVerrou, TICKS_PER_SECOND, VerrouVue};

use crate::groupements::Groupements;
use crate::organigramme::Organigramme;

/// Il reste moins que cela (s) : on prévient celui qui commande.
pub const BIENTOT: u16 = 60;

/// Les régiments et les groupements sous contrôle exclusif, et le tick où le serveur l'a dit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Verrous {
    pris: Vec<VerrouVue>,
    recus: u64,
    /// Couleur ([`crate::joueurs`]) de qui commande chacune de leurs unités.
    couleurs: HashMap<u32, u16>,
}

impl Verrous {
    /// Reçoit la liste, au tick `tick`.
    pub fn recevoir(&mut self, pris: Vec<VerrouVue>, tick: u64, o: &Organigramme, g: &Groupements) {
        (self.pris, self.recus) = (pris, tick);
        self.colorier(o, g);
    }

    /// Refait les couleurs des unités : l'organigramme ou les groupements ont changé, ou ce qui est pris.
    pub fn colorier(&mut self, o: &Organigramme, g: &Groupements) {
        let unites = |c: CibleVerrou| match c {
            CibleVerrou::Regiment(f) => o.unites(f),
            CibleVerrou::Groupement(n) => g.unites(n),
        };
        let de = |v: &VerrouVue| unites(v.cible).into_iter().map(|u| (u, v.couleur)).collect::<Vec<_>>();
        self.couleurs = self.pris.iter().flat_map(de).collect();
    }

    /// Couleur de qui commande seul cette unité.
    pub fn couleur(&self, unite: u32) -> Option<u16> {
        self.couleurs.get(&unite).copied()
    }

    /// Couleur de qui commande seul toutes ces unités.
    pub fn couleur_commune(&self, unites: &[u32]) -> Option<u16> {
        let (premiere, autres) = unites.split_first()?;
        self.couleur(*premiere).filter(|c| autres.iter().all(|u| self.couleur(*u) == Some(*c)))
    }

    /// Couleurs de ceux qui commandent seuls.
    pub fn joueurs(&self) -> impl Iterator<Item = u16> + '_ {
        self.pris.iter().map(|v| v.couleur)
    }

    /// Ceux qui courent encore au tick `tick`, avec ce qu'il leur reste alors.
    pub fn en_cours(&self, tick: u64) -> impl Iterator<Item = VerrouVue> + '_ {
        let passe = tick.saturating_sub(self.recus) / u64::from(TICKS_PER_SECOND);
        let passe = u16::try_from(passe).unwrap_or(u16::MAX);
        let encore = move |v: &VerrouVue| Some(VerrouVue { reste: v.reste.checked_sub(passe)?, ..v.clone() });
        self.pris.iter().filter_map(encore).filter(|v| v.reste > 0)
    }

    /// Celui de cette cible.
    pub fn de(&self, cible: CibleVerrou, tick: u64) -> Option<VerrouVue> {
        self.en_cours(tick).find(|v| v.cible == cible)
    }
}

/// Le régiment dont sont toutes ces unités, par le numéro de sa formation.
pub fn regiment(o: &Organigramme, unites: &BTreeSet<u32>) -> Option<u32> {
    let est_un = |f: &u32| o.formations.get(f).is_some_and(|x| x.echelon == Echelon::Regiment);
    o.chaine(o.commune(unites)?).into_iter().find(est_un)
}

/// Ce qu'il reste d'un contrôle, en minutes entamées : « encore 4 min ».
pub fn reste(secondes: u16) -> String {
    match secondes.div_ceil(60) {
        0 | 1 => "moins d'une minute".to_owned(),
        n => format!("encore {n} min"),
    }
}

#[cfg(test)]
mod tests {
    use CibleVerrou::{Groupement, Regiment};

    use super::*;
    use crate::groupements::tests::groupement;
    use crate::organigramme::tests::f;

    fn verrou(regiment: u32, reste: u16) -> VerrouVue {
        VerrouVue { cible: Regiment(regiment), auteur: "Marin".into(), couleur: regiment as u16, reste, a_moi: false }
    }

    #[test]
    fn le_temps_passe_sans_que_le_serveur_le_redise() {
        let mut v = Verrous::default();
        v.recevoir(vec![verrou(3, 300), verrou(8, 30)], 1000, &Organigramme::default(), &Groupements::default());
        let a = |s: u64| 1000 + s * u64::from(TICKS_PER_SECOND);
        assert_eq!(
            v.en_cours(a(20)).map(|x| (x.cible, x.reste)).collect::<Vec<_>>(),
            [(Regiment(3), 280), (Regiment(8), 10)]
        );
        assert_eq!(v.en_cours(a(30)).map(|x| x.cible).collect::<Vec<_>>(), [Regiment(3)]);
        assert_eq!(
            (v.de(Regiment(3), a(0)).map(|x| x.reste), v.de(Regiment(3), a(300)), v.de(Regiment(3), u64::MAX)),
            (Some(300), None, None)
        );
        assert_eq!(
            [300, 241, 240, 61, 60, 1].map(reste),
            [
                "encore 5 min",
                "encore 5 min",
                "encore 4 min",
                "encore 2 min",
                "moins d'une minute",
                "moins d'une minute"
            ]
        );
    }

    #[test]
    fn le_regiment_de_la_selection() {
        let mut o = Organigramme::default();
        o.recevoir(vec![
            f(1, Echelon::Regiment, None, 0, &[(10, 11)]),
            f(2, Echelon::Compagnie, Some(1), 1, &[(20, 22)]),
            f(3, Echelon::Regiment, None, 0, &[(30, 32)]),
            f(4, Echelon::Section, None, 1, &[(40, 42)]),
        ]);
        let de = |unites: &[u32]| regiment(&o, &unites.iter().copied().collect());
        assert_eq!([de(&[21]), de(&[10, 20]), de(&[30])], [Some(1), Some(1), Some(3)]);
        assert_eq!([de(&[20, 30]), de(&[40]), de(&[99]), de(&[])], [None; 4]);

        // Chaque unité des régiments pris, compagnies comprises, a la couleur de qui les commande.
        let mut v = Verrous::default();
        v.recevoir(vec![verrou(1, 300), verrou(3, 300)], 0, &o, &Groupements::default());
        assert_eq!([21, 10, 30, 40].map(|u| v.couleur(u)), [Some(1), Some(1), Some(3), None]);
        assert_eq!(
            [&[10, 21][..], &[10, 30], &[21, 40], &[]].map(|u| v.couleur_commune(u)),
            [Some(1), None, None, None]
        );
        o.recevoir(vec![f(2, Echelon::Compagnie, Some(3), 1, &[(20, 22)])]);
        v.colorier(&o, &Groupements::default());
        assert_eq!(v.couleur(21), Some(3), "rattachée à l'autre régiment");
        v.recevoir(vec![], 0, &o, &Groupements::default());
        assert_eq!(v.couleur(21), None);
    }

    #[test]
    fn un_groupement_a_la_couleur_de_qui_le_commande() {
        let (mut v, mut g, o) = (Verrous::default(), Groupements::default(), Organigramme::default());
        g.recevoir(vec![groupement(2, "Armada", [7, 900])]);
        v.recevoir(vec![VerrouVue { cible: Groupement(2), ..verrou(5, 300) }], 0, &o, &g);
        assert_eq!([7, 900, 8].map(|u| v.couleur(u)), [Some(5), Some(5), None]);
        g.recevoir(vec![groupement(2, "Armada", [8])]);
        v.colorier(&o, &g);
        assert_eq!([7, 8].map(|u| v.couleur(u)), [None, Some(5)]);
    }
}
