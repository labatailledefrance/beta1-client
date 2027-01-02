//! Repos de l'occlusion ambiante (E-01) : sur la carte et le globe, rien de ce qu'elle assombrit ne se voit, et elle se
//! calculerait quand même sur toute l'image.
//!
//! Retirer son composant de la caméra referait les pipelines de tous les matériaux, qui disparaîtraient le temps de se
//! compiler, à l'aller comme au retour. Ici, rien ne change pour eux : ils lisent à la place une image blanche (aucune
//! occlusion), et les trois calculs de l'effet n'ont pas lieu.
//!
//! Analogie : un service mis en maintenance derrière une réponse en cache ; ses clients ne voient pas la bascule.

use bevy::pbr::{ScreenSpaceAmbientOcclusionResources, SsaoBindGroups, prepare_mesh_view_bind_groups};
use bevy::prelude::*;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::{
    TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::texture::CachedTexture;
use bevy::render::{Render, RenderApp, RenderSystems};

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::relief::VISIBLE;

/// Sur la caméra du monde : l'occlusion ambiante se repose.
#[derive(Component, Debug, Clone, Copy, PartialEq, ExtractComponent)]
#[extract_app(RenderApp)]
struct Repos(bool);

/// Repose l'occlusion ambiante sur le globe et sur la carte : à cette distance, celle-ci couvre déjà tout le relief, et rien
/// ne change à l'écran. Que l'effet soit allumé ou non : sans lui, rien ne lit ce composant.
fn reposer(
    (vue, globe): (Res<VueRes>, Res<GlobeRes>),
    fenetres: Query<&Window>,
    mut cameras: Query<(Entity, Option<&mut Repos>), With<CameraPrincipale>>,
    mut commands: Commands,
) {
    let Ok((camera, repos)) = cameras.single_mut() else { return };
    let hauteur = fenetres.single().map_or(720.0, Window::height);
    let voulu = Repos(globe.actif() || vue.0.as_ref().is_some_and(|v| v.distance(hauteur) > VISIBLE));
    match repos {
        Some(mut r) => {
            r.set_if_neq(voulu);
        }
        None => {
            commands.entity(camera).insert(voulu);
        }
    }
}

/// Un pixel sans occlusion, dans les deux formats que Bevy donne à l'effet.
fn blanc(format: TextureFormat) -> Option<&'static [u8]> {
    match format {
        // 1 en virgule flottante, sur 16 et 32 bits.
        TextureFormat::R16Float => Some(&[0x00, 0x3c]),
        TextureFormat::R32Float => Some(&[0x00, 0x00, 0x80, 0x3f]),
        _ => None,
    }
}

/// Donne aux matériaux une image blanche à la place de l'occlusion au repos ; gardée tant que l'écran ne change pas.
fn blanchir(
    mut vues: Query<(&Repos, &mut ScreenSpaceAmbientOcclusionResources)>,
    (dev, file): (Res<RenderDevice>, Res<RenderQueue>),
    mut blanche: Local<Option<CachedTexture>>,
) {
    for (_, mut r) in vues.iter_mut().filter(|(repos, _)| repos.0) {
        let effet = &r.screen_space_ambient_occlusion_texture.texture;
        let (size, format) = (effet.size(), effet.format());
        if blanche.as_ref().is_none_or(|b| b.texture.size() != size || b.texture.format() != format) {
            let Some(pixel) = blanc(format) else { continue };
            let desc = TextureDescriptor {
                label: Some("sans_occlusion"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                // Bevy prépare aussi les calculs qui n'auront pas lieu : elle doit pouvoir y servir.
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            };
            let pixels = pixel.repeat((size.width * size.height) as usize);
            let texture = dev.create_texture_with_data(&file, &desc, TextureDataOrder::default(), &pixels);
            let default_view = texture.create_view(&TextureViewDescriptor::default());
            *blanche = Some(CachedTexture { texture, default_view });
        }
        if let Some(b) = &*blanche {
            r.screen_space_ambient_occlusion_texture = b.clone();
        }
    }
}

/// Sans leurs liaisons, que Bevy refait à chaque image, les calculs de l'effet n'ont pas lieu.
fn arreter(mut commands: Commands, vues: Query<(Entity, &Repos), With<SsaoBindGroups>>) {
    for (e, _) in vues.iter().filter(|(_, repos)| repos.0) {
        commands.entity(e).remove::<SsaoBindGroups>();
    }
}

pub(crate) struct OcclusionPlugin;

impl Plugin for OcclusionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtractComponentPlugin::<Repos>::default()).add_systems(PostUpdate, reposer);
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.add_systems(
            Render,
            (
                blanchir.in_set(RenderSystems::PrepareBindGroups).before(prepare_mesh_view_bind_groups),
                arreter.after(RenderSystems::Prepare).before(RenderSystems::Render),
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_pixel_blanc_vaut_un() {
        assert_eq!(blanc(TextureFormat::R32Float), Some(&1.0f32.to_le_bytes()[..]));
        // Signe, cinq bits d'exposant (biais de 15), dix de fraction.
        assert_eq!(blanc(TextureFormat::R16Float), Some(&(15u16 << 10).to_le_bytes()[..]));
        assert_eq!(blanc(TextureFormat::Rgba8Unorm), None);
    }
}
