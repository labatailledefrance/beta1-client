//! Moteur volumétrique (E-01, P-27) : nuages et champignons nucléaires dessinés par lancer de
//! rayons dans un volume (raymarching) : pour chaque pixel, on avance par pas le long du rayon
//! de vue en cumulant densité et lumière. Deux passes, après le tonemapping et avant la passe
//! pixel art (qui s'applique donc par-dessus) :
//!
//! 1. **Volume**, en résolution réduite (`LBDF_P27_RES`, 3 par défaut), un pixel sur quatre par
//!    bloc de 2 × 2 (tour à tour) : lumière diffusée et émise (rgb), transmission (a), et distance
//!    moyenne du volume (seconde cible), arrêtées à la profondeur de la scène ;
//! 2. **Reprojection** : chaque pixel non recalculé reprend l'historique là où ce point du volume
//!    était à l'image précédente (borné par ses voisins frais : pas de traînée), sinon son voisin
//!    frais ; tout est recalculé quand l'image change d'un coup (éclair, saut de caméra) ;
//! 3. **Composition**, en pleine résolution : scène × ombre des nuages au sol × transmission + lumière, puis
//!    le halo de la boule de feu.
//!
//! Sources de densité : les boules de feu et leurs champignons (`crate::nucleaire`), la couche
//! nuageuse de la météo (`crate::nuages`), la fumée des grands incendies (`crate::panaches`). Une texture de bruit 3D tuilable (Perlin-Worley, 128³) est calculée
//! une fois au démarrage.

use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::{Core3dSystems, FullscreenShader, schedule::Core3d};
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{
    ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin,
};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, texture_3d, texture_depth_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::texture::{CachedTexture, TextureCache};
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

use crate::ciel::Eclairage;

/// Côté de la texture de bruit (voxels).
const BRUIT: u32 = 128;

/// Explosions nucléaires dessinées à la fois, au plus : une salve de M51 entière, une par tête.
pub const NUEES: usize = 10;

/// Une explosion nucléaire, de la boule de feu au nuage stabilisé.
#[derive(Clone, Copy, ShaderType, Default, Debug, PartialEq)]
pub struct Nuee {
    /// Point zéro au sol (repère du rendu) ; w : son âge (s), négatif sans explosion.
    pub pied: Vec4,
    /// Boule de feu : hauteur du centre au-dessus du sol, rayon, température (K), éclat (0 à 1).
    pub boule: Vec4,
    /// Tore : hauteur du centre, grand rayon, petit rayon, étalement en enclume (0 à 1).
    pub tore: Vec4,
    /// Colonne : sommet, rayon ; jupe de poussière : rayon (front au sol), hauteur.
    pub colonne: Vec4,
    /// Nuage de condensation : rayon, épaisseur, opacité ; w : hauteur de l'explosion.
    pub condensation: Vec4,
    /// Roulement du tore (angle, rad), passage au tore (0 à 1), poussière (0 à 1), émission du cœur.
    pub roule: Vec4,
}

impl Nuee {
    /// Rien à dessiner.
    pub const AUCUNE: Nuee = Nuee {
        pied: Vec4::new(0.0, 0.0, 0.0, -1.0),
        boule: Vec4::ZERO,
        tore: Vec4::ZERO,
        colonne: Vec4::ZERO,
        condensation: Vec4::ZERO,
        roule: Vec4::ZERO,
    };

    /// Son âge (s), s'il y a une explosion.
    pub fn age(&self) -> Option<f32> {
        (self.pied.w >= 0.0).then_some(self.pied.w)
    }
}

