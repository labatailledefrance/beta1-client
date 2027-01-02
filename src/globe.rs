//! Globe (C-03), en logique pure : repère qui pose la Terre sous la caméra,
//! bascule entre la carte d'un territoire et le globe, vols d'un territoire à
//! l'autre. Porté de P-26 (`client/globe.rs`).
//!
//! La caméra ne quitte jamais le repère du rendu (x à l'est de la grille, y au
//! nord, z en haut) : c'est la Terre qu'on tourne sous elle. Le point visé du
//! globe est posé sur le point visé de la caméra, le plan tangent sur le sol ;
//! en bas, la Terre est tournée selon le nord de la grille et à son échelle,
//! si bien que la carte du territoire et le globe coïncident au passage ; en
//! haut, elle revient au vrai nord. Comme un VIP devant des serveurs : les
//! clients voient une adresse fixe, ce qui bouge est derrière.
//!
//! Chaque objet posé sur le globe (morceau de sphère, tuile de carte drapée)
//! a ses sommets en ECEF relatifs à son propre centre, en f32 ; son
//! `Transform` est calculé en f64 (C-03 : globe découpé, origine locale).

use std::collections::BTreeMap;

use bevy::math::{DMat3, DQuat, DVec3, Quat, Vec3};

use crate::nombres::lisse;
use beta1_common::geo::{Pos, TileId};
use beta1_common::geodesie::{self, A, F, Geo};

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

/// Distance de bascule vers le globe (m), comme P-26.
pub const G0: f32 = 240_000.0;
/// Distance maximale de la caméra (m).
pub const DIST_MAX: f32 = 22_000_000.0;
/// Marge autour d'un territoire où l'on peut redescendre du globe (km).
pub const MARGE_JOUABLE: i32 = 60;

/// Longitude ramenée dans [-180, 180[.
pub fn tour(l: f64) -> f64 {
    (l + 180.0).rem_euclid(360.0) - 180.0
}

/// Effet de [`Globe::passer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Passage {
    /// Rien à faire.
    Reste,
    /// On quitte le globe : la caméra redescend sur ce point du territoire.
    Descend(Pos),
    /// Au-dessus de la mer ou de l'étranger : on ne descend pas, la caméra reste à `G0`.
    Bloque,
}

/// Repère du globe dans la scène.
#[derive(Debug, Clone, PartialEq)]
pub struct Globe {
    /// Mode globe : la caméra tourne autour de la Terre.
    pub actif: bool,
    /// Point visé du globe.
    pub g: Geo,
    /// Vrai nord dans la grille et facteur d'échelle, au dernier point jouable.
    nord: ([f64; 2], f64),
    /// ECEF → scène (échelle comprise).
    pub m: DMat3,
    /// Point visé en ECEF et dans la scène.
    pub cible_ecef: DVec3,
    /// Voir `cible_ecef`.
    pub cible_scene: DVec3,
    /// Emprise de chaque territoire, une fois l'index des tiles lu.
    pub territoires: BTreeMap<u8, Etendue>,
}

/// De combien la tile `t` sort de l'emprise `e` (km) ; 0 dedans.
fn ecart(t: TileId, e: &Etendue) -> i32 {
    let (x0, y0) = (e.sud_ouest.zone_ix(), e.sud_ouest.iy);
    let (nx, ny) = (e.taille[0] as i32, e.taille[1] as i32);
    let (ix, iy) = (t.zone_ix(), t.iy);
    (x0 - ix).max(ix - x0 - nx + 1).max(y0 - iy).max(iy - y0 - ny + 1).max(0)
}

/// Zone jouable sous un point du globe : position dans la première zone dont
/// l'emprise (à `marge` km près) le contient, ramenée dans l'emprise.
pub fn jouable(g: Geo, etendues: &BTreeMap<u8, Etendue>, marge: i32) -> Option<Pos> {
    etendues.iter().find_map(|(&z, e)| {
        let p = geodesie::dans_zone(z, g)?;
        if ecart(p.tile, e) > marge {
            return None;
        }
        let (x0, y0) = (e.sud_ouest.zone_ix(), e.sud_ouest.iy);
        let (nx, ny) = (e.taille[0] as i32, e.taille[1] as i32);
        let t = TileId::from_zone(z, p.tile.zone_ix().clamp(x0, x0 + nx - 1), p.tile.iy.clamp(y0, y0 + ny - 1))?;
        Some(Pos { tile: t, local: if t == p.tile { p.local } else { [0.0, 0.0] } })
    })
}

