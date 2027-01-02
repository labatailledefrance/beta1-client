//! Le téléchargement d'un département, de l'onglet « Données » des options jusqu'au cache du disque (C-04, H-06).

use super::*;
use crate::app::essai::brest;
use crate::chargement::ChargementRes;
use crate::lancement::Mode;
use crate::prechargement::{Commande, Etat, Prechargement};

/// Où en est le téléchargement demandé en dernier.
fn etat(w: &World) -> Option<Etat> {
    w.resource::<Prechargement>().etat().map(|(_, e)| e.clone())
}

/// Attend sa fin ; rend la taille du département.
fn fini(b: &mut Banc, quand: &str) -> u64 {
    b.attendre(quand, |w| etat(w).is_some_and(|e| !e.en_cours()));
    b.images(3, quand);
    let Some(Etat::Fini(octets)) = etat(b.monde()) else { panic!("{quand} : {:?}", etat(b.monde())) };
    octets
}

/// Il y a ce texte à l'écran.
fn dit(b: &mut Banc, voulu: &str) {
    let textes: Vec<String> = vus::<With<Text>>(b).into_iter().map(|x| x.0).collect();
    assert!(textes.iter().any(|t| t.contains(voulu)), "« {voulu} » absent de {textes:?}");
}

#[test]
fn un_departement_se_telecharge_d_avance() {
    let Some(tiles) = brest::publication() else { return };
    dans_un_fil(move || {
        let donnees = brest::Donnees::servir(tiles);
        crate::reseau::tests::servir_depuis(&donnees.url);
        let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
        b.accueillir(brest::PUBLICATION, &catalogue());
        b.attendre("chargement", |w| w.resource::<ChargementRes>().0.ferme);
        b.regarder(BREST, 0.5, "au-dessus de Brest");
        b.touche(KeyCode::Escape, "options");
        b.images(2, "options");
        cliquer(&mut b, "Données", "options");
        dit(&mut b, "Vous regardez : Finistère");

        // Arrêté aussitôt demandé : rien n'est venu, et l'on peut recommencer.
        let demande =
            Commande::Telecharger { departement: "D029".into(), urls: vec![format!("{}/absent", donnees.url)] };
        b.app.world_mut().write_message_batch([demande, Commande::Arreter]);
        b.images(1, "arrêté");
        b.attendre("arrêté", |w| etat(w).is_some_and(|e| !e.en_cours()));
        assert_eq!(etat(b.monde()), Some(Etat::Arrete));
        b.images(3, "arrêté");
        dit(&mut b, "Finistère : arrêté.");

        cliquer(&mut b, "Télécharger", "options");
        let octets = fini(&mut b, "téléchargement");
        assert!(octets > 1_000_000, "{octets} octets");
        dit(&mut b, "Finistère : tout est là, ");
        assert_eq!(donnees.absents(), Vec::<String>::new(), "fichiers demandés que la publication n'a pas");

        // La deuxième fois, tout est au cache.
        let servies = donnees.paquets();
        cliquer(&mut b, "Télécharger", "options, encore");
        assert_eq!(fini(&mut b, "encore"), octets);
        assert_eq!(donnees.paquets(), servies, "des tiles redemandées au serveur");
    });
}
