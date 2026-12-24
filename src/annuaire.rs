//! Annuaire des marées et phases de la lune (A-11), en logique pure : astronomiques, elles se
//! prévoient des semaines à l'avance. On y choisit le jour et l'heure d'un débarquement : une basse
//! mer de grand marnage découvre la grève, une nuit sans lune cache la troupe, et l'aveugle aussi.

use beta1_common::astres::{self, Lune};
use beta1_common::geo::{Pos, TileId};
use beta1_common::geodesie;
use beta1_common::marees::{Constantes, Marees};

use crate::ciel;

/// Jours de l'annuaire : d'une vive-eau à la suivante.
pub const JOURS: usize = 15;
/// Distance (m) au-delà de laquelle un point n'a plus de côte à lui.
pub const PORTEE: f32 = 50_000.0;
/// Un jour et demi (ms) : de minuit au milieu du lendemain, même quand l'heure change.
const JOUR_ET_DEMI: i64 = 36 * 3_600_000;

/// Une pleine ou une basse mer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Etale {
    /// Instant (ms UTC).
    pub quand: i64,
    /// Hauteur au-dessus des plus basses mers prédites (m), comme dans un annuaire marin.
    pub hauteur: f32,
    /// Pleine mer ; sinon, basse mer.
    pub pleine: bool,
}

/// Un jour de l'annuaire.
#[derive(Debug, Clone, PartialEq)]
pub struct Jour {
    /// Minuit, heure légale (ms UTC).
    pub debut: i64,
    /// Pleines et basses mers, dans l'ordre.
    pub etales: Vec<Etale>,
    /// Lune à midi.
    pub lune: Lune,
}

impl Jour {
    /// Écart entre la plus haute et la plus basse mer du jour (m).
    pub fn marnage(&self) -> f32 {
        let (bas, haut) = self
            .etales
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(b, h), e| (b.min(e.hauteur), h.max(e.hauteur)));
        (haut - bas).max(0.0)
    }
}

/// Annuaire d'une côte.
#[derive(Debug, Clone, PartialEq)]
pub struct Annuaire {
    /// Tile côtière.
    pub tile: TileId,
    /// Distance du point demandé à son centre (m).
    pub distance: f32,
    /// Jours, à partir de celui de la demande.
    pub jours: Vec<Jour>,
}