impl Globe {
    /// Globe visant `p`.
    pub fn new(p: Pos) -> Globe {
        let g = geodesie::geo_de(p).unwrap_or(Geo { lat: 0.0, lon: 0.0 });
        Globe {
            actif: false,
            g,
            nord: geodesie::nord(p.tile.zone(), g).unwrap_or(([0.0, 1.0], 1.0)),
            m: DMat3::IDENTITY,
            cible_ecef: DVec3::ZERO,
            cible_scene: DVec3::ZERO,
            territoires: BTreeMap::new(),
        }
    }

    /// Où est ce point du globe dans le territoire le plus proche : deux projections voisines (les Antilles et la
    /// Guyane) portent toutes deux leur mer commune.
    pub fn lieu(&self, g: Geo) -> Option<Pos> {
        let zones = self.territoires.iter().filter_map(|(&z, e)| {
            let p = geodesie::dans_zone(z, g)?;
            Some((ecart(p.tile, e), p))
        });
        zones.min_by_key(|x| x.0).map(|x| x.1)
    }

    /// Point ECEF → scène.
    pub fn scene(&self, p: [f64; 3]) -> DVec3 {
        self.cible_scene + self.m * (DVec3::from_array(p) - self.cible_ecef)
    }

    /// Point du globe sous un rayon de la scène (première intersection avec l'ellipsoïde).
    pub fn sous(&self, origine: DVec3, direction: DVec3) -> Option<Geo> {
        let inv = self.m.inverse();
        let o = self.cible_ecef + inv * (origine - self.cible_scene);
        let d = (inv * direction).normalize();
        // Ellipsoïde → sphère unité.
        let k = DVec3::new(1.0 / A, 1.0 / A, 1.0 / (A * (1.0 - F)));
        let (a, b) = (o * k, d * k);
        let (aa, bb, cc) = (b.dot(b), a.dot(b), a.dot(a) - 1.0);
        let disc = bb * bb - aa * cc;
        if disc < 0.0 {
            return None;
        }
        let t = (-bb - disc.sqrt()) / aa;
        (t > 0.0).then(|| geodesie::depuis_ecef((o + d * t).to_array()))
    }

    /// Point visible depuis `oeil` (sur la face tournée vers la caméra).
    pub fn face(&self, g: Geo, oeil: DVec3) -> bool {
        let s = self.scene(geodesie::ecef(g));
        (self.m * DVec3::from_array(geodesie::unitaire(g))).dot(oeil - s) > 0.0
    }

    /// Déplace le point visé de (est, nord) mètres.
    pub fn pousser(&mut self, est: f64, nord: f64) {
        let r = geodesie::RAYON_MOYEN;
        self.g.lat = (self.g.lat + (nord / r).to_degrees()).clamp(-85.0, 85.0);
        self.g.lon = tour(self.g.lon + (est / r / self.g.lat.to_radians().cos().max(0.05)).to_degrees());
    }

    /// Entre et sort du mode globe selon la distance `dist` de la caméra.
    pub fn passer(&mut self, centre: Pos, dist: f32) -> Passage {
        if !self.actif {
            if let Some(g) = geodesie::geo_de(centre) {
                self.g = g;
                self.nord = geodesie::nord(centre.tile.zone(), g).unwrap_or(self.nord);
            }
            if dist > G0 {
                self.actif = true;
            }
            return Passage::Reste;
        }
        let p = jouable(self.g, &self.territoires, MARGE_JOUABLE);
        if dist <= G0 {
            let Some(p) = p else { return Passage::Bloque };
            self.actif = false;
            if let Some(g) = geodesie::geo_de(p) {
                self.g = g;
                self.nord = geodesie::nord(p.tile.zone(), g).unwrap_or(self.nord);
            }
            return Passage::Descend(p);
        }
        // Au-dessus d'un territoire : son nord de grille, pour y descendre sans saut.
        if let Some(p) = p {
            self.nord = geodesie::nord(p.tile.zone(), self.g).unwrap_or(self.nord);
        }
        Passage::Reste
    }

