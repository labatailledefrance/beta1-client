//! Sécuriser une commune (G-06) : l'ordre permanent d'une formation, dont chaque groupe choisit seul les zombies qu'il
//! va chercher (logique pure, testée en natif). Le serveur donne la consigne de chaque formation et le point désigné :
//! le panneau de la sélection dit l'ordre et sa commune, pas les seuls trajets qui en viennent.

use std::collections::BTreeSet;

use beta1_common::geo::Pos;
use beta1_common::protocol::CONSIGNE_SECURISER;

use crate::commandement::OrdreEnCours;
use crate::organigramme::Organigramme;

/// Point désigné par l'ordre de sécuriser des `choisies` : elles sont toute une formation qui l'a reçu.
fn zone(o: &Organigramme, choisies: &BTreeSet<u32>) -> Option<Pos> {
    let f = o.formations.get(&o.choisie(choisies)?)?;
    f.but.filter(|_| f.consigne == CONSIGNE_SECURISER)
}

/// Ordre en cours `ordre` des `choisies`, dit `(nom, detail)` : celui de sécuriser leur commune (`commune` : son nom, au
/// point désigné ; `None` : on ne la connaît pas encore), si elles l'ont.
pub(crate) fn annoter(
    o: &Organigramme,
    choisies: &BTreeSet<u32>,
    ordre: &OrdreEnCours,
    (nom, detail): (&'static str, String),
    commune: impl FnOnce(Pos) -> Option<String>,
) -> (&'static str, String) {
    let Some(zone) = zone(o, choisies) else { return (nom, detail) };
    let font = match ordre {
        OrdreEnCours::Rejoindre { .. } => detail,
        OrdreEnCours::Divers => "chaque groupe à sa cible".to_owned(),
        _ => "sur place".to_owned(),
    };
    ("Sécuriser", commune(zone).map_or_else(|| font.clone(), |c| format!("{c} · {font}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;
    use beta1_common::catalogue::Echelon;
    use beta1_common::protocol::{CONSIGNE_REJOINDRE, FormationVue, Plages};

    fn organigramme(consigne: u8) -> Organigramme {
        let mut o = Organigramme::default();
        o.recevoir(vec![FormationVue {
            numero: 3,
            modele: None,
            echelon: Echelon::Groupe,
            parent: None,
            ordinal: 1,
            regiment: None,
            membres: Plages(vec![(10, 13)]),
            consigne,
            but: Some(BREST),
            propre: true,
            dissoute: false,
            navire: None,
        }]);
        o
    }

    #[test]
    fn l_ordre_et_sa_commune() {
        let dit = |consigne: u8, choisies: &[u32], ordre: OrdreEnCours, nom: Option<&str>| {
            let choisies = choisies.iter().copied().collect();
            annoter(&organigramme(consigne), &choisies, &ordre, ("Autre", "détail".to_owned()), |p| {
                assert_eq!(p, BREST);
                nom.map(str::to_owned)
            })
        };
        let groupe = [10, 11, 12];
        let securise = |detail: &str| ("Sécuriser", detail.to_owned());
        let brest = Some("Brest");
        assert_eq!(dit(CONSIGNE_SECURISER, &groupe, OrdreEnCours::Tenir, brest), securise("Brest · sur place"));
        let divers = securise("Brest · chaque groupe à sa cible");
        assert_eq!(dit(CONSIGNE_SECURISER, &groupe, OrdreEnCours::Divers, brest), divers);
        assert_eq!(dit(CONSIGNE_SECURISER, &groupe, OrdreEnCours::Tenir, None), securise("sur place"));
        // Un autre ordre, ou une part du groupe seulement : rien n'est changé.
        let autre = ("Autre", "détail".to_owned());
        assert_eq!(dit(CONSIGNE_REJOINDRE, &groupe, OrdreEnCours::Tenir, brest), autre);
        assert_eq!(dit(CONSIGNE_SECURISER, &groupe[..2], OrdreEnCours::Tenir, brest), autre);
    }
}
