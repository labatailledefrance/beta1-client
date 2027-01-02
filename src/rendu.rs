//! Matériaux du client : couches plates (carte, population,
//! densités) et globe. Portés de P-26 (`MatCarte`, `MatGlobe`).
//!
//! Ces couches sont dessinées dans l'ordre, sans écrire la profondeur : l'ordre
//! vient de `depth_bias`, qui trie aussi les objets transparents (le globe
//! d'abord, puis la carte des niveaux grossiers aux fins, la population, les
//! densités). Comme des calques empilés : le dernier posé est au-dessus. Le
//! relief, opaque, cache les couches plates (posées à z = 0) là où il est,
//! sauf la carte qui paraît par-dessus lui quand on s'éloigne (C-02).

pub(crate) mod couche;

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::{Indices, MeshTag, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeDescriptor};
use bevy::pbr::{
    ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline, MaterialPipeline,
    MaterialPipelineKey, MeshPipelineKey,
};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    TextureDataOrder, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

use beta1_common::geo::TileId;

use crate::batiments::ALLUMEES;
use crate::effets;
use crate::maillage::Brut;
use crate::matieres::{self, Matieres};
use crate::modeles_arbres::COUCHES_MAX;
use crate::options::unir;
use crate::relief_fin;

/// Lumière du monde, soleil ou lune (les aperçus de l'interface ont la leur).
#[derive(Component)]
pub struct Soleil;

/// Calque de ce que la caméra du monde montre et que la mer ne reflète pas ([`crate::reflets`]).
pub(crate) const CALQUE_SANS_REFLET: usize = 8;

/// Calque du monde, celui de tout ce qui n'en demande pas d'autre.
pub(crate) const CALQUE_MONDE: usize = 0;

/// Échantillonnage d'une texture répétée, anisotrope : le grain reste net en vue rasante.
pub fn repete() -> ImageSamplerDescriptor {
    ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 16,
        ..Default::default()
    }
}

/// Image d'un tableau de textures sRGB (`crate::grain`), mipmaps compris.
pub fn image_tableau(g: crate::grain::Tableau, sampler: ImageSamplerDescriptor) -> Image {
    tableau([g.cote, g.couches, g.niveaux], g.octets, TextureFormat::Rgba8UnormSrgb, sampler)
}

/// Image d'un tableau de textures : côté, couches, niveaux de mipmaps ; `octets` couche par couche.
fn tableau(
    [cote, couches, niveaux]: [u32; 3],
    octets: Vec<u8>,
    format: TextureFormat,
    sampler: ImageSamplerDescriptor,
) -> Image {
    let taille = Extent3d { width: cote, height: cote, depth_or_array_layers: couches };
    let mut image = Image::new_uninit(taille, TextureDimension::D2, format, RenderAssetUsages::RENDER_WORLD);
    // Les octets portent tous les niveaux : `Image::new` n'en attend qu'un (et le vérifie en
    // compilation de débogage).
    image.data = Some(octets);
    image.texture_descriptor.mip_level_count = niveaux;
    image.data_order = TextureDataOrder::LayerMajor;
    image.texture_view_descriptor =
        Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() });
    image.sampler = ImageSampler::Descriptor(sampler);
    image
}

/// Trace d'un éclair sur une tile ([`crate::point_zero`]) : une valeur par case de 2 m, niveaux réduits compris.
pub fn image_trace((octets, niveaux): (Vec<u8>, u32)) -> Image {
    image_de_tile(crate::sol::COTE, octets, niveaux, TextureFormat::R8Unorm)
}

/// Pentes que le relief de 1 m ajoute au sol d'une tile.
pub fn image_pentes(p: relief_fin::Pentes) -> Image {
    image_de_tile(relief_fin::COTE, p.octets, p.niveaux, TextureFormat::Rg8Snorm)
}

/// Image qui couvre une tile, sans se répéter.
fn image_de_tile(cote: usize, octets: Vec<u8>, niveaux: u32, format: TextureFormat) -> Image {
    let bords = ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        ..repete()
    };
    let mut image = tableau([cote as u32, 1, niveaux], octets, format, bords);
    image.texture_view_descriptor = None;
    image
}

/// Ordre de dessin du globe : avant tout.
pub const ORDRE_GLOBE: f32 = -6e9;
/// Ordre de dessin d'une tuile de la carte de niveau `n` : les grossiers d'abord.
pub fn ordre_carte(n: u32) -> f32 {
    -4e9 - n as f32 * 1e8
}
/// Ordre de dessin de la vue contrôle d'une tuile de niveau `n` (C-02) : au-dessus de la
/// carte, de la population et des densités (elle est opaque), les grossiers d'abord.
pub fn ordre_controle(n: u32) -> f32 {
    -1.5e9 - n as f32 * 1e7
}
/// Ordre de dessin de la carte qui paraît sur le relief ([`MatPlat::dessus`]) : au-dessus de la carte de fond.
pub const ORDRE_FONDU: f32 = -3.5e9;
/// Ordre de dessin de la population, puis des densités.
pub const ORDRE_POPULATION: f32 = -3e9;
/// Voir [`ORDRE_POPULATION`].
pub const ORDRE_DENSITES: f32 = -2e9;

