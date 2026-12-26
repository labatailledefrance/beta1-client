//! Routes posées sur le relief (C-09) : rubans et têtes de tunnel en enfants du relief de leur
//! tile ; chaque pont **une fois**, par la première tile prête qui le porte, même s'il en couvre
//! plusieurs (ni trou ni pile en double aux bords des tiles).
//!
//! Analogie : un pont est un bail partagé entre les tiles qui le voient ; une seule le tient, et
//! quand elle part (oubliée, relief rendu au loin), la suivante le reprend.
//!
//! Un pont détruit perd une travée au milieu de son tablier ([`super::crateres`], B-05).

use beta1_common::geo::TileId;
use bevy::prelude::*;

use super::maillage::mesh;
use super::roussi::Ruban;
use super::{Terrain, Tuile};
use crate::relief::Maillage;
use crate::rendu::MatRoute;
use crate::routes::Routes;

/// Maillages des routes d'une tile, gardés pour reposer ses enfants si son relief revient.
#[derive(Debug, Default)]
pub(super) struct RoutesMaillees {
    /// Rubans et surfaces des carrefours : sans ombre portée.
    rubans: Option<Handle<Mesh>>,
    /// Têtes de tunnel : avec ombre.
    ouvrages: Option<Handle<Mesh>>,
    /// Ponts que la tile porte, par identifiant, et la travée qu'ils perdent en tombant.
    ponts: Vec<(u64, Handle<Mesh>, Travee)>,
}

/// Travée que perd un pont détruit : milieu de son tablier (local à la tile) et demi-longueur (m).
type Travee = ([f32; 3], f32);

/// Part de la longueur d'un pont que perd sa destruction, de part et d'autre de son milieu, et bornes
/// (m) : un pont d'autoroute perd une travée, pas tout son tablier.
const PART_TOMBEE: f32 = 0.3;
const TRAVEE_TOMBEE: [f32; 2] = [4.0, 40.0];

/// Travée que perd le pont `m` : le sommet le plus haut près de son centre en donne le milieu.
fn travee(m: &Maillage) -> Travee {
    let bornes = |k: usize| m.positions.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[k]), b.max(p[k])));
    let ((x0, x1), (y0, y1)) = (bornes(0), bornes(1));
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let ecart = |p: &[f32; 3]| (p[0] - cx).hypot(p[1] - cy);
    let rayon = ((x1 - x0).hypot(y1 - y0) * PART_TOMBEE).clamp(TRAVEE_TOMBEE[0], TRAVEE_TOMBEE[1]);
    let proche = m.positions.iter().map(ecart).fold(f32::MAX, f32::min) + rayon / 2.0;
    let z = m.positions.iter().filter(|p| ecart(p) <= proche).map(|p| p[2]).fold(f32::MIN, f32::max);
    ([cx, cy, z], rayon)
}

impl RoutesMaillees {
    /// Maillages Bevy des routes décodées.
    pub(super) fn new(r: Routes, meshes: &mut Assets<Mesh>) -> RoutesMaillees {
        let mut ajouter = |m: Maillage| (!m.indices.is_empty()).then(|| meshes.add(mesh(m)));
        RoutesMaillees {
            rubans: ajouter(r.rubans),
            ouvrages: ajouter(r.ouvrages),
            ponts: r
                .ponts
                .into_iter()
                .filter_map(|(id, m)| {
                    let travee = travee(&m);
                    Some((id, ajouter(m)?, travee))
                })
                .collect(),
        }
    }

    /// Travée que perd le pont `id` en tombant.
    pub(super) fn travee(&self, id: u64) -> Option<Travee> {
        self.ponts.iter().find(|p| p.0 == id).map(|p| p.2)
    }

    /// Rend les maillages (tile oubliée).
    pub(super) fn rendre(self, meshes: &mut Assets<Mesh>) {
        for h in self.rubans.into_iter().chain(self.ouvrages).chain(self.ponts.into_iter().map(|p| p.1)) {
            meshes.remove(&h);
        }
    }