/// Réglages de l'image, en uniformes (posés par `crate::nucleaire` sur la caméra principale).
#[derive(Component, Clone, Copy, ExtractComponent, ShaderType, Default, Debug)]
#[extract_app(RenderApp)]
pub struct Volumes {
    /// Matrice clip → monde (repère du rendu).
    pub monde_de_clip: Mat4,
    /// Position de la caméra ; w : temps (s, borné).
    pub camera: Vec4,
    /// Direction vers le soleil (ou la lune) ; w : sa part (0 la nuit).
    pub soleil: Vec4,
    /// Couleur de la lumière directe sur les nuages ; w : actif (1 si quelque chose à dessiner).
    pub lumiere: Vec4,
    /// Couleur du ciel (lumière ambiante) ; w : densité de la brume (1/m).
    pub ciel: Vec4,
    /// Couleur de la brume (horizon) ; w : facteur de résolution.
    pub horizon: Vec4,
    /// Explosions nucléaires à dessiner, les premières de la liste ; celles qui restent n'ont pas d'âge
    /// ([`Nuee::AUCUNE`]). La première a en plus les effets au sol (carte du relief, feux).
    pub nuees: [Nuee; NUEES],
    /// Exposition de la scène (1 normale ; l'œil adapté à la boule de feu : bien moins), halo (0 à 1),
    /// position de la boule à l'écran (uv).
    pub eclair: Vec4,
    /// Couche nuageuse : seuil du bruit (0 à 1), base, sommet (m), 1 s'il y en a une.
    pub couche: Vec4,
    /// Du repère du rendu à celui du bruit des nuages (m) ; zw : -.
    pub defile: Vec4,
    /// Carte du relief et des feux autour du point zéro : demi-côté (m), feux (1 si la carte en
    /// porte), rayon de la fumée de l'éclair (m), âge de la carte (s).
    pub relief: Vec4,
    /// Vent en altitude (m/s, repère du rendu) ; z : -, w : -.
    pub vent_haut: Vec4,
    /// Matrice monde → clip de l'image précédente (reprojection).
    pub clip_avant: Mat4,
    /// Image : parité (x), pixel recalculé du bloc 2 × 2 (y, 0 à 3), tout recalculer (z), -.
    pub image: Vec4,
    /// Point visé (xy, repère du rendu) et sa distance à la caméra (m) : la couche s'ouvre autour de lui, vue de
    /// dessus ; w : part de la lumière du sol que retire l'ombre d'un nuage.
    pub foyer: Vec4,
    /// Fumée des grands incendies (`crate::panaches`) : centre de la carte des feux (xy, repère du rendu), son
    /// demi-côté, longueur de la traîne (m) ; 0 : aucune.
    pub feux: Vec4,
    /// Cylindre où elle tient : centre (xy), rayon (m), altitude de son sommet (m).
    pub panache: Vec4,
    /// Du repère du rendu à celui de son bruit (m) ; w : hauteur où l'air se condense (m).
    pub volutes: Vec4,
    /// Vent qui la penche (xy, m/s), vitesse à laquelle elle monte (m/s), altitude du sol le plus bas (m).
    pub vent_feux: Vec4,
}

/// Carte du relief et des feux autour du point zéro (`crate::nucleaire`) : r altitude (m),
/// g part des cases allumées ; texture `Rgba16Float`, filtrée par le matériel.
#[derive(Resource, Clone, bevy::render::extract_resource::ExtractResource)]
#[extract_app(RenderApp)]
pub struct ReliefVolumes(pub Handle<Image>);

/// Côté de la carte du relief et des feux (mailles).
pub const RELIEF: u32 = 256;

/// Carte des feux autour de la vue (`crate::panaches`) : r part en feu, g part alentour, b hauteur que la fumée a
/// atteinte (m), a altitude du sol (m) ; `Rgba16Float`, filtrée par le matériel.
#[derive(Resource, Clone, bevy::render::extract_resource::ExtractResource)]
#[extract_app(RenderApp)]
pub struct FeuxVolumes(pub Handle<Image>);

/// Côté de la carte des feux (mailles de 250 m).
pub const FEUX: u32 = 64;

/// Demi-flottant (f16) d'un `f32` : arrondi par troncature, petits nombres ramenés à zéro
/// (altitudes de quelques centaines de mètres, parts de 0 à 1).
pub fn demi_flottant(x: f32) -> u16 {
    let b = x.to_bits();
    let signe = ((b >> 16) & 0x8000) as u16;
    let e = ((b >> 23) & 0xff) as i32 - 127 + 15;
    if e <= 0 {
        return signe;
    }
    if e >= 31 {
        return signe | 0x7c00;
    }
    signe | ((e as u16) << 10) | ((b & 0x7f_ffff) >> 13) as u16
}

