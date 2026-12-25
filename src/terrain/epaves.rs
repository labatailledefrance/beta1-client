//! Épaves des routes (B-05, SYSTEMES.md, véhicules), au décodage d'une tile : le même semis que le serveur
//! ([`beta1_common::epaves`]), donc les mêmes, au même rang. Le serveur ne dit que celles qu'on a dégagées
//! ([`suivre`]). Elles ne sont que là où le pays est tombé : ni au menu ni dans l'éditeur, où aucune partie n'est
//! ouverte.

use std::collections::BTreeMap;

use beta1_common::catalogue::ReglesEpaves;
use beta1_common::emprise::Emprise;
use beta1_common::epaves::Epave;
use beta1_common::geo::TileId;
use beta1_common::protocol::Depart;
use bevy::prelude::*;

use super::{Terrain, Tuile};
use crate::app::StateRes;
use crate::arbres::case;
use crate::state::ClientState;

/// Épaves semées dans une tile, dégagées ou non.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Semees {
    /// Par rang.
    liste: Vec<Epave>,
    /// Cases qu'elles ferment, et le rang de celle qui y est, triées.
    cases: Vec<(u32, u32)>,
}

impl Semees {
    pub(super) fn new(r: &ReglesEpaves, liste: Vec<Epave>) -> Semees {
        let emprises = (0u32..).zip(&liste).filter_map(|(rang, x)| Some((rang, x.emprise(x.modele(r)?))));
        let mut cases: Vec<(u32, u32)> =
            emprises.flat_map(|(rang, e)| e.cases().into_iter().map(move |(_, k)| (k as u32, rang))).collect();
        cases.sort_unstable();
        Semees { liste, cases }
    }
}

/// Ce que le serveur dit des épaves.
#[derive(Debug, Default)]
pub(super) struct Connues {
    /// État de départ de la partie ; `None` : aucune n'est ouverte.
    depart: Option<Depart>,
    /// Rangs des épaves dégagées, croissants, par tile.
    degagees: BTreeMap<TileId, Vec<u32>>,
    /// Version des coupures dont ils viennent.
    version: u64,
}

impl Connues {
    fn debout(&self, t: TileId, rang: u32) -> bool {
        self.degagees.get(&t).is_none_or(|d| d.binary_search(&rang).is_err())
    }

    /// Prend ce que dit l'état reçu, s'il a changé.
    fn prendre(&mut self, etat: &ClientState) {
        if self.version == etat.version_coupures && self.depart == etat.depart {
            return;
        }
        let degagees = etat.coupures.iter().filter(|(_, c)| !c.epaves_degagees.is_empty());
        self.degagees = degagees.map(|(t, c)| (*t, c.epaves_degagees.clone())).collect();
        (self.depart, self.version) = (etat.depart.clone(), etat.version_coupures);
    }
}

/// Suit les épaves dégagées et l'ouverture d'une partie.
pub(super) fn suivre(etat: Res<StateRes>, mut terrain: ResMut<Terrain>) {
    terrain.epaves.prendre(&etat.0);
}

impl Terrain {
    /// Épaves semées dans la tile `t`, si elle est chargée et que le pays y est tombé.
    fn semees(&self, t: TileId) -> Option<&Semees> {
        self.epaves.depart.as_ref().filter(|d| d.tombee(t))?;
        match self.tiles.get(&t) {
            Some(Tuile::Prete { epaves, .. }) => Some(epaves),
            _ => None,
        }
    }

    /// Épaves encore sur les routes de la tile `t`, et leur rang.
    pub(crate) fn epaves(&self, t: TileId) -> impl Iterator<Item = (u32, &Epave)> {
        let liste = self.semees(t).map_or(&[][..], |s| &s.liste);
        (0u32..).zip(liste).filter(move |(rang, _)| self.epaves.debout(t, *rang))
    }

    /// Tiles chargées où des épaves ont été semées.
    pub(crate) fn tiles_a_epaves(&self) -> impl Iterator<Item = TileId> {
        self.tiles.keys().copied().filter(|t| self.semees(*t).is_some_and(|s| !s.liste.is_empty()))
    }

