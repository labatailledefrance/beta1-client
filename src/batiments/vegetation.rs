//! Végétation des bâtiments abandonnés (B-02) : lierre, herbes folles au pied des murs, massifs.
//! Des panneaux de feuillage découpé, posés sur le sol de la tile.

use std::f32::consts::{PI, TAU};

use super::corps::{Corps, Cote};
use super::matiere::{Fini, Mat, Rvb};
use super::trousse::{P2, Trousse};

/// Panneau carré d'une matière ajourée, éclairci ou assombri d'un tirage.
fn feuille(m: &mut Trousse, q: &[[f32; 3]; 4], mat: Mat, c: Rvb, k: f32) {
    m.panneau(q, 1.0, Fini { mat, c }.fonce(k));
}

/// Lierre qui grimpe un mur depuis l'abscisse `s0`, en éventail, haut de `h`, large de `large`.
pub fn lierre(m: &mut Trousse, b: &Corps<'_>, c: &Cote, [s0, h, large]: [f32; 3], mat: Mat, teinte: Rvb) {
    let n = (h * large * 4.5).clamp(12.0, 90.0) as usize;
    let pied = b.sol(point(c, s0)).max(b.fond + 1.4);
    m.sur(c.a, c.b, |m, l| {
        for k in 0..n {
            let q = (k as f32 + m.alea.tirer()) / n as f32;
            let z = pied + h * q.powf(0.8) * (1.0 - 0.125 * m.alea.normale().abs());
            let w = large * (0.22 + 0.78 * (PI * (0.18 + q * 0.75).min(1.0)).sin());
            let x = (s0 + m.alea.normale() * 0.38 * w).clamp(0.1, (l - 0.1).max(0.1));
            let d = 0.62 * m.alea.entre(0.75, 1.25);
            let (r, i) = (m.alea.entre(-0.5, 0.5), m.alea.entre(-0.22, 0.02));
            let (c, s) = (r.cos() * d / 2.0, r.sin() * d / 2.0);
            let y = -0.09 - m.alea.entre(0.0, 0.09);
            let q = [[-c + s, -s - c], [c + s, s - c], [c - s, s + c], [-c - s, -s + c]]
                .map(|[u, v]| [x + u, y + i * v / d, z + v]);
            let g = m.alea.entre(0.7, 1.15);
            feuille(m, &q, mat, teinte, g);
        }
    });
}

fn point(c: &Cote, s: f32) -> P2 {
    let t = s / c.l.max(1e-3);
    [c.a[0] + (c.b[0] - c.a[0]) * t, c.a[1] + (c.b[1] - c.a[1]) * t]
}

/// Deux panneaux croisés plantés en (x, y), au sol `z`.
fn touffe(m: &mut Trousse, [x, y]: P2, z: f32, k: f32, teinte: Rvb) {
    let a = m.alea.entre(0.0, PI);
    for d in [0.0, PI / 2.0] {
        let (s, c) = (a + d).sin_cos();
        let (c, s) = (c * k * 0.55, s * k * 0.55);
        let g = m.alea.entre(0.75, 1.15);
        let (z0, z1) = (z - 0.03, z + k);
        let q = [[x - c, y - s, z0], [x + c, y + s, z0], [x + c, y + s, z1], [x - c, y - s, z1]];
        feuille(m, &q, Mat::Touffe, teinte, g);
    }
}

/// Herbes folles au pied des murs libres : `densite` touffes par mètre, hautes de `h`.
pub fn herbes(m: &mut Trousse, b: &Corps<'_>, densite: f32, h: f32, teinte: Rvb) {
    let cotes: Vec<Cote> = b.cotes().into_iter().filter(Cote::libre).collect();
    let total: f32 = cotes.iter().map(|c| c.l).sum();
    for _ in 0..((total * densite) as usize).min(140) {
        let mut s = m.alea.tirer() * total;
        let Some(c) = cotes.iter().find(|c| {
            let dedans = s <= c.l;
            if !dedans {
                s -= c.l;
            }
            dedans
        }) else {
            continue;
        };
        let e = m.alea.entre(0.05, 0.38);
        let n = [(c.b[1] - c.a[1]) / c.l, -(c.b[0] - c.a[0]) / c.l];
        let p = point(c, s);
        let p = [p[0] + n[0] * e, p[1] + n[1] * e];
        let k = h * m.alea.entre(0.5, 1.3);
        touffe(m, p, b.sol(p), k, teinte);
    }
}

