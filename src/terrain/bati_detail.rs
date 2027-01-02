//! Bâtiments proches, montrés en détail (B-02, E-01) : lesquels, d'après leur distance et un budget
//! de triangles ([`choisir`]), puis leurs maillages, faits en tâches de fond ([`Details`]).
//!
//! Un bâtiment en détail quitte le maillage fusionné de son morceau ([`super::bati`]). Les deux
//! changent dans la même image : le détail est posé caché, et paraît quand le morceau sans lui
//! arrive ; dans l'autre sens, il reste jusqu'au morceau qui le reprend.

use std::collections::BTreeMap;
use std::sync::Arc;

use beta1_common::affichage::Style;
use beta1_common::geo::{Pos, TileId};
use beta1_common::tile::relief::Nodes;
use beta1_common::tile::sections::Building;
use bevy::image::{CompressedImageFormatSupport, CompressedImageFormats};
use bevy::mesh::{AttributeQuantization, MeshAttributeCompressionFlags, MeshCompressionArgs};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on};

use super::bati::NIVEAU_BATI;
use super::maillage::mesh;
use super::{Terrain, Tuile, distance};
use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::batiments::{self, Bati, MORCEAUX, Vocation, detail};
use crate::chargement::{Etape, Signaler};
use crate::point_zero::Traces;
use crate::relief::{self, Maillage, Sol};
use crate::rendu::{Eclairable, MatDetail};

/// Matériaux du détail : pièces pleines, pièces ajourées.
pub(super) type Materiaux = [Handle<MatDetail>; 2];

/// Images entre deux choix des bâtiments à détailler.
const CADENCE: u32 = 12;
/// Détails en préparation au plus, toutes tiles comprises.
const EN_VOL: usize = 12;
/// Un bâtiment déjà en détail le reste jusqu'à cette part de sa portée…
const MAINTIEN: f32 = 1.15;
/// … et passe devant un autre à peine plus proche : sans quoi, à la limite du budget, deux
/// bâtiments se chasseraient l'un l'autre à chaque pas de la caméra.
const PRIORITE: f32 = 0.87;
/// Triangles supposés d'un bâtiment jamais détaillé.
const TRIANGLES: u32 = 6_000;

/// Pose les matières reçues, que l'écran de chargement attend ; sans elles, ou si la carte graphique ne lit pas les
/// textures BC, murs, sols et routes sont unis, et les bâtiments gardent leur aspect lointain.
pub(super) fn habiller(
    mut terrain: ResMut<Terrain>,
    formats: Option<Res<CompressedImageFormatSupport>>,
    mut images: ResMut<Assets<Image>>,
    mut materiaux: ResMut<Assets<MatDetail>>,
    mut signaler: MessageWriter<Signaler>,
) {
    if terrain.matieres_recues.is_none() {
        return;
    }
    let recues = terrain.matieres_recues.take().flatten();
    let bc = formats.is_some_and(|f| f.0.contains(CompressedImageFormats::BC));
    if recues.is_some() && !bc {
        warn!("textures BC non prises en charge : ni matières, ni bâtiments en détail");
    }
    let ajours = crate::rendu::poser_matieres(recues.filter(|_| bc && !crate::options::surfaces_unies()), &mut images);
    terrain.mats_detail = ajours.map(|a| crate::rendu::mats_detail(a, &mut materiaux));
    signaler.write(Signaler::Etape(Etape::Matieres, 1, 1));
}

/// Un bâtiment qui pourrait se montrer en détail.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidat {
    tile: TileId,
    i: u32,
    /// Distance rapportée à la portée : 0 tout près, 1 à la limite.
    note: f32,
    triangles: u32,
}

/// Bâtiments à détailler, les mieux notés d'abord, tant que le budget de triangles le permet.
fn retenir(mut candidats: Vec<Candidat>, budget: usize) -> BTreeMap<TileId, BTreeMap<u32, f32>> {
    candidats.sort_by(|a, b| a.note.total_cmp(&b.note).then((a.tile, a.i).cmp(&(b.tile, b.i))));
    let mut choisis: BTreeMap<TileId, BTreeMap<u32, f32>> = BTreeMap::new();
    let mut total = 0;
    for c in candidats {
        total += c.triangles as usize;
        if total > budget {
            break;
        }
        choisis.entry(c.tile).or_default().insert(c.i, c.note);
    }
    choisis
}

