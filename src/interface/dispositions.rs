//! Disposition de ceux qu'on envoie quelque part (D-01) : comment ils se rangent à l'arrivée. L'ordre Rejoindre ouvre le
//! menu, au-dessus des ordres ; ce qu'on y choisit vaut ensuite pour tous, clic droit compris.

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::protocol::{Consigne, Disposition};

use super::saisie::SaisieOrdre;
use crate::charte::*;
use crate::commandement::Ordre;
use crate::ordres::Ordres;

/// Celle des prochains ordres.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Choisie(pub(crate) Disposition);

impl Default for Choisie {
    /// Serrés : au large, un régiment tient plusieurs kilomètres.
    fn default() -> Self {
        Choisie(Disposition::Groupee)
    }
}

/// Le menu.
#[derive(Component)]
pub(super) struct MenuDispositions;
/// Un choix du menu.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BoutonDisposition(pub(super) Disposition);
/// Ce que fait celle qu'on regarde, ou celle qui est choisie.
#[derive(Component)]
pub(super) struct AideDisposition;

fn nom(d: Disposition) -> &'static str {
    match d {
        Disposition::Etendue => "Étendue",
        Disposition::Groupee => "Groupée",
        Disposition::Ligne => "En ligne",
        Disposition::Colonne => "En colonne",
        Disposition::Cercle => "En cercle",
    }
}

fn aide(d: Disposition) -> &'static str {
    match d {
        Disposition::Etendue => "chaque section à sa distance réelle : un régiment tient plusieurs kilomètres",
        Disposition::Groupee => "tous serrés en carré autour du point",
        Disposition::Ligne => "côte à côte, face à la marche",
        Disposition::Colonne => "les uns derrière les autres",
        Disposition::Cercle => "en anneaux autour du point",
    }
}

/// Dans l'ordre du menu : la plus courante d'abord.
const MENU: [Disposition; 5] =
    [Disposition::Groupee, Disposition::Ligne, Disposition::Colonne, Disposition::Cercle, Disposition::Etendue];

/// Donne sa `disposition` à ceux de ces ordres qui envoient plusieurs unités à terre au même point ; ce qui vole ou flotte
/// (`autres`) n'en a pas.
pub(crate) fn donner(ordres: &mut Ordres, disposition: Disposition, autres: impl Fn(u32) -> bool) {
    let y_vont = |o: &Consigne| matches!(o, Consigne::Rejoindre { .. });
    let a_terre = ordres.iter().filter(|(_, o)| y_vont(o)).flat_map(|(n, _)| n).filter(|n| !autres(**n)).count();
    if a_terre < 2 {
        return;
    }
    let mut formes = Vec::new();
    for (numeros, o) in ordres.iter_mut() {
        let Consigne::Rejoindre { but } = *o else { continue };
        let (reste, ranges): (Vec<u32>, Vec<u32>) = numeros.iter().copied().partition(|n| autres(*n));
        *numeros = reste;
        if !ranges.is_empty() {
            formes.push((ranges, Consigne::Former { but, disposition }));
        }
    }
    ordres.retain(|(n, o)| !n.is_empty() || !y_vont(o));
    ordres.extend(formes);
}

/// Pose le menu, fermé.
pub(super) fn poser(p: &mut ChildSpawnerCommands) {
    let colonne = Node { flex_direction: FlexDirection::Column, row_gap: px(4), display: Display::None, ..default() };
    p.spawn((MenuDispositions, colonne)).with_children(|m| {
        m.spawn(Node { column_gap: px(6), ..default() }).with_children(|l| {
            for d in MENU {
                l.spawn((
                    BoutonDisposition(d),
                    RelativeCursorPosition::default(),
                    Node {
                        flex_grow: 1.0,
                        height: px(30),
                        border: UiRect::all(px(1)),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    BackgroundColor(CADRE),
                    BorderColor::all(TRAIT),
                    children![texte(nom(d), 18.0, PAPIER)],
                ));
            }
        });
        m.spawn((AideDisposition, texte("", 17.0, DOUX)));
    });
}

/// Ouvre le menu tant que Rejoindre attend son clic ; un clic y choisit.
#[allow(clippy::type_complexity)]
pub(super) fn choisir(
    (souris, saisie): (Res<ButtonInput<MouseButton>>, Res<SaisieOrdre>),
    mut choisie: ResMut<Choisie>,
    mut menu: Query<&mut Node, With<MenuDispositions>>,
    mut boutons: Query<(&BoutonDisposition, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor)>,
    mut aides: Query<&mut Text, With<AideDisposition>>,
) {
    let ouvert = saisie.viser == Some(Ordre::Rejoindre);
    for mut n in &mut menu {
        let d = if ouvert { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
    if !ouvert {
        return;
    }
    let mut survolee = None;
    for (b, r, ..) in &boutons {
        if r.cursor_over() {
            survolee = Some(b.0);
        }
    }
    if let Some(d) = survolee.filter(|_| souris.just_pressed(MouseButton::Left)) {
        choisie.set_if_neq(Choisie(d));
    }
    for (b, _, mut fond, mut bord) in &mut boutons {
        let (f, t) = match (b.0 == choisie.0, Some(b.0) == survolee) {
            (true, _) => (AMI_FOND, AMI),
            (false, true) => (ACTIF, PAPIER),
            (false, false) => (CADRE, TRAIT),
        };
        fond.set_if_neq(BackgroundColor(f));
        bord.set_if_neq(BorderColor::all(t));
    }
    let d = survolee.unwrap_or(choisie.0);
    for mut t in &mut aides {
        let voulu = format!("{} : {}", nom(d), aide(d));
        if t.0 != voulu {
            t.0 = voulu;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;

    #[test]
    fn la_disposition_va_a_ceux_qui_sont_a_terre() {
        let y_aller = |n: &[u32]| (n.to_vec(), Consigne::Rejoindre { but: BREST });
        let ranges = |n: &[u32]| (n.to_vec(), Consigne::Former { but: BREST, disposition: Disposition::Ligne });
        let donner = |mut o: Ordres| {
            donner(&mut o, Disposition::Ligne, |n| n >= 20);
            o
        };
        assert_eq!(donner(vec![y_aller(&[1])]), [y_aller(&[1])], "seule, elle n'a pas à se ranger");
        assert_eq!(donner(vec![y_aller(&[1, 20])]), [y_aller(&[1, 20])]);
        assert_eq!(donner(vec![y_aller(&[1, 2, 20])]), [y_aller(&[20]), ranges(&[1, 2])]);
        let tenir = (vec![4, 5], Consigne::Tenir);
        assert_eq!(donner(vec![tenir.clone(), y_aller(&[1, 2])]), [tenir, ranges(&[1, 2])]);
    }

    #[test]
    fn le_menu_les_propose_toutes() {
        for d in Disposition::TOUTES {
            assert_eq!(MENU.iter().filter(|x| **x == d).count(), 1, "{}", nom(d));
        }
    }
}
