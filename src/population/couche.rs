//! La population sur la carte : sa peinture en tâche de fond, et une couche par zone de projection.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use beta1_common::geo::TileId;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};

use super::Population;
use crate::chargement::Signaler;
use crate::donnees::DonneesRes;
use crate::rendu::couche::{Couche, Quad, couche, image};
use crate::rendu::{self, MatPlat};
use crate::state::StateRes;

/// Pixels de la population de chaque zone : (zone, pixels RGBA).
type PixelsZones = Vec<(u8, Vec<u8>)>;

/// Population de toutes les tiles : une couche par zone de projection.
#[derive(Resource, Default)]
pub(crate) struct CouchesPopulation {
    /// Partagée avec les peintures en tâche de fond (index national compris).
    pub(crate) population: Option<Arc<Population>>,
    pub(crate) zones: BTreeMap<u8, Couche>,
    /// (version des comptes, version des densités) de la dernière peinture posée.
    peinte: Option<(u64, u64)>,
    /// Peinture en cours, en tâche de fond, et les versions qu'elle peint.
    peinture: Option<((u64, u64), Task<PixelsZones>)>,
}

/// Repeint la population de toutes les tiles quand des comptes arrivent, ou
/// quand les tiles à densité de 50 m (qui la masquent) changent. Les pixels se
/// calculent en tâche de fond (tout l'index national : quelques dizaines de
/// millisecondes), puis sont posés ; une peinture à la fois, la suivante part
/// avec les dernières versions.
#[allow(clippy::too_many_arguments)]
pub(crate) fn peindre_population(
    mut commands: Commands,
    state: Res<StateRes>,
    quad: Res<Quad>,
    donnees: Res<DonneesRes>,
    mut signaler: MessageWriter<Signaler>,
    mut couches: ResMut<CouchesPopulation>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    if couches.population.is_none() {
        let (Some(depart), Some(index), Some(p)) = (&state.0.depart, &donnees.0.index, &donnees.0.publications) else {
            return;
        };
        if depart.publication != p.id_tiles() {
            // Pendant une mise à jour, le serveur peut jouer une autre publication que celle des données.
            signaler.write(Signaler::Erreur(format!(
                "le serveur joue la publication {}, les données sont {} : redémarrez le jeu",
                depart.publication,
                p.id_tiles()
            )));
            return;
        }
        let pop = Population::new(index.clone(), depart.clone());
        info!("population : {} zombies au départ, {} zones", pop.total_depart(), pop.etendues.len());
        couches.population = Some(Arc::new(pop));
    }
    let CouchesPopulation { population: Some(pop), zones, peinte, peinture } = &mut *couches else { return };
    // Peinture finie : posée.
    if let Some((versions, tache)) = peinture.as_mut()
        && let Some(pixels) = block_on(future::poll_once(tache))
    {
        *peinte = Some(*versions);
        *peinture = None;
        for (zone, px) in pixels {
            let Some(e) = pop.etendues.get(&zone) else { continue };
            match zones.get(&zone) {
                Some(c) => {
                    if let Some(mut img) = images.get_mut(&c.image) {
                        img.data = Some(px);
                    }
                }
                None => {
                    let h = images.add(image(e.taille[0], e.taille[1], px, true));
                    let c = couche(&mut commands, &quad, &mut mats, h, rendu::ORDRE_POPULATION);
                    zones.insert(zone, c);
                }
            }
        }
    }
    let versions = (state.0.version_comptes, state.0.version_densites);
    if peinture.is_some() || *peinte == Some(versions) {
        return;
    }
    let (pop, comptes) = (Arc::clone(pop), Arc::clone(&state.0.comptes));
    let masque: BTreeSet<TileId> = state.0.densites.keys().copied().collect();
    let tache = AsyncComputeTaskPool::get().spawn(async move {
        pop.etendues.keys().map(|&zone| (zone, pop.pixels(zone, &comptes, |t| masque.contains(&t)))).collect()
    });
    *peinture = Some((versions, tache));
}
