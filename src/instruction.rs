//! Instruction dans un camp d'entraînement (G-06, A-18), en logique pure : le camp où sont les unités choisies,
//! s'il est tenu, et les formations dont elles peuvent apprendre le métier. Le serveur en juge ; le panneau de
//! sélection dit la même chose que lui.

use beta1_common::catalogue::{Catalogue, IdFormation, IdUnite};
use beta1_common::lieux::Lieu;
use beta1_common::protocol::{Consigne, UniteVue};

use crate::selection::Selection;
use crate::textes::Textes;

/// Une formation que des unités choisies peuvent devenir.
#[derive(Debug, Clone, PartialEq)]
pub struct Choix {
    /// Son modèle (indice dans les formations du catalogue).
    pub modele: u16,
    /// Son nom, combien d'unités choisies peuvent s'y instruire et combien il en faut : « Groupe de combat
    /// (10/9) ».
    pub nom: String,
    /// Durée de l'instruction (s).
    pub duree: f32,
    /// Les unités choisies qui peuvent la suivre, croissantes.
    pub unites: Vec<u32>,
}

impl Choix {
    /// L'ordre, aux seules unités que l'instruction admet.
    pub fn ordre(&self) -> (Vec<u32>, Consigne) {
        (self.unites.clone(), Consigne::Instruire { modele: self.modele })
    }
}

/// Le camp où sont les unités choisies, et ce qu'elles peuvent y apprendre.
#[derive(Debug, Clone, PartialEq)]
pub struct Etat {
    /// Nom du camp.
    pub camp: String,
    /// Garnison du génie qui y est, et celle qu'il faut : sans elle, rien n'avance.
    pub garnison: (u16, u16),
    /// Formations possibles, les plus petites d'abord.
    pub choix: Vec<Choix>,
}

/// État des choisies dans un des `camps` de la carte ; `None` : elles ne sont dans aucun, ou n'ont rien à y
/// apprendre.
pub fn etat(sel: &Selection, unites: &[UniteVue], camps: &[Lieu], c: Option<&Catalogue>, t: &Textes) -> Option<Etat> {
    let c = c?;
    let regles = c.camps()?;
    let choisies = || unites.iter().filter(|u| sel.0.contains(&u.numero));
    let camp = camps.iter().find(|l| choisies().any(|u| u.pos.distance(l.pos) <= regles.rayon))?;
    let dedans = |u: &&UniteVue| u.pos.distance(camp.pos) <= regles.rayon;
    let mut choix: Vec<(u32, Choix)> = Vec::new();
    for (k, f) in c.formations().iter().enumerate() {
        let Some(i) = &f.instruction else { continue };
        let admise = |u: &&UniteVue| {
            let experience = u.sante.map_or(0.0, |s| f32::from(s.experience) / f32::from(u8::MAX));
            i.admet(IdUnite(u.genre), experience)
        };
        let mut admises: Vec<u32> = choisies().filter(dedans).filter(admise).map(|u| u.numero).collect();
        if admises.is_empty() {
            continue;
        }
        admises.sort_unstable();
        let effectif = c.effectif(IdFormation(k as u16));
        let nom = format!("{} ({}/{effectif})", t.texte(&format!("formation-{}", f.id)), admises.len());
        choix.push((effectif, Choix { modele: k as u16, nom, duree: i.duree, unites: admises }));
    }
    if choix.is_empty() {
        return None;
    }
    choix.sort_by_key(|(effectif, x)| (*effectif, x.modele));
    let genie = unites.iter().filter(|u| regles.unites.contains(&IdUnite(u.genre))).filter(dedans).count();
    Some(Etat {
        camp: camp.nom.clone(),
        garnison: (genie.min(usize::from(u16::MAX)) as u16, regles.garnison),
        choix: choix.into_iter().map(|x| x.1).collect(),
    })
}

impl Etat {
    /// Le camp en une ligne, et s'il est tenu.
    pub fn tenue(&self) -> (String, bool) {
        let (la, il_faut) = self.garnison;
        if la >= il_faut {
            (format!("{} : tenu par le génie", self.camp), true)
        } else {
            (format!("{} : garnison du génie {la}/{il_faut}, l'instruction n'avance pas", self.camp), false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, contenu, u};
    use beta1_common::catalogue::{Echelon, Instruction, ReglesCamps, TypeFormation};
    use beta1_common::protocol::SanteVue;

    /// Types du catalogue d'essai : l'un s'instruit, l'autre tient le camp.
    const ELEVE: u16 = 0;
    const GENIE: u16 = 1;

    fn catalogue() -> Catalogue {
        let mut x = contenu();
        let f = |id: &str, n: usize, experience| TypeFormation {
            id: id.into(),
            echelon: Echelon::Groupe,
            membres: vec![IdUnite(GENIE); n],
            elements: vec![],
            ecart: 30.0,
            numerotee: true,
            instruction: Some(Instruction { duree: 3600.0, experience, depuis: vec![IdUnite(ELEVE)] }),
        };
        x.formations = vec![f("groupe", 3, 0.0), f("raid", 2, 0.5), f("vide", 1, 1.0)];
        let (lieux, unites) = (vec!["Camp".to_owned()], vec![IdUnite(GENIE)]);
        x.camps = Some(ReglesCamps { lieux, rayon: 500.0, garnison: 2, unites });
        Catalogue::new(x).unwrap()
    }

    #[test]
    fn ce_que_les_choisies_peuvent_apprendre() {
        let c = catalogue();
        let camps = [Lieu { categorie: 9, pos: BREST, nom: "Camp".into() }];
        let aguerri = SanteVue { experience: 200, ..SanteVue::default() };
        // Deux élèves au camp, dont un aguerri ; un troisième trop loin ; un sapeur au camp, un autre dehors.
        let unites = [
            u(4, ELEVE, [10.0, 0.0]),
            UniteVue { sante: Some(aguerri), ..u(2, ELEVE, [20.0, 0.0]) },
            u(7, ELEVE, [900.0, 0.0]),
            u(8, GENIE, [0.0, 30.0]),
            u(9, GENIE, [0.0, 600.0]),
        ];
        let de = |n: &[u32], unites: &[UniteVue], camps: &[Lieu]| {
            etat(&Selection(n.iter().copied().collect()), unites, camps, Some(&c), &Textes::default())
        };
        let e = de(&[2, 4, 7, 8], &unites, &camps).unwrap();
        let vus: Vec<(&str, Vec<u32>)> = e.choix.iter().map(|x| (x.nom.as_str(), x.unites.clone())).collect();
        assert_eq!(vus, [("formation-raid (1/2)", vec![2]), ("formation-groupe (2/3)", vec![2, 4])]);
        assert_eq!(e.choix[1].ordre(), (vec![2, 4], Consigne::Instruire { modele: 0 }));
        assert_eq!((e.garnison, e.tenue().1), ((1, 2), false));
        // Le second sapeur arrive : le camp est tenu.
        let mut tenu = unites;
        tenu[4] = u(9, GENIE, [0.0, 400.0]);
        assert!(de(&[4], &tenu, &camps).unwrap().tenue().1);
        // Hors du camp, sans rien à apprendre, ou sans camp : rien.
        assert_eq!(de(&[7], &unites, &camps), None);
        assert_eq!(de(&[8], &unites, &camps), None);
        assert_eq!(de(&[2, 4], &unites, &[]), None);
    }
}