/// Choisit les bâtiments à montrer en détail autour de la caméra.
pub(super) fn choisir(
    (vue, globe): (Res<VueRes>, Res<GlobeRes>),
    graphismes: Res<crate::options::Graphismes>,
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut terrain: ResMut<Terrain>,
    mut image: Local<u32>,
) {
    *image = image.wrapping_add(1);
    let (Some(v), Ok(camera)) = (&vue.0, cameras.single()) else { return };
    let visible = !globe.actif() && distance(v, &fenetres) <= relief::VISIBLE;
    if !visible || !image.is_multiple_of(CADENCE) {
        return;
    }
    let (portee, budget) = graphismes.detail_batiments();
    let t = &mut *terrain;
    let mut candidats = Vec::new();
    if t.mats_detail.is_some() && budget > 0 {
        for (id, tuile) in &t.tiles {
            let Tuile::Prete { sol, niveau: Some(n), bati: Some(bati), pose, .. } = tuile else { continue };
            if *n <= NIVEAU_BATI {
                let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
                let oeil = camera.translation - Vec3::new(c[0], c[1], 0.0);
                let montrable = |i: u32| detail::montrable(pose.etat(i)) && !bati.habille(i, pose.etat(i));
                pose.details.candidats(*id, oeil, sol, bati, portee, montrable, &mut candidats);
            }
        }
    }
    let mut choisis = retenir(candidats, budget);
    for (id, tuile) in &mut t.tiles {
        if let Tuile::Prete { bati: Some(_), pose, .. } = tuile {
            pose.details.vouloir(choisis.remove(id).unwrap_or_default());
        }
    }
}

/// Maillages d'un bâtiment, prêts à poser.
struct Mailles {
    meshes: [Option<Mesh>; 2],
    sommets: usize,
    triangles: u32,
}

impl Mailles {
    fn new(d: detail::Detail) -> Mailles {
        Mailles {
            triangles: d.triangles() as u32,
            sommets: d.plein.positions.len() + d.ajoure.positions.len(),
            meshes: [compresser(d.plein), compresser(d.ajoure)],
        }
    }
}

/// Maillage Bevy compressé : 32 octets par sommet au lieu de 56. La couleur garde des
/// demi-flottants : son alpha est une hauteur en mètres. Les positions restent entières : Bevy
/// oublie la boîte d'un maillage aux positions compressées en l'envoyant à la carte graphique
/// (`Mesh::take_gpu_data`), et le shader le réduit à un point.
fn compresser(m: Maillage) -> Option<Mesh> {
    if m.indices.is_empty() {
        return None;
    }
    let mut mesh = mesh(m);
    let args = MeshCompressionArgs {
        compress_indices: true,
        quantize_attributes: vec![(Mesh::ATTRIBUTE_COLOR.id, AttributeQuantization::Float16)].into(),
        compress_attributes: MeshAttributeCompressionFlags::COMPRESS_NORMAL
            | MeshAttributeCompressionFlags::COMPRESS_UV0
            | MeshAttributeCompressionFlags::COMPRESS_UV1,
    };
    if let Err(e) = mesh.compress_mesh(&args) {
        // Ce qui n'a pas pu l'être reste en pleine précision : le maillage est bon.
        debug!("maillage d'un bâtiment non compressé : {e:?}");
    }
    Some(mesh)
}

/// Maillages d'un bâtiment type, hors de toute tile (encyclopédie), sur un sol plat à l'altitude
/// zéro : pièces pleines, pièces ajourées. `vocation` : celle du lieu qu'il sert, s'il en sert un.
pub(crate) fn modele(b: Building, vocation: Option<Vocation>, style: &Style) -> Option<[Option<Mesh>; 2]> {
    let mut plat = Nodes::new(2);
    plat.cm.fill(0);
    let sol = Sol::new(&plat, None)?;
    let d = Bati::new(vec![b]).avec_vocation(vocation).detailler(0, &sol, style, 0);
    Some([compresser(d.plein), compresser(d.ajoure)])
}

