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
//!   avec le vent ; au loin, celles d'un grand incendie laissent la place à sa fumée en volume
//!   ([`crate::panaches`]) ;
//! - les **constructions et dépôts** en feu ([`objets`]), de même ;
//! - une **lueur** orange sur ce qui entoure le foyer, qui vacille (fixe et flammes moins
//!   vives en mode épilepsie, C-08) ;
//! - le **sol brûlé**, mouillé ou couvert de retardant ([`sols`]) ;
//! - les vents des **tempêtes de feu** ([`vents`]), qui couchent flammes et fumée vers leur cœur ;
//! - au-dessus d'un **incinérateur en marche** (A-16), une fumée plus mince : les zombies la voient
//!   aussi.
//!
//! Toute l'animation est dans le shader (`feu.wesl`) : le CPU ne refait le
//! maillage d'une tile que quand son feu change (toutes les 2 s au plus).
//! Les arbres brûlés prennent leur modèle d'arbre mort ([`crate::arbres`]).
//! Les **explosions** (bombes) : une boule de feu brève, plus longue et plus rouge
//! pour une bombe incendiaire, puis un nuage de fumée qui monte et se dissipe.
//!
//! Comme le relief, chaque maillage est posé dans le repère de sa tile, et son
//! entité suit l'origine du rendu.

pub(crate) mod objets;
mod sols;
mod vents;

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{BATIMENT_EFFONDRE, BATIMENT_EN_FEU, FeuTile, GenreAction, TICKS_PER_SECOND, ZoneActive};

use crate::app::{GlobeRes, VueRes};
use crate::arbres::Foret;
use crate::batiments::Bati;
use crate::donnees::DonneesRes;
use crate::grain::{self, Tableau};
use crate::nombres::lisse;
use crate::relief::Sol;
use crate::reseau::Requetes;
use crate::state::{DUREE_EXPLOSIONS, StateRes, sans_feu};
use crate::terrain::Terrain;
use crate::vue::Vue;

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
/// Temps de maillage des feux par image : le reste attend l'image suivante.
const BUDGET_MAILLAGE: std::time::Duration = std::time::Duration::from_millis(6);
/// Bouffées de fumée d'un incinérateur.
const BOUFFEES: u64 = 6;
/// Hauteur au-dessus de son pied d'où part une bouffée (m, `feu.wesl`) : les cimes d'un incendie.
const DEPART_FUMEE: f32 = 25.0;
/// Haut de la cheminée d'un incinérateur, au-dessus du sol (m).
const CHEMINEE: f32 = 3.0;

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
    /// xy : centre de la vue (repère du rendu) ; z : 1 si les grands incendies ont leur fumée en
    /// volume ; w : rayon des feux reçus (m).
    #[uniform(4)]
    pub portee: Vec4,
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
        let attributs = [
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            Mesh::ATTRIBUTE_UV_1.at_shader_location(2),
            Mesh::ATTRIBUTE_COLOR.at_shader_location(3),
            vents::ATTRIBUT_VENT.at_shader_location(4),
        ];
        crate::rendu::effet(d, layout, &attributs, 0)
    }
}

/// Matériau de la lueur au sol (P-27, `lueur.wesl`), ajoutée à l'image.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct MatLueur {
    /// x : temps (s, borné) ; y : force ; z : 1 sans vacillement ; w : rayon des feux reçus (m).
    #[uniform(0)]
    pub reglage: Vec4,
    /// xy : centre de la vue (repère du rendu) ; z, w : distances de l'œil où la lueur paraît (m).
    #[uniform(1)]
    pub portee: Vec4,
}

impl Material for MatLueur {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/lueur.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/lueur.wesl".into()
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
        let attributs = [Mesh::ATTRIBUTE_POSITION.at_shader_location(0), Mesh::ATTRIBUTE_COLOR.at_shader_location(1)];
        crate::rendu::effet(d, layout, &attributs, 8)
    }
}

/// Plugin du feu et des explosions.
pub struct FeuxPlugin;

impl Plugin for FeuxPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/feu.wesl");
        bevy::asset::embedded_asset!(app, "shaders/lueur.wesl");
        app.add_plugins((MaterialPlugin::<MatFeu>::default(), MaterialPlugin::<MatLueur>::default()))
            .add_plugins((crate::fumee::FumeePlugin, crate::panaches::PanachesPlugin))
            .init_resource::<Feux>()
            .init_resource::<PlanchesEffets>()
            .init_resource::<crate::prevision::Prevision>()
            .insert_non_send(Requetes::<Req>::new())
            .add_systems(
                Update,
                (charger, crate::prevision::lancer, crate::prevision::montrer, mailler, poser, boules)
                    .chain()
                    .in_set(crate::etapes::EtapeImage::Scene),
            );
    }
}

