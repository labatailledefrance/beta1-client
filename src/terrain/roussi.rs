//! Traces des explosions nucléaires sur les tiles (G-05) : sol et routes roussis, murs noircis, arbres calcinés. Leur
//! calcul est dans [`crate::point_zero`] ; ici, quand le faire et où le poser.
//!
//! Une tile regarde les explosions qui ont eu lieu, une fois chacune ; son sol se peint en tâche de fond, les tiles
//! les plus proches du point visé d'abord.

use std::collections::BTreeMap;
use std::sync::Arc;

use beta1_common::geo::{Pos, TileId};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on};

use super::{Terrain, Tuile};
use crate::app::VueRes;
use crate::nucleaire::Nucleaire;
use crate::point_zero::{Eclair, Traces, niveaux};
use crate::rendu::{MatRoute, MatSol, image_trace};

/// Sols en préparation au plus : la file reste courte, et la tile la plus proche passe devant.
const EN_VOL: usize = 4;

/// Rubans de routes et têtes de tunnel d'une tile, dans son repère : ils portent sa trace. Un pont, posé une fois
/// pour toutes les tiles qu'il couvre, n'en porte pas.
#[derive(Component)]
pub(super) struct Ruban(pub TileId);

/// Une trace prête pour la carte graphique : octets de tous les niveaux, et leur nombre.
type Trace = (Vec<u8>, u32);

/// Traces de l'éclair sur une tile.
#[derive(Default)]
pub(super) struct Roussi {
    /// Explosions déjà regardées.
    vues: usize,
    traces: Option<Arc<Traces>>,
    /// Le sol est à peindre.
    a_peindre: bool,
    tache: Option<Task<Trace>>,
    /// Matériau des routes de la tile, une fois son sol peint.
    pub routes: Option<Handle<MatRoute>>,
}

impl Roussi {
    /// Regarde les explosions que la tile `id` n'a pas encore vues ; rend ses nouvelles traces, s'il y en a.
    fn regarder(&mut self, id: TileId, eclairs: &[Eclair]) -> Option<Arc<Traces>> {
        if eclairs.len() <= self.vues {
            return None;
        }
        self.vues = eclairs.len();
        let traces = Traces::new(id, eclairs).map(Arc::new);
        if traces.is_none() || traces == self.traces {
            return None;
        }
        // Le sol en préparation ne porterait pas la dernière explosion.
        (self.tache, self.a_peindre) = (None, true);
        self.traces.clone_from(&traces);
        traces
    }
}