/// État d'un détail à refaire quel que soit celui du bâtiment ([`Details::perimer`]).
const PERIME: u8 = u8::MAX;

/// Entités d'un bâtiment en détail et leurs maillages.
pub(super) type Entites = Vec<(Entity, Handle<Mesh>)>;

/// Un bâtiment en détail, ou qui le devient.
#[derive(Default)]
struct Detaille {
    /// Note du dernier choix ; `None` : plus voulu, il part quand son morceau l'a repris.
    note: Option<f32>,
    /// État montré (`batiments`), entités.
    posee: Option<(u8, Entites)>,
    /// Le morceau est sans lui : il se voit.
    montre: bool,
    /// Maillages en préparation, pour cet état.
    tache: Option<(u8, Task<Mailles>)>,
}

/// Bâtiments en détail d'une tile.
#[derive(Default)]
pub(super) struct Details {
    batiments: BTreeMap<u32, Detaille>,
    /// Triangles des bâtiments déjà détaillés une fois : le budget compte juste.
    triangles: BTreeMap<u32, u32>,
}

impl Details {
    /// Ajoute les bâtiments à portée de `oeil` (repère de la tile, m).
    #[allow(clippy::too_many_arguments)]
    fn candidats(
        &self,
        tile: TileId,
        oeil: Vec3,
        sol: &Sol,
        bati: &Bati,
        facteur: f32,
        montrable: impl Fn(u32) -> bool,
        out: &mut Vec<Candidat>,
    ) {
        // Aucun bâtiment de la tile n'a une portée qui arrive jusque-là.
        if oeil.truncate().length() > bati.portee_max * facteur * MAINTIEN + 1000.0 {
            return;
        }
        for (i, p) in (0u32..).zip(&bati.portees) {
            let portee = p.portee * facteur;
            let d = [oeil.x - p.centre[0], oeil.y - p.centre[1]];
            let (d2, max) = (d[0] * d[0] + d[1] * d[1], portee * MAINTIEN + p.rayon);
            if d2 > max * max || !montrable(i) {
                continue;
            }
            let h = oeil.z - sol.altitude(p.centre);
            let note = ((d2 + h * h).sqrt() - p.rayon).max(0.0) / portee;
            let tenu = self.batiments.get(&i).is_some_and(|b| b.note.is_some());
            if note <= if tenu { MAINTIEN } else { 1.0 } {
                let triangles = self.triangles.get(&i).copied().unwrap_or(TRIANGLES);
                out.push(Candidat { tile, i, note: if tenu { note * PRIORITE } else { note }, triangles });
            }
        }
    }

    /// Prend le choix (indice, note) ; les autres ne sont plus voulus.
    fn vouloir(&mut self, choisis: BTreeMap<u32, f32>) {
        for (i, b) in &mut self.batiments {
            b.note = choisis.get(i).copied();
        }
        for (i, note) in choisis {
            self.batiments.entry(i).or_default().note = Some(note);
        }
    }

    /// Le bâtiment `i` n'a plus que sa ruine : plus de détail.
    pub fn renoncer(&mut self, i: u32) {
        if let Some(b) = self.batiments.get_mut(&i) {
            b.note = None;
        }
    }

    /// L'aspect de tous a changé : chacun est à refaire, l'ancien reste jusqu'au nouveau.
    pub fn perimer(&mut self) {
        for b in self.batiments.values_mut() {
            if let Some((etat, _)) = &mut b.posee {
                *etat = PERIME;
            }
            if let Some((etat, _)) = &mut b.tache {
                *etat = PERIME;
            }
        }
    }

    /// Bâtiments en détail que chaque morceau peut laisser de côté, par indice croissant.
    pub fn prets(&self, bati: &Bati) -> [Vec<u32>; MORCEAUX] {
        let mut v: [Vec<u32>; MORCEAUX] = Default::default();
        for (&i, _) in self.batiments.iter().filter(|(_, b)| b.note.is_some() && b.posee.is_some()) {
            v[morceau(bati, i)].push(i);
        }
        v
    }

