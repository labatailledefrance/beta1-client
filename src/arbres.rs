//! Arbres (B-04, E-01) : semés au chargement d'une tile d'après l'occupation
//! du sol à 2 m, jamais stockés ; logique pure, testée en natif.
//!
//! La BD TOPO ne décrit que des surfaces (forêts de feuillus, de conifères,
//! mixtes, bois, haies, landes, vergers, peupleraies) : chaque case candidate
//! tire, par hachage de sa position, s'il y pousse un arbre, son essence, sa
//! taille et son orientation. Même tile → mêmes arbres, sur toutes les
//! machines, comme une graine de génération procédurale.
//!
//! Rendu : maillages low-poly fusionnés par morceau de 250 m (comme les
//! bâtiments), en deux niveaux de détail ; chaque sommet porte son poids de
//! flexion (0 au pied, 1 à la cime) et la phase de son arbre, que le shader
//! `arbres.wesl` plie dans le sens du vent.

use beta1_common::geo::TileId;
use beta1_common::tile::codes::{OCC_FORESHORE, OCC_SALT, OCC_SEA, OCC_WATER};

use crate::batiments::hacher;
use crate::relief::{Maillage, Sol, lineaire};
use crate::sol::{COTE, classe};

/// Côté d'un morceau (m).
pub const MORCEAU: f32 = 250.0;
/// Morceaux par tile (4 × 4).
pub const MORCEAUX: usize = 16;

/// Essence, d'après la classe de végétation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Essence {
    /// Chêne, hêtre, châtaignier… : houppe ronde.
    Feuillu,
    /// Pin, sapin, épicéa : étages de cônes.
    Conifere,
    /// Peuplier : houppe étroite et haute.
    Peuplier,
    /// Arbre fruitier : petit, houppe ronde.
    Fruitier,
    /// Arbuste de lande ou de haie.
    Buisson,
}

/// Un arbre : position (m depuis le centre de la tile), essence, hauteur (m), rotation (rad).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arbre {
    pub pos: [f32; 2],
    pub essence: Essence,
    pub hauteur: f32,
    pub rotation: f32,
    /// Graine : teinte et phase du vent.
    pub graine: u32,
}

/// Tirage dans [0, 1[.
fn tirage(h: u64, k: u64) -> f32 {
    (hacher(h ^ k.wrapping_mul(0x9E37_79B9)) >> 40) as f32 / (1u64 << 24) as f32
}

/// Règle de semis d'une classe de végétation (quartet bas de l'occupation) :
/// pas de la grille des candidats (cases de 2 m), probabilité, essences.
fn regle(vegetation: u8) -> Option<(usize, f32)> {
    Some(match vegetation {
        // Forêts fermées : un candidat tous les 6 m.
        1..=3 => (3, 0.72),
        // Bois.
        4 => (3, 0.55),
        // Haie : chaque case de 2 m de la haie.
        5 => (1, 0.2),
        // Lande ligneuse : quelques arbustes.
        6 => (3, 0.12),
        // Verger : rangs de 8 m.
        7 => (4, 0.9),
        // Peupleraie : rangs de 6 m.
        9 => (3, 0.92),
        // Forêt ouverte.
        10 => (3, 0.3),
        // Vigne et le reste : rien.
        _ => return None,
    })
}

/// Essence et hauteur d'un arbre de la classe `vegetation`, tirées par `h`.
fn essence(vegetation: u8, h: u64) -> (Essence, f32) {
    let t = tirage(h, 11);
    let taille = |a: f32, b: f32| a + (b - a) * tirage(h, 12);
    match vegetation {
        2 => (Essence::Conifere, taille(13.0, 24.0)),
        3 | 10 if t < 0.45 => (Essence::Conifere, taille(11.0, 22.0)),
        5 if t < 0.35 => (Essence::Buisson, taille(2.0, 4.0)),
        5 => (Essence::Feuillu, taille(6.0, 13.0)),
        6 => (Essence::Buisson, taille(1.2, 3.0)),
        7 => (Essence::Fruitier, taille(3.5, 6.0)),
        9 => (Essence::Peuplier, taille(18.0, 26.0)),
        4 if t < 0.15 => (Essence::Conifere, taille(10.0, 18.0)),
        _ => (Essence::Feuillu, taille(10.0, 20.0)),
    }
}

