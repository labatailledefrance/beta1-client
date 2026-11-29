//! Population de toutes les tiles : la France vue de loin, en logique pure.
//!
//! Le client calcule la population de départ de chaque tile depuis l'index
//! national de la publication (habitants × densité du `Depart` reçu au
//! `Welcome`, même calcul que le serveur) ; le serveur ne lui envoie que les
//! niveaux qui ont changé (`Comptes`). Une image par zone de projection, un
//! pixel par tile : terre sans zombie en gris, puis du rouge sombre (quelques
//! zombies) à l'orange vif (une ville), par-dessus la carte de fond.

use std::collections::BTreeMap;

use beta1_common::geo::{Pos, TileId};
use beta1_common::index::{NationalIndex, TileInfo};
use beta1_common::protocol::{Depart, niveau};

/// Niveau du haut de la rampe : ≈ 30 000 zombies par km² (8 niveaux par doublement).
const NIVEAU_PLEIN: f32 = 120.0;
/// Opacité au premier zombie, et au haut de la rampe.
const OPACITE: [f32; 2] = [0.35, 0.9];
/// Couleur au premier zombie (rouge sombre), et au haut de la rampe (orange vif).
const COULEUR: [[f32; 3]; 2] = [[90.0, 20.0, 15.0], [245.0, 120.0, 45.0]];
/// Terre sans zombie : un voile léger sur la carte de fond (le brouillard des tiles sans zombie).
const TERRE: [u8; 4] = [30, 34, 30, 60];

/// Couleur RGBA d'une tile.
pub fn couleur(info: &TileInfo, v: u8) -> [u8; 4] {
    if v == 0 {
        // Terre de France sans zombie (outre-mer, campagne vide) ; mer et étranger transparents.
        return if info.flags & 1 != 0 && info.flags & 8 == 0 { TERRE } else { [0; 4] };
    }
    let t = (f32::from(v) / NIVEAU_PLEIN).min(1.0);
    let m = |a: f32, b: f32| (a + (b - a) * t).round() as u8;
    let [a, b] = COULEUR;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]), (255.0 * (OPACITE[0] + (OPACITE[1] - OPACITE[0]) * t)).round() as u8]
}

/// Rectangle des tiles d'une zone : coins sud-ouest et nord-est compris.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Etendue {
    /// Tile du coin sud-ouest.
    pub sud_ouest: TileId,
    /// Largeur et hauteur, en tiles.
    pub taille: [u32; 2],
}

impl Etendue {
    /// Centre du rectangle (à mettre au centre de l'image).
    pub fn centre(&self) -> Pos {
        let demi = |n: u32| (n as f32 - 1.0) * 500.0;
        Pos { tile: self.sud_ouest, local: [0.0, 0.0] }.offset([demi(self.taille[0]), demi(self.taille[1])])
    }
}

/// Étendue des tiles de chaque zone de l'index.
pub fn etendues(index: &NationalIndex) -> BTreeMap<u8, Etendue> {
    let mut bornes: BTreeMap<u8, [i32; 4]> = BTreeMap::new();
    for t in index.tiles() {
        let b = bornes.entry(t.tile.zone()).or_insert([i32::MAX, i32::MAX, i32::MIN, i32::MIN]);
        *b = [b[0].min(t.tile.ix), b[1].min(t.tile.iy), b[2].max(t.tile.ix), b[3].max(t.tile.iy)];
    }
    bornes
        .into_iter()
        .map(|(z, [x0, y0, x1, y1])| {
            let taille = [(x1 - x0 + 1) as u32, (y1 - y0 + 1) as u32];
            (z, Etendue { sud_ouest: TileId { ix: x0, iy: y0 }, taille })
        })
        .collect()
}

/// Population connue du client.
#[derive(Debug, Clone)]
pub struct Population {
    /// Index national de la publication.
    pub index: NationalIndex,
    /// Population de départ (`Welcome`).
    pub depart: Depart,
    /// Étendue de chaque zone.
    pub etendues: BTreeMap<u8, Etendue>,
}

impl Population {
    /// Population de départ de l'index `index`.
    pub fn new(index: NationalIndex, depart: Depart) -> Population {
        Population { etendues: etendues(&index), index, depart }
    }

    /// Niveau de départ d'une tile.
    pub fn niveau_depart(&self, t: &TileInfo) -> u8 {
        niveau(self.depart.zombies(t.tile, t.inhabitants))
    }

