//! Mer (E-01, A-11) : une surface plate au niveau de la marée ([`Terrain::niveau_mer`]), que la houle soulève
//! ([`crate::houle`]) et que le relief perce. Le rivage n'est dessiné nulle part : c'est là que le sol sort de l'eau.
//!
//! Trois morceaux, du même matériau (`mer.wesl`) :
//! - les **côtes** : au-dessus du relief d'une tile où la mer vient, une surface du même détail que lui, qui connaît le fond
//!   sous chacun de ses points : elle le laisse voir où il est peu profond ;
//! - les **carreaux** : autour de l'œil, les tiles de pleine mer, assez fins pour suivre la houle ;
//! - la **nappe** : partout, jusqu'à l'horizon. Elle passerait sur les terres plus basses que la mer : elle se dessine à son
//!   niveau, mais cède devant tout ce qui est plus haut que [`FOND`]. La carte à plat écarte ses pixels de mer hors du
//!   globe (`plat.wesl`), pour la laisser voir.
//!
//! Analogie : un fond de page, posé une fois sous toutes les tuiles, au lieu de colorier chaque tuile de mer vide.

use std::collections::HashMap;
use std::sync::Arc;

use beta1_common::geo::{Pos, TileId};
use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::houle::{EFFACEE, Houle};
use crate::relief::{self, COTE, MER, PAS, Sol};
use crate::rendu::{MatMer, MerExt};
use crate::terrain::{Cotiere, Etendue, Terrain};

/// Altitude (m) du fond au large : la nappe cède devant tout ce qui est plus haut, polders compris.
const FOND: f32 = MER - 5.0;
/// Demi-côté minimal de la nappe (m) : au-delà de l'horizon du relief.
const DEMI: f32 = 30_000.0;
/// Tiles autour de celle de l'œil où la pleine mer a ses carreaux : au-delà, on ne voit plus la coque d'un navire sous l'eau.
const TOUR: i32 = 3;
const _: () = assert!(TOUR as f32 * 1000.0 > EFFACEE[1]);
/// Côté d'un carreau de maillage (nœuds du relief) d'une tile de pleine mer : près de l'œil jusqu'à [`FIN`], plus loin, puis
/// d'une seule pièce quand rien ne bouge.
const SAUTS: [usize; 3] = [2, 5, COTE - 1];
const CALME: usize = 2;
/// Distance (m) de l'œil au centre d'un carreau où il passe du premier au deuxième.
const FIN: f32 = 1200.0;
/// Jupe (m) sous les bords d'une tile : elle cache les écarts avec ses voisines, dont le maillage est autre.
const JUPE: f32 = 8.0;
/// La surface va au plus à cette hauteur (m) de part et d'autre de zéro, marée et houle comprises.
const HAUTEUR: f32 = 16.0;
/// Côtes en train de se mailler, au plus.
const EN_COURS: usize = 6;

/// Ce que montre la surface d'une côte : le détail de son relief, et ce relief.
type Etat = (u8, Arc<Sol>);

/// La surface d'une tile où la mer vient.
#[derive(Default)]
struct Cote {
    posee: Option<(Entity, Handle<Mesh>)>,
    etat: Option<Etat>,
    tache: Option<(Etat, Task<Mesh>)>,
}

impl Cote {
    /// Elle est, ou sera bientôt, celle de cette tile.
    fn a_jour(&self, c: &Cotiere) -> bool {
        let voulu = |e: &Etat| e.0 == c.niveau && Arc::ptr_eq(&e.1, &c.sol);
        self.tache.as_ref().map(|t| &t.0).or(self.etat.as_ref()).is_some_and(voulu)
    }
}

/// La mer dessinée.
#[derive(Resource, Default)]
struct Mer {
    materiau: Handle<MatMer>,
    nappe: Option<Entity>,
    maillages: [Handle<Mesh>; 3],
    /// Par tile de pleine mer : le carreau, et le rang de son maillage.
    carreaux: HashMap<TileId, (Entity, usize)>,
    cotes: HashMap<TileId, Cote>,
}

pub struct MerPlugin;

impl Plugin for MerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Mer>().add_systems(Update, poser.after(crate::houle::agiter));
    }
}

/// Teinte linéaire d'une classe du sol.
fn teinte(classe: u8) -> Vec3 {
    let [r, v, b] = crate::sol::CLASSES[usize::from(classe)].teinte;
    Color::srgb_u8(r, v, b).to_linear().to_vec3()
}

