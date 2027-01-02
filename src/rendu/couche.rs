//! Couche plate : une image posée à plat sur le territoire ou drapée sur le globe (carte, population, densités).

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use super::{CALQUE_SANS_REFLET, MatPlat};

/// Une couche plate : entité, image, matériau.
pub(crate) struct Couche {
    pub(crate) entite: Entity,
    pub(crate) image: Handle<Image>,
    pub(crate) materiau: Handle<MatPlat>,
}

/// Carré unité (1 × 1 m dans le plan XY, tourné vers +Z), partagé par les couches à plat.
#[derive(Resource)]
pub(crate) struct Quad(pub(crate) Handle<Mesh>);

/// Image RGBA (sRGB) d'une couche.
pub(crate) fn image(largeur: u32, hauteur: u32, px: Vec<u8>, garder: bool) -> Image {
    let usage = if garder {
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD
    } else {
        // Envoyée au GPU puis oubliée côté CPU.
        RenderAssetUsages::RENDER_WORLD
    };
    let mut img = Image::new(
        Extent3d { width: largeur, height: hauteur, depth_or_array_layers: 1 },
        TextureDimension::D2,
        px,
        TextureFormat::Rgba8UnormSrgb,
        usage,
    );
    img.sampler = ImageSampler::nearest();
    img
}

/// Crée une couche plate (cachée jusqu'à ce que `placer_couches` la pose).
pub(crate) fn couche(
    commands: &mut Commands,
    quad: &Quad,
    mats: &mut Assets<MatPlat>,
    image: Handle<Image>,
    ordre: f32,
) -> Couche {
    let materiau = mats.add(MatPlat::new(image.clone(), ordre));
    let entite = commands
        .spawn((
            Mesh3d(quad.0.clone()),
            MeshMaterial3d(materiau.clone()),
            Transform::default(),
            Visibility::Hidden,
            RenderLayers::layer(CALQUE_SANS_REFLET),
        ))
        .id();
    Couche { entite, image, materiau }
}

/// Oublie une couche : entité et image.
pub(crate) fn oublier(commands: &mut Commands, images: &mut Assets<Image>, c: Couche) {
    commands.entity(c.entite).despawn();
    images.remove(&c.image);
}

/// Donne à une couche cette opacité (0 à 1), si elle ne l'a pas.
pub(crate) fn opacite(mats: &mut Assets<MatPlat>, c: &Couche, x: f32) {
    if mats.get(&c.materiau).is_some_and(|m| m.reglage.x != x)
        && let Some(mut m) = mats.get_mut(&c.materiau)
    {
        m.reglage.x = x;
    }
}
