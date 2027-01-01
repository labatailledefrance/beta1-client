//! La fenêtre du contenu et les groupements tactiques comme un joueur s'en sert : la première se déplace, se redimensionne
//! et se ferme ; les seconds se forment, se choisissent et se dissolvent, et leur nom se tape sans rien commander.

use beta1_common::protocol::{CibleVerrou, GroupementVue, Plages, PositionVue, Regroupement, Sorte};

use super::*;
use crate::interface::barre::{BoutonMenu, MenuBarre};
use crate::interface::echelons::BoutonPar;
use crate::interface::fenetre::{BarreTitre, CoinFenetre, FermerFenetre, PanneauFenetre};
use crate::interface::groupements::{BoutonGroupement, But, ChampNom};
use crate::interface::organigramme::BoutonArbre;
use crate::interface::verrou::BoutonVerrou;
use crate::organigramme::arbre::Rangement;
use crate::positions::IconesCarte;

/// Le cadre du seul bloc `C` à l'écran.
fn cadre<C: Component>(b: &mut Banc) -> Option<Rect> {
    vus::<With<C>>(b).pop().map(|x| x.1)
}

#[test]
fn la_fenetre_se_deplace_se_redimensionne_et_se_ferme() {
    dans_un_fil(|| {
        let quand = "fenêtre";
        let mut b = partie();
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], quand);
        cliquer(&mut b, "Contenu", quand);
        let avant = cadre::<PanneauFenetre>(&mut b).unwrap();
        let barre = cadre::<BarreTitre>(&mut b).unwrap();
        // À gauche de la barre, loin de son bouton.
        let prise = Vec2::new(barre.min.x + 20.0, barre.center().y);
        let ecart = Vec2::new(90.0, 40.0);
        b.glisser(MouseButton::Left, [prise, prise + ecart], quand);
        b.images(3, quand);
        let apres = cadre::<PanneauFenetre>(&mut b).unwrap();
        assert!((apres.min - avant.min - ecart).length() < 3.0, "{avant:?} puis {apres:?}");
        assert!((apres.size() - avant.size()).length() < 3.0);

        let coin = cadre::<CoinFenetre>(&mut b).unwrap().center();
        b.glisser(MouseButton::Left, [coin, coin + Vec2::new(60.0, -50.0)], quand);
        b.images(3, quand);
        let large = cadre::<PanneauFenetre>(&mut b).unwrap();
        assert!((large.size() - apres.size() - Vec2::new(60.0, -50.0)).length() < 3.0, "{apres:?} puis {large:?}");
        assert!((large.min - apres.min).length() < 3.0);
        // Tirée hors de l'écran, elle y reste.
        let barre = cadre::<BarreTitre>(&mut b).unwrap();
        let prise = Vec2::new(barre.min.x + 20.0, barre.center().y);
        b.glisser(MouseButton::Left, [prise, Vec2::new(3.0, 3.0)], quand);
        b.images(3, quand);
        let bord = cadre::<PanneauFenetre>(&mut b).unwrap();
        assert!(bord.min.x >= 0.0 && bord.min.y >= BANDEAU, "{bord:?}");
        assert_eq!(b.monde().resource::<SelectionRes>().selection.numeros(), [1, 2, 3], "la tirer ne choisit rien");

        b.presser(|_: &FermerFenetre| true, quand);
        assert_eq!(cadre::<PanneauFenetre>(&mut b), None);
    });
}

fn recevoir(b: &mut Banc, groupements: Vec<GroupementVue>, quand: &str) {
    b.envoyer(&ServerMessage::Groupements { groupements });
    b.images(20, quand);
}

fn groupement(nom: &str, unites: &[u32]) -> GroupementVue {
    GroupementVue { numero: 7, nom: nom.into(), unites: Plages::depuis(unites.iter().copied()) }
}

