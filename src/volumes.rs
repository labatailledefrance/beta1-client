//! Moteur volumétrique (E-01, P-27) : nuages et champignons nucléaires dessinés par lancer de
//! rayons dans un volume (raymarching) : pour chaque pixel, on avance par pas le long du rayon
//! de vue en cumulant densité et lumière. Deux passes, après le tonemapping et avant la passe
//! pixel art (qui s'applique donc par-dessus) :
//!
//! 1. **Volume**, en résolution réduite (`LBDF_P27_RES`, 2 par défaut), un pixel par bloc de 2 × 2
//!    (l'un des quatre, tour à tour) : lumière diffusée et émise (rgb), transmission (a), et distance
//!    moyenne du volume (seconde cible), arrêtées à la profondeur de la scène ;
//! 2. **Reprojection** : chaque pixel non calculé reprend l'historique là où ce point du volume
//!    était à l'image précédente (borné par ses voisins frais : pas de traînée), sinon son voisin
//!    frais ; sans l'historique quand l'image change d'un coup (éclair, saut de caméra) ;
//! 3. **Composition**, en pleine résolution : scène × ombre des nuages et des fumées au sol × transmission + lumière, puis
//!    le halo de la boule de feu.
//!
//! Sources de densité : les boules de feu et leurs champignons (`crate::nucleaire`), la couche
//! nuageuse de la météo (`crate::nuages`), la fumée des grands incendies (`crate::panaches`). Une texture de bruit 3D tuilable (Perlin-Worley, 128³) est calculée
//! une fois au démarrage.

use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::{Core3dSystems, FullscreenShader, schedule::Core3d};
use bevy::prelude::*;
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
use crate::plein_ecran::{self, ParFormat, description, dessiner, effacer};

/// Côté de la texture de bruit (voxels) ; dans les essais, qui n'en regardent pas l'image, de quoi ne pas l'attendre.
const BRUIT: u32 = if cfg!(test) { 32 } else { 128 };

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
    /// De combien le vent a déporté sa tête (m, xy) ; z : ce qu'on voit de sa matière (1 : toute).
    pub vent: Vec4,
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
        vent: Vec4::ZERO,
    };

    /// Son âge (s), s'il y a une explosion.
    pub fn age(&self) -> Option<f32> {
        (self.pied.w >= 0.0).then_some(self.pied.w)
    }
}

/// Réglages de l'image, en uniformes (demandés par `crate::nucleaire`, [`Dessiner`] ; posés sur la caméra principale).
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
    /// Couche nuageuse : x : -, altitudes de la base la plus basse et du sommet le plus haut (m), 1 s'il y en a une.
    pub couche: Vec4,
    /// Du repère du rendu à celui du bruit des nuages (m) ; z : part de la lumière du sol que retire l'ombre d'une
    /// fumée d'incendie ; w : -.
    pub defile: Vec4,
    /// Carte du relief et des feux autour du point zéro : demi-côté (m), feux (1 si la carte en
    /// porte), rayon de la fumée de l'éclair (m), âge de la carte (s).
    pub relief: Vec4,
    /// Vent (m/s, repère du rendu) à la hauteur du nuage de la première explosion ; z : -, w : -.
    pub vent_haut: Vec4,
    /// Matrice monde → clip de l'image précédente (reprojection).
    pub clip_avant: Mat4,
    /// Image : parité (x), pixel calculé du bloc 2 × 2 (y, 0 à 3), sans l'historique (z), rang (w).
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
    /// Champ des nuages (`crate::nuages::champ`) : son milieu (xy, repère du rendu), son demi-côté (m), altitude du sol (m).
    pub champ: Vec4,
    /// Éclair en cours : où il tombe (xy, repère du rendu), son éclat (0 à 1) ; w : densité de la brume devant les nuages
    /// (1/m).
    pub foudre: Vec4,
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

/// Le temps qu'il fait autour de la vue (`crate::nuages::champ`) : seuil du bruit, base et sommet des nuages au-dessus du
/// sol (m), force de l'orage ; `Rgba16Float`, filtrée par le matériel.
#[derive(Resource, Clone, bevy::render::extract_resource::ExtractResource)]
#[extract_app(RenderApp)]
pub struct NuagesVolumes(pub Handle<Image>);