/// Sème les arbres d'une tile : `occupation` brute (500 × 500, ligne 0 au sud)
/// et `classes` du sol (`sol::classes` : routes, pavés et bâti déjà posés
/// dessus, aucun arbre n'y pousse).
pub fn semer(tile: TileId, occupation: &[u8], classes: &[u8]) -> Vec<Arbre> {
    let mut v = Vec::new();
    if occupation.len() != COTE * COTE || classes.len() != COTE * COTE {
        return v;
    }
    let graine_tile = hacher(u64::from(tile.ix as u32) << 32 | u64::from(tile.iy as u32));
    for j in 0..COTE {
        for i in 0..COTE {
            let k = j * COTE + i;
            let o = occupation[k];
            if o & (OCC_WATER | OCC_FORESHORE | OCC_SEA | OCC_SALT) != 0
                || !matches!(classes[k], classe::FORET | classe::LANDE | classe::VERGER)
            {
                continue;
            }
            let veg = o & 15;
            let Some((pas, p)) = regle(veg) else { continue };
            if i % pas != 0 || j % pas != 0 {
                continue;
            }
            let h = hacher(graine_tile ^ (k as u64).wrapping_mul(0x2545_F491_4F6C_DD1D));
            if tirage(h, 1) >= p {
                continue;
            }
            // Vergers et peupleraies en rangs, le reste dispersé dans sa case.
            let jeu = if matches!(veg, 7 | 9) { 0.3 } else { pas as f32 * 2.0 * 0.9 };
            let x = i as f32 * 2.0 - 500.0 + 1.0 + (tirage(h, 2) - 0.5) * jeu;
            let y = j as f32 * 2.0 - 500.0 + 1.0 + (tirage(h, 3) - 0.5) * jeu;
            let (essence, hauteur) = essence(veg, h);
            v.push(Arbre {
                pos: [x.clamp(-499.9, 499.9), y.clamp(-499.9, 499.9)],
                essence,
                hauteur,
                rotation: tirage(h, 4) * std::f32::consts::TAU,
                graine: (h >> 7) as u32,
            });
        }
    }
    v
}

/// Morceau (0 à 15) d'un point de la tile.
pub fn morceau(p: [f32; 2]) -> usize {
    let c = |v: f32| (((v + 500.0) / MORCEAU) as usize).min(3);
    c(p[1]) * 4 + c(p[0])
}

/// Centre d'un morceau (m depuis le centre de la tile).
pub fn centre_morceau(k: usize) -> [f32; 2] {
    [(k % 4) as f32 * MORCEAU - 375.0, (k / 4) as f32 * MORCEAU - 375.0]
}

/// Arbres d'une tile, rangés par morceau.
#[derive(Debug, Clone, Default)]
pub struct Foret {
    pub arbres: Vec<Arbre>,
    pub morceaux: [Vec<u32>; MORCEAUX],
}

impl Foret {
    /// Range des arbres par morceau.
    pub fn new(arbres: Vec<Arbre>) -> Foret {
        let mut morceaux: [Vec<u32>; MORCEAUX] = Default::default();
        for (k, a) in arbres.iter().enumerate() {
            morceaux[morceau(a.pos)].push(k as u32);
        }
        Foret { arbres, morceaux }
    }

    /// Maillage du morceau `k` posé sur `sol` ; `detail` : niveau fin (sinon une forme par arbre).
    pub fn mailler(&self, k: usize, sol: &Sol, detail: bool) -> Maillage {
        let mut m = Maillage::default();
        for &i in &self.morceaux[k] {
            let a = &self.arbres[i as usize];
            let z = sol.altitude(a.pos) - 0.2;
            arbre(&mut m, a, z, detail);
        }
        m
    }
}

fn teinte(c: [u8; 3], f: f32) -> [f32; 4] {
    [lineaire(c[0]) * f, lineaire(c[1]) * f, lineaire(c[2]) * f, 1.0]
}

/// Constructeur de faces plates (low-poly) : chaque triangle a ses sommets.
struct Pose<'a> {
    m: &'a mut Maillage,
    base: f32,
    hauteur: f32,
    phase: f32,
}