    /// Pose les rubans et les ouvrages de la tile `id` en enfants de son relief `parent`.
    pub(super) fn poser(&self, commands: &mut Commands, (id, parent): (TileId, Entity), materiau: &Handle<MatRoute>) {
        commands.entity(parent).with_children(|e| {
            if let Some(h) = &self.rubans {
                e.spawn((
                    Mesh3d(h.clone()),
                    MeshMaterial3d(materiau.clone()),
                    Transform::IDENTITY,
                    bevy::light::NotShadowCaster,
                    Ruban(id),
                ));
            }
            if let Some(h) = &self.ouvrages {
                e.spawn((Mesh3d(h.clone()), MeshMaterial3d(materiau.clone()), Transform::IDENTITY, Ruban(id)));
            }
        });
    }
}

/// Ponts : chacun posé une fois, en enfant du relief d'une tile qui le porte. Une tile partie
/// (son relief rendu, ses enfants avec lui) libère les siens, que la suivante reprend.
pub(super) fn poser_ponts(commands: &mut Commands, t: &mut Terrain) {
    let Some(materiau) = t.mat_routes.clone() else { return };
    let tiles = &t.tiles;
    let tient = |id: &TileId, parent: Entity| matches!(tiles.get(id), Some(Tuile::Prete { entite: Some(e), .. }) if *e == parent);
    t.ponts_poses.retain(|_, (id, parent, _)| tient(id, *parent));
    for (id, tuile) in &t.tiles {
        let Tuile::Prete { entite: Some(parent), routes_maillees: Some(r), .. } = tuile else { continue };
        for (pont, h, _) in &r.ponts {
            if t.ponts_poses.contains_key(pont) {
                continue;
            }
            let e = commands
                .spawn((Mesh3d(h.clone()), MeshMaterial3d(materiau.clone()), Transform::IDENTITY, ChildOf(*parent)))
                .id();
            t.ponts_poses.insert(*pont, (*id, *parent, e));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maillage() -> Maillage {
        Maillage {
            positions: vec![[0.0; 3]; 3],
            normales: vec![[0.0, 0.0, 1.0]; 3],
            couleurs: vec![[0.0; 4]; 3],
            uv: vec![[0.0; 2]; 3],
            uv_b: vec![[0.0; 2]; 3],
            indices: vec![0, 1, 2],
        }
    }

    #[test]
    fn un_pont_pose_une_fois_puis_repris() {
        let mut meshes = Assets::<Mesh>::default();
        let routes = || Routes {
            rubans: maillage(),
            ouvrages: Maillage::default(),
            ponts: vec![(7, maillage())],
            ..Routes::default()
        };
        let (a, b) = (TileId { ix: 146, iy: 6836 }, TileId { ix: 147, iy: 6836 });
        let mut w = World::new();
        let (pa, pb) = (w.spawn_empty().id(), w.spawn_empty().id());
        let mut t = Terrain { mat_routes: Some(Handle::default()), ..Terrain::default() };
        for (id, parent) in [(a, pa), (b, pb)] {
            let mut tuile = Tuile::prete(super::super::decodage::tests::decodee(id), 0);
            if let Tuile::Prete { entite, routes_maillees, .. } = &mut tuile {
                *entite = Some(parent);
                *routes_maillees = Some(RoutesMaillees::new(routes(), &mut meshes));
            }
            t.tiles.insert(id, tuile);
        }
        let mut file = bevy::ecs::world::CommandQueue::default();
        let mut commands = Commands::new(&mut file, &w);
        poser_ponts(&mut commands, &mut t);
        assert_eq!(t.ponts_poses.len(), 1);
        assert_eq!(t.ponts_poses[&7].0, a, "la première tile le tient");
        // La première tile part : la seconde le reprend.
        t.tiles.remove(&a);
        poser_ponts(&mut commands, &mut t);
        assert_eq!(t.ponts_poses[&7].0, b);
        file.apply(&mut w);
    }
}