impl Volumes {
    /// Réglages d'une image sans rien à dessiner : la caméra (posée en `ct`, de projection `proj`), le temps (s) et la
    /// lumière du ciel. Rend aussi la matrice monde → clip.
    pub fn du_ciel(ct: &Transform, proj: &Projection, temps: f32, e: Option<&Eclairage>) -> (Volumes, Mat4) {
        let (clip_de_vue, monde_de_vue) = (proj.get_clip_from_view(), ct.to_matrix());
        let mut u = Volumes {
            monde_de_clip: monde_de_vue * clip_de_vue.inverse(),
            camera: ct.translation.extend(temps.rem_euclid(1000.0)),
            horizon: Vec4::new(0.6, 0.65, 0.7, facteur() as f32),
            nuees: [Nuee::AUCUNE; NUEES],
            eclair: Vec4::new(1.0, 0.0, 0.0, 0.0),
            ..default()
        };
        if let Some(e) = e {
            u.soleil = Vec3::from(e.soleil).extend(e.jour.max(0.02));
            u.lumiere = Vec3::from(e.nuages_couleur).extend(0.0);
            u.ciel = Vec3::from(e.zenith).lerp(Vec3::from(e.horizon), 0.5).extend(3.0 / e.visibilite.max(500.0));
            u.horizon = Vec3::from(e.horizon).extend(u.horizon.w);
        }
        (u, clip_de_vue * monde_de_vue.inverse())
    }

    /// Met la passe en marche s'il y a quelque chose à dessiner : une explosion, des nuages, une fumée.
    pub fn allumer(&mut self) {
        let explosion = self.nuees[0].age().is_some();
        self.lumiere.w = if explosion || self.couche.w > 0.0 || self.feux.w > 0.0 { 1.0 } else { 0.0 };
    }

    /// Quelque chose à dessiner ?
    pub fn actif(&self) -> bool {
        self.lumiere.w > 0.5
    }
}

/// Facteur de résolution de la passe de volume (`LBDF_P27_RES`, 1 à 8 ; 3 par défaut).
pub fn facteur() -> u32 {
    static F: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("LBDF_P27_RES").ok().and_then(|v| v.parse().ok()).unwrap_or(3).clamp(1, 8))
}

pub struct VolumesPlugin;

impl Plugin for VolumesPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/volumes.wesl");
        bevy::asset::embedded_asset!(app, "shaders/volumes_compose.wesl");
        bevy::asset::embedded_asset!(app, "shaders/volumes_temps.wesl");
        app.add_plugins((
            ExtractComponentPlugin::<Volumes>::default(),
            UniformComponentPlugin::<Volumes>::default(),
            bevy::render::extract_resource::ExtractResourcePlugin::<ReliefVolumes>::default(),
            bevy::render::extract_resource::ExtractResourcePlugin::<FeuxVolumes>::default(),
        ))
        .add_systems(Startup, creer_cartes);
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.add_systems(RenderStartup, pipeline)
            .add_systems(Render, preparer.in_set(RenderSystems::Prepare))
            .add_systems(Render, textures.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                passe.in_set(Core3dSystems::PostProcess).after(tonemapping).before(crate::pixel::passe),
            );
    }
}

/// Les cartes que lit la passe de volume, vides.
fn creer_cartes(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let mut carte = |cote: u32| {
        let mut image = Image::new_fill(
            Extent3d { width: cote, height: cote, depth_or_array_layers: 1 },
            TextureDimension::D2,
            &[0u8; 8],
            TextureFormat::Rgba16Float,
            bevy::asset::RenderAssetUsages::all(),
        );
        image.sampler = bevy::image::ImageSampler::linear();
        images.add(image)
    };
    commands.insert_resource(ReliefVolumes(carte(RELIEF)));
    commands.insert_resource(FeuxVolumes(carte(FEUX)));
}

#[derive(Resource)]
pub(crate) struct VolumesPipeline {
    layout: BindGroupLayoutDescriptor,
    layout_temps: BindGroupLayoutDescriptor,
    layout_compose: BindGroupLayoutDescriptor,
    volume: CachedRenderPipelineId,
    temps: CachedRenderPipelineId,
    desc_compose: RenderPipelineDescriptor,
    par_format: std::collections::HashMap<TextureFormat, CachedRenderPipelineId>,
    bruit: TextureView,
    lineaire: Sampler,
    proche: Sampler,
}

/// Textures basse résolution d'une vue : l'image recalculée et l'historique (deux, en alternance),
/// chacune avec sa distance.
#[derive(Component)]
pub(crate) struct TextureVolume {
    nouveau: (CachedTexture, CachedTexture),
    courant: (CachedTexture, CachedTexture),
    avant: (CachedTexture, CachedTexture),
}

