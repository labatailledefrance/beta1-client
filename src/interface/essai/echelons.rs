//! L'organigramme sur la carte (C-02, D-01) comme un joueur s'en sert : le curseur d'échelon réunit les icônes jusqu'à la
//! compagnie, un clic choisit tout ce qu'une icône montre, et la fiche d'une unité dit qui la commande.

use beta1_common::catalogue::Echelon;
use beta1_common::protocol::{CONSIGNE_TENIR, FormationVue, Plages, PositionVue, Sorte};

use super::*;
use crate::interface::echelons::{Cran, PanneauEchelons, Pas, Piste};
use crate::positions::IconesCarte;

/// La compagnie, ses deux groupes, et toutes ses unités : le premier groupe devant Brest, un homme sans groupe au nord, le
/// second groupe épars au sud.
const COMPAGNIE: u32 = 10;
const GROUPES: [u32; 2] = [11, 12];
const TOUTES: [u32; 7] = [1, 2, 3, 100, 104, 105, 106];

/// Une compagnie sur la carte, à dix mètres par pixel.
fn sur_la_carte(quand: &str) -> Banc {
    let formation = |numero, echelon, parent, membres| FormationVue {
        numero,
        modele: None,
        echelon,
        parent,
        ordinal: 1,
        regiment: None,
        membres: Plages(vec![membres]),
        consigne: CONSIGNE_TENIR,
        but: None,
        propre: false,
        dissoute: false,
        navire: None,
    };
    let formations = vec![
        formation(COMPAGNIE, Echelon::Compagnie, None, (100, 101)),
        formation(GROUPES[0], Echelon::Groupe, Some(COMPAGNIE), (1, 4)),
        formation(GROUPES[1], Echelon::Groupe, Some(COMPAGNIE), (104, 107)),
    ];
    let places = [[0.0, 0.0], [12.0, 0.0], [24.0, 0.0], [0.0, 3000.0], [1000.0, -2000.0], [2000.0, -2000.0]];
    let places = places.into_iter().chain([[3000.0, -2000.0]]);
    let positions = TOUTES.into_iter().zip(places).map(|(n, d)| PositionVue::new(n, 0, Sorte::Unite, BREST.offset(d)));
    let mut b = partie();
    b.envoyer(&ServerMessage::Organigramme { tick: 1004, formations });
    b.envoyer(&ServerMessage::Positions { tick: 1004, positions: positions.collect() });
    b.regarder(BREST, 10.0, quand);
    situer(&mut b, Affichage::Commandement, &[], quand);
    b
}

/// Les unités de chaque icône, et si elle porte un nom ; la première unité dit l'ordre.
fn icones(b: &Banc) -> Vec<(Vec<u32>, bool)> {
    let icones = b.monde().resource::<IconesCarte>();
    assert!(icones.actives);
    let mut v: Vec<_> = icones.amas.iter().map(|a| (a.numeros.clone(), !a.nom.is_empty())).collect();
    v.sort();
    v
}

fn choisies(b: &Banc) -> Vec<u32> {
    b.monde().resource::<SelectionRes>().selection.numeros()
}

/// Le cadre du curseur, s'il est à l'écran : il n'en couvre aucun autre.
fn curseur(b: &mut Banc, quand: &str) -> Option<Rect> {
    let (_, ici) = vus::<With<PanneauEchelons>>(b).pop()?;
    for (dit, r) in vus::<(With<Bloque>, Without<PanneauEchelons>)>(b) {
        assert!(ici.intersect(r).is_empty(), "{quand} : le curseur, en {ici:?}, couvre « {dit} », en {r:?}");
    }
    Some(ici)
}

#[test]
fn le_curseur_reunit_les_icones_par_echelon() {
    dans_un_fil(|| {
        let quand = "curseur d'échelon";
        let mut b = sur_la_carte(quand);
        // Au départ, une icône par unité : celles du premier groupe se touchent.
        let seules = [vec![1, 2, 3], vec![100], vec![104], vec![105], vec![106]].map(|v| (v, false));
        assert_eq!(icones(&b), seules);
        assert!(curseur(&mut b, quand).is_some());

        let plus = |b: &mut Banc| b.presser::<Pas>(|p| p.0 > 0, quand);
        plus(&mut b);
        let par_groupe = [(vec![1, 2, 3], true), (vec![100], false), (vec![104, 105, 106], true)];
        assert_eq!(icones(&b), par_groupe);
        // Aucune section : les groupes restent ; puis la compagnie, et rien au-dessus.
        plus(&mut b);
        assert_eq!(icones(&b), par_groupe);
        plus(&mut b);
        plus(&mut b);
        assert_eq!(*b.monde().resource::<Cran>(), Cran(3));
        assert_eq!(icones(&b), [(TOUTES.to_vec(), true)]);

        let centre = b.monde().resource::<IconesCarte>().amas[0].centre;
        b.clic(MouseButton::Left, centre, quand);
        b.images(4, quand);
        assert_eq!(choisies(&b), TOUTES, "un clic choisit toute la compagnie");
        assert!(curseur(&mut b, "la compagnie choisie").is_some());

        // Tiré au bout de sa piste, il rend à chaque unité son icône.
        let (_, piste) = vus::<With<Piste>>(&mut b).pop().unwrap();
        let bout = Vec2::new(piste.min.x + 1.0, piste.center().y);
        b.glisser(MouseButton::Left, [piste.center(), bout], quand);
        b.images(2, quand);
        assert_eq!((*b.monde().resource::<Cran>(), icones(&b).len()), (Cran(0), 5));
        assert_eq!(choisies(&b), TOUTES, "tirer le curseur ne choisit rien");

        // Sur le relief, chaque unité a son modèle.
        b.regarder(BREST, 0.2, "sur le relief");
        assert_eq!(curseur(&mut b, "sur le relief"), None);
    });
}

#[test]
fn la_fiche_dit_qui_commande_et_un_clic_le_choisit() {
    dans_un_fil(|| {
        let quand = "hiérarchie";
        let mut b = sur_la_carte(quand);
        let boutons = |b: &mut Banc| -> Vec<u32> {
            let mut q = b.app.world_mut().query::<&BoutonFiche>();
            let une = |x: &BoutonFiche| if let BoutonFiche::Formation(f) = x { Some(*f) } else { None };
            q.iter(b.monde()).filter_map(une).collect()
        };
        situer(&mut b, Affichage::Commandement, &[1], quand);
        assert_eq!(boutons(&mut b), [GROUPES[0], COMPAGNIE], "du plus proche au sommet");
        b.presser::<BoutonFiche>(|x| matches!(x, BoutonFiche::Formation(COMPAGNIE)), quand);
        assert_eq!(choisies(&b), TOUTES);
        assert!(boutons(&mut b).is_empty(), "rien au-dessus de la compagnie");
        // De deux groupes : le premier échelon qui leur est commun.
        situer(&mut b, Affichage::Commandement, &[1, 104], quand);
        assert_eq!(boutons(&mut b), [COMPAGNIE]);
        // Tout un groupe : ce qui est au-dessus de lui.
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], quand);
        assert_eq!(boutons(&mut b), [COMPAGNIE]);
    });
}