/// Couche plate : une image, une opacité, un ordre de dessin.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(ClePlat)]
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
    /// Par-dessus le relief, au lieu de derrière lui.
    pub dessus: bool,
}

/// Ce qui change la façon de dessiner une couche plate.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClePlat {
    /// Voir [`MatPlat::dessus`].
    dessus: bool,
}

impl From<&MatPlat> for ClePlat {
    fn from(m: &MatPlat) -> ClePlat {
        ClePlat { dessus: m.dessus }
    }
}

impl MatPlat {
    /// Couche d'image `image`, opaque, à l'ordre `ordre`.
    pub fn new(image: Handle<Image>, ordre: f32) -> MatPlat {
        let reglage = Vec4::new(1.0, 0.0, 0.0, 0.0);
        MatPlat { reglage, image, teinte: Vec4::ONE, brume: Vec4::ZERO, ordre, dessus: false }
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

/// Passe principale du feuillage : la prépasse a déjà découpé ses cartes et retenu, en chaque point, la plus proche. Celle-là
/// seule s'éclaire (même profondeur, au bit près : `arbres.wesl` rend des positions invariantes) ; sinon les parties
/// transparentes des cartes de devant passeraient aussi, pour rien, et `DEJA_DECOUPE` dit au shader de ne plus les jeter.
/// Sans prépasse (le reflet de la mer, les aperçus), rien ne change.
fn deja_decoupe(d: &mut RenderPipelineDescriptor, cle: MeshPipelineKey) {
    // Le nom dit la passe : le matériau standard y ajoute un préfixe.
    let principale = d.label.as_deref().is_some_and(|n| n.ends_with("opaque_mesh_pipeline"));
    if principale
        && cle.contains(MeshPipelineKey::DEPTH_PREPASS)
        && let (Some(s), Some(f)) = (d.depth_stencil.as_mut(), d.fragment.as_mut())
    {
        s.depth_compare = Some(CompareFunction::Equal);
        s.depth_write_enabled = Some(false);
        f.shader_defs.push("DEJA_DECOUPE".into());
    }
}

/// Part de la lumière du plein jour que reçoit un effet sans éclairage propre (fumée, eau) ; la nuit, il en reste un peu.
pub(crate) fn clarte(soleil: &Query<&DirectionalLight, With<Soleil>>) -> f32 {
    let jour = soleil.iter().map(|l| l.illuminance).fold(0.0, f32::max);
    (jour / 25_000.0).clamp(0.12, 1.0)
}

/// Dessin d'un effet (flammes, fumée, lueur, halo) : ces attributs des sommets, les deux faces, sans
/// écrire la profondeur ; un `biais` positif le tire devant le sol qui le porte.
pub(crate) fn effet(
    d: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
    attributs: &[VertexAttributeDescriptor],
    biais: i32,
) -> Result<(), SpecializedMeshPipelineError> {
    d.vertex.buffers = vec![layout.0.get_layout(attributs)?];
    d.primitive.cull_mode = None;
    if let Some(s) = d.depth_stencil.as_mut() {
        s.depth_write_enabled = Some(false);
        s.bias.constant = biais;
    }
    Ok(())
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
        cle: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Le relief (opaque) cache la carte à plat ; au-delà du relief, la carte se voit.
        let dessus = cle.bind_group_data.dessus;
        couche(d, if dessus { CompareFunction::Always } else { CompareFunction::GreaterEqual });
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
    /// x, y : fondu entre ces tailles d'une case à l'écran (pixels) ; z : largeur d'une travée (m).
    #[uniform(100)]
    pub reglage: Vec4,
    /// Parts : volets fermés, vitres brisées, fenêtres murées, bâtiments à balcons.
    #[uniform(101)]
    pub parts: Vec4,
    /// x, y : largeur et hauteur moyennes d'une fenêtre (part de la case) ; z : nombre de couleurs de volets ;
    /// w : part des pièces allumées la nuit.
    #[uniform(102)]
    pub fenetre: Vec4,
    /// Couleurs des volets (linéaires).
    #[uniform(103)]
    pub volets: [Vec4; 4],
    /// Matières ([`crate::matieres`]) : couleurs, reliefs, rugosités et creux.
    #[texture(112, dimension = "2d_array")]
    #[sampler(113)]
    pub couleurs: Handle<Image>,
    #[texture(114, dimension = "2d_array")]
    pub reliefs: Handle<Image>,
    #[texture(115, dimension = "2d_array")]
    pub surfaces: Handle<Image>,
    /// Effets allumés ([`crate::effets::tampon`]).
    #[storage(120, read_only, visibility(fragment))]
    pub effets: Handle<ShaderBuffer>,
}

impl Facade {
    /// Matériau d'un style : fondu entre 4 et 10 pixels par case.
    pub fn new(f: &beta1_common::affichage::Facade) -> Facade {
        let pc = |v: u8| f32::from(v) / 100.0;
        let mut volets = [Vec4::ONE; 4];
        for (v, t) in volets.iter_mut().zip(&f.volets) {
            let c = Color::srgb_u8(t[0], t[1], t[2]).to_linear();
            *v = Vec4::new(c.red, c.green, c.blue, 1.0);
        }
        Facade {
            reglage: Vec4::new(4.0, 10.0, f32::from(f.travee_dm) / 10.0, 0.0),
            parts: Vec4::new(pc(f.volets_fermes), pc(f.vitres_brisees), pc(f.fenetres_murees), pc(f.balcons)),
            fenetre: Vec4::new(pc(f.fenetre_largeur), pc(f.fenetre_hauteur), f.volets.len().max(1) as f32, ALLUMEES),
            volets,
            couleurs: matieres::couleurs(),
            reliefs: matieres::reliefs(),
            surfaces: matieres::surfaces(),
            effets: effets::tampon(),
        }
    }
}

impl MaterialExtension for Facade {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/facade.wesl".into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        unir(d);
        Ok(())
    }
}

/// Bâtiments d'une tile, dont des fenêtres s'allument la nuit (G-04) : leur [`MeshTag`] dit aux shaders la force de
/// leurs lumières, de 0 (éteintes) à [`FORCE_MAX`].
#[derive(Component, Debug, Clone, Copy)]
#[require(MeshTag)]
pub struct Eclairable(pub TileId);

/// Force des lumières à la nuit tombée ; `facade.wesl` et `detail.wesl` la connaissent.
pub const FORCE_MAX: u32 = 15;

/// Matériau des bâtiments.
pub type MatBatiment = ExtendedMaterial<StandardMaterial, Facade>;

/// Sol du relief (E-01) : extension du matériau standard, dont le shader
/// (`sol.wesl`) mélange teintes et grains des classes des quatre cases de 2 m
/// voisines (`sol::classes`). Un matériau par tile : sa carte des classes.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SolExt {
    /// x : 1 si un éclair a marqué la tile ; y : classe de la mer ; w : niveau de l'eau (m) d'une tile côtière, [`SANS_MAREE`] sinon.
    #[uniform(100)]
    pub reglage: Vec4,
    /// Par classe : teinte linéaire, force du dessin de sa matière.
    #[uniform(101)]
    pub teintes: [Vec4; 16],
    /// Par classe : couche de sa matière, rugosité d'un aplat, 1 si ses motifs sont appareillés.
    #[uniform(102)]
    pub couches: [Vec4; 16],
    /// Carte des classes de la tile (`R8Uint`, 500 × 500, ligne 0 au sud).
    #[texture(103, sample_type = "u_int")]
    pub classes: Handle<Image>,
    /// Matières ([`crate::matieres`]) : couleurs, reliefs, rugosités et creux.
    #[texture(112, dimension = "2d_array")]
    #[sampler(113)]
    pub couleurs: Handle<Image>,
    #[texture(114, dimension = "2d_array")]
    pub reliefs: Handle<Image>,
    #[texture(115, dimension = "2d_array")]
    pub surfaces: Handle<Image>,
    /// Trace de l'éclair ([`image_trace`]).
    #[texture(106)]
    #[sampler(107)]
    pub trace: Option<Handle<Image>>,
    /// Relief de 1 m : pente d'un texel plein (0 sans la carte), distances (m) de l'œil où il commence à
    /// s'effacer et où il a disparu.
    #[uniform(108)]
    pub fin: Vec4,
    /// Carte de pentes du relief de 1 m ([`image_pentes`]).
    #[texture(109)]
    #[sampler(110)]
    pub pentes: Option<Handle<Image>>,
    /// Effets allumés ([`crate::effets::tampon`]).
    #[storage(120, read_only, visibility(fragment))]
    pub effets: Handle<ShaderBuffer>,
    /// Niveau de la mer, qui mouille le bas des grèves ([`crate::houle`]).
    #[storage(123, read_only, visibility(fragment))]
    pub houle: Handle<ShaderBuffer>,
}

