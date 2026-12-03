//! Matériaux du client : couches plates (carte, population,
//! densités) et globe. Portés de P-26 (`MatCarte`, `MatGlobe`).
//!
//! Ces couches sont dessinées dans l'ordre, sans écrire la profondeur : l'ordre
//! vient de `depth_bias`, qui trie aussi les objets transparents (le globe
//! d'abord, puis la carte des niveaux grossiers aux fins, la population, les
//! densités). Comme des calques empilés : le dernier posé est au-dessus. Le
//! relief, opaque, cache les couches plates (posées à z = 0) là où il est.

use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{
    ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline, MaterialPipeline,
    MaterialPipelineKey,
};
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
    /// Teinte (rgb, multipliée) : l'éclairage du sol, au sol seulement.
    #[uniform(3)]
    pub teinte: Vec4,
    /// Brume : couleur (rgb) et part (w) du brouillard.
    #[uniform(4)]
    pub brume: Vec4,
    /// Ordre de dessin (voir le module).
    pub ordre: f32,
}

impl MatPlat {
    /// Couche d'image `image`, opaque, à l'ordre `ordre`.
    pub fn new(image: Handle<Image>, ordre: f32) -> MatPlat {
        MatPlat { reglage: Vec4::new(1.0, 0.0, 0.0, 0.0), image, teinte: Vec4::ONE, brume: Vec4::ZERO, ordre }
    }
}

/// Sans écriture ni biais de profondeur, test `test` : l'ordre décide entre couches.
fn couche(d: &mut RenderPipelineDescriptor, test: CompareFunction) {
    if let Some(s) = d.depth_stencil.as_mut() {
        s.depth_compare = Some(test);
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
        // Le relief (opaque) cache la carte à plat ; au-delà du relief, la carte se voit.
        couche(d, CompareFunction::GreaterEqual);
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
        couche(d, CompareFunction::Always);
        Ok(())
    }
}

/// Façades des bâtiments (B-02) : extension du matériau standard, dont le
/// shader (`facade.wesl`) dessine fenêtres, portes et vitrines. Un matériau
/// par style régional : ses paramètres de façade sont des uniformes.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct Facade {
    /// x, y : fondu entre ces tailles d'une case à l'écran (pixels).
    #[uniform(100)]
    pub reglage: Vec4,
    /// Parts : volets fermés, vitres brisées, fenêtres murées, bâtiments à balcons.
    #[uniform(101)]
    pub parts: Vec4,
    /// x, y : largeur et hauteur moyennes d'une fenêtre (part de la case) ; z : nombre de couleurs de volets.
    #[uniform(102)]
    pub fenetre: Vec4,
    /// Couleurs des volets (linéaires).
    #[uniform(103)]
    pub volets: [Vec4; 4],
    /// Grain des matériaux (`batiments.p24t`) ; absent : teintes unies (reglage.z = 0).
    #[texture(104, dimension = "2d_array")]
    #[sampler(105)]
    pub grain: Option<Handle<Image>>,
    /// Trous (C-06, module `transparence`) : position dans le rendu (xyz) et rayon (w, m)
    /// des unités devant lesquelles les bâtiments sont tramés.
    #[uniform(106)]
    pub trous: [Vec4; crate::transparence::TROUS],
    /// x : nombre de trous.
    #[uniform(107)]
    pub nombre_trous: Vec4,
}

impl Facade {
    /// Matériau d'un style : fondu entre 4 et 10 pixels par case ; `grain` : tableau du grain.
    pub fn new(f: &beta1_common::affichage::Facade, grain: Option<Handle<Image>>) -> Facade {
        let pc = |v: u8| f32::from(v) / 100.0;
        let mut volets = [Vec4::ONE; 4];
        for (v, t) in volets.iter_mut().zip(&f.volets) {
            let c = Color::srgb_u8(t[0], t[1], t[2]).to_linear();
            *v = Vec4::new(c.red, c.green, c.blue, 1.0);
        }
        Facade {
            reglage: Vec4::new(4.0, 10.0, if grain.is_some() { 1.0 } else { 0.0 }, f32::from(f.travee_dm) / 10.0),
            parts: Vec4::new(pc(f.volets_fermes), pc(f.vitres_brisees), pc(f.fenetres_murees), pc(f.balcons)),
            fenetre: Vec4::new(pc(f.fenetre_largeur), pc(f.fenetre_hauteur), f.volets.len().max(1) as f32, 0.0),
            volets,
            grain,
            trous: [Vec4::ZERO; crate::transparence::TROUS],
            nombre_trous: Vec4::ZERO,
        }
    }
}

