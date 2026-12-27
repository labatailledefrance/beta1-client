//! Tous les boutons de l'interface, un par un, dans chaque affichage et pour chaque genre d'unité choisie : aucun
//! n'arrête le jeu ni n'envoie au serveur ce qu'il ne lirait pas, et aucun panneau ne sort de l'écran. Les options ont leur
//! essai ([`super::options`]) ; la Dissuasion n'est pas de celui-ci.

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::query::QueryFilter;
use bevy::ui::CalculatedClip;

use super::*;
use crate::app::essai::{Banc, catalogue, dans_un_fil, groupe, quartier, zombies};
use crate::app::{Choisir, Mode};
use crate::commandement::tests::BREST;
use crate::lancement::Lancement;

/// Clics au plus dans une même situation : une liste qui se renouvelle n'en finirait pas.
const CLICS: usize = 120;
/// Écart toléré au bord de l'écran (pixels) : l'arrondi de la mise en page.
const BORD: f32 = 1.0;

const AFFICHAGES: [Affichage; 3] = [Affichage::Commandement, Affichage::Construction, Affichage::Logistique];

/// Ce que le joueur a choisi : rien, un groupe, un hélicoptère, un navire.
const CHOIX: [(&str, &[u32]); 4] =
    [("rien", &[]), ("un groupe", &[1, 2, 3]), ("un hélicoptère", &[20]), ("un navire", &[31])];

/// Ce que l'interface a posé à l'écran : ce qui y est écrit, et son cadre.
type Vu = (String, Rect);

/// Ce qui sort de l'écran, et la première fois qu'on l'a vu.
type Ecarts = BTreeMap<String, String>;

/// Une partie en marche, avec un peu de tout.
fn partie() -> Banc {
    let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
    b.ouvrir(&catalogue());
    b.etat(1002, &groupe());
    b.envoyer(&zombies(1002));
    quartier(&b, BREST);
    b.images(10, "partie");
    b
}

/// Met la partie dans cette situation, rien en cours.
fn situer(b: &mut Banc, affichage: Affichage, choix: &[u32], quand: &str) {
    b.annuler_tout(quand);
    remettre(b, affichage, choix, quand);
    b.images(4, quand);
}

/// Rend à la partie son affichage et ses unités choisies, si un clic les a changés.
fn remettre(b: &mut Banc, affichage: Affichage, choix: &[u32], quand: &str) {
    let w = b.app.world_mut();
    let unites: BTreeSet<u32> = choix.iter().copied().collect();
    let change = w.resource_mut::<Affichage>().set_if_neq(affichage);
    if change || w.resource::<SelectionRes>().selection.0 != unites {
        w.write_message(Choisir { unites, oublier_batiment: true });
        b.images(2, quand);
    }
}

/// Ce que `F` retient de l'interface et que rien ne rogne, de haut en bas.
fn vus<F: QueryFilter>(b: &mut Banc) -> Vec<Vu> {
    type Noeud = (
        Entity,
        &'static UiGlobalTransform,
        &'static ComputedNode,
        &'static InheritedVisibility,
        Option<&'static CalculatedClip>,
    );
    let w = b.app.world_mut();
    let mut noeuds = w.query_filtered::<Noeud, F>();
    let mut enfants = w.query::<&Children>();
    let mut textes = w.query::<&Text>();
    let mut vus: Vec<Vu> = Vec::new();
    for (e, t, n, v, rogne) in noeuds.iter(w) {
        if !v.get() || n.is_empty() || rogne.is_some_and(|c| !c.contains_point(t.translation)) {
            continue;
        }
        let (mut dit, mut reste) = (Vec::new(), vec![e]);
        while let Some(e) = reste.pop() {
            dit.extend(textes.get(w, e).ok().map(|t| t.0.clone()));
            reste.extend(enfants.get(w, e).into_iter().flat_map(|c| c.iter()));
        }
        vus.push((dit.join(" "), Rect::from_center_size(t.translation, n.size())));
    }
    vus.sort_by(|a, b| a.1.min.y.total_cmp(&b.1.min.y).then(a.1.min.x.total_cmp(&b.1.min.x)));
    vus
}

/// Ce qui se clique.
fn boutons(b: &mut Banc) -> Vec<Vu> {
    vus::<(With<RelativeCursorPosition>, Without<Bloque>)>(b)
}

