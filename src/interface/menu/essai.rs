//! Le menu principal comme un joueur s'en sert, à la souris et au clavier : la liste des serveurs se tient, celui d'une
//! autre version se refuse, et Jouer ouvre la partie.

use super::*;
use crate::app::Mode;
use crate::app::essai::{Banc, dans_un_fil};
use crate::lancement::{Lancement, empreinte_locale};

/// Le menu, au retour d'une partie perdue.
fn retour_au_menu() -> Banc {
    let lancement = Lancement::Menu { ouverture: false, message: Some("Connexion perdue.".into()) };
    let mut b = Banc::new(Mode::Jeu, lancement, |_| {});
    b.passer_les_ecrans();
    b.dessiner(2, "accueil");
    b
}

/// Opacité du voile entre la scène et les boutons.
pub(crate) fn voile(m: &World) -> f32 {
    let mut q = m.try_query_filtered::<&BackgroundColor, With<RacineMenuPrincipal>>().expect("menu");
    q.single(m).expect("un seul menu").0.alpha()
}

fn menu(b: &Banc) -> &MenuPrincipal {
    b.monde().resource()
}

fn clic(b: &mut Banc, voulu: Clic) {
    b.presser(|c: &Clic| *c == voulu, &format!("{voulu:?}"));
}

fn frapper(b: &mut Banc, k: KeyCode, logique: Key) {
    b.tenir((k, logique), "menu", |_| {});
}

/// Ajoute un serveur à la liste, et valide à la souris ou au clavier.
fn ajouter(b: &mut Banc, k: usize, souris: bool) {
    clic(b, Clic::Ajouter);
    b.taper(&format!(" {k}"), "nom");
    if souris {
        clic(b, Clic::Champ(Champ::Adresse));
    } else {
        frapper(b, KeyCode::Tab, Key::Tab);
    }
    b.taper(&format!("club-{k}.exemple.fr"), "adresse");
    if souris {
        clic(b, Clic::SaisieOk);
    } else {
        frapper(b, KeyCode::Enter, Key::Enter);
    }
    let attendu = Serveur { nom: format!("{NOM_PAR_DEFAUT} {k}"), adresse: format!("club-{k}.exemple.fr") };
    assert_eq!((menu(b).liste.len(), menu(b).liste.last()), (k + 1, Some(&attendu)));
}

/// Les réponses des serveurs : un en ligne, un plein, un d'une autre version, un éteint.
fn repondre(b: &mut Banc) {
    let etat = |joueurs, empreinte: &str| {
        let (empreinte, serveur) = (empreinte.to_owned(), "9.9.9".to_owned());
        Etat { format: 1, empreinte, serveur, scenario: "officiel".into(), joueurs, joueurs_max: Some(8) }
    };
    let ici = empreinte_locale();
    let reponses = [
        (0, Ok((etat(3, &ici), 20))),
        (1, Ok((etat(8, &ici), 150))),
        (3, Ok((etat(1, "00"), 45))),
        (4, Err("injoignable".to_owned())),
    ];
    for (k, r) in reponses {
        let adresse = menu(b).liste[k].adresse.clone();
        b.monde().resource::<Sondes>().sortie.send((adresse, r)).unwrap();
    }
    b.dessiner(2, "état des serveurs");
}

