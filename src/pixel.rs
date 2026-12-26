//! Passe pixel art plein écran (E-01), portée de P-24, adoucie : pixel de 1 (réglable),
//! palette de 57 couleurs écrites à la main appliquée à 30 % (le reste garde
//! ses nuances : à 60 %, l'herbe et les dégradés se tachaient), contours
//! d'après la profondeur assombris de 17 %, sans tramage. Shader `pixel.wesl`, adapté de
//! pixelart-gaussiansplat (Mert Cobanov, MIT).
//!
//! Elle porte aussi le voile du brouillard de guerre ([`crate::brouillard`], A-01) : elle a déjà la
//! couleur en OKLab et la profondeur, donc la tile de chaque pixel. L'option « Passe pixel art »
//! coupe la palette et les contours, pas ce voile ; sans aucun des trois, l'image passe telle quelle.
//!
//! Posée sur la caméra principale avec un `DepthPrepass`, sans MSAA ; elle
//! s'exécute après le tonemapping. `LBDF_PIXEL=0` la coupe (image brute).

use bevy::core_pipeline::prepass::{DepthPrepass, ViewPrepassTextures};
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::{Core3dSystems, FullscreenShader, schedule::Core3d};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{
    ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin,
};
use bevy::render::render_resource::binding_types::{texture_2d, texture_depth_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

use crate::brouillard::Brouillard;
use crate::options::Graphismes;

/// Réglages de la passe, en uniformes.
#[derive(Component, Clone, Copy, ExtractComponent, ShaderType)]
#[extract_app(RenderApp)]
pub struct Pixel {
    /// Taille du pixel d'art, palette (0/1), contours (0..1), tramage (0..1).
    pub r: Vec4,
    /// Plan proche de la caméra (profondeur → distance), nombre de couleurs, force de la palette.
    pub s: Vec4,
    /// Palette en OKLab.
    pub lab: [Vec4; 64],
    /// Matrice clip → monde (repère du rendu).
    pub monde_de_clip: Mat4,
    /// Brouillard de guerre : coin sud-ouest de ses tiles (m, repère du rendu), force (0..1).
    pub voile: Vec4,
    /// Tiles sous le brouillard, un bit chacune, d'ouest en est puis du sud au nord.
    pub grisees: [UVec4; 8],
}

/// Palette écrite à la main (sRGB) : pierre, ardoise, sable, herbe, mer,
/// treillis, sang, feu (P-24).
const PALETTE: &[u32] = &[
    0x14141a, 0x22232b, 0x32343c, 0x464a52, 0x5c6168, 0x757a7f, 0x929594, 0xb3b3ac, 0xd3d0c4, 0xefece0, // gris
    0x2a2420, 0x3d342c, 0x52463a, 0x6a5b4a, 0x85735c, 0xa08c70, 0xbaa585, 0xd2bf9c, 0xe6d8b8, // pierre, sable
    0x1d2616, 0x2c3a1e, 0x3e4f27, 0x536432, 0x6b7a3d, 0x87914b, 0xa5a75f, 0xc2bd7c, // herbe
    0x3a3f2a, 0x525a3a, 0x6d7550, // treillis
    0x16262e, 0x1f3a44, 0x2d525c, 0x446d75, 0x638a8e, 0x8aa8a8, 0xb4c7c4, // mer
    0x5a7574, 0x6f8480, 0x7e948f, 0x9aada6, 0xa9b3a8, 0x27304a, 0x3b4a6b, 0x566a8c, // bleu
    0x7b8a6a, 0x98a484, // peau
    0x3a1210, 0x5e1a14, 0x86261a, 0xb03a22, // sang
    0x6b3a22, 0x8d5430, // rouille
    0xd9622b, 0xf2953c, 0xffc765, 0xfff0b0, // feu
];

/// Part de la palette dans l'image (le reste garde ses nuances).
const FORCE: f32 = 0.3;

#[allow(clippy::excessive_precision)]
fn oklab(h: u32) -> Vec4 {
    let l = |s: u32| (((h >> s) & 255) as f32 / 255.0).powf(2.2);
    let (r, g, b) = (l(16), l(8), l(0));
    let a = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    Vec4::new(
        0.2104542553 * a + 0.793617785 * m - 0.0040720468 * s,
        1.9779984951 * a - 2.428592205 * m + 0.4505937099 * s,
        0.0259040371 * a + 0.7827717662 * m - 0.808675766 * s,
        0.0,
    )
}

impl Pixel {
    /// Réglages retenus (E-01) : palette, pixel de 1, contours à moitié, sans tramage.
    pub fn retenu(proche: f32) -> Pixel {
        let mut lab = [Vec4::ZERO; 64];
        for (k, c) in PALETTE.iter().enumerate() {
            lab[k] = oklab(*c);
        }
        let mut p = Pixel {
            r: Vec4::X,
            s: Vec4::new(proche, PALETTE.len() as f32, FORCE, 0.0),
            lab,
            monde_de_clip: Mat4::IDENTITY,
            voile: Vec4::ZERO,
            grisees: [UVec4::ZERO; 8],
        };
        p.choisir(true, 1);
        p
    }

    /// Avec ou sans la palette, les contours et des pixels de `taille` (options « Passe pixel art » et « Taille du
    /// pixel »).
    fn choisir(&mut self, art: bool, taille: u8) {
        (self.r.x, self.r.y, self.r.z) = if art { (f32::from(taille.max(1)), 1.0, 0.5) } else { (1.0, 0.0, 0.0) };
    }
}

/// La passe est-elle voulue (`LBDF_PIXEL=0` la coupe) ?
pub fn active() -> bool {
    std::env::var("LBDF_PIXEL").map_or(true, |v| v != "0")
}

/// À chaque image, une fois la caméra placée : l'option du joueur, le brouillard de guerre, le plan
/// proche (la profondeur s'y rapporte) et la matrice qui rend sa place à chaque pixel.
fn suivre(g: Res<Graphismes>, brouillard: Res<Brouillard>, mut cameras: Query<(&mut Pixel, &Projection, &Transform)>) {
    for (mut p, projection, camera) in &mut cameras {
        p.choisir(g.pixel, g.taille_pixel);
        (p.voile, p.grisees) = (brouillard.voile, brouillard.grisees);
        p.monde_de_clip = camera.to_matrix() * projection.get_clip_from_view().inverse();
        if let Projection::Perspective(pp) = projection {
            p.s.x = pp.near;
        }
    }
}

pub struct PixelPlugin;

impl Plugin for PixelPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/pixel.wesl");
        app.add_plugins((ExtractComponentPlugin::<Pixel>::default(), UniformComponentPlugin::<Pixel>::default()))
            .add_systems(PostUpdate, suivre);
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.add_systems(RenderStartup, pipeline)
            .add_systems(Render, preparer.in_set(RenderSystems::Prepare))
            .add_systems(Core3d, passe.in_set(Core3dSystems::PostProcess).after(tonemapping));
    }
}