/// Ce qui est dessiné d'une tile.
struct Rendu {
    /// État dessiné.
    etat: FeuTile,
    /// Arbres brûlés vus au dernier maillage (le semis peut arriver après le feu).
    arbres: usize,
    /// Version de la forêt : les arbres abattus changent les flammes de cime.
    foret: u32,
    /// Clé du feu des bâtiments (P-27) : état reçu et bâtiments chargés.
    bati: (usize, usize),
    /// Incinérateurs en marche (repère de la tile).
    fours: Vec<[f32; 2]>,
    /// Vent des tempêtes de feu qui couche ses flammes.
    vent: vents::Champ,
    flammes: Option<(Entity, Handle<Mesh>)>,
    fumee: Option<(Entity, Handle<Mesh>)>,
    brule: Option<(Entity, Handle<Mesh>)>,
    /// Eau et retardant au sol.
    mouille: Option<(Entity, Handle<Mesh>)>,
    /// Lueur au sol (P-27) : l'étendue en feu, vue de loin.
    sol_feu: Option<(Entity, Handle<Mesh>)>,
    /// Lumières du foyer, une par quart de tile en feu : entité, position (repère de la
    /// tile), intensité pleine (allumées près de l'œil seulement).
    lueurs: Vec<(Entity, [f32; 3], f32)>,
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
    mouille: Handle<StandardMaterial>,
    lueur: Handle<MatLueur>,
    sphere: Handle<Mesh>,
}

impl Communs {
    /// Lueur au sol, jusqu'au `bord` (centre, rayon) des feux reçus : pâle sous le soleil, vive la nuit.
    fn eclairer(
        &self,
        mats: &mut Assets<MatLueur>,
        (centre, rayon): ([f32; 2], f32),
        (t, jour): (f32, f32),
        epilepsie: bool,
    ) {
        let Some(mut m) = mats.get_mut(&self.lueur) else { return };
        let nuit = 1.0 - ((jour - 0.12) / 0.88).clamp(0.0, 1.0);
        m.reglage = Vec4::new(t, 0.45 + 0.75 * nuit, if epilepsie { 1.0 } else { 0.0 }, rayon);
        m.portee = Vec4::new(centre[0], centre[1], 150.0, 700.0);
    }

    /// Flammes et fumée : leur temps, le vent qui les couche, et la lumière qui les éclaire.
    fn animer(
        &self,
        mats: &mut Assets<MatFeu>,
        ((centre, rayon), panaches): (([f32; 2], f32), bool),
        vent: [f32; 2],
        (t, jour): (f32, f32),
        epilepsie: bool,
    ) {
        // Mode épilepsie : flammes moins vives (leur scintillement ne fait plus d'éclair).
        let flammes = Vec4::new(1.0, 1.0, 1.0, if epilepsie { 0.6 } else { 1.0 });
        // Fumée éclairée par le jour, à peine la nuit (la lueur du feu fait le reste).
        let fumee = Vec4::new(jour, jour, jour * 1.02, 1.0);
        for (h, lumiere) in [(&self.flammes, flammes), (&self.fumee, fumee)] {
            let Some(mut m) = mats.get_mut(h) else { continue };
            m.portee = Vec4::new(centre[0], centre[1], if panaches { 1.0 } else { 0.0 }, rayon);
            m.reglage = Vec4::new(vent[0], vent[1], t, IMAGES as f32);
            m.lumiere = lumiere;
        }
    }

    fn new(
        planches: Handle<Image>,
        mats_feu: &mut Assets<MatFeu>,
        mats_lueur: &mut Assets<MatLueur>,
        materiaux: &mut Assets<StandardMaterial>,
        meshes: &mut Assets<Mesh>,
    ) -> Communs {
        let mut feu = |additif| {
            mats_feu.add(MatFeu {
                reglage: Vec4::new(0.0, 0.0, 0.0, IMAGES as f32),
                lumiere: Vec4::ONE,
                planches: planches.clone(),
                portee: Vec4::ZERO,
                additif,
            })
        };
        let (flammes, fumee) = (feu(true), feu(false));
        // Au-dessus du sol : la couleur est celle des sommets (`sols`).
        let sol = StandardMaterial { base_color: Color::WHITE, reflectance: 0.02, depth_bias: 8.0, ..default() };
        Communs {
            flammes,
            fumee,
            brule: materiaux.add(StandardMaterial { perceptual_roughness: 1.0, ..sol.clone() }),
            mouille: materiaux.add(StandardMaterial { perceptual_roughness: 0.6, alpha_mode: AlphaMode::Blend, ..sol }),
            lueur: mats_lueur.add(MatLueur { reglage: Vec4::ZERO, portee: Vec4::ZERO }),
            sphere: meshes.add(Sphere::new(1.0).mesh().ico(2).unwrap_or_else(|_| Sphere::new(1.0).mesh().into())),
        }
    }
}