/// Côté du champ des nuages (mailles).
pub const NUAGES: u32 = 64;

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
            u.foudre.w = 3.0 / portee_des_nuages(e.visibilite);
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

/// D'aussi loin que l'on voit les nuages à travers la brume (m). La visibilité de la météo s'arrête à celle d'un air clair,
/// où l'on voit en fait un orage à des centaines de kilomètres.
fn portee_des_nuages(visibilite: f32) -> f32 {
    let v = visibilite.max(500.0);
    let clair = ((v / beta1_common::protocol::VISIBILITE_CLAIRE - 0.5) / 0.5).clamp(0.0, 1.0);
    v * (1.0 + 9.0 * clair * clair)
}

/// Facteur de résolution de la passe de volume (`LBDF_P27_RES`, 1 à 8 ; 2 par défaut).
pub fn facteur() -> u32 {
    static F: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *F.get_or_init(|| std::env::var("LBDF_P27_RES").ok().and_then(|v| v.parse().ok()).unwrap_or(2).clamp(1, 8))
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
            bevy::render::extract_resource::ExtractResourcePlugin::<NuagesVolumes>::default(),
        ))
        .add_message::<Dessiner>()
        .add_systems(Startup, creer_cartes)
        .add_systems(Update, recevoir.in_set(Reception));
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.add_systems(RenderStartup, pipeline)
            .add_systems(Render, preparer.in_set(RenderSystems::Prepare))
            .add_systems(Render, textures.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                passe
                    .in_set(Core3dSystems::PostProcess)
                    .after(tonemapping)
                    .before(plein_ecran::passe::<crate::pixel::Pixel>),
            );
    }
}

/// Ce que la passe dessine à cette image, écrit avant [`Reception`].
#[derive(Message, Clone, Copy)]
pub struct Dessiner(pub Volumes);

/// La caméra du monde prend ce qu'elle dessine ([`Dessiner`], phase Update).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reception;

