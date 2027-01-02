//! Relief de 1 m des tiles proches de la caméra (B-01) : leurs octets, déjà en cache, sont relus quand elle approche,
//! leurs pentes calculées en tâche de fond ([`crate::relief_fin`]) et données au matériau du sol, qui les rend au loin.

use beta1_common::geo::{Pos, TileId};
use beta1_common::tile;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on};

use super::reception::{EN_VOL_MAX, Recu, Req};
use super::{Index, Terrain, Tuile, distance};
use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::donnees::DonneesRes;
use crate::relief;
use crate::relief_fin::{self, Pentes};
use crate::rendu::{FIN, MatSol, image_pentes};
use crate::reseau::{Echec, Requetes, en_pause, permises};
use crate::vue::Vue;

/// Du centre d'une tile à son coin (m).
const COIN: f32 = 708.0;
/// Distance (m) de l'œil au centre d'une tile en deçà de laquelle son relief de 1 m peut se voir.
const PRES: f32 = FIN[1] + COIN;
/// Distance (m) au-delà de laquelle il est rendu.
const LOIN: f32 = PRES + 400.0;

/// Relief de 1 m d'une tile.
#[derive(Default)]
pub(super) enum Fin {
    /// À lire quand la caméra approche.
    #[default]
    ALire,
    /// Octets demandés.
    Demande,
    /// Pentes en calcul.
    Calcul(Task<Option<Pentes>>),
    /// Donné au sol.
    Pose(Handle<Image>),
    /// Il n'ajoute rien au sol dessiné, ou il manque.
    Rien,
}

impl Fin {
    /// Rend l'image d'une tile qui s'en va.
    pub fn rendre(self, images: &mut Assets<Image>) {
        if let Fin::Pose(h) = self {
            images.remove(&h);
        }
    }
}

/// Distance (m) de l'œil au centre de la tile `id`.
fn eloignement(v: &Vue, oeil: Vec3, id: TileId, sol: &relief::Sol) -> f32 {
    let c = v.monde(Pos { tile: id, local: [0.0; 2] });
    oeil.distance(Vec3::new(c[0], c[1], sol.altitude([0.0; 2])))
}

/// Où lire la tile `id`, posée : chemin de son paquet, décalage, taille.
fn place(t: &Terrain, id: TileId) -> Option<(String, u64, u64)> {
    let Some(Tuile::Prete { departement, .. }) = t.tiles.get(&id) else { return None };
    let (ix, iy) = (id.zone_ix(), id.iy);
    let bloc = tile::pack_of(ix, iy);
    let Some(Index::Pret(m)) = t.index.get(&(*departement as u16, bloc.0, bloc.1)) else { return None };
    let &(o, l) = m.get(&(ix, iy))?;
    let (d, _) = t.paquets.as_ref()?.departements().get(*departement)?;
    Some((relief::chemin_paquet(d, bloc), o, l))
}

/// Tiles dont le relief de 1 m peut se voir et reste à lire, les plus proches de l'œil d'abord.
fn a_lire(t: &Terrain, v: &Vue, oeil: Vec3) -> Vec<TileId> {
    let mut proches: Vec<(f32, TileId)> = Vec::new();
    for (id, tuile) in &t.tiles {
        if let Tuile::Prete { sol, fin: Fin::ALire, mat_sol: Some(_), .. } = tuile {
            let d = eloignement(v, oeil, *id, sol);
            if d < PRES {
                proches.push((d, *id));
            }
        }
    }
    proches.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    proches.into_iter().map(|e| e.1).collect()
}