    /// Morceaux dont des détails se préparent.
    pub fn en_preparation(&self, bati: &Bati) -> [bool; MORCEAUX] {
        let mut v = [false; MORCEAUX];
        for (&i, _) in self.batiments.iter().filter(|(_, b)| b.tache.is_some()) {
            v[morceau(bati, i)] = true;
        }
        v
    }

    /// Un maillage attend d'être posé.
    pub fn fini(&self) -> bool {
        self.batiments.values().any(|b| b.tache.as_ref().is_some_and(|(_, t)| t.is_finished()))
    }

    /// Détails en préparation.
    fn en_vol(&self) -> usize {
        self.batiments.values().filter(|b| b.tache.is_some()).count()
    }

    /// Détails à préparer (note, indice) : voulus, sans maillage dans leur état (`etat`).
    fn a_preparer(&self, etat: impl Fn(u32) -> u8) -> impl Iterator<Item = (f32, u32)> {
        self.batiments.iter().filter_map(move |(&i, b)| {
            let a_jour = b.posee.as_ref().is_some_and(|(e, _)| *e == etat(i));
            b.note.filter(|_| !a_jour && b.tache.is_none()).map(|n| (n, i))
        })
    }

    /// Lance la préparation du bâtiment `i`, dans l'état `etat`, noirci par les éclairs de `traces`.
    fn preparer(
        &mut self,
        (i, etat): (u32, u8),
        (bati, sol, style): (&Arc<Bati>, &Arc<Sol>, &Arc<Style>),
        traces: Option<Arc<Traces>>,
    ) {
        let Some(b) = self.batiments.get_mut(&i) else { return };
        let (bati, sol, style) = (bati.clone(), sol.clone(), style.clone());
        let tache = async move {
            let mut d = bati.detailler(i, &sol, &style, etat);
            if let Some(t) = traces {
                t.noircir(&mut d.plein);
                t.noircir(&mut d.ajoure);
            }
            Mailles::new(d)
        };
        b.tache = Some((etat, AsyncComputeTaskPool::get().spawn(tache)));
    }

    /// Pose les maillages finis en `place`, dans la tile `tile`, tant que `budget` n'est pas atteint ; rend les sommets
    /// comptés (compressés, ils comptent pour moitié). Un nouvel état remplace l'ancien sur place.
    pub fn poser(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materiaux: &Materiaux,
        (tile, place): (TileId, Vec3),
        budget: usize,
    ) -> usize {
        let mut sommets = 0;
        for (i, b) in &mut self.batiments {
            if sommets >= budget {
                break;
            }
            let Some((etat, tache)) = b.tache.take_if(|(_, t)| t.is_finished()) else { continue };
            let mailles = block_on(tache);
            self.triangles.insert(*i, mailles.triangles);
            // Plus voulu entre-temps, et jamais montré : rien à poser.
            if b.note.is_none() && !b.montre {
                continue;
            }
            sommets += mailles.sommets / 2;
            let vis = if b.montre { Visibility::Inherited } else { Visibility::Hidden };
            let neuves = mailles.meshes.into_iter().zip(materiaux).filter_map(|(m, mat)| {
                let h = meshes.add(m?);
                let t = Transform::from_translation(place);
                let e = (Mesh3d(h.clone()), MeshMaterial3d(mat.clone()), t, vis, Eclairable(tile));
                Some((commands.spawn(e).id(), h))
            });
            let neuves = neuves.collect();
            if let Some((_, anciennes)) = b.posee.replace((etat, neuves)) {
                super::bati::rendre(commands, meshes, anciennes);
            }
        }
        sommets
    }

