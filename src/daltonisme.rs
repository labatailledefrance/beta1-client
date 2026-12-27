//! Filtre plein écran pour daltoniens (C-08) : la matrice de correction de la forme choisie
//! ([`crate::accessibilite::matrice`]) appliquée à toute l'image, monde, traits, interface et
//! panneaux de l'éditeur compris. Shader `daltonisme.wesl`.
//!
//! Posé sur la caméra des traits (la dernière dessinée dans la fenêtre, qui partage l'image de
//! la caméra du monde), après la passe de l'interface et celle d'egui, juste avant la mise à
//! l'échelle vers l'écran. Sans daltonisme choisi, le composant est retiré : pas de passe.

use bevy::core_pipeline::schedule::Core3d;
use bevy::core_pipeline::upscaling::upscaling;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin};
use bevy::render::render_resource::ShaderType;

use crate::accessibilite::Accessibilite;
use crate::plein_ecran::{self, PasseUnique};

/// Caméra qui porte le filtre : celle des traits, dessinée en dernier.
#[derive(Component)]
pub struct CameraFiltree;

/// Matrice du filtre, une ligne par vecteur (RVB linéaire).
#[derive(Component, Clone, Copy, ExtractComponent, ShaderType)]
#[extract_app(RenderApp)]
pub struct FiltreDaltonisme {
    pub m0: Vec4,
    pub m1: Vec4,
    pub m2: Vec4,
}

impl FiltreDaltonisme {
    fn de(m: [[f32; 3]; 3]) -> FiltreDaltonisme {
        let l = |r: [f32; 3]| Vec4::new(r[0], r[1], r[2], 0.0);
        FiltreDaltonisme { m0: l(m[0]), m1: l(m[1]), m2: l(m[2]) }
    }
}

impl PasseUnique for FiltreDaltonisme {
    const NOM: &'static str = "daltonisme";
    const SHADER: &'static str = "embedded://beta1_client/shaders/daltonisme.wesl";
    const PROFONDEUR: bool = false;
}

pub struct DaltonismePlugin;

impl Plugin for DaltonismePlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/daltonisme.wesl");
        app.add_plugins((
            ExtractComponentPlugin::<FiltreDaltonisme>::default(),
            UniformComponentPlugin::<FiltreDaltonisme>::default(),
        ))
        .add_systems(Update, poser);
        plein_ecran::brancher::<FiltreDaltonisme>(app);
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.add_systems(
            Core3d,
            plein_ecran::passe::<FiltreDaltonisme>
                .after(bevy::ui_render::ui_pass)
                .after(bevy_egui::render::egui_pass)
                .before(upscaling),
        );
    }
}

/// Pose ou retire le filtre quand le réglage change (ou quand la caméra apparaît).
fn poser(
    mut commands: Commands,
    acces: Res<Accessibilite>,
    cameras: Query<(Entity, Has<FiltreDaltonisme>), With<CameraFiltree>>,
    nouvelles: Query<(), Added<CameraFiltree>>,
) {
    if !acces.is_changed() && nouvelles.is_empty() {
        return;
    }
    for (e, a) in &cameras {
        match crate::accessibilite::matrice(acces.daltonisme) {
            Some(m) => {
                commands.entity(e).insert(FiltreDaltonisme::de(m));
            }
            None if a => {
                commands.entity(e).remove::<FiltreDaltonisme>();
            }
            None => {}
        }
    }
}
