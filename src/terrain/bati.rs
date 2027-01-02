//! Bâtiments des tiles (B-02) : morceaux posés selon la distance, dégâts du souffle montrés au
//! passage du front (G-05), effondrements. Les maillages sont dans [`crate::batiments`], ceux des
//! bâtiments proches dans [`super::bati_detail`].
//!
//! Une boucle de réconciliation : à chaque image, ce que chaque morceau devrait montrer
//! ([`Contenu`]) est comparé à ce qu'il montre ; l'écart se maille en tâche de fond, et l'ancien
//! maillage reste jusqu'au nouveau. Le thread principal ne fait que poser.

use std::collections::BTreeMap;
use std::sync::Arc;

use beta1_common::affichage::{Affichage, Style};
use beta1_common::geo::{Pos, TileId};
use beta1_common::paquets::Paquets;
use beta1_common::piste::tiles_autour;
use beta1_common::protocol::{BATIMENT_BRULE, BATIMENT_EFFONDRE};
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on};

use super::bati_detail::{self, Details, Entites};
use super::maillage::{Cadre, Travail, Travaux, mesh};
use super::{Effondrement, Terrain, Tuile};
use crate::app::{CameraPrincipale, VueRes};
use crate::batiments::gravats::{CaseTile, Eboulis};
use crate::batiments::{self, Bati, MORCEAUX, Montre, detail};
use crate::nucleaire::{Detonation, Nucleaire};
use crate::point_zero::Traces;
use crate::relief::{self, Sol};
use crate::rendu::{Eclairable, Facade, MatBatiment};
use crate::state::StateRes;
use crate::vue::Vue;

/// Niveau de relief le moins fin qui porte tous les bâtiments (jusqu'à 7 km) ; le bâti
/// lointain va jusqu'au niveau des réglages (`crate::options::niveau_batiments`, 3 par défaut).
pub(super) const NIVEAU_BATI: u8 = 2;
/// Durée d'un effondrement (s, horloge de l'explosion).
const DUREE_CHUTE: f64 = 1.6;
/// Morceaux en préparation au plus, toutes tiles comprises : la file reste courte, et la tile la
/// plus proche passe avant celles demandées plus tôt.
const EN_VOL: usize = 24;

/// Rend des entités et leurs maillages.
pub(super) fn rendre(commands: &mut Commands, meshes: &mut Assets<Mesh>, entites: Entites) {
    for (e, h) in entites {
        commands.entity(e).despawn();
        meshes.remove(&h);
    }
}

/// Ce que montre un morceau de bâtiments.
#[derive(Debug, Clone, Default, PartialEq)]
struct Contenu {
    /// Le bâti lointain seul.
    loin: bool,
    /// Version des états de ses bâtiments ([`Morceau::version`]).
    version: u32,
    /// Bâtiments montrés en détail, absents du morceau ; triés.
    caches: Vec<u32>,
}

/// Maillages d'un morceau, prêts à poser.
struct Mailles {
    /// Le morceau ; `None` : rien à montrer.
    corps: Option<Mesh>,
    /// Bâtiments qui s'effondrent, dans leur état d'avant, et leur pied (altitude moyenne).
    chute: Option<(Mesh, f32)>,
    /// Cases sous les gravats de ses bâtiments effondrés, dégagées ou non ; triées.
    gravats: Vec<CaseTile>,
    sommets: usize,
}

/// Un morceau de bâtiments (250 m).
#[derive(Default)]
struct Morceau {
    /// Monte quand l'état d'un de ses bâtiments change.
    version: u32,
    /// Ce qu'il montre ; `None` : rien n'a encore été posé.
    montre: Option<Contenu>,
    entite: Option<(Entity, Handle<Mesh>)>,
    /// Maillage en préparation.
    tache: Option<(Contenu, Task<Mailles>)>,
    /// Bâtiments à faire tomber (indice, état d'avant) avec le prochain maillage.
    chutes: Vec<(u32, u8)>,
    /// Cases des gravats montrés ([`Mailles::gravats`]).
    gravats: Vec<CaseTile>,
}

/// Bâtiments posés d'une tile.
#[derive(Default)]
pub(super) struct BatiPose {
    morceaux: [Morceau; MORCEAUX],
    /// Bâtiments montrés en détail.
    pub details: Details,
    /// Style du département et son matériau, connus au premier maillage.
    pub tenue: Option<(Arc<Style>, Handle<MatBatiment>)>,
    /// État montré de chaque bâtiment (vide : tous intacts).
    etats: Vec<u8>,
    /// Gravats au sol (B-02) : règle du catalogue, cases dégagées.
    eboulis: Eboulis,
    /// Sens du dernier souffle : les bâtiments tombent en s'éloignant du point zéro.
    souffle: [f32; 2],
    /// Heure d'arrivée du front sur chaque bâtiment (horloge de l'explosion), avec sa clé.
    arrivees: Option<((usize, usize, u64), Vec<f64>)>,
    /// Éclairs qui ont noirci ses murs (G-05).
    pub traces: Option<Arc<Traces>>,
}

