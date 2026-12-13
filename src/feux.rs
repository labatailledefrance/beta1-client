//! Feu (A-06) et explosions à l'écran, au niveau de Factorio (E-01).
//!
//! Le serveur envoie, pour chaque tile proche où le feu est passé, ses cases en
//! feu et ses cases brûlées ([`beta1_common::protocol::FeuTile`]). On en tire, par tile :
//!
//! - des **flammes animées** : un panneau par case en feu (un sur n quand il y en
//!   a beaucoup), et un au **sommet de chaque arbre** des cases en feu, qui
//!   jouent la planche de flammes rendue par le projet dans Blender
//!   (`effets.p24t`, `beta1-assets`) avec une phase propre à chacun, et penchent
//!   sous le vent réel (A-11) ;
//! - des **braises** qui montent en tourbillonnant et filent au vent ;
//! - un **panache de fumée** : des bouffées qui montent, grossissent et dérivent
//!   avec le vent ;
//! - une **lueur** orange sur ce qui entoure le foyer, qui vacille (fixe et flammes moins
//!   vives en mode épilepsie, C-08) ;
//! - le **sol brûlé** : des bandes noircies, une par plage de cases d'une ligne.
//!
//! Toute l'animation est dans le shader (`feu.wesl`) : le CPU ne refait le
//! maillage d'une tile que quand son feu change (toutes les 2 s au plus).
//! Les arbres brûlés prennent leur modèle d'arbre mort ([`crate::arbres`]).
//! Les **explosions** (bombes) : une boule de feu brève, plus longue et plus rouge
//! pour une bombe incendiaire, puis un nuage de fumée qui monte et se dissipe.
//!
//! Comme le relief, chaque maillage est posé dans le repère de sa tile, et son
//! entité suit l'origine du rendu.

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{FeuTile, TICKS_PER_SECOND};

use crate::app::{GlobeRes, StateRes, VueRes};
use crate::arbres::Foret;
use crate::grain::Tableau;
use crate::relief::Sol;
use crate::state::DUREE_EXPLOSIONS;
use crate::terrain::Terrain;

/// Planches d'effets de la publication d'assets.
pub const CHEMIN: &str = "modeles/effets.p24t";
/// Images par planche (flammes, puis fumée).
pub const IMAGES: u32 = 48;
/// Couches du fichier : flammes, puis fumée.
pub const COUCHES: u32 = 2 * IMAGES;
/// Images de la planche d'explosion, jouée une fois ([`crate::explosions`]).
pub const IMAGES_EXPLOSION: u32 = 32;
/// Couches du fichier avec la planche d'explosion : ses flammes, puis sa fumée, après les autres.
pub const COUCHES_EXPLOSIONS: u32 = COUCHES + 2 * IMAGES_EXPLOSION;

/// Planches d'effets posées comme image, et leur nombre de couches ([`COUCHES`], ou
/// [`COUCHES_EXPLOSIONS`] avec la planche d'explosion).
#[derive(Resource, Default)]
pub(crate) struct PlanchesEffets {
    pub image: Option<Handle<Image>>,
    pub couches: u32,
}
/// Flammes au sol au plus par tile (au-delà, une case sur n, flammes plus larges).
const FLAMMES_MAX: usize = 6000;
/// Flammes de cime au plus par tile.
const CIMES_MAX: usize = 4000;
/// Braises au plus par tile.
const BRAISES_MAX: usize = 2500;
/// Bouffées de fumée au plus par tile.
const FUMEES_MAX: usize = 120;
/// Longueur d'un pan de sol brûlé (cases de 2 m).
const PAN: u32 = 5;

/// Genres d'éléments (`feu.wesl`).
const FLAMME: f32 = 0.0;
const FUMEE: f32 = 1.0;
const BRAISE: f32 = 2.0;

/// Matériau du feu : flammes et braises ajoutées à l'image, ou fumée mélangée.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct MatFeu {
    /// xy : vent (m/s, repère du rendu) ; z : temps (s, borné) ; w : images par planche.
    #[uniform(0)]
    pub reglage: Vec4,
    /// rgb : éclairage de la fumée ; w : force des flammes.
    #[uniform(1)]
    pub lumiere: Vec4,
    #[texture(2, dimension = "2d_array")]
    #[sampler(3)]
    pub planches: Handle<Image>,
    /// Ajouté à l'image (flammes, braises) ; sinon mélangé (fumée).
    pub additif: bool,
}

