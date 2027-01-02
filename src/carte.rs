//! Carte de fond (C-02, C-03) : quelles tuiles de la pyramide demander, et
//! leurs pixels, en logique pure.
//!
//! La pyramide est dans la publication de tiles (`carte/n<niveau>/<bx>_<by>.p07`,
//! format de `beta1_common::carte`). Le client prend le niveau dont le pixel
//! (4 × 2ⁿ m) est juste plus grand que celui de l'écran, comme un serveur de
//! tuiles cartographiques choisit son niveau de zoom ; il sait quels paquets
//! existent grâce à l'index national, sans liste à télécharger.

pub(crate) mod tuiles;

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::carte::{self as c, N, NIVEAUX, Tuile};
use beta1_common::geo::{Pos, TileId};
use beta1_common::index::NationalIndex;

/// Tuiles par côté d'un paquet.
pub const BLOC: i32 = 16;

/// Une tuile : (niveau, x, y), x et y = coin sud-ouest / 2ⁿ.
pub type Cle = (u32, i32, i32);

/// Niveau dont le pixel (4 × 2ⁿ m) couvre au moins un pixel d'écran de `echelle` mètres.
pub fn niveau(echelle: f32) -> u32 {
    let mut n = 0;
    while n + 1 < NIVEAUX && 4.0 * (1u32 << n) as f32 * 1.5 < echelle {
        n += 1;
    }
    n
}

/// Paquet d'une tuile.
pub fn paquet((n, x, y): Cle) -> (u32, i32, i32) {
    (n, x.div_euclid(BLOC), y.div_euclid(BLOC))
}

/// Chemin d'un paquet dans la publication de tiles.
pub fn chemin((n, bx, by): (u32, i32, i32)) -> String {
    format!("carte/n{n}/{bx}_{by}.p07")
}

/// Centre d'une tuile.
pub fn centre((n, x, y): Cle) -> Pos {
    let cote = 1i32 << n;
    let demi = (cote as f32 - 1.0) * 500.0;
    Pos { tile: TileId { ix: x * cote, iy: y * cote }, local: [0.0, 0.0] }.offset([demi, demi])
}

/// Paquets qui existent, par niveau : ceux où tombe une tile de l'index.
pub fn paquets_existants(index: &NationalIndex) -> BTreeSet<(u32, i32, i32)> {
    let mut s = BTreeSet::new();
    for t in index.tiles() {
        for n in 0..NIVEAUX {
            let (x, y) = c::repere(t.tile.ix, t.tile.iy, n);
            s.insert(paquet((n, x, y)));
        }
    }
    s
}

/// Tuiles du niveau `n` qui recouvrent un rectangle de `demi` mètres autour de
/// `centre` (marge d'une tuile), les plus proches du centre d'abord.
pub fn visibles(centre: Pos, demi: [f32; 2], n: u32) -> Vec<Cle> {
    let t = centre.tile;
    // Position du centre en tiles (zone comprise), puis en tuiles.
    let x = t.ix as f32 + (centre.local[0] + 500.0) / 1000.0;
    let y = t.iy as f32 + (centre.local[1] + 500.0) / 1000.0;
    let k = (1u32 << n) as f32;
    let (x0, x1) = (((x - demi[0] / 1000.0) / k).floor() as i32 - 1, ((x + demi[0] / 1000.0) / k).floor() as i32 + 1);
    let (y0, y1) = (((y - demi[1] / 1000.0) / k).floor() as i32 - 1, ((y + demi[1] / 1000.0) / k).floor() as i32 + 1);
    // Pas au-delà de la zone de la caméra (2 048 tiles de large).
    let zone = t.zone() as i32 * beta1_common::geo::ZONE_STRIDE;
    let (zmin, zmax) = (zone / (1 << n), (zone + beta1_common::geo::ZONE_STRIDE) / (1 << n) - 1);
    let mut v: Vec<(f32, Cle)> = Vec::new();
    for xi in x0.max(zmin)..=x1.min(zmax) {
        for yi in y0..=y1 {
            let d = ((xi as f32 + 0.5) * k - x).hypot((yi as f32 + 0.5) * k - y);
            v.push((d, (n, xi, yi)));
        }
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|e| e.1).collect()
}

