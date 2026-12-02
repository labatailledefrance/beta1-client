//! Affichage Logistique (F3, G-03) : les dépôts reçus du serveur (`Depots`),
//! les plus proches du point visé d'abord, avec leurs stocks aux noms exacts de
//! RESOURCES.md (textes `ressource-<id>`) et à l'unité de compte du catalogue.
//! Un clic sur un dépôt y porte la caméra ; son rayon de service est tracé au
//! sol (en Logistique et en Construction, où il dit ce qui est à portée).
//! Comme un inventaire d'entrepôts : la liste dit ce qu'il y a où.

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::{Catalogue, IdRessource, UniteCompte};
use beta1_common::geo::Pos;
use beta1_common::protocol::DepotVue;

use super::charte::*;
use super::{Affichage, BARRE, PanneauDe, Suivi, panneau};
use crate::app::{GlobeRes, SelectionRes, StateRes, VueRes, sol};
use crate::selection::Textes;
use crate::terrain::Terrain;

/// Dépôts listés au plus.
const MAX_DEPOTS: usize = 8;

/// Contenu de la liste.
#[derive(Component)]
pub(super) struct ListeDepots;

/// Un dépôt de la liste : clic, la caméra y va.
#[derive(Component)]
pub(super) struct BoutonDepot(Pos);

/// Une ligne de la liste : un dépôt, sa distance, ses stocks (nom, quantité).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LigneDepot {
    pub pos: Pos,
    pub titre: String,
    pub stocks: Vec<(String, String)>,
}

/// Entier à la française, espaces fines entre milliers : « 30 000 ».
fn milliers(x: f32) -> String {
    let n = x.round().max(0.0) as u64;
    let s = n.to_string();
    let mut r = String::new();
    for (k, c) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            r.push('\u{202f}');
        }
        r.push(c);
    }
    r
}

/// Quantité avec son unité de compte : « 30 000 L », « 12 kg », « 48 ».
pub(super) fn quantite(q: f32, unite: Option<UniteCompte>) -> String {
    match unite {
        Some(UniteCompte::Litre) => format!("{} L", milliers(q)),
        Some(UniteCompte::Kilogramme) => format!("{} kg", milliers(q)),
        _ => milliers(q),
    }
}

/// Distance en mots : « ici », « à 350 m », « à 12,4 km ».
fn distance(d: f32) -> String {
    if d < 50.0 {
        "ici".to_owned()
    } else if d < 1_000.0 {
        format!("à {} m", (d / 10.0).round() * 10.0)
    } else {
        format!("à {} km", format!("{:.1}", d / 1_000.0).replace('.', ","))
    }
}

/// Lignes de la liste : les dépôts les plus proches de `centre` d'abord, stocks
/// dans l'ordre du catalogue, vides omis.
pub(super) fn lignes(depots: &[DepotVue], centre: Pos, c: &Catalogue, textes: &Textes) -> Vec<LigneDepot> {
    let mut proches: Vec<(f32, &DepotVue)> = depots.iter().map(|d| (d.pos.distance(centre), d)).collect();
    proches.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.numero.cmp(&b.1.numero)));
    proches
        .into_iter()
        .take(MAX_DEPOTS)
        .map(|(d, depot)| {
            let mut stocks: Vec<(u16, f32)> = depot.stocks.iter().copied().filter(|(_, q)| *q > 0.0).collect();
            stocks.sort_by_key(|(r, _)| *r);
            LigneDepot {
                pos: depot.pos,
                titre: format!("Dépôt {} · {} · rayon {} m", depot.numero, distance(d), milliers(depot.rayon)),
                stocks: stocks
                    .into_iter()
                    .map(|(r, q)| {
                        let id = IdRessource(r);
                        (textes.nom_ressource(c, id), quantite(q, c.ressource(id).map(|t| t.unite)))
                    })
                    .collect(),
            }
        })
        .collect()
}

