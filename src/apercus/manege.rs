//! Le manège : les modèles d'une liste à choisir, côte à côte dans une seule image, qui tournent tous. Chaque ligne en montre
//! une case ; une seule caméra les rend, éteinte quand rien ne se montre.
//!
//! Ici les modèles tournent, pas la caméra : elle les voit tous à la fois. Ce ne sont jamais des bâtiments, dont les
//! salissures bougeraient.

use std::collections::HashMap;
use std::f32::consts::TAU;

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{RenderTarget, ScalingMode};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;

use super::{ASPECT, Apercu, Genre, MARGE, REPOS, Sources, Sujet, VITESSE, cadre, monter, orbite};
use crate::charte::TRAIT;

/// Calque du manège : après ceux des studios.
const CALQUE: usize = 5;
/// Cases de l'image, et la hauteur de chacune (px) : deux fois celle des nœuds, l'interface s'agrandit jusqu'à 150 %.
const COLONNES: usize = 10;
const RANGS: usize = 10;
const HAUTEUR: f32 = 70.0;
/// Hauteur de la caméra au-dessus de l'horizon (rad), et son recul (cases).
const SITE: f32 = 0.45;
const RECUL: f32 = 50.0;
/// Une liste refaite cache ses lignes le temps d'une image : leurs modèles restent en place (s).
const GRACE: f32 = 0.5;

/// Aperçu d'une ligne de liste, sur `largeur` pixels : il tourne toujours.
pub(crate) fn tournante(sujet: Sujet, largeur: f32) -> impl Bundle {
    (Apercu { sujet, genre: Genre::Tournante }, cadre(largeur))
}

/// Caméra et lumière du manège.
#[derive(Component)]
pub(super) struct Oeil;
#[derive(Component)]
pub(super) struct Lampe;
/// Un modèle en place.
#[derive(Component)]
pub(super) struct Monture;

/// Où est un modèle, et comment il y tient.
#[derive(Debug, Clone, Copy)]
struct Place {
    case: usize,
    centre: Vec3,
    echelle: f32,
}

/// Un modèle qui tourne : son entité, sa place, et la dernière fois qu'on l'a montré (s).
struct EnPlace {
    racine: Entity,
    place: Place,
    vu: f32,
}

#[derive(Resource)]
pub(super) struct Manege {
    image: Handle<Image>,
    modeles: HashMap<Sujet, EnPlace>,
    azimut: f32,
}

impl Manege {
    /// La case de l'image où est ce modèle, s'il est en place.
    pub(super) fn image(&self, s: &Sujet) -> Option<ImageNode> {
        let case = self.modeles.get(s)?.place.case;
        let coin = Vec2::new((case % COLONNES) as f32 * ASPECT, (case / COLONNES) as f32) * HAUTEUR;
        let rect = Some(Rect::from_corners(coin, coin + Vec2::new(ASPECT, 1.0) * HAUTEUR));
        Some(ImageNode { rect, ..ImageNode::new(self.image.clone()) })
    }

    /// La première case libre.
    fn libre(&self) -> Option<usize> {
        (0..COLONNES * RANGS).find(|k| self.modeles.values().all(|m| m.place.case != *k))
    }
}

/// Droite et haut de l'image, dans le monde.
fn axes() -> (Vec3, Vec3) {
    let oeil = orbite(REPOS, SITE);
    let droite = Vec3::Z.cross(oeil).normalize();
    (droite, oeil.cross(droite))
}

impl Place {
    /// Le modèle de cette boîte tient dans la `case` à tout azimut.
    fn de(case: usize, boite: [Vec3; 2]) -> Place {
        let demi = (boite[1] - boite[0]) * 0.5;
        let rayon = demi.truncate().length().max(0.01);
        // Un objet plat s'y voit comme les autres : la caméra est la même pour tous.
        let haut = demi.z * SITE.cos() + rayon * SITE.sin();
        let echelle = (0.5 * ASPECT / rayon).min(0.5 / haut) / MARGE;
        Place { case, centre: (boite[0] + boite[1]) * 0.5, echelle }
    }

    /// Où se tient sa racine, tournée de `azimut` (rad).
    fn poser(&self, azimut: f32) -> Transform {
        let (droite, haut) = axes();
        let x = ((self.case % COLONNES) as f32 - (COLONNES - 1) as f32 * 0.5) * ASPECT;
        let y = (RANGS - 1) as f32 * 0.5 - (self.case / COLONNES) as f32;
        let rotation = Quat::from_rotation_z(azimut);
        let milieu = droite * x + haut * y;
        Transform {
            translation: milieu - rotation * (self.centre * self.echelle),
            rotation,
            scale: Vec3::splat(self.echelle),
        }
    }
}

