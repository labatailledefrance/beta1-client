//! Mobilier et panneaux des rues à l'écran (G-06, C-09) : ce que [`crate::routes::mobilier`] a semé en
//! décodant chaque tile, posé près de la caméra seulement, par morceaux de 125 m comme les arbres ; ses lampes
//! avec lui, que [`crate::lumieres`] allume la nuit (G-04).
//! Décor pur : rien n'en dépend, et un cratère, un fossé ou un talus l'emporte avec la chaussée.

use std::collections::HashMap;

use beta1_common::affichage::mobilier::Element;
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::CratereVue;
use bevy::prelude::*;

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::arbres::{MORCEAUX, centre_morceau, morceau};
use crate::constructions::ModelesConstructions;
use crate::options::Graphismes;
use crate::relief;
use crate::routes::mobilier::Pose;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Un morceau posé ne s'en va qu'un peu plus loin qu'il n'est venu (m).
const RETOUR: f32 = 60.0;
/// Du centre d'une tile à son coin, au plus (m).
const DEMI_DIAGONALE: f32 = 708.0;
/// Libre autour d'un cratère (m) : le bourrelet.
const BOURRELET: f32 = 1.0;

/// Morceaux posés.
#[derive(Resource, Default)]
struct Poses {
    morceaux: HashMap<(TileId, usize), Morceau>,
    /// Versions des cratères et des constructions qu'ils montrent.
    version: (u64, u64),
}

/// Lampe d'un élément posé : sa tile, et le flux (lm) qu'elle donne à la nuit tombée.
#[derive(Component)]
pub(crate) struct Lampe {
    pub(crate) tile: TileId,
    pub(crate) flux: f32,
}

/// Éclairement au pied d'une lampe (lx), à l'échelle des lumières du monde ([`crate::ciel::LUX_LUNE`]).
const LUX_AU_PIED: f32 = 3500.0;

/// Flux (lm) d'une lampe à `hauteur` m du sol, qui donne [`LUX_AU_PIED`] à son pied.
pub(crate) fn flux(hauteur: f32) -> f32 {
    LUX_AU_PIED * 4.0 * std::f32::consts::PI * hauteur * hauteur
}

/// La lampe d'un élément posé, éteinte, s'il en a une.
fn lampe(tile: TileId, p: &Pose, e: &Element) -> Option<(Lampe, PointLight, Transform)> {
    let (place, l) = p.lampe(e)?;
    let (hauteur, rayon) = (l.hauteur as f32 / 1000.0, l.rayon as f32 / 1000.0);
    let [r, v, b] = l.couleur;
    let lumiere = PointLight {
        color: Color::srgb_u8(r, v, b),
        intensity: 0.0,
        range: hauteur.hypot(rayon),
        radius: 0.1,
        ..default()
    };
    Some((Lampe { tile, flux: flux(hauteur) }, lumiere, Transform::from_translation(place.into())))
}

struct Morceau {
    racine: Entity,
    /// Éléments qu'un cratère ou un terrassement a emportés.
    emportes: usize,
}

/// Mobilier des rues à l'écran.
pub struct MobilierPlugin;

impl Plugin for MobilierPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Poses>().add_systems(Update, poser.in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Un cratère a emporté cet élément.
pub(crate) fn emporte(p: &Pose, crateres: &[CratereVue]) -> bool {
    let [x, y, _] = p.pied;
    crateres.iter().any(|c| (c.local[0] - x).hypot(c.local[1] - y) < c.rayon + BOURRELET)
}

/// Éléments du morceau `k` d'une tile.
fn du_morceau(poses: &[Pose], k: usize) -> impl Iterator<Item = &Pose> {
    poses.iter().filter(move |p| morceau([p.pied[0], p.pied[1]]) == k)
}

/// Pose les éléments debout d'un morceau de la tile `tile`, et leurs lampes, sous une racine.
fn poser_morceau<'a>(
    commands: &mut Commands,
    modeles: &ModelesConstructions,
    mobilier: &[Element],
    debout: impl Iterator<Item = &'a Pose>,
    (tile, origine): (TileId, Vec3),
) -> Entity {
    let racine = commands.spawn((Transform::from_translation(origine), Visibility::Inherited)).id();
    for p in debout {
        let Some(e) = mobilier.get(usize::from(p.element)) else { continue };
        let place = Transform::from_translation(p.pied.into()).with_rotation(Quat::from_rotation_z(p.cap));
        modeles.poser_modele(commands, racine, &e.modele, place);
        if let Some(l) = lampe(tile, p, e) {
            commands.spawn((l, ChildOf(racine)));
        }
    }
    racine
}