#[derive(Resource, Default)]
struct Feux {
    tiles: BTreeMap<TileId, Rendu>,
    communs: Option<Communs>,
    /// Planches d'effets, une fois reçues et posées comme image.
    planches: Option<Handle<Image>>,
    /// Vents des tempêtes de feu.
    vents: vents::Vents,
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

/// Éléments du feu d'une tile (pied, taille, phase, genre, intensité, montée), en quads.
#[derive(Default)]
struct Elements {
    pied: Vec<[f32; 3]>,
    coin: Vec<[f32; 2]>,
    taille_phase: Vec<[f32; 2]>,
    param: Vec<[f32; 4]>,
    indices: Vec<u32>,
    /// D'un grand incendie : de loin, sa fumée est en volume ([`crate::panaches`]).
    grand: bool,
}

impl Elements {
    fn ajouter(&mut self, pied: [f32; 3], taille: f32, phase: f32, genre: f32, intensite: f32, montee: f32) {
        let base = self.pied.len() as u32;
        for c in [[-1.0, 0.0], [1.0, 0.0], [1.0, 1.0], [-1.0, 1.0]] {
            self.pied.push(pied);
            self.coin.push(c);
            self.taille_phase.push([taille, phase]);
            self.param.push([genre, intensite, montee, if self.grand { 1.0 } else { 0.0 }]);
        }
        self.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    /// Le maillage, sous les vents `champ` des tempêtes de feu.
    fn maillage(self, champ: &vents::Champ) -> Option<Mesh> {
        (!self.indices.is_empty()).then(|| {
            let vent: Vec<[f32; 2]> = self.pied.iter().map(|p| vents::en(champ, [p[0], p[1]])).collect();
            Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pied)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.coin)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.taille_phase)
                .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.param)
                .with_inserted_attribute(vents::ATTRIBUT_VENT, vent)
                .with_inserted_indices(Indices::U32(self.indices))
        })
    }
}

/// Flammes (au sol et aux cimes) et braises, puis fumée, des cases en feu d'une tile.
/// Un bâtiment en feu (P-27) : centre (repère de la tile), hauteur et rayon (m), effondré.
pub(crate) struct BatimentEnFeu {
    pub centre: [f32; 2],
    pub hauteur: f32,
    pub rayon: f32,
    pub effondre: bool,
    pub graine: u64,
}

/// Incinérateurs en marche (A-16), par tile : d'où monte leur fumée, dans le repère de la tile.
fn incinerateurs(zones: &[ZoneActive]) -> BTreeMap<TileId, Vec<[f32; 2]>> {
    let mut v: BTreeMap<TileId, Vec<[f32; 2]>> = BTreeMap::new();
    for z in zones.iter().filter(|z| z.genre == GenreAction::Incineration) {
        let Pos { tile, local } = z.pos.normalized();
        v.entry(tile).or_default().push(local);
    }
    v
}

/// Fumée des incinérateurs `fours` d'une tile : une colonne mince, de la cheminée.
fn fumer(fours: &[[f32; 2]], sol: &Sol, fumee: &mut Elements) {
    for (i, p) in fours.iter().enumerate() {
        let u = |k: u64| tirage((i as u64) << 8 | k);
        let pied = [p[0], p[1], sol.altitude(*p) + CHEMINEE - DEPART_FUMEE];
        for k in 0..BOUFFEES {
            // Les bouffées se suivent, à peu près au même rythme.
            let phase = (k as f32 + 0.5 * u(k)) / BOUFFEES as f32;
            fumee.ajouter(pied, 5.0 + 2.0 * u(16 + k), phase, FUMEE, 0.7, 70.0 + 30.0 * u(32 + k));
        }
    }
}

/// Cases en feu d'une tile qui font un grand incendie, dont la fumée se voit de loin en volume : deux hectares. Un
/// bâtiment en feu compte pour cent.
const GRAND: usize = 5000;
const CASES_BATIMENT: usize = 100;
/// Flammes au plus des bâtiments d'une tile.
const FLAMMES_BATIMENTS_MAX: usize = 4000;