impl BatiPose {
    /// État montré du bâtiment `i`.
    pub fn etat(&self, i: u32) -> u8 {
        self.etats.get(i as usize).copied().unwrap_or(0)
    }

    /// La case est sous les gravats d'un bâtiment effondré, vrai si le génie l'a dégagée ; `None` :
    /// aucun gravat n'y est tombé.
    pub fn degagee(&self, case: CaseTile) -> Option<bool> {
        let dessous = self.morceaux.iter().any(|m| m.gravats.binary_search(&case).is_ok());
        dessous.then(|| self.eboulis.degagee(case))
    }

    /// Un éclair a marqué la tile : ce qui le regardait est à refaire, noirci.
    pub fn roussir(&mut self, traces: Arc<Traces>) {
        self.traces = Some(traces);
        for m in &mut self.morceaux {
            m.version = m.version.wrapping_add(1);
        }
        self.details.perimer();
    }

    /// Prend les gravats que donne le serveur : les morceaux de la tile `id` dont des cases sont
    /// dégagées ou recouvertes sont à refaire.
    fn degager(&mut self, id: TileId, eboulis: &Eboulis) {
        let changees = self.eboulis.differences(eboulis, id);
        self.eboulis = eboulis.clone();
        if changees.is_empty() {
            return;
        }
        // En préparation, un morceau n'a pas encore dit quelles sont ses cases.
        let touche = |m: &Morceau| m.tache.is_some() || changees.iter().any(|c| m.gravats.binary_search(c).is_ok());
        for m in self.morceaux.iter_mut().filter(|m| touche(m)) {
            m.version = m.version.wrapping_add(1);
        }
    }

    /// Rend tout ce qui est posé, et abandonne ce qui se prépare.
    pub fn rendre(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        for m in &mut self.morceaux {
            rendre(commands, meshes, m.entite.take().into_iter().collect());
            *m = Morceau { version: m.version, ..Morceau::default() };
        }
        self.details.rendre(commands, meshes);
    }

    /// Place les entités en `place` ; `None` : cachées (carte ou globe), gardées pour le retour.
    fn placer(
        &self,
        place: Option<Vec3>,
        poses: &mut Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    ) {
        let morceaux = self.morceaux.iter().filter_map(|m| m.entite.as_ref()).map(|(e, _)| (*e, true));
        for (e, voit) in morceaux.chain(self.details.entites()) {
            let Ok((mut tr, mut vis)) = poses.get_mut(e) else { continue };
            if let Some(p) = place.filter(|p| *p != tr.translation) {
                tr.translation = p;
            }
            vis.set_if_neq(if voit && place.is_some() { Visibility::Inherited } else { Visibility::Hidden });
        }
    }

    /// Un maillage attend d'être posé.
    fn fini(&self) -> bool {
        self.details.fini() || self.morceaux.iter().any(|m| m.tache.as_ref().is_some_and(|(_, t)| t.is_finished()))
    }

    /// Morceaux dont le contenu n'est plus celui voulu, sans maillage en préparation.
    fn a_refaire(&self, bati: &Bati, loin: bool) -> Vec<(usize, Contenu)> {
        let (mut caches, occupes) = (self.details.prets(bati), self.details.en_preparation(bati));
        let mut out = Vec::new();
        for (k, m) in self.morceaux.iter().enumerate() {
            if bati.morceaux[k].is_empty() || m.tache.is_some() {
                continue;
            }
            let voulu = Contenu { loin, version: m.version, caches: std::mem::take(&mut caches[k]) };
            let refaire = match &m.montre {
                None => true,
                Some(c) if *c == voulu => false,
                // D'autres détails arrivent : un seul maillage pour tous.
                Some(c) => !occupes[k] || c.loin != voulu.loin || c.version != voulu.version,
            };
            if refaire {
                out.push((k, voulu));
            }
        }
        out
    }