    /// Le morceau `k` vient d'être posé sans les bâtiments `caches` : ils paraissent, les autres
    /// se cachent. Rend ceux qui se voyaient, avec leurs entités, s'ils ne sont plus voulus.
    pub fn echanger(&mut self, commands: &mut Commands, bati: &Bati, k: usize, caches: &[u32]) -> Vec<(u32, Entites)> {
        let mut partis = Vec::new();
        for (&i, b) in self.batiments.iter_mut().filter(|(i, _)| morceau(bati, **i) == k) {
            let voit = caches.binary_search(&i).is_ok();
            if b.montre && !voit && b.note.is_none() {
                partis.extend(b.posee.take().map(|(_, e)| (i, e)));
            } else if b.montre != voit
                && let Some((_, entites)) = &b.posee
            {
                let vis = if voit { Visibility::Inherited } else { Visibility::Hidden };
                for (e, _) in entites {
                    commands.entity(*e).insert(vis);
                }
            }
            b.montre = voit;
        }
        partis
    }

    /// Rend les détails qui ne sont plus voulus et qu'aucun morceau n'attend (`attendu`).
    pub fn nettoyer(
        &mut self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        bati: &Bati,
        attendu: impl Fn(usize, u32) -> bool,
    ) {
        self.batiments.retain(|&i, b| {
            let garde = b.note.is_some() || b.montre || attendu(morceau(bati, i), i);
            if !garde && let Some((_, entites)) = b.posee.take() {
                super::bati::rendre(commands, meshes, entites);
            }
            garde
        });
    }

    /// Toutes les entités, et si elles se voient.
    pub fn entites(&self) -> impl Iterator<Item = (Entity, bool)> + '_ {
        self.batiments.values().flat_map(|b| b.posee.iter().flat_map(|(_, v)| v).map(move |(e, _)| (*e, b.montre)))
    }

    /// Rend tout.
    pub fn rendre(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        for (_, entites) in std::mem::take(&mut self.batiments).into_values().filter_map(|b| b.posee) {
            super::bati::rendre(commands, meshes, entites);
        }
    }
}

fn morceau(bati: &Bati, i: u32) -> usize {
    batiments::morceau(&bati.bats[i as usize])
}

