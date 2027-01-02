//! Ce que le relief cache de la mer, vu d'un point : le miroir ([`crate::reflets`]) s'éteint quand il la cache toute.
//!
//! On ne répond « cachée » que si on le prouve, sans lancer de rayons, qui passeraient entre deux sommets. La vue est coupée
//! en secteurs étroits, et chaque secteur en anneaux, suivis depuis l'œil. Dans un anneau, on ne retient du relief que son
//! point le plus **bas**, et de la mer que son point le plus **loin** : tout rayon du secteur traverse l'anneau au-dessus
//! d'un sol au moins aussi haut. Ce qu'on ne connaît pas (tile absente ou pas encore dessinée, relief creusé, large) est de
//! la mer, que rien ne cache. Les bâtiments et les arbres ne comptent pas : ils s'effondrent, brûlent, s'allègent au loin.
//!
//! Analogie : un pare-feu en refus par défaut. Une règle dit ce qui est caché ; tout le reste est tenu pour visible.

use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use bevy::prelude::*;

use super::eaux::Etendue;
use super::{Terrain, Tuile};
use crate::relief::{self, Sol};

/// Carreaux du relief ([`relief::PAS`]) d'un bloc, par côté : celui du maillage le plus lâche. Un carreau de n'importe quel
/// niveau de détail tient dans un bloc, donc jamais plus bas que le plus bas de ses nœuds.
const CARREAUX: usize = 10;
/// Blocs d'une tile par côté, et côté d'un bloc (m).
const COTE: usize = (relief::COTE - 1) / CARREAUX;
const BLOC: f32 = relief::PAS * CARREAUX as f32;
const _: () = assert!(COTE * CARREAUX == relief::COTE - 1);

/// Tiles suivies autour de celle de l'œil : plus loin que le relief des tiles ne va d'ordinaire ([`relief::NIVEAUX`]).
const TOUR: i32 = 13;
const RANGEE: i32 = 2 * TOUR + 1;
/// Ouverture d'un secteur au plus (rad).
const SECTEUR: f32 = std::f32::consts::PI / 180.0;
/// Épaisseur d'un anneau : au moins tant de mètres, et au moins cette part de sa distance.
const PAS: f32 = 20.0;
const PART: f32 = 0.03;
/// Marge autour d'un anneau (m), pour les arrondis.
const MARGE: f32 = 0.5;
/// Aucune mer n'est dessinée plus loin (m) : le coin de la nappe ([`crate::mer`]).
const FIN: f32 = 210_000.0;

/// Un bloc de relief : son point le plus bas et le plus haut (m), et si la surface de la mer y est dessinée.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bloc {
    bas: f32,
    haut: f32,
    mer: bool,
}

/// Rien n'y cache la mer.
const LARGE: Bloc = Bloc { bas: f32::NEG_INFINITY, haut: f32::NEG_INFINITY, mer: true };

/// Les blocs d'une tile, ligne par ligne depuis le sud-ouest.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Masque(Box<[Bloc]>);

impl Masque {
    /// D'après le relief de la tile et l'étendue de la mer, si elle y vient.
    pub(super) fn new(sol: &Sol, etendue: Option<&Etendue>) -> Masque {
        let bloc = |k: usize| {
            let (i, j) = (k % COTE, k / COTE);
            let lignes = (j * CARREAUX..=(j + 1) * CARREAUX).map(|l| l * relief::COTE + i * CARREAUX);
            let noeuds = lignes.flat_map(|k| &sol.alt[k..=k + CARREAUX]);
            let (bas, haut) = noeuds.fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(*z), b.max(*z)));
            Bloc { bas, haut, mer: etendue.is_some_and(|e| e.couvre(CARREAUX, (i, j))) }
        };
        Masque((0..COTE * COTE).map(bloc).collect())
    }
}

/// D'où l'on cherche la mer, et vers où.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Regard {
    /// L'œil, et son altitude (m).
    pub oeil: Pos,
    pub z: f32,
    /// Distance (m) du plan proche : ce qui est devant lui n'est pas dessiné.
    pub proche: f32,
    /// Azimuts (rad, depuis l'est, sens direct) entre lesquels il regarde, l'un après l'autre.
    pub azimuts: [f32; 2],
    /// Altitude (m) que la mer ne dépasse pas.
    pub mer: f32,
}

/// Ce qu'on sait d'une tile.
#[derive(Clone, Copy)]
enum Carre<'a> {
    /// Rien, ou son relief n'est pas dessiné.
    Inconnu,
    /// La mer partout.
    Mer,
    /// Son relief est dessiné ; `creuse` : pas tel quel, il ne cache rien.
    Sol { masque: &'a Masque, creuse: bool },
}

