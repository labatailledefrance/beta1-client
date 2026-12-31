//! Alt + clic sur un panneau (D-04) : la fiche de l'encyclopédie de ce qui est sous la souris. Un nœud qui montre un
//! objet du jeu porte son [`Renvoi`] ; tant qu'Alt est tenue, un clic n'actionne aucun bouton. Dans le monde, c'est
//! [`crate::app`] qui cherche ce qu'on vise.

use bevy::prelude::*;
use bevy::ui::{ComputedStackIndex, RelativeCursorPosition};

use super::Bloque;
use crate::encyclopedie::Entree;
use crate::renvois::{Consulter, alt};

/// Ce nœud montre un objet du jeu : Alt + clic en ouvre la fiche. De deux l'un dans l'autre, celui du dessus.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[require(RelativeCursorPosition)]
pub(crate) struct Renvoi(pub Entree);

/// Fait mener le nœud `e` à cette fiche, s'il y en a une.
pub(super) fn mener(e: &mut EntityCommands, fiche: Option<Entree>) {
    if let Some(x) = fiche {
        e.insert(Renvoi(x));
    }
}

/// Un nœud que la souris peut survoler : à quel rang il est dessiné, sa fiche, et s'il arrête les clics.
type Survolable = (
    &'static mut RelativeCursorPosition,
    &'static ComputedStackIndex,
    &'static InheritedVisibility,
    Option<&'static Renvoi>,
    Has<Bloque>,
);

/// Alt + clic : demande la fiche de ce qui est sous la souris, et cache le curseur aux boutons, pour cette image. Les
/// panneaux ([`Bloque`]) le gardent, sans savoir où il est sur eux : le clic ne va ni au monde, ni à la minicarte.
pub(super) fn consulter(
    (clavier, souris): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    mut noeuds: Query<Survolable>,
    mut consulter: MessageWriter<Consulter>,
) {
    let clic = souris.just_pressed(MouseButton::Left);
    if !alt(&clavier) || !(clic || souris.pressed(MouseButton::Left) || souris.just_released(MouseButton::Left)) {
        return;
    }
    let survoles = || noeuds.iter().filter(|(r, _, v, ..)| r.cursor_over && v.get());
    if clic && survoles().any(|x| x.4) {
        let dessus = survoles().filter_map(|(_, rang, _, renvoi, _)| Some((rang.0, renvoi?.0)));
        consulter.write(Consulter(dessus.max_by_key(|x| x.0).map(|x| x.1)));
    }
    for (mut r, _, _, _, bloque) in &mut noeuds {
        if r.cursor_over {
            (r.cursor_over, r.normalized) = (bloque, None);
        }
    }
}