    /// Lance le maillage du morceau `k` de la tile `id`.
    fn preparer(
        &mut self,
        id: TileId,
        (k, contenu): (usize, Contenu),
        bati: &Arc<Bati>,
        sol: &Arc<Sol>,
        style: &Arc<Style>,
    ) {
        let m = &mut self.morceaux[k];
        let mut chutes = std::mem::take(&mut m.chutes);
        // Un bâtiment en détail tombe avec ses propres entités ; loin, les petits ne se voyaient pas.
        let detaille = |i: &u32| m.montre.as_ref().is_some_and(|c| c.caches.binary_search(i).is_ok());
        let visible = |i: u32| !contenu.loin || bati.lointain(i);
        // Un monument tombe de son côté ([`crate::monuments`]).
        chutes.retain(|(i, avant)| !detaille(i) && visible(*i) && !bati.habille(*i, *avant));
        let (bati, sol, style, etats, c) =
            (bati.clone(), sol.clone(), style.clone(), self.etats.clone(), contenu.clone());
        let (eboulis, traces) = (self.eboulis.clone(), self.traces.clone());
        let tache = async move {
            let gravats = (!c.loin).then(|| bati.gravats(k, id, &etats, &eboulis));
            let montre = Montre { loin: c.loin, etats: &etats, sauf: &c.caches, gravats: gravats.as_ref() };
            let mut corps = bati.mailler(k, &sol, &style, &montre);
            let mut chute = bati.mailler_ces(chutes.iter().copied(), &sol, &style);
            if let Some(t) = traces {
                t.noircir(&mut corps);
                t.noircir(&mut chute);
            }
            let pied = chutes.iter().map(|(i, _)| sol.altitude(bati.portees[*i as usize].centre)).sum::<f32>();
            let mut gravats: Vec<CaseTile> =
                gravats.iter().flat_map(|g| g.values()).flat_map(|g| g.cases.iter().copied()).collect();
            gravats.sort_unstable();
            Mailles {
                gravats,
                sommets: corps.positions.len() + chute.positions.len(),
                corps: (!corps.indices.is_empty()).then(|| mesh(corps)),
                chute: (!chute.indices.is_empty()).then(|| (mesh(chute), pied / chutes.len().max(1) as f32)),
            }
        };
        m.tache = Some((contenu, AsyncComputeTaskPool::get().spawn(tache)));
    }

    /// Pose le maillage du morceau `k`, s'il est fini, à la place de l'ancien ; rend ses sommets.
    fn poser(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, k: usize, lieu: &Lieu<'_>) -> usize {
        let Some((_, materiau)) = &self.tenue else { return 0 };
        let m = &mut self.morceaux[k];
        let Some((contenu, tache)) = m.tache.take_if(|(_, t)| t.is_finished()) else { return 0 };
        let mailles = block_on(tache);
        let place = Transform::from_translation(lieu.place);
        let ancienne = m.entite.take();
        if let Some(corps) = mailles.corps {
            let h = meshes.add(corps);
            let mut e = match &ancienne {
                Some((e, _)) => commands.entity(*e),
                None => commands.spawn((MeshMaterial3d(materiau.clone()), place, Eclairable(lieu.id))),
            };
            e.insert(Mesh3d(h.clone()));
            if contenu.loin {
                e.insert(NotShadowCaster);
            } else {
                e.remove::<NotShadowCaster>();
            }
            m.entite = Some((e.id(), h));
        } else if let Some((e, _)) = &ancienne {
            commands.entity(*e).despawn();
        }
        if let Some((_, h)) = ancienne {
            meshes.remove(&h);
        }
        let chute = |pivot, mesh| Chute { tile: lieu.id, debut: None, pivot, dir: self.souffle, mesh };
        if let Some((tombe, pivot)) = mailles.chute {
            let h = meshes.add(tombe);
            let c = (Mesh3d(h.clone()), MeshMaterial3d(materiau.clone()), place, NotShadowCaster, chute(pivot, h));
            commands.spawn(c);
        }
        // Les détails que le morceau laisse paraissent ; ceux qu'il reprend partent, ou tombent.
        for (i, entites) in self.details.echanger(commands, lieu.bati, k, &contenu.caches) {
            if degre(self.etat(i)) == BATIMENT_EFFONDRE {
                let pivot = lieu.sol.altitude(lieu.bati.portees[i as usize].centre);
                for (e, h) in entites {
                    commands.entity(e).insert((NotShadowCaster, chute(pivot, h)));
                }
            } else {
                rendre(commands, meshes, entites);
            }
        }
        let m = &mut self.morceaux[k];
        (m.montre, m.gravats) = (Some(contenu), mailles.gravats);
        mailles.sommets
    }

    /// Prend l'état à montrer de chaque bâtiment (`morceau` : le sien) : les morceaux de ceux qui
    /// changent sont à refaire, ceux qui s'effondrent tombent avec leur état d'avant. Rend ceux qu'on voit s'effondrer.
    fn montrer(&mut self, voulus: impl ExactSizeIterator<Item = u8>, morceau: impl Fn(usize) -> usize) -> Vec<usize> {
        if self.etats.len() != voulus.len() {
            self.etats = vec![0; voulus.len()];
        }
        let mut changes = [false; MORCEAUX];
        let mut tombent = Vec::new();
        for (i, voulu) in voulus.enumerate() {
            let avant = std::mem::replace(&mut self.etats[i], voulu);
            if voulu == avant {
                continue;
            }
            let k = morceau(i);
            changes[k] = true;
            if !detail::montrable(voulu) {
                self.details.renoncer(i as u32);
            }
            // Un morceau pas encore posé le sera déjà effondré.
            let pose = self.morceaux[k].montre.is_some();
            if pose && degre(voulu) == BATIMENT_EFFONDRE && degre(avant) != BATIMENT_EFFONDRE {
                self.morceaux[k].chutes.push((i as u32, avant));
                tombent.push(i);
            }
        }
        for (m, _) in self.morceaux.iter_mut().zip(changes).filter(|(_, c)| *c) {
            m.version = m.version.wrapping_add(1);
        }
        tombent
    }
}

