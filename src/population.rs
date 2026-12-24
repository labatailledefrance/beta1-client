//! Population de toutes les tiles : la France vue de loin, en logique pure.
//!
//! Le client calcule la population de départ de chaque tile depuis l'index
//! national de la publication (habitants × densité du `Depart` reçu au
//! `Welcome`, même calcul que le serveur) ; le serveur ne lui envoie que les
//! niveaux qui ont changé (`Comptes`). Une image par zone de projection, un
//! pixel par tile : terre sans zombie sous un voile léger (la carte se voit :
//! le territoire repris), puis, opaques, du rouge sombre (quelques zombies) à
//! l'orange vif (une ville), par-dessus la carte de fond.

use std::collections::BTreeMap;

use beta1_common::geo::{Pos, TileId};
use beta1_common::index::{NationalIndex, TileInfo};
use beta1_common::protocol::{Depart, niveau};

/// Niveau du haut de la rampe : ≈ 30 000 zombies par km² (8 niveaux par doublement).
const NIVEAU_PLEIN: f32 = 120.0;
/// Couleur au premier zombie (rouge sombre), et au haut de la rampe (orange vif).
const COULEUR: [[f32; 3]; 2] = [[90.0, 20.0, 15.0], [245.0, 120.0, 45.0]];
/// Terre sans zombie : un voile léger sur la carte de fond (le brouillard des tiles sans zombie).
const TERRE: [u8; 4] = [30, 34, 30, 60];

/// Couleur RGBA d'une tile : opaque dès le premier zombie.
pub fn couleur(info: &TileInfo, v: u8) -> [u8; 4] {
    if v == 0 {
        // Terre de France sans zombie (outre-mer, campagne vide) ; mer et étranger transparents.
        return if info.flags & 1 != 0 && info.flags & 8 == 0 { TERRE } else { [0; 4] };
    }
    let t = (f32::from(v) / NIVEAU_PLEIN).min(1.0);
    let m = |a: f32, b: f32| (a + (b - a) * t).round() as u8;
    let [a, b] = if crate::accessibilite::daltonisme() { crate::densite::COULEUR_DALTONIEN } else { COULEUR };
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2]), 255]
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

    /// La tile `t` a de la terre de France.
    pub fn de_france(&self, t: TileId) -> bool {
        self.index.rank(t).and_then(|k| self.index.get(k)).is_some_and(|x| x.flags & 1 != 0)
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

    /// Pixels RGBA opaques de la minicarte de la zone `zone` (C-02), nord en haut : mer,
    /// terre, étranger, et les zombies de chaque tile (niveau reçu ou de départ) posés sur
    /// la terre comme sur la carte.
    pub fn minicarte(&self, zone: u8, comptes: &BTreeMap<TileId, u8>) -> Vec<u8> {
        let Some(e) = self.etendues.get(&zone) else { return Vec::new() };
        let [l, h] = [e.taille[0] as usize, e.taille[1] as usize];
        let mut px: Vec<u8> = MER.iter().copied().cycle().take(l * h * 4).collect();
        for t in self.index.tiles().iter().filter(|t| t.tile.zone() == zone) {
            let fond = if t.flags & 8 != 0 {
                ETRANGER
            } else if t.flags & 1 != 0 {
                SOL
            } else {
                continue;
            };
            let v = comptes.get(&t.tile).copied().unwrap_or_else(|| self.niveau_depart(t));
            let c = if v == 0 { [fond[0], fond[1], fond[2], 255] } else { couleur(t, v) };
            let a = f32::from(c[3]) / 255.0;
            let m = |k: usize| (f32::from(fond[k]) * (1.0 - a) + f32::from(c[k]) * a).round() as u8;
            let i = (t.tile.ix - e.sud_ouest.ix) as usize;
            let j = (t.tile.iy - e.sud_ouest.iy) as usize;
            let k = ((h - 1 - j) * l + i) * 4;
            px[k..k + 4].copy_from_slice(&[m(0), m(1), m(2), 255]);
        }
        px
    }
}

/// Minicarte : mer, terre de France sans zombie, étranger (sRGB, opaques).
const MER: [u8; 4] = [24, 36, 48, 255];
const SOL: [u8; 3] = [70, 78, 64];
const ETRANGER: [u8; 3] = [42, 44, 46];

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
    fn minicarte_opaque_mer_terre_zombies() {
        let p = population();
        let px = p.minicarte(0, &BTreeMap::new());
        let e = p.etendues[&0];
        assert_eq!(px.len(), (e.taille[0] * e.taille[1] * 4) as usize);
        assert!(px.chunks(4).all(|c| c[3] == 255), "opaque");
        // Ligne du haut (nord) : iy = 6840 ; la tile (147, 6840) n'est pas de la terre (flags 2) : mer.
        let pixel = |ix: i32, iy: i32| {
            let k = (((e.sud_ouest.iy + e.taille[1] as i32 - 1 - iy) * e.taille[0] as i32 + ix - e.sud_ouest.ix) * 4)
                as usize;
            [px[k], px[k + 1], px[k + 2]]
        };
        assert_eq!(pixel(147, 6840), [MER[0], MER[1], MER[2]]);
        assert_eq!(pixel(146, 6838), SOL, "terre sans zombie");
        assert_ne!(pixel(145, 6838), SOL, "des zombies : teintée");
        assert!(p.minicarte(9, &BTreeMap::new()).is_empty(), "zone inconnue");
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
        assert_eq!(px[so + 7], 255, "des zombies : opaque");
        // Guadeloupe : humaine, grise.
        assert_eq!(p.pixels(1, &BTreeMap::new(), |_| false), TERRE.to_vec());
    }
}
