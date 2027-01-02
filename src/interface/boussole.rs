//! Petite boussole de la vue directe : son aiguille montre le nord, un clic le remet en haut de l'écran. La carte et le
//! globe ont toujours le nord en haut : elle n'y est pas. Elle se pose dans le coin du curseur d'échelon, qui, lui, n'est
//! que sur la carte ([`super::echelons`]).

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::barre::PanneauMenu;
use super::defilement::MARGE;
use super::echelons::au_dessus;
use super::gabarit::Gabarit;
use super::{BARRE, Encombre, PanneauDe, panneau};
use crate::app::{GlobeRes, Viser, VueRes};
use crate::charte::*;
use crate::options::elements::Element;
use crate::vue::{CAP_NORD, NORD_EN_HAUT};

/// Côté du panneau, et longueur de l'aiguille, d'un bout à l'autre (px).
const COTE: f32 = 60.0;
const AIGUILLE: f32 = 26.0;

#[derive(Component)]
pub(super) struct PanneauBoussole;
/// Ce qui tourne : le N et l'aiguille.
#[derive(Component)]
pub(super) struct Rose;

/// Pose la boussole, cachée (à la création de l'interface).
pub(super) fn poser(commands: &mut Commands) {
    let noeud = Node {
        position_type: PositionType::Absolute,
        right: px(MARGE),
        bottom: px(BARRE + MARGE),
        width: px(COTE),
        height: px(COTE),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        display: Display::None,
        ..default()
    };
    let e = panneau(commands, noeud, (PanneauBoussole, Element::Boussole, Encombre));
    let rose = Node {
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    };
    let moitie = |couleur| (Node { width: px(5), height: px(AIGUILLE / 2.0), ..default() }, BackgroundColor(couleur));
    commands.entity(e).with_children(|p| {
        p.spawn((Rose, rose, UiTransform::default())).with_children(|r| {
            r.spawn(texte("N", 16.0, PAPIER));
            r.spawn(moitie(KO));
            r.spawn(moitie(PAPIER));
        });
    });
}

/// De combien l'aiguille tourne (radians, sens horaire) quand la caméra est au cap `cap`.
fn tourne(cap: f32) -> f32 {
    cap - CAP_NORD
}

/// Montre la boussole en vue directe, tourne son aiguille ; un clic demande à la caméra de remettre le nord en haut.
#[allow(clippy::type_complexity)]
pub(super) fn montrer(
    (vue, globe, mut viser): (Res<VueRes>, Res<GlobeRes>, MessageWriter<Viser>),
    (fenetres, souris): (Query<&Window>, Res<ButtonInput<MouseButton>>),
    mut panneaux: Query<(&mut Node, &RelativeCursorPosition, &mut BorderColor), With<PanneauBoussole>>,
    mut roses: Query<&mut UiTransform, With<Rose>>,
) {
    let haut = fenetres.single().ok().map(Window::height);
    let distance = vue.0.as_ref().zip(haut).map(|(v, h)| v.distance(h));
    let directe = !globe.actif() && distance.is_some_and(|d| d < NORD_EN_HAUT);
    let mut clic = false;
    for (mut n, curseur, mut bord) in &mut panneaux {
        let display = if directe { Display::Flex } else { Display::None };
        if n.display != display {
            n.display = display;
        }
        let survol = directe && curseur.cursor_over();
        bord.set_if_neq(BorderColor::all(if survol { TOUCHE } else { TRAIT }));
        clic |= survol && souris.just_pressed(MouseButton::Left);
    }
    if clic && let Some(v) = &vue.0 {
        viser.write(Viser { cap: Some(CAP_NORD), ..Viser::centre(v.centre) });
    }
    let (Some(d), Some(v)) = (distance, &vue.0) else { return };
    let rotation = Rot2::radians(tourne(v.angles(d).0));
    for mut t in &mut roses {
        t.set_if_neq(UiTransform { rotation, ..default() });
    }
}

/// La pose au-dessus de ce qui monte du bas de l'écran dans son coin.
#[allow(clippy::type_complexity)]
pub(super) fn ranger(
    g: Res<Gabarit>,
    bas: Query<
        (&ComputedNode, &UiGlobalTransform, &InheritedVisibility),
        (Or<(With<PanneauDe>, With<Encombre>)>, Without<PanneauMenu>, Without<PanneauBoussole>),
    >,
    mut boussole: Query<(&ComputedNode, &mut Node), With<PanneauBoussole>>,
) {
    let Ok((c, mut n)) = boussole.single_mut() else { return };
    if n.display == Display::None {
        return;
    }
    let bottom = au_dessus(&g, Element::Boussole, (c, COTE), bas.iter());
    if n.bottom != bottom {
        n.bottom = bottom;
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use super::*;

    #[test]
    fn l_aiguille_montre_le_nord() {
        // Vers où pointe une aiguille tournée de ce cap, à l'écran (x à droite, y en haut).
        let pointe = |cap: f32| [tourne(cap).sin(), tourne(cap).cos()].map(|x| x.round() as i32);
        assert_eq!(pointe(CAP_NORD), [0, 1], "on regarde le nord");
        // La caméra à l'ouest regarde l'est : le nord est à gauche ; au nord, elle regarde le sud.
        assert_eq!(pointe(PI), [-1, 0]);
        assert_eq!(pointe(FRAC_PI_2), [0, -1]);
    }
}