impl Terrain {
    /// Le bâtiment `id`, habillé par un monument placé dans la tile `t`, est-il montré effondré ? `None` : sa tile n'est
    /// pas chargée.
    pub(crate) fn monument_effondre(&self, t: TileId, id: u64) -> Option<bool> {
        tiles_autour(t).find_map(|v| {
            let Some(Tuile::Prete { bati: Some(b), pose, .. }) = self.tiles.get(&v) else { return None };
            let i = b.habilles().iter().find(|&&i| b.bats[i as usize].id == id)?;
            Some(degre(pose.etat(*i)) == BATIMENT_EFFONDRE)
        })
    }

    /// Le bâtiment du lieu à occuper placé en `lieu`, s'il en a un et qu'il est debout.
    pub(crate) fn batiment_du_lieu(&self, lieu: Pos) -> Option<Debout> {
        let Tuile::Prete { bati: Some(bati), pose, .. } = self.tiles.get(&lieu.tile)? else { return None };
        let rang = bati.du_lieu(lieu.local).filter(|i| degre(pose.etat(*i)) != BATIMENT_EFFONDRE)?;
        Some(Debout { bati: bati.clone(), rang })
    }

    /// Où se plante le mât du lieu placé en `lieu`, et son altitude (m) : sur le toit de son bâtiment `b`, sinon au sol, à
    /// sa place. `None` : sa tile n'est pas chargée.
    pub(crate) fn pied_du_mat(&self, lieu: Pos, b: Option<&Debout>, a: &Affichage) -> Option<(Pos, f32)> {
        let Tuile::Prete { sol, departement, .. } = self.tiles.get(&lieu.tile)? else { return None };
        let style = a.style(nom(self.paquets.as_ref(), *departement));
        match b.and_then(|b| b.bati.pied_du_mat(b.rang, sol, style)) {
            Some([x, y, z]) => Some((Pos { tile: lieu.tile, local: [x, y] }, z)),
            None => Some((lieu, self.altitude(lieu)?)),
        }
    }
}

/// Un bâtiment debout d'une tile chargée. Un autre dès que la tile est relue : sa forme a pu changer.
pub(crate) struct Debout {
    bati: Arc<Bati>,
    rang: u32,
}

impl PartialEq for Debout {
    fn eq(&self, o: &Debout) -> bool {
        self.rang == o.rang && Arc::ptr_eq(&self.bati, &o.bati)
    }
}

/// Une tile et sa place dans le repère du rendu.
struct Lieu<'a> {
    id: TileId,
    place: Vec3,
    bati: &'a Bati,
    sol: &'a Sol,
}

