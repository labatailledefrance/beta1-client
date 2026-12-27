//! Affichage Logistique (F3, G-03) : les dépôts reçus du serveur (`Depots`),
//! les plus proches du point visé d'abord, avec leurs stocks aux noms exacts de
//! RESOURCES.md (textes `ressource-<id>`), leurs colis (D-05) et à l'unité de compte du catalogue.
//! Un clic sur un dépôt y porte la caméra ; son rayon de service est tracé au
//! sol (en Logistique et en Construction, où il dit ce qui est à portée).
//! Comme un inventaire d'entrepôts : la liste dit ce qu'il y a où. Une mairie en ruine y est dite telle, avec
//! un bouton qui met en main le chantier de sa reconstruction (B-02) ; un lieu sans sa garnison, fermé, avec ce
//! qui lui manque (LOCATIONS). Au-dessus des dépôts, les usines et les raffineries tenues ([`super::production`]) ; en
//! tête, la recherche d'une ressource dans le monde entier ([`super::recherche`]) et les transports
//! ([`super::transports`]).

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::{Catalogue, IdRessource, Remise};
use beta1_common::geo::Pos;
use beta1_common::protocol::{DepotVue, FosseVue};

use super::cargaison::{Deplies, Noeuds, arbre, bouton, signe};
use super::defilement::{self, MARGE};
use super::{Affichage, BARRE, PanneauDe, Suivi, panneau};
use crate::apercus::{Sujet, vignette};
use crate::app::{GlobeRes, SelectionRes, StateRes, VueRes, sol};
use crate::cargaison::{Contenu, Ligne, Mots, Porteur, Ressource};
use crate::charte::*;
use crate::constructions::{Onglet, Outil, Pose, Prendre};
use crate::nombres::arrondi;
use crate::terrain::Terrain;

/// Dépôts listés au plus.
const MAX_DEPOTS: usize = 8;

/// Contenu de la liste.
#[derive(Component)]
pub(super) struct ListeDepots;

/// Un dépôt de la liste : clic, la caméra y va.
#[derive(Component)]
pub(super) struct BoutonDepot(Pos);

/// Bouton « Reconstruire » d'une mairie en ruine : là où se pose le chantier.
#[derive(Component)]
pub(super) struct BoutonReconstruire(Pos);

/// Une ligne de la liste : un dépôt, sa distance, ce que contient une fosse commune, ses stocks puis ses
/// conteneurs, qui se déplient (D-05) ; `ruine` : là où se pose le chantier d'une mairie en ruine ; `ferme` :
/// pourquoi rien n'y entre ni n'en sort.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LigneDepot {
    pub numero: u32,
    pub pos: Pos,
    pub titre: String,
    pub ferme: Option<String>,
    pub fosse: Option<String>,
    pub ruine: Option<Pos>,
    pub stocks: Vec<Ressource>,
    pub conteneurs: Vec<Ligne>,
}

/// Largeur du modèle d'un stock (px).
const VIGNETTE: f32 = 64.0;

/// Distance en mots : « ici », « à 350 m », « à 1,2 km », « à 5 842 km ».
pub(super) fn distance(d: f32) -> String {
    if d < 50.0 { "ici".to_owned() } else { format!("à {}", crate::commandement::distance(d)) }
}

/// Remplissage d'une fosse commune : « 312 corps sur 500 », « 500 corps : pleine ».
fn fosse(f: FosseVue) -> String {
    let corps = arrondi(f.corps as f32);
    if f.corps >= f.capacite {
        format!("{corps} corps : pleine")
    } else {
        format!("{corps} corps sur {}", arrondi(f.capacite as f32))
    }
}

/// Lignes de la liste : les dépôts les plus proches de `centre` d'abord, stocks
/// dans l'ordre du catalogue, vides omis, conteneurs compris. `decrire` : le nom d'un dépôt, et pourquoi il est fermé.
pub(super) fn lignes(
    depots: &[DepotVue],
    centre: Pos,
    m: Mots,
    deplies: &Deplies,
    decrire: impl Fn(&DepotVue) -> (String, Option<String>),
) -> Vec<LigneDepot> {
    let mut proches: Vec<(f32, &DepotVue)> = depots.iter().map(|d| (d.pos.distance(centre), d)).collect();
    proches.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.numero.cmp(&b.1.numero)));
    proches
        .into_iter()
        .take(MAX_DEPOTS)
        .map(|(d, depot)| {
            let (nom, ferme) = decrire(depot);
            let (contenu, ouvert) = (Contenu::du_depot(depot), deplies.de(Porteur::Depot(depot.numero)));
            LigneDepot {
                numero: depot.numero,
                pos: depot.pos,
                titre: format!("{nom} · {} · rayon {} m", distance(d), arrondi(depot.rayon)),
                ferme,
                fosse: depot.fosse.map(fosse),
                ruine: depot.ruine,
                stocks: contenu.ressources(m, &ouvert),
                conteneurs: contenu.pleins(m, &ouvert),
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
            bottom: px(BARRE + MARGE),
            width: px(600),
            ..default()
        },
        PanneauDe(Affichage::Logistique),
    );
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 6.0)).with_children(|i| {
            i.spawn(titre("Logistique", 26.0));
            let colonne = Node { flex_direction: FlexDirection::Column, row_gap: px(6), ..default() };
            i.spawn(super::recherche::champ());
            let listes = children![
                (super::recherche::ListeRecherche, colonne.clone()),
                (super::transports::ListeTransports, colonne.clone()),
                (super::production::ListeSites, colonne.clone()),
                (ListeDepots, colonne.clone())
            ];
            defilement::poser(i, e, colonne, listes);
            i.spawn(texte(
                "Clic sur un transport, un flux, un dépôt ou un endroit : y aller · « + » : le détail",
                17.0,
                DOUX,
            ));
        });
    });
}