/// Format de la passe de volume : lumière (rgb, au-delà de 1 pour la boule de feu) et transmission.
const FORMAT: TextureFormat = TextureFormat::Rgba16Float;
/// Format de la distance moyenne du volume (m).
const FORMAT_DISTANCE: TextureFormat = TextureFormat::R32Float;

fn pipeline(
    mut commands: Commands,
    assets: Res<AssetServer>,
    plein: Res<FullscreenShader>,
    dev: Res<RenderDevice>,
    file: Res<RenderQueue>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "volumes_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_depth_2d(),
                texture_3d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<Volumes>(true),
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
            ),
        ),
    );
    let layout_temps = BindGroupLayoutDescriptor::new(
        "volumes_temps_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: false }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: false }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<Volumes>(true),
            ),
        ),
    );
    let deux_cibles = vec![
        Some(ColorTargetState { format: FORMAT, blend: None, write_mask: ColorWrites::ALL }),
        Some(ColorTargetState { format: FORMAT_DISTANCE, blend: None, write_mask: ColorWrites::ALL }),
    ];
    let desc_temps = RenderPipelineDescriptor {
        label: Some("volumes_temps".into()),
        layout: vec![layout_temps.clone()],
        vertex: plein.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: assets.load("embedded://beta1_client/shaders/volumes_temps.wesl"),
            targets: deux_cibles.clone(),
            ..default()
        }),
        ..default()
    };
    let layout_compose = BindGroupLayoutDescriptor::new(
        "volumes_compose_layout",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<Volumes>(true),
                texture_depth_2d(),
                texture_3d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
            ),
        ),
    );
    let desc_volume = RenderPipelineDescriptor {
        label: Some("volumes".into()),
        layout: vec![layout.clone()],
        vertex: plein.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: assets.load("embedded://beta1_client/shaders/volumes.wesl"),
            targets: deux_cibles,
            ..default()
        }),
        ..default()
    };
    let desc_compose = RenderPipelineDescriptor {
        label: Some("volumes_compose".into()),
        layout: vec![layout_compose.clone()],
        vertex: plein.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: assets.load("embedded://beta1_client/shaders/volumes_compose.wesl"),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    };
    // Bruit 3D, calculé une fois.
    let debut = std::time::Instant::now();
    let donnees = bruit_3d(BRUIT);
    let texture = dev.create_texture_with_data(
        &file,
        &TextureDescriptor {
            label: Some("volumes_bruit"),
            size: Extent3d { width: BRUIT, height: BRUIT, depth_or_array_layers: BRUIT },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D3,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        TextureDataOrder::LayerMajor,
        &donnees,
    );
    info!("volumes : bruit 3D de {BRUIT}³ en {:.0} ms", debut.elapsed().as_secs_f32() * 1000.0);
    let bruit = texture.create_view(&TextureViewDescriptor::default());
    let repete = SamplerDescriptor {
        address_mode_u: AddressMode::Repeat,
        address_mode_v: AddressMode::Repeat,
        address_mode_w: AddressMode::Repeat,
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    };
    let lineaire = dev.create_sampler(&repete);
    let proche = dev.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(VolumesPendant {
        desc_volume,
        desc_temps,
        layout,
        layout_temps,
        layout_compose,
        desc_compose,
        bruit,
        lineaire,
        proche,
    });
}

/// Pipelines en attente de la file (la création a besoin du cache des pipelines).
#[derive(Resource)]
struct VolumesPendant {
    desc_volume: RenderPipelineDescriptor,
    desc_temps: RenderPipelineDescriptor,
    layout: BindGroupLayoutDescriptor,
    layout_temps: BindGroupLayoutDescriptor,
    layout_compose: BindGroupLayoutDescriptor,
    desc_compose: RenderPipelineDescriptor,
    bruit: TextureView,
    lineaire: Sampler,
    proche: Sampler,
}