/// Distances (m) de l'œil où le relief de 1 m commence à s'effacer, et où il a disparu.
pub const FIN: [f32; 2] = [600.0, 900.0];

impl SolExt {
    /// Sol d'une tile.
    pub fn new(classes: Handle<Image>) -> SolExt {
        let (mut teintes, mut couches) = ([Vec4::ZERO; 16], [Vec4::ONE; 16]);
        for (k, r) in crate::sol::CLASSES.iter().enumerate() {
            let c = Color::srgb_u8(r.teinte[0], r.teinte[1], r.teinte[2]).to_linear();
            teintes[k] = Vec4::new(c.red, c.green, c.blue, r.force);
            couches[k] = Vec4::new(f32::from(r.couche), r.rugosite, f32::from(r.appareil), 0.0);
        }
        // La mer a sa surface ([`crate::mer`]) : ici, c'est son fond, du sable.
        let [mer, sable] = [crate::sol::classe::MER, crate::sol::classe::SABLE].map(usize::from);
        (teintes[mer], couches[mer]) = (teintes[sable], couches[sable]);
        SolExt {
            reglage: Vec4::new(0.0, mer as f32, 0.0, 0.0),
            teintes,
            couches,
            classes,
            couleurs: matieres::couleurs(),
            reliefs: matieres::reliefs(),
            surfaces: matieres::surfaces(),
            trace: None,
            fin: Vec4::new(0.0, FIN[0], FIN[1], 0.0),
            pentes: None,
            effets: effets::tampon(),
            houle: effets::houle(),
        }
    }

