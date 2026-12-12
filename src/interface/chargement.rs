//! Ordre Charger (G-03, D-03) : les véhicules à fret choisis vont charger un lot
//! dans un dépôt, puis le déchargent ailleurs. En deux temps, comme un bon de
//! transport : le bouton Charger (ou C) ouvre la liste des lots des dépôts proches
//! de la sélection ; un clic sur un lot le retient ; un clic dans le monde donne la
//! destination (`app::souris_unites`) : une unité à ravitailler, un dépôt, ou le sol
//! (un dépôt au sol y naît). Toujours le plein (quantité 0) ; « Navette » en fait un
//! ordre permanent qui recommence sans fin. Échap annule.
//!
//! Ordre Ravitailler (bouton ou V, D-03 « tenir ce groupe ravitaillé ») : la même
//! liste, réduite aux dépôts ; un clic sur un dépôt, puis sur une unité : les
//! véhicules à fret tiennent son groupe ravitaillé depuis ce dépôt.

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

/// Ligne « Navette » de la liste (pseudo-ressource).
const NAVETTE: u16 = u16::MAX - 1;
/// Ligne d'un dépôt, pour Ravitailler (pseudo-ressource).
const DEPOT: u16 = u16::MAX;

/// Ouvre la liste des lots (bouton Charger ou touche C).
pub(super) fn ouvrir(sel: &mut SelectionRes, toast: &mut Toast) {
    sel.choisir_lot = true;
    sel.choisir_depot = false;
    sel.lot = None;
    sel.ravitailler = None;
    sel.navette = false;
    sel.viser = false;
    toast.montrer("Charger : choisissez un lot dans un dépôt".to_owned());
}

/// Ouvre la liste des dépôts (bouton Ravitailler ou touche V).
pub(super) fn ouvrir_ravitailler(sel: &mut SelectionRes, toast: &mut Toast) {
    ouvrir(sel, toast);
    sel.choisir_depot = true;
    toast.montrer("Ravitailler : choisissez le dépôt où charger".to_owned());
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
    touches: Res<crate::options::Touches>,
    souris: Res<ButtonInput<MouseButton>>,
    mut sel: ResMut<SelectionRes>,
    mut toast: ResMut<Toast>,
    boutons: Query<(&BoutonLot, &RelativeCursorPosition)>,
    mut panneau: Query<&mut Node, With<PanneauLots>>,
    liste: Query<Entity, With<ListeLots>>,
    lieux: Res<crate::carte_lieux::CarteLieux>,
    mut faite: Local<Vec<Ligne>>,
) {
    let s = &state.0;
    let c = s.catalogue.as_ref();
    let unites = sel.connues.unites(&s.unites);
    // Un avion de transport choisi seul charge aussi (fret aérien).
    let aeronefs = sel.connues.aeronefs(&s.aeronefs);
    if *a != Affichage::Commandement || clavier.just_pressed(KeyCode::Escape) {
        sel.choisir_lot = false;
        sel.lot = None;
        sel.ravitailler = None;
    } else {
        for (action, o) in [
            (crate::options::Action::Charger, Ordre::Charger),
            (crate::options::Action::Ravitailler, Ordre::Ravitailler),
        ] {
            if touches.juste(action, &clavier) {
                match (commandement::possible(o, &sel.selection, &unites, &aeronefs, c), o) {
                    (Ok(()), Ordre::Charger) => ouvrir(&mut sel, &mut toast),
                    (Ok(()), _) => ouvrir_ravitailler(&mut sel, &mut toast),
                    (Err(pourquoi), _) => toast.montrer(pourquoi.to_owned()),
                }
            }
        }
    }
    if sel.choisir_lot
        && souris.just_pressed(MouseButton::Left)
        && let Some((b, _)) = boutons.iter().find(|(_, r)| r.cursor_over())
    {
        match b.1 {
            NAVETTE => sel.navette = !sel.navette,
            DEPOT => {
                sel.choisir_lot = false;
                sel.ravitailler = Some(b.0);
                toast.montrer(format!("Ravitailler depuis le dépôt {} : clic sur une unité du groupe", b.0));
            }
            r => {
                sel.choisir_lot = false;
                sel.lot = Some((b.0, r));
                let nom = match (c, sel.textes.as_ref()) {
                    (Some(c), Some(t)) => t.nom_ressource(c, IdRessource(r)),
                    _ => format!("ressource {r}"),
                };
                let quoi = if sel.navette { "Navette" } else { "Charger" };
                toast.montrer(format!(
                    "{quoi} : {nom} au dépôt {} ; clic sur la destination (unité, dépôt ou sol)",
                    b.0
                ));
            }
        }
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
    let aeronefs = sel.connues.aeronefs(&s.aeronefs);
    let Some(centre) = commandement::centre(&sel.selection, &unites, &aeronefs) else { return };
    let mut depots: Vec<_> = s.depots.iter().map(|d| (d.pos.distance(centre), d)).collect();
    depots.sort_by(|x, y| x.0.total_cmp(&y.0));
    let navette =
        (0, NAVETTE, "Navette : recommencer sans fin".to_owned(), if sel.navette { "oui" } else { "non" }.to_owned());
    let voulues: Vec<Ligne> = if sel.choisir_depot {
        depots
            .into_iter()
            .take(MAX_DEPOTS)
            .map(|(d, x)| (x.numero, DEPOT, lieux.nom_depot(x), format!("à {} m", (d / 10.0).round() * 10.0)))
            .collect()
    } else {
        std::iter::once(navette)
            .chain(depots.into_iter().take(MAX_DEPOTS).flat_map(|(_, d)| {
                let nom = lieux.nom_depot(d);
                d.stocks.iter().filter(|(_, q)| *q > 0.0).map(move |&(r, q)| {
                    let id = IdRessource(r);
                    let unite = c.ressource(id).map(|t| t.unite);
                    (d.numero, r, format!("{nom} · {}", textes.nom_ressource(c, id)), quantite(q, unite))
                })
            }))
            .collect()
    };
    if *faite == voulues {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        if voulues.iter().all(|x| x.1 == NAVETTE) {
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
