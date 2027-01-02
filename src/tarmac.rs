//! Surfaces revêtues des aérodromes, en logique pure (B-07) : pistes, voies de circulation et aires de stationnement, telles
//! que la BD TOPO les donne, souvent fondues en une seule emprise.
//!
//! Chaque tile dessine sa part, découpée selon les triangles mêmes du relief, au niveau de détail du moment : aucune bosse ne
//! la traverse, aucun jour ne passe dessous. Les marquages ([`profil::PISTE`], tracés par `routes.wesl`) suivent l'axe que le
//! serveur donne à la piste : ce qu'on voit est ce dont un avion se sert.
//!
//! Analogie : un autocollant sur un ballon à facettes, coupé aux arêtes pour épouser chaque facette.

use std::collections::HashMap;

use beta1_common::piste::Piste;
use beta1_common::tile::codes::PLACE_KINDS;
use beta1_common::tile::sections::{Geometry, Place, Ring};

use crate::relief::{COTE, Maillage, PAS, Sol, saut};
use crate::routes::{couper, profil};

type Point = [f32; 2];

/// Au-dessus du relief (m) : moins qu'une route, qui passe dessus.
const DESSUS: f32 = 0.03;
/// Demi-côté d'une tile (m).
const DEMI_TILE: f32 = beta1_common::geo::TILE_SIZE / 2.0;
/// Une piste plus courte (m) ne porte pas de marquages : voies de circulation et aires sont rangées avec les pistes.
const MARQUEE: f32 = 500.0;

/// Une emprise revêtue, dans le repère de la tile qui la range.
#[derive(Debug, Clone, PartialEq)]
pub struct Revetement {
    triangles: Vec<[Point; 3]>,
    /// Coins sud-ouest et nord-est.
    bornes: [Point; 2],
    /// La piste qui la traverse, si elle est assez longue pour ses marquages.
    piste: Option<Piste>,
}

/// Emprises revêtues parmi les lieux d'une tile.
pub fn des_lieux(lieux: &[Place]) -> Vec<Revetement> {
    let en_dur = |l: &&Place| {
        PLACE_KINDS.get(usize::from(l.kind)).is_some_and(|k| *k == "Piste") && l.detail.starts_with("Piste en dur")
    };
    let polygones = lieux.iter().filter(en_dur).flat_map(|l| match &l.geometry {
        Geometry::Polygons(p) => &p[..],
        _ => &[],
    });
    polygones.filter_map(|p| Revetement::new(p)).collect()
}

/// Triangles d'un polygone : anneau extérieur, puis trous.
fn trianguler(anneaux: &[Ring]) -> Vec<[Point; 3]> {
    let (mut plat, mut trous) = (Vec::new(), Vec::new());
    for (k, r) in anneaux.iter().enumerate() {
        if k > 0 {
            trous.push(plat.len() / 2);
        }
        plat.extend(r.iter().flatten().map(|x| f64::from(*x)));
    }
    let point = |i: usize| [plat[2 * i] as f32, plat[2 * i + 1] as f32];
    let sommets = earcutr::earcut(&plat, &trous, 2).unwrap_or_default();
    // Tous dans le sens direct, vus d'en haut.
    let direct = |t: &[usize; 3]| {
        let [a, b, c] = t.map(point);
        if (b[0] - a[0]) * (c[1] - a[1]) >= (b[1] - a[1]) * (c[0] - a[0]) { [a, b, c] } else { [a, c, b] }
    };
    sommets.as_chunks::<3>().0.iter().map(direct).collect()
}

/// Bornes de `points` le long de `axe`.
fn bornes(points: &[Point], axe: usize) -> (f32, f32) {
    points.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[axe]), b.max(p[axe])))
}

/// Tranches d'un polygone convexe le long de `axe`, une par carreau de `pas` m de la tile : leur rang, et ce qu'il en reste.
fn trancher(points: &[Point], axe: usize, pas: f32) -> impl Iterator<Item = (usize, Vec<Point>)> {
    let (min, max) = bornes(points, axe);
    let derniere = (2.0 * DEMI_TILE / pas) as usize - 1;
    let rang = |x: f32| ((x + DEMI_TILE) / pas).floor();
    let dedans = max > -DEMI_TILE && min < DEMI_TILE;
    let rangs = dedans.then(|| (rang(min).max(0.0) as usize, (rang(max).max(0.0) as usize).min(derniere)));
    rangs.into_iter().flat_map(|(a, b)| a..=b).filter_map(move |k| {
        let bas = k as f32 * pas - DEMI_TILE;
        let v = couper(&couper(points, |p| p[axe] - bas), |p| bas + pas - p[axe]);
        (v.len() >= 3).then_some((k, v))
    })
}