/// Met les pipelines dans la file (une fois), puis un pipeline de composition par format de cible.
fn preparer(
    mut commands: Commands,
    pendant: Option<Res<VolumesPendant>>,
    p: Option<ResMut<VolumesPipeline>>,
    cache: Res<PipelineCache>,
    vues: Query<&ExtractedView, With<Volumes>>,
) {
    if let Some(pd) = pendant {
        let volume = cache.queue_render_pipeline(pd.desc_volume.clone());
        let temps = cache.queue_render_pipeline(pd.desc_temps.clone());
        commands.insert_resource(VolumesPipeline {
            layout: pd.layout.clone(),
            layout_temps: pd.layout_temps.clone(),
            layout_compose: pd.layout_compose.clone(),
            volume,
            temps,
            desc_compose: pd.desc_compose.clone(),
            par_format: Default::default(),
            bruit: pd.bruit.clone(),
            lineaire: pd.lineaire.clone(),
            proche: pd.proche.clone(),
        });
        commands.remove_resource::<VolumesPendant>();
        return;
    }
    let Some(mut p) = p else { return };
    for v in &vues {
        let f = v.target_format;
        if !p.par_format.contains_key(&f) {
            let mut d = p.desc_compose.clone();
            if let Some(t) = d.fragment.as_mut().and_then(|fr| fr.targets.first_mut()).and_then(Option::as_mut) {
                t.format = f;
            }
            let id = cache.queue_render_pipeline(d);
            p.par_format.insert(f, id);
        }
    }
}

