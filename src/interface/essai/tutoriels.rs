//! L'écran des tutoriels comme un joueur s'en sert : il l'ouvre, lit chaque page, le ferme ; le jeu n'en voit rien.

use beta1_common::affichage::tutoriels::Tutoriel;

use super::*;
use crate::interface::tutoriels::films::Films;
use crate::interface::tutoriels::lecture::Lecture;
use crate::interface::tutoriels::scene::{Anime, Scene};
use crate::interface::tutoriels::{BoutonTutoriels, Clic, Liste, Racine};
use crate::state::StateRes;
use crate::tutoriels::du_menu;

fn lecture(b: &Banc) -> Lecture {
    b.monde().resource::<Lecture>().clone()
}

/// Combien de nœuds de cette sorte.
fn combien<C: Component>(b: &mut Banc) -> usize {
    b.app.world_mut().query::<&C>().iter(b.app.world()).count()
}

/// Ceux que montre le serveur, dans l'ordre du menu.
fn du_serveur(b: &Banc) -> Vec<Tutoriel> {
    let s = &b.monde().resource::<StateRes>().0;
    du_menu(s.affichage.as_ref().unwrap().tutoriels()).into_iter().cloned().collect()
}

/// Va jusqu'à la dernière page, et rend combien il y en a ; chacune a sa scène.
fn tout_lire(b: &mut Banc, quand: &str, debords: &mut Debords) -> usize {
    b.touche(KeyCode::F11, quand);
    b.images(4, quand);
    let tutoriels = du_serveur(b);
    let etapes: Vec<usize> = tutoriels.iter().map(|t| t.etapes.len()).collect();
    let mut pages = 0;
    loop {
        let l = lecture(b);
        let quand = format!("{quand}, {} {}", tutoriels[l.tutoriel].id, l.etape + 1);
        assert!(l.ouvert && combien::<Scene>(b) == 1, "{quand} : pas de scène");
        assert!(combien::<Anime>(b) > 1, "{quand} : scène vide");
        b.images(3, &quand);
        relever(b, &quand, debords);
        pages += 1;
        if l.apres(&etapes).is_none() {
            break;
        }
        b.touche(KeyCode::ArrowRight, &quand);
        b.images(3, &quand);
        assert_ne!(lecture(b), l, "{quand} : la flèche ne tourne pas la page");
    }
    b.dessiner(2, quand);
    b.touche(KeyCode::Escape, quand);
    b.images(2, quand);
    assert_eq!(pages, etapes.iter().sum::<usize>());
    pages
}

#[test]
fn chaque_page_se_lit_dans_toutes_les_fenetres() {
    dans_un_fil(|| {
        let mut b = partie();
        let mut debords = Debords::new();
        for taille in [[1280.0, 720.0], [1920.0, 1080.0], [3440.0, 1440.0]].map(Vec2::from) {
            b.redimensionner(taille, "fenêtre");
            b.app.insert_resource(Lecture::default());
            assert_eq!(tout_lire(&mut b, &format!("{taille}"), &mut debords), 8);
        }
        assert!(debords.is_empty(), "hors de l'écran : {debords:#?}");
    });
}

/// Ceux du vrai serveur.
#[test]
fn les_tutoriels_officiels_se_lisent() {
    dans_un_fil(|| {
        let Some(mut b) = vraie_partie("officiel") else { return };
        let mut debords = Debords::new();
        let pages = tout_lire(&mut b, "officiels", &mut debords);
        assert!(pages >= 50, "{pages} pages");
        assert!(debords.is_empty(), "hors de l'écran : {debords:#?}");
    });
}

/// Le film d'une page arrive : il se voit, et la scène avance avec lui.
#[test]
fn le_film_se_joue() {
    dans_un_fil(|| {
        let mut b = partie();
        let quand = "film";
        b.touche(KeyCode::F11, quand);
        b.images(4, quand);
        let vu = |b: &mut Banc, voulu: Anime| {
            let w = b.app.world_mut();
            w.query::<(&Anime, &InheritedVisibility)>().iter(w).any(|(a, v)| *a == voulu && v.get())
        };
        assert!(vu(&mut b, Anime::Annonce) && !vu(&mut b, Anime::Film), "il se charge");
        b.app.world_mut().resource_mut::<Films>().poser("essai", crate::tutoriels::film::tests::film());
        let debut = std::time::Instant::now();
        while !vu(&mut b, Anime::Film) {
            b.images(1, quand);
            assert!(debut.elapsed().as_secs() < 60, "le film ne vient pas");
        }
        assert!(!vu(&mut b, Anime::Annonce));
        b.dessiner(3, quand);
    });
}