    /// Montre le relief de 1 m de la tile, ou cesse de le montrer.
    pub fn graver(&mut self, pentes: Option<Handle<Image>>) {
        self.fin.x = if pentes.is_some() { relief_fin::PENTE_MAX } else { 0.0 };
        self.pentes = pentes;
    }

    /// Un éclair a marqué la tile (G-05).
    pub fn tracer(&mut self, trace: Handle<Image>) {
        self.reglage.x = 1.0;
        self.trace = Some(trace);
    }
}

impl MaterialExtension for SolExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/sol.wesl".into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        unir(d);
        Ok(())
    }
}

/// Matériau du sol.
pub type MatSol = ExtendedMaterial<StandardMaterial, SolExt>;

/// Routes, carrefours et ponts (C-09) : extension du matériau standard, dont le shader
/// (`routes.wesl`) trace la chaussée, les accotements, les marquages de l'IISR et le béton des
/// ouvrages. Les nombres du marquage viennent de l'affichage (mod `base`), en mètres.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct RouteExt {
    /// Modulations (trait, vide) : T1 et T'1, T2 et T3, T'3 et T4, T'2 puis largeur sous
    /// laquelle il n'y a pas d'axe et retrait des rives.
    #[uniform(100)]
    pub modulations: [Vec4; 4],
    /// Largeur d'une voie, axe continu en amont d'un STOP, lignes de STOP et de cédez-le-passage.
    #[uniform(101)]
    pub lignes: Vec4,
    /// Ligne des feux ; passage piéton : longueur, largeur d'une bande, vide.
    #[uniform(102)]
    pub passage: Vec4,
    /// Voies ferrées : entraxe de deux voies (x) ; nombre de trous (y) ; 1 si un éclair a marqué la tile (z).
    #[uniform(103)]
    pub rails: Vec4,
    /// Trous où rien n'est dessiné (B-05, [`percer`]), deux vecteurs chacun : centre, rayon et demi-longueur
    /// (x, y, z, w), dans le repère du rendu ; altitudes entre lesquelles il perce (x, y) et direction de sa
    /// longueur (z, w). Rond, sa demi-longueur est nulle.
    #[uniform(104)]
    pub trous: [Vec4; 2 * TROUS],
    /// Trace de l'éclair sur la tile ([`image_trace`]), au matériau de ses seules routes.
    #[texture(105)]
    #[sampler(106)]
    pub trace: Option<Handle<Image>>,
    /// Matières ([`crate::matieres`]) : couleurs, reliefs, rugosités et creux.
    #[texture(112, dimension = "2d_array")]
    #[sampler(113)]
    pub couleurs: Handle<Image>,
    #[texture(114, dimension = "2d_array")]
    pub reliefs: Handle<Image>,
    #[texture(115, dimension = "2d_array")]
    pub surfaces: Handle<Image>,
    /// Effets allumés ([`crate::effets::tampon`]).
    #[storage(120, read_only, visibility(fragment))]
    pub effets: Handle<ShaderBuffer>,
}

/// Trous des routes et des ponts, au plus : les plus proches du point visé.
pub const TROUS: usize = 32;

impl RouteExt {
    /// Uniformes du marquage de l'affichage.
    pub fn new(m: &beta1_common::affichage::Marquage) -> RouteExt {
        let v = |x: u32| x as f32 / 1000.0;
        let t = |k: usize| (v(m.modulations[k][0]), v(m.modulations[k][1]));
        let ((a, b), (c, d), (e, f), (g, h), (i, j), (k, l), (n, o)) = (t(0), t(1), t(2), t(3), t(4), t(5), t(6));
        RouteExt {
            modulations: [
                Vec4::new(a, b, c, d),
                Vec4::new(e, f, g, h),
                Vec4::new(i, j, k, l),
                Vec4::new(n, o, v(m.axe_min), v(m.retrait_rive)),
            ],
            lignes: Vec4::new(v(m.voie), v(m.amont), v(m.transversales[0]), v(m.transversales[1])),
            passage: Vec4::new(v(m.transversales[2]), v(m.passage[0]), v(m.passage[1]), v(m.passage[2])),
            rails: Vec4::new(v(m.ouvrages.rails[1]), 0.0, 0.0, 0.0),
            trous: [Vec4::ZERO; 2 * TROUS],
            trace: None,
            couleurs: matieres::couleurs(),
            reliefs: matieres::reliefs(),
            surfaces: matieres::surfaces(),
            effets: effets::tampon(),
        }
    }

    /// Prend les uniformes d'un autre marquage ; la trace de l'éclair reste.
    pub fn regler(&mut self, m: &beta1_common::affichage::Marquage) {
        let trace = self.trace.take();
        *self = RouteExt::new(m);
        if let Some(t) = trace {
            self.tracer(t);
        }
    }

    /// Un éclair a marqué la tile de ces routes (G-05).
    pub fn tracer(&mut self, trace: Handle<Image>) {
        self.rails.z = 1.0;
        self.trace = Some(trace);
    }

    /// Le matériau est percé de ces trous, et d'eux seuls.
    pub fn est_perce(&self, trous: &[[Vec4; 2]]) -> bool {
        self.rails.y == trous.len() as f32 && self.trous.iter().zip(trous.as_flattened()).all(|(a, b)| a == b)
    }
}

