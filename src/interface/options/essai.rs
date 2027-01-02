//! Les options comme un joueur s'en sert : chaque réglage se change et le jeu se dessine avec, « Par défaut » les rend
//! tous, et les touches s'échangent.

use super::elements::Piste;
use super::*;
use crate::app::essai::{Banc, catalogue, dans_un_fil};
use crate::calques::Calques;
use crate::interface::gabarit::couche;
use crate::lancement::{Lancement, Mode};
use crate::options::elements::{ECHELLE, Masquage};

fn menu(b: &Banc) -> &Menu {
    b.monde().resource()
}

fn onglet(b: &mut Banc, voulu: Onglet, quand: &str) {
    b.presser(|c: &Clic| matches!(c, Clic::Onglet(o) if *o == voulu), quand);
}

/// Un cran de plus ou de moins sur une ligne.
fn changer(b: &mut Banc, l: Ligne, plus: bool, quand: &str) {
    let si = |c: &Clic| match c {
        Clic::Plus(x) => plus && *x == l,
        Clic::Moins(x) => !plus && *x == l,
        _ => false,
    };
    b.presser(si, quand);
}

/// Tous les réglages à curseur.
fn reglages(b: &Banc) -> (Graphismes, Volumes, Elements, Accessibilite) {
    (*b.monde().resource(), *b.monde().resource(), elements(b).clone(), *b.monde().resource())
}

fn elements(b: &Banc) -> &Elements {
    b.monde().resource()
}

/// Les touches de chaque action.
fn touches(b: &Banc) -> Vec<[Option<KeyCode>; PAR_ACTION]> {
    let t = b.monde().resource::<Touches>();
    Action::TOUTES.iter().map(|&a| t.de(a)).collect()
}

/// Les options ouvertes en partie, par le bouton du bandeau.
fn en_partie() -> Banc {
    let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
    b.ouvrir(&catalogue());
    b.presser(|_: &BoutonOptions| true, "bandeau");
    assert!(menu(&b).ouvert);
    b
}

#[test]
fn chaque_reglage_se_change_et_se_rend() {
    dans_un_fil(|| {
        let mut b = en_partie();
        let onglets = [
            (Onglet::Graphismes, "graphismes", Reglage::TOUS.map(Ligne::Graphisme).to_vec()),
            (Onglet::Effets, "effets", Effet::TOUS.map(Ligne::Effet).to_vec()),
            (Onglet::Son, "son", Curseur::TOUS.map(Ligne::Son).to_vec()),
            (Onglet::Interface, "interface", Element::TOUS.map(Ligne::Element).to_vec()),
            (Onglet::Accessibilite, "accessibilité", ReglageAcces::TOUS.map(Ligne::Acces).to_vec()),
        ];
        for (voulu, quand, lignes) in onglets {
            onglet(&mut b, voulu, quand);
            let defaut = reglages(&b);
            for (k, l) in lignes.into_iter().enumerate() {
                let avant = reglages(&b);
                changer(&mut b, l, false, quand);
                let moins = reglages(&b);
                changer(&mut b, l, true, quand);
                let plus = reglages(&b);
                assert!(moins != avant || plus != moins, "{quand}, ligne {k} : rien ne change");
                // La ligne reste changée : le jeu se dessine ensuite sans rien de ce qu'il a par défaut.
                if plus == avant {
                    changer(&mut b, l, false, quand);
                }
            }
            b.dessiner(3, quand);
            b.presser(|c: &Clic| matches!(c, Clic::ParDefaut), quand);
            assert_eq!(reglages(&b), defaut, "{quand}, par défaut");
        }
        b.dessiner(2, "par défaut");
    });
}

