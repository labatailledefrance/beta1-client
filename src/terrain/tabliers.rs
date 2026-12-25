//! Tabliers des ponts du génie (A-08) et des pistes sommaires (B-07) bâtis : ce qui passe dessus est porté au-dessus de
//! l'eau, ou de la terre. Le client les relève
//! des constructions ([`crate::constructions::ponts`]) et les donne au terrain ([`TabliersReleves`]) ; tout ce qui
//! demande l'altitude du sol les trouve là.

use std::collections::{BTreeSet, HashMap};

use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};
use bevy::prelude::*;

use super::Terrain;

/// Le dessus d'un pont, ou d'un tronçon de piste : un plan le long de son axe, et une rampe à chaque bout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tablier {
    /// Son emprise.
    pub emprise: Emprise,
    /// Altitude de sa base au centre (m), et ce qu'elle monte par mètre vers l'avant.
    pub base: f32,
    pub pente: f32,
    /// Hauteur du tablier au-dessus de sa base (m).
    pub hauteur: f32,
    /// Longueur de ses rampes (m) ; 0 : aucune.
    pub rampe: f32,
}

impl Tablier {
    /// Altitude du dessus en `p` (m) ; `None` à côté.
    pub fn altitude(&self, p: Pos) -> Option<f32> {
        let [long, travers] = self.emprise.repere(p);
        let au_bout = self.emprise.demi[0] - long.abs();
        if au_bout < 0.0 || travers.abs() > self.emprise.demi[1] {
            return None;
        }
        let monte = if au_bout < self.rampe { au_bout / self.rampe } else { 1.0 };
        Some(self.base + self.pente * long + self.hauteur * monte)
    }
}

/// Tous les tabliers autour de la vue, qui remplacent ceux d'avant.
#[derive(Message, Debug, Clone)]
pub struct TabliersReleves(pub Vec<Tablier>);

/// Tabliers, par tile que touche leur emprise.
#[derive(Default)]
pub(super) struct Tabliers(HashMap<TileId, Vec<Tablier>>);

impl Tabliers {
    /// Altitude du plus haut des tabliers en `p` ; `None` : il n'y en a pas.
    pub(super) fn altitude(&self, p: Pos) -> Option<f32> {
        self.0.get(&p.tile)?.iter().filter_map(|t| t.altitude(p)).reduce(f32::max)
    }
}

impl From<&[Tablier]> for Tabliers {
    fn from(liste: &[Tablier]) -> Tabliers {
        let mut tabliers: HashMap<TileId, Vec<Tablier>> = HashMap::new();
        for t in liste {
            let tiles: BTreeSet<TileId> = t.emprise.cases().into_iter().map(|(tile, _)| tile).collect();
            for tile in tiles {
                tabliers.entry(tile).or_default().push(*t);
            }
        }
        Tabliers(tabliers)
    }
}

/// Prend les derniers tabliers relevés.
pub(super) fn prendre(mut releves: MessageReader<TabliersReleves>, mut terrain: ResMut<Terrain>) {
    if let Some(r) = releves.read().last() {
        terrain.tabliers = r.0.as_slice().into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_monte_la_rampe_puis_on_suit_le_tablier() {
        let ici = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [490.0, 0.0] };
        // D'une rive à 10 m à l'autre, à 12,6 m, par-dessus le bord de la tile.
        let emprise = Emprise::new(ici, 0, 26.0, 4.0);
        let t = Tablier { emprise, base: 11.3, pente: 0.1, hauteur: 1.0, rampe: 4.0 };
        let tabliers = Tabliers::from(&[t][..]);
        let h = |x: f32, y: f32| tabliers.altitude(ici.offset([x, y]).normalized());
        let pres = |x: f32, attendu: f32| assert!((h(x, 0.0).unwrap() - attendu).abs() < 1e-3, "{x} : {:?}", h(x, 0.0));
        pres(0.0, 12.3);
        pres(-13.0, 10.0);
        pres(-11.0, 10.2 + 0.5);
        pres(12.0, 12.5 + 0.25);
        assert_eq!((h(0.0, 2.5), h(14.0, 0.0)), (None, None), "à côté");
    }
}
