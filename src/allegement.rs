//! Rendu allégé, pour une machine sans carte graphique : ce que les options « Matières des surfaces » et « Résolution du
//! monde » changent hors des shaders.
//!
//! - **Surfaces unies** ([`unir`]) : les shaders des matériaux se compilent avec `UNIES`. Une teinte par surface, aucune
//!   texture de matière, une lumière simple (`effets.wesl`).
//! - **Résolution du monde** ([`Echelle`]) : le monde se dessine dans le coin de l'image, et la passe pixel art
//!   ([`crate::pixel`]) l'étend à tout l'écran. L'interface vient après, à la résolution de l'écran.
//! - **Prépasse** ([`prepasse`]) : elle dessine toute la géométrie une fois de plus pour épargner des pixels coûteux.
//!   Quand ils ne le sont plus et que rien d'autre ne la lit, elle s'en va.

use bevy::camera::{Camera3dDepthTextureUsage, MainPassResolutionOverride};
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_resource::{RenderPipelineDescriptor, TextureUsages};
use bevy::render::{Render, RenderApp, RenderSystems};

use crate::app::CameraPrincipale;
use crate::options::effets::Effet;
use crate::options::{Graphismes, surfaces_unies};

/// Compile les shaders d'un matériau pour des surfaces unies, si le joueur en veut.
pub(crate) fn unir(d: &mut RenderPipelineDescriptor) {
    if surfaces_unies()
        && let Some(f) = d.fragment.as_mut()
    {
        f.shader_defs.push("UNIES".into());
    }
}

/// Résolution du monde sur la caméra principale (% de celle de l'écran).
#[derive(Component, Clone, Copy, PartialEq, ExtractComponent)]
#[extract_app(RenderApp)]
pub(crate) struct Echelle(pub u8);

impl Echelle {
    /// Taille (px) du monde dessiné sur un écran de `ecran` px.
    fn taille(self, ecran: UVec2) -> UVec2 {
        (ecran * u32::from(self.0) / 100).max(UVec2::ONE)
    }
}

/// Les passes du monde se dessinent dans cette part de l'image.
fn reduire(
    mut commands: Commands,
    cameras: Query<(Entity, &ExtractedCamera, &Echelle, Option<&MainPassResolutionOverride>)>,
) {
    for (e, camera, echelle, posee) in &cameras {
        match camera.physical_viewport_size {
            Some(ecran) if echelle.0 < 100 => {
                commands.entity(e).insert(MainPassResolutionOverride(echelle.taille(ecran)));
            }
            _ if posee.is_some() => {
                commands.entity(e).remove::<MainPassResolutionOverride>();
            }
            _ => {}
        }
    }
}

/// La prépasse sert-elle à ces réglages ? Les passes en volume et l'occlusion la lisent ; des surfaces détaillées coûtent
/// assez pour qu'elle les épargne. La passe pixel art, elle, se contente de la profondeur de la passe principale.
fn prepasse(g: &Graphismes, unies: bool) -> bool {
    !unies || g.nuages || g.fumees || g.effets.a(Effet::Occlusion)
}

/// La caméra du monde, et ce que [`regler`] y pose.
type CameraReglee = (Entity, &'static mut Camera3d, Has<DepthPrepass>, Option<&'static Echelle>);

/// Pose sur la caméra du monde sa résolution et sa prépasse, quand les réglages changent.
fn regler(g: Res<Graphismes>, mut cameras: Query<CameraReglee, With<CameraPrincipale>>, mut commands: Commands) {
    for (e, mut camera, posee, echelle) in &mut cameras {
        let voulue = Echelle(if crate::pixel::active() { g.echelle_du_monde() } else { 100 });
        if echelle != Some(&voulue) {
            commands.entity(e).insert(voulue);
        }
        let voulue = prepasse(&g, surfaces_unies());
        if voulue == posee {
            continue;
        }
        if voulue {
            commands.entity(e).insert(DepthPrepass);
        } else {
            commands.entity(e).remove::<DepthPrepass>();
            let usages = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
            camera.depth_texture_usages = Camera3dDepthTextureUsage::from(usages);
        }
    }
}

pub(crate) struct AllegementPlugin;

impl Plugin for AllegementPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtractComponentPlugin::<Echelle>::default()).add_systems(PostUpdate, regler);
        if let Some(r) = app.get_sub_app_mut(RenderApp) {
            r.add_systems(Render, reduire.in_set(RenderSystems::PrepareViews));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_prepasse_reste_a_qui_la_lit() {
        let mut g = Graphismes { nuages: false, fumees: false, ..default() };
        assert!(prepasse(&g, true), "l'occlusion la lit");
        g.effets.mettre(Effet::Occlusion, false);
        assert!(!prepasse(&g, true));
        assert!(prepasse(&g, false), "elle épargne les surfaces détaillées");
        assert!(prepasse(&Graphismes { nuages: true, ..g }, true));
    }

    #[test]
    fn le_monde_garde_au_moins_un_pixel() {
        assert_eq!(Echelle(50).taille(UVec2::new(1281, 720)), UVec2::new(640, 360));
        assert_eq!(Echelle(25).taille(UVec2::new(2, 2)), UVec2::ONE);
    }
}