/// Perce les routes et les ponts de `trous` ([`TROUS`] au plus). Percé, le matériau est découpé
/// (`AlphaMode::Mask`) : la prépasse et les ombres suivent ; intact, il n'en paie pas le prix.
pub fn percer(m: &mut MatRoute, trous: &[[Vec4; 2]]) {
    let n = trous.len().min(TROUS);
    m.extension.trous = [Vec4::ZERO; 2 * TROUS];
    m.extension.trous[..2 * n].copy_from_slice(trous[..n].as_flattened());
    m.extension.rails.y = n as f32;
    m.base.alpha_mode = if n > 0 { AlphaMode::Mask(0.5) } else { AlphaMode::Opaque };
}

impl MaterialExtension for RouteExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/routes.wesl".into()
    }
    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/routes_prepasse.wesl".into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        unir(d);
        Ok(())
    }
}

/// Matériau des routes et des ponts.
pub type MatRoute = ExtendedMaterial<StandardMaterial, RouteExt>;

/// Matériau des routes : deux faces (tabliers), un peu en avant du relief qu'il recouvre.
pub fn mat_route(m: &beta1_common::affichage::Marquage) -> MatRoute {
    MatRoute {
        base: StandardMaterial { perceptual_roughness: 0.92, cull_mode: None, depth_bias: 8.0, ..default() },
        extension: RouteExt::new(m),
    }
}

/// Bâtiments vus de près (B-02, E-01) : extension du matériau standard ; chaque sommet dit sa
/// matière, sa teinte et son usure, le shader (`detail.wesl`) y pose texture, relief et saleté. Les
/// mêmes textures servent à tous les styles.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct DetailExt {
    /// Matières ([`crate::matieres`]) : couleurs, reliefs, rugosités et creux.
    #[texture(112, dimension = "2d_array")]
    #[sampler(113)]
    pub couleurs: Handle<Image>,
    #[texture(114, dimension = "2d_array")]
    pub reliefs: Handle<Image>,
    #[texture(115, dimension = "2d_array")]
    pub surfaces: Handle<Image>,
    /// Couleurs et découpe des matières ajourées.
    #[texture(103, dimension = "2d_array")]
    pub ajours: Handle<Image>,
    /// Effets allumés ([`crate::effets::tampon`]).
    #[storage(120, read_only, visibility(fragment))]
    pub effets: Handle<ShaderBuffer>,
}

impl MaterialExtension for DetailExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/detail.wesl".into()
    }
    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/detail_prepasse.wesl".into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        unir(d);
        Ok(())
    }
}

/// Matériau des bâtiments vus de près.
pub type MatDetail = ExtendedMaterial<StandardMaterial, DetailExt>;

/// Pose les matières reçues, que tous les matériaux attendent ; rend leurs couches ajourées. Sans elles, tout est uni.
pub fn poser_matieres(m: Option<Matieres>, images: &mut Assets<Image>) -> Option<Handle<Image>> {
    let mut poser = |h: Handle<Image>, taille, octets, format| {
        let _ = images.insert(h.id(), tableau(taille, octets, format, repete()));
    };
    let Some(m) = m else {
        let uni = |px: [u8; 4]| px.repeat(matieres::OPAQUES as usize);
        let taille = [1, matieres::OPAQUES, 1];
        // 0,4 en sRGB : la teinte seule ; à plat ; mat, ouvert au ciel.
        poser(matieres::couleurs(), taille, uni([170, 170, 170, 255]), TextureFormat::Rgba8UnormSrgb);
        poser(matieres::reliefs(), taille, uni([128, 128, 0, 255]), TextureFormat::Rgba8Unorm);
        poser(matieres::surfaces(), taille, uni([230, 255, 0, 255]), TextureFormat::Rgba8Unorm);
        return None;
    };
    let niveaux = m.cote.trailing_zeros() + 1;
    let taille = [m.cote, matieres::OPAQUES, niveaux];
    poser(matieres::couleurs(), taille, m.couleurs, TextureFormat::Bc1RgbaUnormSrgb);
    poser(matieres::reliefs(), taille, m.reliefs, TextureFormat::Bc5RgUnorm);
    poser(matieres::surfaces(), taille, m.surfaces, TextureFormat::Bc5RgUnorm);
    let taille = [m.cote, matieres::AJOURS, niveaux];
    Some(images.add(tableau(taille, m.ajours, TextureFormat::Bc3RgbaUnormSrgb, repete())))
}

/// Matériaux des pièces pleines et des pièces ajourées (découpées, vues des deux faces) ; `ajours` : couches ajourées
/// que rend [`poser_matieres`].
pub fn mats_detail(ajours: Handle<Image>, mats: &mut Assets<MatDetail>) -> [Handle<MatDetail>; 2] {
    let extension = DetailExt {
        couleurs: matieres::couleurs(),
        reliefs: matieres::reliefs(),
        surfaces: matieres::surfaces(),
        ajours,
        effets: effets::tampon(),
    };
    let pleines = StandardMaterial::default();
    let ajourees = StandardMaterial {
        alpha_mode: AlphaMode::Mask(0.5),
        double_sided: true,
        cull_mode: None,
        ..StandardMaterial::default()
    };
    [pleines, ajourees].map(|base| mats.add(MatDetail { base, extension: extension.clone() }))
}