    /// Zombies de toute la France au départ.
    pub fn total_depart(&self) -> u64 {
        self.index.tiles().iter().map(|t| u64::from(self.depart.zombies(t.tile, t.inhabitants))).sum()
    }

    /// Pixels RGBA (sRGB) de la zone `zone`, ligne du haut (nord) en premier :
    /// niveau reçu (`comptes`) ou de départ ; `masque` rend une tile transparente
    /// (densité à 50 m affichée par-dessus).
    pub fn pixels(&self, zone: u8, comptes: &BTreeMap<TileId, u8>, masque: impl Fn(TileId) -> bool) -> Vec<u8> {
        let Some(e) = self.etendues.get(&zone) else { return Vec::new() };
        let [l, h] = [e.taille[0] as usize, e.taille[1] as usize];
        let mut px = vec![0u8; l * h * 4];
        for t in self.index.tiles().iter().filter(|t| t.tile.zone() == zone) {
            if masque(t.tile) {
                continue;
            }
            let v = comptes.get(&t.tile).copied().unwrap_or_else(|| self.niveau_depart(t));
            let i = (t.tile.ix - e.sud_ouest.ix) as usize;
            let j = (t.tile.iy - e.sud_ouest.iy) as usize;
            let k = ((h - 1 - j) * l + i) * 4;
            px[k..k + 4].copy_from_slice(&couleur(t, v));
        }
        px
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(ix: i32, iy: i32, flags: u8, inhabitants: u32) -> TileInfo {
        TileInfo { tile: TileId { ix, iy }, flags, built_share: 0, inhabitants }
    }

    fn population() -> Population {
        let guadeloupe = TileId::from_zone(1, 650, 1790).unwrap_or(TileId { ix: 0, iy: 0 });
        let tiles = vec![
            info(145, 6838, 1, 4000),
            info(146, 6838, 1, 0),
            info(147, 6840, 2, 0),
            info(guadeloupe.ix, guadeloupe.iy, 1, 5000),
        ];
        let index = NationalIndex::new(tiles).unwrap_or_default();
        Population::new(index, Depart { publication: "ab".into(), densite: 1.0, zones: 1, sans_zombie: Vec::new() })
    }

    #[test]
    fn etendues_par_zone() {
        let p = population();
        let e = p.etendues[&0];
        assert_eq!((e.sud_ouest, e.taille), (TileId { ix: 145, iy: 6838 }, [3, 3]));
        let c = e.centre();
        assert_eq!(c.tile, TileId { ix: 146, iy: 6839 });
        assert_eq!(p.etendues[&1].taille, [1, 1]);
        assert_eq!(p.total_depart(), 4000, "outre-mer humain");
    }

    #[test]
    fn tiles_sans_zombie() {
        // FOB Ouessant (G-06) : le client retire les mêmes tiles que le serveur.
        let p = population();
        let sans = Depart { sans_zombie: vec![TileId { ix: 145, iy: 6838 }], ..p.depart.clone() };
        let q = Population::new(p.index.clone(), sans);
        assert_eq!(q.total_depart(), 0);
    }

    #[test]
    fn pixels_nord_en_haut_comptes_et_masque() {
        let p = population();
        let px = p.pixels(0, &BTreeMap::new(), |_| false);
        assert_eq!(px.len(), 3 * 3 * 4);
        // (145, 6838) : coin sud-ouest, dernière ligne ; 4 000 zombies.
        let so = (2 * 3) * 4;
        assert_eq!(px[so..so + 4], couleur(&p.index.tiles()[0], niveau(4000)));
        // (146, 6838) : terre vide, grise ; (147, 6840) : mer, transparente (nord-est, première ligne).
        assert_eq!(px[so + 4..so + 8], TERRE);
        assert_eq!(px[2 * 4 + 3], 0);
        // Un compte reçu remplace le départ ; le masque efface.
        let comptes = BTreeMap::from([(TileId { ix: 146, iy: 6838 }, 50)]);
        let px = p.pixels(0, &comptes, |t| t.ix == 145);
        assert_eq!(px[so + 3], 0);
        assert_eq!(px[so + 4..so + 8], couleur(&p.index.tiles()[1], 50));
        // Guadeloupe : humaine, grise.
        assert_eq!(p.pixels(1, &BTreeMap::new(), |_| false), TERRE.to_vec());
    }
}
