//! Mer au large (E-01) : une nappe d'eau sous le relief, au niveau des cases de
//! mer des tiles ([`crate::relief::MER`]), qui prolonge l'eau côtière là où il
//! n'y a ni tile ni carte (pleine mer hors des données). Même teinte et
//! mêmes réglages de matériau que la classe « mer » du sol : lumière du soleil
//! ou de la lune, reflets, ombres et brouillard de Bevy, comme le sol. Le relief
//! la cache là où il existe ; la carte à plat écarte ses pixels de mer hors du
//! globe (`plat.wesl`), pour que la nappe prenne le relais sans couture.
//!
//! Près de l'œil, quand la mer est agitée ([`crate::houle`]), la nappe s'ouvre : des carreaux d'une tile, assez fins pour
//! monter et descendre, en prennent la place partout où il n'y a pas de relief.
//!
//! Analogie : un fond de page, posé une fois sous toutes les tuiles, au lieu de
//! colorier chaque tuile de mer vide.

use std::collections::HashMap;

use beta1_common::geo::{Pos, TileId};
use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::houle::{EFFACEE, Houle};
use crate::relief::{self, MER};
use crate::rendu::{MatMer, MerExt};
use crate::terrain::Terrain;

/// Sous les cases de mer des tiles (−3 m) : le relief la cache, sans se disputer les pixels.
const PROFONDEUR: f32 = 0.3;
/// Demi-côté minimal de la nappe (m) : au-delà de l'horizon du relief.
const DEMI: f32 = 30_000.0;
/// Tiles autour de celle de l'œil où la nappe s'ouvre : au-delà, la surface ne bouge plus.
const TOUR: i32 = 3;
/// Demi-côté (m) de l'ouverture.
const OUVERTURE: f32 = (TOUR as f32 + 0.5) * 1000.0;
const _: () = assert!(OUVERTURE - 500.0 > EFFACEE[1]);
/// Niveaux de détail du relief que prend un carreau : près de l'œil, jusqu'à [`FIN`], puis plus loin.
const NIVEAUX: [u8; 2] = [1, 2];
/// Distance (m) de l'œil au centre d'un carreau où il passe de l'un à l'autre.
const FIN: f32 = 1200.0;
/// Jupe (m) sous les bords d'un carreau : elle cache les écarts avec ses voisins, dont le maillage est autre.
const JUPE: f32 = 8.0;

/// La nappe : entière, ouverte autour de l'œil, et les carreaux qui la referment.
#[derive(Resource, Default)]
struct Nappe {
    materiau: Handle<MatMer>,
    entiere: Option<Entity>,
    ouverte: Option<Entity>,
    maillages: [Handle<Mesh>; 2],
    /// Par tile : le carreau, et le rang de son maillage.
    carreaux: HashMap<TileId, (Entity, usize)>,
}

pub struct MerPlugin;

impl Plugin for MerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Nappe>().add_systems(Update, poser.after(crate::app::agiter));
    }
}

/// Teinte linéaire de la classe « mer » du sol.
fn teinte() -> Vec4 {
    let [r, v, b] = crate::sol::CLASSES[usize::from(crate::sol::classe::MER)].teinte;
    let c = Color::srgb_u8(r, v, b).to_linear();
    Vec4::new(c.red, c.green, c.blue, 1.0)
}

/// Une nappe de 2 × [`DEMI`] de côté, ouverte en son milieu sur 2 × [`OUVERTURE`].
fn anneau() -> Mesh {
    let bords = [-DEMI, -OUVERTURE, OUVERTURE, DEMI];
    let sommets: Vec<[f32; 3]> = bords.iter().flat_map(|y| bords.iter().map(|x| [*x, *y, 0.0])).collect();
    let carres = (0..9u32).filter(|k| *k != 4).map(|k| k / 3 * 4 + k % 3);
    let indices = carres.flat_map(|k| [k, k + 1, k + 5, k, k + 5, k + 4]).collect();
    let n = sommets.len();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, sommets.iter().map(|p| [p[0], p[1]]).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, sommets)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; n])
        .with_inserted_indices(Indices::U32(indices))
}

/// Un carreau de mer d'une tile, au niveau de détail `niveau` du relief.
fn carreau(niveau: u8) -> Mesh {
    let n = relief::COTE * relief::COTE;
    let plat = relief::Sol { alt: vec![MER; n], couleurs: vec![[0; 3]; n] };
    crate::terrain::mesh(relief::mailler(&plat, niveau, JUPE, |_| true))
}

/// Les tiles autour de celle de l'œil, `ici`, à refermer d'un carreau, et le rang de son maillage selon sa `distance`.
fn a_fermer(ici: TileId, dessine: impl Fn(TileId) -> bool, distance: impl Fn(TileId) -> f32) -> HashMap<TileId, usize> {
    let autour = (-TOUR..=TOUR).flat_map(|x| (-TOUR..=TOUR).map(move |y| TileId { ix: ici.ix + x, iy: ici.iy + y }));
    autour.filter(|t| !dessine(*t)).map(|t| (t, usize::from(distance(t) > FIN))).collect()
}