fn elements(
    t: TileId,
    etat: &FeuTile,
    sol: &Sol,
    foret: Option<&Foret>,
    batiments: &[BatimentEnFeu],
) -> (Elements, Elements) {
    let grand = etat.en_feu.len() as usize + CASES_BATIMENT * batiments.len() >= GRAND;
    let (mut feu, mut fumee) = (Elements::default(), Elements { grand, ..Elements::default() });
    // Bâtiments en feu (P-27) : par les fenêtres et au toit ; au ras des gravats s'il est effondré.
    let mut flammes = 0;
    for b in batiments {
        if flammes >= FLAMMES_BATIMENTS_MAX {
            break;
        }
        let u = |k: u64| tirage(hacher(b.graine ^ k));
        let z0 = sol.altitude(b.centre);
        let autour = |k: u64, r: f32| {
            let a = std::f32::consts::TAU * u(k);
            [b.centre[0] + r * a.cos(), b.centre[1] + r * a.sin()]
        };
        if b.effondre {
            for k in 0..3 {
                let p = autour(10 + k, b.rayon * 0.5 * u(20 + k));
                feu.ajouter(
                    [p[0], p[1], z0 + 0.3],
                    4.0 + b.rayon * 0.6 * (0.6 + 0.6 * u(30 + k)),
                    u(40 + k),
                    FLAMME,
                    1.0,
                    0.0,
                );
                flammes += 1;
            }
        } else {
            let au_toit = (b.rayon / 3.0).clamp(2.0, 6.0) as u64;
            for k in 0..au_toit {
                let p = autour(50 + k, b.rayon * 0.6 * u(60 + k));
                let taille = (b.hauteur * 1.1).max(6.0) * (0.8 + 0.4 * u(70 + k));
                feu.ajouter([p[0], p[1], z0 + b.hauteur * 0.85], taille, u(80 + k), FLAMME, 1.0, 0.0);
            }
            for k in 0..3 {
                let p = autour(90 + k, b.rayon * 0.95);
                let taille = b.hauteur * 0.6 + 2.5;
                feu.ajouter([p[0], p[1], z0 + b.hauteur * 0.3], taille, u(100 + k), FLAMME, 0.9, 0.0);
            }
            flammes += au_toit as usize + 3;
        }
        // Braises et une épaisse fumée noire.
        feu.ajouter([b.centre[0], b.centre[1], z0 + b.hauteur], 0.5, u(110), BRAISE, 1.0, 30.0 + 40.0 * u(111));
        for k in 0..2 {
            let taille = 30.0 + b.rayon * 2.5 * (0.8 + 0.4 * u(130 + k));
            fumee.ajouter(
                [b.centre[0], b.centre[1], z0 + b.hauteur],
                taille,
                u(120 + k),
                FUMEE,
                0.9,
                300.0 + 300.0 * u(140 + k),
            );
        }
    }
    objets::embraser(etat, sol, &mut feu, &mut fumee);
    let n = etat.en_feu.len() as usize;
    if n == 0 {
        return (feu, fumee);
    }
    let graine = hacher(u64::from(t.ix as u32) << 32 | u64::from(t.iy as u32));
    let h = |k: u32, s: u64| tirage(graine ^ u64::from(k).wrapping_mul(0x2545_F491_4F6C_DD1D) ^ s);
    // Au sol : feu courant dans la litière et les broussailles.
    let pas = n.div_ceil(FLAMMES_MAX);
    // Moins de flammes, plus grandes, quand beaucoup de cases brûlent ; plafonné (P-27 : une tile
    // entière en feu ferait des murs de flammes de 30 m dans la lande ou la haie).
    let elargi = (pas as f32).sqrt().min(1.8);
    for k in etat.en_feu.cases().step_by(pas) {
        let c = centre(k);
        let p = [c[0] + (h(k, 1) - 0.5) * 1.6, c[1] + (h(k, 2) - 0.5) * 1.6];
        let taille = (2.2 + 2.8 * h(k, 3)) * elargi;
        feu.ajouter([p[0], p[1], sol.altitude(p) - 0.3], taille, h(k, 4), FLAMME, 0.8 + 0.2 * h(k, 5), 0.0);
    }
    // Aux cimes : chaque grand arbre d'une case en feu brûle (feu de cimes).
    if let Some(f) = foret {
        let mut cimes = 0;
        for (a, couche) in f.grands() {
            if cimes >= CIMES_MAX {
                break;
            }
            let k = case(a.pos);
            if !etat.en_feu.contient(k) {
                continue;
            }
            cimes += 1;
            let r = h(k, u64::from(a.graine));
            // Abattu par un souffle (G-05) : le feu court le long du tronc couché.
            if let Some(s) = couche {
                for (f, k2) in [(0.35, 11), (0.75, 12)] {
                    let p = [a.pos[0] + s[0] * a.hauteur * f, a.pos[1] + s[1] * a.hauteur * f];
                    feu.ajouter(
                        [p[0], p[1], sol.altitude(p) + 0.3],
                        a.hauteur * (0.35 + 0.25 * r),
                        h(k, u64::from(a.graine) ^ k2),
                        FLAMME,
                        1.0,
                        0.0,
                    );
                }
                continue;
            }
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

/// Mailles de la lueur au sol par côté de tile : 8 m, 4 × 4 cases.
const MAILLES_LUEUR: usize = 125;

/// Lueur au sol (P-27) : une grille de mailles de 8 m sur le relief, chaque sommet portant la
/// part de cases en feu des quatre mailles qui le touchent (lisière douce, sans point ni bord
/// de tile) ; dans une forêt, aux deux tiers des houppiers debout, d'où se voit un feu de cimes.
fn sol_en_feu(etat: &FeuTile, sol: &Sol, foret: Option<&Foret>) -> Option<Mesh> {
    if etat.en_feu.is_empty() {
        return None;
    }
    let n = MAILLES_LUEUR;
    let cote = 1000.0 / n as f32;
    let mut part = vec![0u8; n * n];
    for k in etat.en_feu.cases() {
        let (i, j) = ((k % 500) as usize * n / 500, (k / 500) as usize * n / 500);
        part[j * n + i] = part[j * n + i].saturating_add(1);
    }
    let pleine = (500 / n).pow(2) as f32;
    let mut cimes = vec![0.0f32; n * n];
    if let Some(f) = foret {
        for (a, _) in f.grands().filter(|(_, couche)| couche.is_none()) {
            let i = (((a.pos[0] + 500.0) / cote) as usize).min(n - 1);
            let j = (((a.pos[1] + 500.0) / cote) as usize).min(n - 1);
            if part[j * n + i] > 0 {
                cimes[j * n + i] = cimes[j * n + i].max(a.hauteur);
            }
        }
    }
    // Sommets : coins des mailles ; part moyenne et cime la plus haute des mailles voisines de la
    // tile (au bord, celles de la tile seules : compter pour rien celles d'à côté ferait une
    // couture sombre à chaque bord de tile).
    let m = n + 1;
    let mut sommets = vec![(0.0f32, 0.0f32); m * m];
    for j in 0..m {
        for i in 0..m {
            let (mut s, mut h, mut k) = (0.0f32, 0.0f32, 0.0f32);
            for (di, dj) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (a, b) = (i as isize - di, j as isize - dj);
                if a >= 0 && b >= 0 && (a as usize) < n && (b as usize) < n {
                    let q = b as usize * n + a as usize;
                    s += f32::from(part[q]) / pleine;
                    h = h.max(cimes[q]);
                    k += 1.0;
                }
            }
            sommets[j * m + i] = (s / k.max(1.0), h);
        }
    }
    let (mut p, mut c, mut idx) = (Vec::new(), Vec::new(), Vec::new());
    let mut numero = vec![u32::MAX; m * m];
    for j in 0..n {
        for i in 0..n {
            let coins = [j * m + i, j * m + i + 1, (j + 1) * m + i + 1, (j + 1) * m + i];
            if coins.iter().all(|&q| sommets[q].0 <= 0.0) {
                continue;
            }
            let mut v = [0u32; 4];
            for (r, &q) in coins.iter().enumerate() {
                if numero[q] == u32::MAX {
                    numero[q] = p.len() as u32;
                    let (x, y) = ((q % m) as f32 * cote - 500.0, (q / m) as f32 * cote - 500.0);
                    let (part, cime) = sommets[q];
                    let z = sol.altitude([x.clamp(-499.9, 499.9), y.clamp(-499.9, 499.9)]) + 0.4 + 0.66 * cime;
                    p.push([x, y, z]);
                    c.push([part, 0.0, 0.0, 1.0]);
                }
                v[r] = numero[q];
            }
            idx.extend([v[0], v[1], v[2], v[0], v[2], v[3]]);
        }
    }
    Some(
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, p)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, c)
            .with_inserted_indices(Indices::U32(idx)),
    )
}

