//! L'onglet « Interface utilisateur » vu de l'écran de jeu : chaque bloc dit son élément, prend son échelle sans sortir de
//! l'écran ni couvrir son voisin, et se cache sans que le joueur s'enferme.

use beta1_common::protocol::{Demande, EtatVote, VoteVue};

use super::repos::qui;
use super::*;
use crate::app::CadreSelection;
use crate::donnees::DonneesRes;
use crate::interface::barre::{BoutonMenu, MenuBarre};
use crate::interface::menu::AuMenu;
use crate::options::elements::{Elements, Masquage};
use crate::state::StateRes;

/// Blocs qui se partagent l'écran : aucun n'en couvre un autre. La minicarte n'en est pas : elle passe sous les ordres
/// quand la place leur manque.
const VOISINS: [Element; 7] = [
    Element::Bandeau,
    Element::Barre,
    Element::Selection,
    Element::Ordres,
    Element::Construction,
    Element::Logistique,
    Element::Dissuasion,
];

/// Les blocs posés à l'écran sans dire leur élément. N'en ont pas exprès : le menu, les options et les écrans qui couvrent
/// tout ([`AuMenu`]), et le cadre que trace la souris.
pub(super) fn sans_element(b: &mut Banc) -> Vec<String> {
    type Oublies = (With<Node>, Without<ChildOf>, Without<Element>, Without<AuMenu>, Without<CadreSelection>);
    let w = b.app.world_mut();
    let mut oublies = w.query_filtered::<Entity, Oublies>();
    let oublies: Vec<Entity> = oublies.iter(w).collect();
    oublies.into_iter().map(|e| qui(w, e)).collect()
}

/// Le joueur règle ses éléments, et l'écran s'y fait.
fn regler(b: &mut Banc, quand: &str, changer: impl FnOnce(&mut Elements)) {
    let mut r = b.monde().resource::<Elements>().clone();
    changer(&mut r);
    b.app.insert_resource(r);
    b.images(5, quand);
}

/// Décoche chaque élément qui a une case dans l'onglet et que `si` retient.
fn cacher_si(b: &mut Banc, quand: &str, si: impl Fn(Element) -> bool) {
    regler(b, quand, |r| Element::TOUS.into_iter().filter(|e| si(*e)).for_each(|e| r.cocher(e, false)));
}

/// Ce que chaque élément montre à l'écran (pixels).
fn cadres(b: &mut Banc) -> Vec<(Element, Rect)> {
    type Bloc = (&'static Element, &'static UiGlobalTransform, &'static ComputedNode, &'static InheritedVisibility);
    let w = b.app.world_mut();
    let mut blocs = w.query_filtered::<Bloc, Without<ChildOf>>();
    let vus = blocs.iter(w).filter(|(_, _, n, v)| v.get() && !n.is_empty());
    vus.map(|(e, t, n, _)| (*e, Rect::from_center_size(t.translation, n.size()))).collect()
}

/// Le premier bloc de cet élément, s'il se voit.
fn cadre(b: &mut Banc, e: Element) -> Option<Rect> {
    cadres(b).into_iter().find(|x| x.0 == e).map(|x| x.1)
}

/// Relève les voisins dont l'un couvre l'autre.
fn chevauchements(b: &mut Banc, quand: &str, debords: &mut Debords) {
    let blocs: Vec<(Element, Rect)> = cadres(b).into_iter().filter(|x| VOISINS.contains(&x.0)).collect();
    for (k, (e, r)) in blocs.iter().enumerate() {
        for (autre, a) in &blocs[k + 1..] {
            let commun = r.intersect(*a);
            if commun.width() > BORD && commun.height() > BORD {
                let quoi = format!("{e:?} de {} à {}, et {autre:?} de {} à {}", r.min, r.max, a.min, a.max);
                debords.entry(quoi).or_insert_with(|| quand.to_owned());
            }
        }
    }
}