impl Material for MatFeu {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/feu.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/feu.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        if self.additif { AlphaMode::Add } else { AlphaMode::Blend }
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
        d.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            Mesh::ATTRIBUTE_UV_1.at_shader_location(2),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(3),
        ])?];
        d.primitive.cull_mode = None;
        if let Some(s) = d.depth_stencil.as_mut() {
            s.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// Plugin du feu et des explosions.
pub struct FeuxPlugin;

impl Plugin for FeuxPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/feu.wesl");
        app.add_plugins(MaterialPlugin::<MatFeu>::default())
            .init_resource::<Feux>()
            .init_resource::<PlanchesEffets>()
            .add_systems(Update, (mailler, poser).chain().after(crate::app::placer_camera));
    }
}

/// Ce qui est dessiné d'une tile.
struct Rendu {
    /// État dessiné.
    etat: FeuTile,
    /// Arbres brûlés vus au dernier maillage (le semis peut arriver après le feu).
    arbres: usize,
    flammes: Option<(Entity, Handle<Mesh>)>,
    fumee: Option<(Entity, Handle<Mesh>)>,
    brule: Option<(Entity, Handle<Mesh>)>,
    /// Lueur du foyer : entité, position (repère de la tile), cases en feu.
    lueur: Option<(Entity, [f32; 3], u32)>,
}

/// Une explosion dessinée : boule de feu et fumée, chacune avec son matériau.
struct Boule {
    feu: (Entity, Handle<StandardMaterial>),
    fumee: (Entity, Handle<StandardMaterial>),
}

/// Matériaux partagés.
struct Communs {
    flammes: Handle<MatFeu>,
    fumee: Handle<MatFeu>,
    brule: Handle<StandardMaterial>,
    sphere: Handle<Mesh>,
}

#[derive(Resource, Default)]
struct Feux {
    tiles: BTreeMap<TileId, Rendu>,
    communs: Option<Communs>,
    /// Planches reçues, à poser comme image.
    planches: Option<Handle<Image>>,
    /// Explosions, par (position, tick de réception).
    explosions: BTreeMap<(i32, i32, i32, i32, u64), Boule>,
}

fn hacher(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn tirage(x: u64) -> f32 {
    (hacher(x) >> 40) as f32 / (1u64 << 24) as f32
}

/// Centre d'une case (m, repère de la tile).
fn centre(k: u32) -> [f32; 2] {
    [(k % 500) as f32 * 2.0 - 499.0, (k / 500) as f32 * 2.0 - 499.0]
}

/// Case d'un point du repère de la tile.
pub(crate) fn case(p: [f32; 2]) -> u32 {
    let i = ((p[0] + 500.0) / 2.0).clamp(0.0, 499.0) as u32;
    let j = ((p[1] + 500.0) / 2.0).clamp(0.0, 499.0) as u32;
    j * 500 + i
}

fn maillage(positions: Vec<[f32; 3]>, couleurs: Vec<[f32; 4]>, indices: Vec<u32>) -> Mesh {
    let n = positions.len();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 0.0, 1.0]; n])
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, couleurs)
        .with_inserted_indices(Indices::U32(indices))
}

/// Éléments du feu d'une tile (pied, taille, phase, genre, intensité, montée), en quads.
#[derive(Default)]
struct Elements {
    pied: Vec<[f32; 3]>,
    coin: Vec<[f32; 2]>,
    taille_phase: Vec<[f32; 2]>,
    param: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl Elements {
    fn ajouter(&mut self, pied: [f32; 3], taille: f32, phase: f32, genre: f32, intensite: f32, montee: f32) {
        let base = self.pied.len() as u32;
        for c in [[-1.0, 0.0], [1.0, 0.0], [1.0, 1.0], [-1.0, 1.0]] {
            self.pied.push(pied);
            self.coin.push(c);
            self.taille_phase.push([taille, phase]);
            self.param.push([genre, intensite, montee, 0.0]);
        }
        self.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    fn maillage(self) -> Option<Mesh> {
        (!self.indices.is_empty()).then(|| {
            Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pied)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.coin)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.taille_phase)
                .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.param)
                .with_inserted_indices(Indices::U32(self.indices))
        })
    }
}

