//! **Fumée au sol** des incendies (A-06), dite au joueur : jusqu'où les unités choisies y voient encore, et si elle les
//! intoxique. La loi est celle du serveur ([`beta1_common::fumee`]), depuis les cases et les bâtiments en feu reçus.
//!
//! Leur compte par maille de 250 m, refait chaque seconde ([`Foyers`]), sert aussi aux colonnes de fumée des grands
//! incendies ([`crate::panaches`]).

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;

use beta1_common::fumee::{Voile, maille, voile};
use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use beta1_common::protocol::{BATIMENT_EN_FEU, FeuTile};
use beta1_common::tempete::{Comptes, MAILLES, Tempete, compter};
use beta1_common::tile::sections::GRID;

use crate::app::StateRes;
use crate::state::ClientState;
use crate::terrain::Terrain;

/// Côté d'une maille (m).
const MAILLE: f32 = TILE_SIZE / MAILLES as f32;
/// Un bâtiment en feu fume comme autant de cases : quatre ares.
const CASES_BATIMENT: u32 = 100;
/// Temps entre deux comptes (s).
const PERIODE: f32 = 1.0;
/// Au-delà de cette visibilité (m), la fumée gêne trop peu pour en parler.
const DITE: f32 = 800.0;

/// Ce qui brûle autour de la vue, par maille, et les tempêtes de feu que cela fait.
#[derive(Resource, Debug)]
pub struct Foyers {
    /// Cases en feu de chaque maille, bâtiments compris, des tiles qui en ont.
    pub comptes: BTreeMap<TileId, Comptes>,
    tempete: Tempete,
    /// Temps depuis le dernier compte (s).
    depuis: f32,
}

impl Default for Foyers {
    fn default() -> Self {
        Foyers { comptes: BTreeMap::new(), tempete: Tempete::default(), depuis: PERIODE }
    }
}

impl Foyers {
    /// Voile de fumée de la tile `t`, par le vent réel `vent` et celui des tempêtes, comme au serveur.
    fn voile(&self, emission: f32, t: TileId, vent: [f32; 2]) -> Option<Voile> {
        let tempete = self.tempete.vent(Pos { tile: t, local: [0.0; 2] });
        voile(emission, &self.comptes, t, [vent[0] + tempete[0], vent[1] + tempete[1]])
    }

    /// Ce que la fumée fait aux unités choisies, en mots, d'après la plus enfumée : `None` si elle ne les gêne pas.
    pub fn phrase(&self, s: &ClientState, choisies: &BTreeSet<u32>) -> Option<String> {
        let c = s.catalogue.as_ref().filter(|_| !self.comptes.is_empty())?;
        let (emission, dense) = (c.feu()?.fumee, c.sante().map_or(0.0, |r| r.fumee_dense));
        let mut voiles: BTreeMap<TileId, Option<Voile>> = BTreeMap::new();
        let (mut vue, mut intoxique) = (f32::INFINITY, false);
        for u in s.unites.iter().filter(|u| choisies.contains(&u.numero)) {
            let tile = u.pos.normalized().tile;
            let v = voiles.entry(tile).or_insert_with(|| self.voile(emission, tile, s.meteo.vent_ms()));
            let Some(ici) = v.map(|v| v[maille(u.pos)]) else { continue };
            vue = vue.min(ici);
            // Un véhicule fermé protège ceux qu'il porte ; seules les personnes à pied ont une santé.
            let masque = c.unites().get(usize::from(u.genre)).is_some_and(|t| t.respirateur);
            intoxique |= u.sante.is_some() && !masque && ici < dense;
        }
        let pas = if vue < 200.0 { 10.0 } else { 50.0 };
        let suite = if intoxique { ", et elle intoxique" } else { "" };
        (vue < DITE).then(|| format!("Dans la fumée : on n'y voit qu'à {:.0} m{suite}", (vue / pas).ceil() * pas))
    }
}

/// Centre (repère de la tile) de chaque objet en feu d'une tile, et cases que couvrent ses flammes, comme au serveur.
pub(crate) fn objets(etat: &FeuTile) -> impl Iterator<Item = ([f32; 2], u32)> + '_ {
    let centre = |k: u32| [k % GRID as u32, k / GRID as u32].map(|x| (x as f32 + 0.5) * 2.0 - TILE_SIZE / 2.0);
    let aire = |r: f32| std::f32::consts::PI * r * r;
    etat.objets.iter().map(move |o| (centre(o.case), (aire(f32::from(o.rayon)) / 4.0).round() as u32))
}