#[test]
fn un_element_prend_son_echelle_tout_de_suite() {
    dans_un_fil(|| {
        let mut b = partie();
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], "un groupe");
        for (p, k) in [(50, 0.5), (150, 1.5), (100, 1.0)] {
            let quand = format!("{p} %");
            regler(&mut b, &quand, |r| {
                for e in [Element::Selection, Element::Ordres, Element::Barre] {
                    r.regler(e, p);
                }
            });
            let (selection, barre) = (cadre(&mut b, Element::Selection), cadre(&mut b, Element::Barre));
            let (selection, barre) = (selection.unwrap(), barre.unwrap());
            assert!((selection.width() - 600.0 * k).abs() <= 1.5, "{quand} : {selection:?}");
            assert!((barre.height() - BARRE * k).abs() <= 1.5, "{quand} : {barre:?}");
            // Un bouton se clique là où il se voit.
            b.ordres();
            b.presser::<BoutonOrdre>(|x| x.0 == Ordre::Tenir, &quand);
            let partis = donnes(&b);
            assert!(matches!(&partis[..], [(_, Consigne::Tenir)]), "{quand} : {partis:?}");
        }
    });
}

#[test]
fn a_toute_echelle_rien_ne_deborde_ni_ne_couvre_son_voisin() {
    dans_un_fil(|| {
        let mut b = partie();
        let mut debords = Debords::new();
        let un_sur_deux = |e: Element| if (e as usize).is_multiple_of(2) { 200 } else { 50 };
        let echelles: [(&str, &dyn Fn(Element) -> i32); 3] =
            [("50 %", &|_| 50), ("200 %", &|_| 200), ("un sur deux", &un_sur_deux)];
        for taille in [[1280.0, 720.0], [1920.0, 1080.0], [3440.0, 1440.0]].map(Vec2::from) {
            b.redimensionner(taille, "fenêtre");
            for (echelle, de) in echelles {
                regler(&mut b, echelle, |r| Element::TOUS.into_iter().for_each(|e| r.regler(e, de(e))));
                for affichage in AFFICHAGES {
                    for (nom, choix) in CHOIX {
                        let ou = format!("{taille}, {echelle}, {affichage:?}, {nom}");
                        situer(&mut b, affichage, choix, &ou);
                        b.images(4, &ou);
                        relever(&mut b, &ou, &mut debords);
                        chevauchements(&mut b, &ou, &mut debords);
                    }
                }
                tout_ouvrir(&mut b, &format!("{taille}, {echelle}"), &mut debords);
            }
        }
        assert!(debords.is_empty(), "hors de l'écran, ou l'un sur l'autre : {debords:#?}");
    });
}

#[test]
fn un_element_cache_rend_sa_place_et_ses_clics() {
    dans_un_fil(|| {
        let mut b = partie();
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], "un groupe");
        let (selection, ordres) = (cadre(&mut b, Element::Selection).unwrap(), cadre(&mut b, Element::Ordres).unwrap());
        let sur_un_panneau = |b: &mut Banc, quand: &str| {
            b.pointer(selection.center(), quand);
            b.monde().resource::<SourisSurInterface>().0
        };
        assert!(sur_un_panneau(&mut b, "sur la sélection"));

        cacher_si(&mut b, "sans sélection", |e| e == Element::Selection);
        assert_eq!(cadre(&mut b, Element::Selection), None);
        let seuls = cadre(&mut b, Element::Ordres).unwrap();
        assert!(seuls.min.x < 100.0, "les ordres prennent sa place : {seuls:?} au lieu de {ordres:?}");
        cacher_si(&mut b, "sans ordres", |e| e == Element::Ordres);
        assert_eq!(cadre(&mut b, Element::Ordres), None);
        assert!(!sur_un_panneau(&mut b, "là où était la sélection"), "les clics vont au monde");

        regler(&mut b, "tout revient", |r| *r = Elements::default());
        let revenus = [Element::Selection, Element::Ordres].map(|e| cadre(&mut b, e).map(|r| r.min.x.round()));
        assert_eq!(revenus, [selection, ordres].map(|r| Some(r.min.x.round())));
        assert!(sur_un_panneau(&mut b, "de nouveau sur la sélection"));
    });
}