/// Texture basse résolution de chaque vue.
fn textures(
    mut commands: Commands,
    mut cache: ResMut<TextureCache>,
    dev: Res<RenderDevice>,
    vues: Query<(Entity, &ExtractedView, &Volumes)>,
) {
    let f = facteur();
    for (e, v, u) in &vues {
        let taille = v.viewport.zw();
        let mut texture = |label: &'static str, format: TextureFormat| {
            cache.get(
                &dev,
                TextureDescriptor {
                    label: Some(label),
                    size: Extent3d {
                        width: taille.x.div_ceil(f).max(1),
                        height: taille.y.div_ceil(f).max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format,
                    usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
            )
        };
        let nouveau = (texture("volumes_nouveau", FORMAT), texture("volumes_nouveau_d", FORMAT_DISTANCE));
        let a = (texture("volumes_histoire_a", FORMAT), texture("volumes_histoire_a_d", FORMAT_DISTANCE));
        let b = (texture("volumes_histoire_b", FORMAT), texture("volumes_histoire_b_d", FORMAT_DISTANCE));
        let (courant, avant) = if u.image.x < 0.5 { (a, b) } else { (b, a) };
        commands.entity(e).insert(TextureVolume { nouveau, courant, avant });
    }
}

/// Les deux passes.
#[allow(clippy::type_complexity)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn passe(
    vue: ViewQuery<(
        &ViewTarget,
        &ExtractedView,
        &Volumes,
        &DynamicUniformIndex<Volumes>,
        &ViewPrepassTextures,
        &TextureVolume,
    )>,
    p: Option<Res<VolumesPipeline>>,
    cache: Res<PipelineCache>,
    uni: Res<ComponentUniforms<Volumes>>,
    dev: Res<RenderDevice>,
    (relief, feux): (Option<Res<ReliefVolumes>>, Option<Res<FeuxVolumes>>),
    images: Res<bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>>,
    mut ctx: RenderContext,
) {
    let (cible, ev, reglages, idx, pre, tex) = vue.into_inner();
    let Some(carte) = relief.as_ref().and_then(|r| images.get(&r.0)) else { return };
    let Some(carte_feux) = feux.as_ref().and_then(|f| images.get(&f.0)) else { return };
    if !reglages.actif() {
        return;
    }
    let Some(p) = p else { return };
    let Some(id) = p.par_format.get(&ev.target_format) else { return };
    let (Some(pl_volume), Some(pl_temps), Some(pl_compose), Some(u), Some(prof)) = (
        cache.get_render_pipeline(p.volume),
        cache.get_render_pipeline(p.temps),
        cache.get_render_pipeline(*id),
        uni.uniforms().binding(),
        pre.depth_only_view(),
    ) else {
        return;
    };
    let recorder = ctx.diagnostic_recorder();
    let diagnostics = recorder.as_deref();
    // 1. Volume, en basse résolution.
    let bg = dev.create_bind_group(
        "volumes",
        &cache.get_bind_group_layout(&p.layout),
        &BindGroupEntries::sequential((
            prof,
            &p.bruit,
            &p.lineaire,
            u.clone(),
            &carte.texture_view,
            &carte_feux.texture_view,
        )),
    );
    {
        let mut rp = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
            label: Some("volumes"),
            color_attachments: &[cible_de(&tex.nouveau.0.default_view), cible_de(&tex.nouveau.1.default_view)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // Temps de la passe pour `LBDF_MESURE`.
        let span = diagnostics.pass_span(&mut rp, "volumes");
        rp.set_pipeline(pl_volume);
        rp.set_bind_group(0, &bg, &[idx.index()]);
        rp.draw(0..3, 0..1);
        span.end(&mut rp);
    }
    // 2. Reprojection : l'image complète, dans l'historique courant.
    let bg = dev.create_bind_group(
        "volumes_temps",
        &cache.get_bind_group_layout(&p.layout_temps),
        &BindGroupEntries::sequential((
            &tex.nouveau.0.default_view,
            &tex.nouveau.1.default_view,
            &tex.avant.0.default_view,
            &tex.avant.1.default_view,
            &p.proche,
            u.clone(),
        )),
    );
    {
        let mut rp = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
            label: Some("volumes_temps"),
            color_attachments: &[cible_de(&tex.courant.0.default_view), cible_de(&tex.courant.1.default_view)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let span = diagnostics.pass_span(&mut rp, "volumes_temps");
        rp.set_pipeline(pl_temps);
        rp.set_bind_group(0, &bg, &[idx.index()]);
        rp.draw(0..3, 0..1);
        span.end(&mut rp);
    }
    // 3. Composition, en pleine résolution.
    let post = cible.post_process_write();
    let bg = dev.create_bind_group(
        "volumes_compose",
        &cache.get_bind_group_layout(&p.layout_compose),
        &BindGroupEntries::sequential((
            post.source,
            &tex.courant.0.default_view,
            &p.proche,
            u,
            prof,
            &p.bruit,
            &p.lineaire,
        )),
    );
    let mut rp = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("volumes_compose"),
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
    let span = diagnostics.pass_span(&mut rp, "volumes_compose");
    rp.set_pipeline(pl_compose);
    rp.set_bind_group(0, &bg, &[idx.index()]);
    rp.draw(0..3, 0..1);
    span.end(&mut rp);
}

/// Cible d'une passe, effacée puis écrite.
fn cible_de(v: &TextureView) -> Option<RenderPassColorAttachment<'_>> {
    Some(RenderPassColorAttachment { view: v, depth_slice: None, resolve_target: None, ops: Operations::default() })
}

// ---------------------------------------------------------------------------- bruit 3D

fn hache(x: u32) -> u32 {
    let v = x.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let w = ((v >> ((v >> 28) + 4)) ^ v).wrapping_mul(277_803_737);
    (w >> 22) ^ w
}

fn hache3(x: i32, y: i32, z: i32, graine: u32) -> u32 {
    hache((x as u32) ^ hache((y as u32) ^ hache((z as u32) ^ hache(graine))))
}

fn alea(h: u32) -> f32 {
    (h & 0xff_ffff) as f32 / 16_777_216.0
}

/// Bruit de gradient (Perlin) de période `periode` (cellules), en `p` (unités de cellule).
fn perlin(p: [f32; 3], periode: i32, graine: u32) -> f32 {
    let i = p.map(|c| c.floor() as i32);
    let f = [p[0] - i[0] as f32, p[1] - i[1] as f32, p[2] - i[2] as f32];
    let lisse = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let u = f.map(lisse);
    let grad = |dx: i32, dy: i32, dz: i32| {
        let (x, y, z) =
            ((i[0] + dx).rem_euclid(periode), (i[1] + dy).rem_euclid(periode), (i[2] + dz).rem_euclid(periode));
        let h = hache3(x, y, z, graine);
        // 12 directions des arêtes d'un cube.
        const G: [[f32; 3]; 12] = [
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
            [1.0, -1.0, 0.0],
            [-1.0, -1.0, 0.0],
            [1.0, 0.0, 1.0],
            [-1.0, 0.0, 1.0],
            [1.0, 0.0, -1.0],
            [-1.0, 0.0, -1.0],
            [0.0, 1.0, 1.0],
            [0.0, -1.0, 1.0],
            [0.0, 1.0, -1.0],
            [0.0, -1.0, -1.0],
        ];
        let g = G[(h % 12) as usize];
        g[0] * (f[0] - dx as f32) + g[1] * (f[1] - dy as f32) + g[2] * (f[2] - dz as f32)
    };
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = l(grad(0, 0, 0), grad(1, 0, 0), u[0]);
    let x10 = l(grad(0, 1, 0), grad(1, 1, 0), u[0]);
    let x01 = l(grad(0, 0, 1), grad(1, 0, 1), u[0]);
    let x11 = l(grad(0, 1, 1), grad(1, 1, 1), u[0]);
    l(l(x00, x10, u[1]), l(x01, x11, u[1]), u[2])
}

/// Bruit cellulaire (Worley) inversé de période `periode`, en `p` (unités de cellule) : 1 au
/// centre d'une cellule, 0 loin de tout point (des bosses rondes : la forme des cumulus).
fn worley(p: [f32; 3], periode: i32, graine: u32) -> f32 {
    let i = p.map(|c| c.floor() as i32);
    let mut d2 = f32::MAX;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let c = [i[0] + dx, i[1] + dy, i[2] + dz];
                let h = hache3(c[0].rem_euclid(periode), c[1].rem_euclid(periode), c[2].rem_euclid(periode), graine);
                let q = [
                    c[0] as f32 + alea(h),
                    c[1] as f32 + alea(hache(h ^ 0x9e37_79b9)),
                    c[2] as f32 + alea(hache(h ^ 0x85eb_ca6b)),
                ];
                let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
                d2 = d2.min(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
            }
        }
    }
    (1.0 - d2.sqrt()).clamp(0.0, 1.0)
}