/// Planches d'effets en image : tableau de couches, bords nets (pas de répétition).
pub fn image_planches(g: Tableau) -> Image {
    use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSamplerDescriptor};
    crate::rendu::image_tableau(
        g,
        ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::ClampToEdge,
            address_mode_v: ImageAddressMode::ClampToEdge,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            ..Default::default()
        },
    )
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

/// Requête des planches d'effets (`effets.p24t`, publication d'assets).
#[derive(Clone, Copy)]
struct Req;

/// Planches d'effets lues, avec ou sans la planche d'explosion.
fn lire_planches(octets: &[u8]) -> Option<Tableau> {
    grain::decoder(octets, COUCHES_EXPLOSIONS).or_else(|| grain::decoder(octets, COUCHES))
}

/// Demande les planches d'effets une fois la publication connue, puis les pose comme image.
fn charger(
    requetes: NonSend<Requetes<Req>>,
    donnees: Res<DonneesRes>,
    mut demandees: Local<bool>,
    mut feux: ResMut<Feux>,
    mut images: ResMut<Assets<Image>>,
    mut partagees: ResMut<PlanchesEffets>,
) {
    if !*demandees && let Some(p) = &donnees.0.publications {
        requetes.get_essentiel(Req, &p.url_assets(CHEMIN));
        *demandees = true;
    }
    for (_, r) in requetes.drain() {
        let Some(t) = r.ok().and_then(|rep| lire_planches(&rep.octets)) else {
            warn!("{CHEMIN} absent ou illisible : feu sans flammes");
            continue;
        };
        info!("effets : {} couches de {} px", t.couches, t.cote);
        let couches = t.couches;
        let h = images.add(image_planches(t));
        *partagees = PlanchesEffets { image: Some(h.clone()), couches };
        feux.planches = Some(h);
    }
}

/// Rend tout ce qui est dessiné d'une tile.
fn rendre(commands: &mut Commands, meshes: &mut Assets<Mesh>, r: Rendu) {
    for (e, h) in [r.flammes, r.fumee, r.brule, r.mouille, r.sol_feu].into_iter().flatten() {
        commands.entity(e).despawn();
        meshes.remove(&h);
    }
    for (e, ..) in r.lueurs {
        commands.entity(e).despawn();
    }
}

/// Bâtiments en feu d'une tile, d'après l'état du feu et les dégâts de chacun ; aucun si
/// l'état reçu ne va pas avec les bâtiments chargés.
fn batiments_en_feu(etats: &[u8], degats: &[u8], bati: &Bati) -> Vec<BatimentEnFeu> {
    if etats.len() != bati.bats.len() {
        return Vec::new();
    }
    let centres = bati.centres();
    etats
        .iter()
        .enumerate()
        .filter(|(_, e)| **e == BATIMENT_EN_FEU)
        .map(|(i, _)| {
            let b = &bati.bats[i];
            BatimentEnFeu {
                centre: centres[i],
                hauteur: bati.repli.hauteur(b),
                rayon: (beta1_common::batiment::emprise(b) / std::f32::consts::PI).sqrt().max(1.5),
                effondre: degats.get(i) == Some(&BATIMENT_EFFONDRE),
                graine: b.id,
            }
        })
        .collect()
}

