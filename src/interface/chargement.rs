//! Ordre Charger (G-03, D-03) : les véhicules à fret choisis vont charger un lot
//! dans un dépôt, puis le déchargent ailleurs. En deux temps, comme un bon de
//! transport : le bouton Charger (ou C) ouvre la liste des lots des dépôts proches
//! de la sélection ; un clic sur un lot le retient ; un clic dans le monde donne la
//! destination (`app::souris_unites`) : une unité à ravitailler, un dépôt, ou le sol
//! (un dépôt au sol y naît). Toujours le plein (quantité 0). Échap annule.

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::IdRessource;

use super::charte::*;
use super::{Affichage, BARRE, PanneauDe, Toast, panneau};
use crate::app::{SelectionRes, StateRes};
use crate::commandement::{self, Ordre, quantite};

/// Dépôts proposés au plus, les plus proches de la sélection d'abord.
const MAX_DEPOTS: usize = 4;

/// Panneau de la liste des lots.
#[derive(Component)]
pub(super) struct PanneauLots;
/// Contenu de la liste.
#[derive(Component)]
pub(super) struct ListeLots;
/// Un lot de la liste : (dépôt, ressource).
#[derive(Component)]
pub(super) struct BoutonLot(u32, u16);

/// Ouvre la liste des lots (bouton Charger ou touche C).
pub(super) fn ouvrir(sel: &mut SelectionRes, toast: &mut Toast) {
    sel.choisir_lot = true;
    sel.lot = None;
    sel.viser = false;
    toast.montrer("Charger : choisissez un lot dans un dépôt".to_owned());
}

/// Panneau (à la création de l'interface), caché tant que la liste n'est pas ouverte.
pub(super) fn poser(commands: &mut Commands) {
    let e = panneau(
        commands,
        Node {
            position_type: PositionType::Absolute,
            left: px(628),
            bottom: px(BARRE + 12.0),
            width: px(380),
            display: Display::None,
            ..default()
        },
        (PanneauDe(Affichage::Commandement), PanneauLots),
    );
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 6.0)).with_children(|i| {
            i.spawn(titre("Charger", 24.0));
            i.spawn((ListeLots, Node { flex_direction: FlexDirection::Column, row_gap: px(6), ..default() }));
            i.spawn(texte("Clic sur un lot, puis sur la destination · Échap : annuler", 17.0, DOUX));
        });
    });
}

/// Une ligne de la liste : dépôt, ressource, texte.
type Ligne = (u32, u16, String, String);

/// Touche C, Échap, clic sur un lot ; liste refaite quand elle change.
#[allow(clippy::too_many_arguments)]
pub(super) fn choisir(
    mut commands: Commands,
    a: Res<Affichage>,
    state: Res<StateRes>,
    clavier: Res<ButtonInput<KeyCode>>,
    souris: Res<ButtonInput<MouseButton>>,
    mut sel: ResMut<SelectionRes>,
    mut toast: ResMut<Toast>,
    boutons: Query<(&BoutonLot, &RelativeCursorPosition)>,
    mut panneau: Query<&mut Node, With<PanneauLots>>,
    liste: Query<Entity, With<ListeLots>>,
    mut faite: Local<Vec<Ligne>>,
) {
    let s = &state.0;
    let c = s.catalogue.as_ref();
    let unites = sel.connues.unites(&s.unites);
    if *a != Affichage::Commandement || clavier.just_pressed(KeyCode::Escape) {
        sel.choisir_lot = false;
        sel.lot = None;
    } else if clavier.just_pressed(KeyCode::KeyC) {
        match commandement::possible(Ordre::Charger, &sel.selection, &unites, &[], c) {
            Ok(()) => ouvrir(&mut sel, &mut toast),
            Err(pourquoi) => toast.montrer(pourquoi.to_owned()),
        }
    }
    if sel.choisir_lot
        && souris.just_pressed(MouseButton::Left)
        && let Some((b, _)) = boutons.iter().find(|(_, r)| r.cursor_over())
    {
        sel.choisir_lot = false;
        sel.lot = Some((b.0, b.1));
        let nom = match (c, sel.textes.as_ref()) {
            (Some(c), Some(t)) => t.nom_ressource(c, IdRessource(b.1)),
            _ => format!("ressource {}", b.1),
        };
        toast.montrer(format!("Charger {nom} au dépôt {} : clic sur la destination (unité, dépôt ou sol)", b.0));
    }
    if let Ok(mut n) = panneau.single_mut() {
        let d = if sel.choisir_lot { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
    if !sel.choisir_lot {
        return;
    }
    let (Some(c), Some(textes), Ok(e)) = (c, sel.textes.as_ref(), liste.single()) else { return };
    let Some(centre) = commandement::centre(&sel.selection, &unites, &[]) else { return };
    let mut depots: Vec<_> = s.depots.iter().map(|d| (d.pos.distance(centre), d)).collect();
    depots.sort_by(|x, y| x.0.total_cmp(&y.0));
    let voulues: Vec<Ligne> = depots
        .into_iter()
        .take(MAX_DEPOTS)
        .flat_map(|(_, d)| {
            d.stocks.iter().filter(|(_, q)| *q > 0.0).map(move |&(r, q)| {
                let id = IdRessource(r);
                let unite = c.ressource(id).map(|t| t.unite);
                (d.numero, r, format!("Dépôt {} · {}", d.numero, textes.nom_ressource(c, id)), quantite(q, unite))
            })
        })
        .collect();
    if *faite == voulues {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        if voulues.is_empty() {
            l.spawn(texte("Aucun dépôt connu n'a de stock.", 18.0, DOUX));
        }
        for (depot, r, nom, q) in &voulues {
            l.spawn((
                BoutonLot(*depot, *r),
                RelativeCursorPosition::default(),
                Node {
                    width: percent(100),
                    justify_content: JustifyContent::SpaceBetween,
                    column_gap: px(12),
                    padding: UiRect::axes(px(8), px(3)),
                    border: UiRect::all(px(1)),
                    ..default()
                },
                BackgroundColor(CADRE),
                BorderColor::all(TRAIT),
                children![texte(nom.clone(), 17.0, PAPIER), texte(q.clone(), 17.0, DOUX)],
            ));
        }
    });
    *faite = voulues;
}