/// L'écran, et ce qu'on lui tolère.
fn ecran(b: &mut Banc) -> Rect {
    let f = b.fenetre();
    Rect::from_corners(Vec2::ZERO, Vec2::new(f.width(), f.height())).inflate(BORD)
}

/// Relève les panneaux qui dépassent, et les boutons montrés qu'on n'atteint pas.
fn relever(b: &mut Banc, quand: &str, ecarts: &mut Ecarts) {
    let ecran = ecran(b);
    for (dit, r) in vus::<With<Bloque>>(b) {
        if !(ecran.contains(r.min) && ecran.contains(r.max)) {
            let debut: String = dit.chars().take(60).collect();
            ecarts.entry(format!("panneau « {debut} » de {} à {}", r.min, r.max)).or_insert_with(|| quand.to_owned());
        }
    }
    for (dit, r) in boutons(b) {
        if !ecran.contains(r.center()) {
            ecarts.entry(format!("bouton « {dit} » en {}", r.center())).or_insert_with(|| quand.to_owned());
        }
    }
}

#[test]
fn chaque_bouton_se_clique() {
    dans_un_fil(|| {
        let mut b = partie();
        let mut ecarts = Ecarts::new();
        for affichage in AFFICHAGES {
            for (nom, choix) in CHOIX {
                let ou = format!("{affichage:?}, {nom}");
                situer(&mut b, affichage, choix, &ou);
                let mut faits: BTreeSet<(String, [i32; 2])> = BTreeSet::new();
                while faits.len() < CLICS {
                    let cle = |(dit, r): &Vu| (dit.clone(), r.center().to_array().map(|x| x as i32));
                    let ecran = ecran(&mut b);
                    let permis = |x: &Vu| {
                        let dissuasion = x.0.to_lowercase().contains("dissuasion");
                        !dissuasion && ecran.contains(x.1.center()) && !faits.contains(&cle(x))
                    };
                    let Some(bouton) = boutons(&mut b).into_iter().find(permis) else { break };
                    let quand = format!("{ou}, « {} »", bouton.0);
                    b.clic(MouseButton::Left, bouton.1.center(), &quand);
                    b.images(2, &quand);
                    relever(&mut b, &quand, &mut ecarts);
                    faits.insert(cle(&bouton));
                    if b.menu_ouvert() {
                        b.annuler_tout(&quand);
                    }
                    remettre(&mut b, affichage, choix, &quand);
                }
                println!("{ou} : {} clics", faits.len());
                assert!(faits.len() > 5, "{ou} : {faits:?}");
                b.dessiner(1, &ou);
                // Le serveur lit tout ce qui lui est envoyé.
                b.ordres();
            }
        }
        assert_eq!(b.monde().resource::<StateRes>().0.invalid, 0);
        assert!(ecarts.is_empty(), "hors de l'écran : {ecarts:#?}");
    });
}

#[test]
fn les_panneaux_tiennent_dans_toutes_les_fenetres() {
    dans_un_fil(|| {
        let mut b = partie();
        let mut ecarts = Ecarts::new();
        for taille in [[1280.0, 720.0], [1366.0, 768.0], [1920.0, 1080.0], [3440.0, 1440.0]].map(Vec2::from) {
            b.redimensionner(taille, "fenêtre");
            for affichage in AFFICHAGES {
                for (nom, choix) in CHOIX {
                    let ou = format!("{taille}, {affichage:?}, {nom}");
                    situer(&mut b, affichage, choix, &ou);
                    relever(&mut b, &ou, &mut ecarts);
                    for a in [
                        Action::JournalAlertes,
                        Action::Filtres,
                        Action::Encyclopedie,
                        Action::Previsions,
                        Action::Organigramme,
                    ] {
                        let k = b.monde().resource::<Touches>().de(a)[0].unwrap();
                        let quand = format!("{ou}, {}", a.nom());
                        b.touche(k, &quand);
                        b.images(3, &quand);
                        relever(&mut b, &quand, &mut ecarts);
                        b.touche(k, &quand);
                    }
                }
            }
        }
        assert!(ecarts.is_empty(), "hors de l'écran : {ecarts:#?}");
    });
}