#[test]
fn la_liste_des_serveurs_se_tient() {
    dans_un_fil(|| {
        let mut b = retour_au_menu();
        clic(&mut b, Clic::Accueil(1));
        assert_eq!((menu(&b).ecran, &menu(&b).message), (Ecran::Serveurs, &None));
        b.dessiner(2, "aucun serveur");
        for k in 0..=RANGEES {
            ajouter(&mut b, k, k > 0);
        }

        // Une adresse que le jeu ne joindrait pas : dite, et rien n'est ajouté.
        clic(&mut b, Clic::Ajouter);
        clic(&mut b, Clic::Champ(Champ::Adresse));
        b.taper("http://a.fr", "adresse refusée");
        clic(&mut b, Clic::SaisieOk);
        assert!(menu(&b).saisie.as_ref().is_some_and(|s| s.erreur.is_some()));
        b.dessiner(2, "adresse refusée");
        frapper(&mut b, KeyCode::Backspace, Key::Backspace);
        assert!(menu(&b).saisie.as_ref().is_some_and(|s| s.erreur.is_none() && s.adresse == "http://a.f"));
        clic(&mut b, Clic::SaisieAnnuler);
        assert!(menu(&b).saisie.is_none() && menu(&b).liste.len() == RANGEES + 1);

        clic(&mut b, Clic::Rangee(2));
        clic(&mut b, Clic::Modifier);
        clic(&mut b, Clic::Champ(Champ::Adresse));
        b.taper(":8443", "port");
        clic(&mut b, Clic::SaisieOk);
        assert_eq!(menu(&b).liste[2].adresse, "club-2.exemple.fr:8443");

        // Aucun serveur ne se joint dans les essais : tous sont dits éteints, puis répondent.
        clic(&mut b, Clic::Rafraichir);
        b.attendre("sondes", |m| m.resource::<MenuPrincipal>().etats.values().all(|e| matches!(e, Sonde::Erreur(_))));
        assert_eq!(menu(&b).etats.len(), RANGEES + 1);
        repondre(&mut b);
        // Un clic choisit, deux de suite rejoignent.
        clic(&mut b, Clic::Rangee(3));
        assert_eq!((menu(&b).choisi, &menu(&b).message), (Some(3), &None));
        clic(&mut b, Clic::Rangee(3));
        assert!(menu(&b).message.as_ref().is_some_and(|m| m.contains("Version différente")), "{:?}", menu(&b).message);
        b.dessiner(2, "serveur d'une autre version");
        clic(&mut b, Clic::Rangee(0));
        clic(&mut b, Clic::Rejoindre);

        // La sixième rangée est sous les cinq autres : la molette et les flèches y mènent.
        b.molette(-1.0, "molette");
        assert_eq!(menu(&b).defile, 1);
        frapper(&mut b, KeyCode::ArrowUp, Key::ArrowUp);
        assert_eq!((menu(&b).choisi, menu(&b).defile), (Some(0), 0));
        for _ in 0..=RANGEES {
            frapper(&mut b, KeyCode::ArrowDown, Key::ArrowDown);
        }
        assert_eq!((menu(&b).choisi, menu(&b).defile), (Some(RANGEES), 1));

        clic(&mut b, Clic::Supprimer);
        b.dessiner(2, "confirmation");
        clic(&mut b, Clic::SupprimerAnnuler);
        assert!(!menu(&b).supprimer);
        frapper(&mut b, KeyCode::Delete, Key::Delete);
        frapper(&mut b, KeyCode::Enter, Key::Enter);
        assert_eq!((menu(&b).liste.len(), menu(&b).choisi, menu(&b).defile), (RANGEES, None, 0));
        clic(&mut b, Clic::Rangee(4));
        clic(&mut b, Clic::Supprimer);
        clic(&mut b, Clic::SupprimerOk);
        assert_eq!(menu(&b).liste.len(), RANGEES - 1);

        // La même liste, pour le contenu de l'éditeur : le serveur officiel en tête.
        clic(&mut b, Clic::Retour);
        clic(&mut b, Clic::Accueil(2));
        assert_eq!(menu(&b).rangees(OFFICIEL).len(), RANGEES);
        b.dessiner(2, "contenu de l'éditeur");
        clic(&mut b, Clic::Rangee(0));
        clic(&mut b, Clic::Rejoindre);
        clic(&mut b, Clic::Gerer);
        assert_eq!((menu(&b).ecran, menu(&b).but), (Ecran::Serveurs, But::Jouer));
        clic(&mut b, Clic::Direct);
        b.dessiner(2, "connexion directe");
        frapper(&mut b, KeyCode::Escape, Key::Escape);
        frapper(&mut b, KeyCode::Escape, Key::Escape);
        assert_eq!(menu(&b).ecran, Ecran::Accueil);
    });
}

#[test]
fn l_accueil_au_clavier_puis_jouer() {
    dans_un_fil(|| {
        let mut b = retour_au_menu();
        assert_eq!(menu(&b).message.as_deref(), Some("Connexion perdue."));
        frapper(&mut b, KeyCode::ArrowUp, Key::ArrowUp);
        assert_eq!(ACCUEIL[menu(&b).choix].0, Accueil::Quitter);
        for _ in 0..4 {
            frapper(&mut b, KeyCode::ArrowDown, Key::ArrowDown);
        }
        assert_eq!(ACCUEIL[menu(&b).choix].0, Accueil::Options);
        let ouvertes = |b: &Banc| b.monde().resource::<options::Menu>().ouvert;
        frapper(&mut b, KeyCode::Enter, Key::Enter);
        assert!(ouvertes(&b), "Entrée ouvre les options");
        b.dessiner(2, "options au menu");
        frapper(&mut b, KeyCode::Escape, Key::Escape);
        assert!(!ouvertes(&b), "Échap les ferme");
        clic(&mut b, Clic::Accueil(4));
        assert!(ouvertes(&b), "les crédits sont dans le même panneau");
        frapper(&mut b, KeyCode::Escape, Key::Escape);

        clic(&mut b, Clic::Accueil(0));
        assert!(!b.monde().resource::<ServeurRes>().au_menu(), "Jouer ouvre la partie");
        let monde = b.app.world_mut();
        let mut racine = monde.query_filtered::<&Node, With<RacineMenuPrincipal>>();
        assert_eq!(racine.single(monde).unwrap().display, Display::None);
        b.dessiner(2, "partie qui s'ouvre");
    });
}