/// Surface en cours de maillage : le fond (m) est la hauteur de ses sommets, que le shader met à celle de la mer.
#[derive(Default)]
struct Surface {
    positions: Vec<[f32; 3]>,
    /// De combien (m) le sommet pend sous la surface.
    jupes: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Surface {
    fn sommet(&mut self, p: [f32; 3], jupe: f32) -> u32 {
        self.positions.push(p);
        self.jupes.push([jupe, 0.0]);
        self.positions.len() as u32 - 1
    }

    /// Jupe sous le bord de `a` à `b`, vus de dehors dans le sens direct.
    fn jupe(&mut self, a: u32, b: u32) {
        let [c, d] = [a, b].map(|k| self.sommet(self.positions[k as usize], JUPE));
        self.indices.extend_from_slice(&[a, c, d, a, d, b]);
    }

    fn mesh(mut self) -> Mesh {
        // Deux sommets que rien ne dessine : la surface reste dans la boîte du maillage, où que la portent marée et houle.
        self.sommet([0.0, 0.0, -HAUTEUR], 0.0);
        self.sommet([0.0, 0.0, HAUTEUR], 0.0);
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.jupes)
            .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// La surface de la mer dans une tile de relief `sol` : les carreaux de `saut` nœuds de côté où elle vient, sur les nœuds et
/// les diagonales du relief ([`relief::mailler`]).
fn mailler(sol: &Sol, etendue: &Etendue, saut: usize) -> Surface {
    let n = (COTE - 1) / saut;
    let pas = PAS * saut as f32;
    let mut m = Surface::default();
    let mut rangs = vec![None; (n + 1) * (n + 1)];
    for (i, j) in (0..n).flat_map(|j| (0..n).map(move |i| (i, j))).filter(|c| etendue.couvre(saut, *c)) {
        let [a, b, c, d] = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(i, j)| {
            let p = [i as f32 * pas - 500.0, j as f32 * pas - 500.0, sol.alt[(j * COTE + i) * saut]];
            *rangs[j * (n + 1) + i].get_or_insert_with(|| m.sommet(p, 0.0))
        });
        m.indices.extend_from_slice(&[a, b, c, a, c, d]);
        for (_, a, b) in
            [(j == 0, a, b), (i + 1 == n, b, c), (j + 1 == n, c, d), (i == 0, d, a)].into_iter().filter(|b| b.0)
        {
            m.jupe(a, b);
        }
    }
    m
}

/// Les tiles de `mer` autour de celle de l'œil, `ici`, et le rang de leur maillage selon leur `distance`.
fn au_large(
    ici: TileId,
    agitee: bool,
    mer: impl Fn(TileId) -> bool,
    distance: impl Fn(TileId) -> f32,
) -> HashMap<TileId, usize> {
    let autour = (-TOUR..=TOUR).flat_map(|x| (-TOUR..=TOUR).map(move |y| TileId { ix: ici.ix + x, iy: ici.iy + y }));
    let rang = |t: TileId| if agitee { usize::from(distance(t) > FIN) } else { CALME };
    autour.filter(|t| mer(*t)).map(|t| (t, rang(t))).collect()
}

/// Ce qu'il faut pour poser la mer.
#[derive(SystemParam)]
struct Atelier<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    mats: ResMut<'w, Assets<MatMer>>,
    poses: Query<'w, 's, (&'static mut Transform, &'static mut Visibility), Without<CameraPrincipale>>,
}

impl Atelier<'_, '_> {
    fn creer(&mut self, mesh: Handle<Mesh>, materiau: &Handle<MatMer>, place: Transform) -> Entity {
        self.commands.spawn((Mesh3d(mesh), MeshMaterial3d(materiau.clone()), place, NotShadowCaster)).id()
    }

    /// Met `e` à sa place, sans rien écrire si elle y est.
    fn placer(&mut self, e: Entity, montree: bool, t: Transform) {
        let Ok((mut place, mut vis)) = self.poses.get_mut(e) else { return };
        vis.set_if_neq(if montree { Visibility::Inherited } else { Visibility::Hidden });
        place.set_if_neq(t);
    }
}

