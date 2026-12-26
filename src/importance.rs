//! Quels lieux montrer de loin (C-02), en logique pure : comme une carte routière n'écrit plus que les grandes villes quand
//! on s'éloigne, un lieu ne se voit que s'il est à quelques pixels de tout autre plus important de sa catégorie.
//!
//! Le plus important : celui dont le type demande la plus forte garnison (un grand port avant un port de pêche), puis celui
//! qui a le plus d'habitants autour (l'hôpital d'une grande ville avant celui d'un canton). Rien n'est écrit à la main : le
//! catalogue et l'index national le disent. L'[écart](ecarts) d'un lieu se calcule une fois, au chargement ; le comparer à
//! l'échelle ne coûte rien.

use std::cmp::Reverse;
use std::collections::HashMap;

use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use beta1_common::index::NationalIndex;
use beta1_common::lieux::Lieux;

/// Côté d'une case des habitants (tiles) : ceux d'un lieu sont dans la sienne et ses huit voisines.
const ENVIRONS: i32 = 4;
/// Côté d'une case où l'on cherche un voisin (tiles).
const MAILLE: i32 = 10;
/// Cases fouillées autour d'un lieu : plus loin, il n'a pas de voisin.
const CASES: i32 = 30;

/// Habitants de 2030, en grandes cases.
#[derive(Debug, Clone, Default)]
pub struct Habitants(HashMap<(i32, i32), u32>);

/// Case de côté `cote` où est la tile `t`.
fn case(t: TileId, cote: i32) -> (i32, i32) {
    (t.ix.div_euclid(cote), t.iy.div_euclid(cote))
}

impl Habitants {
    /// Ceux de l'index national.
    pub fn new(index: &NationalIndex) -> Habitants {
        let mut v = HashMap::new();
        for t in index.tiles().iter().filter(|t| t.inhabitants > 0) {
            *v.entry(case(t.tile, ENVIRONS)).or_default() += t.inhabitants;
        }
        Habitants(v)
    }

    /// Ceux des environs de `p`.
    pub fn autour(&self, p: Pos) -> u32 {
        let (x, y) = case(p.tile, ENVIRONS);
        let cases = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)));
        cases.filter_map(|c| self.0.get(&c)).sum()
    }
}

/// Distance (m) de chaque lieu à son plus proche voisin plus important, de sa catégorie ; infinie sans voisin à quelques
/// centaines de kilomètres. `poids` : l'importance du lieu de ce rang.
pub fn ecarts(lieux: &Lieux, poids: impl Fn(usize) -> (u16, u32)) -> Vec<f32> {
    let l = lieux.lieux();
    let mut rangs: Vec<usize> = (0..l.len()).collect();
    rangs.sort_by_cached_key(|&k| (Reverse(poids(k)), k));
    let mut ecarts = vec![f32::INFINITY; l.len()];
    let mut poses: HashMap<(u8, i32, i32), Vec<Pos>> = HashMap::new();
    for k in rangs {
        let (categorie, pos) = (l[k].categorie, l[k].pos);
        let (x, y) = case(pos.tile, MAILLE);
        let ici = |dx: i32, dy: i32| poses.get(&(categorie, x + dx, y + dy)).into_iter().flatten();
        for r in 0..=CASES {
            for (dx, dy) in couronne(r) {
                ecarts[k] = ici(dx, dy).map(|q| q.distance(pos)).fold(ecarts[k], f32::min);
            }
            // Les cases de la couronne suivante sont toutes au moins à cette distance.
            if ecarts[k] <= (r * MAILLE) as f32 * TILE_SIZE {
                break;
            }
        }
        poses.entry((categorie, x, y)).or_default().push(pos);
    }
    ecarts
}

/// Cases à `r` cases d'une autre, en carré.
fn couronne(r: i32) -> impl Iterator<Item = (i32, i32)> {
    let bords = move |dx: i32| if dx.abs() == r { 1 } else { (2 * r).max(1) as usize };
    (-r..=r).flat_map(move |dx| (-r..=r).step_by(bords(dx)).map(move |dy| (dx, dy)))
}

#[cfg(test)]
mod tests {
    use beta1_common::index::TileInfo;
    use beta1_common::lieux::Lieu;

    use super::*;

    const LA: TileId = TileId { ix: 600, iy: 6800 };

    fn en(km: i32) -> Pos {
        Pos { tile: TileId { ix: LA.ix + km, iy: LA.iy }, local: [0.0; 2] }
    }

    #[test]
    fn une_couronne_fait_le_tour_sans_doublon() {
        for r in 0..5 {
            let mut v: Vec<_> = couronne(r).collect();
            assert!(v.iter().all(|(x, y)| x.abs().max(y.abs()) == r), "{r}");
            let n = v.len();
            v.sort_unstable();
            v.dedup();
            assert_eq!((v.len(), n), ((8 * r).max(1) as usize, (8 * r).max(1) as usize));
        }
    }

    /// Le grand port efface le petit ; de deux petits, la ville efface le village ; une autre catégorie n'efface rien.
    #[test]
    fn le_plus_important_reste_seul_de_loin() {
        let lieu = |categorie, km, nom: &str| Lieu { categorie, pos: en(km), nom: nom.into() };
        let tous = vec![
            lieu(6, 0, "Grand port"),
            lieu(6, 25, "Port de la ville"),
            lieu(6, 36, "Port du village"),
            lieu(6, 900, "Port lointain"),
            lieu(5, 1, "Gare"),
        ];
        let lieux = Lieux::new(tous).unwrap();
        let tile = |km, inhabitants| TileInfo { tile: en(km).tile, flags: 1, built_share: 0, inhabitants };
        let mut tiles = vec![tile(1, 500), tile(24, 90_000), tile(37, 200)];
        tiles.sort_by_key(|t| t.tile);
        let habitants = Habitants::new(&NationalIndex::new(tiles).unwrap());
        assert_eq!([0, 25, 36].map(|km| habitants.autour(en(km))), [500, 90_000, 200]);
        let e = ecarts(&lieux, |k| {
            let l = &lieux.lieux()[k];
            (if l.nom == "Grand port" { 100 } else { 10 }, habitants.autour(l.pos))
        });
        let de = |nom: &str| e[lieux.lieux().iter().position(|l| l.nom == nom).unwrap()];
        assert_eq!((de("Grand port"), de("Port lointain"), de("Gare")), (f32::INFINITY, f32::INFINITY, f32::INFINITY));
        assert_eq!((de("Port de la ville"), de("Port du village")), (25_000.0, 11_000.0));
    }
}
