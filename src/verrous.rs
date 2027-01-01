//! Contrôle exclusif d'un régiment (H-03) : ce que le serveur en dit, et de quel régiment est la sélection. Logique pure ;
//! les boutons sont dans [`crate::interface`].

use std::collections::{BTreeSet, HashMap};

use beta1_common::catalogue::Echelon;
use beta1_common::protocol::{TICKS_PER_SECOND, VerrouVue};

use crate::organigramme::Organigramme;

/// Il reste moins que cela (s) : on prévient celui qui commande.
pub const BIENTOT: u16 = 60;

/// Les régiments sous contrôle exclusif, et le tick où le serveur l'a dit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Verrous {
    pris: Vec<VerrouVue>,
    recus: u64,
    /// Couleur ([`crate::joueurs`]) de qui commande chaque unité de ces régiments.
    couleurs: HashMap<u32, u16>,
}

impl Verrous {
    /// Reçoit la liste, au tick `tick`.
    pub fn recevoir(&mut self, pris: Vec<VerrouVue>, tick: u64, o: &Organigramme) {
        (self.pris, self.recus) = (pris, tick);
        self.colorier(o);
    }

    /// Refait les couleurs des unités : l'organigramme a changé, ou les régiments pris.
    pub fn colorier(&mut self, o: &Organigramme) {
        let de = |v: &VerrouVue| o.unites(v.regiment).into_iter().map(|u| (u, v.couleur)).collect::<Vec<_>>();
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

    /// Couleurs de ceux qui ont un régiment.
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

    /// Celui de ce régiment.
    pub fn de(&self, regiment: u32, tick: u64) -> Option<VerrouVue> {
        self.en_cours(tick).find(|v| v.regiment == regiment)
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
    use super::*;
    use crate::organigramme::tests::f;

    fn verrou(regiment: u32, reste: u16) -> VerrouVue {
        VerrouVue { regiment, auteur: "Marin".into(), couleur: regiment as u16, reste, a_moi: false }
    }

    #[test]
    fn le_temps_passe_sans_que_le_serveur_le_redise() {
        let mut v = Verrous::default();
        v.recevoir(vec![verrou(3, 300), verrou(8, 30)], 1000, &Organigramme::default());
        let a = |s: u64| 1000 + s * u64::from(TICKS_PER_SECOND);
        assert_eq!(v.en_cours(a(20)).map(|x| (x.regiment, x.reste)).collect::<Vec<_>>(), [(3, 280), (8, 10)]);
        assert_eq!(v.en_cours(a(30)).map(|x| x.regiment).collect::<Vec<_>>(), [3]);
        assert_eq!((v.de(3, a(0)).map(|x| x.reste), v.de(3, a(300)), v.de(3, u64::MAX)), (Some(300), None, None));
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
        v.recevoir(vec![verrou(1, 300), verrou(3, 300)], 0, &o);
        assert_eq!([21, 10, 30, 40].map(|u| v.couleur(u)), [Some(1), Some(1), Some(3), None]);
        assert_eq!(
            [&[10, 21][..], &[10, 30], &[21, 40], &[]].map(|u| v.couleur_commune(u)),
            [Some(1), None, None, None]
        );
        o.recevoir(vec![f(2, Echelon::Compagnie, Some(3), 1, &[(20, 22)])]);
        v.colorier(&o);
        assert_eq!(v.couleur(21), Some(3), "rattachée à l'autre régiment");
        v.recevoir(vec![], 0, &o);
        assert_eq!(v.couleur(21), None);
    }
}
