//! Inventaire des soldats choisis (D-05) : ce qui leur reste de rations, d'eau, de soins et de piles, sur
//! ce qu'ils emportent au complet. Leurs munitions sont les jauges de leurs armes.

use beta1_common::catalogue::{Catalogue, IdRessource};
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

/// Provisions des soldats de la sélection, par ressource : ce qui leur reste, ce qu'ils emportent au complet.
pub fn totaux(sel: &Selection, unites: &[UniteVue], c: &Catalogue) -> Vec<(IdRessource, [f32; 2])> {
    let Some(regles) = c.sante() else { return Vec::new() };
    // Un civil ne mange pas de rations (A-18).
    let mut totaux: Vec<(IdRessource, [f32; 2])> = Vec::new();
    for u in unites.iter().filter(|u| sel.0.contains(&u.numero)) {
        let Some(t) = c.unites().get(usize::from(u.genre)) else { continue };
        let (Some(s), Some(i), Some(repas)) = (u.sante, t.inventaire, c.repas(t)) else { continue };
        for ((r, plein), part) in i.provisions.par_ressource(regles, repas).into_iter().zip(s.provisions) {
            let reste = plein * f32::from(part) / 255.0;
            match totaux.iter_mut().find(|x| x.0 == r) {
                Some((_, t)) => *t = [t[0] + reste, t[1] + plein],
                None => totaux.push((r, [reste, plein])),
            }
        }
    }
    totaux.retain(|(_, t)| t[1] > 0.0);
    totaux
}

/// Résumé des provisions des soldats de la sélection ; `None` si aucun n'en emporte.
pub fn resume(sel: &Selection, unites: &[UniteVue], c: Option<&Catalogue>, textes: &Textes) -> Option<Resume> {
    let c = c?;
    let totaux = totaux(sel, unites, c);
    let mots: Vec<String> = totaux
        .iter()
        .map(|&(r, [reste, plein])| {
            let unite = c.ressource(r).map(|t| t.unite);
            format!("{} {} / {}", textes.nom_ressource(c, r), precise(reste, unite), precise(plein, unite))
        })
        .collect();
    (!mots.is_empty()).then(|| Resume { texte: mots.join(" · "), epuise: totaux.iter().any(|(_, t)| t[0] <= 0.0) })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::catalogue::{
        Contenance, Inventaire, Provisions, ReglesColons, ReglesSante, TypeRessource, UniteCompte,
    };
    use beta1_common::protocol::{PROVISIONS_PLEINES, SanteVue};

    /// Règles des colons d'essai : le catalogue les veut dès qu'une unité est civile.
    pub(crate) const COLONS: ReglesColons = ReglesColons {
        vivres: IdRessource(0),
        repas: 2.0,
        surface: 35.0,
        rayon: 1500.0,
        debit: 30.0,
        marche: 1.3,
        detour: 1.3,
        privation: 4.0,
        secours: 40.0,
        preavis: 86_400.0,
        entassement: 3.0,
        risque_entassement: 0.2,
        alerte_malades: 0.1,
        embauche: 3000.0,
        novice: 0.5,
        plein_emploi: 4.0,
        journee: None,
    };

    #[test]
    fn provisions_additionnees() {
        let r = |id: &str, unite| TypeRessource { id: id.into(), unite, masse: 1.0, volume: 1.0, feu: 0.0 };
        let mut contenu = beta1_common::catalogue::Contenu {
            ressources: vec![
                r("eau", UniteCompte::Litre),
                r("materiel", UniteCompte::Kilogramme),
                r("rations", UniteCompte::Piece),
                r("vivres", UniteCompte::Kilogramme),
            ],
            colons: Some(ReglesColons { vivres: IdRessource(3), ..COLONS }),
            sante: Some(ReglesSante {
                eau: IdRessource(0),
                ration: IdRessource(2),
                ..ReglesSante::uniformes(IdRessource(1), 0.5)
            }),
            ..crate::commandement::tests::contenu()
        };
        let inventaire = Some(Inventaire {
            porte: Contenance { masse: 50.0, volume: 50.0 },
            sac: None,
            provisions: Provisions { rations: 2.0, eau: 4.0, medicaments: 0.0, materiel: 0.2, piles: 0.0, sacs: 0.0 },
        });
        contenu.unites[0].inventaire = inventaire;
        (contenu.unites[1].inventaire, contenu.unites[1].civil) = (inventaire, true);
        let c = Catalogue::new(contenu).unwrap();
        let soldat = |numero, provisions| UniteVue {
            sante: Some(SanteVue { provisions, ..SanteVue::default() }),
            ..crate::commandement::tests::u(numero, 0, [0.0, 0.0])
        };
        // Le premier est au complet ; le deuxième a mangé une ration et bu toute son eau ; le troisième, un
        // civil, a deux repas de vivres.
        let civil = UniteVue { genre: 1, ..soldat(3, PROVISIONS_PLEINES) };
        let unites = [soldat(1, PROVISIONS_PLEINES), soldat(2, [128, 0, 255, 255, 255, 255]), civil];
        let resume = |n: &[u32]| resume(&Selection(n.iter().copied().collect()), &unites, Some(&c), &Textes::default());
        let deux = resume(&[1, 2]).unwrap();
        assert!(!deux.epuise);
        assert_eq!(
            deux.texte,
            "ressource-rations 3 / 4 · ressource-eau 4 L / 8 L · ressource-materiel 0,4 kg / 0,4 kg"
        );
        assert_eq!(
            resume(&[3]).unwrap().texte,
            "ressource-vivres 4 kg / 4 kg · ressource-eau 4 L / 4 L · ressource-materiel 0,2 kg / 0,2 kg"
        );
        assert!(resume(&[2]).unwrap().epuise);
        assert!(resume(&[9]).is_none());
    }
}
