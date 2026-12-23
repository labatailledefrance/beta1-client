//! Explosions et départs de coup en planches animées, au niveau de Factorio (E-01) :
//! la planche d'explosion d'`effets.p24t` (simulation Mantaflow rendue par le projet
//! dans Blender, `beta1-assets`), jouée une fois sur un panneau face à la caméra.
//! Boule de feu brève, puis fumée qui monte, dérive au vent et s'efface.
//!
//! - **Explosion** (bombe, obus) : à l'impact, à la taille de son souffle ; plus longue
//!   et plus rouge pour une munition incendiaire.
//! - **Départ du coup** d'une pièce d'artillerie (tir indirect) : la même planche, petite
//!   et brève, à la bouche du canon, côté cible ; fumée claire (poussière et gaz).
//!
//! Avec un `effets.p24t` sans planche d'explosion (publication plus ancienne), le module
//! `feux` garde ses boules de feu en sphères, et les départs ne sont pas dessinés.
//!
//! Mode épilepsie (C-08) : la boule de feu n'éclaire plus d'un coup, elle monte en une
//! seconde jusqu'au tiers de son éclat ([`crate::accessibilite::eclat`]) ; un départ de coup
//! n'est plus que sa fumée.

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;

use beta1_common::geo::Pos;
use beta1_common::protocol::TICKS_PER_SECOND;

use crate::app::{GlobeRes, StateRes, VueRes};
use crate::feux::{COUCHES, IMAGES_EXPLOSION, PlanchesEffets};
use crate::state::DUREE_EXPLOSIONS;
use crate::terrain::Terrain;

/// Durée de la planche pour une explosion (s) ; le reste de sa vie, la fumée s'efface.
const DUREE: f32 = 12.0;
/// Pour une munition incendiaire (s).
const DUREE_INCENDIAIRE: f32 = 16.0;
/// Côté du panneau, en rayons du souffle.
const COTE: f32 = 3.2;
/// Départ du coup : durée de la planche, vie, côté du panneau (s, s, m).
const DUREE_DEPART: f32 = 3.5;
const VIE_DEPART: f32 = 8.0;
const COTE_DEPART: f32 = 18.0;
/// Bouche du canon, sans modèle : distance au centre de la pièce, côté cible, et hauteur (m).
const BOUCHE: f32 = 6.5;
const HAUTEUR_BOUCHE: f32 = 2.5;
/// Départs gardés au plus (une batterie tire quelques coups par minute et par pièce).
const DEPARTS_MAX: usize = 64;

/// Images de la planche entre lesquelles fondre à l'âge `age` d'un effet de `duree`
/// secondes : (première, seconde, fondu). La boule de feu, au début de la planche,
/// passe vite ; la fumée, à la fin, s'attarde.
pub fn images(age: f32, duree: f32, n: u32) -> (u32, u32, f32) {
    let dernier = n.saturating_sub(1);
    let x = (age / duree).clamp(0.0, 1.0).powf(0.7) * dernier as f32;
    let a = (x.floor() as u32).min(dernier);
    (a, (a + 1).min(dernier), x - a as f32)
}

/// Opacité d'un effet de `duree` secondes (planche), vivant `vie` secondes : pleine
/// pendant la planche, puis effacée.
pub fn opacite(age: f32, duree: f32, vie: f32) -> f32 {
    if age <= duree { 1.0 } else { (1.0 - (age - duree) / (vie - duree).max(0.1)).clamp(0.0, 1.0) }
}

/// Bouche du canon d'une pièce en `de` qui tire vers `vers`.
pub fn bouche(de: Pos, vers: Pos) -> Pos {
    let v = de.vector_to(vers);
    let d = v[0].hypot(v[1]);
    if d < 1.0 { de } else { de.offset([v[0] / d * BOUCHE, v[1] / d * BOUCHE]) }
}

