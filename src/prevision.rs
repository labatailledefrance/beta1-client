//! Prévision du feu de l'éclair (P-27, A-06, G-05).
//!
//! Le client refait l'allumage nucléaire du serveur ([`beta1_common::allumage`]), tile par tile,
//! en tâche de fond dès que l'explosion est annoncée (le vol de l'arme laisse 30 s) : même
//! graine, même météo, même combustible (occupation du sol de la tile), même relief grossier
//! pour la ligne de vue (tiles chargées ; ailleurs, à plat comme le serveur hors de sa zone).
//!
//! À l'éclair, toutes les cases prévues s'allument à l'écran à leur instant, partout à la fois,
//! sans attendre l'envoi du serveur : lui envoie les tiles une à une, les plus proches d'abord,
//! dans son budget, et le feu apparaissait carré par carré. Tant que l'état du serveur d'une
//! tile ne contient pas encore tout son allumage, on montre l'union des deux ; ensuite, l'état du
//! serveur seul (la propagation, les cases brûlées).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};

use beta1_common::allumage::{self, AUCUN, Allumage};
use beta1_common::geo::{Pos, TileId};
use beta1_common::nucleaire::Explosion;
use beta1_common::protocol::{FeuTile, Plages, TICKS_PER_SECOND};
use beta1_common::tile::sections::CELLS;

use crate::app::VueRes;
use crate::nucleaire::Nucleaire;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Marge au-dessus du relief le plus haut des tiles chargées (m) : la ligne de vue est suivie
/// jusqu'à ce qu'elle passe au-dessus. Plus haut que le serveur ne change rien (au-delà de son
/// relief le plus haut, rien ne coupe la vue) ; c'est le relief des tiles non chargées qu'on
/// approche ainsi.
const MARGE_RELIEF: f32 = 200.0;
/// Pas des instants montrés (s) : l'état d'une tile n'est refait qu'une fois par pas.
const PAS_MONTRE: f32 = 0.25;
/// Case qui ne prend pas.
const JAMAIS: u8 = u8::MAX;
/// Temps de fusion des états par image : le reste attend l'image suivante.
const BUDGET: std::time::Duration = std::time::Duration::from_millis(4);

/// Allumage prévu d'une tile pour une explosion.
struct Prevue {
    /// Pas ([`PAS_MONTRE`]) où chaque case prend après l'explosion ; [`JAMAIS`] sinon.
    pas: Vec<u8>,
    /// Dernier pas, et cases qui prennent.
    dernier: u8,
    n: u32,
    /// Tick du serveur à partir duquel son état contient tout cet allumage.
    complet: u64,
}

impl Prevue {
    fn new(tick: u64, cases: &[(u32, f32)]) -> Prevue {
        let mut pas = vec![JAMAIS; CELLS];
        let mut fin = 0.0f32;
        for &(k, instant) in cases {
            if let Some(p) = pas.get_mut(k as usize) {
                *p = ((instant / PAS_MONTRE).floor() as u32).min(u32::from(JAMAIS) - 1) as u8;
            }
            fin = fin.max(instant);
        }
        let dernier = pas.iter().copied().filter(|&p| p != JAMAIS).max().unwrap_or(0);
        let complet = tick + 1 + (fin * TICKS_PER_SECOND as f32).ceil() as u64;
        Prevue { pas, dernier, n: cases.len() as u32, complet }
    }
}

/// Ce qui est montré d'une tile prévue : pas et état du serveur pris en compte, état fusionné.
struct Montree {
    cle: (u64, Vec<i32>),
    etat: FeuTile,
}

/// Prévisions de l'allumage nucléaire.
#[derive(Resource, Default)]
pub struct Prevision {
    /// Allumage de chaque explosion du serveur, par tick.
    explosions: BTreeMap<u64, Arc<Allumage>>,
    /// Reliefs grossiers des tiles chargées (ligne de vue), partagés avec les tâches.
    reliefs: Arc<BTreeMap<TileId, Arc<Vec<f32>>>>,
    haut_max: f32,
    /// Calculs en cours : (tile, tick de l'explosion).
    taches: Vec<((TileId, u64), Task<Prevue>)>,
    lancees: BTreeSet<(TileId, u64)>,
    prevues: BTreeMap<TileId, Vec<(u64, Prevue)>>,
    /// État à montrer des tiles dont la prévision compte encore.
    montrees: BTreeMap<TileId, Montree>,
    /// Tiles rendues à l'état du serveur.
    rendues: BTreeSet<TileId>,
    /// Calculs en cours : début du lot, tiles lancées (journal).
    lot: Option<(std::time::Instant, usize)>,
}