/// Lumières d'une tile en feu : une par quart de tile (500 m), au milieu de ses cases en feu,
/// avec leur nombre ; `autres` : bâtiments et objets en feu, et les cases pour lesquelles ils comptent. Une seule par
/// tile faisait de loin une grille de taches orange, une par kilomètre.
fn foyers(cases: impl Iterator<Item = u32>, autres: impl Iterator<Item = ([f32; 2], u32)>) -> Vec<([f32; 2], u32)> {
    let mut quarts = [(0.0f64, 0.0f64, 0u32); 4];
    for (c, poids) in cases.map(|k| (centre(k), 1)).chain(autres) {
        let q = &mut quarts[usize::from(c[0] >= 0.0) + 2 * usize::from(c[1] >= 0.0)];
        q.0 += f64::from(c[0]) * f64::from(poids);
        q.1 += f64::from(c[1]) * f64::from(poids);
        q.2 += poids;
    }
    quarts
        .into_iter()
        .filter(|q| q.2 > 0)
        .map(|(x, y, n)| ([(x / f64::from(n)) as f32, (y / f64::from(n)) as f32], n))
        .collect()
}

/// Refait les maillages des tiles dont l'état du feu a changé (et dont le relief est là).
#[allow(clippy::too_many_arguments)]
fn mailler(
    mut commands: Commands,
    state: Res<StateRes>,
    terrain: Res<Terrain>,
    mut feux: ResMut<Feux>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats_feu: ResMut<Assets<MatFeu>>,
    mut mats_lueur: ResMut<Assets<MatLueur>>,
    mut materiaux: ResMut<Assets<StandardMaterial>>,
    (prevision, vue, temps): (Res<crate::prevision::Prevision>, Res<VueRes>, Res<Time>),
) {
    let f = &mut *feux;
    // Sans planches (fichier absent), pas de flammes : le sol brûlé et la fumée des explosions restent.
    let Some(planches) = f.planches.clone() else { return };
    let communs = f
        .communs
        .get_or_insert_with(|| Communs::new(planches, &mut mats_feu, &mut mats_lueur, &mut materiaux, &mut meshes));
    let (mat_flammes, mat_fumee, mat_lueur) = (communs.flammes.clone(), communs.fumee.clone(), communs.lueur.clone());
    let (mat_brule, mat_mouille) = (communs.brule.clone(), communs.mouille.clone());
    f.vents.suivre(&state.0, temps.elapsed_secs());
    let mut fours = incinerateurs(&state.0.zones_actives);
    let recues = state.0.feux.keys().chain(state.0.feux_bati.keys()).chain(fours.keys()).copied();
    let toutes: std::collections::BTreeSet<TileId> = recues.chain(prevision.tiles()).collect();
    // Tiles oubliées par l'état (hors de portée) : rien à garder.
    let partis: Vec<TileId> = f.tiles.keys().filter(|t| !toutes.contains(t)).copied().collect();
    for r in partis.iter().filter_map(|t| f.tiles.remove(t)) {
        rendre(&mut commands, &mut meshes, r);
    }
    // Les plus proches de la vue d'abord, dans un budget de temps par image : à l'éclair, toutes
    // les tiles prévues changent à la fois (P-27).
    let mut toutes: Vec<TileId> = toutes.into_iter().collect();
    if let Some(v) = &vue.0 {
        toutes.sort_by_key(|t| v.centre.distance(Pos { tile: *t, local: [0.0, 0.0] }) as u32);
    }
    let debut = std::time::Instant::now();
    for t in &toutes {
        if debut.elapsed() > BUDGET_MAILLAGE {
            break;
        }
        let vide = sans_feu(*t);
        let etat = prevision.etat(*t).or_else(|| state.0.feux.get(t)).unwrap_or(&vide);
        let Some(sol) = terrain.sol(*t) else { continue };
        let foret = terrain.foret(*t);
        let arbres = foret.map_or(0, |f| f.arbres.len());
        let version = foret.map_or(0, |f| f.version);
        let feux_bati = state.0.feux_bati.get(t);
        let bati_tile = terrain.bati(*t);
        let bati = (feux_bati.map_or(0, |a| std::sync::Arc::as_ptr(a) as usize), bati_tile.map_or(0, |b| b.bats.len()));
        let fours = fours.remove(t).unwrap_or_default();
        let vent = f.vents.champ(*t);
        let a_faire = f.tiles.get(t).is_none_or(|r| {
            (r.arbres, r.foret, r.bati) != (arbres, version, bati)
                || r.etat != *etat
                || r.fours != fours
                || r.vent != vent
        });
        if !a_faire {
            continue;
        }
        let r = f.tiles.entry(*t).or_insert_with(|| Rendu {
            etat: etat.clone(),
            arbres,
            foret: version,
            bati,
            fours: Vec::new(),
            vent,
            flammes: None,
            fumee: None,
            brule: None,
            mouille: None,
            sol_feu: None,
            lueurs: Vec::new(),
        });
        r.etat = etat.clone();
        (r.arbres, r.foret, r.bati, r.vent) = (arbres, version, bati, vent);
        let degats = state.0.degats.get(t);
        let en_feu = match (feux_bati, bati_tile) {
            (Some(etats), Some(b)) => batiments_en_feu(etats, degats.map_or(&[][..], |d| &d[..]), b),
            _ => Vec::new(),
        };
        let (feu, mut fumee) = elements(*t, etat, sol, foret, &en_feu);
        fumer(&fours, sol, &mut fumee);
        r.fours = fours;
        placer(&mut commands, &mut meshes, &mut r.flammes, feu.maillage(&vent), &mat_flammes, true);
        placer(&mut commands, &mut meshes, &mut r.fumee, fumee.maillage(&vent), &mat_fumee, true);
        placer(&mut commands, &mut meshes, &mut r.brule, sols::brule(etat, sol), &mat_brule, false);
        placer(&mut commands, &mut meshes, &mut r.mouille, sols::mouille(etat, sol), &mat_mouille, false);
        placer(&mut commands, &mut meshes, &mut r.sol_feu, sol_en_feu(etat, sol, foret), &mat_lueur, false);
        for (e, ..) in r.lueurs.drain(..) {
            commands.entity(e).despawn();
        }
        let batiments = en_feu.iter().map(|b| (b.centre, CASES_BATIMENT as u32));
        for (m, n) in foyers(etat.en_feu.cases(), batiments.chain(crate::fumee::objets(etat))) {
            let e = commands
                .spawn((
                    Transform::default(),
                    Visibility::Hidden,
                    PointLight {
                        color: Color::srgb(1.0, 0.45, 0.12),
                        intensity: 0.0,
                        range: 600.0,
                        radius: 30.0,
                        ..default()
                    },
                ))
                .id();
            r.lueurs.push((e, [m[0], m[1], sol.altitude(m) + 30.0], 2.0e8 * (n as f32 / 500.0).sqrt().min(8.0)));
        }
    }
}