impl Pose<'_> {
    fn triangle(&mut self, p: [[f32; 3]; 3], c: [f32; 4]) {
        let u = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
        let v = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
        let n = [n[0] / l, n[1] / l, n[2] / l];
        let i0 = self.m.positions.len() as u32;
        for q in p {
            self.m.positions.push(q);
            self.m.normales.push(n);
            self.m.couleurs.push(c);
            let poids = ((q[2] - self.base) / self.hauteur).clamp(0.0, 1.0);
            self.m.uv.push([poids, self.phase]);
        }
        self.m.indices.extend_from_slice(&[i0, i0 + 1, i0 + 2]);
    }

    /// Cône de `n` côtés : anneau de rayon `r` à `z0`, pointe à `z1` (vers le haut ou le bas).
    #[allow(clippy::too_many_arguments)]
    fn cone(&mut self, c: [f32; 2], r: f32, n: usize, z0: f32, z1: f32, rot: f32, couleur: [f32; 4]) {
        let pt = |k: usize| {
            let a = rot + k as f32 * std::f32::consts::TAU / n as f32;
            [c[0] + r * a.cos(), c[1] + r * a.sin(), z0]
        };
        let pointe = [c[0], c[1], z1];
        for k in 0..n {
            let (a, b) = (pt(k), pt(k + 1));
            // Sens direct vu de l'extérieur.
            if z1 >= z0 { self.triangle([a, b, pointe], couleur) } else { self.triangle([b, a, pointe], couleur) }
        }
    }

    /// Tronc : prisme de `n` côtés.
    fn tronc(&mut self, c: [f32; 2], r: f32, z0: f32, z1: f32, couleur: [f32; 4]) {
        let n = 4;
        let pt = |k: usize, z: f32| {
            let a = k as f32 * std::f32::consts::TAU / n as f32 + 0.4;
            [c[0] + r * a.cos(), c[1] + r * a.sin(), z]
        };
        for k in 0..n {
            let (a, b, c2, d) = (pt(k, z0), pt(k + 1, z0), pt(k + 1, z1), pt(k, z1));
            self.triangle([a, b, c2], couleur);
            self.triangle([a, c2, d], couleur);
        }
    }
}

