//! Curseur d'échelon (C-02, D-01), à droite de l'écran, sur la carte et le globe seulement : ce que réunit une icône, de
//! l'unité au plus haut commandement ([`crate::positions::echelons`]). Il se tire, ou va d'un cran à l'autre par ses deux
//! boutons. Il se pose au-dessus de la minicarte, des ordres ou de l'aide, là où il ne couvre rien ; la liste des alertes
//! s'arrête au-dessus de lui.

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::barre::PanneauMenu;
use super::defilement::MARGE;
use super::{BANDEAU, BARRE, Bandeau, Encombre, MINICARTE, PanneauDe, dessous, panneau};
use crate::app::{SelectionRes, StateRes};
use crate::charte::*;
use crate::positions::IconesCarte;
use crate::positions::echelons::{Echelons, nom_du_cran};

/// Écart avec ce qui est dessous (px).
const ECART: f32 = 8.0;
/// Hauteur de la piste et de ses boutons, largeur de la poignée (px).
const HAUTEUR: f32 = 24.0;
const POIGNEE: f32 = 10.0;

/// Cran choisi : 0, chaque unité a son icône ; au plus, le plus haut qui existe.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cran(pub(crate) u8);

#[derive(Component)]
pub(super) struct PanneauEchelons;
/// Ce qu'une icône réunit au cran choisi.
#[derive(Component)]
pub(super) struct NomDuCran;
/// Là où se tire la poignée.
#[derive(Component)]
pub(super) struct Piste;
/// Bouton qui va au cran d'à côté : un de moins, ou un de plus.
#[derive(Component)]
pub(super) struct Pas(pub(super) i8);

/// Pose le curseur, caché (à la création de l'interface).
pub(super) fn poser(commands: &mut Commands) {
    let noeud = Node {
        position_type: PositionType::Absolute,
        right: px(MARGE),
        bottom: px(BARRE + MARGE),
        width: px(MINICARTE),
        display: Display::None,
        ..default()
    };
    let e = panneau(commands, noeud, (PanneauEchelons, Encombre));
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::axes(px(8), px(5)), FlexDirection::Column, 3.0)).with_children(|i| {
            i.spawn((NomDuCran, texte("", 17.0, PAPIER)));
            i.spawn(Node { align_items: AlignItems::Center, ..default() }).with_children(|l| {
                bouton(l, -1, "–");
                let piste =
                    Node { flex_grow: 1.0, height: px(HAUTEUR), margin: UiRect::horizontal(px(POIGNEE)), ..default() };
                l.spawn((Piste, RelativeCursorPosition::default(), piste));
                bouton(l, 1, "+");
            });
        });
    });
}