impl Mer {
    /// Crée la nappe, les matériaux et les maillages de la pleine mer.
    fn creer(&mut self, a: &mut Atelier) {
        let (eau, sable) = (teinte(crate::sol::classe::MER), teinte(crate::sol::classe::SABLE));
        let base = StandardMaterial { perceptual_roughness: 1.0, reflectance: 0.1, ..default() };
        let mut materiau = |nappe| a.mats.add(MatMer { base: base.clone(), extension: MerExt::new(eau, sable, nappe) });
        self.materiau = materiau(None);
        let nappe = materiau(Some(FOND));
        let large = Sol { alt: vec![FOND; COTE * COTE], couleurs: Vec::new() };
        self.maillages = SAUTS.map(|s| a.meshes.add(mailler(&large, &Etendue::pleine(), s).mesh()));
        let e = a.creer(self.maillages[CALME].clone(), &nappe, Transform::default());
        // Elle entoure toujours la caméra.
        a.commands.entity(e).insert(NoFrustumCulling);
        self.nappe = Some(e);
    }

    /// Retire les carreaux qui ne sont plus `voulus`, pose les autres.
    fn carreler(&mut self, a: &mut Atelier, voulus: HashMap<TileId, usize>, au_centre: impl Fn(TileId) -> Transform) {
        self.carreaux.retain(|t, (e, _)| {
            let garde = voulus.contains_key(t);
            if !garde {
                a.commands.entity(*e).despawn();
            }
            garde
        });
        for (t, rang) in voulus {
            let mesh = self.maillages[rang].clone();
            match self.carreaux.get_mut(&t) {
                Some((e, avant)) => {
                    a.placer(*e, true, au_centre(t));
                    if std::mem::replace(avant, rang) != rang {
                        a.commands.entity(*e).insert(Mesh3d(mesh));
                    }
                }
                None => {
                    let e = a.creer(mesh, &self.materiau, au_centre(t));
                    self.carreaux.insert(t, (e, rang));
                }
            }
        }
    }

    /// Suit les côtes dont le relief est dessiné : leur surface se maille en tâche de fond, l'ancienne reste jusque-là.
    fn border(&mut self, a: &mut Atelier, terrain: &Terrain, montree: bool, au_centre: impl Fn(TileId) -> Transform) {
        let voulues: HashMap<TileId, Cotiere> = terrain.cotieres().map(|c| (c.tile, c)).collect();
        self.cotes.retain(|t, c| {
            let garde = voulues.contains_key(t);
            if let Some((e, m)) = c.posee.take_if(|_| !garde) {
                a.commands.entity(e).despawn();
                a.meshes.remove(&m);
            }
            garde
        });
        let mut libres = EN_COURS.saturating_sub(self.cotes.values().filter(|c| c.tache.is_some()).count());
        for (t, voulue) in voulues {
            let cote = self.cotes.entry(t).or_default();
            if let Some((_, tache)) = &mut cote.tache
                && let Some(mesh) = block_on(poll_once(tache))
            {
                let mesh = a.meshes.add(mesh);
                cote.etat = cote.tache.take().map(|x| x.0);
                match &mut cote.posee {
                    Some((e, avant)) => {
                        a.commands.entity(*e).insert(Mesh3d(mesh.clone()));
                        a.meshes.remove(&std::mem::replace(avant, mesh));
                    }
                    None => cote.posee = Some((a.creer(mesh.clone(), &self.materiau, au_centre(t)), mesh)),
                }
            }
            if !cote.a_jour(&voulue) && cote.tache.is_none() && libres > 0 {
                libres -= 1;
                let etat = (voulue.niveau, voulue.sol.clone());
                let tache = AsyncComputeTaskPool::get()
                    .spawn(async move { mailler(&voulue.sol, &voulue.etendue, relief::saut(voulue.niveau)).mesh() });
                cote.tache = Some((etat, tache));
            }
            if let Some((e, _)) = &cote.posee {
                a.placer(*e, montree, au_centre(t));
            }
        }
    }
}