/// Matériau d'un panneau d'explosion : flammes ajoutées à l'image, ou fumée mélangée.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct MatExplosion {
    /// Couches des deux images, fondu, opacité.
    #[uniform(0)]
    pub reglage: Vec4,
    /// Teinte ; w : 1 flammes, 0 fumée.
    #[uniform(1)]
    pub teinte: Vec4,
    #[texture(2, dimension = "2d_array")]
    #[sampler(3)]
    pub planches: Handle<Image>,
    /// Ajouté à l'image (flammes) ; sinon mélangé (fumée).
    pub additif: bool,
}

impl Material for MatExplosion {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/explosion.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/explosion.wesl".into()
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
        d.vertex.buffers = vec![layout.0.get_layout(&[Mesh::ATTRIBUTE_UV_0.at_shader_location(0)])?];
        d.primitive.cull_mode = None;
        if let Some(s) = d.depth_stencil.as_mut() {
            s.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// Un effet dessiné : panneau des flammes et panneau de la fumée ; pour un départ, la bouche
/// au moment du coup (écart au pied estimé, dans le plan ; altitude), où il reste quand le
/// tube tourne ensuite.
struct Effet {
    feu: (Entity, Handle<MatExplosion>),
    fumee: (Entity, Handle<MatExplosion>),
    ancre: Option<Vec3>,
}

/// Clé d'un effet : position et tick de réception ; départ ou explosion.
type Cle = (bool, i32, i32, u32, u32, u64);

fn cle(depart: bool, p: Pos, recu: u64) -> Cle {
    (depart, p.tile.ix, p.tile.iy, p.local[0].to_bits(), p.local[1].to_bits(), recu)
}

/// Un effet à dessiner à cette image.
struct Voulu {
    cle: Cle,
    /// Point d'impact, ou bouche estimée d'après le tir.
    pied: Pos,
    /// Bouche dessinée du canon (repère du rendu), si la pièce a un modèle.
    bouche: Option<Vec3>,
    /// Côté du panneau (m), durée de la planche et vie (s).
    cote: f32,
    duree: f32,
    vie: f32,
    incendiaire: bool,
    /// Âge (s).
    age: f32,
}

#[derive(Resource, Default)]
struct Explosions {
    quad: Option<Handle<Mesh>>,
    effets: BTreeMap<Cle, Effet>,
    /// Départs de coup : bouche estimée, tick de réception, pièce qui a tiré (sa bouche
    /// dessinée, si elle a un modèle).
    departs: Vec<(Pos, u64, Option<u32>)>,
    /// Dernier tick dont les tirs ont été lus.
    vu: u64,
}

/// Explosions et départs de coup.
pub struct ExplosionsPlugin;

impl Plugin for ExplosionsPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/explosion.wesl");
        app.add_plugins(MaterialPlugin::<MatExplosion>::default())
            .init_resource::<Explosions>()
            // Après les véhicules : la bouche des canons est celle de cette image.
            .add_systems(Update, poser.after(crate::app::placer_camera).after(crate::app::EtapeImage::Modeles));
    }
}

fn quad() -> Mesh {
    let coins = vec![[-1.0, 0.0], [1.0, 0.0], [1.0, 1.0], [-1.0, 1.0]];
    let positions: Vec<[f32; 3]> = coins.iter().map(|c: &[f32; 2]| [c[0] * 0.5, 0.0, c[1]]).collect();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, coins)
        .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]))
}

