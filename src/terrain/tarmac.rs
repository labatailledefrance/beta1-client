//! Surfaces revêtues des aérodromes posées sur le relief (B-07, [`crate::tarmac`]), en enfants du relief des tiles qu'elles
//! touchent. Une emprise est rangée dans une seule tile et en couvre parfois plusieurs : chacune en maille sa part, refaite
//! quand arrive une emprise voisine ou que son relief change de niveau de détail.

use std::collections::BTreeMap;
use std::sync::Arc;

use beta1_common::geo::{Pos, TileId};
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on};

use super::maillage::mesh;
use super::roussi::Ruban;
use super::{Terrain, Tuile};
use crate::relief::{Maillage, Sol};
use crate::rendu::MatRoute;
use crate::tarmac::Revetement;

/// Emprises revêtues des tiles prêtes, par tile qui les range.
#[derive(Default)]
pub(super) struct Emprises {
    de: BTreeMap<TileId, Arc<[Revetement]>>,
    /// Combien de fois il en est arrivé.
    version: u64,
}

impl Emprises {
    /// Celles d'une tile qui vient d'être décodée.
    pub(super) fn ranger(&mut self, id: TileId, liste: Vec<Revetement>) {
        if !liste.is_empty() {
            self.de.insert(id, liste.into());
            self.version += 1;
        }
    }

    pub(super) fn oublier(&mut self, id: TileId) {
        self.de.remove(&id);
    }

    /// Celles qui débordent dans la tile `id`, et le centre de la tile qui les range, vu du sien.
    fn sur(&self, id: TileId) -> Vec<(Arc<[Revetement]>, [f32; 2])> {
        let centre = |tile: TileId| Pos { tile, local: [0.0, 0.0] };
        let proches = self.de.iter().filter(|(de, _)| de.zone() == id.zone());
        proches
            .map(|(de, liste)| (liste, centre(id).vector_to(centre(*de))))
            .filter(|(liste, ici)| liste.iter().any(|r| r.touche(*ici)))
            .map(|(liste, ici)| (liste.clone(), ici))
            .collect()
    }
}

/// Ce dont dépend la part d'une tile : son relief, son niveau de détail, les emprises connues.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cle {
    relief: Entity,
    niveau: u8,
    version: u64,
}

/// La part d'une tile.
#[derive(Default)]
pub(super) struct Part {
    faite: Option<Cle>,
    en_cours: Option<(Cle, Task<Maillage>)>,
    /// Son maillage, l'entité qui le montre et le relief dont elle est l'enfant.
    montree: Option<(Handle<Mesh>, Entity, Entity)>,
}

impl Part {
    /// La retire ; son entité part avec son relief, s'il est parti.
    pub(super) fn rendre(&mut self, commands: &mut Commands, relief: Option<Entity>, meshes: &mut Assets<Mesh>) {
        if let Some((h, e, parent)) = self.montree.take() {
            meshes.remove(&h);
            if relief == Some(parent) {
                commands.entity(e).despawn();
            }
        }
    }

    /// Montre `m` sur le relief `parent` de la tile `id`.
    fn montrer(
        &mut self,
        commands: &mut Commands,
        (id, parent): (TileId, Entity),
        m: Maillage,
        materiau: &Handle<MatRoute>,
        meshes: &mut Assets<Mesh>,
    ) {
        self.rendre(commands, Some(parent), meshes);
        if m.indices.is_empty() {
            return;
        }
        let h = meshes.add(mesh(m));
        let vue =
            (Mesh3d(h.clone()), MeshMaterial3d(materiau.clone()), Transform::IDENTITY, NotShadowCaster, Ruban(id));
        let e = commands.spawn((vue, ChildOf(parent))).id();
        self.montree = Some((h, e, parent));
    }
}