/// Mer (module `mer`, `mer.wesl`).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct MerExt {
    /// Teinte linéaire de l'eau (rgb) ; w : 1 pour la nappe, qui cède devant ce qui est plus haut que le fond au large.
    #[uniform(100)]
    pub teinte: Vec4,
    /// Teinte linéaire de son fond, là où il se voit (rgb) ; w : altitude (m) du fond au large, pour la nappe.
    #[uniform(101)]
    pub fond: Vec4,
    /// Reflet du monde ([`crate::effets::miroir`]).
    #[texture(122, visibility(fragment))]
    #[sampler(105)]
    pub miroir: Handle<Image>,
    /// Effets allumés ([`crate::effets::tampon`]).
    #[storage(120, read_only, visibility(vertex, fragment))]
    pub effets: Handle<ShaderBuffer>,
    /// Vagues de la houle, et où elles s'abritent ([`crate::houle`]).
    #[storage(123, read_only, visibility(vertex, fragment))]
    pub houle: Handle<ShaderBuffer>,
    #[storage(124, read_only, visibility(vertex, fragment))]
    pub agitation: Handle<ShaderBuffer>,
}

impl MerExt {
    /// Mer de ces teintes linéaires, eau et sable ; `nappe` : l'altitude (m) du fond au large, si c'est elle.
    pub fn new(eau: Vec3, sable: Vec3, nappe: Option<f32>) -> MerExt {
        MerExt {
            teinte: eau.extend(if nappe.is_some() { 1.0 } else { 0.0 }),
            fond: sable.extend(nappe.unwrap_or(0.0)),
            miroir: effets::miroir(),
            effets: effets::tampon(),
            houle: effets::houle(),
            agitation: effets::agitation(),
        }
    }
}

impl MaterialExtension for MerExt {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/mer_sommets.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/mer_sommets.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/mer.wesl".into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        unir(d);
        Ok(())
    }
}

/// Matériau de la mer au large.
pub type MatMer = ExtendedMaterial<StandardMaterial, MerExt>;

/// Arbres (B-04, E-01, A-11) : extension du matériau standard dont le vertex
/// shader (`arbres.wesl`) plie chaque arbre dans le sens du vent, ombre
/// comprise, et dont le fragment shader (`arbres_plat.wesl`) lit la couche de
/// texture de chaque sommet (écorce, feuillage découpé) ; la prépasse
/// (`arbres_prepasse.wesl`) découpe le feuillage de la même façon, pour les ombres. Les deux
/// donnent au feuillage la couleur de la saison, et font tomber ses feuilles.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct Vent {
    /// xy : vent (m/s, repère du rendu, sens où va l'air) ; z : rafales (m/s) ; w : -. L'heure est celle du rendu : rien ne
    /// s'écrit ici à chaque image, sinon Bevy prépare de nouveau chaque arbre.
    #[uniform(100)]
    pub vent: Vec4,
    /// Textures des arbres (`arbres.p24t`), une couche par écorce ou feuillage.
    #[texture(101, dimension = "2d_array")]
    #[sampler(102)]
    pub textures: Option<Handle<Image>>,
    /// P-27 : souffle d'une explosion nucléaire (`crate::nucleaire`).
    #[uniform(103)]
    pub souffle: Souffle,
    /// Saison de chaque couche de texture (`crate::saisons`).
    #[uniform(104)]
    pub saisons: Saisons,
    /// Effets allumés ([`crate::effets::tampon`]).
    #[storage(120, read_only, visibility(fragment))]
    pub effets: Handle<ShaderBuffer>,
}

impl Default for Vent {
    /// Sans vent, ni souffle, ni textures.
    fn default() -> Self {
        Vent {
            vent: Vec4::ZERO,
            textures: None,
            souffle: Souffle::default(),
            saisons: Saisons::default(),
            effets: effets::tampon(),
        }
    }
}

/// Saisons des arbres pour leurs shaders : une ligne par couche de texture.
#[derive(Clone, Copy, Debug, ShaderType, Reflect)]
pub struct Saisons {
    pub couches: [Saison; COUCHES_MAX as usize],
}

/// Saison d'une couche de feuillage.
#[derive(Clone, Copy, Debug, ShaderType, Reflect)]
pub struct Saison {
    /// xyz : couleur d'automne (linéaire) ; w : part des feuilles qui l'ont prise.
    pub teinte: Vec4,
    /// x : part des feuilles tombées ; y : couche de leurs rameaux nus, négative si elles ne tombent pas ;
    /// z : couche de la houppe nue des silhouettes ; w : -.
    pub chute: Vec4,
}

impl Default for Saisons {
    /// Tout en feuilles.
    fn default() -> Self {
        Saisons { couches: [Saison { teinte: Vec4::ZERO, chute: Vec4::NEG_Y }; COUCHES_MAX as usize] }
    }
}

