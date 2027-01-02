//! Hautes herbes (E-01) posées autour de la caméra : des carrés de 20 m, maillés en tâche de fond ([`crate::herbes`]), pris
//! et rendus à mesure qu'elle bouge. Rien n'y pousse sous une route, une construction ou un tablier, dans un cratère, ni sur
//! une case brûlée.

use std::collections::BTreeMap;

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::FeuTile;
use beta1_common::tile::sections::Bitmap;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on};

use super::maillage::{mesh, placer};
use super::{Terrain, Tuile, distance};
use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::herbes::{self, CARRE, CARRES, CASES, NUE, Niveau};
use crate::options::Graphismes;
use crate::options::effets::Effet;
use crate::relief::Maillage;
use crate::rendu::{HerbeExt, MatHerbe};
use crate::state::StateRes;
use crate::vue::Vue;

/// Distance (m) de l'œil où la dernière touffe disparaît.
const PORTEE: f32 = 150.0;
/// Un carré est pris en deçà de la première distance de l'œil à son centre, rendu au-delà de la seconde (m).
const PRIS: (f32, f32) = (PORTEE + 15.0, PORTEE + 35.0);
/// Détail de près sous la première distance, gardé jusqu'à la seconde (m).
const DETAIL: (f32, f32) = (45.0, 55.0);
/// Carrés maillés en même temps, au plus.
const TACHES: usize = 6;
/// Écart de vent (m/s) qui ne se voit pas.
const ECART_VENT: f32 = 0.05;
/// Demi-diagonale d'une tile (m).
const COIN: f32 = 708.0;

/// Place d'un carré : sa tile, son rang (ligne du sud d'abord).
type Place = (TileId, u16);

/// Ce dont dépend un carré : relief, cratères et constructions, cases brûlées.
type Etat = (usize, Option<(u64, u64, u64)>, u32);

/// Un carré affiché, et son maillage.
type Affiche = (Entity, Handle<Mesh>);

/// Un carré pris.
#[derive(Default)]
struct Carre {
    /// Son maillage en calcul.
    calcul: Option<(Niveau, Etat, Task<Maillage>)>,
    /// Ce qu'il montre ; sans entité, rien n'y pousse.
    pose: Option<(Niveau, Etat, Option<Affiche>)>,
}

/// Les carrés pris, et leur matériau.
#[derive(Resource, Default)]
pub(super) struct Herbage {
    materiau: Option<Handle<MatHerbe>>,
    carres: BTreeMap<Place, Carre>,
}

impl Herbage {
    /// Rend les carrés que `garder` ne garde pas.
    fn rendre(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, garder: impl Fn(&Place) -> bool) {
        self.carres.retain(|p, c| {
            let garde = garder(p);
            if !garde && let Some((_, _, Some((e, h)))) = c.pose.take() {
                commands.entity(e).despawn();
                meshes.remove(&h);
            }
            garde
        });
    }
}

/// Niveau voulu d'un carré à la distance `d` de l'œil, avec hystérésis.
fn niveau(d: f32, present: Option<Niveau>) -> Option<Niveau> {
    let sous = |(entree, sortie): (f32, f32), deja: bool| d < entree || (deja && d < sortie);
    if sous(DETAIL, present == Some(Niveau::Pres)) {
        Some(Niveau::Pres)
    } else {
        sous(PRIS, present.is_some()).then_some(Niveau::Loin)
    }
}

/// Centre (m, repère de la tile) du carré de rang `k`.
fn centre(k: u16) -> [f32; 2] {
    [usize::from(k) % CARRES, usize::from(k) / CARRES].map(|v| (v as f32 + 0.5) * CARRE - 500.0)
}

/// Rangs des carrés d'une tile dont le centre est à moins de `rayon` m du point `p` (m, repère de la tile).
fn autour(p: [f32; 2], rayon: f32) -> impl Iterator<Item = u16> {
    let bornes = p.map(|v| {
        let c = |x: f32| ((x + 500.0) / CARRE).floor().clamp(0.0, CARRES as f32) as usize;
        c(v - rayon)..(c(v + rayon) + 1).min(CARRES)
    });
    let [colonnes, lignes] = bornes;
    lignes.flat_map(move |j| colonnes.clone().map(move |i| (j * CARRES + i) as u16))
}