/// Tuiles du niveau `n` qui couvrent un territoire (coin sud-ouest et taille
/// en tiles), pour le globe.
pub fn couvrant(sud_ouest: TileId, taille: [u32; 2], n: u32) -> Vec<Cle> {
    let k = 1i32 << n;
    let (x0, y0) = (sud_ouest.ix.div_euclid(k), sud_ouest.iy.div_euclid(k));
    let (x1, y1) =
        ((sud_ouest.ix + taille[0] as i32 - 1).div_euclid(k), (sud_ouest.iy + taille[1] as i32 - 1).div_euclid(k));
    (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (n, x, y))).collect()
}

/// Zone et emprise d'une tuile dans la grille de sa zone : (zone, x0, y0, côté), en mètres.
pub fn emprise((n, x, y): Cle) -> (u8, f64, f64, f64) {
    let k = 1i32 << n;
    let t = TileId { ix: x * k, iy: y * k };
    (t.zone(), f64::from(t.zone_ix()) * 1000.0, f64::from(t.iy) * 1000.0, f64::from(k) * 1000.0)
}

/// Couleurs de la carte d'état-major : mer, estran, champ, pré, bois, eau, bâti, routes.
const COULEURS: [[u8; 3]; 10] = [
    [54, 70, 84],    // mer
    [120, 116, 96],  // estran
    [128, 124, 100], // champ
    [104, 118, 86],  // pré
    [66, 88, 62],    // bois
    [70, 96, 120],   // eau
    [118, 92, 84],   // bâti
    [150, 146, 120], // route locale
    [176, 150, 96],  // route principale
    [190, 110, 70],  // autoroute
];
/// Alpha des pixels de mer : la marque lue par `plat.wesl`.
pub const ALPHA_MER: u8 = 254;
/// Limite de commune.
const LIMITE: [u8; 3] = [60, 52, 60];

/// Pixels RGBA (sRGB) d'une tuile du niveau `n`, ligne 0 au nord ; hors des
/// données transparent ; limites de communes jusqu'au niveau 4.
pub fn pixels(t: &Tuile, n: u32) -> Vec<u8> {
    let om = t.ombrage(n);
    let limites = n <= 4;
    let mut px = vec![0u8; N * N * 4];
    for j in 0..N {
        for i in 0..N {
            let k = j * N + i;
            let cl = t.classe[k];
            let Some(&base) = COULEURS.get(cl as usize) else { continue };
            let co = t.commune[k];
            let limite = limites
                && co != c::SANS_COMMUNE
                && ((i + 1 < N && t.commune[k + 1] != co && t.commune[k + 1] != c::SANS_COMMUNE)
                    || (j + 1 < N && t.commune[k + N] != co && t.commune[k + N] != c::SANS_COMMUNE));
            let rgb = if limite { LIMITE } else { base };
            let f = f32::from(om[k]) / 128.0;
            let o = k * 4;
            for q in 0..3 {
                px[o + q] = (f32::from(rgb[q]) * f).clamp(0.0, 255.0) as u8;
            }
            // Mer : alpha 254, une marque que `plat.wesl` lit pour laisser voir la mer
            // au large (module `mer`) hors du globe ; à l'œil, la même opacité.
            px[o + 3] = if cl == 0 { ALPHA_MER } else { 255 };
        }
    }
    px
}

/// Cache des tuiles : au plus `max`, les plus anciennes oubliées d'abord.
#[derive(Debug)]
pub struct Cache<V> {
    entrees: BTreeMap<Cle, (u64, V)>,
    horloge: u64,
}

impl<V> Default for Cache<V> {
    fn default() -> Self {
        Cache { entrees: BTreeMap::new(), horloge: 0 }
    }
}

impl<V> Cache<V> {
    /// Garde `v` pour la tuile `k` ; rend les tuiles oubliées pour tenir dans `max`.
    pub fn garder(&mut self, k: Cle, v: V, max: usize) -> Vec<(Cle, V)> {
        self.horloge += 1;
        self.entrees.insert(k, (self.horloge, v));
        let mut oublies = Vec::new();
        while self.entrees.len() > max {
            let Some(vieille) = self.entrees.iter().min_by_key(|e| e.1.0).map(|e| *e.0) else { break };
            if let Some((_, v)) = self.entrees.remove(&vieille) {
                oublies.push((vieille, v));
            }
        }
        oublies
    }