/// Flammes (au sol et aux cimes) et braises, puis fumée, des cases en feu d'une tile.
fn elements(t: TileId, etat: &FeuTile, sol: &Sol, foret: Option<&Foret>) -> (Elements, Elements) {
    let (mut feu, mut fumee) = (Elements::default(), Elements::default());
    let n = etat.en_feu.len() as usize;
    if n == 0 {
        return (feu, fumee);
    }
    let graine = hacher(u64::from(t.ix as u32) << 32 | u64::from(t.iy as u32));
    let h = |k: u32, s: u64| tirage(graine ^ u64::from(k).wrapping_mul(0x2545_F491_4F6C_DD1D) ^ s);
    // Au sol : feu courant dans la litière et les broussailles.
    let pas = n.div_ceil(FLAMMES_MAX);
    let elargi = (pas as f32).sqrt();
    for k in etat.en_feu.cases().step_by(pas) {
        let c = centre(k);
        let p = [c[0] + (h(k, 1) - 0.5) * 1.6, c[1] + (h(k, 2) - 0.5) * 1.6];
        let taille = (2.2 + 2.8 * h(k, 3)) * elargi;
        feu.ajouter([p[0], p[1], sol.altitude(p) - 0.3], taille, h(k, 4), FLAMME, 0.8 + 0.2 * h(k, 5), 0.0);
    }
    // Aux cimes : chaque grand arbre d'une case en feu brûle (feu de cimes).
    if let Some(f) = foret {
        let mut cimes = 0;
        for a in f.arbres.iter().filter(|a| !a.sous_etage) {
            if cimes >= CIMES_MAX {
                break;
            }
            let k = case(a.pos);
            if !etat.en_feu.contient(k) {
                continue;
            }
            cimes += 1;
            let r = h(k, u64::from(a.graine));
            let z = sol.altitude(a.pos) + a.hauteur * 0.3;
            feu.ajouter(
                [a.pos[0], a.pos[1], z],
                a.hauteur * (0.8 + 0.5 * r),
                tirage(u64::from(a.graine)),
                FLAMME,
                1.0,
                0.0,
            );
        }
    }
    // Braises : une pour quelques cases.
    let pas = n.div_ceil(BRAISES_MAX).max(3);
    for k in etat.en_feu.cases().step_by(pas) {
        let c = centre(k);
        let z = sol.altitude(c) + 2.0;
        feu.ajouter([c[0], c[1], z], 0.35 + 0.3 * h(k, 7), h(k, 8), BRAISE, 1.0, 25.0 + 45.0 * h(k, 9));
    }
    // Fumée : une bouffée pour quelques dizaines de cases, au moins trois.
    let pas = n.div_ceil(FUMEES_MAX).max(60).min((n / 3).max(1));
    for k in etat.en_feu.cases().step_by(pas) {
        let c = centre(k);
        let z = sol.altitude(c);
        let taille = 30.0 + 25.0 * h(k, 10);
        fumee.ajouter([c[0], c[1], z], taille, h(k, 11), FUMEE, 0.5 + 0.3 * h(k, 12), 250.0 + 250.0 * h(k, 13));
    }
    (feu, fumee)
}