/// Crée la mer, puis la garde sous la caméra ; cachée sur le globe.
fn poser(
    (vue, globe, terrain, houle): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>, Res<Houle>),
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut mer: ResMut<Mer>,
    mut atelier: Atelier,
) {
    let Some(v) = &vue.0 else { return };
    let Some(nappe) = mer.nappe else { return mer.creer(&mut atelier) };
    let (Ok(f), Ok(camera)) = (fenetres.single(), cameras.single()) else { return };
    let (distance, oeil) = (v.distance(f.height()), camera.translation);
    let montree = !globe.actif() && distance <= relief::VISIBLE;
    let centre = |t: TileId| Vec2::from(v.monde(Pos { tile: t, local: [0.0, 0.0] })).extend(0.0);
    let au_centre = |t: TileId| Transform::from_translation(centre(t));
    // La nappe : centrée sous le point visé, assez grande pour couvrir l'écran jusqu'au plan lointain.
    let c = v.monde(v.centre);
    let cote = DEMI.max(distance * 3.0).max(crate::lointain::fin()) / 500.0;
    let etalee = Transform::from_xyz(c[0], c[1], 0.0).with_scale(Vec3::new(cote, cote, 1.0));
    atelier.placer(nappe, !globe.actif(), etalee);
    let ici = v.position([oeil.x, oeil.y]).tile;
    let agitee = houle.agitee() && oeil.z - terrain.niveau_mer() < EFFACEE[1];
    let voulus = if montree {
        au_large(ici, agitee, |t| terrain.au_large(t), |t| oeil.distance(centre(t)))
    } else {
        HashMap::new()
    };
    mer.carreler(&mut atelier, voulus, au_centre);
    mer.border(&mut atelier, &terrain, montree, au_centre);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Aire (m²) des triangles de `m` vue de dessus : les jupes n'en ont pas.
    fn aire(m: &Surface) -> f32 {
        let aire = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|k| Vec3::from(m.positions[k as usize]).truncate());
            (b - a).perp_dot(c - a) / 2.0
        };
        let aires: Vec<f32> = m.indices.as_chunks::<3>().0.iter().map(aire).collect();
        assert!(aires.iter().all(|a| *a >= 0.0), "tous tournés vers le ciel");
        aires.iter().sum()
    }

    #[test]
    fn une_eau_bleue_et_sombre() {
        let t = teinte(crate::sol::classe::MER);
        assert!(t.x < t.z && t.z < 0.2, "{t}");
    }

    #[test]
    fn la_pleine_mer_couvre_sa_tile() {
        let large = Sol { alt: vec![FOND; COTE * COTE], couleurs: Vec::new() };
        for s in SAUTS {
            let m = mailler(&large, &Etendue::pleine(), s);
            assert_eq!(aire(&m), 1.0e6, "{s}");
            // Des jupes sur ses quatre bords, et là seulement.
            let n = (COTE - 1) / s;
            assert_eq!(m.positions.len(), (n + 1) * (n + 1) + 8 * n);
            let pend = |(p, j): (&[f32; 3], &[f32; 2])| j[0] == 0.0 || p[0].abs() == 500.0 || p[1].abs() == 500.0;
            assert!(m.positions.iter().zip(&m.jupes).all(pend));
        }
        // Les tiles de pleine mer, et elles seules ; finement près de l'œil, d'une pièce quand rien ne bouge.
        let ici = TileId { ix: 100, iy: 6840 };
        let loin = |t: TileId| (t.ix - 100).abs().max((t.iy - 6840).abs()) as f32 * 1000.0;
        let v = au_large(ici, true, |t| t.ix <= 100, loin);
        assert_eq!(v.len(), 4 * 7);
        assert_eq!((v[&ici], v[&TileId { ix: 98, iy: 6840 }]), (0, 1));
        assert!(au_large(ici, false, |_| true, loin).values().all(|r| *r == CALME));
    }

    #[test]
    fn une_cote_a_le_fond_de_son_relief() {
        // Une grève qui descend vers l'ouest, la mer dans sa moitié ouest.
        let alt = (0..COTE * COTE).map(|k| (k % COTE) as f32 / 25.0 - 4.0).collect();
        let (sol, mut occupation) = (Sol { alt, couleurs: Vec::new() }, vec![0; 500 * 500]);
        for ligne in occupation.chunks_mut(500) {
            ligne[..250].fill(beta1_common::tile::codes::OCC_SEA);
        }
        let etendue = Etendue::new(Some(&occupation), &[]);
        for niveau in 0..4 {
            let s = relief::saut(niveau);
            let m = mailler(&sol, &etendue, s);
            let large = aire(&m) / 1000.0;
            assert!((512.0..=560.0).contains(&large), "{niveau} : {large}");
            // Le fond de chaque point est celui du relief dessiné.
            assert!(m.positions.iter().all(|p| (p[2] - sol.altitude_au_pas([p[0], p[1]], s)).abs() < 1e-4));
        }
    }
}