/// Clic sur « Reconstruire » : l'affichage Construction s'ouvre devant la mairie en ruine, le chantier de sa
/// reconstruction en main.
pub(super) fn reconstruire(
    state: Res<StateRes>,
    souris: Res<ButtonInput<MouseButton>>,
    mut a: ResMut<Affichage>,
    mut prendre: MessageWriter<Prendre>,
    (mut suivi, mut viser): (ResMut<Suivi>, MessageWriter<crate::app::Viser>),
    mut boutons: Query<(&BoutonReconstruire, &RelativeCursorPosition, &mut BackgroundColor)>,
) {
    if *a != Affichage::Logistique {
        return;
    }
    let mut ruine = None;
    for (b, r, mut fond) in &mut boutons {
        let dessus = r.cursor_over();
        fond.set_if_neq(BackgroundColor(if dessus { ACTIF } else { CADRE }));
        if dessus && souris.just_pressed(MouseButton::Left) {
            ruine = Some(b.0);
        }
    }
    let types = state.0.catalogue.iter().flat_map(|c| c.constructions());
    let chantier = types.enumerate().find(|(_, t)| t.remise == Some(Remise::Mairie));
    let (Some(p), Some((genre, t))) = (ruine, chantier) else { return };
    suivi.0 = None;
    viser.write(crate::app::Viser::centre(p));
    prendre.write(Prendre::Onglet(Onglet::Categorie(t.categorie), Outil::Element(genre as u16)));
    *a = Affichage::Construction;
}

/// Ligne d'une mairie en ruine, et le bouton qui la rebâtit.
fn en_ruine(b: &mut ChildSpawnerCommands, porte: Pos) {
    b.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|l| {
        l.spawn(texte("En ruine : rien n'y entre, rien n'en sort", 17.0, CUIVRE));
        l.spawn((
            BoutonReconstruire(porte),
            RelativeCursorPosition::default(),
            Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..default() },
            BackgroundColor(CADRE),
            BorderColor::all(TRAIT),
            children![texte("Reconstruire", 17.0, PAPIER)],
        ));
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
    (vue, mut viser): (Res<VueRes>, MessageWriter<crate::app::Viser>),
    mut suivi: ResMut<Suivi>,
    boutons: Query<(&BoutonDepot, &RelativeCursorPosition)>,
    contenu: Query<Entity, With<ListeDepots>>,
    (deplies, noeuds): (Res<Deplies>, Noeuds),
    lieux: Res<crate::carte_lieux::CarteLieux>,
    mut faite: Local<Vec<LigneDepot>>,
) {
    if *a != Affichage::Logistique {
        return;
    }
    if souris.just_pressed(MouseButton::Left)
        && !noeuds.survoles()
        && let Some((b, _)) = boutons.iter().find(|(_, r)| r.cursor_over())
        && vue.0.is_some()
    {
        suivi.0 = None;
        viser.write(crate::app::Viser::centre(b.0));
    }
    let (Some(c), Some(textes), Some(v), Ok(e)) = (&state.0.catalogue, &sel.textes, &vue.0, contenu.single()) else {
        return;
    };
    let mots = Mots { catalogue: Some(c), textes };
    let decrire = |d: &DepotVue| (lieux.nom_depot(d), lieux.ferme(&state.0, textes, d));
    let voulues = lignes(&state.0.depots, v.centre, mots, &deplies, decrire);
    if *faite == voulues {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        if voulues.is_empty() {
            l.spawn(texte("Aucun dépôt connu.", 18.0, DOUX));
        }
        for d in &voulues {
            let porteur = Porteur::Depot(d.numero);
            // Les deux boutons d'une mairie en ruine mènent au même endroit.
            l.spawn((
                BoutonDepot(d.ruine.unwrap_or(d.pos)),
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
                if let Some(f) = &d.ferme {
                    b.spawn(texte(f.clone(), 17.0, CUIVRE));
                }
                if let Some(porte) = d.ruine {
                    en_ruine(b, porte);
                }
                if let Some(f) = &d.fosse {
                    b.spawn(texte(f.clone(), 17.0, PAPIER));
                } else if d.stocks.is_empty() && d.conteneurs.is_empty() {
                    b.spawn(texte("vide", 17.0, DOUX));
                }
                b.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: percent(2), row_gap: px(4), ..default() })
                    .with_children(|g| {
                        for s in &d.stocks {
                            stock(g, c, state.0.affichage.as_ref(), porteur, s);
                        }
                    });
                arbre(b, porteur, &d.conteneurs);
            });
        }
    });
    *faite = voulues;
}