/// Carrés à montrer autour de l'œil, les plus proches d'abord : place, distance, niveau, état.
fn voulus(
    t: &Terrain,
    v: &Vue,
    oeil: Vec3,
    h: &Herbage,
    brulees: impl Fn(TileId) -> u32,
) -> Vec<(Place, f32, Niveau, Etat)> {
    let mut l = Vec::new();
    for (id, tuile) in &t.tiles {
        let Tuile::Prete { sol, niveau: Some(_), creuse, .. } = tuile else { continue };
        let c = v.monde(Pos { tile: *id, local: [0.0; 2] });
        let p = [oeil.x - c[0], oeil.y - c[1]];
        if p[0].hypot(p[1]) > PRIS.1 + COIN {
            continue;
        }
        let etat = (std::sync::Arc::as_ptr(sol) as usize, creuse.version(), brulees(*id));
        for k in autour(p, PRIS.1) {
            let m = centre(k);
            let d = Vec3::new(p[0] - m[0], p[1] - m[1], oeil.z - sol.altitude(m)).length();
            let present = h.carres.get(&(*id, k)).and_then(|c| c.pose.as_ref().map(|p| p.0));
            if let Some(n) = niveau(d, present) {
                l.push(((*id, k), d, n, etat));
            }
        }
    }
    l.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    l
}

/// Cases où pousse l'herbe, selon les classes d'une tile ; aucune en mer ou en ville.
pub(super) fn herbeuses(classes: &[u8]) -> Option<Box<Bitmap>> {
    let mut words = vec![0u64; classes.len().div_ceil(64)];
    for (k, _) in classes.iter().enumerate().filter(|(_, c)| herbes::pousse_sur(**c)) {
        words[k >> 6] |= 1 << (k & 63);
    }
    words.iter().any(|w| *w != 0).then(|| Box::new(Bitmap { words }))
}

/// Classes des cases du carré `k` d'une tile, [`NUE`] là où rien ne pousse.
fn cases(tuile: &Tuile, k: u16, feu: Option<&FeuTile>) -> [u8; CASES * CASES] {
    let mut l = [NUE; CASES * CASES];
    let Tuile::Prete { herbeuses, occupation, voies, creuse, .. } = tuile else { return l };
    let (Some(herbeuses), Some(occupation)) = (herbeuses, occupation) else { return l };
    let [i0, j0] = [usize::from(k) % CARRES, usize::from(k) / CARRES].map(|v| v * CASES);
    for (n, case) in l.iter_mut().enumerate() {
        let (i, j) = (i0 + n % CASES, j0 + n / CASES);
        let c = j * crate::sol::COTE + i;
        let libre = herbeuses.get(i, j)
            && !voies.get(i, j)
            && !creuse.nue(c as u32, crate::sol::centre(i, j))
            && !feu.is_some_and(|f| f.brulees.contient(c as u32));
        if libre && let Some(&o) = occupation.get(c) {
            *case = crate::sol::de_occupation(o);
        }
    }
    l
}

/// Prend, maille, pose et rend les carrés d'herbe autour de la caméra.
#[allow(clippy::too_many_arguments)]
pub(super) fn semer(
    mut commands: Commands,
    (vue, globe, etat, g): (Res<VueRes>, Res<GlobeRes>, Res<StateRes>, Res<Graphismes>),
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    terrain: Res<Terrain>,
    mut herbage: ResMut<Herbage>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatHerbe>>,
    mut poses: Query<&mut Transform, Without<CameraPrincipale>>,
) {
    let h = &mut *herbage;
    let (Some(v), Ok(camera)) = (&vue.0, cameras.single()) else { return };
    let visible = g.effets.a(Effet::Herbes) && !globe.actif() && distance(v, &fenetres) <= crate::relief::VISIBLE;
    if !visible {
        h.rendre(&mut commands, &mut meshes, |_| false);
        return;
    }
    let feux = &etat.0.feux;
    let voulus = voulus(&terrain, v, camera.translation, h, |id| feux.get(&id).map_or(0, |f| f.brulees.len()));
    let gardes: std::collections::BTreeSet<Place> = voulus.iter().map(|x| x.0).collect();
    h.rendre(&mut commands, &mut meshes, |p| gardes.contains(p));
    let materiau = h.materiau.get_or_insert_with(|| mats.add(materiau())).clone();
    let mut en_vol = h.carres.values().filter(|c| c.calcul.is_some()).count();
    for ((id, k), _, n, etat) in voulus {
        let c = h.carres.entry((id, k)).or_default();
        let place = v.monde(Pos { tile: id, local: [0.0; 2] });
        if let Some((niveau, etat, tache)) = c.calcul.take_if(|(.., t)| t.is_finished()) {
            en_vol -= 1;
            if let Some((_, _, Some((e, m)))) = c.pose.take() {
                commands.entity(e).despawn();
                meshes.remove(&m);
            }
            let maillage = block_on(tache);
            let entite = (!maillage.indices.is_empty()).then(|| {
                let m = meshes.add(mesh(maillage));
                let ou = Transform::from_xyz(place[0], place[1], 0.0);
                let e = commands.spawn((Mesh3d(m.clone()), MeshMaterial3d(materiau.clone()), ou, NotShadowCaster)).id();
                (e, m)
            });
            c.pose = Some((niveau, etat, entite));
        } else if let Some((_, _, Some((e, _)))) = &c.pose
            && let Ok(mut tr) = poses.get_mut(*e)
        {
            placer(&mut tr, place);
        }
        let fait = c.pose.as_ref().is_some_and(|p| (p.0, p.1) == (n, etat));
        if fait || c.calcul.is_some() || en_vol >= TACHES {
            continue;
        }
        let Some(tuile @ Tuile::Prete { sol, .. }) = terrain.tiles.get(&id) else { continue };
        let (classes, sol) = (cases(tuile, k, feux.get(&id)), sol.clone());
        let carre = [usize::from(k) % CARRES, usize::from(k) / CARRES];
        let calcul = async move { herbes::mailler(id, carre, &classes, &sol, n) };
        c.calcul = Some((n, etat, AsyncComputeTaskPool::get().spawn(calcul)));
        en_vol += 1;
    }
}