impl Prevision {
    /// État du feu à montrer pour la tile `t`, tant que sa prévision compte.
    pub fn etat(&self, t: TileId) -> Option<&FeuTile> {
        self.montrees.get(&t).map(|m| &m.etat)
    }

    /// Tiles dont la prévision compte.
    pub fn tiles(&self) -> impl Iterator<Item = TileId> + '_ {
        self.montrees.keys().copied()
    }
}

/// Explosions annoncées : allumage posé ; tiles chargées dans son rayon : calcul lancé ; calculs
/// finis : prévisions rangées.
pub(crate) fn lancer(state: Res<StateRes>, vue: Res<VueRes>, terrain: Res<Terrain>, mut p: ResMut<Prevision>) {
    let p = &mut *p;
    let Some(catalogue) = state.0.catalogue.as_ref() else { return };
    for e in &state.0.nucleaires {
        if p.explosions.contains_key(&e.tick) {
            continue;
        }
        let seuils: Vec<[f32; 2]> = catalogue.combustibles().iter().map(|c| c.seuils_allumage).collect();
        let a = Allumage::new(Explosion::new(e.kt, e.hauteur), e.pos, e.graine, &seuils, e.humide, e.visibilite, e.z);
        info!("P-27 : prévision de l'allumage du tick {}, rayon {:.1} km", e.tick, a.rayon / 1000.0);
        p.explosions.insert(e.tick, Arc::new(a));
    }
    // Calculs finis.
    let mut i = 0;
    while i < p.taches.len() {
        let Some(prevue) = block_on(future::poll_once(&mut p.taches[i].1)) else {
            i += 1;
            continue;
        };
        let ((t, tick), _) = p.taches.swap_remove(i);
        p.prevues.entry(t).or_default().push((tick, prevue));
    }
    if p.taches.is_empty()
        && let Some((debut, n)) = p.lot.take()
    {
        let cases: u32 = p.prevues.values().flatten().map(|(_, x)| x.n).sum();
        info!("P-27 : allumage prévu pour {n} tiles en {:.1} s ({cases} cases en tout)", debut.elapsed().as_secs_f32());
    }
    if p.explosions.is_empty() {
        return;
    }
    // Reliefs grossiers des tiles chargées, pour la ligne de vue.
    let nouvelles: Vec<(TileId, Vec<f32>)> = terrain
        .occupations()
        .filter(|(t, ..)| !p.reliefs.contains_key(t))
        .map(|(t, sol, _)| (t, allumage::relief_grossier(|l| sol.altitude(l))))
        .collect();
    if !nouvelles.is_empty() {
        let mut r = (*p.reliefs).clone();
        for (t, v) in nouvelles {
            p.haut_max = v.iter().copied().fold(p.haut_max, f32::max);
            r.insert(t, Arc::new(v));
        }
        p.reliefs = Arc::new(r);
    }
    // Tiles chargées dans le rayon d'une explosion : les plus proches de la vue d'abord.
    let table: [u8; 16] = std::array::from_fn(|v| catalogue.combustible_de(v as u8).map_or(AUCUN, |c| c.0));
    let centre = vue.0.as_ref().map(|v| v.centre);
    let mut a_faire: Vec<(f32, TileId, u64, Arc<Vec<u8>>)> = Vec::new();
    for (t, _, occ) in terrain.occupations() {
        for (&tick, a) in &p.explosions {
            if p.lancees.contains(&(t, tick)) {
                continue;
            }
            let c = Pos { tile: t, local: [0.0, 0.0] };
            if a.pied.distance(c) > a.rayon + 750.0 {
                continue;
            }
            a_faire.push((centre.map_or(0.0, |v| v.distance(c)), t, tick, occ.clone()));
        }
    }
    a_faire.sort_by(|x, y| x.0.total_cmp(&y.0));
    let pool = AsyncComputeTaskPool::get();
    if !a_faire.is_empty() {
        let lot = p.lot.get_or_insert((std::time::Instant::now(), 0));
        lot.1 += a_faire.len();
    }
    for (_, t, tick, occ) in a_faire {
        p.lancees.insert((t, tick));
        let (a, reliefs, haut_max) = (p.explosions[&tick].clone(), p.reliefs.clone(), p.haut_max + MARGE_RELIEF);
        let tache = pool.spawn(async move {
            let comb = allumage::combustibles(&table, &occ);
            let relief = |q: Pos| {
                let q = q.normalized();
                reliefs.get(&q.tile).map_or(0.0, |r| allumage::dans_relief(r, q.local))
            };
            let cases = a.tile(t, &|k| comb.get(k as usize).copied().unwrap_or(AUCUN), &relief, haut_max);
            Prevue::new(tick, &cases)
        });
        p.taches.push(((t, tick), tache));
    }
}

