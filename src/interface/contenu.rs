//! Panneau du contenu d'un véhicule, d'un aéronef, d'un navire ou d'un train (D-03, G-06) : qui est à bord, sur son pont, et
//! ce qu'il porte, dans une liste qui défile. Il s'ouvre par le bouton « Contenu » de la sélection et suit ce qui monte et
//! descend. La logique pure est dans [`crate::contenu`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::cargaison::{Deplies, arbre};
use super::defilement::{self, MARGE};
use super::saisie::SaisieOrdre;
use super::{ACote, Affichage, BARRE, GAUCHE, PanneauDe, SurBarre, panneau};
use crate::app::{SelectionRes, StateRes};
use crate::cargaison::Porteur;
use crate::charte::*;
use crate::contenu::{self, Page};
use crate::options::elements::Element;

/// Largeur du panneau (px).
const LARGEUR: f32 = 520.0;

/// Le panneau.
#[derive(Component)]
pub(super) struct PanneauContenu;
/// Son titre, et combien sont à bord.
#[derive(Component)]
pub(super) struct TitreContenu;
#[derive(Component)]
pub(super) struct PlacesContenu;
/// Sa liste.
#[derive(Component)]
pub(super) struct ListeContenu;
/// Le bouton qui le ferme.
#[derive(Component)]
pub(super) struct FermerContenu;

/// Pose le panneau, fermé.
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
        (PanneauDe(Affichage::Commandement), PanneauContenu, Element::Listes, SurBarre, ACote, GlobalZIndex(5)),
    );
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 6.0)).with_children(|i| {
            let tete = Node { justify_content: JustifyContent::SpaceBetween, column_gap: px(12), ..default() };
            i.spawn(tete).with_children(|t| {
                t.spawn((TitreContenu, titre("", 24.0)));
                t.spawn((
                    FermerContenu,
                    RelativeCursorPosition::default(),
                    Node { padding: UiRect::axes(px(10), px(3)), border: UiRect::all(px(1)), ..default() },
                    BackgroundColor(ACTIF),
                    BorderColor::all(TRAIT),
                    children![texte("Fermer", 18.0, PAPIER)],
                ));
            });
            i.spawn((PlacesContenu, texte("", 17.0, DOUX)));
            let liste = Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() };
            defilement::poser(i, e, liste, ListeContenu);
        });
    });
}

/// Ferme le panneau d'un clic, ou quand ce qu'il montre n'est plus le seul choisi.
pub(super) fn cliquer(
    (a, sel, souris): (Res<Affichage>, Res<SelectionRes>, Res<ButtonInput<MouseButton>>),
    mut saisie: ResMut<SaisieOrdre>,
    mut boutons: Query<(&RelativeCursorPosition, &mut BorderColor), With<FermerContenu>>,
) {
    let Some(n) = saisie.contenu else { return };
    let mut ferme = *a != Affichage::Commandement || !sel.selection.0.iter().eq([&n]);
    for (r, mut bord) in &mut boutons {
        let dessus = r.cursor_over();
        bord.set_if_neq(BorderColor::all(if dessus { PAPIER } else { TRAIT }));
        ferme |= dessus && souris.just_pressed(MouseButton::Left);
    }
    if ferme {
        saisie.contenu = None;
    }
}

/// Montre le panneau, refait quand ce qu'il montre change.
#[allow(clippy::type_complexity)]
pub(super) fn montrer(
    mut commands: Commands,
    (saisie, state, sel, deplies): (Res<SaisieOrdre>, Res<StateRes>, Res<SelectionRes>, Res<Deplies>),
    mut panneau: Query<&mut Node, With<PanneauContenu>>,
    mut textes: Query<(&mut Text, Has<TitreContenu>), Or<(With<TitreContenu>, With<PlacesContenu>)>>,
    liste: Query<Entity, With<ListeContenu>>,
    mut faite: Local<Option<(u32, Page)>>,
) {
    let Ok(mut noeud) = panneau.single_mut() else { return };
    let voulu = if saisie.contenu.is_some() { Display::Flex } else { Display::None };
    if noeud.display != voulu {
        noeud.display = voulu;
    }
    let (Some(n), Ok(e)) = (saisie.contenu, liste.single()) else { return };
    let porteur = Porteur::Bord(n);
    let Some(page) = contenu::page(&state.0, &sel, n, deplies.de(porteur)) else { return };
    let voulue = Some((n, page));
    if *faite == voulue {
        return;
    }
    *faite = voulue;
    let Some((_, page)) = &*faite else { return };
    for (mut t, est_titre) in &mut textes {
        t.0 = if est_titre { page.titre.to_uppercase() } else { page.places.clone() };
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        if page.parties.is_empty() {
            l.spawn(texte("Vide.", 18.0, DOUX));
        }
        for (nom, lignes) in &page.parties {
            l.spawn(titre(nom, 20.0));
            arbre(l, porteur, lignes);
        }
    });
}
