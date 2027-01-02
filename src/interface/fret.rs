//! Panneau de fret d'un navire ou d'un train (D-03, G-03) : le port ou la gare où charger, celui où décharger, ce qu'il
//! prend, une fois ou en navette. Il s'ouvre par le bouton « Fret » de sa carte, ou par l'ordre Charger ; il montre l'ordre en
//! cours, qu'on change. La logique pure est dans [`crate::fret`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::defilement::{self, MARGE};
use super::gabarit::Gabarit;
use super::renvois::mener;
use super::saisie::SaisieOrdre;
use super::{ACote, Affichage, BARRE, GAUCHE, PanneauDe, SurBarre, Toast, panneau};
use crate::annonces::Annoncer;
use crate::app::{SelectionRes, StateRes};
use crate::bassins::{self, Mer};
use crate::carte_lieux::CarteLieux;
use crate::charte::*;
use crate::encyclopedie::{Rubrique, entree};
use crate::fret::{Choix, Ligne, Projet, Quai, cargos, listes, sur_rail, types};
use crate::options::elements::Element;
use crate::options::{Action, Touches};
use crate::reseau::Connection;
use crate::sons::Retour;
use crate::state::ClientState;
use crate::terrain::Terrain;

/// Largeur du panneau, les ports en deux colonnes ou en une seule (px).
const LARGEUR: f32 = 720.0;
const LARGEUR_ETROITE: f32 = 380.0;

/// Le panneau.
#[derive(Component)]
pub(super) struct PanneauFret;
/// Ses listes.
#[derive(Component)]
pub(super) struct ListeFret;

/// Ce que fait un clic dans le panneau.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoutonFret {
    Choisir(Choix),
    /// L'ordre part.
    Ordonner,
    /// Le panneau se ferme.
    Annuler,
}

/// Ce que montre le panneau.
type Contenu = ([(&'static str, Vec<Ligne>); 3], Projet, Mise);

/// Comment le panneau est mis en page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Mise {
    /// Les deux listes côte à côte.
    large: bool,
    /// Des gares, pour des trains.
    rail: bool,
}

/// Ouvre le panneau pour les navires ou les trains choisis, sur l'ordre en cours du premier.
pub(super) fn ouvrir(saisie: &mut SaisieOrdre, s: &ClientState, sel: &SelectionRes, toast: &mut impl Annoncer) {
    let cargos = cargos(s, &sel.selection.0);
    let Some(premier) = cargos.first() else { return };
    let liaison = s.cales.get(premier).and_then(|x| x.liaison.as_ref());
    saisie.abandonner();
    saisie.fret = Some(liaison.map_or_else(Projet::default, |v| Projet::de_la_liaison(&v.liaison)));
    toast.montrer("Fret : choisissez où charger, où décharger, et quoi".to_owned());
}

/// Pose le panneau, caché tant qu'aucun ordre de fret ne se prépare.
pub(super) fn poser(commands: &mut Commands) {
    let noeud = Node {
        position_type: PositionType::Absolute,
        left: px(GAUCHE),
        bottom: px(BARRE + MARGE),
        width: px(LARGEUR),
        display: Display::None,
        ..default()
    };
    let e = panneau(
        commands,
        noeud,
        (PanneauDe(Affichage::Commandement), PanneauFret, Element::Listes, SurBarre, ACote, GlobalZIndex(5)),
    );
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 6.0)).with_children(|i| {
            i.spawn(titre("Fret", 24.0));
            let liste = Node { flex_wrap: FlexWrap::Wrap, row_gap: px(6), column_gap: percent(1), ..default() };
            defilement::poser(i, e, liste, ListeFret);
        });
    });
}

/// Touche Charger, clics ; le panneau se ferme quand plus rien de choisi ne porte du fret.
pub(super) fn cliquer(
    a: Res<Affichage>,
    (state, sel, connection): (Res<StateRes>, Res<SelectionRes>, Option<NonSend<Connection>>),
    (clavier, souris, touches): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>, Res<Touches>),
    (mut saisie, mut toast, mut retours): (ResMut<SaisieOrdre>, ResMut<Toast>, MessageWriter<Retour>),
    mut boutons: Query<(&BoutonFret, &RelativeCursorPosition, &mut BorderColor)>,
    mut pour: Local<Vec<u32>>,
) {
    let cargos = cargos(&state.0, &sel.selection.0);
    if *a == Affichage::Commandement && touches.juste(Action::Charger, &clavier) && !cargos.is_empty() {
        ouvrir(&mut saisie, &state.0, &sel, &mut *toast);
    }
    if saisie.fret.is_none() {
        pour.clear();
        return;
    }
    // L'ordre est pour ceux devant qui le panneau s'est ouvert : d'autres choisis, il se ferme.
    if pour.is_empty() {
        pour.clone_from(&cargos);
    } else if *pour != cargos {
        saisie.fret = None;
        return;
    }
    let mut clic = None;
    for (b, r, mut bord) in &mut boutons {
        let dessus = r.cursor_over();
        bord.set_if_neq(BorderColor::all(if dessus { PAPIER } else { TRAIT }));
        if dessus && souris.just_pressed(MouseButton::Left) {
            clic = Some(*b);
        }
    }
    let ordre = saisie.fret.as_ref().and_then(Projet::consigne);
    match clic {
        _ if cargos.is_empty() || *a != Affichage::Commandement => saisie.fret = None,
        Some(BoutonFret::Choisir(x)) => {
            if let Some(p) = &mut saisie.fret {
                p.choisir(x);
            }
        }
        Some(BoutonFret::Ordonner) => {
            if let (Some(c), Some(consigne)) = (&connection, ordre) {
                super::envoyer(c, vec![(cargos, consigne)], None, &mut *toast, &mut retours);
                saisie.fret = None;
            }
        }
        Some(BoutonFret::Annuler) => saisie.fret = None,
        None => {}
    }
}

