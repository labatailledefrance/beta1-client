//! L'affichage Construction dans Brest, à la souris : un élément d'un clic, une ligne d'un glisser, un plan ; ce qui ne
//! se pose pas ; un mur qu'on déplace, puis qu'on démonte. Le serveur reçoit chaque fois l'ordre attendu, et rien d'autre.

use std::collections::BTreeSet;

use beta1_common::catalogue::{Contenu, ElementPlan, Plan};
use beta1_common::protocol::{
    BATIE, ClientMessage, Consigne, ConstructionVue, ConstructionsTile, ElementPose, INTACTE, ServerMessage,
};

use super::*;
use crate::app::essai::{Banc, brest, catalogue, dans_un_fil, groupe, un_endroit};
use crate::app::{ChargementRes, Choisir, Mode};
use crate::commandement::tests::BREST;
use crate::lancement::Lancement;
use crate::terrain::Terrain;

/// Rangs de deux types du catalogue des essais.
const HESCO: u16 = 1;
const MUR: u16 = 2;
/// Numéro du mur que le serveur dit bâti.
const BATI: u32 = 77;

/// Le catalogue des essais, où le mur se relève sans perte, et un plan de trois éléments.
fn contenu() -> Catalogue {
    let mut c: Contenu = catalogue().contenu().clone();
    c.constructions[usize::from(MUR)].solidite.recuperation = 1.0;
    let element = |x: f32| ElementPlan { genre: IdConstruction(HESCO), decalage: [x, 0.0], cap: 0, niveau: 0 };
    c.plans = vec![Plan { id: "abri".into(), elements: [-2.0, 0.0, 2.0].map(element).to_vec() }];
    Catalogue::new(c).unwrap()
}

fn pose(b: &Banc) -> &Pose {
    b.monde().resource()
}

/// Ce que le client a ordonné depuis le dernier appel.
fn ordres(b: &Banc) -> Vec<Consigne> {
    let consigne = |m| match m {
        ClientMessage::Ordre { consigne, .. } => Some(consigne),
        _ => None,
    };
    b.ordres().into_iter().filter_map(consigne).collect()
}

/// Les éléments du seul ordre donné depuis le dernier appel, tous de type `genre`.
fn poses(b: &Banc, genre: u16, quand: &str) -> Vec<ElementPose> {
    let vus = ordres(b);
    let [Consigne::Construire { elements, .. }] = &vus[..] else { panic!("{quand} : {vus:?}") };
    assert!(elements.iter().all(|e| e.construction == genre), "{quand} : {elements:?}");
    elements.clone()
}

/// Met `p` à l'écran, à droite des panneaux, et rend l'endroit.
fn montrer(b: &mut Banc, p: Pos, quand: &str) -> Vec2 {
    b.regarder(p.offset([-60.0, 0.0]).normalized(), 0.25, quand);
    b.a_l_ecran(p)
}

/// Clique dans le monde, en `p`.
fn clic(b: &mut Banc, p: Pos, quand: &str) {
    let ou = b.a_l_ecran(p);
    b.clic(MouseButton::Left, ou, quand);
}

/// Prend cet outil dans la barre du panneau.
fn outil(b: &mut Banc, voulu: Outil, quand: &str) {
    b.presser(|c: &BoutonOutil| c.0 == voulu, quand);
    assert_eq!(pose(b).outil, voulu, "{quand}");
}