/// Un stock d'un dépôt, sur une demi-largeur : ce à quoi il ressemble, son nom, sa quantité ; déplié, ce qu'il y en a
/// sous chaque forme.
fn stock(
    g: &mut ChildSpawnerCommands,
    c: &Catalogue,
    affichage: Option<&beta1_common::affichage::Affichage>,
    porteur: Porteur,
    (ressource, lignes): &Ressource,
) {
    let (id, Some((tete, formes))) = (IdRessource(*ressource), lignes.split_first()) else { return };
    // Le modèle tourne quand le curseur est sur le stock.
    let rangee = Node { width: percent(49), column_gap: px(8), align_items: AlignItems::Center, ..default() };
    let mut e = g.spawn((rangee, RelativeCursorPosition::default()));
    if let Some(b) = bouton(porteur, tete) {
        e.insert(b);
    }
    e.with_children(|r| {
        if let Some(s) = Sujet::ressource(c, affichage, id) {
            r.spawn(vignette(s, VIGNETTE));
        } else if let Some(t) = c.ressource(id) {
            r.spawn(crate::icones::noeud("ressources", &t.id, 32.0));
        }
        r.spawn(Node { flex_direction: FlexDirection::Column, flex_shrink: 1.0, ..default() }).with_children(|t| {
            let nom = if tete.noeud.is_some() { format!("{} {}", signe(tete), tete.nom) } else { tete.nom.clone() };
            t.spawn(texte(nom, 17.0, DOUX));
            t.spawn(texte(tete.quantite.clone(), 17.0, PAPIER));
            arbre(t, porteur, formes);
        });
    });
}

/// Rayon de service des dépôts, tracé au sol, et leur centre : en Logistique et
/// Construction, et partout quand la couche « Dépôts » est allumée (C-02).
#[allow(clippy::too_many_arguments)]
pub(super) fn dessiner(
    a: Res<Affichage>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    calques: Res<crate::calques::Calques>,
    pose: Res<Pose>,
    mut gizmos: Gizmos,
) {
    let couche = calques.montre(crate::calques::Couche::Depots);
    if !(couche || matches!(*a, Affichage::Logistique | Affichage::Construction)) || globe.actif() {
        return;
    }
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let couleur = CUIVRE.with_alpha(0.8);
    // Autour de la vue, le cercle suit le sol ; plus loin, sa pente ne se voit pas.
    let suivi = |d: &DepotVue| relief.is_some() && v.centre.distance(d.pos) < d.rayon + 3.0 * v.distance(f.height());
    for d in &state.0.depots {
        let c = sol(v, relief, d.pos);
        let x = (10.0 * v.echelle).max(3.0);
        if d.ferme {
            // Barré d'une croix, sans rayon : rien ne s'y prend.
            gizmos.line(c + Vec3::new(-x, x, 0.0), c + Vec3::new(x, -x, 0.0), couleur);
        } else if suivi(d) {
            super::monde::cercle_au_sol(&mut gizmos, v, relief, d.pos, d.rayon, couleur.with_alpha(0.45));
        } else {
            gizmos.circle(Isometry3d::from_translation(c), d.rayon, couleur.with_alpha(0.45)).resolution(64);
        }
        gizmos.rect(Isometry3d::from_translation(c), Vec2::splat(2.0 * x), couleur);
        gizmos.line(c + Vec3::new(-x, -x, 0.0), c + Vec3::new(x, x, 0.0), couleur);
    }
    // Celui des dépôts en main, avant de les poser.
    let Some(c) = &state.0.catalogue else { return };
    for p in pose.montres() {
        if let Some(rayon) = c.constructions().get(usize::from(p.genre)).and_then(|t| t.depot) {
            super::monde::cercle_au_sol(&mut gizmos, v, relief, p.pos, rayon, AMI);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remplissage_d_une_fosse() {
        assert_eq!(fosse(FosseVue { corps: 312, capacite: 500 }), "312 corps sur 500");
        assert_eq!(fosse(FosseVue { corps: 500, capacite: 500 }), "500 corps : pleine");
    }

    #[test]
    fn distances() {
        assert_eq!(distance(10.0), "ici");
        assert_eq!(distance(347.0), "à 350 m");
        assert_eq!(distance(1_240.0), "à 1,2 km");
        assert_eq!(distance(5_842_000.0), "à 5\u{202f}842 km");
    }
}