fn recevoir(
    mut lus: MessageReader<Dessiner>,
    mut cameras: Query<(Entity, Option<&mut Volumes>), With<crate::app::CameraPrincipale>>,
    mut commands: Commands,
) {
    let (Some(&Dessiner(u)), Ok((camera, volumes))) = (lus.read().last(), cameras.single_mut()) else { return };
    match volumes {
        Some(mut v) => *v = u,
        None => {
            commands.entity(camera).insert(u);
        }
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
    commands.insert_resource(NuagesVolumes(carte(NUAGES)));
}

#[derive(Resource)]
pub(crate) struct VolumesPipeline {
    layout: BindGroupLayoutDescriptor,
    layout_temps: BindGroupLayoutDescriptor,
    layout_compose: BindGroupLayoutDescriptor,
    volume: CachedRenderPipelineId,
    temps: CachedRenderPipelineId,
    compose: ParFormat,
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
    let shader = |nom: &str| assets.load(format!("embedded://beta1_client/shaders/{nom}.wesl"));
    let vers_deux_cibles = |mut d: RenderPipelineDescriptor| {
        if let Some(f) = d.fragment.as_mut() {
            f.targets.clone_from(&deux_cibles);
        }
        d
    };
    let desc_temps = description("volumes_temps", shader("volumes_temps"), &layout_temps, &plein);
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
                texture_2d(TextureSampleType::Float { filterable: true }),
                texture_2d(TextureSampleType::Float { filterable: true }),
            ),
        ),
    );
    let desc_volume = description("volumes", shader("volumes"), &layout, &plein);
    let desc_compose = description("volumes_compose", shader("volumes_compose"), &layout_compose, &plein);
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
        desc_volume: vers_deux_cibles(desc_volume),
        desc_temps: vers_deux_cibles(desc_temps),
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
            compose: ParFormat::new(pd.desc_compose.clone()),
            bruit: pd.bruit.clone(),
            lineaire: pd.lineaire.clone(),
            proche: pd.proche.clone(),
        });
        commands.remove_resource::<VolumesPendant>();
        return;
    }
    if let Some(mut p) = p {
        p.compose.preparer(&cache, vues.iter());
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
        let mut texture = |nom: &'static str, format: TextureFormat, part: u32| {
            plein_ecran::texture(&mut cache, &dev, nom, (v.viewport.zw(), part), format)
        };
        // Un pixel calculé par bloc de 2 × 2 de l'historique.
        let nouveau = (texture("volumes_nouveau", FORMAT, 2 * f), texture("volumes_nouveau_d", FORMAT_DISTANCE, 2 * f));
        let a = (texture("volumes_histoire_a", FORMAT, f), texture("volumes_histoire_a_d", FORMAT_DISTANCE, f));
        let b = (texture("volumes_histoire_b", FORMAT, f), texture("volumes_histoire_b_d", FORMAT_DISTANCE, f));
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
    (relief, feux, nuages): (Option<Res<ReliefVolumes>>, Option<Res<FeuxVolumes>>, Option<Res<NuagesVolumes>>),
    images: Res<bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>>,
    mut ctx: RenderContext,
) {
    let (cible, ev, reglages, idx, pre, tex) = vue.into_inner();
    let Some(carte) = relief.as_ref().and_then(|r| images.get(&r.0)) else { return };
    let Some(carte_feux) = feux.as_ref().and_then(|f| images.get(&f.0)) else { return };
    let Some(carte_nuages) = nuages.as_ref().and_then(|n| images.get(&n.0)) else { return };
    if !reglages.actif() {
        return;
    }
    let Some(p) = p else { return };
    let (Some(pl_volume), Some(pl_temps), Some(pl_compose), Some(u), Some(prof)) = (
        cache.get_render_pipeline(p.volume),
        cache.get_render_pipeline(p.temps),
        p.compose.pret(&cache, ev),
        uni.uniforms().binding(),
        pre.depth_only_view(),
    ) else {
        return;
    };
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
            &carte_nuages.texture_view,
        )),
    );
    let cibles = [effacer(&tex.nouveau.0.default_view), effacer(&tex.nouveau.1.default_view)];
    dessiner(&mut ctx, "volumes", &cibles, pl_volume, (&bg, idx.index()));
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
    let cibles = [effacer(&tex.courant.0.default_view), effacer(&tex.courant.1.default_view)];
    dessiner(&mut ctx, "volumes_temps", &cibles, pl_temps, (&bg, idx.index()));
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
            &carte_feux.texture_view,
            &carte_nuages.texture_view,
        )),
    );
    dessiner(&mut ctx, "volumes_compose", &[effacer(post.destination)], pl_compose, (&bg, idx.index()));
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

/// Bruit cellulaire (Worley) inversé : un point par cellule, tiré une fois, et la même grille répétée tous les `periode`
/// cellules (une puissance de deux).
struct Cellules {
    periode: i32,
    /// Place du point de chaque cellule dans la sienne.
    points: Vec<[f32; 3]>,
}

impl Cellules {
    fn new(periode: i32, graine: u32) -> Cellules {
        let point = |k: i32| {
            let h = hache3(k % periode, k / periode % periode, k / (periode * periode), graine);
            [alea(h), alea(hache(h ^ 0x9e37_79b9)), alea(hache(h ^ 0x85eb_ca6b))]
        };
        Cellules { periode, points: (0..periode.pow(3)).map(point).collect() }
    }