#[test]
fn on_batit_deplace_et_demonte_a_la_souris() {
    let Some(tiles) = brest::publication() else { return };
    dans_un_fil(move || {
        let donnees = brest::Donnees::servir(tiles);
        crate::reseau::tests::servir_depuis(&donnees.url);
        let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
        b.accueillir(brest::PUBLICATION, &contenu());
        b.attendre("chargement", |m| m.resource::<ChargementRes>().0.ferme);
        b.etat(1002, &groupe());
        let terrain = b.monde().resource::<Terrain>();
        let (lieu, refuse) = (un_endroit(terrain, BREST, true, 6), un_endroit(terrain, BREST, false, 2));
        let ou = montrer(&mut b, lieu, "Brest");
        b.touche(KeyCode::F2, "affichage Construction");
        assert_eq!(*b.monde().resource::<Affichage>(), Affichage::Construction);

        // Le premier du groupe sait bâtir : l'ordre part avec lui.
        b.app.world_mut().write_message(Choisir { unites: BTreeSet::from([1]), oublier_batiment: true });
        b.presser(|c: &BoutonElement| c.0 == Outil::Element(HESCO), "carte");
        assert_eq!(pose(&b).outil, Outil::Element(HESCO));
        b.pointer(ou, "fantôme");
        assert!(pose(&b).placement.as_ref().is_some_and(|p| p.refus.is_none()), "{:?}", pose(&b).placement);
        b.dessiner(2, "fantôme");
        b.ordres();
        clic(&mut b, lieu, "un élément");
        let un = poses(&b, HESCO, "un élément");
        assert!(un.len() == 1 && un[0].pos.distance(lieu) < 2.0, "{un:?}, voulu en {lieu:?}");

        let bouts = [[-6.0, 0.0], [6.0, 0.0]].map(|d| b.a_l_ecran(lieu.offset(d)));
        b.glisser(MouseButton::Left, bouts, "une ligne");
        let ligne = poses(&b, HESCO, "une ligne");
        assert!(ligne.len() > 5, "{ligne:?}");
        b.touche(KeyCode::KeyR, "tourner");
        assert_ne!(pose(&b).cap, 0, "R tourne l'élément");

        // Sur un bâtiment : le fantôme dit non, et le clic n'envoie rien.
        montrer(&mut b, refuse, "un bâtiment");
        clic(&mut b, refuse, "un bâtiment");
        assert!(pose(&b).placement.as_ref().is_some_and(|p| p.refus.is_some()), "{:?}", pose(&b).placement);
        assert_eq!(ordres(&b), []);

        montrer(&mut b, lieu, "un plan");
        b.presser(|c: &BoutonOnglet| c.0 == Onglet::Plans, "plans");
        assert_eq!(pose(&b).outil, Outil::Plan(0));
        clic(&mut b, lieu, "un plan");
        assert_eq!(poses(&b, HESCO, "un plan").len(), 3);

        // Le serveur dit un mur bâti là : on le déplace de dix mètres, il se démonte ici et se rebâtit là-bas.
        let mur = ConstructionVue {
            numero: BATI,
            genre: MUR,
            local: lieu.local,
            cap: 0,
            niveau: 0,
            avancement: BATIE,
            drapeaux: 0,
            vie: INTACTE,
        };
        let tile = ConstructionsTile { tile: lieu.tile, liste: vec![mur], manques: vec![] };
        b.envoyer(&ServerMessage::Constructions { tick: 1002, tiles: vec![tile] });
        b.images(3, "un mur bâti");
        outil(&mut b, Outil::Deplacer, "déplacer");
        clic(&mut b, lieu, "prendre le mur");
        assert_eq!(pose(&b).bloc.iter().map(|v| v.numero).collect::<Vec<_>>(), [BATI]);
        assert_eq!(ordres(&b), []);
        let la_bas = lieu.offset([0.0, 10.0]);
        clic(&mut b, la_bas, "poser le mur");
        let vus = ordres(&b);
        let [demonter, Consigne::Construire { elements, .. }] = &vus[..] else { panic!("{vus:?}") };
        assert_eq!(*demonter, Consigne::Demonter { constructions: vec![BATI], annuler: false });
        assert!(elements.len() == 1 && elements[0].construction == MUR, "{elements:?}");
        assert!(elements[0].pos.distance(la_bas) < 2.0 && pose(&b).bloc.is_empty(), "{elements:?}");

        outil(&mut b, Outil::Demonter, "démonter");
        b.dessiner(2, "démonter");
        clic(&mut b, lieu, "démonter le mur");
        assert_eq!(ordres(&b), [Consigne::Demonter { constructions: vec![BATI], annuler: false }]);
        b.touche(KeyCode::Escape, "ranger l'outil");
        assert_eq!(pose(&b).outil, Outil::Aucun);
        assert_eq!(donnees.absents(), Vec::<String>::new(), "fichiers demandés que la publication n'a pas");
    });
}