    /// Repère de la frame : pose le point visé du globe en `cible_scene`.
    pub fn poser(&mut self, dist: f32, cible_scene: [f32; 2]) {
        let f = f64::from(lisse(G0, G0 * 6.0, dist));
        let ([nx, ny], k) = self.nord;
        let a = nx.atan2(ny) * (1.0 - f);
        let k = k + (1.0 - k) * f;
        let (s, c) = a.sin_cos();
        let (n, e) = (DVec3::new(s, c, 0.0), DVec3::new(c, -s, 0.0));
        let [re, rn, ru] = geodesie::repere(self.g).map(DVec3::from_array);
        // v → k (e (v·re) + n (v·rn) + z (v·ru))
        self.m = DMat3::from_cols(e, n, DVec3::Z) * DMat3::from_cols(re, rn, ru).transpose() * k;
        self.cible_ecef = DVec3::from_array(geodesie::ecef(self.g));
        self.cible_scene = DVec3::new(f64::from(cible_scene[0]), f64::from(cible_scene[1]), 0.0);
    }

    /// `Transform` (translation, rotation, échelle) d'un objet dont les sommets
    /// sont en ECEF relatifs à `c`.
    pub fn pose(&self, c: DVec3) -> (Vec3, Quat, f32) {
        let k = self.m.x_axis.length();
        let q = DQuat::from_mat3(&(self.m * (1.0 / k))).as_quat();
        ((self.cible_scene + self.m * (c - self.cible_ecef)).as_vec3(), q, k as f32)
    }
}

/// Vol de la caméra d'un territoire à un autre, par le globe : grand cercle,
/// distance en arc (logarithmique) qui monte au-dessus de `G0`.
#[derive(Debug, Clone, PartialEq)]
pub struct Vol {
    de: Geo,
    vers: Geo,
    /// Arrivée, et distance d'arrivée (m).
    pub arrivee: Pos,
    d0: f32,
    d1: f32,
    haut: f32,
    /// Durée (s) et temps écoulé.
    duree: f32,
    t: f32,
}

impl Vol {
    /// Vol de `de` (distance `d0`) vers `arrivee` (distance `d1`).
    pub fn new(de: Geo, d0: f32, arrivee: Pos, d1: f32) -> Option<Vol> {
        let vers = geodesie::geo_de(arrivee)?;
        let haut = d0.max(d1).max(G0 * 2.5).max(geodesie::distance(de, vers) as f32 * 0.75).min(DIST_MAX);
        let duree = (1.4 + (haut / d0.min(d1).max(1.0)).ln() * 0.42).clamp(1.5, 7.0);
        Some(Vol { de, vers, arrivee, d0, d1, haut, duree, t: 0.0 })
    }

    /// Seconde moitié du vol (descente vers l'arrivée).
    pub fn passe(&self) -> bool {
        self.t * 2.0 >= self.duree
    }