#[derive(Resource)]
pub(crate) struct PixelPipeline {
    layout: BindGroupLayoutDescriptor,
    desc: RenderPipelineDescriptor,
    par_format: std::collections::HashMap<TextureFormat, CachedRenderPipelineId>,
}

fn pipeline(mut commands: Commands, assets: Res<AssetServer>, plein: Res<FullscreenShader>) {
    let layout = BindGroupLayoutDescriptor::new(
        "pixel_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_depth_2d(),
                uniform_buffer::<Pixel>(true),
            ),
        ),
    );
    let desc = RenderPipelineDescriptor {
        label: Some("pixel".into()),
        layout: vec![layout.clone()],
        vertex: plein.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: assets.load("embedded://beta1_client/shaders/pixel.wesl"),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    };
    commands.insert_resource(PixelPipeline { layout, desc, par_format: Default::default() });
}

/// Un pipeline par format de cible.
fn preparer(p: Option<ResMut<PixelPipeline>>, cache: Res<PipelineCache>, vues: Query<&ExtractedView, With<Pixel>>) {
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

pub(crate) fn passe(
    vue: ViewQuery<(&ViewTarget, &ExtractedView, &DynamicUniformIndex<Pixel>, &ViewPrepassTextures)>,
    p: Option<Res<PixelPipeline>>,
    cache: Res<PipelineCache>,
    uni: Res<ComponentUniforms<Pixel>>,
    dev: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (cible, ev, idx, pre) = vue.into_inner();
    let Some(p) = p else { return };
    let Some(id) = p.par_format.get(&ev.target_format) else { return };
    let (Some(pl), Some(u), Some(prof)) =
        (cache.get_render_pipeline(*id), uni.uniforms().binding(), pre.depth_only_view())
    else {
        return;
    };
    let post = cible.post_process_write();
    let recorder = ctx.diagnostic_recorder();
    let diagnostics = recorder.as_deref();
    let bg = dev.create_bind_group(
        "pixel",
        &cache.get_bind_group_layout(&p.layout),
        &BindGroupEntries::sequential((post.source, prof, u)),
    );
    let mut rp = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("pixel"),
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
    let span = diagnostics.pass_span(&mut rp, "pixel");
    rp.set_pipeline(pl);
    rp.set_bind_group(0, &bg, &[idx.index()]);
    rp.draw(0..3, 0..1);
    span.end(&mut rp);
}

/// Pose sur la caméra principale le tonemapping de P-24 et la passe pixel art (si active).
pub fn poser(camera: &mut EntityCommands) {
    // Prépasse de profondeur : la passe pixel art la lit (contours), réglage du menu compris.
    camera.insert((bevy::core_pipeline::tonemapping::Tonemapping::AcesFitted, Msaa::Off, DepthPrepass));
    if active() {
        camera.insert(Pixel::retenu(0.5));
    }
}

#[cfg(test)]
mod tests {
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    use super::*;

    /// Un shader refusé ne se verrait qu'à l'écran : la passe disparaît, sans erreur du jeu.
    #[test]
    fn le_shader_est_valide_et_lit_les_memes_uniformes() {
        let (_, corps) = include_str!("shaders/pixel.wesl").split_once("::FullscreenVertexOutput;\n").unwrap();
        // Ce qu'il importe de Bevy.
        let source = format!(
            "struct FullscreenVertexOutput {{ @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }}\n{corps}"
        );
        let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let mut v = Validator::new(ValidationFlags::all(), Capabilities::empty());
        if let Err(e) = v.validate(&module) {
            panic!("{}", e.emit_to_string(&source));
        }
        let reglages = module.types.iter().find(|(_, t)| t.name.as_deref() == Some("Reglages")).unwrap().1;
        let naga::TypeInner::Struct { span, .. } = reglages.inner else { panic!("{reglages:?}") };
        assert_eq!(u64::from(span), Pixel::min_size().get());
    }

    #[test]
    fn l_option_ne_coupe_que_la_palette_et_les_contours() {
        let mut p = Pixel::retenu(0.5);
        assert_eq!((p.r.y, p.r.z), (1.0, 0.5));
        p.voile.z = 1.0;
        p.choisir(true, 3);
        assert_eq!(p.r, Vec4::new(3.0, 1.0, 0.5, 0.0));
        // Coupée, elle rend l'image telle quelle : ses gros pixels aussi s'en vont.
        p.choisir(false, 3);
        assert_eq!((p.r, p.voile.z), (Vec4::X, 1.0));
    }
}