    /// Le bruit en `p` (unités de cellule) : 1 sur un point, 0 loin de tous (des bosses rondes : la forme des cumulus).
    fn bruit(&self, p: [f32; 3]) -> f32 {
        let i = p.map(|c| c.floor() as i32);
        let masque = self.periode - 1;
        let mut d2 = f32::MAX;
        for z in i[2] - 1..=i[2] + 1 {
            for y in i[1] - 1..=i[1] + 1 {
                let rangee = ((z & masque) * self.periode + (y & masque)) * self.periode;
                for x in i[0] - 1..=i[0] + 1 {
                    let q = self.points[(rangee + (x & masque)) as usize];
                    let d = [p[0] - (x as f32 + q[0]), p[1] - (y as f32 + q[1]), p[2] - (z as f32 + q[2])];
                    d2 = d2.min(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
                }
            }
        }
        (1.0 - d2.sqrt()).clamp(0.0, 1.0)
    }
}

/// Texture de bruit tuilable, `n`³ voxels RGBA8 : R Perlin-Worley (formes), G, B, A Worley de
/// fréquence croissante (détail, érosion des bords). Calculée sur tous les cœurs.
fn bruit_3d(n: u32) -> Vec<u8> {
    let n = n as usize;
    let mut sortie = vec![0u8; n * n * n * 4];
    // Par canal : trois grilles, chacune deux fois plus fine que la précédente.
    let grilles = [(4, 101), (8, 201), (16, 301), (32, 401)]
        .map(|(f, g)| [(f, g), (2 * f, g + 1), (4 * f, g + 2)].map(|(f, g)| Cellules::new(f, g)));
    let grilles = &grilles;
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
                    let w = |canal: usize| {
                        let [large, moyen, fin] = grilles[canal].each_ref().map(|g| g.bruit(a(g.periode)));
                        0.625 * large + 0.25 * moyen + 0.125 * fin
                    };
                    let w1 = w(0);
                    // Perlin-Worley : le Perlin remappé par le Worley (bords en bosses).
                    let pw = (perl - (1.0 - w1)).max(0.0) / w1.max(1e-3);
                    let pw = (0.5 * pw + 0.5 * perl * w1).clamp(0.0, 1.0);
                    let px = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    v[0] = px(pw);
                    v[1] = px(w(1));
                    v[2] = px(w(2));
                    v[3] = px(w(3));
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
        // Les nuages, les fumées et leurs ombres sont au même endroit.
        for commun in [
            "fn forme(",
            "fn hauteur(",
            "fn temps_en(",
            "fn masse(",
            "fn tour(",
            "fn sat(",
            "fn feux_en(",
            "struct Panache {",
            "fn panache(",
            "fn condensee(",
        ] {
            assert_eq!(bloc(volumes, commun), bloc(compose, commun));
        }
        for sigma in ["const SIGMA_PANACHE", "const SIGMA_PYROCUMULUS"] {
            let ligne = |s: &str| s.lines().find(|l| l.starts_with(sigma)).map(str::to_owned);
            assert!(ligne(volumes).is_some() && ligne(volumes) == ligne(compose), "{sigma}");
        }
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
        // Au point le plus proche, le bruit répété ; `p` : en périodes.
        let lire = |p: [f32; 3], canal: usize| {
            let [x, y, z] = p.map(|x| (x.rem_euclid(1.0) * n as f32) as usize % n);
            f32::from(bruit[((z * n + y) * n + x) * 4 + canal]) / 255.0
        };
        let couvert = ((0.45 - seuil) / 0.45).clamp(0.0, 1.0);
        let bouche = |x: f32, y: f32| {
            let large = |canal| lire([x / 33_000.0, y / 33_000.0, 0.37], canal);
            let (choix, banc) = (lisse(0.4, 0.6, large(1)), (0.5 - large(2)) * 0.5 * couvert * (1.0 - couvert));
            let opacite: f32 = (0..PAS)
                .map(|k| {
                    let h = (k as f32 + 0.5) / PAS as f32;
                    let z = (1000.0 + h * epaisseur) / 3000.0;
                    let a = lire([x / 9000.0, y / 9000.0, z], 0);
                    let b = lire([y / 11_000.0, x / 11_000.0, z + 0.5], 0);
                    let profil = lisse(0.0, 0.12, h) * (1.0 - lisse(0.55, 1.0, h));
                    (((a + (b - a) * choix) * profil - seuil - banc) / 0.15).clamp(0.0, 1.0)
                })
                .sum();
            opacite * epaisseur / PAS as f32 * 0.015 > 0.7
        };
        // Toute la répétition du motif : 99 km.
        const COTE: usize = 100;
        let bouches = (0..COTE * COTE).filter(|i| bouche((i % COTE) as f32 * 991.0, (i / COTE) as f32 * 991.0));
        bouches.count() as f32 / (COTE * COTE) as f32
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
        let g = Cellules::new(4, 1);
        assert!((g.bruit([0.3, 0.7, 0.1]) - g.bruit([0.3, 4.7, 0.1])).abs() < 1e-5);
        // Un point est au sommet de sa bosse.
        let q = g.points[(2 * 4 + 1) * 4 + 3];
        assert_eq!(g.bruit([3.0 + q[0], 1.0 + q[1], 2.0 + q[2]]), 1.0);
    }
}