/// Bâtiments : tiles qui en portent à moins de 12 km (niveau de relief voulu), rendus plus loin,
/// posés comme le relief, cachés sur la carte et le globe. Lance les maillages qui manquent ; les
/// tiles qui en ont à poser vont dans `travaux`. Sans affichage du serveur, rien
/// n'est maillé.
#[allow(clippy::too_many_arguments)]
pub(super) fn batir(
    commands: &mut Commands,
    cadre: Cadre,
    t: &mut Terrain,
    affichage: Option<&Affichage>,
    meshes: &mut Assets<Mesh>,
    mats_bati: &mut Assets<MatBatiment>,
    poses: &mut Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    travaux: &mut Travaux,
) {
    let Cadre { v, visible, camera } = cadre;
    let jusqu_a = crate::options::niveau_batiments();
    let fin = relief::niveaux()[usize::from(jusqu_a)] * relief::HYSTERESIS;
    let de_pres = relief::niveaux()[usize::from(NIVEAU_BATI.min(jusqu_a))] * relief::HYSTERESIS;
    let Terrain { tiles, paquets, materiaux_bati, .. } = t;
    let mut file: Vec<(f32, TileId, usize, Contenu)> = Vec::new();
    let mut en_vol = 0;
    for (id, tuile) in tiles.iter_mut() {
        let Tuile::Prete { sol, niveau, bati: Some(bati), departement, pose, .. } = tuile else { continue };
        if !visible {
            pose.placer(None, poses);
            continue;
        }
        let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
        let d = camera.distance(Vec3::new(c[0], c[1], sol.altitude([0.0, 0.0])));
        // Un relief grossier donne le même niveau à toutes les distances : elles comptent alors seules.
        let porte = |n: u8| if n > relief::plus_fin() { n <= jusqu_a } else { d < fin };
        let Some(n) = niveau.filter(|n| porte(*n)) else {
            pose.rendre(commands, meshes);
            continue;
        };
        pose.placer(Some(Vec3::new(c[0], c[1], 0.0)), poses);
        let Some(affichage) = affichage else { continue };
        if pose.tenue.is_none() {
            let style = affichage.style(nom(paquets.as_ref(), *departement));
            pose.tenue = Some(tenue(style, materiaux_bati, mats_bati));
        }
        let taches = pose.morceaux.iter().map(|m| m.tache.as_ref().map(|(c, _)| c));
        let attendus: Vec<Option<&Contenu>> = taches.collect();
        en_vol += attendus.iter().flatten().count();
        let attendu = |k: usize, i: u32| attendus[k].is_some_and(|c| c.caches.binary_search(&i).is_ok());
        pose.details.nettoyer(commands, meshes, bati, attendu);
        if pose.fini() {
            travaux.push((1, d, Travail::Bati(*id)));
        }
        let loin = if n > relief::plus_fin() { n > NIVEAU_BATI.min(jusqu_a) } else { d > de_pres };
        file.extend(pose.a_refaire(bati, loin).into_iter().map(|(k, contenu)| (d, *id, k, contenu)));
    }
    file.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    for (_, id, k, contenu) in file.into_iter().take(EN_VOL.saturating_sub(en_vol)) {
        let Some(Tuile::Prete { sol, bati: Some(bati), pose, .. }) = tiles.get_mut(&id) else { continue };
        if let Some((style, _)) = pose.tenue.clone() {
            pose.preparer(id, (k, contenu), bati, sol, &style);
        }
    }
    if visible {
        bati_detail::preparer(t);
    }
}

/// Code du département de rang `k` dans `paquets.bin`.
pub(super) fn nom(paquets: Option<&Paquets>, k: usize) -> &str {
    paquets.and_then(|p| p.departements().get(k)).map_or("", |(d, _)| d.as_str())
}

/// Un style et son matériau de façades, le même pour toutes les tiles.
fn tenue(
    style: &Style,
    materiaux: &mut BTreeMap<String, (Arc<Style>, Handle<MatBatiment>)>,
    mats: &mut Assets<MatBatiment>,
) -> (Arc<Style>, Handle<MatBatiment>) {
    let nouveau = || {
        let base =
            StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 1.0, reflectance: 0.1, ..default() };
        let m = MatBatiment { base, extension: Facade::new(&style.facade) };
        (Arc::new(style.clone()), mats.add(m))
    };
    materiaux.entry(style.id.clone()).or_insert_with(nouveau).clone()
}

/// Pose les maillages finis de la tile `id`, détails d'abord, tant que `budget` n'est pas atteint ;
/// rend le nombre de sommets.
pub(super) fn faire_bati(
    commands: &mut Commands,
    v: &Vue,
    t: &mut Terrain,
    id: TileId,
    meshes: &mut Assets<Mesh>,
    budget: usize,
) -> usize {
    let Terrain { tiles, mats_detail, .. } = t;
    let Some(Tuile::Prete { sol, bati: Some(bati), pose, .. }) = tiles.get_mut(&id) else { return 0 };
    let c = v.monde(Pos { tile: id, local: [0.0, 0.0] });
    let lieu = Lieu { id, place: Vec3::new(c[0], c[1], 0.0), bati, sol };
    let mut sommets =
        mats_detail.as_ref().map_or(0, |m| pose.details.poser(commands, meshes, m, (id, lieu.place), budget));
    for k in 0..MORCEAUX {
        if sommets >= budget {
            break;
        }
        sommets += pose.poser(commands, meshes, k, &lieu);
    }
    sommets
}

/// Degré des dégâts d'un état montré, sans le bit de la carcasse brûlée.
fn degre(etat: u8) -> u8 {
    etat & 3
}

/// État à montrer d'un bâtiment : ses dégâts une fois le front passé, et le bit de la
/// carcasse brûlée.
fn montre(etat: u8, passe: bool, brule: bool) -> u8 {
    (if passe { etat } else { 0 }) | if brule { batiments::BRULE } else { 0 }
}

/// Heure d'arrivée du front sur chaque bâtiment de la tile `id` (états et centres, dans le même
/// ordre), au plus tôt des explosions ; un bâtiment intact n'attend rien. Sans explosion connue :
/// tout de suite.
fn arrivees(id: TileId, etats: &[u8], centres: &[[f32; 2]], detonations: &[Detonation]) -> Vec<f64> {
    let sans = if detonations.is_empty() { f64::NEG_INFINITY } else { f64::INFINITY };
    let front = |local: [f32; 2]| {
        let p = Pos { tile: id, local };
        let arrivee = |d: &Detonation| {
            let v = d.pied.vector_to(p);
            d.debut + f64::from(d.lois.arrivee(v[0].hypot(v[1])))
        };
        detonations.iter().map(arrivee).fold(sans, f64::min)
    };
    etats.iter().zip(centres).map(|(&e, &c)| if e == 0 { f64::INFINITY } else { front(c) }).collect()
}

