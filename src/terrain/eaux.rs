//! Où la mer va dans chaque tile : son étendue la plus grande, que [`crate::mer`] couvre d'une surface plate et que le relief
//! perce ; et ses nappes au grain de 100 m, que le miroir (`crate::reflets`) ne dépasse pas.
//!
//! Analogie : une liste d'autorisation. L'altitude dit s'il y a de l'eau ici ; l'étendue, si la mer a le droit d'y venir : un
//! polder plus bas qu'elle, derrière sa digue, reste au sec.

use std::sync::Arc;

use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use beta1_common::tile::codes::{OCC_FOREIGN, OCC_SALT, OCC_SEA};

use super::{Terrain, Tuile};
use crate::relief::{self, MER, Sol};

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

/// Carreaux du relief ([`relief::PAS`]) d'une tile par côté.
const CARREAUX: usize = relief::COTE - 1;
/// De combien de carreaux l'étendue déborde sur la terre : la surface y passe sous le relief, qui en dessine le bord.
const DEBORD: usize = 3;

/// L'occupation `o` d'une case dit que c'est la mer, ou une eau salée qui la rejoint.
fn mer(o: u8) -> bool {
    o != OCC_FOREIGN && o & (OCC_SEA | OCC_SALT) != 0
}

/// Carreaux d'une tile où la mer peut venir, à la plus haute : un bit chacun, ligne par ligne depuis le sud-ouest.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Etendue(Box<[u64]>);

impl Etendue {
    /// D'après l'occupation du sol (absente : la mer partout) et l'estran de la tile.
    pub(crate) fn new(occupation: Option<&[u8]>, estran: &[(u32, i32)]) -> Etendue {
        let Some(o) = occupation else { return Etendue::pleine() };
        let mut mouilles = vec![false; CARREAUX * CARREAUX];
        let cases = o.iter().enumerate().filter(|(_, o)| mer(**o)).map(|(k, _)| k);
        for k in cases.chain(estran.iter().map(|e| e.0 as usize)) {
            mouilles[k / 500 / 2 * CARREAUX + k % 500 / 2] = true;
        }
        // Dilatation séparable : lignes, puis colonnes.
        let autour = |k: usize| k.saturating_sub(DEBORD)..=(k + DEBORD).min(CARREAUX - 1);
        let lignes: Vec<bool> = (0..CARREAUX * CARREAUX)
            .map(|k| autour(k % CARREAUX).any(|i| mouilles[k / CARREAUX * CARREAUX + i]))
            .collect();
        let mut bits = vec![0u64; (CARREAUX * CARREAUX).div_ceil(64)];
        for k in 0..CARREAUX * CARREAUX {
            if autour(k / CARREAUX).any(|j| lignes[j * CARREAUX + k % CARREAUX]) {
                bits[k >> 6] |= 1 << (k & 63);
            }
        }
        Etendue(bits.into())
    }

    /// La mer partout.
    pub(crate) fn pleine() -> Etendue {
        Etendue(vec![u64::MAX; (CARREAUX * CARREAUX).div_ceil(64)].into())
    }

    /// La mer n'y vient jamais.
    fn vide(&self) -> bool {
        self.0.iter().all(|m| *m == 0)
    }

    /// Elle vient au point `l` de la tile (m depuis son centre).
    fn en(&self, l: [f32; 2]) -> bool {
        let [i, j] = l.map(|x| (((x + TILE_SIZE / 2.0) / relief::PAS).max(0.0) as usize).min(CARREAUX - 1));
        self.couvre(1, (i, j))
    }

    /// Elle touche le carreau (colonne, ligne) d'un maillage dont un carreau fait `saut` nœuds de côté.
    pub(crate) fn couvre(&self, saut: usize, (i, j): (usize, usize)) -> bool {
        let a = |k: usize| self.0[k >> 6] >> (k & 63) & 1 == 1;
        (j * saut..(j + 1) * saut).any(|j| (i * saut..(i + 1) * saut).any(|i| a(j * CARREAUX + i)))
    }
}

/// Une tile où la mer vient, dont le relief est dessiné : de quoi en mailler la surface au même détail.
#[derive(Clone)]
pub(crate) struct Cotiere {
    pub tile: TileId,
    pub niveau: u8,
    pub sol: Arc<Sol>,
    pub etendue: Arc<Etendue>,
}

