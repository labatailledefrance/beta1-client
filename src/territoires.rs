//! Territoires : une vue par zone de projection (C-01, C-02), en logique pure.
//!
//! Chaque zone de projection a ses propres coordonnées (Lambert-93 pour la
//! métropole, UTM ailleurs) : une distance entre deux zones n'a pas de sens.
//! Le joueur passe donc d'un territoire à l'autre d'un geste (liste à l'écran,
//! touches 1 à 6), comme on change de carte dans un atlas, au lieu de
//! traverser l'océan à la molette.

use std::collections::BTreeMap;

use beta1_common::geo::Pos;

use crate::population::Etendue;

/// Nom affiché de chaque zone (ordre de `beta1_common::geo::ZONES`).
pub const NOMS: [&str; 6] = ["Métropole", "Antilles", "Guyane", "La Réunion", "Mayotte", "Saint-Pierre-et-Miquelon"];

/// Marge autour d'un territoire cadré (part de la fenêtre).
const MARGE: f32 = 1.1;

/// Un territoire à cadrer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Territoire {
    /// Zone de projection.
    pub zone: u8,
    /// Nom affiché.
    pub nom: &'static str,
    /// Centre de ses tiles.
    pub centre: Pos,
    /// Taille de ses tiles (km).
    pub taille: [u32; 2],
}

impl Territoire {
    /// Échelle (m par pixel) qui fait tenir le territoire dans une fenêtre de `fenetre` pixels.
    pub fn echelle(&self, fenetre: [f32; 2]) -> f32 {
        let [l, h] = [fenetre[0].max(1.0), fenetre[1].max(1.0)];
        (self.taille[0] as f32 * 1000.0 / l).max(self.taille[1] as f32 * 1000.0 / h) * MARGE
    }
}

/// Territoires des zones présentes dans l'index, dans l'ordre des zones.
pub fn territoires(etendues: &BTreeMap<u8, Etendue>) -> Vec<Territoire> {
    etendues
        .iter()
        .filter_map(|(&zone, e)| {
            let nom = NOMS.get(zone as usize)?;
            Some(Territoire { zone, nom, centre: e.centre(), taille: e.taille })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    #[test]
    fn cadrage() {
        let mut e = BTreeMap::new();
        e.insert(0, Etendue { sud_ouest: TileId { ix: 60, iy: 6040 }, taille: [1200, 1060] });
        let g = TileId::from_zone(1, 480, 1600).unwrap_or(TileId { ix: 0, iy: 0 });
        e.insert(1, Etendue { sud_ouest: g, taille: [260, 300] });
        let t = territoires(&e);
        assert_eq!(t.iter().map(|t| t.nom).collect::<Vec<_>>(), ["Métropole", "Antilles"]);
        assert_eq!(t[1].centre.tile.zone(), 1);
        // 1 200 km dans 1 200 pixels de large, 1 060 km dans 800 de haut : la hauteur décide.
        let s = t[0].echelle([1200.0, 800.0]);
        assert!((s - 1060.0 * 1000.0 / 800.0 * 1.1).abs() < 1.0, "{s}");
    }
}