/// Sens du souffle sur la tile `id` : du point zéro de la première explosion vers elle.
fn sens_du_souffle(id: TileId, detonations: &[Detonation]) -> [f32; 2] {
    detonations.first().map_or([0.0, 0.0], |d| {
        let v = d.pied.vector_to(Pos { tile: id, local: [0.0, 0.0] });
        let l = v[0].hypot(v[1]).max(1.0);
        [v[0] / l, v[1] / l]
    })
}

/// P-27 : l'état des bâtiments envoyé par le serveur, montré au passage du front de choc ;
/// les morceaux touchés sont refaits, les effondrements lancés et annoncés.
pub(super) fn degats_bati(
    state: Res<StateRes>,
    nucleaire: Res<Nucleaire>,
    mut terrain: ResMut<Terrain>,
    mut effondrements: MessageWriter<Effondrement>,
) {
    if state.0.degats.is_empty() {
        return;
    }
    let h = nucleaire.horloge;
    let regles = state.0.catalogue.as_ref().and_then(|c| c.gravats());
    let eboulis = Eboulis { etalement: regles.map(|g| g.etalement), degagees: state.0.deblayees.clone() };
    for (id, tuile) in &mut terrain.tiles {
        let Tuile::Prete { bati: Some(bati), pose, .. } = tuile else { continue };
        let Some(etats) = state.0.degats.get(id) else { continue };
        if etats.len() != bati.bats.len() {
            continue;
        }
        let cle = (Arc::as_ptr(etats) as usize, nucleaire.detonations.len(), nucleaire.calage);
        if pose.arrivees.as_ref().is_none_or(|(c, _)| *c != cle) {
            let arr = arrivees(*id, etats, &bati.centres(), &nucleaire.detonations);
            let n = etats.iter().filter(|&&e| e > 0).count();
            let premier = arr.iter().copied().fold(f64::INFINITY, f64::min) - h;
            info!("P-27 : dégâts de la tile ({}, {}) : {n} bâtiments touchés, front dans {premier:.1} s", id.ix, id.iy);
            pose.arrivees = Some((cle, arr));
        }
        pose.degager(*id, &eboulis);
        let Some((cle, arr)) = pose.arrivees.take() else { continue };
        let feux = state.0.feux_bati.get(id);
        let brule = |i: usize| feux.is_some_and(|f| f.get(i) == Some(&BATIMENT_BRULE));
        let voulus = etats.iter().zip(&arr).enumerate().map(|(i, (&e, &a))| montre(e, h >= a, brule(i)));
        let tombent = pose.montrer(voulus, |i| batiments::morceau(&bati.bats[i]));
        effondrements.write_batch(tombent.into_iter().map(|i| {
            let (b, p) = (&bati.bats[i], bati.portees[i]);
            let centre = Pos { tile: *id, local: p.centre }.normalized();
            Effondrement { centre, rayon: p.rayon, hauteur: bati.repli.hauteur(b) }
        }));
        pose.arrivees = Some((cle, arr));
        pose.souffle = sens_du_souffle(*id, &nucleaire.detonations);
    }
}

/// Un bâtiment qui s'effondre : son maillage d'avant s'affaisse sur ses gravats.
#[derive(Component)]
pub(super) struct Chute {
    tile: TileId,
    /// Première image de la chute (horloge de l'explosion).
    debut: Option<f64>,
    pivot: f32,
    dir: [f32; 2],
    mesh: Handle<Mesh>,
}