/// Matériau des herbes : mat, vu des deux faces.
fn materiau() -> MatHerbe {
    MatHerbe {
        base: StandardMaterial { perceptual_roughness: 0.85, reflectance: 0.25, cull_mode: None, ..default() },
        extension: HerbeExt { vent: Vec4::ZERO.with_w(PORTEE), effets: crate::effets::tampon() },
    }
}

/// Le vent des arbres, donné aux herbes.
pub(super) fn souffler(
    herbage: Res<Herbage>,
    vent: Res<super::boisement::VentDuRendu>,
    mut mats: ResMut<Assets<MatHerbe>>,
) {
    let Some(h) = &herbage.materiau else { return };
    let voulu = vent.0.with_w(PORTEE);
    if let Some(mut m) = mats.get_mut(h)
        && m.extension.vent.distance(voulu) > ECART_VENT
    {
        m.extension.vent = voulu;
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::tasks::TaskPool;

    use super::super::decodage::tests::decodee;
    use super::super::essais::{centre as milieu, tile_en};
    use super::*;

    #[test]
    fn niveaux_avec_hysteresis() {
        assert_eq!(niveau(30.0, None), Some(Niveau::Pres));
        assert_eq!((niveau(50.0, None), niveau(50.0, Some(Niveau::Pres))), (Some(Niveau::Loin), Some(Niveau::Pres)));
        assert_eq!((niveau(170.0, None), niveau(170.0, Some(Niveau::Loin))), (None, Some(Niveau::Loin)));
        assert_eq!(niveau(200.0, Some(Niveau::Loin)), None);
    }

    #[test]
    fn carres_autour_d_un_point() {
        let l: Vec<u16> = autour([-500.0, -500.0], 30.0).collect();
        assert_eq!(l, [0, 1, 50, 51]);
        assert_eq!(centre(51), [-470.0, -470.0]);
        assert_eq!(autour([900.0, 0.0], 100.0).count(), 0);
        assert!(autour([0.0, 0.0], 100.0).any(|k| centre(k) == [10.0, 10.0]));
    }

    /// Une tile, l'œil à `z` m au-dessus de son centre.
    fn monde(z: f32) -> World {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let id = tile_en(146);
        let mut w = World::new();
        w.init_resource::<Assets<Mesh>>();
        w.init_resource::<Assets<MatHerbe>>();
        w.init_resource::<GlobeRes>();
        w.init_resource::<StateRes>();
        w.init_resource::<Graphismes>();
        w.init_resource::<Herbage>();
        let mut t = Terrain::default();
        let mut tuile = Tuile::prete(decodee(id), 0);
        if let Tuile::Prete { niveau, .. } = &mut tuile {
            *niveau = Some(0);
        }
        t.tiles.insert(id, tuile);
        w.insert_resource(t);
        w.insert_resource(VueRes(Some(Vue::new(milieu(id)))));
        w.spawn((CameraPrincipale, Transform::from_xyz(0.0, 0.0, z)));
        w
    }

    fn poses(w: &mut World) -> usize {
        w.query::<&MeshMaterial3d<MatHerbe>>().iter(w).count()
    }

    #[test]
    fn pousse_de_pres_et_disparait_de_loin_ou_au_menu() {
        let mut w = monde(60.0);
        for _ in 0..2000 {
            w.run_system_once(semer).unwrap();
            let h = w.resource::<Herbage>();
            if !h.carres.is_empty() && h.carres.values().all(|c| c.calcul.is_none() && c.pose.is_some()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let n = poses(&mut w);
        assert!(n > 20, "{n}");
        assert_eq!(w.resource::<Assets<Mesh>>().len(), n);
        w.resource_mut::<Graphismes>().effets.mettre(Effet::Herbes, false);
        w.run_system_once(semer).unwrap();
        assert_eq!((poses(&mut w), w.resource::<Assets<Mesh>>().len()), (0, 0), "éteintes au menu");
        let mut w = monde(400.0);
        w.run_system_once(semer).unwrap();
        assert!(w.resource::<Herbage>().carres.is_empty(), "de haut, elles ne se verraient pas");
    }
}