/// Redemande les octets des tiles proches : presque toujours, le cache les a.
#[allow(clippy::too_many_arguments)]
pub(super) fn demander(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    donnees: Res<DonneesRes>,
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    requetes: NonSend<Requetes<Req>>,
    mut terrain: ResMut<Terrain>,
) {
    let (Some(v), Some(p), Ok(camera)) = (&vue.0, &donnees.0.publications, cameras.single()) else { return };
    if globe.actif() || distance(v, &fenetres) > relief::VISIBLE || en_pause() {
        return;
    }
    for id in a_lire(&terrain, v, camera.translation) {
        if terrain.en_vol >= permises(EN_VOL_MAX) {
            break;
        }
        let Some((chemin, o, l)) = place(&terrain, id) else { continue };
        if let Some(Tuile::Prete { fin, .. }) = terrain.tiles.get_mut(&id) {
            *fin = Fin::Demande;
            terrain.en_vol += 1;
            requetes.get_morceaux(Req::Fin(id), &p.url_tiles(&chemin), o, o + l, vec![(o, l)]);
        }
    }
}

/// Octets de la tile `id` reçus : ses pentes se calculent. Refusés par la limite de débit, ils se redemanderont.
pub(super) fn ranger(t: &mut Terrain, id: TileId, r: Recu) {
    t.en_vol = t.en_vol.saturating_sub(1);
    let place = place(t, id);
    let Some(Tuile::Prete { fin: fin @ Fin::Demande, .. }) = t.tiles.get_mut(&id) else { return };
    *fin = match (r, place) {
        (Err(Echec::Sature), _) => Fin::ALire,
        (Ok(rep), Some((_, o, l))) => {
            let calcul = async move { relief_fin::lire(rep.plage(o, o + l)?) };
            Fin::Calcul(AsyncComputeTaskPool::get().spawn(calcul))
        }
        _ => Fin::Rien,
    };
}