/// P-27 : souffle d'une explosion nucléaire pour le shader des arbres : point zéro (repère du
/// rendu), âge, et une table par distance au sol (arrivée du choc, vent de crête, phase
/// positive, puis vent de retour et surpression de crête).
#[derive(Clone, Copy, Debug, ShaderType, Reflect)]
pub struct Souffle {
    /// xy : point zéro ; z : âge (s) ; w : actif (1) ou non (0).
    pub pied: Vec4,
    /// x : distance au sol de la dernière ligne (m) ; y : phase négative (s) ; z : distance au sol sous
    /// laquelle les arbres restent debout (m) ; w : surpression d'une partie décimale de 1 (psi).
    pub reglage: Vec4,
    /// Ligne k à la distance (k/63)² × reglage.x.
    pub table: [Vec4; 64],
}

impl Default for Souffle {
    fn default() -> Self {
        Souffle { pied: Vec4::ZERO, reglage: Vec4::new(1.0, 0.0, 0.0, 0.0), table: [Vec4::ZERO; 64] }
    }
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
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        cle: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        deja_decoupe(d, cle.mesh_key);
        unir(d);
        Ok(())
    }
}

/// Matériau des arbres.
pub type MatArbre = ExtendedMaterial<StandardMaterial, Vent>;

/// Hautes herbes ([`crate::herbes`]) : extension du matériau standard dont le vertex shader (`herbes.wesl`) donne leur
/// largeur aux brins et les plie sous le vent. Ni prépasse ni ombre portée : elles sont trop fines pour l'une et l'autre.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct HerbeExt {
    /// xy : vent (m/s, repère du rendu, sens où va l'air) ; z : rafales (m/s) ; w : distance (m) où l'herbe disparaît.
    #[uniform(100)]
    pub vent: Vec4,
    /// Effets allumés ([`crate::effets::tampon`]).
    #[storage(120, read_only, visibility(fragment))]
    pub effets: Handle<ShaderBuffer>,
}

impl MaterialExtension for HerbeExt {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/herbes.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/herbes.wesl".into()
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
        unir(d);
        Ok(())
    }
}

/// Matériau des hautes herbes.
pub type MatHerbe = ExtendedMaterial<StandardMaterial, HerbeExt>;

/// Zombies animés (`crate::foule`) : extension du matériau standard dont le vertex
/// shader (`foule.wesl`, `foule_ombre.wesl` pour les ombres) lit la position et la
/// normale de chaque sommet dans la texture d'animation, à la ligne de l'image
/// donnée par le `MeshTag` de l'instance.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct FouleExt {
    /// Une ligne par image, un texel (position, normale codée) par sommet.
    #[texture(100, sample_type = "float", filterable = false, visibility(vertex))]
    pub vat: Handle<Image>,
    /// Voir [`ModeleExt::matiere`].
    #[uniform(121)]
    pub matiere: Vec4,
    /// Effets allumés ([`crate::effets::tampon`]).
    #[storage(120, read_only, visibility(fragment))]
    pub effets: Handle<ShaderBuffer>,
}

impl MaterialExtension for FouleExt {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/foule.wesl".into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/foule_ombre.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/modele.wesl".into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        unir(d);
        Ok(())
    }
}

/// Matériau des zombies et des fantassins.
pub type MatFoule = ExtendedMaterial<StandardMaterial, FouleExt>;

/// Matériau d'un personnage dont voici la texture d'animation.
pub fn mat_foule(vat: Handle<Image>) -> MatFoule {
    MatFoule {
        base: StandardMaterial { perceptual_roughness: 0.95, reflectance: 0.15, cull_mode: None, ..default() },
        extension: FouleExt { vat, matiere: MATIERE_CORPS, effets: effets::tampon() },
    }
}

/// Véhicules, aéronefs, constructions et monuments : extension du matériau standard, dont le fragment shader
/// (`modele.wesl`) ajoute ce que les effets font d'une matière.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct ModeleExt {
    /// Force du liseré, débord de la lumière sur l'ombre propre, part de la lumière qui traverse, usure (0 à 1) : une des
    /// [`MATIERE_PEINTE`], [`MATIERE_TERRE`], [`MATIERE_TOILE`], [`MATIERE_CORPS`].
    #[uniform(121)]
    pub matiere: Vec4,
    /// Effets allumés ([`crate::effets::tampon`]).
    #[storage(120, read_only, visibility(fragment))]
    pub effets: Handle<ShaderBuffer>,
}

/// Tôle, bois ou béton : rien ne les traverse.
pub const MATIERE_PEINTE: Vec4 = Vec4::new(0.5, 0.0, 0.0, 1.0);
/// Terre tassée : son grain, sans liseré.
pub const MATIERE_TERRE: Vec4 = Vec4::new(0.0, 0.0, 0.0, 1.0);
/// Toile d'une tente ou d'un parachute.
pub const MATIERE_TOILE: Vec4 = Vec4::new(0.5, 0.3, 0.35, 0.3);
/// Peau et vêtements.
pub const MATIERE_CORPS: Vec4 = Vec4::new(0.8, 0.35, 0.12, 0.0);

impl MaterialExtension for ModeleExt {
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/modele.wesl".into()
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        d: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        unir(d);
        Ok(())
    }
}

/// Matériau des modèles.
pub type MatModele = ExtendedMaterial<StandardMaterial, ModeleExt>;