/// Crée la nappe et les maillages de ses carreaux.
fn creer(commands: &mut Commands, nappe: &mut Nappe, meshes: &mut Assets<Mesh>, mats: &mut Assets<MatMer>) {
    let base = StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 1.0, reflectance: 0.1, ..default() };
    nappe.materiau = mats.add(MatMer { base, extension: MerExt::new(teinte()) });
    nappe.maillages = NIVEAUX.map(|n| meshes.add(carreau(n)));
    let mut poser = |mesh: Handle<Mesh>| {
        let materiau = MeshMaterial3d(nappe.materiau.clone());
        Some(commands.spawn((Mesh3d(mesh), materiau, Transform::default(), Visibility::Hidden, NotShadowCaster)).id())
    };
    nappe.entiere = poser(meshes.add(Plane3d::new(Vec3::Z, Vec2::splat(0.5))));
    nappe.ouverte = poser(meshes.add(anneau()));
}

/// Crée la nappe, puis la garde sous la caméra ; cachée sur le globe.
#[allow(clippy::too_many_arguments)]
fn poser(
    mut commands: Commands,
    (vue, globe, terrain, houle): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>, Res<Houle>),
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut nappe: ResMut<Nappe>,
    (mut meshes, mut mats): (ResMut<Assets<Mesh>>, ResMut<Assets<MatMer>>),
    mut q: Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
) {
    let Some(v) = &vue.0 else { return };
    let nappe = &mut *nappe;
    let (Some(entiere), Some(ouverte)) = (nappe.entiere, nappe.ouverte) else {
        creer(&mut commands, nappe, &mut meshes, &mut mats);
        return;
    };
    let (Ok(f), Ok(camera)) = (fenetres.single(), cameras.single()) else { return };
    let (distance, oeil) = (v.distance(f.height()), camera.translation);
    let agitee = houle.agitee() && distance <= relief::VISIBLE && oeil.z - MER < EFFACEE[1];
    let ici = v.position([oeil.x, oeil.y]).tile;
    let au_centre = |t: TileId| Vec2::from(v.monde(Pos { tile: t, local: [0.0, 0.0] }));
    let mut placer = |e: Entity, montree: bool, t: Transform| {
        let Ok((mut place, mut vis)) = q.get_mut(e) else { return };
        vis.set_if_neq(if montree && !globe.actif() { Visibility::Inherited } else { Visibility::Hidden });
        place.set_if_neq(t);
    };
    // Entière, centrée sous le point visé, assez grande pour couvrir l'écran jusqu'au plan lointain ; ouverte, sur la tile
    // de l'œil.
    let c = v.monde(v.centre);
    let demi = DEMI.max(distance * 3.0);
    let sous = MER - PROFONDEUR;
    placer(entiere, !agitee, Transform::from_xyz(c[0], c[1], sous).with_scale(Vec3::new(2.0 * demi, 2.0 * demi, 1.0)));
    placer(ouverte, agitee, Transform::from_translation(au_centre(ici).extend(sous)));
    let voulus = if agitee && !globe.actif() {
        a_fermer(ici, |t| terrain.dessine(t), |t| oeil.distance(au_centre(t).extend(MER)))
    } else {
        HashMap::new()
    };
    nappe.carreaux.retain(|t, (e, _)| {
        let garde = voulus.contains_key(t);
        if !garde {
            commands.entity(*e).despawn();
        }
        garde
    });
    for (t, rang) in voulus {
        let place = Transform::from_translation(au_centre(t).extend(0.0));
        let mesh = Mesh3d(nappe.maillages[rang].clone());
        match nappe.carreaux.get_mut(&t) {
            Some((e, avant)) => {
                placer(*e, true, place);
                if std::mem::replace(avant, rang) != rang {
                    commands.entity(*e).insert(mesh);
                }
            }
            None => {
                let e = commands.spawn((mesh, MeshMaterial3d(nappe.materiau.clone()), place, NotShadowCaster)).id();
                nappe.carreaux.insert(t, (e, rang));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_eau_bleue_et_sombre() {
        let t = teinte();
        assert!(t.x < t.z && t.z < 0.2, "{t}");
    }

    #[test]
    fn la_nappe_s_ouvre_et_les_carreaux_la_referment() {
        let m = anneau();
        let Some(bevy::mesh::VertexAttributeValues::Float32x3(p)) = m.attribute(Mesh::ATTRIBUTE_POSITION) else {
            panic!("sans sommets")
        };
        let i: Vec<usize> = m.indices().unwrap().iter().collect();
        // Aire des triangles, tous tournés vers le ciel : la nappe moins l'ouverture.
        let aire = |t: &[usize; 3]| {
            let [a, b, c] = t.map(|k| Vec3::from(p[k]).truncate());
            f64::from((b - a).perp_dot(c - a)) / 2.0
        };
        let aires: Vec<f64> = i.as_chunks::<3>().0.iter().map(aire).collect();
        assert!(aires.iter().all(|a| *a > 0.0));
        let voulue = 4.0 * (f64::from(DEMI).powi(2) - f64::from(OUVERTURE).powi(2));
        assert!((aires.iter().sum::<f64>() / voulue - 1.0).abs() < 1e-6);
        // Les tiles sans relief dessiné, et elles seules ; finement, près de l'œil.
        let ici = TileId { ix: 100, iy: 6840 };
        let v = a_fermer(ici, |t| t.ix > 100, |t| (t.ix - 100).abs().max((t.iy - 6840).abs()) as f32 * 1000.0);
        assert_eq!(v.len(), 4 * 7);
        assert_eq!((v[&ici], v[&TileId { ix: 98, iy: 6840 }]), (0, 1));
    }
}