impl MaterialExtension for Facade {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/facade.wesl".into()
    }
    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/facade_prepasse.wesl".into()
    }
}

/// Matériau des bâtiments.
pub type MatBatiment = ExtendedMaterial<StandardMaterial, Facade>;

/// Sol du relief (E-01) : extension du matériau standard, dont le shader
/// (`sol.wesl`) mélange teintes et grains des classes des quatre cases de 2 m
/// voisines (`sol::classes`). Un matériau par tile : sa carte des classes.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SolExt {
    /// z : force du grain (0 sans le tableau).
    #[uniform(100)]
    pub reglage: Vec4,
    /// Par classe : teinte linéaire, force du grain.
    #[uniform(101)]
    pub teintes: [Vec4; 16],
    /// Par classe : couche du grain, répétition (m).
    #[uniform(102)]
    pub couches: [Vec4; 16],
    /// Carte des classes de la tile (`R8Uint`, 500 × 500, ligne 0 au sud).
    #[texture(103, sample_type = "u_int")]
    pub classes: Handle<Image>,
    /// Grain du sol (`sol.p24t`).
    #[texture(104, dimension = "2d_array")]
    #[sampler(105)]
    pub grain: Option<Handle<Image>>,
}

impl SolExt {
    /// Sol d'une tile.
    pub fn new(classes: Handle<Image>, grain: Option<Handle<Image>>) -> SolExt {
        let (mut teintes, mut couches) = ([Vec4::ZERO; 16], [Vec4::ONE; 16]);
        for (k, r) in crate::sol::CLASSES.iter().enumerate() {
            let c = Color::srgb_u8(r.teinte[0], r.teinte[1], r.teinte[2]).to_linear();
            teintes[k] = Vec4::new(c.red, c.green, c.blue, r.force);
            couches[k] = Vec4::new(f32::from(r.couche), r.echelle, 0.0, 0.0);
        }
        SolExt {
            reglage: Vec4::new(0.0, 0.0, if grain.is_some() { 1.0 } else { 0.0 }, 0.0),
            teintes,
            couches,
            classes,
            grain,
        }
    }
}

impl MaterialExtension for SolExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/sol.wesl".into()
    }
}

/// Matériau du sol.
pub type MatSol = ExtendedMaterial<StandardMaterial, SolExt>;

/// Mer au large (module `mer`) : teinte et grain de la classe « mer » du sol, dans le
/// repère du monde (`mer.wesl`).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct MerExt {
    /// Teinte linéaire (rgb), force du grain (a ; 0 sans le tableau).
    #[uniform(100)]
    pub teinte: Vec4,
    /// x : couche du grain ; y : répétition (m).
    #[uniform(101)]
    pub reglage: Vec4,
    /// Grain du sol (`sol.p24t`).
    #[texture(104, dimension = "2d_array")]
    #[sampler(105)]
    pub grain: Option<Handle<Image>>,
}

impl MaterialExtension for MerExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/mer.wesl".into()
    }
}

/// Matériau de la mer au large.
pub type MatMer = ExtendedMaterial<StandardMaterial, MerExt>;

/// Arbres (B-04, E-01, A-11) : extension du matériau standard dont le vertex
/// shader (`arbres.wesl`) plie chaque arbre dans le sens du vent, ombre
/// comprise, et dont le fragment shader (`arbres_plat.wesl`) lit la couche de
/// texture de chaque sommet (écorce, feuillage découpé) ; la prépasse
/// (`arbres_prepasse.wesl`) découpe le feuillage de la même façon, pour les ombres.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct Vent {
    /// xy : vent (m/s, repère du rendu, sens où va l'air) ; z : rafales (m/s) ; w : temps (s, borné).
    #[uniform(100)]
    pub vent: Vec4,
    /// Textures des arbres (`arbres.p24t`), une couche par écorce ou feuillage.
    #[texture(101, dimension = "2d_array")]
    #[sampler(102)]
    pub textures: Option<Handle<Image>>,
}

impl MaterialExtension for Vent {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/arbres.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/arbres.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/arbres_plat.wesl".into()
    }
    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/arbres_prepasse.wesl".into()
    }
}

/// Matériau des arbres.
pub type MatArbre = ExtendedMaterial<StandardMaterial, Vent>;