    /// La tuile est en cache ; elle redevient récente.
    pub fn toucher(&mut self, k: &Cle) -> bool {
        self.horloge += 1;
        let h = self.horloge;
        self.entrees.get_mut(k).map(|e| e.0 = h).is_some()
    }

    /// Tuiles en cache.
    pub fn iter(&self) -> impl Iterator<Item = (&Cle, &V)> {
        self.entrees.iter().map(|(k, v)| (k, &v.1))
    }

    /// Tuiles et valeurs, modifiables.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&Cle, &mut V)> {
        self.entrees.iter_mut().map(|(k, v)| (k, &mut v.1))
    }

    /// Nombre de tuiles.
    pub fn len(&self) -> usize {
        self.entrees.len()
    }

    /// Aucune tuile.
    pub fn is_empty(&self) -> bool {
        self.entrees.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn couverture_et_emprise() {
        // Métropole : 1 200 × 1 060 km au niveau 8 (256 km) : 5 × 5 tuiles.
        let v = couvrant(TileId { ix: 60, iy: 6040 }, [1200, 1060], 8);
        assert_eq!(v.len(), 5 * 5);
        assert_eq!(v[0], (8, 0, 23));
        let r = TileId::from_zone(3, 320, 7640).unwrap_or(TileId { ix: 0, iy: 0 });
        let (z, x0, y0, c) = emprise((5, r.ix / 32, r.iy / 32));
        assert_eq!((z, x0, y0, c), (3, 320_000.0, 7_616_000.0, 32_000.0));
    }
    use beta1_common::index::TileInfo;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    #[test]
    fn niveau_selon_l_echelle() {
        assert_eq!(niveau(0.05), 0);
        assert_eq!(niveau(4.0), 0);
        assert_eq!(niveau(12.0), 1);
        assert_eq!(niveau(1000.0), 8);
        assert_eq!(niveau(2000.0), 9);
        assert_eq!(niveau(1e9), 10);
    }

    #[test]
    fn tuiles_visibles_et_paquets() {
        let v = visibles(BREST, [500.0, 500.0], 0);
        assert_eq!(v[0], (0, 146, 6839), "la plus proche d'abord");
        assert_eq!(v.len(), 16, "1 km de vue (145,5 à 147,5), marge d'une tuile");
        let v = visibles(BREST, [600_000.0, 600_000.0], 9);
        assert!(v.contains(&(9, 0, 13)));
        assert_eq!(paquet((0, 146, 6839)), (0, 9, 427));
        assert_eq!(chemin((3, 1, 53)), "carte/n3/1_53.p07");
        assert_eq!(centre((0, 146, 6839)), BREST);
        // Tuile de 2 km : son centre est le coin commun de ses quatre tiles.
        assert_eq!(
            Pos { tile: TileId { ix: 146, iy: 6838 }, local: [0.0, 0.0] }.vector_to(centre((1, 73, 3419))),
            [500.0, 500.0]
        );
        let index = NationalIndex::new(vec![TileInfo { tile: BREST.tile, flags: 1, built_share: 0, inhabitants: 0 }])
            .unwrap_or_default();
        let p = paquets_existants(&index);
        assert_eq!(p.len(), NIVEAUX as usize);
        assert!(p.contains(&(0, 9, 427)));
    }

    #[test]
    fn pixels_et_cache() {
        let mut t = Tuile::vide();
        t.classe[0] = c::BOIS;
        t.commune[0] = 29_019;
        t.classe[1] = c::BOIS;
        t.commune[1] = 29_075;
        let px = pixels(&t, 0);
        assert_eq!(px[..4], [LIMITE[0], LIMITE[1], LIMITE[2], 255], "limite de commune");
        assert_eq!(px[4..8], [COULEURS[4][0], COULEURS[4][1], COULEURS[4][2], 255]);
        assert_eq!(px[11], 0, "hors des données : transparent");
        let mut cache = Cache::default();
        assert!(cache.garder((0, 1, 1), "a", 2).is_empty());
        cache.garder((0, 2, 2), "b", 2);
        assert!(cache.toucher(&(0, 1, 1)));
        assert_eq!(cache.garder((0, 3, 3), "c", 2), [((0, 2, 2), "b")]);
        assert_eq!(cache.len(), 2);
    }
}