fn bouton(l: &mut ChildSpawnerCommands, sens: i8, signe: &'static str) {
    l.spawn((
        Pas(sens),
        RelativeCursorPosition::default(),
        Node {
            width: px(26),
            height: px(HAUTEUR),
            flex_shrink: 0.0,
            border: UiRect::all(px(1)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![texte(signe, 19.0, PAPIER)],
    ));
}

/// Le rail, un repère par cran, et la poignée sur le cran `ici`.
fn graduer(p: &mut ChildSpawnerCommands, ici: u8, haut: u8) {
    let repere = |k: u8, largeur: f32, hauteur: f32| Node {
        position_type: PositionType::Absolute,
        left: percent(100.0 * f32::from(k) / f32::from(haut.max(1))),
        top: px((HAUTEUR - hauteur) / 2.0),
        width: px(largeur),
        height: px(hauteur),
        margin: UiRect::left(px(-largeur / 2.0)),
        ..default()
    };
    let rail = Node {
        position_type: PositionType::Absolute,
        left: px(0),
        right: px(0),
        top: px(HAUTEUR / 2.0 - 1.0),
        height: px(2),
        ..default()
    };
    p.spawn((rail, BackgroundColor(TRAIT_CLAIR)));
    for k in 0..=haut {
        p.spawn((repere(k, 2.0, 12.0), BackgroundColor(TRAIT_CLAIR)));
    }
    p.spawn((repere(ici, POIGNEE, 22.0), BackgroundColor(PAPIER)));
}

/// Cran le plus proche de la part `x` de la piste.
fn vise(x: f32, haut: u8) -> u8 {
    (x.clamp(0.0, 1.0) * f32::from(haut)).round() as u8
}

/// Tire la poignée, ou presse un des deux boutons.
pub(super) fn regler(
    souris: Res<ButtonInput<MouseButton>>,
    echelons: Res<Echelons>,
    mut cran: ResMut<Cran>,
    piste: Query<&RelativeCursorPosition, With<Piste>>,
    mut boutons: Query<(&Pas, &RelativeCursorPosition, &mut BorderColor)>,
    mut tire: Local<bool>,
) {
    let (haut, clic) = (echelons.haut, souris.just_pressed(MouseButton::Left));
    let mut voulu = None;
    for (p, r, mut bord) in &mut boutons {
        bord.set_if_neq(BorderColor::all(if r.cursor_over() { TOUCHE } else { TRAIT }));
        if clic && r.cursor_over() {
            voulu = Some(cran.0.min(haut).saturating_add_signed(p.0).min(haut));
        }
    }
    let prise = clic && piste.iter().any(RelativeCursorPosition::cursor_over);
    *tire = souris.pressed(MouseButton::Left) && (*tire || prise);
    if *tire {
        // Tirée hors de la piste, la poignée va au bout.
        voulu = piste.iter().find_map(|r| r.normalized).map(|p| vise(p.x + 0.5, haut));
    }
    if let Some(v) = voulu {
        cran.set_if_neq(Cran(v));
    }
}

/// Montre le curseur sur la carte et le globe, dès qu'il y a de quoi réunir ; refait la piste quand elle change.
pub(super) fn montrer(
    mut commands: Commands,
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    (icones, echelons, cran): (Res<IconesCarte>, Res<Echelons>, Res<Cran>),
    mut panneaux: Query<&mut Node, With<PanneauEchelons>>,
    mut noms: Query<&mut Text, With<NomDuCran>>,
    pistes: Query<Entity, With<Piste>>,
    mut fait: Local<Option<(u8, u8)>>,
) {
    let haut = echelons.haut;
    let visible = icones.actives && haut > 0;
    for mut n in &mut panneaux {
        if !visible {
            cacher(&mut n);
        } else if n.display != Display::Flex {
            n.display = Display::Flex;
        }
    }
    let voulu = (cran.0.min(haut), haut);
    if !visible || *fait == Some(voulu) {
        return;
    }
    *fait = Some(voulu);
    let nom = nom_du_cran(voulu.0, state.0.catalogue.as_ref(), sel.textes.as_ref());
    for mut t in &mut noms {
        t.0 = format!("Une icône par : {nom}");
    }
    for e in &pistes {
        commands.entity(e).despawn_children().with_children(|p| graduer(p, voulu.0, haut));
    }
}

/// Bas d'un cadre haut de `haut` dans la colonne de `gauche` à `droite` : `bas`, ou plus haut s'il y couvrait l'un des
/// `pris` ; jamais au-dessus de `plafond`, qu'il ne reste de place ou non.
fn libre(pris: &[Rect], (gauche, droite): (f32, f32), bas: f32, haut: f32, plafond: f32) -> f32 {
    let couvert = |y: f32| {
        let dessous = pris.iter().filter(|r| r.min.x < droite && r.max.x > gauche && r.min.y < y && r.max.y > y - haut);
        dessous.map(|r| r.min.y).reduce(f32::min)
    };
    let mut y = bas;
    while let Some(dessus) = couvert(y) {
        y = dessus - ECART;
    }
    y.max(plafond + haut)
}

/// Pose le curseur au-dessus de ce qui monte du bas de l'écran dans sa colonne : la minicarte, les panneaux, l'aide.
/// Mesuré sur la mise en page de l'image d'avant. Un menu ouvert, comme pour la minicarte, passe par-dessus.
#[allow(clippy::type_complexity)]
pub(super) fn ranger(
    fenetres: Query<&Window>,
    bandeau: Query<&ComputedNode, With<Bandeau>>,
    bas: Query<
        (&ComputedNode, &UiGlobalTransform, &InheritedVisibility),
        (Or<(With<PanneauDe>, With<Encombre>)>, Without<PanneauMenu>, Without<PanneauEchelons>),
    >,
    mut curseur: Query<(&ComputedNode, &mut Node), With<PanneauEchelons>>,
) {
    let (Ok(f), Ok((c, mut n))) = (fenetres.single(), curseur.single_mut()) else { return };
    if n.display == Display::None {
        return;
    }
    let ecran = Vec2::new(f.width(), f.height()) / crate::accessibilite::echelle_ui();
    let vus = bas.iter().filter(|(n, _, v)| v.get() && !n.is_empty());
    let pris: Vec<Rect> = vus
        .map(|(n, t, _)| {
            let k = n.inverse_scale_factor();
            Rect::from_center_size(t.translation * k, n.size() * k)
        })
        .collect();
    let plafond = bandeau.single().map_or(BANDEAU + MARGE, dessous);
    let colonne = (ecran.x - MARGE - MINICARTE, ecran.x - MARGE);
    let y = libre(&pris, colonne, ecran.y - BARRE - MARGE, c.size().y * c.inverse_scale_factor(), plafond);
    let bottom = px((ecran.y - y).round());
    if n.bottom != bottom {
        n.bottom = bottom;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_poignee_va_au_cran_le_plus_proche() {
        assert_eq!([0.0, 0.09, 0.11, 0.5, 0.95, 1.0].map(|x| vise(x, 5)), [0, 0, 1, 3, 5, 5]);
        // Tirée hors de la piste ; rien à réunir.
        assert_eq!([vise(-3.0, 5), vise(7.0, 5), vise(0.8, 0)], [0, 5, 0]);
    }

    #[test]
    fn le_curseur_ne_couvre_rien() {
        let colonne = (1028.0, 1268.0);
        let ou = |pris: &[Rect]| libre(pris, colonne, 656.0, 60.0, 48.0);
        let minicarte = Rect::new(1030.0, 416.0, 1268.0, 656.0);
        assert_eq!(ou(&[]), 656.0, "sur la barre");
        assert_eq!(ou(&[minicarte]), 408.0, "sur la minicarte");
        // Les ordres la couvrent en partie : au-dessus des deux ; un panneau d'une autre colonne ne compte pas.
        let ordres = Rect::new(628.0, 380.0, 1268.0, 656.0);
        let selection = Rect::new(16.0, 60.0, 616.0, 656.0);
        assert_eq!(ou(&[minicarte, selection, ordres]), 372.0);
        // Entre deux, s'il y tient.
        let alerte = |haut| Rect::new(900.0, 48.0, 1268.0, haut);
        assert_eq!(ou(&[alerte(300.0), minicarte]), 408.0);
        // Plus de place : sous le bandeau.
        assert_eq!(ou(&[alerte(400.0), minicarte]), 108.0);
    }
}
