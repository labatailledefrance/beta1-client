//! Matériaux du client (wasm32) : couches plates (carte, population,
//! densités) et globe. Portés de P-26 (`MatCarte`, `MatGlobe`).
//!
//! Ces couches sont dessinées dans l'ordre, sans test de profondeur : l'ordre
//! vient de `depth_bias`, qui trie aussi les objets transparents (le globe
//! d'abord, puis la carte des niveaux grossiers aux fins, la population, les
//! densités). Comme des calques empilés : le dernier posé est au-dessus.

use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;

/// Ordre de dessin du globe : avant tout.
pub const ORDRE_GLOBE: f32 = -6e9;
/// Ordre de dessin d'une tuile de la carte de niveau `n` : les grossiers d'abord.
pub fn ordre_carte(n: u32) -> f32 {
    -4e9 - n as f32 * 1e8
}
/// Ordre de dessin de la population, puis des densités.
pub const ORDRE_POPULATION: f32 = -3e9;
/// Voir [`ORDRE_POPULATION`].
pub const ORDRE_DENSITES: f32 = -2e9;

/// Couche plate : une image, une opacité, un ordre de dessin.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct MatPlat {
    /// x : opacité.
    #[uniform(0)]
    pub reglage: Vec4,
    #[texture(1)]
    #[sampler(2)]
    pub image: Handle<Image>,
    /// Ordre de dessin (voir le module).
    pub ordre: f32,
}

impl MatPlat {
    /// Couche d'image `image`, opaque, à l'ordre `ordre`.
    pub fn new(image: Handle<Image>, ordre: f32) -> MatPlat {
        MatPlat { reglage: Vec4::new(1.0, 0.0, 0.0, 0.0), image, ordre }
    }
}

/// Sans test ni biais de profondeur : l'ordre seul décide.
fn par_dessus(d: &mut RenderPipelineDescriptor) {
    if let Some(s) = d.depth_stencil.as_mut() {
        s.depth_compare = Some(CompareFunction::Always);
        s.depth_write_enabled = Some(false);
        s.bias.constant = 0;
    }
}

impl Material for MatPlat {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/plat.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn depth_bias(&self) -> f32 {
        self.ordre
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _: &MaterialPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        par_dessus(d);
        Ok(())
    }
}

/// Globe : masque des terres (texture `R8Unorm`), opacité.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct MatGlobe {
    /// x : opacité.
    #[uniform(0)]
    pub reglage: Vec4,
    #[texture(1)]
    #[sampler(2)]
    pub terres: Handle<Image>,
}

impl Material for MatGlobe {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/globe.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn depth_bias(&self) -> f32 {
        ORDRE_GLOBE
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _: &MaterialPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        par_dessus(d);
        Ok(())
    }
}

/// Matériaux et shaders (intégrés au wasm).
pub struct RenduPlugin;

impl Plugin for RenduPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/plat.wesl");
        bevy::asset::embedded_asset!(app, "shaders/globe.wesl");
        app.add_plugins((MaterialPlugin::<MatPlat>::default(), MaterialPlugin::<MatGlobe>::default()));
    }
}
