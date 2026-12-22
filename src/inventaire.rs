//! Inventaire des soldats choisis (D-05) : ce qui leur reste de rations, d'eau et de soins, sur
//! ce qu'ils emportent au complet. Leurs munitions sont les jauges de leurs armes.

use beta1_common::catalogue::Catalogue;
use beta1_common::protocol::UniteVue;

use crate::nombres::precise;
use crate::selection::Selection;
use crate::textes::Textes;

/// Provisions des soldats choisis, additionnées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resume {
    /// « Rations de combat 14 / 16 · Eau potable 30 L / 32 L ».
    pub texte: String,
    /// L'une d'elles est épuisée.
    pub epuise: bool,
}

/// Résumé des provisions des soldats de la sélection ; `None` si aucun n'en emporte.
pub fn resume(sel: &Selection, unites: &[UniteVue], c: Option<&Catalogue>, textes: &Textes) -> Option<Resume> {
    let c = c?;
    let regles = c.sante()?;
    // Ce qui reste, ce qu'ils emportent au complet, par provision.
    let mut totaux = [[0.0f32; 2]; 4];
    for u in unites.iter().filter(|u| sel.0.contains(&u.numero)) {
        let inventaire = c.unites().get(usize::from(u.genre)).and_then(|t| t.inventaire);
        let (Some(s), Some(i)) = (u.sante, inventaire) else { continue };
        for ((t, part), (_, plein)) in totaux.iter_mut().zip(s.provisions).zip(i.provisions.par_ressource(regles)) {
            *t = [t[0] + plein * f32::from(part) / 255.0, t[1] + plein];
        }
    }
    let ressources = beta1_common::catalogue::Provisions::default().par_ressource(regles).map(|x| x.0);
    let emportees = || ressources.iter().zip(totaux).filter(|(_, t)| t[1] > 0.0);
    let mots: Vec<String> = emportees()
        .map(|(&r, [reste, plein])| {
            let unite = c.ressource(r).map(|t| t.unite);
            format!("{} {} / {}", textes.nom_ressource(c, r), precise(reste, unite), precise(plein, unite))
        })
        .collect();
    (!mots.is_empty()).then(|| Resume { texte: mots.join(" · "), epuise: emportees().any(|(_, t)| t[0] <= 0.0) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::catalogue::{
        Contenance, IdRessource, Inventaire, Provisions, ReglesSante, TypeRessource, UniteCompte,
    };
    use beta1_common::protocol::{PROVISIONS_PLEINES, SanteVue};

    #[test]
    fn provisions_additionnees() {
        let r = |id: &str, unite| TypeRessource { id: id.into(), unite, masse: 1.0, volume: 1.0 };
        let mut contenu = beta1_common::catalogue::Contenu {
            ressources: vec![
                r("eau", UniteCompte::Litre),
                r("materiel", UniteCompte::Kilogramme),
                r("rations", UniteCompte::Piece),
            ],
            sante: Some(ReglesSante {
                eau: IdRessource(0),
                ration: IdRessource(2),
                ..ReglesSante::uniformes(IdRessource(1), 0.5)
            }),
            ..crate::commandement::tests::contenu()
        };
        contenu.unites[0].inventaire = Some(Inventaire {
            porte: Contenance { masse: 50.0, volume: 50.0 },
            sac: None,
            provisions: Provisions { rations: 2.0, eau: 4.0, medicaments: 0.0, materiel: 0.2 },
        });
        let c = Catalogue::new(contenu).unwrap();
        let soldat = |numero, provisions| UniteVue {
            sante: Some(SanteVue { provisions, ..SanteVue::default() }),
            ..crate::commandement::tests::u(numero, 0, [0.0, 0.0])
        };
        // Le premier est au complet ; le deuxième a mangé une ration et bu toute son eau.
        let unites = [soldat(1, PROVISIONS_PLEINES), soldat(2, [128, 0, 255, 255])];
        let resume = |n: &[u32]| resume(&Selection(n.iter().copied().collect()), &unites, Some(&c), &Textes::default());
        let deux = resume(&[1, 2]).unwrap();
        assert!(!deux.epuise);
        assert_eq!(
            deux.texte,
            "ressource-rations 3 / 4 · ressource-eau 4 L / 8 L · ressource-materiel 0,4 kg / 0,4 kg"
        );
        assert!(resume(&[2]).unwrap().epuise);
        assert!(resume(&[9]).is_none());
    }
}