/// Lance les détails qui manquent aux tiles posées, les mieux notés d'abord.
pub(super) fn preparer(t: &mut Terrain) {
    let mut file: Vec<(f32, TileId, u32)> = Vec::new();
    let mut en_vol = 0;
    for (id, tuile) in &t.tiles {
        let Tuile::Prete { pose, .. } = tuile else { continue };
        if pose.tenue.is_some() {
            en_vol += pose.details.en_vol();
            file.extend(pose.details.a_preparer(|i| pose.etat(i)).map(|(n, i)| (n, *id, i)));
        }
    }
    file.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    for (_, id, i) in file.into_iter().take(EN_VOL.saturating_sub(en_vol)) {
        let Some(Tuile::Prete { sol, bati: Some(bati), pose, .. }) = t.tiles.get_mut(&id) else { continue };
        let etat = pose.etat(i);
        if let Some((style, _)) = &pose.tenue {
            pose.details.preparer((i, etat), (bati, sol, style), pose.traces.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::essais::tile_en;
    use super::*;
    use crate::batiments::tests::{bat, rect};

    #[test]
    fn un_maillage_compresse_garde_ses_dimensions() {
        let bati = Bati::new(vec![bat(1, rect(0.0, 0.0, 12.0, 9.0))]);
        let sol = crate::batiments::tests::plat_a(0);
        let d = bati.detailler(0, &sol, &crate::batiments::tests::style(), 0);
        let mut mesh = compresser(d.plein).unwrap();
        assert!(mesh.attribute(Mesh::ATTRIBUTE_NORMAL).unwrap().as_float3().is_none(), "compressé");
        // Ce que reçoit la carte graphique : sans boîte ni plages d'uv, rien ne se dessinerait.
        let envoye = mesh.take_gpu_data().unwrap();
        let boite = envoye.final_aabb.unwrap();
        assert!((boite.max - boite.min).min_element() > 3.0, "{boite:?}");
        assert!(envoye.final_uv_ranges.iter().all(Option::is_some));
    }

    #[test]
    fn un_detail_perime_est_refait_dans_le_meme_etat() {
        let mut d = Details::default();
        d.batiments.insert(3, Detaille { note: Some(0.5), posee: Some((1, Vec::new())), ..Detaille::default() });
        assert_eq!(d.a_preparer(|_| 1).count(), 0, "à jour");
        d.perimer();
        assert_eq!(d.a_preparer(|_| 1).collect::<Vec<_>>(), [(0.5, 3)]);
    }

    #[test]
    fn les_plus_proches_dans_le_budget() {
        let c = |i, note, triangles| Candidat { tile: tile_en(146), i, note, triangles };
        let v = vec![c(0, 0.9, 10), c(1, 0.1, 10), c(2, 0.5, 15), c(3, 0.6, 1)];
        let choisis = |budget| {
            retenir(v.clone(), budget).remove(&tile_en(146)).unwrap_or_default().into_keys().collect::<Vec<_>>()
        };
        assert_eq!(choisis(100), [0, 1, 2, 3]);
        assert_eq!(choisis(25), [1, 2]);
        assert_eq!(choisis(24), [1], "le suivant ne passe pas devant : le choix ne clignote pas");
        assert!(choisis(0).is_empty());
    }

    #[test]
    fn a_portee_et_maintenu_un_peu_au_dela() {
        let bati = Bati::new(vec![bat(1, rect(0.0, 0.0, 12.0, 12.0)), bat(2, rect(480.0, 0.0, 12.0, 12.0))]);
        let sol = crate::batiments::tests::plat_a(0);
        let mut d = Details::default();
        let notes = |d: &Details, x: f32| {
            let mut v = Vec::new();
            d.candidats(tile_en(146), Vec3::new(x, 6.0, 0.0), &sol, &bati, 1.0, |i| i != 1, &mut v);
            v
        };
        // Portée de 300 m, comptée depuis le bord de l'emprise (rayon de 8,5 m).
        assert_eq!(notes(&d, 6.0).iter().map(|c| (c.i, c.note)).collect::<Vec<_>>(), [(0, 0.0)]);
        assert_eq!(notes(&d, 300.0).len(), 1);
        assert!(notes(&d, 330.0).is_empty());
        assert!(notes(&d, 5_000.0).is_empty());
        d.vouloir(BTreeMap::from([(0, 0.5)]));
        let v = notes(&d, 330.0);
        assert!(v.len() == 1 && v[0].note < 1.0, "déjà choisi : gardé, et devant un nouveau venu");
        d.renoncer(0);
        assert!(notes(&d, 330.0).is_empty());
    }

    #[test]
    fn un_detail_parait_quand_son_morceau_le_laisse() {
        let bati = Bati::new(vec![bat(1, rect(0.0, 0.0, 12.0, 12.0))]);
        let k = morceau(&bati, 0);
        let mut w = World::new();
        let (e, mut meshes) = (w.spawn_empty().id(), Assets::<Mesh>::default());
        let mut file = bevy::ecs::world::CommandQueue::default();
        let mut commands = Commands::new(&mut file, &w);
        let mut d = Details::default();
        d.vouloir(BTreeMap::from([(0, 0.5)]));
        assert!(d.prets(&bati)[k].is_empty(), "pas encore de maillage");
        assert_eq!(d.a_preparer(|_| 0).count(), 1);
        d.batiments.get_mut(&0).unwrap().posee = Some((0, vec![(e, Handle::default())]));
        assert_eq!((d.a_preparer(|_| 0).count(), d.a_preparer(|_| 1).count()), (0, 1), "à refaire dans un autre état");
        assert_eq!(d.prets(&bati)[k], [0]);
        assert_eq!(d.entites().collect::<Vec<_>>(), [(e, false)]);
        assert!(d.echanger(&mut commands, &bati, k, &[0]).is_empty());
        assert_eq!(d.entites().collect::<Vec<_>>(), [(e, true)]);
        // Plus voulu : il reste jusqu'au morceau qui le reprend.
        d.vouloir(BTreeMap::new());
        d.nettoyer(&mut commands, &mut meshes, &bati, |_, _| false);
        assert!(d.prets(&bati)[k].is_empty() && d.entites().count() == 1);
        assert_eq!(d.echanger(&mut commands, &bati, k, &[]).len(), 1);
        d.nettoyer(&mut commands, &mut meshes, &bati, |_, _| false);
        assert!(d.batiments.is_empty());
    }
}