impl Revetement {
    fn new(anneaux: &[Ring]) -> Option<Revetement> {
        let triangles = trianguler(anneaux);
        let ((x0, x1), (y0, y1)) = (bornes(anneaux.first()?, 0), bornes(anneaux.first()?, 1));
        let piste = Piste::de_emprise(anneaux).filter(|p| p.longueur >= MARQUEE);
        (!triangles.is_empty()).then_some(Revetement { triangles, bornes: [[x0, y0], [x1, y1]], piste })
    }

    /// Elle déborde dans une tile ; `ici` : le centre de la tile qui la range, vu du centre de celle-là.
    pub fn touche(&self, ici: Point) -> bool {
        let [bas, haut] = self.bornes;
        (0..2).all(|k| haut[k] + ici[k] > -DEMI_TILE && bas[k] + ici[k] < DEMI_TILE)
    }

    /// Ajoute à `m` sa part d'une tile au relief `sol`, maillé au niveau `niveau` ; `ici` : comme pour [`touche`](Self::touche).
    pub fn draper(&self, ici: Point, sol: &Sol, niveau: u8, m: &mut Maillage) {
        let mut nappe = Nappe { r: self, ici, sol, saut: saut(niveau), m, vus: HashMap::new() };
        let pas = PAS * nappe.saut as f32;
        for t in &self.triangles {
            let t = t.map(|p| [p[0] + ici[0], p[1] + ici[1]]);
            for (j, bande) in trancher(&t, 1, pas) {
                for (i, carreau) in trancher(&bande, 0, pas) {
                    // Les deux triangles du carreau, de part et d'autre de sa diagonale sud-ouest → nord-est.
                    let coin = [i as f32 * pas - DEMI_TILE, j as f32 * pas - DEMI_TILE];
                    let sous = |p: Point| (p[0] - coin[0]) - (p[1] - coin[1]);
                    nappe.poser(&couper(&carreau, sous));
                    nappe.poser(&couper(&carreau, |p| -sous(p)));
                }
            }
        }
    }
}

/// La part d'une emprise qui se maille dans une tile.
struct Nappe<'a> {
    r: &'a Revetement,
    ici: Point,
    sol: &'a Sol,
    saut: usize,
    m: &'a mut Maillage,
    /// Sommets déjà posés, au millimètre.
    vus: HashMap<(i32, i32), u32>,
}