impl<'a> Carre<'a> {
    fn de(t: &'a Tuile) -> Carre<'a> {
        match t {
            Tuile::Absente => Carre::Mer,
            // Le relief lointain s'abaisse sous les plaques, le proche se creuse de cratères et de fossés.
            Tuile::Prete { niveau: Some(_), masque, creuse, .. } => {
                Carre::Sol { masque, creuse: creuse.trous.is_some() || !creuse.plaques.is_empty() }
            }
            _ => Carre::Inconnu,
        }
    }
}

/// Les tiles autour de l'œil, ligne par ligne depuis le sud-ouest.
struct Alentours<'a> {
    coin: TileId,
    carres: Vec<Carre<'a>>,
}

impl<'a> Alentours<'a> {
    fn new(ici: TileId, tiles: impl Iterator<Item = (TileId, Carre<'a>)>) -> Alentours<'a> {
        let coin = TileId { ix: ici.ix - TOUR, iy: ici.iy - TOUR };
        let mut a = Alentours { coin, carres: vec![Carre::Inconnu; (RANGEE * RANGEE) as usize] };
        for (t, c) in tiles {
            if let Some(k) = rang(t.ix - coin.ix, t.iy - coin.iy) {
                a.carres[k] = c;
            }
        }
        a
    }

    /// Le bloc (colonne, ligne) depuis le coin sud-ouest ; `None` si on n'en sait rien.
    fn bloc(&self, i: i32, j: i32) -> Option<Bloc> {
        let cote = COTE as i32;
        match self.carres[rang(i.div_euclid(cote), j.div_euclid(cote))?] {
            Carre::Inconnu => None,
            Carre::Mer => Some(LARGE),
            Carre::Sol { masque, creuse } => {
                let b = masque.0[(j.rem_euclid(cote) * cote + i.rem_euclid(cote)) as usize];
                Some(if creuse || b.mer { Bloc { bas: f32::NEG_INFINITY, ..b } } else { b })
            }
        }
    }

    /// Ce que couvre le rectangle de `min` à `max` (m depuis le coin) : le plus bas, le plus haut, et s'il y a de la mer ;
    /// `None` si on n'en sait pas tout.
    fn couvrir(&self, min: Vec2, max: Vec2) -> Option<Bloc> {
        let [a, b] = [min, max].map(|p| (p / BLOC).floor().as_ivec2());
        let mut tout = Bloc { bas: f32::INFINITY, haut: f32::NEG_INFINITY, mer: false };
        for (i, j) in (a.y..=b.y).flat_map(|j| (a.x..=b.x).map(move |i| (i, j))) {
            let x = self.bloc(i, j)?;
            tout = Bloc { bas: tout.bas.min(x.bas), haut: tout.haut.max(x.haut), mer: tout.mer || x.mer };
        }
        Some(tout)
    }

    /// Le relief cache toute la mer à ce regard.
    fn cachent(&self, r: &Regard) -> bool {
        let Pos { tile, local } = r.oeil.normalized();
        let tiles = Vec2::new((tile.ix - self.coin.ix) as f32, (tile.iy - self.coin.iy) as f32);
        let oeil = (tiles + 0.5) * TILE_SIZE + Vec2::from(local);
        // Un sol plus haut que l'œil, ou coupé par le plan proche, se verrait par en dessous, ou pas du tout. Le coin de ce
        // plan est à moins de deux fois sa distance, même sur un écran très large.
        let autour = Vec2::splat(2.0 * r.proche + MARGE);
        let dessus = |b: Bloc| b.haut < r.z - 2.0 * r.proche;
        if r.z <= r.mer || !self.couvrir(oeil - autour, oeil + autour).is_some_and(dessus) {
            return false;
        }
        let [debut, fin] = r.azimuts;
        let n = ((fin - debut) / SECTEUR).ceil().max(1.0);
        let ouverture = (fin - debut) / n;
        (0..n as u32).all(|k| self.cachent_secteur(oeil, r, debut + k as f32 * ouverture, ouverture))
    }

    /// De même dans le secteur de cette `ouverture` qui commence à `azimut`, vu du point `oeil` (m depuis le coin).
    fn cachent_secteur(&self, oeil: Vec2, r: &Regard, azimut: f32, ouverture: f32) -> bool {
        let cotes = [azimut, azimut + ouverture].map(Vec2::from_angle);
        // Ce dont un arc dépasse sa corde, pour un rayon de 1.
        let fleche = 1.0 - (ouverture / 2.0).cos();
        let pente = |z: f32, d: f32| (z - r.z) / d;
        // Tout rayon du secteur moins incliné vers le haut que cela a déjà touché le sol.
        let mut horizon = f32::NEG_INFINITY;
        let mut pres = 0.0;
        loop {
            let loin = pres + (pres * PART).max(PAS);
            let coins = cotes.map(|c| [c * pres, c * loin]);
            let (min, max) =
                coins.as_flattened().iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
            let marge = Vec2::splat(fleche * loin + MARGE);
            let Some(anneau) = self.couvrir(oeil + min - marge, oeil + max + marge) else { break };
            // La mer la plus loin est la plus haute à l'écran.
            if anneau.mer && horizon < pente(r.mer, loin) {
                return false;
            }
            horizon = horizon.max(pente(anneau.bas, loin));
            pres = loin;
        }
        horizon >= pente(r.mer, FIN)
    }
}

/// Rang de la tile (colonne, ligne) des alentours.
fn rang(x: i32, y: i32) -> Option<usize> {
    let dedans = |k: i32| (0..RANGEE).contains(&k);
    (dedans(x) && dedans(y)).then_some((y * RANGEE + x) as usize)
}

impl Terrain {
    /// Le relief dessiné cache toute la mer à ce regard, c'est sûr ; `false` au moindre doute.
    pub(crate) fn mer_cachee(&self, r: &Regard) -> bool {
        let tiles = self.tiles.iter().map(|(t, x)| (*t, Carre::de(x)));
        Alentours::new(r.oeil.normalized().tile, tiles).cachent(r)
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{PI, TAU};

    use beta1_common::tile::codes::OCC_SEA;

    use super::super::decodage::tests::decodee;
    use super::super::essais::tile_en;
    use super::*;

    /// Tiles d'un monde d'essai, autour de celle du milieu.
    const AUTOUR: i32 = 2;

    /// Un monde de 5 km de côté, de relief `h` (m, en mètres depuis le centre), où la mer est tout ce qui est sous zéro.
    struct Monde(Vec<(TileId, Sol, Masque)>);

    impl Monde {
        fn new(h: impl Fn(Vec2) -> f32) -> Monde {
            let tiles = (-AUTOUR..=AUTOUR).flat_map(|y| (-AUTOUR..=AUTOUR).map(move |x| (x, y)));
            let tile = |(x, y): (i32, i32)| {
                let coin = Vec2::new(x as f32, y as f32) * TILE_SIZE - 500.0;
                let z =
                    |cote: usize, pas: f32, k: usize| h(coin + pas * Vec2::new((k % cote) as f32, (k / cote) as f32));
                let n = relief::COTE;
                let alt: Vec<f32> = (0..n * n).map(|k| z(n, relief::PAS, k)).collect();
                let occupation: Vec<u8> =
                    (0..500 * 500).map(|k| if z(500, 2.0, k) < 0.0 { OCC_SEA } else { 0 }).collect();
                let sol = Sol { alt, couleurs: Vec::new() };
                let etendue = Etendue::new(Some(&occupation), &[]);
                let masque = Masque::new(&sol, Some(&etendue));
                (TileId { ix: 146 + x, iy: 6838 + y }, sol, masque)
            };
            Monde(tiles.map(tile).collect())
        }

        fn alentours(&self) -> Alentours<'_> {
            Alentours::new(tile_en(146), self.0.iter().map(|(t, _, m)| (*t, Carre::Sol { masque: m, creuse: false })))
        }

        /// Altitude dessinée au point `p`, chaque tile à son niveau de détail ; `None` hors du monde.
        fn dessinee(&self, p: Vec2) -> Option<f32> {
            let q = Pos { tile: tile_en(146), local: p.into() }.normalized();
            let (k, (_, sol, _)) = self.0.iter().enumerate().find(|(_, x)| x.0 == q.tile)?;
            Some(sol.altitude_au_pas(q.local, relief::saut(k as u8 % 4)))
        }

        /// Un rayon de l'œil `o` au point `but` passe sous le relief dessiné.
        fn coupe(&self, o: Vec3, but: Vec3) -> bool {
            let n = o.distance(but).ceil() as u32;
            (1..n).any(|k| {
                let p = o.lerp(but, k as f32 / n as f32);
                self.dessinee(p.truncate()).is_some_and(|z| z > p.z)
            })
        }
    }

    fn regard(o: Vec3, azimuts: [f32; 2]) -> Regard {
        Regard { oeil: Pos { tile: tile_en(146), local: [o.x, o.y] }, z: o.z, proche: 0.5, azimuts, mer: 1.0 }
    }

    #[test]
    fn un_bloc_contient_les_carreaux_de_tous_les_niveaux() {
        for niveau in 0..4 {
            assert_eq!(CARREAUX % relief::saut(niveau), 0, "niveau {niveau}");
        }
        const { assert!(FIN > (crate::lointain::PORTEE + 14_000.0) * std::f32::consts::SQRT_2) };
    }

    /// Un plateau à 20 m, une crête à 80 m à l'est, la mer derrière elle et à l'ouest.
    #[test]
    fn une_crete_cache_la_mer_de_derriere() {
        let m = Monde::new(|p| match p.x {
            x if x < -600.0 || x > 1500.0 => -3.0,
            x if (700.0..900.0).contains(&x) => 80.0,
            _ => 20.0,
        });
        let a = m.alentours();
        let vers = |z: f32, azimut: f32| a.cachent(&regard(Vec3::new(0.0, 0.0, z), [azimut - 0.4, azimut + 0.4]));
        assert!(vers(35.0, 0.0), "derrière la crête");
        assert!(!vers(120.0, 0.0), "par-dessus");
        assert!(!vers(35.0, PI), "à l'ouest, rien ne la cache");
        assert!(!vers(35.0, PI / 2.0), "au nord, on ne sait pas ce qui suit le plateau");
        assert!(!vers(20.5, 0.0), "l'œil trop près du sol pour savoir s'il est dessus");
        // Un relief creusé ne cache plus rien, une tile pas encore dessinée non plus.
        for c in [Some(true), None] {
            let crete = |t: TileId| t.ix == 147;
            let tiles = m.0.iter().map(|(t, _, masque)| match c {
                Some(creuse) if crete(*t) => (*t, Carre::Sol { masque, creuse }),
                None if crete(*t) => (*t, Carre::Inconnu),
                _ => (*t, Carre::Sol { masque, creuse: false }),
            });
            let a = Alentours::new(tile_en(146), tiles);
            assert!(!a.cachent(&regard(Vec3::new(0.0, 0.0, 35.0), [-0.4, 0.4])), "{c:?}");
        }
    }

    /// La promesse du module, sur des collines, des criques et des yeux pris au hasard : quand il dit la mer cachée, aucun
    /// rayon ne la touche avant le relief dessiné, quel que soit le niveau de détail de chaque tile.
    #[test]
    fn cachee_elle_l_est_de_tous_les_rayons() {
        let h = |p: Vec2| {
            let colline = 45.0 * (p.x / 410.0).sin() * (p.y / 330.0).cos() + 20.0 * ((p.x + p.y) / 170.0).sin();
            (colline + 14.0).max(-3.0)
        };
        let m = Monde::new(h);
        let a = m.alentours();
        let mut graine = 7u32;
        let mut tirer = |a: f32, b: f32| {
            graine = graine.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            a + (b - a) * (graine >> 8) as f32 / (1 << 24) as f32
        };
        let (mut cachees, mut visibles) = (0, 0);
        for _ in 0..600 {
            let (p, azimut) = (Vec2::new(tirer(-900.0, 900.0), tirer(-900.0, 900.0)), tirer(0.0, TAU));
            if h(p) < 1.0 {
                continue;
            }
            let o = p.extend(h(p) + tirer(3.0, 20.0));
            let azimuts = [azimut, azimut + tirer(0.05, 0.6)];
            if !a.cachent(&regard(o, azimuts)) {
                visibles += 1;
                continue;
            }
            cachees += 1;
            for _ in 0..40 {
                let d = Vec2::from_angle(tirer(azimuts[0], azimuts[1]));
                let but = p + d * tirer(1.0, 3000.0);
                // La mer, ou le large, dont on ne sait rien.
                if but.abs().max_element() > 2400.0 || h(but) < 0.0 {
                    assert!(m.coupe(o, but.extend(1.0)), "de {o}, la mer se voit en {but}");
                }
            }
        }
        assert!(cachees > 20 && visibles > 20, "{cachees} cachées, {visibles} visibles");
    }

    #[test]
    fn seules_les_tiles_dessinees_cachent() {
        // La tile d'essai : la mer à l'ouest, la terre à 10 m.
        let mut t = Terrain::default();
        t.tiles.insert(tile_en(146), Tuile::prete(decodee(tile_en(146)), 0));
        let Some(Tuile::Prete { masque, niveau, .. }) = t.tiles.get_mut(&tile_en(146)) else { panic!() };
        assert!(masque.0[0].mer && !masque.0[COTE - 1].mer);
        assert_eq!((masque.0[COTE - 1].bas, masque.0[COTE - 1].haut), (10.0, 10.0));
        *niveau = Some(0);
        assert!(!t.mer_cachee(&regard(Vec3::new(200.0, 0.0, 15.0), [-0.1, 0.1])), "rien au-delà de la tile");
        assert!(!Terrain::default().mer_cachee(&regard(Vec3::new(0.0, 0.0, 15.0), [-0.1, 0.1])), "rien de chargé");
    }
}