/// Pose le mobilier des morceaux proches de la caméra, un nouveau par image ; le suit quand l'origine du rendu est
/// recalée (C-01) ; le cache sous la carte et le globe ; le retire au loin, ou là où un cratère ou un
/// terrassement l'a emporté.
fn poser(
    mut commands: Commands,
    mut poses: ResMut<Poses>,
    (etat, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    (modeles, graphismes): (Res<ModelesConstructions>, Res<Graphismes>),
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut places: Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
) {
    let (Some(a), Some(v), Ok(camera)) = (&etat.0.affichage, &vue.0, cameras.single()) else { return };
    if !modeles.prets() {
        return;
    }
    let visible = !globe.actif() && v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= relief::VISIBLE;
    let portee = graphismes.mobilier_m() as f32;
    let origine = |t: TileId| Vec2::from(v.monde(Pos { tile: t, local: [0.0, 0.0] })).extend(0.0);
    let distance = |t: TileId, k: usize| {
        let centre = centre_morceau(k);
        let z = terrain.sol(t).map_or(0.0, |s| s.altitude(centre));
        camera.translation.distance(origine(t) + Vec3::new(centre[0], centre[1], z))
    };
    let perdu = |t: TileId, p: &Pose| {
        let crateres = etat.0.coupures.get(&t).map_or(&[][..], |c| &c.crateres[..]);
        emporte(p, crateres) || terrain.remuee(Pos { tile: t, local: [p.pied[0], p.pied[1]] })
    };

    let version = (etat.0.version_coupures, etat.0.version_constructions);
    let change = std::mem::replace(&mut poses.version, version) != version;
    poses.morceaux.retain(|&(t, k), m| {
        let garde = terrain.mobilier(t).is_some_and(|liste| {
            let emportes = |p: &&Pose| perdu(t, p);
            (!change || du_morceau(liste, k).filter(emportes).count() == m.emportes)
                && portee > 0.0
                && (!visible || distance(t, k) < portee + RETOUR)
        });
        if !garde {
            commands.entity(m.racine).despawn();
        }
        garde
    });
    for (&(t, _), m) in &poses.morceaux {
        let Ok((mut place, mut vis)) = places.get_mut(m.racine) else { continue };
        place.set_if_neq(Transform::from_translation(origine(t)));
        vis.set_if_neq(if visible { Visibility::Inherited } else { Visibility::Hidden });
    }
    if !visible || portee == 0.0 {
        return;
    }
    // Le plus proche d'abord.
    let proche = |t: &TileId| origine(*t).xy().distance(camera.translation.xy()) < portee + DEMI_DIAGONALE;
    let absents = terrain.meublees().filter(proche).flat_map(|t| (0..MORCEAUX).map(move |k| (t, k)));
    let a_poser = absents.filter(|c| !poses.morceaux.contains_key(c)).map(|c| (distance(c.0, c.1), c));
    let Some((_, (t, k))) = a_poser.filter(|x| x.0 < portee).min_by(|a, b| a.0.total_cmp(&b.0)) else { return };
    let Some(liste) = terrain.mobilier(t) else { return };
    let (perdus, debout): (Vec<&Pose>, Vec<&Pose>) = du_morceau(liste, k).partition(|p| perdu(t, p));
    let racine = poser_morceau(&mut commands, &modeles, a.mobilier(), debout.into_iter(), (t, origine(t)));
    poses.morceaux.insert((t, k), Morceau { racine, emportes: perdus.len() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_lampe_est_au_bout_de_sa_crosse() {
        use beta1_common::affichage::mobilier::{Lumiere, Place};
        let lumiere = Lumiere { hauteur: 8_000, avance: 1_500, rayon: 6_000, couleur: [255, 219, 168] };
        let place = Place::Rue { ecart: 30_000, largeur_min: 0, deux_cotes: 9_000, importance: 5 };
        let e = |lumiere| Element {
            id: "lampadaire".into(),
            modele: "lampadaire".into(),
            face: 90,
            recul: 1_000,
            part: 100,
            place,
            lumiere,
        };
        let tile = TileId { ix: 146, iy: 6837 };
        // Le côté +Y du modèle vers la rue, elle-même au nord : son cap est nul.
        let p = Pose { element: 0, pied: [10.0, 20.0, 30.0], cap: 0.0 };
        let (l, lumiere, t) = lampe(tile, &p, &e(Some(lumiere))).unwrap();
        assert!(t.translation.distance(Vec3::new(10.0, 21.5, 38.0)) < 1e-3, "{:?}", t.translation);
        assert_eq!((l.tile, lumiere.intensity, lumiere.range), (tile, 0.0, 10.0), "éteinte jusqu'à la nuit");
        assert!(lampe(tile, &p, &e(None)).is_none());
    }

    #[test]
    fn un_cratere_emporte_son_mobilier() {
        let p = |x: f32, y: f32| Pose { element: 0, pied: [x, y, 10.0], cap: 0.0 };
        let liste = [p(-400.0, -400.0), p(10.0, 10.0), p(14.0, 10.0), p(100.0, 100.0)];
        let k = morceau([10.0, 10.0]);
        assert_eq!(du_morceau(&liste, k).count(), 3);
        let crateres = [CratereVue { local: [8.0, 10.0], rayon: 4.0, coupe: true }];
        assert_eq!(du_morceau(&liste, k).filter(|p| emporte(p, &crateres)).count(), 1);
    }
}