/// Texture de bruit tuilable, `n`³ voxels RGBA8 : R Perlin-Worley (formes), G, B, A Worley de
/// fréquence croissante (détail, érosion des bords). Calculée sur tous les cœurs.
fn bruit_3d(n: u32) -> Vec<u8> {
    let n = n as usize;
    let mut sortie = vec![0u8; n * n * n * 4];
    let coeurs = std::thread::available_parallelism().map_or(4, |c| c.get());
    let tranche = n.div_ceil(coeurs);
    std::thread::scope(|s| {
        for (k, bloc) in sortie.chunks_mut(tranche * n * n * 4).enumerate() {
            s.spawn(move || {
                for (j, v) in bloc.chunks_mut(4).enumerate() {
                    let idx = k * tranche * n * n + j;
                    let (x, y, z) = (idx % n, (idx / n) % n, idx / (n * n));
                    let p = [x as f32 / n as f32, y as f32 / n as f32, z as f32 / n as f32];
                    let a = |f: i32| [p[0] * f as f32, p[1] * f as f32, p[2] * f as f32];
                    // Perlin à 4 octaves (période 4 cellules à la base).
                    let mut fbm = 0.0;
                    let mut amp = 0.5;
                    for o in 0..4 {
                        let f = 4 << o;
                        fbm += amp * perlin(a(f), f, 11 + o as u32);
                        amp *= 0.5;
                    }
                    let perl = (fbm * 0.5 / 0.47 + 0.5).clamp(0.0, 1.0);
                    let w = |f: i32, g: u32| {
                        0.625 * worley(a(f), f, g)
                            + 0.25 * worley(a(2 * f), 2 * f, g + 1)
                            + 0.125 * worley(a(4 * f), 4 * f, g + 2)
                    };
                    let w1 = w(4, 101);
                    // Perlin-Worley : le Perlin remappé par le Worley (bords en bosses).
                    let pw = (perl - (1.0 - w1)).max(0.0) / w1.max(1e-3);
                    let pw = (0.5 * pw + 0.5 * perl * w1).clamp(0.0, 1.0);
                    let px = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    v[0] = px(pw);
                    v[1] = px(w(8, 201));
                    v[2] = px(w(16, 301));
                    v[3] = px(w(32, 401));
                }
            });
        }
    });
    sortie
}

#[cfg(test)]
mod tests {
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    use super::*;

