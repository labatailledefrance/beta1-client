//! Tabliers bâtis ([`crate::tabliers`]), donnés au terrain : le client les relève des constructions
//! ([`crate::constructions::ponts`]) et les lui envoie ([`TabliersReleves`]) ; tout ce qui demande l'altitude du sol les
//! trouve là, et le relief est aplani sous les plaques ([`crate::crateres`]).

use std::collections::BTreeSet;

use beta1_common::geo::{Pos, TileId};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use super::Terrain;
use crate::tabliers::Tablier;

/// Tous les tabliers autour de la vue, qui remplacent ceux d'avant.
#[derive(Message, Debug, Clone)]
pub struct TabliersReleves(pub Vec<Tablier>);

/// Tabliers, par tile que touche leur emprise, et les plaques au sol.
#[derive(Default)]
pub(super) struct Tabliers {
    tiles: HashMap<TileId, Vec<Tablier>>,
    pub(super) plaques: Vec<Tablier>,
    /// Combien de relevés ont été pris : le relief aplani dessous date de l'un d'eux.
    pub(super) version: u64,
}

impl Tabliers {
    /// Ce sur quoi on marche en `p` (m), au-dessus du sol à `sol` : le plus haut des tabliers, ou la berge si elle est plus
    /// haute que le pont.
    pub(super) fn dessus(&self, p: Pos, sol: f32) -> f32 {
        let ici = self.tiles.get(&p.tile).into_iter().flatten().filter_map(|t| Some((t.altitude(p)?, t.au_sol)));
        match ici.max_by(|a, b| a.0.total_cmp(&b.0)) {
            Some((z, true)) => z,
            Some((z, false)) => z.max(sol),
            None => sol,
        }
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
        let plaques = liste.iter().filter(|t| t.au_sol).copied().collect();
        Tabliers { tiles: tabliers, plaques, version: 0 }
    }
}

/// Prend les derniers tabliers relevés.
pub(super) fn prendre(mut releves: MessageReader<TabliersReleves>, mut terrain: ResMut<Terrain>) {
    if let Some(r) = releves.read().last() {
        let version = terrain.tabliers.version + 1;
        terrain.tabliers = Tabliers { version, ..Tabliers::from(r.0.as_slice()) };
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::emprise::Emprise;

    use super::*;

    #[test]
    fn on_monte_la_rampe_puis_on_suit_le_tablier() {
        let ici = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [490.0, 0.0] };
        // D'une rive à 10 m à l'autre, à 12,6 m, par-dessus le bord de la tile.
        let emprise = Emprise::new(ici, 0, 26.0, 4.0);
        let t = Tablier { emprise, base: 11.3, pente: 0.1, hauteur: 1.0, rampe: 4.0, au_sol: false };
        let tabliers = Tabliers::from(&[t][..]);
        let h = |x: f32, y: f32| tabliers.dessus(ici.offset([x, y]), 3.0);
        let pres = |x: f32, attendu: f32| assert!((h(x, 0.0) - attendu).abs() < 1e-3, "{x} : {}", h(x, 0.0));
        pres(0.0, 12.3);
        pres(-13.0, 10.0);
        pres(-11.0, 10.2 + 0.5);
        pres(12.0, 12.5 + 0.25);
        assert_eq!((h(0.0, 2.5), h(14.0, 0.0)), (3.0, 3.0), "à côté");
        assert_eq!(tabliers.dessus(ici, 20.0), 20.0, "une berge plus haute");
        assert!(tabliers.plaques.is_empty(), "le sol reste ce qu'il est sous un pont");
    }

    #[test]
    fn une_bosse_sous_une_plaque_ne_porte_personne() {
        let ici = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };
        let emprise = Emprise::new(ici, 0, 60.0, 30.0);
        let t = Tablier { emprise, base: 10.0, pente: 0.0, hauteur: 0.5, rampe: 0.0, au_sol: true };
        let tabliers = Tabliers::from(&[t][..]);
        assert_eq!((tabliers.dessus(ici, 11.0), tabliers.plaques.len()), (10.5, 1));
    }
}
