//! Filtre plein écran pour daltoniens (C-08) : la matrice de correction de la forme choisie
//! ([`crate::accessibilite::matrice`]) appliquée à toute l'image, monde, traits, interface et
//! panneaux de l'éditeur compris. Shader `daltonisme.wesl`.
//!
//! Posé sur la caméra des traits (la dernière dessinée dans la fenêtre, qui partage l'image de
//! la caméra du monde), après la passe de l'interface et celle d'egui, juste avant la mise à
//! l'échelle vers l'écran. Sans daltonisme choisi, le composant est retiré : pas de passe.

use bevy::core_pipeline::upscaling::upscaling;
use bevy::core_pipeline::{FullscreenShader, schedule::Core3d};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{
    ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin,
};
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

use crate::accessibilite::Accessibilite;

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

pub struct DaltonismePlugin;

impl Plugin for DaltonismePlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/daltonisme.wesl");
        app.add_plugins((
            ExtractComponentPlugin::<FiltreDaltonisme>::default(),
            UniformComponentPlugin::<FiltreDaltonisme>::default(),
        ))
        .add_systems(Update, poser);
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.add_systems(RenderStartup, pipeline)
            .add_systems(Render, preparer.in_set(RenderSystems::Prepare))
            .add_systems(
                Core3d,
                passe.after(bevy::ui_render::ui_pass).after(bevy_egui::render::egui_pass).before(upscaling),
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

#[derive(Resource)]
struct FiltrePipeline {
    layout: BindGroupLayoutDescriptor,
    desc: RenderPipelineDescriptor,
    par_format: std::collections::HashMap<TextureFormat, CachedRenderPipelineId>,
}

fn pipeline(mut commands: Commands, assets: Res<AssetServer>, plein: Res<FullscreenShader>) {
    let layout = BindGroupLayoutDescriptor::new(
        "daltonisme_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (texture_2d(TextureSampleType::Float { filterable: false }), uniform_buffer::<FiltreDaltonisme>(true)),
        ),
    );
    let desc = RenderPipelineDescriptor {
        label: Some("daltonisme".into()),
        layout: vec![layout.clone()],
        vertex: plein.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: assets.load("embedded://beta1_client/shaders/daltonisme.wesl"),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    };
    commands.insert_resource(FiltrePipeline { layout, desc, par_format: Default::default() });
}

/// Un pipeline par format de cible.
fn preparer(
    p: Option<ResMut<FiltrePipeline>>,
    cache: Res<PipelineCache>,
    vues: Query<&ExtractedView, With<FiltreDaltonisme>>,
) {
    let Some(mut p) = p else { return };
    for v in &vues {
        let f = v.target_format;
        if !p.par_format.contains_key(&f) {
            let mut d = p.desc.clone();
            if let Some(t) = d.fragment.as_mut().and_then(|fr| fr.targets.first_mut()).and_then(Option::as_mut) {
                t.format = f;
            }
            let id = cache.queue_render_pipeline(d);
            p.par_format.insert(f, id);
        }
    }
}

fn passe(
    vue: ViewQuery<(&ViewTarget, &ExtractedView, &DynamicUniformIndex<FiltreDaltonisme>)>,
    p: Option<Res<FiltrePipeline>>,
    cache: Res<PipelineCache>,
    uni: Res<ComponentUniforms<FiltreDaltonisme>>,
    dev: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (cible, ev, idx) = vue.into_inner();
    let Some(p) = p else { return };
    let Some(id) = p.par_format.get(&ev.target_format) else { return };
    let (Some(pl), Some(u)) = (cache.get_render_pipeline(*id), uni.uniforms().binding()) else { return };
    let post = cible.post_process_write();
    let recorder = ctx.diagnostic_recorder();
    let diagnostics = recorder.as_deref();
    let bg = dev.create_bind_group(
        "daltonisme",
        &cache.get_bind_group_layout(&p.layout),
        &BindGroupEntries::sequential((post.source, u)),
    );
    let mut rp = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("daltonisme"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: post.destination,
            depth_slice: None,
            resolve_target: None,
            ops: Operations::default(),
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    // Temps de la passe pour `LBDF_MESURE` (rien sans le plugin des diagnostics).
    let span = diagnostics.pass_span(&mut rp, "daltonisme");
    rp.set_pipeline(pl);
    rp.set_bind_group(0, &bg, &[idx.index()]);
    rp.draw(0..3, 0..1);
    span.end(&mut rp);
}