/// État montré des tiles prévues : les cases prévues déjà allumées (à l'heure de l'explosion du
/// client, calée sur le serveur), unies à l'état du serveur tant qu'il ne contient pas tout. Les
/// plus proches de la vue d'abord, dans un budget de temps par image.
pub(crate) fn montrer(state: Res<StateRes>, vue: Res<VueRes>, nucleaire: Res<Nucleaire>, mut p: ResMut<Prevision>) {
    let p = &mut *p;
    // Pas atteint par chaque explosion prévue (−1 avant l'éclair).
    let pas: BTreeMap<u64, i32> = nucleaire
        .detonations
        .iter()
        .filter_map(|d| {
            let age = (nucleaire.horloge - d.debut) as f32;
            d.tick.map(|t| (t, if age < 0.0 { -1 } else { (age / PAS_MONTRE).floor() as i32 }))
        })
        .collect();
    let vide = crate::state::sans_feu(TileId { ix: 0, iy: 0 });
    let mut a_refaire: Vec<(u32, TileId, (u64, Vec<i32>))> = Vec::new();
    for (&t, prevues) in &p.prevues {
        if p.rendues.contains(&t) {
            continue;
        }
        let recu = state.0.feux_ticks.get(&t).copied().unwrap_or(0);
        if prevues.iter().all(|(_, x)| recu >= x.complet) {
            // L'état du serveur contient tout l'allumage : la prévision s'efface. Écart, pour mesurer.
            let serveur = state.0.feux.get(&t).unwrap_or(&vide);
            let n: u32 = prevues.iter().map(|(_, x)| x.n).sum();
            let absentes = (0..CELLS as u32)
                .filter(|&k| prevues.iter().any(|(_, x)| x.pas[k as usize] != JAMAIS))
                .filter(|&k| !serveur.en_feu.contient(k) && !serveur.brulees.contient(k))
                .count();
            info!(
                "P-27 : tile ({}, {}) rendue au serveur : {n} cases prévues, {absentes} absentes de son état ({} en feu, {} brûlées)",
                t.ix,
                t.iy,
                serveur.en_feu.len(),
                serveur.brulees.len()
            );
            p.rendues.insert(t);
            p.montrees.remove(&t);
            continue;
        }
        let atteints: Vec<i32> =
            prevues.iter().map(|(tick, x)| pas.get(tick).map_or(-1, |&s| s.min(i32::from(x.dernier)))).collect();
        if atteints.iter().all(|&s| s < 0) {
            p.montrees.remove(&t);
            continue;
        }
        let cle = (recu, atteints);
        if p.montrees.get(&t).is_some_and(|m| m.cle == cle) {
            continue;
        }
        let d = vue.0.as_ref().map_or(0, |v| v.centre.distance(Pos { tile: t, local: [0.0, 0.0] }) as u32);
        a_refaire.push((d, t, cle));
    }
    a_refaire.sort_by_key(|x| x.0);
    let debut = std::time::Instant::now();
    for (_, t, cle) in a_refaire {
        if debut.elapsed() > BUDGET {
            break;
        }
        let serveur = state.0.feux.get(&t).unwrap_or(&vide);
        let prevues = &p.prevues[&t];
        // Union, dans l'ordre des cases : celles du serveur, et les prévues passées qu'il n'a pas
        // vues brûler.
        let (mut en_feu, mut brulees) = (serveur.en_feu.cases().peekable(), serveur.brulees.cases().peekable());
        let mut cases = Vec::new();
        for k in 0..CELLS as u32 {
            while en_feu.next_if(|&c| c < k).is_some() {}
            while brulees.next_if(|&c| c < k).is_some() {}
            let du_serveur = en_feu.peek() == Some(&k);
            let prevue = prevues.iter().zip(&cle.1).any(|((_, x), &s)| i32::from(x.pas[k as usize]) <= s);
            if du_serveur || (prevue && brulees.peek() != Some(&k)) {
                cases.push(k);
            }
        }
        // L'eau n'arrête pas l'éclair : une case prévue brûle à l'écran, mouillée ou non.
        let etat = FeuTile { tile: t, en_feu: Plages::depuis(cases), ..serveur.clone() };
        p.montrees.insert(t, Montree { cle, etat });
    }
}