/// Panneau de l'affichage Logistique (à la création de l'interface).
pub(super) fn poser(commands: &mut Commands) {
    let e = panneau(
        commands,
        Node {
            position_type: PositionType::Absolute,
            left: px(16),
            bottom: px(BARRE + 12.0),
            width: px(600),
            ..default()
        },
        PanneauDe(Affichage::Logistique),
    );
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 6.0)).with_children(|i| {
            i.spawn(titre("Logistique", 26.0));
            i.spawn((ListeDepots, Node { flex_direction: FlexDirection::Column, row_gap: px(6), ..default() }));
            i.spawn(texte("Clic sur un dépôt : y aller", 17.0, DOUX));
        });
    });
}

/// Liste des dépôts, refaite quand ce qu'elle montre change ; clic sur un dépôt.
#[allow(clippy::too_many_arguments)]
pub(super) fn liste(
    mut commands: Commands,
    a: Res<Affichage>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    souris: Res<ButtonInput<MouseButton>>,
    mut vue: ResMut<VueRes>,
    mut suivi: ResMut<Suivi>,
    boutons: Query<(&BoutonDepot, &RelativeCursorPosition)>,
    contenu: Query<Entity, With<ListeDepots>>,
    mut faite: Local<Vec<LigneDepot>>,
) {
    if *a != Affichage::Logistique {
        return;
    }
    if souris.just_pressed(MouseButton::Left)
        && let Some((b, _)) = boutons.iter().find(|(_, r)| r.cursor_over())
        && let Some(v) = &mut vue.0
    {
        suivi.0 = None;
        v.centre = b.0;
        v.recaler();
    }
    let (Some(c), Some(textes), Some(v), Ok(e)) = (&state.0.catalogue, &sel.textes, &vue.0, contenu.single()) else {
        return;
    };
    let voulues = lignes(&state.0.depots, v.centre, c, textes);
    if *faite == voulues {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        if voulues.is_empty() {
            l.spawn(texte("Aucun dépôt connu.", 18.0, DOUX));
        }
        for d in &voulues {
            l.spawn((
                BoutonDepot(d.pos),
                RelativeCursorPosition::default(),
                Node {
                    width: percent(100),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::axes(px(8), px(4)),
                    border: UiRect::all(px(1)),
                    row_gap: px(2),
                    ..default()
                },
                BackgroundColor(CADRE),
                BorderColor::all(TRAIT),
            ))
            .with_children(|b| {
                b.spawn(texte(d.titre.clone(), 19.0, PAPIER));
                if d.stocks.is_empty() {
                    b.spawn(texte("vide", 17.0, DOUX));
                }
                for (nom, q) in &d.stocks {
                    b.spawn(Node { justify_content: JustifyContent::SpaceBetween, column_gap: px(12), ..default() })
                        .with_children(|r| {
                            r.spawn(texte(nom.clone(), 17.0, DOUX));
                            r.spawn(texte(q.clone(), 17.0, PAPIER));
                        });
                }
            });
        }
    });
    *faite = voulues;
}

/// Rayon de service des dépôts, tracé au sol, et leur centre (en Logistique et Construction).
pub(super) fn dessiner(
    a: Res<Affichage>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    mut gizmos: Gizmos,
) {
    if !matches!(*a, Affichage::Logistique | Affichage::Construction) || globe.actif() {
        return;
    }
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let couleur = CUIVRE.with_alpha(0.8);
    for d in &state.0.depots {
        let c = sol(v, relief, d.pos);
        gizmos.circle(Isometry3d::from_translation(c), d.rayon, couleur.with_alpha(0.45)).resolution(64);
        let x = (10.0 * v.echelle).max(3.0);
        gizmos.rect(Isometry3d::from_translation(c), Vec2::splat(2.0 * x), couleur);
        gizmos.line(c + Vec3::new(-x, -x, 0.0), c + Vec3::new(x, x, 0.0), couleur);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantites_et_distances() {
        assert_eq!(quantite(30_000.0, Some(UniteCompte::Litre)), "30\u{202f}000 L");
        assert_eq!(quantite(12.4, Some(UniteCompte::Kilogramme)), "12 kg");
        assert_eq!(quantite(1_234_567.0, Some(UniteCompte::Piece)), "1\u{202f}234\u{202f}567");
        assert_eq!(quantite(48.0, None), "48");
        assert_eq!(distance(10.0), "ici");
        assert_eq!(distance(347.0), "à 350 m");
        assert_eq!(distance(12_430.0), "à 12,4 km");
    }
}
