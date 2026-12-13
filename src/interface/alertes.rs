//! Alertes communes dans le HUD (D-04) : la liste du serveur (`Alertes`), la même
//! pour tous, en haut à droite : genre, unité, depuis quand. Comme une console
//! de supervision : ce qui demande une action, le plus récent d'abord ; un clic
//! choisit l'unité et la caméra la suit. Pas de résumé du front (D-04).

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::protocol::{AlerteVue, GenreAlerte, TICKS_PER_SECOND};

use super::charte::*;
use super::{BANDEAU, Suivi, panneau};
use crate::app::{SelectionRes, StateRes};
use crate::selection::Selection;

/// Alertes affichées au plus ; les autres sont comptées.
const MAX_LIGNES: usize = 6;

/// Colonne du haut à droite : les territoires (posés plus tard, en tête), puis les
/// alertes ; ils se suivent sans se chevaucher.
#[derive(Component)]
pub struct ColonneDroite;
/// Panneau des alertes.
#[derive(Component)]
pub(super) struct PanneauAlertes;
/// Contenu du panneau.
#[derive(Component)]
pub(super) struct ListeAlertes;
/// Une alerte : clic, son unité.
#[derive(Component)]
pub(super) struct BoutonAlerte(u32);

/// Genre en mots.
pub fn genre(g: GenreAlerte) -> &'static str {
    match g {
        GenreAlerte::MunitionsBasses => "Munitions basses",
        GenreAlerte::CarburantBas => "Carburant bas",
        GenreAlerte::PisteBloquee => "Piste bloquée",
        GenreAlerte::BlesseGrave => "Blessé grave",
        GenreAlerte::BlessePsychique => "Blessé psychique",
        GenreAlerte::Debandade => "Débandade",
        GenreAlerte::Releve => "Relève",
        GenreAlerte::Malade => "Malade",
        GenreAlerte::Vivres => "Faim, soif",
        GenreAlerte::Attaquee => "Unité attaquée",
        GenreAlerte::ChantierBloque => "Chantier bloqué",
    }
}

/// Âge en mots : « à l'instant », « 40 s », « 3 min », « 2 h ».
pub fn age(secondes: u64) -> String {
    match secondes {
        0..10 => "à l'instant".to_owned(),
        10..60 => format!("{secondes} s"),
        60..3600 => format!("{} min", secondes / 60),
        _ => format!("{} h", secondes / 3600),
    }
}

/// Lignes affichées : (unité, texte, âge), et le nombre des autres.
type Lignes = (Vec<(u32, String, String)>, usize);

/// Lignes à afficher : (unité, texte, âge), les plus récentes d'abord, [`MAX_LIGNES`] au
/// plus, et le nombre des autres. `nom` donne le nom d'une unité.
pub fn lignes(alertes: &[AlerteVue], tick: u64, nom: impl Fn(u32) -> String) -> Lignes {
    let mut a: Vec<&AlerteVue> = alertes.iter().collect();
    a.sort_by(|x, y| y.depuis.cmp(&x.depuis).then(x.unite.cmp(&y.unite)));
    let autres = a.len().saturating_sub(MAX_LIGNES);
    let l = a
        .into_iter()
        .take(MAX_LIGNES)
        .map(|x| {
            let s = tick.saturating_sub(x.depuis) / u64::from(TICKS_PER_SECOND);
            (x.unite, format!("{} · {}", genre(x.genre), nom(x.unite)), age(s))
        })
        .collect();
    (l, autres)
}

/// Panneau (à la création de l'interface), caché sans alerte, dans la colonne de droite.
pub(super) fn poser(commands: &mut Commands) {
    let colonne = commands
        .spawn((
            ColonneDroite,
            Node {
                position_type: PositionType::Absolute,
                right: px(12),
                top: px(BANDEAU + 12.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                row_gap: px(10),
                ..default()
            },
        ))
        .id();
    let e = panneau(commands, Node { width: px(380), display: Display::None, ..default() }, PanneauAlertes);
    commands.entity(colonne).add_child(e);
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(8)), FlexDirection::Column, 4.0)).with_children(|i| {
            i.spawn(titre("Alertes", 20.0));
            i.spawn((ListeAlertes, Node { flex_direction: FlexDirection::Column, row_gap: px(3), ..default() }));
        });
    });
}