    /// Une épave est sur la case `k` de la tile `t` : rien ne s'y bâtit.
    pub(crate) fn encombree(&self, t: TileId, k: usize) -> bool {
        let cases = self.semees(t).map_or(&[][..], |s| &s.cases);
        let ici = &cases[cases.partition_point(|c| (c.0 as usize) < k)..];
        ici.iter().take_while(|c| c.0 as usize == k).any(|c| self.epaves.debout(t, c.1))
    }

    /// Un déblaiement sur `e` prendrait-il une épave ? Comme au serveur : son centre est sur une des cases.
    pub(crate) fn epave_sous(&self, e: &Emprise) -> bool {
        e.cases().iter().any(|&(t, k)| self.epaves(t).any(|(_, x)| case(x.pos.local) as usize == k))
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::{IdRessource, ModeleEpave};
    use beta1_common::geo::Pos;
    use beta1_common::protocol::CoupuresTile;

    use super::super::decodage;
    use super::super::essais::tile_en;
    use super::*;

    fn regles() -> ReglesEpaves {
        let modele = ModeleEpave {
            modele: "epave-citadine".into(),
            longueur: 4.0,
            largeur: 1.75,
            hauteur: 1.3,
            poids: 1,
            pieces: 1,
            unite: None,
        };
        ReglesEpaves {
            ecart: 40.0,
            parts: [1.0; 6],
            travers: 0.1,
            largeur_min: 5.0,
            libre: 1.6,
            empiete: 1.0,
            cout: 10,
            ressource: IdRessource(0),
            modeles: vec![modele],
            remise: None,
        }
    }

    #[test]
    fn une_epave_degagee_rend_sa_place() {
        let t = tile_en(147);
        let en = |x: f32| Pos { tile: t, local: [x, 0.0] };
        let epave = |x: f32| Epave { modele: 0, pos: en(x), cap: 0, barre: false };
        let mut terrain = Terrain::default();
        let mut prete = Tuile::prete(decodage::tests::decodee(t), 0);
        let Tuile::Prete { epaves, .. } = &mut prete else { panic!("tile pas prête") };
        *epaves = Semees::new(&regles(), vec![epave(101.0), epave(201.0)]);
        terrain.tiles.insert(t, prete);
        let k = |x: f32| case([x, 0.0]) as usize;
        let rangs = |t_: &Terrain| t_.epaves(t).map(|x| x.0).collect::<Vec<u32>>();
        assert!(rangs(&terrain).is_empty() && !terrain.encombree(t, k(101.0)), "aucune partie ouverte");

        let depart = Depart { publication: "ab".into(), densite: 1.0, zones: 1, sans_zombie: Vec::new() };
        let mut etat = ClientState::default();
        (etat.depart, etat.version_coupures) = (Some(depart), 0);
        terrain.epaves.prendre(&etat);
        assert_eq!(rangs(&terrain), [0, 1]);
        assert_eq!(terrain.tiles_a_epaves().collect::<Vec<_>>(), [t]);
        assert_eq!([99.5, 101.0, 105.0].map(|x| terrain.encombree(t, k(x))), [true, true, false]);
        assert_eq!(terrain.constructible(t, k(101.0)), Some(false));
        let emprise = |x: f32| Emprise::new(en(x), 0, 8.0, 8.0);
        assert!(terrain.epave_sous(&emprise(103.0)) && !terrain.epave_sous(&emprise(110.0)));

        let c = CoupuresTile {
            tile: t,
            crateres: Vec::new(),
            ponts: Vec::new(),
            voies: Vec::new(),
            epaves_degagees: vec![0],
            barrages: Vec::new(),
        };
        (etat.coupures, etat.version_coupures) = ([(t, c)].into(), 1);
        terrain.epaves.prendre(&etat);
        assert_eq!(rangs(&terrain), [1]);
        assert_eq!(terrain.constructible(t, k(101.0)), Some(true));
        assert!(!terrain.epave_sous(&emprise(101.0)) && terrain.epave_sous(&emprise(201.0)));

        etat.depart = etat.depart.map(|d| Depart { sans_zombie: vec![t], ..d });
        terrain.epaves.prendre(&etat);
        assert!(rangs(&terrain).is_empty() && !terrain.encombree(t, k(201.0)), "tile tenue au départ");
    }
}