/// Cases en feu de chaque maille de la tile `t`, objets et bâtiments compris.
fn comptes(t: TileId, s: &ClientState, terrain: &Terrain) -> Comptes {
    let mut n = s.feux.get(&t).map_or([0; MAILLES * MAILLES], |f| compter(&f.en_feu));
    let maille = |x: f32| (((x + TILE_SIZE / 2.0) / MAILLE) as usize).min(MAILLES - 1);
    for ([x, y], cases) in s.feux.get(&t).into_iter().flat_map(objets) {
        n[maille(y) * MAILLES + maille(x)] += cases;
    }
    if let (Some(etats), Some(bati)) = (s.feux_bati.get(&t), terrain.bati(t))
        && etats.len() == bati.bats.len()
    {
        for ([x, y], _) in bati.centres().into_iter().zip(etats.iter()).filter(|(_, e)| **e == BATIMENT_EN_FEU) {
            n[maille(y) * MAILLES + maille(x)] += CASES_BATIMENT;
        }
    }
    n
}

/// Refait le compte de ce qui brûle, chaque seconde.
pub(crate) fn suivre(etat: Res<StateRes>, terrain: Res<Terrain>, temps: Res<Time>, mut foyers: ResMut<Foyers>) {
    let s = &etat.0;
    if s.feux.is_empty() && s.feux_bati.is_empty() && foyers.comptes.is_empty() {
        return;
    }
    foyers.depuis += temps.delta_secs();
    if foyers.depuis < PERIODE {
        return;
    }
    foyers.depuis = 0.0;
    let tiles: BTreeSet<TileId> = s.feux.keys().chain(s.feux_bati.keys()).copied().collect();
    let n = tiles.into_iter().map(|t| (t, comptes(t, s, &terrain)));
    foyers.comptes = n.filter(|(_, n)| n.iter().any(|n| *n > 0)).collect();
    let regles = s.catalogue.as_ref().and_then(|c| c.feu());
    foyers.tempete = regles.map_or_else(Tempete::default, |r| Tempete::new(r, &foyers.comptes));
}

/// Suit ce qui brûle, pour la fumée.
pub struct FumeePlugin;

impl Plugin for FumeePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Foyers>().add_systems(Update, suivre);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, contenu, u};
    use beta1_common::catalogue::{Catalogue, Contenu, IdRessource, ReglesFeu, ReglesSante};
    use beta1_common::protocol::{MeteoLocale, SanteVue, UniteVue};

    /// Les règles du feu de `base`.
    pub(crate) const FEU: ReglesFeu = ReglesFeu {
        eau_batiment: 10.0,
        densite: 0.3,
        surface: 500_000.0,
        aspiration: 0.02,
        vent_max: 25.0,
        pente: 3.9,
        fumee: 0.025,
        prise: 0.1,
        vehicule: 6.0,
    };

    #[test]
    fn la_fumee_se_dit_a_qui_est_dedans() {
        let sante = ReglesSante { fumee_dense: 100.0, ..ReglesSante::uniformes(IdRessource(0), 0.5) };
        let a_pied = |n, d| UniteVue { sante: Some(SanteVue::default()), ..u(n, 0, d) };
        let mut x = Contenu { feu: Some(FEU), sante: Some(sante), ..contenu() };
        x.unites[1].respirateur = true;
        let pompier = UniteVue { genre: 1, ..a_pied(4, [0.0, 4.0]) };
        let s = ClientState {
            catalogue: Some(Catalogue::new(x).unwrap()),
            // Vent d'ouest de 5 m/s.
            meteo: MeteoLocale { vent: [10, 0], ..MeteoLocale::CALME },
            // Un fantassin, un véhicule et un pompier dans la maille qui brûle, un fantassin au vent.
            unites: vec![a_pied(1, [0.0, 0.0]), u(2, 2, [10.0, 0.0]), a_pied(3, [-300.0, 0.0]), pompier],
            ..ClientState::default()
        };
        let mut foyers = Foyers::default();
        let phrase = |f: &Foyers, n: &[u32]| f.phrase(&s, &n.iter().copied().collect());
        assert_eq!(phrase(&foyers, &[1]), None, "rien ne brûle");
        let mut n = Comptes::default();
        n[maille(BREST)] = 15_000;
        foyers.comptes.insert(BREST.tile, n);
        let dit = Some("Dans la fumée : on n'y voit qu'à 70 m".to_owned());
        assert_eq!(phrase(&foyers, &[2]), dit, "un véhicule protège les siens");
        assert_eq!(phrase(&foyers, &[4]), dit, "son appareil respiratoire aussi");
        assert_eq!(phrase(&foyers, &[1, 3]), dit.map(|t| t + ", et elle intoxique"), "la plus enfumée");
        assert_eq!(phrase(&foyers, &[3]), None, "au vent");
    }
}