/// Sol brûlé : par ligne, chaque plage de cases en pans de [`PAN`] cases posés sur le relief.
fn sol_brule(etat: &FeuTile, sol: &Sol) -> Option<Mesh> {
    if etat.brulees.is_empty() {
        return None;
    }
    let (mut p, mut c, mut idx) = (Vec::new(), Vec::new(), Vec::new());
    for &(a, b) in &etat.brulees.0 {
        let mut k = a;
        while k < b {
            // Pan : jusqu'à PAN cases, sans changer de ligne.
            let fin_ligne = (k / 500 + 1) * 500;
            let f = (k + PAN).min(b).min(fin_ligne);
            let (j, i0, i1) = (k / 500, k % 500, (f - 1) % 500 + 1);
            let y = j as f32 * 2.0 - 500.0;
            let (x0, x1) = (i0 as f32 * 2.0 - 500.0, i1 as f32 * 2.0 - 500.0);
            let base = p.len() as u32;
            for (x, yy) in [(x0, y), (x1, y), (x1, y + 2.0), (x0, y + 2.0)] {
                p.push([x, yy, sol.altitude([x.clamp(-499.9, 499.9), yy.clamp(-499.9, 499.9)]) + 0.25]);
            }
            let g = 0.035 + 0.03 * tirage(u64::from(k));
            c.extend([[g, g * 0.92, g * 0.85, 1.0]; 4]);
            idx.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            k = f;
        }
    }
    Some(maillage(p, c, idx))
}

/// Planches d'effets en image : tableau de couches, bords nets (pas de répétition).
pub fn image_planches(g: Tableau) -> Image {
    use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
    use bevy::render::render_resource::{
        Extent3d, TextureDataOrder, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    };
    let mut image = Image::new(
        Extent3d { width: g.cote, height: g.cote, depth_or_array_layers: g.couches },
        TextureDimension::D2,
        g.octets,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = g.niveaux;
    image.data_order = TextureDataOrder::LayerMajor;
    image.texture_view_descriptor =
        Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::ClampToEdge,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..Default::default()
    });
    image
}