impl Nappe<'_> {
    /// Un morceau convexe, en éventail.
    fn poser(&mut self, morceau: &[Point]) {
        let sommets: Vec<u32> = morceau.iter().map(|p| self.sommet(*p)).collect();
        for k in 2..sommets.len() {
            let t = [sommets[0], sommets[k - 1], sommets[k]];
            // Réduit à une arête : rien à voir.
            if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                self.m.indices.extend(t);
            }
        }
    }

    fn sommet(&mut self, p: Point) -> u32 {
        let cle = ((p[0] * 1000.0).round() as i32, (p[1] * 1000.0).round() as i32);
        if let Some(k) = self.vus.get(&cle) {
            return *k;
        }
        let k = self.m.positions.len() as u32;
        self.vus.insert(cle, k);
        self.m.positions.push([p[0], p[1], self.sol.altitude_au_pas(p, self.saut) + DESSUS]);
        self.m.normales.push(self.normale(p));
        // Le long de l'axe depuis son milieu, et l'écart à l'axe.
        let (uv, demi, longueur) = self.r.piste.map_or(([0.0; 2], 0.0, 0.0), |x| {
            let v = [p[0] - self.ici[0] - x.centre[0], p[1] - self.ici[1] - x.centre[1]];
            let (s, t) = (v[0] * x.axe[0] + v[1] * x.axe[1], v[1] * x.axe[0] - v[0] * x.axe[1]);
            ([s, t], x.largeur / 2.0, x.longueur)
        });
        self.m.uv.push(uv);
        self.m.uv_b.push([profil::PISTE, demi]);
        self.m.couleurs.push([longueur, 0.0, 0.0, 0.0]);
        k
    }

    /// Normale du relief, par différences centrées sur un carreau du niveau fin.
    fn normale(&self, p: Point) -> [f32; 3] {
        let bord = PAS * (COTE - 1) as f32 / 2.0;
        let pente = |k: usize| {
            let (mut a, mut b) = (p, p);
            (a[k], b[k]) = ((p[k] - PAS).max(-bord), (p[k] + PAS).min(bord));
            (self.sol.altitude(b) - self.sol.altitude(a)) / (b[k] - a[k])
        };
        let (dx, dy) = (pente(0), pente(1));
        let l = (dx * dx + dy * dy + 1.0).sqrt();
        [-dx / l, -dy / l, 1.0 / l]
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::routes::tests::sol_plat;

    /// Une emprise de `coins` (sens direct), sans trou.
    pub(crate) fn emprise(coins: [Point; 4]) -> Revetement {
        Revetement::new(&[coins.to_vec()]).unwrap()
    }

    /// Relief en vagues de 5 m, plus courtes que les carreaux des niveaux lointains.
    fn vagues() -> Sol {
        let mut sol = sol_plat(0.0);
        for (k, z) in sol.alt.iter_mut().enumerate() {
            let (i, j) = ((k % COTE) as f32, (k / COTE) as f32);
            *z = 20.0 + 5.0 * (i * 0.7).sin() * (j * 0.4).cos();
        }
        sol
    }

    fn aire(m: &Maillage) -> f32 {
        let croix = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|k| m.positions[k as usize]);
            ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
        };
        m.indices.as_chunks::<3>().0.iter().map(croix).sum()
    }

    #[test]
    fn elle_epouse_le_relief_a_chaque_niveau() {
        let sol = vagues();
        // De travers, à cheval sur le bord est de la tile : 120 m sur 40, dont la moitié ici.
        let r = emprise([[440.0, -20.0], [560.0, -20.0], [560.0, 20.0], [440.0, 20.0]]);
        for niveau in 0..4 {
            let mut m = Maillage::default();
            r.draper([0.0, 0.0], &sol, niveau, &mut m);
            assert!((aire(&m) - 60.0 * 40.0).abs() < 1.0, "niveau {niveau} : {} m²", aire(&m));
            for t in m.indices.as_chunks::<3>().0 {
                let p = t.map(|k| m.positions[k as usize]);
                let centre = [0, 1, 2].map(|k| (p[0][k] + p[1][k] + p[2][k]) / 3.0);
                let dessous = sol.altitude_au_pas([centre[0], centre[1]], saut(niveau));
                assert!((centre[2] - dessous - DESSUS).abs() < 2e-3, "niveau {niveau} : {centre:?} sur {dessous}");
            }
        }
    }

    #[test]
    fn chaque_tile_en_dessine_sa_part() {
        // Une piste de 1 200 m sur 30, rangée dans la tile du milieu : trois tiles la dessinent, bout à bout.
        let r = emprise([[-600.0, -15.0], [600.0, -15.0], [600.0, 15.0], [-600.0, 15.0]]);
        let sol = sol_plat(3.0);
        let parts: Vec<Maillage> = [1000.0, 0.0, -1000.0]
            .into_iter()
            .map(|x| {
                assert!(r.touche([x, 0.0]));
                let mut m = Maillage::default();
                r.draper([x, 0.0], &sol, 0, &mut m);
                m
            })
            .collect();
        assert!(!r.touche([2000.0, 0.0]) && !r.touche([0.0, 1000.0]));
        let aires: Vec<f32> = parts.iter().map(aire).collect();
        assert!(aires.iter().zip([3000.0, 30_000.0, 3000.0]).all(|(a, b)| (a - b).abs() < 1.0), "{aires:?}");
        // Les marquages se suivent d'une tile à l'autre : l'abscisse compte depuis le milieu de la piste.
        let bouts = |m: &Maillage| {
            let (a, b) = bornes(&m.uv, 0);
            [a.abs().min(b.abs()).round(), a.abs().max(b.abs()).round()]
        };
        assert_eq!([0, 1, 2].map(|k| bouts(&parts[k])), [[500.0, 600.0], [500.0, 500.0], [500.0, 600.0]]);
        assert_eq!((parts[1].couleurs[0][0].round(), parts[1].uv_b[0]), (1200.0, [profil::PISTE, 15.0]));
    }

    #[test]
    fn un_trou_reste_en_herbe_et_une_aire_n_a_pas_de_marques() {
        let carre = |d: f32| vec![[-d, -d], [d, -d], [d, d], [-d, d]];
        let r = Revetement::new(&[carre(50.0), carre(20.0)]).unwrap();
        let mut m = Maillage::default();
        r.draper([0.0, 0.0], &sol_plat(3.0), 0, &mut m);
        assert!((aire(&m) - (10_000.0 - 1600.0)).abs() < 1.0, "{} m²", aire(&m));
        assert!(m.couleurs.iter().all(|c| c[0] == 0.0), "trop courte pour une piste");
        assert!(m.normales.iter().all(|n| *n == [0.0, 0.0, 1.0]));
    }
}