/// Un panneau dont le bouton est ôté s'ouvre à sa touche ; ouvert, son bouton est là pour le fermer.
#[test]
fn un_panneau_sans_bouton_s_ouvre_a_sa_touche() {
    dans_un_fil(|| {
        type Boutons = Or<(With<Onglet>, With<BoutonMenu>, With<alertes::BoutonJournal>)>;
        let mut b = partie();
        situer(&mut b, Affichage::Commandement, &[], "rien");
        cacher_si(&mut b, "sans boutons", |e| e.masquage() == Masquage::Bouton);
        let vu = |b: &mut Banc, nom: &str| vus::<Boutons>(b).iter().any(|x| x.0.contains(&nom.to_uppercase()));
        let presser = |b: &mut Banc, a: Action, quand: &str| {
            let k = b.monde().resource::<Touches>().de(a)[0].unwrap();
            b.touche(k, quand);
            b.images(3, quand);
        };
        let (_, commandement, _, revenir) = Affichage::TOUS[0];
        assert!(vu(&mut b, commandement), "on revient toujours au commandement");
        for (affichage, nom, _, action) in Affichage::TOUS.into_iter().skip(1) {
            assert!(!vu(&mut b, nom), "{nom} : son bouton est encore là");
            presser(&mut b, action, nom);
            let e = affichage.element().unwrap();
            assert!(vu(&mut b, nom) && cadre(&mut b, e).is_some(), "{nom} ne s'ouvre pas");
            presser(&mut b, revenir, commandement);
            assert!(!vu(&mut b, nom) && cadre(&mut b, e).is_none(), "{nom} ne se ferme pas");
        }
        for (menu, nom, _, action) in A_DROITE {
            let e = menu.map_or(Element::Journal, MenuBarre::element);
            assert!(!vu(&mut b, nom), "{nom} : son bouton est encore là");
            presser(&mut b, action, nom);
            assert!(vu(&mut b, nom) && cadre(&mut b, e).is_some(), "{nom} ne s'ouvre pas");
            presser(&mut b, action, nom);
            assert!(!vu(&mut b, nom) && cadre(&mut b, e).is_none(), "{nom} ne se ferme pas");
        }
    });
}

#[test]
fn tout_cacher_n_enferme_personne() {
    dans_un_fil(|| {
        let mut b = partie();
        let quand = "tout est caché";
        cacher_si(&mut b, quand, |_| true);
        // Échap ouvre le menu des options, et le referme.
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], quand);
        // Aucun serveur ne donne ses données à cet essai : le bandeau dirait l'erreur, coché ou non.
        b.app.world_mut().resource_mut::<DonneesRes>().0.erreur = None;
        b.images(3, quand);
        for e in [Element::Bandeau, Element::Barre, Element::Selection, Element::Ordres, Element::Discussion] {
            assert_eq!(cadre(&mut b, e), None, "{e:?}");
        }
        // Le champ de la discussion se voit tant qu'on y écrit.
        b.touche(KeyCode::Enter, quand);
        b.images(3, quand);
        assert!(cadre(&mut b, Element::Discussion).is_some(), "le joueur écrit sans voir ce qu'il écrit");
        b.touche(KeyCode::Escape, quand);
        b.images(3, quand);
        assert_eq!(cadre(&mut b, Element::Discussion), None);

        // Un vote se voit toujours.
        let vote = VoteVue {
            numero: 1,
            demande: Demande::FrappeNucleaire { avion: 20, cible: BREST },
            fin: 9000,
            pour: 0,
            contre: 0,
            votants: 3,
            etat: EtatVote::EnCours,
            voix: None,
        };
        b.envoyer(&ServerMessage::Votes { tick: 1002, votes: vec![vote] });
        b.images(5, "un vote");
        assert!(cadre(&mut b, Element::Votes).is_some(), "un vote engage toute la partie");

        // Plus de serveur : le bandeau le dit.
        b.app.world_mut().resource_mut::<StateRes>().0.close(crate::reseau::Rupture::Coupure);
        b.images(3, "sans connexion");
        assert!(cadre(&mut b, Element::Bandeau).is_some(), "la connexion est perdue, et rien ne le dit");
    });
}