/// Les effondrements en cours : le maillage d'avant s'affaisse en accélérant (le pied tient,
/// le haut tombe), poussé un peu par le souffle, puis disparaît sous les gravats.
pub(super) fn animer_chutes(
    mut commands: Commands,
    vue: Res<VueRes>,
    nucleaire: Res<Nucleaire>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut chutes: Query<(Entity, &mut Transform, &mut Chute)>,
) {
    let Some(v) = &vue.0 else { return };
    for (e, mut tr, mut c) in &mut chutes {
        let debut = *c.debut.get_or_insert(nucleaire.horloge);
        let t = ((nucleaire.horloge - debut) / DUREE_CHUTE) as f32;
        if t >= 1.0 {
            commands.entity(e).despawn();
            meshes.remove(&c.mesh);
            continue;
        }
        let t = t.max(0.0);
        let s = 1.0 - 0.94 * t * t;
        let o = v.monde(Pos { tile: c.tile, local: [0.0, 0.0] });
        let pousse = 4.0 * t * t;
        tr.translation = Vec3::new(o[0] + c.dir[0] * pousse, o[1] + c.dir[1] * pousse, c.pivot * (1.0 - s));
        tr.scale = Vec3::new(1.0, 1.0, s);
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::nucleaire::Explosion;
    use beta1_common::protocol::BATIMENT_EVENTRE;

    use super::super::essais::{centre, tile_en};
    use super::*;
    use crate::batiments::tests::{bat, rect};
    use crate::point_zero::Eclair;

    #[test]
    fn front_au_plus_tot_des_explosions() {
        let id = tile_en(146);
        let (etats, centres) = ([0, 1, 1], [[0.0, 0.0], [0.0, 0.0], [400.0, 0.0]]);
        assert_eq!(arrivees(id, &etats, &centres, &[])[1], f64::NEG_INFINITY, "sans explosion connue : tout de suite");
        let e = |ix, debut| Detonation::new(Explosion::new(300.0, 1500.0), centre(tile_en(ix)), debut);
        let a = arrivees(id, &etats, &centres, &[e(143, 10.0)]);
        assert_eq!(a[0], f64::INFINITY, "intact : rien à attendre");
        assert!(10.0 < a[1] && a[1] < a[2], "le plus proche du point zéro d'abord : {a:?}");
        let deux = arrivees(id, &etats, &centres, &[e(143, 10.0), e(146, 0.0)]);
        assert!(deux[1] < a[1]);
        assert_eq!(sens_du_souffle(id, &[e(143, 0.0)]), [1.0, 0.0]);
        assert_eq!(sens_du_souffle(id, &[]), [0.0, 0.0]);
    }

    #[test]
    fn un_eclair_fait_refaire_tous_les_morceaux() {
        let eclair = Eclair::new(Explosion::new(300.0, 1500.0), centre(tile_en(147)));
        let mut p = BatiPose::default();
        p.roussir(Arc::new(Traces::new(tile_en(146), &[eclair]).unwrap()));
        assert!(p.traces.is_some() && p.morceaux.iter().all(|m| m.version == 1));
    }

    #[test]
    fn degats_montres_au_passage_du_front() {
        assert_eq!(montre(BATIMENT_EFFONDRE, false, false), 0);
        assert_eq!(montre(BATIMENT_EFFONDRE, true, false), BATIMENT_EFFONDRE);
        assert_eq!(montre(BATIMENT_EVENTRE, true, true), BATIMENT_EVENTRE | batiments::BRULE);

        // Bâtiments 0 et 1 dans le morceau 0, 2 dans le morceau 1, 3 dans le 5, pas encore posé.
        let morceau = |i: usize| [0, 0, 1, 5][i];
        let mut p = BatiPose::default();
        for k in [0, 1] {
            p.morceaux[k].montre = Some(Contenu::default());
        }
        let vu = |p: &BatiPose| [0, 1, 5].map(|k| (p.morceaux[k].version, p.morceaux[k].chutes.clone()));
        p.montrer([0; 4].into_iter(), morceau);
        assert_eq!(vu(&p), [(0, vec![]), (0, vec![]), (0, vec![])]);
        let voulus = [BATIMENT_EVENTRE, BATIMENT_EFFONDRE, 0, BATIMENT_EFFONDRE];
        assert_eq!(p.montrer(voulus.into_iter(), morceau), [1], "le 3 ne se voit pas tomber");
        let attendu = [(1, vec![(1, 0)]), (0, vec![]), (1, vec![])];
        assert_eq!(vu(&p), attendu, "un effondrement à montrer ; le morceau 5 se posera déjà effondré");
        assert_eq!((p.etat(1), p.etat(2)), (BATIMENT_EFFONDRE, 0));
        // Rien de neuf : rien à refaire. La carcasse qui brûle ne s'effondre pas une seconde fois.
        p.montrer(voulus.into_iter(), morceau);
        assert_eq!(vu(&p), attendu);
        let brulee = [voulus[0], voulus[1] | batiments::BRULE, 0, voulus[3]];
        p.montrer(brulee.into_iter(), morceau);
        assert_eq!(vu(&p)[0], (2, vec![(1, 0)]));
    }

    #[test]
    fn un_monument_sait_si_son_batiment_est_effondre() {
        let (ici, voisine) = (tile_en(146), tile_en(147));
        let mut t = Terrain::default();
        assert_eq!(t.monument_effondre(ici, 7), None, "rien n'est chargé");
        let mut d = super::super::decodage::tests::decodee(voisine);
        let bats = vec![bat(5, rect(0.0, 0.0, 12.0, 12.0)), bat(7, rect(40.0, 0.0, 12.0, 12.0))];
        d.bati = Some(Bati::new(bats).avec_monuments(&[7].into()));
        t.tiles.insert(voisine, Tuile::prete(d, 0));
        assert_eq!((t.monument_effondre(ici, 7), t.monument_effondre(ici, 5)), (Some(false), None));
        let Some(Tuile::Prete { pose, .. }) = t.tiles.get_mut(&voisine) else { panic!() };
        pose.montrer([0, BATIMENT_EFFONDRE].into_iter(), |_| 0);
        assert_eq!(t.monument_effondre(ici, 7), Some(true));
    }

    /// Le mât d'un lieu est sur le toit de son bâtiment ; par terre, à sa place, s'il n'en a pas ou s'il est tombé.
    #[test]
    fn le_mat_se_plante_sur_le_batiment_du_lieu() {
        use crate::batiments::{LieuDit, Vocation};
        let id = tile_en(146);
        let affichage = crate::batiments::tests::affichage();
        let place = |local| Pos { tile: id, local };
        let pied_du_mat = |t: &Terrain, lieu| t.pied_du_mat(lieu, t.batiment_du_lieu(lieu).as_ref(), &affichage);
        let mut t = Terrain::default();
        assert_eq!(pied_du_mat(&t, place([60.0, 9.0])), None, "sa tile n'est pas chargée");
        let mut d = super::super::decodage::tests::decodee(id);
        let gare = LieuDit { vocation: Vocation::Gare, pos: [60.0, 9.0] };
        d.bati = Some(Bati::new(vec![bat(7, rect(50.0, 0.0, 30.0, 12.0))]).avec_lieux(&[], &[gare]));
        t.tiles.insert(id, Tuile::prete(d, 0));
        let sol = t.altitude(place([60.0, 9.0])).unwrap();
        let (pied, z) = pied_du_mat(&t, place([60.0, 9.0])).unwrap();
        assert!((50.0..80.0).contains(&pied.local[0]) && (0.0..12.0).contains(&pied.local[1]), "{pied:?}");
        assert!(z > sol + 4.0, "sur le toit : {z} m, le sol à {sol}");
        let ailleurs = place([-200.0, 150.0]);
        assert_eq!(pied_du_mat(&t, ailleurs).unwrap().0, ailleurs, "aucun bâtiment ne le sert");
        let debout = |t: &Terrain| t.batiment_du_lieu(place([60.0, 9.0]));
        assert!(debout(&t).is_some() && debout(&t) == debout(&t), "rien de neuf : son mât ne bouge pas");
        let Some(Tuile::Prete { pose, .. }) = t.tiles.get_mut(&id) else { panic!() };
        pose.montrer([BATIMENT_EFFONDRE].into_iter(), |_| 0);
        assert_eq!(pied_du_mat(&t, place([60.0, 9.0])), Some((place([60.0, 9.0]), sol)));
    }

    #[test]
    fn seuls_les_morceaux_dont_les_gravats_changent_se_refont() {
        let id = tile_en(146);
        let mut p = BatiPose::default();
        let mut e = Eboulis { etalement: Some(0.3), ..Eboulis::default() };
        p.degager(id, &e);
        let versions = |p: &BatiPose| [0, 1, 2].map(|k| p.morceaux[k].version);
        assert_eq!(versions(&p), [0; 3], "rien n'est effondré");
        (p.morceaux[0].gravats, p.morceaux[1].gravats) = (vec![(id, 4), (id, 5)], vec![(id, 9)]);
        assert_eq!((p.degagee((id, 4)), p.degagee((id, 7))), (Some(false), None));
        e.degagees = Arc::new([(id, beta1_common::protocol::Plages(vec![(4, 5), (7, 8)]))].into());
        p.degager(id, &e);
        assert_eq!(versions(&p), [1, 0, 0]);
        assert_eq!((p.degagee((id, 4)), p.degagee((id, 5)), p.degagee((id, 7))), (Some(true), Some(false), None));
        p.degager(id, &e);
        assert_eq!(versions(&p), [1, 0, 0], "rien de neuf");
    }

    #[test]
    fn morceaux_a_refaire_quand_leur_contenu_change() {
        let bati = Bati::new(vec![bat(1, rect(0.0, 0.0, 12.0, 12.0)), bat(2, rect(300.0, 0.0, 12.0, 12.0))]);
        let mut p = BatiPose::default();
        let a_refaire = |p: &BatiPose, loin| p.a_refaire(&bati, loin).into_iter().map(|(k, _)| k).collect::<Vec<_>>();
        assert_eq!(a_refaire(&p, false), [10, 11], "les seuls qui portent des bâtiments");
        for k in [10, 11] {
            p.morceaux[k].montre = Some(Contenu::default());
        }
        assert!(a_refaire(&p, false).is_empty());
        assert_eq!(a_refaire(&p, true), [10, 11], "passé au bâti lointain");
        p.montrer([0, 1].into_iter(), |i| batiments::morceau(&bati.bats[i]));
        assert_eq!(a_refaire(&p, false), [11]);
    }
}