/// Marque les tiles des explosions qui ont eu lieu, et pose les sols peints.
pub(super) fn roussir(
    vue: Res<VueRes>,
    nucleaire: Res<Nucleaire>,
    mut terrain: ResMut<Terrain>,
    mut images: ResMut<Assets<Image>>,
    mut mats_sol: ResMut<Assets<MatSol>>,
    mut mats_routes: ResMut<Assets<MatRoute>>,
    mut rubans: Query<(&Ruban, &mut MeshMaterial3d<MatRoute>)>,
) {
    let Some(v) = &vue.0 else { return };
    let passees = nucleaire.detonations.iter().filter(|d| d.debut <= nucleaire.horloge);
    let eclairs: Vec<Eclair> = passees.map(|d| Eclair::new(d.lois, d.pied)).collect();
    if eclairs.is_empty() {
        return;
    }
    let Terrain { tiles, mat_routes, .. } = &mut *terrain;
    let mut a_peindre: Vec<(f32, TileId)> = Vec::new();
    let mut en_vol = 0;
    let mut peintes: BTreeMap<TileId, Handle<MatRoute>> = BTreeMap::new();
    for (id, tuile) in tiles.iter_mut() {
        let Tuile::Prete { mat_sol: Some((sol, _)), roussi, foret, pose, occupation: Some(_), .. } = tuile else {
            continue;
        };
        if let Some(traces) = roussi.regarder(*id, &eclairs) {
            if let Some(f) = foret {
                f.calciner(|p| traces.calcine(p));
            }
            pose.roussir(traces);
        }
        if let Some(tache) = roussi.tache.take_if(|t| t.is_finished()) {
            let image = images.add(image_trace(block_on(tache)));
            if let Some(mut m) = mats_sol.get_mut(sol.id()) {
                m.extension.tracer(image.clone());
            }
            if let Some(mut m) = mat_routes.as_ref().and_then(|h| mats_routes.get(h)).cloned() {
                m.extension.tracer(image);
                let h = mats_routes.add(m);
                peintes.insert(*id, h.clone());
                roussi.routes = Some(h);
            }
        }
        en_vol += usize::from(roussi.tache.is_some());
        if roussi.a_peindre {
            a_peindre.push((v.centre.distance(Pos { tile: *id, local: [0.0, 0.0] }), *id));
        }
    }
    for (r, mut m) in &mut rubans {
        if let Some(h) = peintes.get(&r.0) {
            m.0 = h.clone();
        }
    }
    a_peindre.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (_, id) in a_peindre.into_iter().take(EN_VOL.saturating_sub(en_vol)) {
        let Some(Tuile::Prete { sol, bati, occupation: Some(o), roussi, .. }) = tiles.get_mut(&id) else { continue };
        let Some(traces) = roussi.traces.clone() else { continue };
        let (sol, bati, o) = (sol.clone(), bati.clone(), o.clone());
        let tache = async move { niveaux(traces.au_sol(&sol, bati.as_deref(), &o)) };
        roussi.a_peindre = false;
        roussi.tache = Some(AsyncComputeTaskPool::get().spawn(tache));
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::nucleaire::Explosion;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::tasks::TaskPool;

    use super::super::decodage::tests::decodee;
    use super::super::essais::{centre, tile_en};
    use super::*;
    use crate::nucleaire::Detonation;
    use crate::rendu::{SolExt, mat_route};
    use crate::vue::Vue;

    /// Une tile posée, ses routes, et une explosion à un kilomètre dans dix secondes.
    fn monde(id: TileId) -> World {
        let mut w = World::new();
        w.init_resource::<Assets<Image>>();
        w.init_resource::<Assets<MatSol>>();
        w.init_resource::<Assets<MatRoute>>();
        let extension = SolExt::new(Handle::default(), None);
        let sol = w.resource_mut::<Assets<MatSol>>().add(MatSol { base: StandardMaterial::default(), extension });
        let routes = w.resource_mut::<Assets<MatRoute>>().add(mat_route(&Default::default()));
        let mut t = Terrain { mat_routes: Some(routes.clone()), ..Terrain::default() };
        let mut tuile = Tuile::prete(decodee(id), 0);
        if let Tuile::Prete { mat_sol, .. } = &mut tuile {
            *mat_sol = Some((sol, Handle::default()));
        }
        t.tiles.insert(id, tuile);
        w.insert_resource(t);
        w.insert_resource(VueRes(Some(Vue::new(centre(id)))));
        let mut n = Nucleaire::default();
        let pied = centre(tile_en(id.ix + 1));
        n.detonations.push(Detonation::new(Explosion::new(300.0, 1500.0), pied, 10.0));
        w.insert_resource(n);
        w.spawn((Ruban(id), MeshMaterial3d(routes)));
        w
    }

    /// Le sol porte une trace ; les routes de la tile ont leur matériau.
    fn peinte(w: &mut World, id: TileId) -> (bool, bool) {
        let t = w.resource::<Terrain>();
        let Some(Tuile::Prete { mat_sol: Some((sol, _)), roussi, .. }) = t.tiles.get(&id) else { panic!() };
        let (sol, a_elle) = (sol.id(), roussi.routes.clone());
        let trace = w.resource::<Assets<MatSol>>().get(sol).unwrap().extension.trace.is_some();
        let ruban = w.query::<(&Ruban, &MeshMaterial3d<MatRoute>)>().single(w).unwrap().1.0.clone();
        (trace, a_elle == Some(ruban))
    }

    #[test]
    fn une_tile_est_peinte_apres_l_eclair_et_une_seule_fois() {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let id = tile_en(146);
        let mut w = monde(id);
        w.run_system_once(roussir).unwrap();
        assert_eq!(peinte(&mut w, id), (false, false), "l'explosion n'a pas eu lieu");
        w.resource_mut::<Nucleaire>().horloge = 11.0;
        for _ in 0..500 {
            w.run_system_once(roussir).unwrap();
            if peinte(&mut w, id).0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(peinte(&mut w, id), (true, true));
        let images = w.resource::<Assets<Image>>().len();
        w.run_system_once(roussir).unwrap();
        assert_eq!(w.resource::<Assets<Image>>().len(), images, "rien à refaire");
    }
}