/// Tile côtière la plus proche de `p`, dans son territoire et à moins de [`PORTEE`] : (constantes,
/// distance à son centre en m).
fn cote(marees: &Marees, p: Pos) -> Option<(&Constantes, f32)> {
    marees
        .tiles()
        .iter()
        .filter(|c| c.tile.zone() == p.tile.zone())
        .map(|c| (c, Pos { tile: c.tile, local: [0.0; 2] }.distance(p)))
        .filter(|x| x.1 <= PORTEE)
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

impl Annuaire {
    /// Annuaire de la côte la plus proche de `p`, à partir du jour légal de `ms` (ms UTC) ; `None`
    /// loin de toute côte.
    pub fn de(marees: &Marees, p: Pos, ms: i64) -> Option<Annuaire> {
        let (c, distance) = cote(marees, p)?;
        let zone = c.tile.zone();
        let g = geodesie::geo_de(Pos { tile: c.tile, local: [0.0; 2] })?;
        let mut minuits = vec![ciel::a_l_heure(zone, ms, 0.0)];
        for k in 0..JOURS {
            minuits.push(ciel::a_l_heure(zone, minuits[k] + JOUR_ET_DEMI, 0.0));
        }
        let zero = f64::from(i32::from(c.niveau_moyen) + i32::from(c.plus_basse)) / 100.0;
        let etales: Vec<Etale> = marees
            .extremes(c.tile, minuits[0], minuits[JOURS])
            .into_iter()
            .map(|(quand, h, pleine)| Etale { quand, hauteur: (h - zero) as f32, pleine })
            .collect();
        let jours = minuits
            .windows(2)
            .map(|w| Jour {
                debut: w[0],
                etales: etales.iter().filter(|e| (w[0]..w[1]).contains(&e.quand)).copied().collect(),
                lune: astres::lune(w[0] + (w[1] - w[0]) / 2, g),
            })
            .collect();
        Some(Annuaire { tile: c.tile, distance, jours })
    }

    /// Rang du jour de plus grand marnage : la vive-eau.
    pub fn vive_eau(&self) -> Option<usize> {
        (0..self.jours.len()).max_by(|&a, &b| self.jours[a].marnage().total_cmp(&self.jours[b].marnage()))
    }
}

/// Phase de la lune : « pleine lune », « croissante, 34 % ».
pub fn phase(l: &Lune) -> String {
    let part = (l.eclairee * 100.0).round() as u32;
    match part {
        0..=2 => "nouvelle lune".to_owned(),
        98.. => "pleine lune".to_owned(),
        _ if l.croissante => format!("croissante, {part} %"),
        _ => format!("décroissante, {part} %"),
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::astres::Astre;
    use beta1_common::marees::onde_par_nom;

    use super::*;

    /// Midi, un 9 décembre.
    const MS: i64 = 1_796_817_600_000;
    /// Au large de Brest.
    const COTE: TileId = TileId { ix: 146, iy: 6837 };

    /// Deux ondes, M2 et S2 : une vive-eau toutes les deux semaines environ.
    fn marees() -> Marees {
        let onde = |n: &str| onde_par_nom(n).unwrap() as u8;
        let c = |tile| Constantes {
            tile,
            niveau_moyen: 50,
            plus_haute: 280,
            plus_basse: -280,
            ondes: vec![(2000, 0), (800, 0)],
        };
        let loin = TileId { ix: COTE.ix + 20, iy: COTE.iy };
        Marees::new(vec![onde("M2"), onde("S2")], vec![c(COTE), c(loin)]).unwrap()
    }

    #[test]
    fn quinze_jours_de_marees() {
        let ici = Pos { tile: TileId { ix: COTE.ix - 3, iy: COTE.iy }, local: [0.0; 2] };
        let a = Annuaire::de(&marees(), ici, MS).unwrap();
        assert_eq!((a.tile, a.jours.len()), (COTE, JOURS));
        assert!((a.distance - 3000.0).abs() < 1.0);
        assert!(a.jours[0].debut <= MS && MS < a.jours[1].debut, "le premier jour est celui de la demande");
        for j in &a.jours {
            // Deux pleines et deux basses mers par jour, à une près ; elles alternent.
            assert!((3..=5).contains(&j.etales.len()), "{j:?}");
            assert!(j.etales.windows(2).all(|w| w[0].pleine != w[1].pleine && w[0].quand < w[1].quand));
            assert!(j.etales.iter().all(|e| (-0.1..=5.7).contains(&e.hauteur)), "{j:?}");
        }
        // De la morte-eau (M2 − S2) à la vive-eau (M2 + S2).
        let marnages: Vec<f32> = a.jours.iter().map(Jour::marnage).collect();
        let vive = a.vive_eau().unwrap();
        assert!(marnages[vive] > 5.0, "{marnages:?}");
        assert!(marnages.iter().any(|&m| m < 3.0), "{marnages:?}");
    }

    #[test]
    fn pas_de_maree_loin_des_cotes() {
        let loin = Pos { tile: TileId { ix: COTE.ix + 200, iy: COTE.iy }, local: [0.0; 2] };
        assert_eq!(Annuaire::de(&marees(), loin, MS), None);
    }

    #[test]
    fn phases_de_la_lune() {
        let l = |eclairee, croissante| Lune { astre: Astre { azimut: 0.0, hauteur: 0.0 }, eclairee, croissante };
        assert_eq!(phase(&l(0.01, true)), "nouvelle lune");
        assert_eq!(phase(&l(0.34, true)), "croissante, 34 %");
        assert_eq!(phase(&l(0.5, false)), "décroissante, 50 %");
        assert_eq!(phase(&l(0.99, false)), "pleine lune");
    }
}