/// Montre le panneau et ses listes, refaites quand elles changent.
pub(super) fn montrer(
    mut commands: Commands,
    (saisie, state, sel): (Res<SaisieOrdre>, Res<StateRes>, Res<SelectionRes>),
    (lieux, terrain, g): (Res<CarteLieux>, Res<Terrain>, Res<Gabarit>),
    mut panneau: Query<&mut Node, With<PanneauFret>>,
    liste: Query<Entity, With<ListeFret>>,
    mut faite: Local<Option<Contenu>>,
) {
    let Ok(mut noeud) = panneau.single_mut() else { return };
    let voulu = if saisie.fret.is_some() { Display::Flex } else { Display::None };
    if noeud.display != voulu {
        noeud.display = voulu;
    }
    let s = &state.0;
    let (Some(p), Some(c), Some(t), Ok(e)) = (&saisie.fret, &s.catalogue, &sel.textes, liste.single()) else { return };
    let large = g.a_cote(Element::Listes) + LARGEUR + MARGE <= g.ecran(Element::Listes).x;
    let cargos = cargos(s, &sel.selection.0);
    let rail = cargos.first().is_some_and(|n| sur_rail(s, *n));
    let mut quais = lieux.quais(s);
    quais.retain(|q| q.rail() == rail);
    let (navires, mer) = (types(s, c, &cargos), Mer { marees: terrain.marees(), heure: s.heure(0.0) });
    let reserve = |q: &Quai| bassins::reserve(&q.escale?, &navires, q.pos, mer);
    let voulues = (listes(p, &quais, (&navires, reserve), (c, t)), p.clone(), Mise { large, rail });
    if faite.as_ref() == Some(&voulues) {
        return;
    }
    noeud.width = px(if large { LARGEUR } else { LARGEUR_ETROITE });
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| remplir(l, &voulues));
    *faite = Some(voulues);
}

/// Les deux listes de ports ou de gares côte à côte si la place y est, les ressources, puis de quoi donner l'ordre.
fn remplir(l: &mut ChildSpawnerCommands, (listes, p, mise): &Contenu) {
    let moitie = if mise.large { 49.5 } else { 100.0 };
    let colonne =
        |largeur| Node { width: percent(largeur), flex_direction: FlexDirection::Column, row_gap: px(4), ..default() };
    let [departs, arrivees, ressources] = listes;
    for (nom, lignes) in [departs, arrivees] {
        l.spawn(colonne(moitie)).with_children(|b| {
            b.spawn(titre(nom, 20.0));
            if lignes.is_empty() {
                b.spawn(texte(if mise.rail { "Aucune gare tenue." } else { "Aucun port tenu." }, 17.0, DOUX));
            }
            lignes.iter().for_each(|x| ligne(b, x, 100.0));
        });
    }
    if !ressources.1.is_empty() {
        l.spawn(colonne(100.0)).with_child(titre(ressources.0, 20.0));
        for x in &ressources.1 {
            ligne(l, x, if x.choix == Choix::Tout { 100.0 } else { moitie });
        }
    }
    let navette = if p.navette { "oui" } else { "non" }.to_owned();
    let nom = "Navette : recommencer sans fin".to_owned();
    ligne(l, &Ligne { choix: Choix::Navette, nom, detail: navette, choisie: p.navette }, 100.0);
    l.spawn(Node { width: percent(100), column_gap: px(10), align_items: AlignItems::Center, ..default() })
        .with_children(|b| {
            if p.consigne().is_some() {
                bouton(b, BoutonFret::Ordonner, "Donner l'ordre");
            }
            bouton(b, BoutonFret::Annuler, "Annuler");
            b.spawn(texte(p.resume(), 17.0, DOUX));
        });
}

/// Une ligne à cliquer ; retenue, elle porte une marque, pas seulement une couleur (C-08).
fn ligne(b: &mut ChildSpawnerCommands, x: &Ligne, largeur: f32) {
    let nom = if x.choisie { format!("» {}", x.nom) } else { x.nom.clone() };
    let fiche = match x.choix {
        Choix::Ressource(r) => Some(entree(Rubrique::Ressources, r)),
        _ => None,
    };
    let mut e = b.spawn((
        BoutonFret::Choisir(x.choix),
        RelativeCursorPosition::default(),
        Node {
            width: percent(largeur),
            justify_content: JustifyContent::SpaceBetween,
            column_gap: px(12),
            padding: UiRect::axes(px(8), px(3)),
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(if x.choisie { AMI_FOND } else { CADRE }),
        BorderColor::all(TRAIT),
        children![texte(nom, 17.0, PAPIER), texte(x.detail.clone(), 17.0, DOUX)],
    ));
    mener(&mut e, fiche);
}

fn bouton(b: &mut ChildSpawnerCommands, action: BoutonFret, nom: &str) {
    b.spawn((
        action,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(10), px(3)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(ACTIF),
        BorderColor::all(TRAIT),
        children![texte(nom.to_owned(), 18.0, PAPIER)],
    ));
}