/// Pose la caméra et la lumière, éteintes.
pub(super) fn poser(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let taille = Vec2::new(COLONNES as f32 * ASPECT, RANGS as f32);
    let pixels = (taille * HAUTEUR).round();
    let image =
        images.add(Image::new_target_texture(pixels.x as u32, pixels.y as u32, TextureFormat::Rgba8UnormSrgb, None));
    let oeil = orbite(REPOS, SITE);
    let calque = RenderLayers::layer(CALQUE);
    commands.spawn((
        Oeil,
        Camera3d::default(),
        // Avant les studios et la caméra du monde.
        Camera { order: -4, is_active: false, clear_color: ClearColorConfig::Custom(TRAIT), ..default() },
        RenderTarget::Image(image.clone().into()),
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed { width: taille.x, height: taille.y },
            near: 1.0,
            far: 2.0 * RECUL,
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_translation(oeil * RECUL).looking_at(Vec3::ZERO, Vec3::Z),
        Tonemapping::AcesFitted,
        Msaa::Sample4,
        AmbientLight { color: Color::srgb(0.75, 0.8, 0.95), brightness: 900.0, ..default() },
        calque.clone(),
    ));
    commands.spawn((
        Lampe,
        DirectionalLight { illuminance: 9000.0, color: Color::srgb(1.0, 0.95, 0.85), ..default() },
        Transform::default().looking_to(-orbite(REPOS + 0.7, 0.85), Vec3::Z),
        Visibility::Hidden,
        calque,
    ));
    commands.insert_resource(Manege { image, modeles: HashMap::new(), azimut: 0.0 });
}

/// Met en place les modèles des lignes qu'on voit, retire les autres, et les fait tourner.
#[allow(clippy::type_complexity)]
pub(super) fn tourner(
    mut commands: Commands,
    (temps, sources): (Res<Time>, Sources),
    mut manege: ResMut<Manege>,
    apercus: Query<(Entity, &Apercu, &ComputedNode, &InheritedVisibility, Has<ImageNode>)>,
    mut cameras: Query<&mut Camera, With<Oeil>>,
    mut lampes: Query<&mut Visibility, With<Lampe>>,
    mut montures: Query<&mut Transform, With<Monture>>,
) {
    let t = temps.elapsed_secs();
    let m = &mut *manege;
    let montrees = apercus
        .iter()
        .filter(|(_, a, noeud, visible, _)| a.genre == Genre::Tournante && visible.get() && noeud.size().x > 0.0);
    for (e, a, .., habille) in montrees {
        if !m.modeles.contains_key(&a.sujet) {
            let Some((case, modele)) = m.libre().zip(sources.montre(&a.sujet)) else { continue };
            let place = Place::de(case, modele.boite);
            let racine = commands.spawn((Monture, place.poser(m.azimut), Visibility::Inherited)).id();
            monter(&mut commands, racine, &RenderLayers::layer(CALQUE), modele.maillages);
            m.modeles.insert(a.sujet.clone(), EnPlace { racine, place, vu: t });
        }
        if let Some(x) = m.modeles.get_mut(&a.sujet) {
            x.vu = t;
        }
        if let Some(image) = m.image(&a.sujet).filter(|_| !habille) {
            commands.entity(e).try_insert(image);
        }
    }
    m.modeles.retain(|_, x| {
        let reste = t - x.vu <= GRACE;
        if !reste {
            commands.entity(x.racine).despawn();
        }
        reste
    });
    let actif = !m.modeles.is_empty();
    for mut c in cameras.iter_mut().filter(|c| c.is_active != actif) {
        c.is_active = actif;
    }
    for mut v in &mut lampes {
        v.set_if_neq(if actif { Visibility::Inherited } else { Visibility::Hidden });
    }
    m.azimut = (m.azimut + VITESSE * temps.delta_secs()) % TAU;
    for x in m.modeles.values() {
        if let Ok(mut place) = montures.get_mut(x.racine) {
            *place = x.place.poser(m.azimut);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un modèle posé de travers dans son repère, haut, long ou plat : il ne sort jamais de sa case, et la remplit.
    #[test]
    fn un_modele_tient_dans_sa_case_en_tournant() {
        let (droite, haut) = axes();
        let boites = [
            [Vec3::new(-0.4, -0.5, 0.0), Vec3::new(0.4, 0.5, 1.8)],
            [Vec3::new(2.0, -0.1, 0.0), Vec3::new(8.0, 0.1, 0.3)],
            [Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, 1.0, 0.02)],
        ];
        for (boite, case) in boites.into_iter().zip([0, 37, COLONNES * RANGS - 1]) {
            let place = Place::de(case, boite);
            let milieu = Vec2::new((case % COLONNES) as f32 - 4.5, 4.5 - (case / COLONNES) as f32);
            let mut loin = Vec2::ZERO;
            for k in 0..64 {
                let pose = place.poser(TAU * k as f32 / 64.0);
                for c in 0..8 {
                    let coin = |axe: usize| boite[c >> axe & 1][axe];
                    let p = pose.transform_point(Vec3::new(coin(0), coin(1), coin(2)));
                    let ecart = Vec2::new(p.dot(droite) - milieu.x * ASPECT, p.dot(haut) - milieu.y);
                    loin = loin.max(ecart.abs());
                }
            }
            assert!(loin.x <= 0.5 * ASPECT && loin.y <= 0.5, "{boite:?} : {loin}");
            assert!(loin.x > 0.4 * ASPECT || loin.y > 0.4, "{boite:?} : {loin}");
        }
    }
}