/// Le feu se voit-il d'ici ? Ni sur le globe, ni de plus haut que le relief.
fn visible(v: &Vue, globe: &GlobeRes, fenetres: &Query<&Window>) -> bool {
    let hauteur = fenetres.single().map_or(1080.0, |f| f.height());
    !globe.actif() && v.distance(hauteur) <= crate::relief::VISIBLE
}

/// Pose les maillages sur l'origine du rendu ; temps et vent du feu.
#[allow(clippy::too_many_arguments)]
fn poser(
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    temps: Res<Time>,
    fenetres: Query<&Window>,
    soleil: Query<&DirectionalLight, With<crate::rendu::Soleil>>,
    (feux, acces): (Res<Feux>, Res<crate::accessibilite::Accessibilite>),
    mut mats_feu: ResMut<Assets<MatFeu>>,
    mut mats_lueur: ResMut<Assets<MatLueur>>,
    mut poses: Query<(&mut Transform, &mut Visibility)>,
    (cameras, mut lumieres): (Query<&GlobalTransform, With<crate::app::CameraPrincipale>>, Query<&mut PointLight>),
    panaches: Res<crate::panaches::Panaches>,
) {
    let Some(v) = &vue.0 else { return };
    let visible = visible(v, &globe, &fenetres);
    let f = &*feux;
    // Temps borné (C-01) : les cycles du shader tiennent dans l'heure.
    let t = temps.elapsed_secs_wrapped() % 3600.0;
    let epilepsie = acces.epilepsie;
    if let Some(c) = &f.communs {
        // Au bord des feux reçus du serveur (autour du centre de la vue), tout s'estompe.
        let bord = (v.monde(v.centre), beta1_common::protocol::RAYON_FEUX);
        let jour = crate::rendu::clarte(&soleil);
        c.eclairer(&mut mats_lueur, bord, (t, jour), epilepsie);
        c.animer(&mut mats_feu, (bord, panaches.actifs()), state.0.meteo.vent_ms(), (t, jour), epilepsie);
    }
    let oeil = cameras.iter().next().map(|g| g.translation());
    let mut placer = |e: Entity, ici: Vec3, vu: bool| {
        let Ok((mut tr, mut vi)) = poses.get_mut(e) else { return };
        tr.translation = ici;
        vi.set_if_neq(if vu { Visibility::Inherited } else { Visibility::Hidden });
    };
    for (id, r) in &f.tiles {
        let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
        for (e, _) in [&r.flammes, &r.fumee, &r.brule, &r.mouille, &r.sol_feu].into_iter().flatten() {
            placer(*e, Vec3::new(c[0], c[1], 0.0), visible);
        }
        for &(e, p, pleine) in &r.lueurs {
            // La lueur vacille (fixe en mode épilepsie).
            let vacille = if epilepsie { 1.0 } else { 1.0 + 0.15 * (t * 7.0).sin() * (t * 2.3 + p[0]).sin() };
            let ici = Vec3::new(c[0] + p[0], c[1] + p[1], p[2] * vacille);
            // Allumée près de l'œil seulement : de loin, la lueur au sol fait le feu.
            let pres = oeil.map_or(1.0, |o| 1.0 - lisse(1000.0, 3000.0, o.distance(ici)));
            let allumee = visible && pres > 0.0;
            placer(e, ici, allumee);
            if allumee && let Ok(mut l) = lumieres.get_mut(e) {
                l.intensity = pleine * pres;
            }
        }
    }
}

