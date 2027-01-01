//! Affichage Logistique (F3, G-03) : les dépôts reçus du serveur (`Depots`),
//! les plus proches du point visé d'abord, et ce qu'ils gardent en gros.
//! Un clic sur un dépôt y porte la caméra et ouvre son contenu ([`super::fenetre`]) ; son rayon de service est tracé au
//! sol (en Logistique et en Construction, où il dit ce qui est à portée).
//! Comme un inventaire d'entrepôts : la liste dit ce qu'il y a où. Une mairie en ruine y est dite telle, avec
//! un bouton qui met en main le chantier de sa reconstruction (B-02) ; un lieu sans sa garnison, fermé, avec ce
//! qui lui manque (LOCATIONS). En
//! tête, la recherche d'une ressource dans le monde entier ([`super::recherche`]) et les transports
//! ([`super::transports`]).

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::Remise;
use beta1_common::geo::Pos;
use beta1_common::protocol::DepotVue;

use super::defilement::{self, MARGE};
use super::{Affichage, BARRE, PanneauDe, Suivi, SurBarre, panneau};
use crate::app::{GlobeRes, SelectionRes, StateRes, VueRes, sol};
use crate::cargaison::{Contenu, Mots};
use crate::charte::*;
use crate::constructions::{Onglet, Outil, Pose, Prendre};
use crate::nombres::arrondi;
use crate::options::elements::Element;
use crate::terrain::Terrain;

/// Dépôts listés au plus.
const MAX_DEPOTS: usize = 8;

/// Contenu de la liste.
#[derive(Component)]
pub(super) struct ListeDepots;

/// Un dépôt de la liste : clic, la caméra y va.
#[derive(Component)]
pub(super) struct BoutonDepot(u32, Pos);

/// Bouton « Reconstruire » d'une mairie en ruine : là où se pose le chantier.
#[derive(Component)]
pub(super) struct BoutonReconstruire(Pos);

/// Une ligne de la liste : un dépôt, sa distance, ce qu'il garde en gros (`dit`) ; `ruine` : là où se pose le chantier d'une mairie en ruine ; `ferme` :
/// pourquoi rien n'y entre ni n'en sort.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LigneDepot {
    pub numero: u32,
    pub pos: Pos,
    pub titre: String,
    pub ferme: Option<String>,
    pub dit: String,
    pub ruine: Option<Pos>,
}

/// Ressources nommées d'un dépôt, les plus lourdes d'abord.
const NOMMEES: usize = 3;

/// Distance en mots : « ici », « à 350 m », « à 1,2 km », « à 5 842 km ».
pub(super) fn distance(d: f32) -> String {
    if d < 50.0 { "ici".to_owned() } else { format!("à {}", crate::commandement::distance(d)) }
}

/// Ce que garde un dépôt, en gros : « 42 t · gazole, rations de combat, eau potable et 12 autres ».
fn en_gros(d: &DepotVue, m: Mots) -> String {
    if let Some(f) = d.fosse {
        return crate::edifice::remplissage(f);
    }
    let contenu = Contenu::du_depot(d);
    let mut noms: Vec<(f32, String)> =
        contenu.totaux().into_iter().map(|(r, q)| (m.masse(&[(r, q)]), m.tuile(r, q).nom)).collect();
    if noms.is_empty() {
        return "vide".to_owned();
    }
    noms.sort_by(|a, b| b.0.total_cmp(&a.0));
    let autres = noms.len().saturating_sub(NOMMEES);
    let noms: Vec<String> = noms.into_iter().take(NOMMEES).map(|x| crate::textes::minuscule(&x.1)).collect();
    let autres = if autres > 0 { format!(" et {autres} autres") } else { String::new() };
    format!("{} kg · {}{autres}", arrondi(contenu.masse(m)), noms.join(", "))
}

/// Lignes de la liste : les dépôts les plus proches de `centre` d'abord. `decrire` : le nom d'un dépôt, et pourquoi il est fermé.
pub(super) fn lignes(
    depots: &[DepotVue],
    centre: Pos,
    m: Mots,
    decrire: impl Fn(&DepotVue) -> (String, Option<String>),
) -> Vec<LigneDepot> {
    let mut proches: Vec<(f32, &DepotVue)> = depots.iter().map(|d| (d.pos.distance(centre), d)).collect();
    proches.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.numero.cmp(&b.1.numero)));
    proches
        .into_iter()
        .take(MAX_DEPOTS)
        .map(|(d, depot)| {
            let (nom, ferme) = decrire(depot);
            LigneDepot {
                numero: depot.numero,
                pos: depot.pos,
                titre: format!("{nom} · {} · rayon {} m", distance(d), arrondi(depot.rayon)),
                ferme,
                dit: en_gros(depot, m),
                ruine: depot.ruine,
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
        (PanneauDe(Affichage::Logistique), Element::Logistique, SurBarre),
    );
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 6.0)).with_children(|i| {
            i.spawn(titre("Logistique", 26.0));
            let colonne = Node { flex_direction: FlexDirection::Column, row_gap: px(6), ..default() };
            i.spawn(super::recherche::champ());
            let listes = children![
                (super::recherche::ListeRecherche, colonne.clone()),
                (super::transports::ListeTransports, colonne.clone()),
                (ListeDepots, colonne.clone())
            ];
            defilement::poser(i, e, colonne, listes);
            i.spawn(texte("Clic sur un transport, un flux, un dépôt ou un endroit : y aller", 17.0, DOUX));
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
    (mut suivi, mut fenetre): (ResMut<Suivi>, ResMut<super::fenetre::Fenetre>),
    boutons: Query<(&BoutonDepot, &RelativeCursorPosition)>,
    contenu: Query<Entity, With<ListeDepots>>,
    lieux: Res<crate::carte_lieux::CarteLieux>,
    mut faite: Local<Vec<LigneDepot>>,
) {
    if *a != Affichage::Logistique {
        return;
    }
    if souris.just_pressed(MouseButton::Left)
        && let Some((b, _)) = boutons.iter().find(|(_, r)| r.cursor_over())
        && vue.0.is_some()
    {
        suivi.0 = None;
        viser.write(crate::app::Viser::centre(b.1));
        fenetre.ouverte = Some(crate::contenu::Quoi::Depot(b.0));
    }
    let (Some(c), Some(textes), Some(v), Ok(e)) = (&state.0.catalogue, &sel.textes, &vue.0, contenu.single()) else {
        return;
    };
    let mots = Mots { catalogue: Some(c), textes };
    let decrire = |d: &DepotVue| (lieux.nom_depot(d), lieux.ferme(&state.0, textes, d));
    let voulues = lignes(&state.0.depots, v.centre, mots, decrire);
    if *faite == voulues {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        if voulues.is_empty() {
            l.spawn(texte("Aucun dépôt connu.", 18.0, DOUX));
        }
        for d in &voulues {
            // Les deux boutons d'une mairie en ruine mènent au même endroit.
            l.spawn((
                BoutonDepot(d.numero, d.ruine.unwrap_or(d.pos)),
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
                if !d.dit.is_empty() {
                    b.spawn(texte(d.dit.clone(), 17.0, DOUX));
                }
            });
        }
    });
    *faite = voulues;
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
    fn distances() {
        assert_eq!(distance(10.0), "ici");
        assert_eq!(distance(347.0), "à 350 m");
        assert_eq!(distance(1_240.0), "à 1,2 km");
        assert_eq!(distance(5_842_000.0), "à 5\u{202f}842 km");
    }
}