/// La part de chaque tile dont le relief se voit, maillée en tâche de fond.
pub(super) fn poser(mut commands: Commands, mut terrain: ResMut<Terrain>, mut meshes: ResMut<Assets<Mesh>>) {
    let Terrain { tiles, emprises, mat_routes: Some(mat_routes), .. } = &mut *terrain else { return };
    if emprises.version == 0 {
        return;
    }
    for (id, tuile) in tiles {
        let Tuile::Prete { sol, entite: Some(relief), niveau: Some(niveau), tarmac, roussi, .. } = tuile else {
            continue;
        };
        let cle = Cle { relief: *relief, niveau: *niveau, version: emprises.version };
        if tarmac.faite == Some(cle) {
            continue;
        }
        match tarmac.en_cours.take() {
            Some((pour, tache)) if pour == cle => {
                if tache.is_finished() {
                    let materiau = roussi.routes.as_ref().unwrap_or(&*mat_routes);
                    tarmac.montrer(&mut commands, (*id, *relief), block_on(tache), materiau, &mut meshes);
                    tarmac.faite = Some(cle);
                } else {
                    tarmac.en_cours = Some((pour, tache));
                }
            }
            _ => {
                let proches = emprises.sur(*id);
                if proches.is_empty() {
                    tarmac.rendre(&mut commands, Some(*relief), &mut meshes);
                    tarmac.faite = Some(cle);
                } else {
                    let (sol, niveau) = (sol.clone(), *niveau);
                    let tache = async move { draper(&proches, &sol, niveau) };
                    tarmac.en_cours = Some((cle, AsyncComputeTaskPool::get().spawn(tache)));
                }
            }
        }
    }
}

fn draper(proches: &[(Arc<[Revetement]>, [f32; 2])], sol: &Sol, niveau: u8) -> Maillage {
    let mut m = Maillage::default();
    for (liste, ici) in proches {
        liste.iter().filter(|r| r.touche(*ici)).for_each(|r| r.draper(*ici, sol, niveau, &mut m));
    }
    m
}

#[cfg(test)]
mod tests {
    use beta1_common::affichage::Marquage;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::tasks::TaskPool;

    use super::super::decodage::tests::decodee;
    use super::super::essais::tile_en;
    use super::*;
    use crate::rendu::mat_route;
    use crate::tarmac::tests::emprise;

    #[test]
    fn une_piste_a_cheval_se_montre_dans_ses_deux_tiles() {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let mut w = World::new();
        w.init_resource::<Assets<Mesh>>();
        let mat_routes = Some(Assets::<MatRoute>::default().add(mat_route(&Marquage::default())));
        let mut t = Terrain { mat_routes, ..default() };
        for (id, au_sol) in [(146, true), (147, true), (149, true), (150, false)].map(|(x, a)| (tile_en(x), a)) {
            let mut tuile = Tuile::prete(decodee(id), 0);
            if let Tuile::Prete { entite, niveau, .. } = &mut tuile
                && au_sol
            {
                (*entite, *niveau) = (Some(w.spawn_empty().id()), Some(0));
            }
            t.tiles.insert(id, tuile);
        }
        w.insert_resource(t);
        let montrees = |w: &mut World| {
            // Une image lance le maillage, une autre le montre dès qu'il est prêt.
            for _ in 0..200 {
                w.run_system_once(poser).unwrap();
                let finie = |x: &Tuile| !matches!(x, Tuile::Prete { tarmac, .. } if tarmac.en_cours.is_some());
                if w.resource::<Terrain>().tiles.values().all(finie) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let mut v: Vec<i32> = w.query::<&Ruban>().iter(w).map(|r| r.0.ix).collect();
            v.sort_unstable();
            v
        };
        assert_eq!(montrees(&mut w), [0; 0], "aucune emprise connue");
        // De 300 m à l'ouest du bord des tiles 146 et 147 à 300 m à l'est, rangée dans la première.
        let piste = |y: f32| emprise([[200.0, y], [800.0, y], [800.0, y + 30.0], [200.0, y + 30.0]]);
        w.resource_mut::<Terrain>().emprises.ranger(tile_en(146), vec![piste(0.0)]);
        assert_eq!(montrees(&mut w), [146, 147]);
        assert_eq!(w.resource::<Assets<Mesh>>().len(), 2);
        // Une autre arrive : la part de chacune est refaite, pas doublée.
        w.resource_mut::<Terrain>().emprises.ranger(tile_en(147), vec![piste(100.0)]);
        assert_eq!(montrees(&mut w), [146, 147]);
        assert_eq!(w.resource::<Assets<Mesh>>().len(), 2);
    }
}