#[test]
fn un_groupement_se_forme_se_choisit_et_se_dissout() {
    dans_un_fil(|| {
        let quand = "groupement";
        let mut b = partie();
        situer(&mut b, Affichage::Commandement, &[1, 2, 20], quand);
        b.ordres();
        b.presser(|x: &BoutonGroupement| *x == BoutonGroupement::Nommer(But::Former), quand);
        assert!(cadre::<ChampNom>(&mut b).is_some());
        // La touche Tenir, comme une lettre : aucun ordre.
        let tenir = b.monde().resource::<Touches>().de(Action::Tenir)[0].unwrap();
        b.tenir((tenir, Key::Character("A".into())), quand, |_| {});
        b.taper("rmada", quand);
        assert!(donnes(&b).is_empty());
        b.tenir((KeyCode::Enter, Key::Enter), quand, |_| {});
        b.images(3, quand);
        let rejoindre = Consigne::Grouper(Regroupement::Rejoindre { nom: "Armada".into() });
        assert_eq!(donnes(&b), [(vec![1, 2, 20], rejoindre)]);
        assert_eq!(cadre::<ChampNom>(&mut b), None, "le champ se ferme");

        // Le serveur l'a formé : il se prend comme un régiment.
        recevoir(&mut b, vec![groupement("Armada", &[1, 2, 20])], quand);
        let cible = CibleVerrou::Groupement(7);
        b.presser(|x: &BoutonVerrou| *x == BoutonVerrou::Prendre(cible), quand);
        let pris = |m: &ClientMessage| matches!(m, ClientMessage::Verrouiller { cible: c, .. } if *c == cible);
        assert!(b.ordres().iter().any(pris));

        // Au menu, un clic le choisit tout entier ; il faut deux clics pour le dissoudre.
        situer(&mut b, Affichage::Commandement, &[], quand);
        b.presser(|x: &BoutonMenu| x.0 == MenuBarre::Organigramme, quand);
        b.presser(|x: &BoutonArbre| *x == BoutonArbre::Ranger(Rangement::ParGroupement), quand);
        b.images(20, quand);
        b.presser(|x: &BoutonGroupement| *x == BoutonGroupement::Choisir(7), quand);
        b.images(20, quand);
        assert_eq!(b.monde().resource::<SelectionRes>().selection.numeros(), [1, 2, 20]);
        b.ordres();
        let dissoudre = |x: &BoutonGroupement| *x == BoutonGroupement::Dissoudre(7);
        b.presser(dissoudre, quand);
        assert!(donnes(&b).is_empty(), "un premier clic demande");
        b.images(20, quand);
        b.presser(dissoudre, quand);
        let voulu = Consigne::Grouper(Regroupement::Dissoudre { groupement: 7 });
        assert_eq!(donnes(&b), [(vec![], voulu)]);
        recevoir(&mut b, vec![], quand);
        assert!(vus::<With<BoutonGroupement>>(&mut b).iter().all(|x| x.0 != "Dissoudre"));
    });
}

/// Sur la carte, l'interrupteur réunit les icônes par groupement au lieu de l'organigramme.
#[test]
fn la_carte_montre_les_groupements() {
    dans_un_fil(|| {
        let quand = "carte des groupements";
        let mut b = partie();
        // Au loin : ni elles ni leur place ne sont dans l'état proche.
        let places = [(101, [0.0, 0.0]), (102, [3000.0, 0.0]), (103, [0.0, 3000.0])];
        let mut positions = places.map(|(n, d)| PositionVue::new(n, 0, Sorte::Unite, BREST.offset(d))).to_vec();
        positions.sort_by_key(|p| (p.tile, p.numero));
        b.envoyer(&ServerMessage::Positions { tick: 1004, positions });
        recevoir(&mut b, vec![groupement("Armada", &[101, 102])], quand);
        b.regarder(BREST, 10.0, quand);
        situer(&mut b, Affichage::Commandement, &[], quand);
        let icones = |b: &Banc| {
            let mut v: Vec<_> =
                b.monde().resource::<IconesCarte>().amas.iter().map(|a| (a.numeros.clone(), a.nom.clone())).collect();
            v.sort();
            v
        };
        assert_eq!(icones(&b).len(), 3);
        b.presser(|x: &BoutonPar| x.0 == crate::positions::echelons::Par::Groupements, quand);
        b.images(4, quand);
        let vues = icones(&b);
        assert!(vues.len() == 2 && vues[0].0 == [101, 102] && vues[0].1.contains("Armada"), "{vues:?}");
        b.presser(|x: &BoutonPar| x.0 == crate::positions::echelons::Par::Organigramme, quand);
        b.images(4, quand);
        assert_eq!(icones(&b).len(), 3);
    });
}