/// Un arbre dans `m`, pied à l'altitude `z`.
fn arbre(m: &mut Maillage, a: &Arbre, z: f32, detail: bool) {
    let g = u64::from(a.graine);
    let f = 0.8 + 0.4 * tirage(g, 1);
    let h = a.hauteur;
    let c = a.pos;
    let rot = a.rotation;
    let mut p = Pose { m, base: z, hauteur: h, phase: tirage(g, 2) };
    let bois = teinte([84, 66, 48], 1.0);
    match a.essence {
        Essence::Feuillu | Essence::Fruitier | Essence::Buisson => {
            let (couleur, fut, large) = match a.essence {
                Essence::Fruitier => ([96, 116, 58], 0.35f32, 0.5),
                Essence::Buisson => ([82, 94, 52], 0.0, 0.55),
                _ => ([70, 92, 46], 0.3, 0.33),
            };
            let (haut, bas) = (teinte(couleur, f), teinte(couleur, f * 0.72));
            let r = h * large;
            // Houppe : deux cônes opposés, du fût à la cime.
            let (z0, z1) = (z + h * fut.max(0.05), z + h);
            let zm = z0 + (z1 - z0) * 0.45;
            let n = if detail { 6 } else { 4 };
            p.cone(c, r, n, zm, z1, rot, haut);
            p.cone(c, r, n, zm, z0, rot, bas);
            if detail {
                if fut > 0.0 {
                    p.tronc(c, (h * 0.025).max(0.12), z - 0.3, z0 + 0.5, bois);
                }
                if a.essence == Essence::Feuillu {
                    // Seconde houppe, décalée : silhouette moins régulière.
                    let d = r * 0.5;
                    let c2 = [c[0] + d * rot.cos(), c[1] + d * rot.sin()];
                    let (y0, y1) = (z0 + (z1 - z0) * 0.3, z1 - (z1 - z0) * 0.1);
                    let ym = y0 + (y1 - y0) * 0.5;
                    let clair = teinte(couleur, f * 1.12);
                    p.cone(c2, r * 0.7, 5, ym, y1, rot + 0.5, clair);
                    p.cone(c2, r * 0.7, 5, ym, y0, rot + 0.5, haut);
                }
            }
        }
        Essence::Conifere => {
            let vert = [44, 70, 48];
            let r = h * 0.2;
            if detail {
                p.tronc(c, (h * 0.02).max(0.12), z - 0.3, z + h * 0.3, bois);
                // Trois étages, du plus large au plus étroit.
                for (k, (y0, y1, rr)) in
                    [(0.18, 0.62, 1.0), (0.42, 0.85, 0.75), (0.65, 1.0, 0.5)].into_iter().enumerate()
                {
                    p.cone(
                        c,
                        r * rr,
                        6,
                        z + h * y0,
                        z + h * y1,
                        rot + k as f32,
                        teinte(vert, f * (0.85 + 0.1 * k as f32)),
                    );
                }
            } else {
                p.cone(c, r, 4, z + h * 0.15, z + h, rot, teinte(vert, f));
            }
        }
        Essence::Peuplier => {
            let (haut, bas) = (teinte([88, 108, 52], f), teinte([88, 108, 52], f * 0.75));
            let r = h * 0.11;
            let (z0, z1) = (z + h * 0.2, z + h);
            let zm = z0 + (z1 - z0) * 0.35;
            let n = if detail { 6 } else { 4 };
            p.cone(c, r, n, zm, z1, rot, haut);
            p.cone(c, r, n, zm, z0, rot, bas);
            if detail {
                p.tronc(c, 0.18, z - 0.3, z0 + 0.5, bois);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::tile::relief::Nodes;

    const TILE: TileId = TileId { ix: 102, iy: 6848 };

    /// Occupation uniforme de la classe `veg`, classes forêt.
    fn uniforme(veg: u8) -> (Vec<u8>, Vec<u8>) {
        (vec![veg; COTE * COTE], vec![classe::FORET; COTE * COTE])
    }

    #[test]
    fn semis_deterministe_et_dense() {
        let (o, c) = uniforme(1);
        let a = semer(TILE, &o, &c);
        assert_eq!(a, semer(TILE, &o, &c));
        // Forêt fermée : un candidat tous les 6 m, 72 % : environ 20 000 arbres au km².
        assert!((17_000..23_000).contains(&a.len()), "{}", a.len());
        assert!(a.iter().all(|x| x.essence == Essence::Feuillu && (10.0..=20.0).contains(&x.hauteur)));
        assert!(a.iter().all(|x| x.pos[0].abs() < 500.0 && x.pos[1].abs() < 500.0));
        // Autre tile, autres arbres.
        assert_ne!(semer(TileId { ix: 103, iy: 6848 }, &o, &c)[..10], a[..10]);
    }

    #[test]
    fn rien_sur_les_routes_l_eau_et_la_prairie() {
        let (mut o, mut c) = uniforme(2);
        // Moitié sud : route ; quart nord-ouest : eau.
        for j in 0..COTE {
            for i in 0..COTE {
                if j < 250 {
                    c[j * COTE + i] = classe::ASPHALTE;
                } else if i < 250 {
                    o[j * COTE + i] |= OCC_WATER;
                }
            }
        }
        let a = semer(TILE, &o, &c);
        assert!(!a.is_empty());
        assert!(a.iter().all(|x| x.pos[1] > -2.0 && x.pos[0] > -2.0), "{:?}", a.iter().find(|x| x.pos[1] <= -2.0));
        assert!(a.iter().all(|x| x.essence == Essence::Conifere));
        let (o, _) = uniforme(0);
        assert!(semer(TILE, &o, &vec![classe::PRAIRIE; COTE * COTE]).is_empty());
        let (o, c) = uniforme(8);
        assert!(semer(TILE, &o, &c).is_empty(), "vigne");
        assert!(semer(TILE, &[], &[]).is_empty());
    }

    #[test]
    fn morceaux_et_maillage() {
        assert_eq!(morceau([-499.0, -499.0]), 0);
        assert_eq!(morceau([499.0, 499.0]), 15);
        assert_eq!(morceau([-100.0, 300.0]), 13);
        assert_eq!(centre_morceau(0), [-375.0, -375.0]);
        let (o, c) = uniforme(3);
        let f = Foret::new(semer(TILE, &o, &c));
        assert_eq!(f.morceaux.iter().map(Vec::len).sum::<usize>(), f.arbres.len());
        let nodes = Nodes { side: 501, step: 2, cm: vec![1000; 501 * 501] };
        let sol = Sol::new(&nodes, Some(&o)).unwrap();
        let fin = f.mailler(5, &sol, true);
        let gros = f.mailler(5, &sol, false);
        let n = f.morceaux[5].len();
        assert!(fin.indices.len() > gros.indices.len() * 2);
        assert!(gros.indices.len() / 3 <= n * 8);
        // Sol à 10 m : pieds au sol, poids de flexion 0 en bas et 1 à la cime.
        assert!(fin.positions.iter().all(|p| p[2] >= 9.4));
        assert!(fin.uv.iter().all(|u| (0.0..=1.0).contains(&u[0]) && (0.0..1.0).contains(&u[1])));
        assert!(fin.uv.iter().any(|u| u[0] == 1.0) && fin.uv.iter().any(|u| u[0] == 0.0));
        assert_eq!(fin.positions.len(), fin.normales.len());
        assert_eq!(fin.positions.len(), fin.couleurs.len());
        assert_eq!(fin.indices.len(), fin.positions.len());
    }
}