    /// La déclaration ou la fonction qui commence par `debut` dans ce shader.
    fn bloc<'a>(shader: &'a str, debut: &str) -> &'a str {
        let i = shader.find(debut).unwrap();
        &shader[i..i + shader[i..].find("\n}\n").unwrap()]
    }

    #[test]
    fn les_shaders_ont_le_meme_code_commun() {
        let volumes = include_str!("shaders/volumes.wesl");
        let compose = include_str!("shaders/volumes_compose.wesl");
        let temps = include_str!("shaders/volumes_temps.wesl");
        assert_eq!(bloc(volumes, "struct Volumes {"), bloc(compose, "struct Volumes {"));
        assert_eq!(bloc(volumes, "struct Volumes {"), bloc(temps, "struct Volumes {"));
        assert_eq!(bloc(volumes, "struct Nuee {"), bloc(compose, "struct Nuee {"));
        assert_eq!(bloc(volumes, "struct Nuee {"), bloc(temps, "struct Nuee {"));
        // Les nuages et leur ombre sont au même endroit.
        assert_eq!(bloc(volumes, "fn forme("), bloc(compose, "fn forme("));
    }

    /// Un shader refusé ne se verrait qu'à l'écran : la passe disparaît, sans erreur du jeu.
    #[test]
    fn les_shaders_sont_valides() {
        for corps in [
            include_str!("shaders/volumes.wesl"),
            include_str!("shaders/volumes_compose.wesl"),
            include_str!("shaders/volumes_temps.wesl"),
        ] {
            let (_, corps) = corps.split_once("::FullscreenVertexOutput;\n").unwrap();
            // Ce qu'ils importent de Bevy.
            let source = format!(
                "struct FullscreenVertexOutput {{ @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }}\n{corps}"
            );
            let module =
                naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            let mut v = Validator::new(ValidationFlags::all(), Capabilities::empty());
            if let Err(e) = v.validate(&module) {
                panic!("{}", e.emit_to_string(&source));
            }
            let u = module.types.iter().find(|(_, t)| t.name.as_deref() == Some("Volumes")).unwrap().1;
            let naga::TypeInner::Struct { span, .. } = u.inner else { panic!("{u:?}") };
            assert_eq!(u64::from(span), Volumes::min_size().get());
        }
    }

    /// Part du ciel que bouche la couche en volume, vue du sol, pour cette couverture demandée (même calcul que
    /// `forme` et `couche` dans `volumes.wesl`, sans le détail).
    fn part_bouchee(bruit: &[u8], n: usize, couverture: f32) -> f32 {
        let (seuil, epaisseur) = (crate::nuages::seuil(couverture), crate::nuages::epaisseur(couverture));
        let lisse = |a: f32, b: f32, x: f32| {
            let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        const PAS: usize = 32;
        let bouche = |x: usize, y: usize| {
            let opacite: f32 = (0..PAS)
                .map(|k| {
                    let h = (k as f32 + 0.5) / PAS as f32;
                    let z = ((1000.0 + h * epaisseur) / 3000.0 * n as f32) as usize % n;
                    let r = f32::from(bruit[(z * n * n + y * n + x) * 4]) / 255.0;
                    let profil = lisse(0.0, 0.12, h) * (1.0 - lisse(0.55, 1.0, h));
                    ((r * profil - seuil) / 0.15).clamp(0.0, 1.0)
                })
                .sum();
            opacite * epaisseur / PAS as f32 * 0.015 > 0.7
        };
        (0..n * n).filter(|i| bouche(i % n, i / n)).count() as f32 / (n * n) as f32
    }

    #[test]
    fn la_couverture_est_celle_de_la_meteo() {
        let n = 64;
        let bruit = bruit_3d(n as u32);
        for voulue in [0.2, 0.5, 0.8] {
            let part = part_bouchee(&bruit, n, voulue);
            assert!((part - voulue).abs() < 0.12, "{voulue} : {part}");
        }
        assert!(part_bouchee(&bruit, n, 1.0) > 0.95);
    }

    #[test]
    fn bruit_tuilable_et_varie() {
        let n = 16;
        let b = bruit_3d(n);
        assert_eq!(b.len(), (n * n * n * 4) as usize);
        let r: Vec<u8> = b.chunks(4).map(|v| v[0]).collect();
        let min = *r.iter().min().unwrap();
        let max = *r.iter().max().unwrap();
        assert!(max - min > 60, "bruit trop plat : {min}..{max}");
        // Période : perlin en 0 et en 1 (une période) identiques.
        assert!((perlin([0.3, 0.7, 0.1], 4, 1) - perlin([4.3, 0.7, 0.1], 4, 1)).abs() < 1e-5);
        assert!((worley([0.3, 0.7, 0.1], 4, 1) - worley([0.3, 4.7, 0.1], 4, 1)).abs() < 1e-5);
    }
}