/// Zombies animés (`crate::foule`) : extension du matériau standard dont le vertex
/// shader (`foule.wesl`, `foule_ombre.wesl` pour les ombres) lit la position et la
/// normale de chaque sommet dans la texture d'animation, à la ligne de l'image
/// donnée par le `MeshTag` de l'instance.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct FouleExt {
    /// Une ligne par image, un texel (position, normale codée) par sommet.
    #[texture(100, sample_type = "float", filterable = false, visibility(vertex))]
    pub vat: Handle<Image>,
}

impl MaterialExtension for FouleExt {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/foule.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/foule_ombre.wesl".into()
    }
}

/// Matériau des zombies.
pub type MatFoule = ExtendedMaterial<StandardMaterial, FouleExt>;

/// Silhouette à travers les murs (C-06, module `silhouettes`) : dessinée après les
/// objets opaques, sans test ni écriture de profondeur ; `silhouette.wesl` compare
/// lui-même à la prépasse de profondeur. Base : sans lumière, en transparence.
fn silhouette(d: &mut RenderPipelineDescriptor) {
    couche(d, CompareFunction::Always);
    d.primitive.cull_mode = None;
}

/// Base des matériaux de silhouette.
pub fn base_silhouette() -> StandardMaterial {
    StandardMaterial { unlit: true, alpha_mode: AlphaMode::Blend, cull_mode: None, ..default() }
}

/// Silhouette d'un véhicule : couleur, marge (m, à l'échelle de la pièce).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SilhouetteExt {
    #[uniform(101)]
    pub couleur: Vec4,
    /// x : marge ; y : 1 (référence : l'origine de la pièce).
    #[uniform(102)]
    pub reglage: Vec4,
}

impl MaterialExtension for SilhouetteExt {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/silhouette_vehicule.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/silhouette.wesl".into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        silhouette(d);
        Ok(())
    }
}

/// Matériau des silhouettes des véhicules.
pub type MatSilhouette = ExtendedMaterial<StandardMaterial, SilhouetteExt>;

/// Silhouette d'un zombie : la texture d'animation de sa variante, couleur, marge (m).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SilhouetteFouleExt {
    #[texture(100, sample_type = "float", filterable = false, visibility(vertex))]
    pub vat: Handle<Image>,
    #[uniform(101)]
    pub couleur: Vec4,
    /// x : marge ; y : 0 (référence : le fragment).
    #[uniform(102)]
    pub reglage: Vec4,
}

impl MaterialExtension for SilhouetteFouleExt {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/foule.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/silhouette.wesl".into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        silhouette(d);
        Ok(())
    }
}

/// Matériau des silhouettes des zombies.
pub type MatSilhouetteFoule = ExtendedMaterial<StandardMaterial, SilhouetteFouleExt>;

/// Couleur d'une silhouette : celle de la charte, à demi transparente.
pub fn couleur_silhouette(c: Color) -> Vec4 {
    let l = c.to_linear();
    Vec4::new(l.red, l.green, l.blue, 0.7)
}

/// Matériaux et shaders (intégrés au binaire).
pub struct RenduPlugin;

impl Plugin for RenduPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/plat.wesl");
        bevy::asset::embedded_asset!(app, "shaders/globe.wesl");
        bevy::asset::embedded_asset!(app, "shaders/facade.wesl");
        bevy::asset::embedded_asset!(app, "shaders/facade_prepasse.wesl");
        bevy::asset::embedded_asset!(app, "shaders/sol.wesl");
        bevy::asset::embedded_asset!(app, "shaders/arbres.wesl");
        bevy::asset::embedded_asset!(app, "shaders/arbres_plat.wesl");
        bevy::asset::embedded_asset!(app, "shaders/arbres_prepasse.wesl");
        bevy::asset::embedded_asset!(app, "shaders/foule.wesl");
        bevy::asset::embedded_asset!(app, "shaders/foule_ombre.wesl");
        bevy::asset::embedded_asset!(app, "shaders/silhouette.wesl");
        bevy::asset::embedded_asset!(app, "shaders/mer.wesl");
        bevy::asset::embedded_asset!(app, "shaders/silhouette_vehicule.wesl");
        app.add_plugins((
            MaterialPlugin::<MatPlat>::default(),
            MaterialPlugin::<MatGlobe>::default(),
            MaterialPlugin::<MatBatiment>::default(),
            MaterialPlugin::<MatSol>::default(),
            MaterialPlugin::<MatArbre>::default(),
            MaterialPlugin::<MatFoule>::default(),
            MaterialPlugin::<MatSilhouette>::default(),
            MaterialPlugin::<MatMer>::default(),
            MaterialPlugin::<MatSilhouetteFoule>::default(),
        ));
    }
}