    /// Avance de `dt` s ; rend le point visé et la distance, et vrai à l'arrivée.
    pub fn avancer(&mut self, dt: f32) -> (Geo, f32, bool) {
        self.t = (self.t + dt).min(self.duree);
        let f = lisse(0.0, 1.0, self.t / self.duree);
        // Distance : log-interpolation avec une bosse jusqu'à `haut`.
        let (l0, l1, lh) = (self.d0.max(1.0).ln(), self.d1.max(1.0).ln(), self.haut.ln());
        let base = l0 + (l1 - l0) * f;
        let bosse = 4.0 * f * (1.0 - f);
        let d = (base + (lh - base).max(0.0) * bosse).exp();
        // Le déplacement se fait surtout en haut.
        let g = geodesie::entre(self.de, self.vers, f64::from(lisse(0.15, 0.85, self.t / self.duree)));
        (g, d, self.t >= self.duree)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn etendues() -> BTreeMap<u8, Etendue> {
        let mut e = BTreeMap::new();
        e.insert(0, Etendue { sud_ouest: TileId { ix: 60, iy: 6040 }, taille: [1200, 1060] });
        e.insert(
            3,
            Etendue { sud_ouest: TileId::from_zone(3, 310, 7630).unwrap_or(TileId { ix: 0, iy: 0 }), taille: [70, 60] },
        );
        e
    }

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    #[test]
    fn le_point_vise_tombe_sur_la_cible() {
        let mut g = Globe::new(BREST);
        g.poser(G0, [12.0, -7.0]);
        let s = g.scene(geodesie::ecef(g.g));
        assert!((s - DVec3::new(12.0, -7.0, 0.0)).length() < 1e-6);
        // Un point à 1 km à l'est de la grille tombe à ~1 km dans la scène (repère de la grille).
        let Some(e) = geodesie::geo_de(BREST.offset([1000.0, 0.0])) else { panic!() };
        let d = g.scene(geodesie::ecef(e)) - s;
        assert!((d.x - 1000.0).abs() < 1.0 && d.y.abs() < 1.0, "{d:?}");
        // Rayon vertical au-dessus du point visé : il retombe dessus.
        let Some(h) = g.sous(DVec3::new(12.0, -7.0, 1e6), DVec3::NEG_Z) else { panic!() };
        assert!(geodesie::distance(h, g.g) < 1.0);
        assert!(g.face(g.g, DVec3::new(0.0, 0.0, 1e6)));
        assert!(!g.face(Geo { lat: -48.0, lon: 175.0 }, DVec3::new(0.0, 0.0, 1e6)));
    }

    #[test]
    fn bascule_et_retour() {
        let mut g = Globe { territoires: etendues(), ..Globe::new(BREST) };
        assert_eq!(g.passer(BREST, G0 * 2.0), Passage::Reste);
        assert!(g.actif);
        // Au-dessus de l'Atlantique : on reste sur le globe.
        g.g = Geo { lat: 40.0, lon: -30.0 };
        assert_eq!(g.passer(BREST, G0 * 0.5), Passage::Bloque);
        assert!(g.actif);
        // Au-dessus de La Réunion : on y redescend.
        g.g = Geo { lat: -21.1, lon: 55.5 };
        let Passage::Descend(p) = g.passer(BREST, G0 * 0.5) else { panic!() };
        assert_eq!(p.tile.zone(), 3);
        assert!(!g.actif);
    }

    #[test]
    fn un_clic_va_au_territoire_le_plus_proche() {
        let mut g = Globe { territoires: etendues(), ..Globe::new(BREST) };
        let ici = |z: u8, x: i32, y: i32| TileId::from_zone(z, x, y).unwrap_or(BREST.tile);
        g.territoires.insert(1, Etendue { sud_ouest: ici(1, 470, 1_590), taille: [270, 420] });
        g.territoires.insert(2, Etendue { sud_ouest: ici(2, 80, 230), taille: [350, 410] });
        let zone = |lat, lon| g.lieu(Geo { lat, lon }).map(|p| p.tile.zone());
        // Fort-de-France et Cayenne sont dans les deux projections, chacune dans un seul territoire.
        assert_eq!(zone(14.60, -61.07), Some(1));
        assert_eq!(zone(4.93, -52.33), Some(2));
        assert_eq!(zone(5.50, -51.90), Some(2), "au large de la Guyane");
        assert_eq!(zone(40.0, -30.0), None, "au milieu de l'Atlantique");
        assert_eq!(Globe::new(BREST).lieu(Geo { lat: 48.4, lon: -4.5 }), None, "index pas encore lu");
    }

    #[test]
    fn vol_de_brest_a_la_reunion() {
        let Some(de) = geodesie::geo_de(BREST) else { panic!() };
        let Some(arr) = jouable(Geo { lat: -21.1, lon: 55.5 }, &etendues(), 0) else { panic!() };
        let Some(mut v) = Vol::new(de, 1000.0, arr, 150_000.0) else { panic!() };
        let mut max = 0.0f32;
        let mut fin = false;
        for _ in 0..1000 {
            let (_, d, f) = v.avancer(0.02);
            max = max.max(d);
            fin = f;
            if f {
                break;
            }
        }
        assert!(fin);
        assert!(max > G0 * 2.0, "{max}");
        let (g, d, _) = v.avancer(0.0);
        assert!((d - 150_000.0).abs() < 1.0);
        assert!(geodesie::distance(g, Geo { lat: -21.1, lon: 55.5 }) < 60_000.0);
    }
}
