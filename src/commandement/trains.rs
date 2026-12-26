//! Trains choisis (logique pure) : ce qu'ils font, en mots, leur ordre en cours, leurs cartes (D-03).

use std::collections::BTreeMap;

use beta1_common::catalogue::Catalogue;
use beta1_common::protocol::{EtatTrain, Port, TrainVue};

use super::{Carte, Etat};
use crate::cargaison::Ligne;
use crate::nombres::milliers;
use crate::symboles::Symbole;
use crate::textes::Textes;

/// Première partie de la clé d'une carte de trains en vue ; au loin, ils ont celle de leur sorte.
pub const CLE: u8 = 8;

/// Où en est un train, en mots.
pub fn etat(t: &TrainVue) -> &'static str {
    match t.etat {
        EtatTrain::Arrete if t.a_quai.is_some() => "en gare",
        EtatTrain::Arrete => "à l'arrêt",
        EtatTrain::EnRoute => "en route",
        EtatTrain::SansConducteur => "attend un conducteur",
        EtatTrain::SansVoie => "aucune voie n'y mène",
        EtatTrain::SansCourant => "attend du courant",
        EtatTrain::VoieCoupee => "voie coupée",
        EtatTrain::Immobilise => "immobilisé",
    }
}

/// Ordre en cours du premier de ces trains qui a une gare à rejoindre, et ce qui le retient ; à défaut, ils
/// tiennent. `nom` : celui d'une gare. `None` : aucun train.
pub fn ordre(trains: &[TrainVue], nom: impl Fn(Port) -> String) -> Option<(&'static str, String)> {
    let Some((t, gare)) = trains.iter().find_map(|t| Some((t, t.vers?))) else {
        return trains.first().map(|t| ("Tenir", etat(t).to_owned()));
    };
    let allure = if t.vitesse > 0 { format!(" · {} km/h", u32::from(t.vitesse) * 36 / 10) } else { String::new() };
    Some(("Rejoindre", format!("{} · {}{allure}", nom(gare), etat(t))))
}

/// Cartes des trains choisis, par type : le plus gêné d'entre eux donne l'état, puis ceux qui roulent ; unités et
/// fret à bord.
pub fn cartes_trains(trains: &[TrainVue], c: Option<&Catalogue>, textes: &Textes) -> Vec<Carte> {
    let rang = |t: &TrainVue| match t.etat {
        EtatTrain::Arrete => 0,
        EtatTrain::EnRoute => 1,
        EtatTrain::Immobilise => 3,
        _ => 2,
    };
    let mut par: BTreeMap<u16, (Carte, u8, u32)> = BTreeMap::new();
    for t in trains {
        let (carte, pire, tonnes) = par.entry(t.genre).or_insert_with(|| {
            let nom = c.map_or_else(|| format!("train {}", t.genre), |c| textes.nom_train(c, t.genre));
            (Carte::new((CLE, t.genre), nom, Symbole::Train, Etat::Vol(etat(t))), rang(t), 0)
        });
        carte.compter(t.numero, false);
        *carte.passagers.get_or_insert(0) += u32::from(t.unites);
        *tonnes += t.tonnes;
        if rang(t) > *pire {
            (carte.etat, *pire) = (Etat::Vol(etat(t)), rang(t));
        }
    }
    let finie = |(mut k, _, tonnes): (Carte, u8, u32)| {
        k.cargaison = (tonnes > 0).then(|| vec![Ligne::stocks("Fret", format!("{} t", milliers(u64::from(tonnes))))]);
        k
    };
    par.into_values().map(finie).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trains::tests::train;

    #[test]
    fn une_carte_par_type_de_train() {
        let roule = TrainVue { etat: EtatTrain::EnRoute, unites: 40, ..train(7) };
        let coupe = TrainVue { etat: EtatTrain::VoieCoupee, tonnes: 1_200, unites: 2, ..train(8) };
        let k = cartes_trains(&[roule, coupe, TrainVue { genre: 1, ..train(9) }], None, &Textes::default());
        assert_eq!(k.len(), 2);
        assert_eq!((k[0].nombre, k[0].passagers, k[0].numeros.clone()), (2, Some(42), vec![7, 8]));
        assert_eq!((&k[0].etat, k[0].cle), (&Etat::Vol("voie coupée"), (CLE, 0)));
        let fret = k[0].cargaison.as_deref().and_then(|l| l.first()).map(|l| l.nom.as_str());
        assert_eq!((fret, &k[1].cargaison), (Some("Fret"), &None));
    }

    #[test]
    fn l_ordre_dit_la_gare_et_ce_qui_le_retient() {
        let gare = Port { categorie: 5, rang: 12 };
        let nom = |_| "Gare de Brest".to_owned();
        assert_eq!(ordre(&[], nom), None);
        let en_gare = TrainVue { a_quai: Some(gare), ..train(7) };
        assert_eq!(ordre(&[train(6)], nom), Some(("Tenir", "à l'arrêt".into())));
        assert_eq!(ordre(std::slice::from_ref(&en_gare), nom), Some(("Tenir", "en gare".into())));
        let part = |etat, vitesse| TrainVue { etat, vitesse, vers: Some(gare), ..en_gare.clone() };
        let dit = |t: TrainVue| ordre(&[train(6), t], nom).unwrap().1;
        assert_eq!(dit(part(EtatTrain::SansConducteur, 0)), "Gare de Brest · attend un conducteur");
        assert_eq!(dit(part(EtatTrain::EnRoute, 40)), "Gare de Brest · en route · 144 km/h");
    }
}