/// Matériau d'un modèle, d'une des matières de [`ModeleExt::matiere`].
pub fn mat_modele(base: StandardMaterial, matiere: Vec4) -> MatModele {
    MatModele { base, extension: ModeleExt { matiere, effets: effets::tampon() } }
}

/// Halos des lampadaires allumés (G-04, `halos.wesl`), ajoutés à l'image : un carré face à la caméra par lampe.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct MatHalo {
    /// x : force, de 0 à 1 ; y : rayon d'un halo (m) ; z, w : distances où le brouillard commence et cache tout (m).
    #[uniform(0)]
    pub reglage: Vec4,
}

impl Material for MatHalo {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/halos.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/halos.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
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
        layout: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let attributs = [
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(2),
        ];
        effet(d, layout, &attributs, 0)
    }
}

/// Matériaux et shaders (intégrés au binaire).
pub struct RenduPlugin;

impl Plugin for RenduPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/plat.wesl");
        bevy::asset::embedded_asset!(app, "shaders/globe.wesl");
        bevy::asset::embedded_asset!(app, "shaders/facade.wesl");
        bevy::asset::embedded_asset!(app, "shaders/detail.wesl");
        bevy::asset::embedded_asset!(app, "shaders/detail_prepasse.wesl");
        bevy::asset::embedded_asset!(app, "shaders/sol.wesl");
        bevy::asset::embedded_asset!(app, "shaders/routes.wesl");
        bevy::asset::embedded_asset!(app, "shaders/routes_prepasse.wesl");
        bevy::asset::embedded_asset!(app, "shaders/arbres.wesl");
        bevy::asset::embedded_asset!(app, "shaders/arbres_plat.wesl");
        bevy::asset::embedded_asset!(app, "shaders/arbres_prepasse.wesl");
        bevy::asset::embedded_asset!(app, "shaders/herbes.wesl");
        bevy::asset::embedded_asset!(app, "shaders/foule.wesl");
        bevy::asset::embedded_asset!(app, "shaders/foule_ombre.wesl");
        bevy::asset::embedded_asset!(app, "shaders/modele.wesl");
        bevy::asset::embedded_asset!(app, "shaders/mer.wesl");
        bevy::asset::embedded_asset!(app, "shaders/mer_sommets.wesl");
        bevy::asset::embedded_asset!(app, "shaders/halos.wesl");
        bevy::asset::embedded_asset!(app, "shaders/jets.wesl");
        app.add_plugins((
            MaterialPlugin::<MatPlat>::default(),
            MaterialPlugin::<MatGlobe>::default(),
            MaterialPlugin::<MatBatiment>::default(),
            MaterialPlugin::<MatDetail>::default(),
            MaterialPlugin::<MatSol>::default(),
            MaterialPlugin::<MatRoute>::default(),
            MaterialPlugin::<MatArbre>::default(),
            MaterialPlugin::<MatHerbe>::default(),
            MaterialPlugin::<MatFoule>::default(),
            MaterialPlugin::<MatModele>::default(),
            MaterialPlugin::<MatMer>::default(),
            MaterialPlugin::<MatHalo>::default(),
        ));
    }
}

/// Maillage Bevy d'un maillage brut.
pub(crate) fn mesh(b: Brut) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, b.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, b.normales)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, b.uv)
        .with_inserted_indices(Indices::U32(b.indices))
}

#[cfg(test)]
mod tests {
    use bevy::render::render_resource::{DepthStencilState, FragmentState};

    use super::*;

    /// Le test de profondeur du pipeline `nom` après [`deja_decoupe`], et si le shader sait qu'il ne jette plus rien.
    fn regle(nom: &'static str, cle: MeshPipelineKey) -> (CompareFunction, bool) {
        let profondeur = DepthStencilState {
            format: TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(CompareFunction::GreaterEqual),
            stencil: default(),
            bias: default(),
        };
        let mut d = RenderPipelineDescriptor {
            label: Some(nom.into()),
            depth_stencil: Some(profondeur),
            fragment: Some(FragmentState::default()),
            ..default()
        };
        deja_decoupe(&mut d, cle);
        let (s, f) = (d.depth_stencil.unwrap(), d.fragment.unwrap());
        assert_eq!(s.depth_write_enabled, Some(s.depth_compare != Some(CompareFunction::Equal)));
        (s.depth_compare.unwrap(), f.shader_defs.contains(&"DEJA_DECOUPE".into()))
    }

    /// Seule la passe principale qui suit une prépasse se fie à la profondeur : ailleurs, le feuillage se découpe encore.
    #[test]
    fn le_feuillage_ne_s_eclaire_qu_une_fois() {
        let prepasse = MeshPipelineKey::DEPTH_PREPASS;
        assert_eq!(regle("pbr_opaque_mesh_pipeline", prepasse), (CompareFunction::Equal, true));
        for (nom, cle) in [("pbr_opaque_mesh_pipeline", MeshPipelineKey::NONE), ("pbr_prepass_pipeline", prepasse)] {
            assert_eq!(regle(nom, cle), (CompareFunction::GreaterEqual, false), "{nom}");
        }
        assert!(include_str!("shaders/arbres_plat.wesl").contains("@if(!DEJA_DECOUPE)"));
    }
}