/// Donne au sol des tiles proches leurs pentes calculées, et reprend celles des tiles qui se sont éloignées.
pub(super) fn poser(
    vue: Res<VueRes>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut terrain: ResMut<Terrain>,
    mut images: ResMut<Assets<Image>>,
    mut mats_sol: ResMut<Assets<MatSol>>,
) {
    let (Some(v), Ok(camera)) = (&vue.0, cameras.single()) else { return };
    for (id, tuile) in &mut terrain.tiles {
        let Tuile::Prete { sol, fin, mat_sol: Some((mat, _)), .. } = tuile else { continue };
        let pret = match fin {
            Fin::Calcul(tache) => tache.is_finished(),
            Fin::Pose(_) => eloignement(v, camera.translation, *id, sol) > LOIN,
            _ => false,
        };
        if !pret {
            continue;
        }
        let pentes = match std::mem::take(fin) {
            Fin::Calcul(tache) => {
                let image = block_on(tache).map(|p| images.add(image_pentes(p)));
                *fin = image.clone().map_or(Fin::Rien, Fin::Pose);
                image
            }
            pose => {
                pose.rendre(&mut images);
                None
            }
        };
        if let Some(mut m) = mats_sol.get_mut(mat.id()) {
            m.extension.graver(pentes);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use beta1_common::paquets::Paquets;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::tasks::TaskPool;

    use super::super::decodage::tests::decodee;
    use super::super::essais::{centre, tile_a_fosse, tile_en, tile_encodee};
    use super::*;
    use crate::rendu::SolExt;
    use crate::reseau::Reponse;

    /// La tile `id` posée, connue de l'index de son paquet, où elle tient `taille` octets.
    fn monde(id: TileId, taille: usize) -> World {
        let mut w = World::new();
        w.init_resource::<Assets<Image>>();
        w.init_resource::<Assets<MatSol>>();
        let extension = SolExt::new(Handle::default());
        let sol = w.resource_mut::<Assets<MatSol>>().add(MatSol { base: StandardMaterial::default(), extension });
        let bloc = tile::pack_of(id.zone_ix(), id.iy);
        let paquets = Paquets::new(BTreeMap::from([("D029".to_owned(), vec![bloc])])).unwrap();
        let mut t = Terrain { paquets: Some(paquets), ..Terrain::default() };
        let places = BTreeMap::from([((id.zone_ix(), id.iy), (100, taille as u64))]);
        t.index.insert((0, bloc.0, bloc.1), Index::Pret(places));
        let mut tuile = Tuile::prete(decodee(id), 0);
        if let Tuile::Prete { mat_sol, .. } = &mut tuile {
            *mat_sol = Some((sol, Handle::default()));
        }
        t.tiles.insert(id, tuile);
        w.insert_resource(t);
        w.insert_resource(VueRes(Some(Vue::new(centre(id)))));
        w.spawn((CameraPrincipale, Transform::from_xyz(0.0, 0.0, 300.0)));
        w
    }

    fn fin(w: &mut World, id: TileId) -> Mut<'_, Fin> {
        let t = w.resource_mut::<Terrain>();
        t.map_unchanged(|t| match t.tiles.get_mut(&id) {
            Some(Tuile::Prete { fin, .. }) => fin,
            _ => panic!(),
        })
    }

    /// Le sol porte des pentes ; images gardées.
    fn grave(w: &World) -> (bool, usize) {
        let mats = w.resource::<Assets<MatSol>>();
        let (_, m) = mats.iter().next().unwrap();
        assert_eq!(m.extension.pentes.is_some(), m.extension.fin.x > 0.0);
        (m.extension.pentes.is_some(), w.resource::<Assets<Image>>().len())
    }

    /// Rend les octets demandés et attend la fin du calcul.
    fn recevoir(w: &mut World, id: TileId, octets: &[u8]) {
        *fin(w, id) = Fin::Demande;
        let mut lus = vec![0; 100];
        lus.extend(octets);
        ranger(&mut w.resource_mut::<Terrain>(), id, Ok(Reponse { debut: 0, octets: lus }));
        for _ in 0..1000 {
            w.run_system_once(poser).unwrap();
            if !matches!(*fin(w, id), Fin::Calcul(_)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("calcul sans fin");
    }

    #[test]
    fn grave_de_pres_et_rendu_au_loin() {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let id = tile_en(146);
        let octets = tile_a_fosse(id);
        let mut w = monde(id, octets.len());
        let (v, t) = (w.resource::<VueRes>().0.clone().unwrap(), w.resource::<Terrain>());
        assert_eq!(a_lire(t, &v, Vec3::new(0.0, 0.0, 300.0)), [id]);
        assert!(a_lire(t, &v, Vec3::new(0.0, 0.0, 3000.0)).is_empty(), "d'en haut, il ne se verrait pas");
        let (chemin, o, l) = place(t, id).unwrap();
        assert!(chemin.starts_with("departements/D029/paquets/bloc_") && (o, l) == (100, octets.len() as u64));

        recevoir(&mut w, id, &octets);
        assert_eq!(grave(&w), (true, 1));
        assert!(a_lire(w.resource::<Terrain>(), &v, Vec3::new(0.0, 0.0, 300.0)).is_empty(), "déjà posé");
        // Un peu plus loin, il reste ; bien plus loin, il est rendu, et se redemandera.
        let camera = w.query_filtered::<Entity, With<CameraPrincipale>>().single(&w).unwrap();
        for (z, attendu) in [(PRES + 100.0, (true, 1)), (LOIN + 100.0, (false, 0))] {
            w.entity_mut(camera).insert(Transform::from_xyz(0.0, 0.0, z));
            w.run_system_once(poser).unwrap();
            assert_eq!(grave(&w), attendu, "à {z} m");
        }
        assert!(matches!(*fin(&mut w, id), Fin::ALire));
    }

    #[test]
    fn sans_relief_de_1_m_rien_a_graver() {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let id = tile_en(146);
        let octets = tile_encodee(id);
        let mut w = monde(id, octets.len());
        recevoir(&mut w, id, &octets);
        assert!(matches!(*fin(&mut w, id), Fin::Rien) && grave(&w) == (false, 0));
        // Débit limité : à redemander. Fichier absent : on s'en passe.
        for (echec, relu) in [(Echec::Sature, true), (Echec::Autre("HTTP 404".into()), false)] {
            *fin(&mut w, id) = Fin::Demande;
            ranger(&mut w.resource_mut::<Terrain>(), id, Err(echec));
            assert_eq!(matches!(*fin(&mut w, id), Fin::ALire), relu);
        }
    }
}