/// Chaque case cache son élément, le curseur se tire d'un bout à l'autre, et « Rétablir » rend tout.
#[test]
fn les_elements_se_cachent_se_tirent_et_se_retablissent() {
    dans_un_fil(|| {
        let mut b = en_partie();
        let quand = "interface";
        onglet(&mut b, Onglet::Interface, quand);
        let coches = |b: &Banc| {
            let calques = *b.monde().resource::<Calques>();
            let coche = |e: &Element| couche(*e).map_or(elements(b).coche(*e), |c| calques.allumee(c));
            Element::TOUS.into_iter().filter(coche).collect::<Vec<_>>()
        };
        assert_eq!(coches(&b), Element::TOUS, "tout est montré par défaut");
        let sans_case = |e: &Element| e.masquage() == Masquage::Jamais;
        for e in Element::TOUS.into_iter().filter(|e| !sans_case(e)) {
            b.presser(|c: &Clic| matches!(c, Clic::Montrer(x) if *x == e), quand);
        }
        assert_eq!(coches(&b), Element::TOUS.into_iter().filter(sans_case).collect::<Vec<_>>());
        b.dessiner(2, "tout est caché derrière le menu");

        let e = Element::Selection;
        for (cote, voulue) in [(-1.0, ECHELLE.0), (1.0, ECHELLE.1)] {
            let w = b.app.world_mut();
            let mut pistes = w.query::<(&Piste, &UiGlobalTransform, &ComputedNode)>();
            let (_, t, n) = pistes.iter(w).find(|(p, ..)| p.0 == e).unwrap();
            // Lâchée hors de la piste, la poignée est au bout.
            let (milieu, bout) = (t.translation, Vec2::new(cote * n.size().x, 0.0));
            b.glisser(MouseButton::Left, [milieu, milieu + bout], quand);
            assert_eq!(elements(&b).echelle(e), voulue);
        }
        b.presser(|c: &Clic| matches!(c, Clic::ParDefaut), quand);
        assert_eq!(*elements(&b), Elements::default());
        assert_eq!(coches(&b), Element::TOUS, "les calques aussi");
        assert!(menu(&b).ouvert);
    });
}

#[test]
fn les_touches_s_echangent() {
    dans_un_fil(|| {
        let mut b = en_partie();
        let defaut = touches(&b);
        onglet(&mut b, Onglet::Touches, "touches");
        b.dessiner(2, "touches");
        let (a, autre) = (Action::TOUTES[0], Action::TOUTES[1]);
        let case = |b: &mut Banc| b.presser(|c: &Clic| matches!(c, Clic::Case(x, 0) if *x == a), "case");
        let prise = defaut[1][0].unwrap();

        case(&mut b);
        assert!(menu(&b).capture.is_some());
        b.dessiner(2, "touche attendue");
        b.touche(KeyCode::Enter, "touche réservée");
        assert!(menu(&b).capture.is_some() && menu(&b).message.contains("réservée"), "{}", menu(&b).message);
        b.touche(prise, "touche d'une autre action");
        assert!(menu(&b).capture.is_none() && menu(&b).message.contains("ne l'a plus"), "{}", menu(&b).message);
        let t = b.monde().resource::<Touches>();
        assert!(t.de(a)[0] == Some(prise) && !t.de(autre).contains(&Some(prise)));

        case(&mut b);
        b.touche(KeyCode::Backspace, "case vidée");
        assert_eq!(b.monde().resource::<Touches>().de(a)[0], None);
        case(&mut b);
        b.touche(KeyCode::Escape, "annuler");
        assert!(menu(&b).capture.is_none() && menu(&b).ouvert, "Échap n'annule que la touche attendue");
        b.presser(|c: &Clic| matches!(c, Clic::ParDefaut), "touches par défaut");
        assert_eq!(touches(&b), defaut);

        onglet(&mut b, Onglet::Donnees, "données");
        b.dessiner(2, "données");
        b.presser(|c: &Clic| matches!(c, Clic::QuitterVersMenu), "quitter vers le menu");
        b.presser(|c: &Clic| matches!(c, Clic::Fermer), "fermer");
        assert!(!menu(&b).ouvert);
    });
}

#[test]
fn les_credits_se_tournent() {
    dans_un_fil(|| {
        let mut b = Banc::new(Mode::Jeu, Lancement::Menu { ouverture: false, message: None }, |_| {});
        b.passer_les_ecrans();
        let oeuvre =
            |k| format!("| [Œuvre {k}](https://exemple.fr/{k}) | Auteur | [CC-BY-4.0](https://exemple.fr) |\n");
        let oeuvres = credits::lire(&(0..2 * PAR_PAGE + 1).map(oeuvre).collect::<String>());
        b.app.insert_resource(Credits { demande: true, oeuvres: Some(oeuvres), echec: false });
        b.app.insert_resource(Menu { ouvert: true, onglet: Onglet::Credits, ..default() });
        b.images(3, "crédits");
        b.dessiner(2, "crédits");
        let page = |b: &mut Banc, suivante: bool| {
            b.presser(|c: &Clic| matches!(c, Clic::Page(s) if *s == suivante), "page");
            menu(b).page
        };
        let vues: Vec<usize> = (0..4).map(|_| page(&mut b, true)).collect();
        assert_eq!(vues, [1, 2, 2, 2], "la dernière page est la dernière");
        assert_eq!(page(&mut b, false), 1);

        b.app.insert_resource(Menu { ouvert: true, ..default() });
        b.images(3, "options au menu");
        b.presser(|c: &Clic| matches!(c, Clic::ViderCache), "vider le cache");
        assert!(menu(&b).message.starts_with("Cache vidé"), "{}", menu(&b).message);
    });
}