/// Liste refaite quand elle change (l'âge compris, à la seconde) ; clic sur une alerte.
#[allow(clippy::too_many_arguments)]
pub(super) fn liste(
    mut commands: Commands,
    state: Res<StateRes>,
    souris: Res<ButtonInput<MouseButton>>,
    mut sel: ResMut<SelectionRes>,
    mut suivi: ResMut<Suivi>,
    mut vue: ResMut<crate::app::VueRes>,
    boutons: Query<(&BoutonAlerte, &RelativeCursorPosition)>,
    mut panneau: Query<&mut Node, With<PanneauAlertes>>,
    contenu: Query<Entity, With<ListeAlertes>>,
    mut faite: Local<Lignes>,
) {
    let s = &state.0;
    if souris.just_pressed(MouseButton::Left)
        && let Some((b, _)) = boutons.iter().find(|(_, r)| r.cursor_over())
    {
        // Un chantier bloqué : la vue y va (ce n'est pas une unité qu'on suit).
        let chantier =
            s.alertes.iter().find(|a| a.unite == b.0 && a.genre == GenreAlerte::ChantierBloque).map(|a| a.pos);
        match (chantier, vue.0.as_mut()) {
            (Some(p), Some(v)) => {
                suivi.0 = None;
                v.centre = p;
            }
            _ => {
                sel.selection = Selection([b.0].into_iter().collect());
                suivi.0 = Some(vec![b.0]);
            }
        }
    }
    let nom = |n: u32| {
        let genre = s.unites.iter().find(|u| u.numero == n).map(|u| u.genre);
        // Un chantier : son type (les chantiers sont numérotés dans la suite des unités).
        let chantier = || s.constructions.values().flatten().find(|c| c.numero == n).map(|c| c.genre);
        match (genre, s.catalogue.as_ref(), sel.textes.as_ref()) {
            (Some(g), Some(c), Some(t)) => t.nom_unite(c, g),
            (None, Some(c), Some(t)) => chantier().map_or_else(|| format!("unité {n}"), |g| t.nom_construction(c, g)),
            _ => format!("unité {n}"),
        }
    };
    let voulues = lignes(&s.alertes, s.tick_unites, nom);
    if let Ok(mut n) = panneau.single_mut() {
        let d = if voulues.0.is_empty() { Display::None } else { Display::Flex };
        if n.display != d {
            n.display = d;
        }
    }
    let Ok(e) = contenu.single() else { return };
    if *faite == voulues {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        for (unite, t, a) in &voulues.0 {
            l.spawn((
                BoutonAlerte(*unite),
                RelativeCursorPosition::default(),
                Node {
                    width: percent(100),
                    justify_content: JustifyContent::SpaceBetween,
                    column_gap: px(10),
                    padding: UiRect::axes(px(6), px(2)),
                    border: UiRect::all(px(1)),
                    ..default()
                },
                BackgroundColor(CADRE),
                BorderColor::all(CUIVRE),
                children![texte(t.clone(), 17.0, CUIVRE), texte(a.clone(), 17.0, DOUX)],
            ));
        }
        if voulues.1 > 0 {
            l.spawn(texte(format!("et {} autres", voulues.1), 16.0, DOUX));
        }
    });
    *faite = voulues;
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::{Pos, TileId};

    fn alerte(unite: u32, depuis: u64) -> AlerteVue {
        AlerteVue {
            unite,
            genre: GenreAlerte::MunitionsBasses,
            pos: Pos { tile: TileId { ix: 396, iy: 6931 }, local: [0.0; 2] },
            depuis,
        }
    }

    #[test]
    fn plus_recentes_d_abord_et_bornees() {
        let t = u64::from(TICKS_PER_SECOND);
        let a: Vec<AlerteVue> = (0..9).map(|k| alerte(k, k as u64 * 60 * t)).collect();
        let (l, autres) = lignes(&a, 8 * 60 * t + 5 * t, |n| format!("u{n}"));
        assert_eq!((l.len(), autres), (MAX_LIGNES, 3));
        assert_eq!(l[0], (8, "Munitions basses · u8".to_owned(), "à l'instant".to_owned()));
        assert_eq!(l[1].2, "1 min");
        assert_eq!(age(45), "45 s");
        assert_eq!(age(7_300), "2 h");
    }
}