/// Boules de feu et fumée des explosions, sans la planche d'explosion : avec elle, elles sont au module
/// [`crate::explosions`].
#[allow(clippy::too_many_arguments)]
fn boules(
    mut commands: Commands,
    (state, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    fenetres: Query<&Window>,
    mut feux: ResMut<Feux>,
    mut materiaux: ResMut<Assets<StandardMaterial>>,
    images: Res<Assets<Image>>,
    mut poses: Query<(&mut Transform, &mut Visibility)>,
) {
    let Some(v) = &vue.0 else { return };
    let f = &mut *feux;
    let planche = f
        .planches
        .as_ref()
        .and_then(|h| images.get(h))
        .is_some_and(|i| i.texture_descriptor.size.depth_or_array_layers > COUCHES);
    let Some(sphere) = f.communs.as_ref().map(|c| c.sphere.clone()).filter(|_| !planche) else { return };
    let vis = if visible(v, &globe, &fenetres) { Visibility::Inherited } else { Visibility::Hidden };
    let vent = state.0.meteo.vent_ms();
    // Boule de feu, puis fumée qui monte et s'étale.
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
pub(crate) mod tests {
    use super::*;
    use beta1_common::protocol::{ObjetEnFeu, Plages};

    pub(crate) fn plat() -> Sol {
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
    fn un_foyer_par_quart_de_tile() {
        assert!(foyers([].into_iter(), [].into_iter()).is_empty());
        // Deux cases voisines au sud-ouest, un bâtiment au nord-est, qui compte pour cent.
        let batiment = [([100.0, 200.0], 100)];
        let f = foyers([0, 1].into_iter(), batiment.into_iter());
        assert_eq!(f, [([-498.0, -499.0], 2), ([100.0, 200.0], 100)]);
        // Une case de plus à côté du bâtiment déplace à peine son foyer.
        let f = foyers([case([201.0, 201.0])].into_iter(), batiment.into_iter());
        assert!(f.len() == 1 && f[0].1 == 101 && (f[0].0[0] - 101.0).abs() < 0.1, "{f:?}");
    }

    #[test]
    fn planches_avec_ou_sans_explosion() {
        let fichier = |couches: u32| {
            let mut b = b"P24T".to_vec();
            b.extend([1u32.to_le_bytes(), couches.to_le_bytes()].concat());
            b.resize(12 + 4 * couches as usize, 0);
            b
        };
        for c in [COUCHES, COUCHES_EXPLOSIONS] {
            assert_eq!(lire_planches(&fichier(c)).map(|t| t.couches), Some(c));
        }
        assert!(lire_planches(&fichier(3)).is_none());
    }

    #[test]
    fn elements_des_cases_en_feu() {
        let t = TileId { ix: 175, iy: 6825 };
        let e = FeuTile { en_feu: Plages::depuis(0..1000), ..sans_feu(t) };
        let (feu, fumee) = elements(t, &e, &plat(), None, &[]);
        // 1 000 flammes au sol, des braises, au moins trois bouffées.
        let genres = |x: &Elements, g: f32| x.param.iter().step_by(4).filter(|p| p[0] == g).count();
        assert_eq!(genres(&feu, FLAMME), 1000);
        assert!(genres(&feu, BRAISE) > 100);
        assert!(genres(&fumee, FUMEE) >= 3);
        // Un incinérateur en marche : une colonne de plus, depuis sa cheminée.
        let zone = |genre| ZoneActive { pos: Pos { tile: t, local: [510.0, 0.0] }, genre, part: 0 };
        let fours = incinerateurs(&[zone(GenreAction::Inhumation), zone(GenreAction::Incineration)]);
        let voisine = TileId { ix: 176, iy: 6825 };
        assert_eq!(fours, BTreeMap::from([(voisine, vec![[-490.0, 0.0]])]), "une fosse ne fume pas");
        let mut colonne = Elements::default();
        fumer(&fours[&voisine], &plat(), &mut colonne);
        assert_eq!(genres(&colonne, FUMEE), BOUFFEES as usize);
        assert_eq!(colonne.pied[0], [-490.0, 0.0, CHEMINEE - DEPART_FUMEE]);
        // Une tente en feu : des flammes et sa fumée, sans végétation.
        let tente = FeuTile { objets: vec![ObjetEnFeu { case: 0, rayon: 3 }], ..sans_feu(t) };
        let (feu, fumee) = elements(t, &tente, &plat(), None, &[]);
        assert_eq!((genres(&feu, FLAMME), genres(&fumee, FUMEE)), (5, 2));
        // Rien sans case en feu.
        let vide = FeuTile { en_feu: Plages::default(), ..e };
        assert!(elements(t, &vide, &plat(), None, &[]).0.maillage(&vents::CALME).is_none());
    }
}
