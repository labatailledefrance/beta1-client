//! Où la mer se voit : ses nappes dans chaque tile, au grain de 100 m, que le miroir (`crate::reflets`) ne dépasse pas.

use beta1_common::geo::{Pos, TileId};

use super::{Terrain, Tuile};
use crate::relief::{self, MER, Sol};
use crate::sol::classe;

/// Blocs d'une tile par côté, et cases de 2 m d'un bloc par côté.
const BLOCS: usize = 10;
const CASES: usize = 500 / BLOCS;
/// Tiles autour du point visé dont l'eau compte ; plus loin, elle se perd dans la brume.
const LOIN: i32 = 8;
/// Tiles autour du point visé dont l'eau se lit bloc par bloc ; plus loin, une tile qui en a en est pleine.
const PRES: i32 = 2;

/// Blocs d'une tile qui portent de la mer, estran compris : bit `i + 10 j`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Eaux(u128);

impl Eaux {
    pub(super) fn new(classes: &[u8], estran: &[(u32, i32)]) -> Eaux {
        let bloc = |k: usize| 1u128 << (k % 500 / CASES + BLOCS * (k / 500 / CASES).min(BLOCS - 1));
        let mer = classes.iter().enumerate().filter(|(_, c)| **c == classe::MER).map(|(k, _)| k);
        Eaux(mer.chain(estran.iter().map(|e| e.0 as usize)).fold(0, |bits, k| bits | bloc(k)))
    }

    /// Centres de ses blocs (m, repère de la tile).
    fn blocs(self) -> impl Iterator<Item = [f32; 2]> {
        let cote = CASES as f32 * 2.0;
        (0..BLOCS * BLOCS)
            .filter(move |k| self.0 >> k & 1 == 1)
            .map(move |k| [k % BLOCS, k / BLOCS].map(|i| (i as f32 + 0.5) * cote - 500.0))
    }
}

/// La pleine mer d'une tile, plus basse que la pente de son rivage.
#[derive(Clone, Copy)]
pub(crate) enum PleineMer<'a> {
    /// Sa tile n'est pas encore là.
    Inconnue,
    /// Aucune donnée : la mer partout.
    Partout,
    Selon(&'a Sol),
}

impl PleineMer<'_> {
    /// Laquelle des trois.
    pub(crate) fn genre(self) -> u8 {
        match self {
            PleineMer::Inconnue => 0,
            PleineMer::Partout => 1,
            PleineMer::Selon(_) => 2,
        }
    }

    /// Au nœud (`i`, `j`) de la grille du relief, à [`relief::PAS`] m.
    pub(crate) fn en(self, i: usize, j: usize) -> bool {
        match self {
            PleineMer::Inconnue => false,
            PleineMer::Partout => true,
            PleineMer::Selon(sol) => sol.alt[j * relief::COTE + i] <= MER,
        }
    }
}

impl Terrain {
    /// Où la tile `t` est en pleine mer.
    pub(crate) fn pleine_mer(&self, t: TileId) -> PleineMer<'_> {
        match self.tiles.get(&t) {
            Some(Tuile::Absente) => PleineMer::Partout,
            Some(Tuile::Prete { sol, .. }) => PleineMer::Selon(sol),
            Some(Tuile::Demandee) | None => PleineMer::Inconnue,
        }
    }

    /// Le relief de la tile `t` est dessiné.
    pub(crate) fn dessine(&self, t: TileId) -> bool {
        matches!(self.tiles.get(&t), Some(Tuile::Prete { entite: Some(_), .. }))
    }

    /// Nappes de mer autour de la tile `t` : centre, demi-côté (m).
    pub(crate) fn nappes(&self, t: TileId) -> impl Iterator<Item = (Pos, f32)> {
        let autour = move |n: i32| (-n..=n).flat_map(move |x| (-n..=n).map(move |y| (x, y)));
        autour(LOIN).flat_map(move |(x, y)| {
            let tile = TileId { ix: t.ix + x, iy: t.iy + y };
            let (entiere, eaux) = match self.tiles.get(&tile) {
                Some(Tuile::Absente) => (true, Eaux::default()),
                Some(Tuile::Prete { eaux, .. }) if x.abs().max(y.abs()) > PRES => (eaux.0 != 0, Eaux::default()),
                Some(Tuile::Prete { eaux, .. }) => (false, *eaux),
                Some(Tuile::Demandee) | None => (false, Eaux::default()),
            };
            let entiere = entiere.then_some(([0.0; 2], 500.0));
            let blocs = eaux.blocs().map(|c| (c, CASES as f32));
            entiere.into_iter().chain(blocs).map(move |(local, demi)| (Pos { tile, local }, demi))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_mer_et_l_estran_font_des_blocs() {
        let mut classes = vec![classe::PRAIRIE; 500 * 500];
        assert_eq!(Eaux::new(&classes, &[]), Eaux::default());
        classes[0] = classe::MER;
        // La dernière case, en haut à droite, se découvre à basse mer.
        let eaux = Eaux::new(&classes, &[(499 * 500 + 499, 120)]);
        assert_eq!(eaux.blocs().collect::<Vec<_>>(), [[-450.0, -450.0], [450.0, 450.0]]);
        classes[0] = classe::EAU;
        assert_eq!(Eaux::new(&classes, &[]), Eaux::default(), "l'eau douce n'est pas à l'altitude du miroir");
    }
}