#[allow(clippy::too_many_arguments)]
fn poser(
    mut commands: Commands,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    soleil: Query<&DirectionalLight, With<crate::app::Soleil>>,
    planches: Res<PlanchesEffets>,
    vehicules: Res<crate::vehicules::VehiculesRes>,
    mut x: ResMut<Explosions>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatExplosion>>,
    mut poses: Query<(&mut Transform, &mut Visibility)>,
) {
    let s = &state.0;
    let maintenant = s.tick.unwrap_or(0);
    let x = &mut *x;
    // Départs de coup : les tirs neufs d'une arme à tir indirect.
    let indirect = |arme: u16| {
        s.catalogue.as_ref().and_then(|c| c.armes().get(usize::from(arme))).is_some_and(|a| a.indirect.is_some())
    };
    let neufs: Vec<(Pos, u64, Option<u32>)> = s
        .tirs
        .iter()
        .filter(|(t, recu)| *recu > x.vu && indirect(t.arme))
        .map(|(t, recu)| (bouche(t.de, t.vers()), *recu, crate::state::pointage(&s.unites, t).map(|p| p.0)))
        .collect();
    x.vu = s.tirs.iter().map(|(_, r)| *r).max().unwrap_or(x.vu).max(x.vu);
    x.departs.extend(neufs);
    let vie_depart = (VIE_DEPART * TICKS_PER_SECOND as f32) as u64;
    x.departs.retain(|(_, recu, _)| recu + vie_depart > maintenant);
    if x.departs.len() > DEPARTS_MAX {
        let trop = x.departs.len() - DEPARTS_MAX;
        x.departs.drain(..trop);
    }
    let Some(image) = planches.image.clone().filter(|_| planches.couches > COUCHES) else { return };
    let Some(v) = &vue.0 else { return };
    let hauteur = fenetres.single().map_or(1080.0, |f| f.height());
    let visible = !globe.actif() && v.distance(hauteur) <= crate::relief::VISIBLE;
    let vis = if visible { Visibility::Inherited } else { Visibility::Hidden };
    let vent = s.meteo.vent_ms();
    let jour = soleil.iter().map(|l| l.illuminance).fold(0.0, f32::max);
    let clarte = (jour / 25_000.0).clamp(0.12, 1.0);
    let quad = x.quad.get_or_insert_with(|| meshes.add(quad())).clone();
    let vie = DUREE_EXPLOSIONS as f32 / TICKS_PER_SECOND as f32;
    let age = |recu: u64| maintenant.saturating_sub(recu) as f32 / TICKS_PER_SECOND as f32;
    let mut voulus: Vec<Voulu> = Vec::new();
    for (e, recu) in &s.explosions {
        voulus.push(Voulu {
            cle: cle(false, e.pos, *recu),
            pied: e.pos,
            bouche: None,
            cote: f32::from(e.rayon).max(10.0) * COTE,
            duree: if e.incendiaire { DUREE_INCENDIAIRE } else { DUREE },
            vie,
            incendiaire: e.incendiaire,
            age: age(*recu),
        });
    }
    for (p, recu, piece) in &x.departs {
        voulus.push(Voulu {
            cle: cle(true, *p, *recu),
            pied: *p,
            bouche: piece.and_then(|n| vehicules.bouche(n)),
            cote: COTE_DEPART,
            duree: DUREE_DEPART,
            vie: VIE_DEPART,
            incendiaire: false,
            age: age(*recu),
        });
    }
    let morts: Vec<Cle> = x.effets.keys().filter(|k| !voulus.iter().any(|w| w.cle == **k)).copied().collect();
    for k in morts {
        if let Some(e) = x.effets.remove(&k) {
            for (ent, m) in [e.feu, e.fumee] {
                commands.entity(ent).despawn();
                mats.remove(&m);
            }
        }
    }
    let base_feu = COUCHES as f32;
    let base_fumee = (COUCHES + IMAGES_EXPLOSION) as f32;
    let epilepsie = crate::accessibilite::epilepsie();
    for Voulu { cle: k, pied, bouche: bouche_dessinee, cote, duree, vie, incendiaire, age } in voulus {
        let effet = x.effets.entry(k).or_insert_with(|| {
            let mut panneau = |additif: bool| {
                let m =
                    mats.add(MatExplosion { reglage: Vec4::ZERO, teinte: Vec4::ONE, planches: image.clone(), additif });
                let e = commands
                    .spawn((
                        Mesh3d(quad.clone()),
                        MeshMaterial3d(m.clone()),
                        Transform::default(),
                        Visibility::Hidden,
                        NoFrustumCulling,
                        NotShadowCaster,
                    ))
                    .id();
                (e, m)
            };
            Effet { feu: panneau(true), fumee: panneau(false), ancre: None }
        });
        let (a, b, fondu) = images(age, duree, IMAGES_EXPLOSION);
        let op = opacite(age, duree, vie);
        let depart = k.0;
        // Pied du panneau : au sol pour une explosion ; pour un départ, sous la bouche du canon
        // (la boule de feu de la planche est à un dixième de sa hauteur).
        let m = v.monde(pied);
        if effet.ancre.is_none()
            && let Some(b) = bouche_dessinee
        {
            effet.ancre = Some(Vec3::new(b.x - m[0], b.y - m[1], b.z));
        }
        let base = match effet.ancre {
            Some(a) => Vec3::new(m[0] + a.x, m[1] + a.y, a.z - 0.1 * cote),
            None => {
                let sol =
                    terrain.altitude(pied).unwrap_or(0.0) + if depart { HAUTEUR_BOUCHE - 0.1 * cote } else { 0.0 };
                Vec3::new(m[0], m[1], sol)
            }
        };
        // La fumée dérive au vent et, la planche finie, monte encore un peu.
        let monte = (age - duree).max(0.0) * 1.5;
        let p = base + Vec3::new(vent[0] * age * 0.6, vent[1] * age * 0.6, monte);
        // Mode épilepsie : flammes sans éclair, aucune pour un départ.
        let eclat = if depart && epilepsie { 0.0 } else { crate::accessibilite::eclat(age, epilepsie) };
        for ((ent, h), base, flammes) in [(&effet.feu, base_feu, true), (&effet.fumee, base_fumee, false)] {
            if let Ok((mut tr, mut vi)) = poses.get_mut(*ent) {
                tr.translation = p;
                tr.scale = Vec3::splat(cote);
                if *vi != vis {
                    *vi = vis;
                }
            }
            if let Some(mut mat) = mats.get_mut(h) {
                let op = if flammes { op * eclat } else { op };
                mat.reglage = Vec4::new(base + a as f32, base + b as f32, fondu, op);
                mat.teinte = match (flammes, incendiaire, depart) {
                    (true, true, _) => Vec4::new(1.0, 0.62, 0.38, 1.0),
                    (true, ..) => Vec4::new(1.0, 1.0, 1.0, 1.0),
                    // Départ : poussière et gaz, plus clairs que la fumée d'un impact.
                    (false, _, true) => Vec4::new(1.15 * clarte, 1.08 * clarte, 0.95 * clarte, 0.0),
                    (false, ..) => Vec4::new(0.55 * clarte, 0.52 * clarte, 0.5 * clarte, 0.0),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    #[test]
    fn images_de_la_planche() {
        assert_eq!(images(0.0, 12.0, 32), (0, 1, 0.0));
        let (a, b, _) = images(12.0, 12.0, 32);
        assert_eq!((a, b), (31, 31), "fin de planche : la dernière image reste");
        assert_eq!(images(30.0, 12.0, 32).0, 31);
        // La boule de feu (les 7 premières images) passe en moins de deux secondes.
        assert!(images(2.0, 12.0, 32).0 >= 7);
        // Toujours croissant.
        let mut avant = 0.0;
        for k in 0..100 {
            let (a, _, f) = images(k as f32 * 0.15, 12.0, 32);
            let x = a as f32 + f;
            assert!(x >= avant);
            avant = x;
        }
    }

    #[test]
    fn opacite_et_bouche() {
        assert_eq!(opacite(5.0, 12.0, 20.0), 1.0);
        assert!((opacite(16.0, 12.0, 20.0) - 0.5).abs() < 1e-5);
        assert_eq!(opacite(25.0, 12.0, 20.0), 0.0);
        let de = Pos { tile: TileId { ix: 107, iy: 6848 }, local: [0.0, 0.0] };
        let vers = de.offset([30_000.0, -20_000.0]);
        let b = bouche(de, vers);
        assert!((b.distance(de) - BOUCHE).abs() < 1e-3);
        assert!(de.vector_to(b)[0] > 0.0 && de.vector_to(b)[1] < 0.0, "côté cible");
        assert_eq!(bouche(de, de), de);
    }
}