/// Massif : panneaux de feuilles en boule, de rayon `r` et de hauteur `h`, posé en (x, y, z).
pub fn massif(m: &mut Trousse, [x, y, z]: [f32; 3], [r, h]: P2, (mat, n): (Mat, usize), teinte: Rvb) {
    for _ in 0..n {
        let (a, b) = (m.alea.entre(0.0, TAU), m.alea.entre(0.1, 1.35));
        let (ca, sa, cb, sb) = (a.cos(), a.sin(), b.cos(), b.sin());
        let p = [x + r * ca * cb * 0.75, y + r * sa * cb * 0.75, z + h * sb * 0.8];
        let d = r * m.alea.entre(0.55, 0.85);
        let t = a + PI / 2.0 + m.alea.entre(-0.5, 0.5);
        let (c, s) = (t.cos() * d, t.sin() * d);
        let (nx, ny) = (ca * 0.35 * d, sa * 0.35 * d);
        let g = m.alea.entre(0.65, 1.15) * (0.7 + 0.4 * sb);
        let q = [
            [p[0] - c + nx, p[1] - s + ny, p[2] - d * 0.8],
            [p[0] + c + nx, p[1] + s + ny, p[2] - d * 0.8],
            [p[0] + c - nx, p[1] + s - ny, p[2] + d],
            [p[0] - c - nx, p[1] - s - ny, p[2] + d],
        ];
        feuille(m, &q, mat, teinte, g);
    }
}

/// Massif au pied d'un mur : abscisse `s`, rayon `r`, sur le sol.
pub fn massif_au_pied(m: &mut Trousse, b: &Corps<'_>, c: &Cote, [s, r]: P2, mat: Mat, teinte: Rvb) {
    let n = [(c.b[1] - c.a[1]) / c.l.max(1e-3), -(c.b[0] - c.a[0]) / c.l.max(1e-3)];
    let p = point(c, s.clamp(0.0, c.l));
    let p = [p[0] + n[0] * (r * 0.9), p[1] + n[1] * (r * 0.9)];
    massif(m, [p[0], p[1], b.sol(p)], [r, r * 1.3], (mat, 22), teinte);
}

/// Lierre tiré au sort sur un mur libre assez long, loin de la porte.
pub fn lierre_au_hasard(m: &mut Trousse, b: &Corps<'_>, chance: f32) {
    if !m.alea.chance(chance) {
        return;
    }
    let cotes: Vec<Cote> = b.cotes().into_iter().filter(|c| c.libre() && c.l > 2.5).collect();
    if cotes.is_empty() {
        return;
    }
    let c = m.alea.parmi(&cotes);
    let s = m.alea.entre(0.1, 0.9) * c.l;
    if b.porte_sur(&c).is_some_and(|p| (p - s).abs() < 2.2) {
        return;
    }
    let h = m.alea.entre(0.45, 0.95) * b.h.min(9.0);
    let large = m.alea.entre(1.8, 3.6).min(c.l * 0.6);
    lierre(m, b, &c, [s, h, large], Mat::Lierre, [1.0; 3]);
}

#[cfg(test)]
mod tests {
    use super::super::corps::Releve;
    use super::super::corps::tests::{sol_plat, style};
    use super::*;

    #[test]
    fn au_pied_des_murs() {
        let (sol, st) = (sol_plat(), style());
        let anneaux = [vec![[0.0, 0.0], [12.0, 0.0], [12.0, 8.0], [0.0, 8.0]]];
        let r = Releve {
            anneaux: &anneaux,
            porte: Some([6.0, 0.0]),
            h: 6.0,
            dz: None,
            niveaux: None,
            materiaux: (1, 1),
            second: 0,
            sols: [0.0, 0.0],
            graine: 1,
        };
        let b = Corps::new(&r, &[], &sol, &st).unwrap_or_else(|| panic!());
        let mut m = Trousse::new(9);
        herbes(&mut m, &b, 1.0, 0.5, [1.0; 3]);
        assert!(m.plein.indices.is_empty() && !m.ajoure.indices.is_empty());
        // Plantées dehors, contre les murs.
        for q in m.ajoure.positions.as_chunks::<4>().0 {
            let c = [(q[0][0] + q[1][0]) / 2.0, (q[0][1] + q[1][1]) / 2.0];
            assert!(!super::super::trousse::dedans(c, &b.p) && c[0].abs() < 6.5 && c[1].abs() < 4.5, "{c:?}");
        }
        let f = b.facade().unwrap();
        lierre(&mut m, &b, &f, [2.0, 4.0, 2.0], Mat::Lierre, [1.0; 3]);
        massif_au_pied(&mut m, &b, &f, [3.0, 0.6], Mat::Fleurs, [1.0; 3]);
        assert!(m.ajoure.positions.iter().all(|p| p[2] > -1.5 && p[2] < 6.0));
    }
}