impl Eaux {
    /// D'après l'occupation du sol (absente : la mer partout) et l'estran de la tile.
    pub(super) fn new(occupation: Option<&[u8]>, estran: &[(u32, i32)]) -> Eaux {
        let Some(o) = occupation else { return Eaux(u128::MAX >> (128 - BLOCS * BLOCS)) };
        let bloc = |k: usize| 1u128 << (k % 500 / CASES + BLOCS * (k / 500 / CASES).min(BLOCS - 1));
        let cases = o.iter().enumerate().filter(|(_, o)| mer(**o)).map(|(k, _)| k);
        Eaux(cases.chain(estran.iter().map(|e| e.0 as usize)).fold(0, |bits, k| bits | bloc(k)))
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

    /// La tile `t` n'a aucune donnée : la mer partout.
    pub(crate) fn au_large(&self, t: TileId) -> bool {
        matches!(self.tiles.get(&t), Some(Tuile::Absente))
    }

    /// Tiles où la mer vient et dont le relief est dessiné.
    pub(crate) fn cotieres(&self) -> impl Iterator<Item = Cotiere> + '_ {
        self.tiles.iter().filter_map(|(tile, t)| match t {
            Tuile::Prete { niveau: Some(n), sol, etendue: Some(e), .. } => {
                Some(Cotiere { tile: *tile, niveau: *n, sol: sol.clone(), etendue: e.clone() })
            }
            _ => None,
        })
    }

    /// `p` est dans la mer, à la marée du moment ; `None` tant que sa tile n'est pas chargée.
    pub(crate) fn en_mer(&self, p: Pos) -> Option<bool> {
        match self.tiles.get(&p.tile)? {
            Tuile::Absente => Some(true),
            Tuile::Prete { etendue, .. } => {
                Some(etendue.as_ref().is_some_and(|e| e.en(p.local)) && self.fond(p)? < self.niveau_mer())
            }
            Tuile::Demandee => None,
        }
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

/// L'étendue de la mer dans une tile ; `None` si elle n'y vient pas.
pub(super) fn etendue(occupation: Option<&[u8]>, estran: &[(u32, i32)]) -> Option<Arc<Etendue>> {
    Some(Etendue::new(occupation, estran)).filter(|e| !e.vide()).map(Arc::new)
}

#[cfg(test)]
mod tests {
    use beta1_common::tile::codes::OCC_WATER;

    use super::*;

    #[test]
    fn la_mer_et_l_estran_font_des_blocs() {
        let mut occupation = vec![0; 500 * 500];
        let eaux = |o: &[u8], estran: &[(u32, i32)]| Eaux::new(Some(o), estran);
        assert_eq!(eaux(&occupation, &[]), Eaux::default());
        occupation[0] = OCC_SEA;
        // La dernière case, en haut à droite, se découvre à basse mer.
        let coins = eaux(&occupation, &[(499 * 500 + 499, 120)]);
        assert_eq!(coins.blocs().collect::<Vec<_>>(), [[-450.0, -450.0], [450.0, 450.0]]);
        occupation[0] = OCC_WATER;
        assert_eq!(eaux(&occupation, &[]), Eaux::default(), "l'eau douce n'est pas à l'altitude du miroir");
        assert_eq!(Eaux::new(None, &[]).blocs().count(), 100);
    }

    #[test]
    fn l_etendue_deborde_de_la_mer_et_d_elle_seule() {
        let mut occupation = vec![0; 500 * 500];
        assert!(etendue(Some(&occupation), &[]).is_none());
        // Une case de mer au milieu, une d'estran au bord est.
        occupation[250 * 500 + 200] = OCC_SEA;
        let e = etendue(Some(&occupation), &[(100 * 500 + 499, 50)]).unwrap();
        let fins = (0..CARREAUX * CARREAUX).filter(|k| e.couvre(1, (k % CARREAUX, k / CARREAUX))).count();
        assert_eq!(fins, 7 * 7 + 4 * 7);
        // Au même endroit, en mètres : (200, 250) est à (−99, 1) du centre.
        assert!(e.en([-99.0, 1.0]) && e.en([-99.0 + 12.0, 1.0]) && !e.en([-99.0 + 18.0, 1.0]));
        assert!(e.en([499.9, -299.0]) && !e.en([-499.9, -299.0]));
        // Un carreau plus large en est dès que l'étendue le touche.
        assert!(e.couvre(5, (20, 25)) && e.couvre(CARREAUX, (0, 0)) && !e.couvre(10, (0, 0)));
        assert!(Etendue::pleine().couvre(1, (249, 249)) && Etendue::new(None, &[]) == Etendue::pleine());
    }
}