#[test]
fn le_jeu_ne_voit_ni_le_clavier_ni_la_souris() {
    dans_un_fil(|| {
        let mut b = partie();
        let quand = "tutoriels";
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], quand);
        b.ordres();
        b.presser(|_: &BoutonTutoriels| true, quand);
        assert!(lecture(&b).ouvert && b.menu_ouvert());

        // Il couvre tout, sans transparence, par-dessus le reste.
        let w = b.app.world_mut();
        let mut racines = w.query_filtered::<(&ComputedNode, &BackgroundColor, &GlobalZIndex), With<Racine>>();
        let (n, fond, z) = racines.single(w).unwrap();
        assert_eq!((n.size(), fond.0.alpha()), (ECRAN, 1.0));
        assert!(z.0 > 100);

        for k in [KeyCode::F2, KeyCode::KeyT, KeyCode::KeyE, KeyCode::Enter, KeyCode::F7] {
            b.touche(k, quand);
        }
        for x in [0.02, 0.5, 0.98] {
            b.clic(MouseButton::Left, ECRAN * Vec2::new(x, 0.98), quand);
            b.clic(MouseButton::Right, ECRAN * Vec2::new(x, 0.5), quand);
        }
        b.images(3, quand);
        assert!(donnes(&b).is_empty(), "un ordre est parti");
        assert!(lecture(&b).ouvert);
        assert_eq!(*b.monde().resource::<Affichage>(), Affichage::Commandement);
        assert_eq!(b.monde().resource::<barre::MenuOuvert>().0, None);
        assert_eq!(b.monde().resource::<SelectionRes>().selection.0, BTreeSet::from([1, 2, 3]));

        // Échap le ferme, sans ouvrir les options ; le clavier revient au jeu.
        b.touche(KeyCode::Escape, quand);
        b.images(3, quand);
        assert!(!lecture(&b).ouvert && !b.menu_ouvert());
        assert_eq!((combien::<Racine>(&mut b), combien::<Scene>(&mut b)), (0, 0));
        b.touche(KeyCode::F2, quand);
        assert_eq!(*b.monde().resource::<Affichage>(), Affichage::Construction);
    });
}

#[test]
fn les_boutons_menent_a_leur_page() {
    dans_un_fil(|| {
        let mut b = partie();
        let quand = "tutoriels";
        b.touche(KeyCode::F11, quand);
        b.images(4, quand);
        let page = |b: &Banc| (lecture(b).tutoriel, lecture(b).etape);
        assert_eq!((page(&b), combien::<Liste>(&mut b)), ((0, 0), 1));
        let mut aller = |clic: Clic, voulue: (usize, usize)| {
            b.presser(|c: &Clic| *c == clic, &format!("{clic:?}"));
            assert_eq!(page(&b), voulue, "{clic:?}");
        };
        aller(Clic::Precedent, (0, 0));
        aller(Clic::Suivant, (0, 1));
        aller(Clic::Suivant, (1, 0));
        aller(Clic::Etape(3), (1, 3));
        aller(Clic::Precedent, (1, 2));
        aller(Clic::Tutoriel(0), (0, 0));

        // En pause, la scène s'arrête.
        b.presser(|c: &Clic| *c == Clic::Pause, quand);
        assert!(lecture(&b).pause);
        b.presser(|c: &Clic| *c == Clic::Fermer, quand);
        assert!(!lecture(&b).ouvert && !b.menu_ouvert());
        // Rouvert par sa touche, puis fermé par elle.
        b.touche(KeyCode::F11, quand);
        b.images(2, quand);
        assert!(lecture(&b).ouvert && page(&b) == (0, 0));
        b.touche(KeyCode::F11, quand);
        b.images(2, quand);
        assert!(!lecture(&b).ouvert);
    });
}