/// Pose ou remplace le maillage `m` d'une place ; l'enlève s'il n'y en a plus.
fn placer<M: Material>(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    place: &mut Option<(Entity, Handle<Mesh>)>,
    m: Option<Mesh>,
    mat: &Handle<M>,
    sans_culling: bool,
) {
    match (m, place.as_mut()) {
        (Some(m), Some((e, h))) => {
            meshes.remove(&*h);
            *h = meshes.add(m);
            commands.entity(*e).insert(Mesh3d(h.clone()));
        }
        (Some(m), None) => {
            let h = meshes.add(m);
            let mut e = commands.spawn((
                Mesh3d(h.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::default(),
                Visibility::Hidden,
            ));
            if sans_culling {
                // Les panneaux sortent largement du maillage de pieds (fumée qui monte et dérive).
                e.insert(NoFrustumCulling);
            }
            *place = Some((e.id(), h));
        }
        (None, Some(_)) => {
            if let Some((e, h)) = place.take() {
                commands.entity(e).despawn();
                meshes.remove(&h);
            }
        }
        (None, None) => {}
    }
}

/// Refait les maillages des tiles dont l'état du feu a changé (et dont le relief est là).
#[allow(clippy::too_many_arguments)]
fn mailler(
    mut commands: Commands,
    state: Res<StateRes>,
    mut terrain: ResMut<Terrain>,
    mut feux: ResMut<Feux>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut mats_feu: ResMut<Assets<MatFeu>>,
    mut materiaux: ResMut<Assets<StandardMaterial>>,
    mut partagees: ResMut<PlanchesEffets>,
) {
    let f = &mut *feux;
    if let Some(t) = terrain.prendre_effets() {
        let couches = t.couches;
        let h = images.add(image_planches(t));
        *partagees = PlanchesEffets { image: Some(h.clone()), couches };
        f.planches = Some(h);
    }
    // Sans planches (fichier absent), pas de flammes : le sol brûlé et la fumée des explosions restent.
    let Some(planches) = f.planches.clone() else { return };
    let communs = f.communs.get_or_insert_with(|| {
        let reglage = Vec4::new(0.0, 0.0, 0.0, IMAGES as f32);
        Communs {
            flammes: mats_feu.add(MatFeu { reglage, lumiere: Vec4::ONE, planches: planches.clone(), additif: true }),
            fumee: mats_feu.add(MatFeu { reglage, lumiere: Vec4::ONE, planches: planches.clone(), additif: false }),
            brule: materiaux.add(StandardMaterial {
                base_color: Color::WHITE,
                perceptual_roughness: 1.0,
                reflectance: 0.02,
                depth_bias: 8.0,
                ..default()
            }),
            sphere: meshes.add(Sphere::new(1.0).mesh().ico(2).unwrap_or_else(|_| Sphere::new(1.0).mesh().into())),
        }
    });
    let (mat_flammes, mat_fumee, mat_brule) = (communs.flammes.clone(), communs.fumee.clone(), communs.brule.clone());
    // Tiles oubliées par l'état (hors de portée) : rien à garder.
    let partis: Vec<TileId> = f.tiles.keys().filter(|t| !state.0.feux.contains_key(t)).copied().collect();
    for t in partis {
        if let Some(r) = f.tiles.remove(&t) {
            for (e, h) in [r.flammes, r.fumee, r.brule].into_iter().flatten() {
                commands.entity(e).despawn();
                meshes.remove(&h);
            }
            if let Some((e, ..)) = r.lueur {
                commands.entity(e).despawn();
            }
        }
    }
    for (t, etat) in &state.0.feux {
        let Some(sol) = terrain.sol(*t) else { continue };
        let foret = terrain.foret(*t);
        let arbres = foret.map_or(0, |f| f.arbres.len());
        let a_faire = f.tiles.get(t).is_none_or(|r| r.etat != *etat || r.arbres != arbres);
        if !a_faire {
            continue;
        }
        let r = f.tiles.entry(*t).or_insert_with(|| Rendu {
            etat: etat.clone(),
            arbres,
            flammes: None,
            fumee: None,
            brule: None,
            lueur: None,
        });
        r.etat = etat.clone();
        r.arbres = arbres;
        let (feu, fumee) = elements(*t, etat, sol, foret);
        placer(&mut commands, &mut meshes, &mut r.flammes, feu.maillage(), &mat_flammes, true);
        placer(&mut commands, &mut meshes, &mut r.fumee, fumee.maillage(), &mat_fumee, true);
        placer(&mut commands, &mut meshes, &mut r.brule, sol_brule(etat, sol), &mat_brule, false);
        // Lueur : au milieu des cases en feu, d'autant plus forte qu'elles sont nombreuses.
        let n = etat.en_feu.len();
        if n == 0 {
            if let Some((e, ..)) = r.lueur.take() {
                commands.entity(e).despawn();
            }
        } else {
            let (sx, sy) = etat.en_feu.cases().fold((0.0f64, 0.0f64), |(x, y), k| {
                let c = centre(k);
                (x + f64::from(c[0]), y + f64::from(c[1]))
            });
            let m = [(sx / f64::from(n)) as f32, (sy / f64::from(n)) as f32];
            let p = [m[0], m[1], sol.altitude(m) + 25.0];
            let e = match r.lueur {
                Some((e, ..)) => e,
                None => commands.spawn((Transform::default(), Visibility::Hidden)).id(),
            };
            commands.entity(e).insert(PointLight {
                color: Color::srgb(1.0, 0.45, 0.12),
                intensity: 4.0e8 * (n as f32 / 2000.0).sqrt().min(6.0),
                range: 500.0,
                radius: 30.0,
                ..default()
            });
            r.lueur = Some((e, p, n));
        }
    }
}

/// Pose les maillages sur l'origine du rendu ; temps et vent du feu ; explosions.
#[allow(clippy::too_many_arguments)]
fn poser(
    mut commands: Commands,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    temps: Res<Time>,
    fenetres: Query<&Window>,
    soleil: Query<&DirectionalLight>,
    mut feux: ResMut<Feux>,
    mut mats_feu: ResMut<Assets<MatFeu>>,
    mut materiaux: ResMut<Assets<StandardMaterial>>,
    images: Res<Assets<Image>>,
    mut poses: Query<(&mut Transform, &mut Visibility)>,
) {
    let Some(v) = &vue.0 else { return };
    let hauteur = fenetres.single().map_or(1080.0, |f| f.height());
    let visible = !globe.actif() && v.distance(hauteur) <= crate::relief::VISIBLE;
    let vis = if visible { Visibility::Inherited } else { Visibility::Hidden };
    let f = &mut *feux;
    // Temps borné (C-01) : les cycles du shader tiennent dans l'heure.
    let t = temps.elapsed_secs_wrapped() % 3600.0;
    let vent = state.0.meteo.vent_ms();
    // Fumée éclairée par le jour, à peine la nuit (la lueur du feu fait le reste).
    let jour = soleil.iter().map(|l| l.illuminance).fold(0.0, f32::max);
    let clarte = (jour / 25_000.0).clamp(0.12, 1.0);
    if let Some(c) = &f.communs {
        for (h, fumee) in [(&c.flammes, false), (&c.fumee, true)] {
            if let Some(mut m) = mats_feu.get_mut(h) {
                m.reglage = Vec4::new(vent[0], vent[1], t, IMAGES as f32);
                // Mode épilepsie : flammes moins vives (leur scintillement ne fait plus d'éclair).
                let flammes = if crate::accessibilite::epilepsie() { 0.6 } else { 1.0 };
                m.lumiere = if fumee {
                    Vec4::new(clarte, clarte, clarte * 1.02, 1.0)
                } else {
                    Vec4::new(1.0, 1.0, 1.0, flammes)
                };
            }
        }
    }
    for (id, r) in &mut f.tiles {
        let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
        for (e, _) in [&r.flammes, &r.fumee, &r.brule].into_iter().flatten() {
            if let Ok((mut tr, mut vi)) = poses.get_mut(*e) {
                tr.translation = Vec3::new(c[0], c[1], 0.0);
                if *vi != vis {
                    *vi = vis;
                }
            }
        }
        if let Some((e, p, _)) = r.lueur
            && let Ok((mut tr, mut vi)) = poses.get_mut(e)
        {
            // La lueur vacille (fixe en mode épilepsie).
            let vacille = if crate::accessibilite::epilepsie() {
                1.0
            } else {
                1.0 + 0.15 * (t * 7.0).sin() * (t * 2.3 + p[0]).sin()
            };
            tr.translation = Vec3::new(c[0] + p[0], c[1] + p[1], p[2] * vacille);
            if *vi != vis {
                *vi = vis;
            }
        }
    }
    // Avec la planche d'explosion, les explosions sont au module `explosions`.
    let planche = f
        .planches
        .as_ref()
        .and_then(|h| images.get(h))
        .is_some_and(|i| i.texture_descriptor.size.depth_or_array_layers > COUCHES);
    let Some(sphere) = f.communs.as_ref().map(|c| c.sphere.clone()).filter(|_| !planche) else { return };
    // Explosions : boule de feu, puis fumée qui monte et s'étale.
    let maintenant = state.0.tick.unwrap_or(0);
    let cle = |x: &beta1_common::protocol::ExplosionVue, recu: u64| {
        (x.pos.tile.ix, x.pos.tile.iy, x.pos.local[0].to_bits() as i32, x.pos.local[1].to_bits() as i32, recu)
    };
    let vivantes: Vec<_> = state.0.explosions.iter().map(|(x, recu)| cle(x, *recu)).collect();
    let mortes: Vec<_> = f.explosions.keys().filter(|k| !vivantes.contains(k)).copied().collect();
    for k in mortes {
        if let Some(b) = f.explosions.remove(&k) {
            for (e, m) in [b.feu, b.fumee] {
                commands.entity(e).despawn();
                materiaux.remove(&m);
            }
        }
    }
    for (x, recu) in &state.0.explosions {
        let b = f.explosions.entry(cle(x, *recu)).or_insert_with(|| {
            let feu = materiaux.add(StandardMaterial {
                base_color: Color::srgba(1.0, 0.6, 0.15, 1.0),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            });
            let fumee = materiaux.add(StandardMaterial {
                base_color: Color::srgba(0.3, 0.28, 0.26, 0.0),
                alpha_mode: AlphaMode::Blend,
                perceptual_roughness: 1.0,
                ..default()
            });
            Boule {
                feu: (
                    commands.spawn((Mesh3d(sphere.clone()), MeshMaterial3d(feu.clone()), Transform::default())).id(),
                    feu,
                ),
                fumee: (
                    commands.spawn((Mesh3d(sphere.clone()), MeshMaterial3d(fumee.clone()), Transform::default())).id(),
                    fumee,
                ),
            }
        });
        let age = maintenant.saturating_sub(*recu) as f32 / TICKS_PER_SECOND as f32;
        let r = f32::from(x.rayon).max(10.0);
        let p = v.monde(x.pos);
        let z = terrain.altitude(x.pos).unwrap_or(0.0);
        let duree_feu = if x.incendiaire { 6.0 } else { 1.5 };
        let (rayon_feu, alpha_feu) = if age < duree_feu {
            (r * 0.4 * (age / 0.4).min(1.0) * if x.incendiaire { 1.5 } else { 1.0 }, 1.0 - age / duree_feu)
        } else {
            (0.0, 0.0)
        };
        if let Ok((mut tr, mut vi)) = poses.get_mut(b.feu.0) {
            tr.translation = Vec3::new(p[0], p[1], z + rayon_feu * 0.3);
            tr.scale = Vec3::splat(rayon_feu.max(0.01));
            let voulu = if rayon_feu > 0.0 { vis } else { Visibility::Hidden };
            if *vi != voulu {
                *vi = voulu;
            }
        }
        if let Some(mut m) = materiaux.get_mut(&b.feu.1) {
            m.base_color = if x.incendiaire {
                Color::srgba(1.0, 0.42, 0.08, alpha_feu)
            } else {
                Color::srgba(1.0, 0.75, 0.3, alpha_feu)
            };
        }
        let vie = DUREE_EXPLOSIONS as f32 / TICKS_PER_SECOND as f32;
        let a = ((age - 0.3) / vie).clamp(0.0, 1.0);
        if let Ok((mut tr, mut vi)) = poses.get_mut(b.fumee.0) {
            tr.translation = Vec3::new(p[0] + vent[0] * age, p[1] + vent[1] * age, z + r * 0.3 + age * 3.0);
            tr.scale = Vec3::splat(r * (0.3 + 0.8 * a.sqrt()));
            if *vi != vis {
                *vi = vis;
            }
        }
        if let Some(mut m) = materiaux.get_mut(&b.fumee.1) {
            m.base_color.set_alpha(if age < 0.3 { 0.0 } else { 0.7 * (1.0 - a) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::protocol::Plages;

    fn plat() -> Sol {
        let n = crate::relief::COTE * crate::relief::COTE;
        Sol { alt: vec![0.0; n], couleurs: vec![[0; 3]; n] }
    }

    #[test]
    fn centres_et_cases() {
        assert_eq!(centre(0), [-499.0, -499.0]);
        assert_eq!(centre(500 * 499 + 499), [499.0, 499.0]);
        for k in [0, 1, 777, 249_999] {
            assert_eq!(case(centre(k)), k);
        }
    }

    #[test]
    fn pans_sans_changer_de_ligne() {
        // Une plage qui déborde sur la ligne suivante : deux lignes, pans de 5 cases au plus.
        let e = FeuTile { tile: TileId { ix: 0, iy: 0 }, en_feu: Plages::default(), brulees: Plages(vec![(497, 503)]) };
        let m = sol_brule(&e, &plat()).unwrap();
        // 497..500 (3 cases) puis 500..503 (3 cases) : deux pans, 8 sommets.
        assert_eq!(m.count_vertices(), 8);
    }

    #[test]
    fn elements_des_cases_en_feu() {
        let t = TileId { ix: 175, iy: 6825 };
        let e = FeuTile { tile: t, en_feu: Plages::depuis(0..1000), brulees: Plages::default() };
        let (feu, fumee) = elements(t, &e, &plat(), None);
        // 1 000 flammes au sol, des braises, au moins trois bouffées.
        let genres = |x: &Elements, g: f32| x.param.iter().step_by(4).filter(|p| p[0] == g).count();
        assert_eq!(genres(&feu, FLAMME), 1000);
        assert!(genres(&feu, BRAISE) > 100);
        assert!(genres(&fumee, FUMEE) >= 3);
        // Rien sans case en feu.
        let vide = FeuTile { en_feu: Plages::default(), ..e };
        assert!(elements(t, &vide, &plat(), None).0.maillage().is_none());
    }
}
