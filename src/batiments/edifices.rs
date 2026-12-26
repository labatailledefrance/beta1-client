//! Édifices uniques ou presque (B-02) : arcs de triomphe, amphithéâtres, phares. Leurs proportions
//! suivent l'emprise et la hauteur de la BD TOPO.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::corps::Corps;
use super::couverture::terrasse;
use super::famille::{Projet, taille, uni};
use super::matiere::{Fini, Mat, fini};
use super::natures::statue;
use super::ouvertures::{Claveaux, FEN, Fen, Ouv, Pan, Porte, claveaux, encadrement, fond, marches, noir, pan};
use super::trousse::{P2, P3, Trousse, aretes, decaler, dist};
use super::usages::boule;
use super::vegetation::{herbes, massif};

/// Arc de triomphe : arche de part en part, reliefs, frise, corniche, attique.
pub fn arc(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    // L'arche traverse la petite dimension.
    let tourne = b.profondeur() > b.largeur();
    let (l, d) = if tourne { (b.profondeur(), b.largeur()) } else { (b.largeur(), b.profondeur()) };
    m.en([0.0; 3], if tourne { FRAC_PI_2 } else { 0.0 }, |m| arc_de_face(m, b.fond, [l, d, b.h]));
    herbes(m, b, 0.3, 0.3, [1.0; 3]);
}

fn arc_de_face(m: &mut Trousse, fond_: f32, [l, d, h]: P3) {
    let (c, pi) = (taille(0xcbbfa4), taille(0xd6cbb2));
    // Échelle des ornements : 1 à l'Étoile.
    let k = h / 49.5;
    let (w, z) = ((l * 0.164).min(h * 0.2), h * 0.59);
    let (zc, zt) = (h * 0.657, h * 0.748);
    let (x, y) = (l / 2.0, d / 2.0);
    let p = [[-x, -y], [x, -y], [x, y], [-x, y]];
    // Arches de flanc sur les plus grands seulement.
    let (wb, zb) = (d * 0.19, h * 0.378);
    let flanc = k > 0.5;
    for (i, (a, e)) in aretes(&p).enumerate() {
        m.sur(a, e, |m, l| {
            let face = i % 2 == 0;
            let (w, z) = if face { (w, z) } else { (wb, zb) };
            if !face && !flanc {
                pan(m, &Pan::droit(l, fond_, zc, c), &[]);
                return;
            }
            let o = Ouv::axe(l / 2.0, w, 0.0, z).arc(w, 24).prof(0.01);
            pan(m, &Pan::droit(l, fond_, zc, c), std::slice::from_ref(&o));
            let cl = Claveaux { c: [pi, pi.fonce(0.95)], clef: Some(pi), l: 1.35 * k, s: 0.22 * k, n: 25 };
            claveaux(m, &o, &cl);
            for (u, s) in [(o.s0, -1.0f32), (o.s1, 1.0)] {
                let xs = if s > 0.0 { [u, u + 2.2 * k] } else { [u - 2.2 * k, u] };
                m.boite(xs, [-0.35 * k, 0.0], [z - w - 0.7 * k, z - w], pi, "Y");
            }
            m.boite([l / 2.0 - 0.75 * k, l / 2.0 + 0.75 * k], [-0.85 * k, 0.0], [z - 0.1, z + 1.75 * k], pi, "Y");
            for s in [-1.0, 1.0] {
                pile(m, l / 2.0 + s * (w + (l / 2.0 - w) / 2.0), [(l / 2.0 - w) * 0.42, h, k], face, (c, pi));
            }
        });
    }
    passage(m, (w, z), [-y, y], false, c);
    if flanc {
        for cotes in [[-x, -w], [w, x]] {
            passage(m, (wb, zb), cotes, true, c);
        }
    }
    entablement(m, &p, [zc, zt, h, k], (c, pi));
    // Drapeau sous la voûte.
    if k > 0.6 {
        for (i, t) in [0x24407a, 0xdcdcd6, 0xa83232].into_iter().enumerate() {
            let u = -1.8 + 1.2 * i as f32;
            let q = [
                [u, 0.0, z - 13.0 * k],
                [u + 1.2, 0.05, z - 13.0 * k],
                [u + 1.2, 0.05, z - 4.0 * k],
                [u, 0.0, z - 4.0 * k],
            ];
            m.deux_faces(&q, uni(t), uni(t));
        }
        m.tube([-2.1, 0.0, z - 4.0 * k], [2.1, 0.0, z - 4.0 * k], [0.06; 2], uni(0xc8b070), 6);
        m.tube([0.0, 0.0, z - 0.2], [0.0, 0.0, z - 4.0 * k], [0.04; 2], uni(0x2c2e2f), 5);
    }
}

/// Décor d'une pile : groupe sculpté sur son socle, bas-relief encadré.
fn pile(m: &mut Trousse, x: f32, [w, h, k]: P3, face: bool, (c, pi): (Fini, Fini)) {
    let zz = h * 0.424;
    if w < 0.7 {
        return;
    }
    if face {
        let zs = h * 0.113;
        m.boite([x - w * 0.86, x + w * 0.86], [-1.9 * k, 0.0], [-0.5, zs], pi, "Yz");
        m.boite([x - w * 0.92, x + w * 0.92], [-2.15 * k, 0.0], [zs, zs + 0.6 * k], pi, "Y");
        groupe(m, [x, zs + 0.6 * k], k, pi);
    }
    let (haut, pose) = (5.2 * k, if face { 9 } else { 5 });
    for z in [zz, zz + haut] {
        m.boite([x - w, x + w], [-0.3 * k, 0.0], [z - 0.2 * k, z + 0.25 * k], pi, "Y");
    }
    m.boite([x - w * 0.94, x + w * 0.94], [-0.05 * k, 0.0], [zz + 0.25 * k, zz + haut - 0.2 * k], c.fonce(0.9), "Y");
    for j in 0..pose {
        let u = x + w * 1.6 * (j as f32 / (pose - 1) as f32 - 0.5);
        let t = m.alea.entre(3.0, 3.9) * k;
        let bras = [[m.alea.entre(-0.6, 0.6), -0.15, m.alea.entre(-0.2, 0.6)]];
        statue(m, [u, -0.1 * k, zz + 0.3 * k], t, pi.fonce(0.96), &bras);
    }
}

/// Groupe sculpté : pyramide de figures.
fn groupe(m: &mut Trousse, [x, z]: P2, k: f32, fi: Fini) {
    let figures: [([f32; 4], P3); 8] = [
        ([-2.0, -1.2, 0.0, 4.6], [0.5, -0.3, 0.7]),
        ([-0.7, -1.6, 0.0, 5.2], [-0.4, -0.4, 0.8]),
        ([0.8, -1.6, 0.0, 5.0], [0.7, -0.2, 0.4]),
        ([2.1, -1.2, 0.0, 4.5], [-0.5, -0.3, 0.6]),
        ([-1.4, -0.7, 2.4, 4.6], [-0.6, -0.2, 0.8]),
        ([0.1, -0.8, 2.8, 4.8], [0.3, -0.4, 0.9]),
        ([1.5, -0.7, 2.3, 4.5], [0.7, -0.2, 0.7]),
        ([0.0, -0.6, 5.4, 5.2], [-0.9, -0.3, 0.7]),
    ];
    for ([dx, y, dz, h], b) in figures {
        let t = m.alea.entre(0.92, 1.03);
        statue(m, [x + dx * k, y * k, z + dz * k], h * k, fi.fonce(t), &[b, [-b[0], -0.25, -0.3]]);
    }
    for (w, d, a, e) in [(2.6, 1.2, 0.0, 2.6), (1.6, 0.7, 2.6, 5.6)] {
        m.boite([x - w * k, x + w * k], [-d * k, 0.0], [z + a * k, z + e * k], fi.fonce(0.9), "Yz");
    }
}

/// Passage voûté à caissons, de `y[0]` à `y[1]` ; `tourne` : le long de x.
fn passage(m: &mut Trousse, (w, z): (f32, f32), y: P2, tourne: bool, c: Fini) {
    let (n, mur) = (24usize, c.fonce(0.96));
    let (a, e) = if tourne { (-y[1], -y[0]) } else { (y[0], y[1]) };
    m.en([0.0; 3], if tourne { FRAC_PI_2 } else { 0.0 }, |m| {
        for (x, r) in [(-w, false), (w, true)] {
            m.poly_r(&[[x, a, -1.0], [x, e, -1.0], [x, e, z - w], [x, a, z - w]], mur, !r);
        }
        let v = |k: usize, r: f32| {
            let (s, c) = (PI * k as f32 / n as f32).sin_cos();
            [-w * r * c, z - w + w * r * s]
        };
        let nb = ((e - a) / (w * 0.4).max(0.8)).round().clamp(1.0, 14.0) as usize;
        for k in 0..n {
            let (p, q) = (v(k, 1.0), v(k + 1, 1.0));
            m.poly(&[[q[0], e, q[1]], [q[0], a, q[1]], [p[0], a, p[1]], [p[0], e, p[1]]], mur);
            if k % 3 != 1 {
                continue;
            }
            let (p, q) = (v(k, 0.985), v(k + 1, 0.985));
            for j in 0..nb {
                let g = |t: f32| a + (j as f32 + t) * (e - a) / nb as f32;
                let (ya, yb) = (g(0.18), g(0.82));
                m.poly(&[[q[0], yb, q[1]], [q[0], ya, q[1]], [p[0], ya, p[1]], [p[0], yb, p[1]]], c.fonce(0.62));
            }
        }
    });
}

/// Frise de figures, corniche à modillons, attique à boucliers.
fn entablement(m: &mut Trousse, p: &[P2], [zc, zt, h, k]: [f32; 4], (c, pi): (Fini, Fini)) {
    let v = |d: f32, z: f32| [d * k, z];
    let corniche = [
        v(0.0, zc - 0.9 * k),
        v(0.35, zc - 0.7 * k),
        v(0.35, zc),
        v(0.2, zc + 0.1 * k),
        v(0.2, zt - 1.8 * k),
        v(0.5, zt - 1.6 * k),
        v(0.5, zt - 1.2 * k),
        v(1.5, zt - 0.7 * k),
        v(1.7, zt - 0.3 * k),
        v(1.7, zt),
        v(0.0, zt + 0.15 * k),
    ];
    m.moulure(p, &corniche, pi, true);
    for (a, e) in aretes(p) {
        m.sur(a, e, |m, l| {
            let nb = ((l / (0.95 * k).max(0.4)) as usize).min(48);
            for i in 0..nb {
                let x = l * (i as f32 + 0.5) / nb as f32;
                let t = m.alea.entre(1.75, 2.15) * k;
                let bras = [[m.alea.entre(-0.5, 0.5), -0.1, m.alea.entre(-0.2, 0.5)]];
                statue(m, [x, -0.22 * k, zc + 0.12 * k], t, pi.fonce(0.97), &bras);
            }
            let nm = ((l / (1.3 * k).max(0.5)) as usize).min(40);
            for i in 0..nm {
                let x = l * (i as f32 + 0.5) / nm as f32;
                m.boite([x - 0.28 * k, x + 0.28 * k], [-1.35 * k, -0.4 * k], [zt - 1.25 * k, zt - 0.82 * k], pi, "Y");
            }
        });
    }
    let a = decaler(p, -0.5 * k, true);
    let zh = h - 1.6 * k;
    m.prisme(&a, [zt, zh], c, None);
    let couronne = [
        v(0.0, zh - 0.5 * k),
        v(0.35, zh - 0.3 * k),
        v(0.9, zh),
        v(0.9, zh + 0.45 * k),
        v(0.5, zh + 0.5 * k),
        v(0.5, h),
        v(-0.4, h),
        v(-0.4, zh),
    ];
    m.moulure(&a, &couronne, pi, true);
    m.plat(&decaler(&a, -0.3 * k, true), zh + 0.2 * k, c.fonce(0.85));
    for (p, e) in aretes(&a) {
        m.sur(p, e, |m, l| {
            let nb = ((l / (3.9 * k).max(1.4)).round() as usize).clamp(1, 12);
            for i in 0..=nb {
                let x = (l * i as f32 / nb as f32).clamp(0.5 * k, l - 0.5 * k);
                m.boite([x - 0.5 * k, x + 0.5 * k], [-0.28 * k, 0.0], [zt + 0.9 * k, zh - 0.3 * k], pi, "YzZ");
            }
            for i in 0..nb {
                let (x, z) = (l * (i as f32 + 0.5) / nb as f32, (zt + zh) / 2.0 + 0.35 * k);
                m.en([x, 0.0, z], 0.0, |m| {
                    for (r, y, t) in [(1.3, 0.18, 1.0), (1.0, 0.26, 0.9), (0.35, 0.34, 1.0)] {
                        let q: Vec<P2> = (0..20)
                            .map(|i| {
                                let (s, c) = (i as f32 * TAU / 20.0).sin_cos();
                                [r * k * c, r * k * s]
                            })
                            .collect();
                        m.plaque(&q, -y * k, pi.fonce(t));
                        for (a, b) in aretes(&q) {
                            let y = -y * k;
                            m.poly(&[[b[0], y, b[1]], [a[0], y, a[1]], [a[0], 0.0, a[1]], [b[0], 0.0, b[1]]], pi);
                        }
                    }
                });
            }
        });
    }
}

/// Point d'un contour vu du centre, à l'angle `t` ; le contour doit entourer le centre.
fn rayon(p: &[P2], t: f32) -> f32 {
    let (s, c) = t.sin_cos();
    aretes(p)
        .filter_map(|(a, b)| {
            let e = [b[0] - a[0], b[1] - a[1]];
            let det = c * -e[1] + s * e[0];
            if det.abs() < 1e-6 {
                return None;
            }
            let r = (a[0] * -e[1] + a[1] * e[0]) / det;
            let u = (c * a[1] - s * a[0]) / det;
            (r > 0.0 && (-1e-3..=1.001).contains(&u)).then_some(r)
        })
        .fold(0.0, f32::max)
}

/// Amphithéâtre : deux ordres d'arcades et attique, gradins vers l'arène.
pub fn arene(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (c, pi) = (taille(0xc2b392), taille(0xcfc2a2));
    // La hauteur de la BD TOPO est celle du haut des gradins ; la façade la dépasse.
    let creux = b.trous.first();
    let hg = b.h;
    let h = if creux.is_some() { hg / 0.705 } else { hg };
    let perimetre: f32 = aretes(&b.p).map(|(a, e)| dist(a, e)).sum();
    let n = ((perimetre / 6.4).round() as usize).clamp(6, 80);
    let v = reparti(&b.p, n, perimetre);
    let (z1, z2) = (h * 0.475, h * 0.90);
    m.egout = h;
    for (p, e) in aretes(&v) {
        m.sur(p, e, |m, l| travee_d_arene(m, l, [b.fond, z1, z2, h], (c, pi)));
    }
    for z in [z1, z2] {
        let r = [
            [0.0, z - 1.35],
            [0.14, z - 1.3],
            [0.14, z - 0.75],
            [0.28, z - 0.7],
            [0.28, z - 0.3],
            [0.75, z - 0.05],
            [0.85, z + 0.15],
            [0.0, z + 0.3],
        ];
        m.moulure(&v, &r, pi, true);
    }
    // Crête de l'attique, inégale.
    let dedans_ = decaler(&v, -1.6, true);
    for k in 0..n {
        let j = (k + 1) % n;
        let q = [v[k], v[j], dedans_[j], dedans_[k]];
        let dz = m.alea.parmi(&[0.0, 0.0, 0.0, 0.35]);
        m.prisme(&q, [h, h + 0.4 + dz], pi, Some(pi));
        let (a, e) = (dedans_[j], dedans_[k]);
        m.poly(&[[a[0], a[1], hg - 1.0], [e[0], e[1], hg - 1.0], [e[0], e[1], h], [a[0], a[1], h]], c);
    }
    match creux {
        Some(t) => cavea(m, [&dedans_, t], [b.fond, hg], c),
        None => terrasse(m, b, hg - 0.4, 0.1, pi, fini(Mat::Gravier, 0xa8a088)),
    }
}

/// Contour rééchantillonné en `n` points à pas égal.
fn reparti(p: &[P2], n: usize, perimetre: f32) -> Vec<P2> {
    let mut out = Vec::with_capacity(n);
    let pas = perimetre / n as f32;
    let mut reste = 0.0;
    for (a, b) in aretes(p) {
        let l = dist(a, b);
        while reste < l && out.len() < n {
            let t = reste / l;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            reste += pas;
        }
        reste -= l;
    }
    out
}

/// Une travée d'amphithéâtre : arcades, pilastre puis demi-colonne, corbeaux du velum.
fn travee_d_arene(m: &mut Trousse, l: f32, [fond_, z1, z2, h]: [f32; 4], (c, pi): (Fini, Fini)) {
    let w = l * 0.32;
    let ombre = Fini { mat: Mat::Uni, c: [0.012, 0.010, 0.008] };
    let bas = Ouv::axe(l / 2.0, w, 0.0, z1 * 0.74).arc(w, 12).prof(2.2).avec(fond(ombre));
    let haut = Ouv::axe(l / 2.0, w * 0.9, z1 + 1.1, z1 + (z2 - z1) * 0.78).arc(w * 0.9, 12).prof(1.2);
    let ouvs = [bas, haut.avec(fond(ombre))];
    for (o, z) in ouvs.iter().zip([[fond_, z1], [z1, h]]) {
        pan(m, &Pan::droit(l, z[0], z[1], c).tableau(c.fonce(0.85)), std::slice::from_ref(o));
        encadrement(m, o, pi, [0.45, 0.1], None);
    }
    m.boite([l / 2.0 - w, l / 2.0 + w], [0.1, 0.45], [z1 + 0.2, z1 + 1.1], pi, "");
    m.boite([-0.55, 0.55], [-0.55, 0.2], [fond_, z1 - 1.3], pi, "Yz");
    m.boite([-0.7, 0.7], [-0.68, 0.2], [z1 - 1.75, z1 - 1.3], pi, "Y");
    m.boite([-0.7, 0.7], [-0.68, 0.2], [fond_, 0.5], pi, "Yz");
    m.boite([-0.75, 0.75], [-0.8, 0.2], [z1 + 0.2, z1 + 1.1], pi, "Y");
    m.cyl([0.0, -0.15], [0.52, 0.46], [z1 + 1.1, z2 - 1.75], pi, 10, false);
    m.boite([-0.68, 0.68], [-0.78, 0.2], [z2 - 1.75, z2 - 1.35], pi, "Y");
    for t in [0.33, 0.67] {
        m.boite([l * t - 0.22, l * t + 0.22], [-0.6, 0.0], [h - 1.35, h - 0.75], pi, "Y");
    }
}

/// Gradins entre le mur du haut et l'arène, vomitoires, sable et barrière.
fn cavea(m: &mut Trousse, [dehors, creux]: [&[P2]; 2], [fond_, hg]: P2, c: Fini) {
    let n = 96;
    let bords: Vec<[P2; 2]> = (0..n)
        .map(|k| {
            let t = k as f32 * TAU / n as f32;
            let (s, x) = t.sin_cos();
            let (r0, r1) = (rayon(creux, t), rayon(dehors, t));
            [[r0 * x, r0 * s], [r1 * x, r1 * s]]
        })
        .collect();
    let point = |k: usize, u: f32| {
        let [a, b] = bords[k % n];
        [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]
    };
    let rangs = 18;
    let z0 = 2.4f32.min(hg * 0.2);
    let mut profil = vec![[0.0, fond_], [0.0, z0], [0.03, z0]];
    let (mut u, mut z) = (0.03, z0);
    let (du, dz) = ((1.0 - 0.07) / rangs as f32, (hg - z0) / (rangs as f32 + 3.0));
    for k in 0..rangs {
        z += dz * if k % 6 == 0 { 2.0 } else { 1.0 };
        profil.push([u, z]);
        u += du;
        profil.push([u, z]);
    }
    profil.push([1.0, z]);
    for w in profil.windows(2) {
        let ([u0, za], [u1, zb]) = (w[0], w[1]);
        for k in 0..n {
            let fi = if (k / 4) % 2 == 0 { c } else { c.fonce(0.95) };
            let (a, b) = (point(k, u0), point(k + 1, u0));
            if zb - za > 1e-4 {
                m.poly(&[[b[0], b[1], za], [a[0], a[1], za], [a[0], a[1], zb], [b[0], b[1], zb]], fi.fonce(0.86));
            } else {
                let (e, d) = (point(k + 1, u1), point(k, u1));
                m.poly(&[[a[0], a[1], za], [d[0], d[1], za], [e[0], e[1], za], [b[0], b[1], za]], fi);
            }
        }
    }
    // Vomitoires noirs et herbes entre les pierres.
    for k in 0..n / 6 {
        let i = k * 6 + 3;
        for r in [6usize, 12] {
            if (k + r / 6) % 2 == 0 {
                continue;
            }
            let u = 0.03 + du * r as f32 - 0.002;
            let (a, b) = (point(i, u), point(i + 1, u));
            let z = z0 + dz * (r as f32 + (r / 6) as f32);
            m.poly(&[[b[0], b[1], z], [a[0], a[1], z], [a[0], a[1], z + 1.5], [b[0], b[1], z + 1.5]], noir());
        }
    }
    for _ in 0..120 {
        let (k, r) = (m.alea.entier(n), 3 + m.alea.entier(rangs - 3));
        let p = point(k, 0.03 + du * (r as f32 + 0.8));
        let z = z0 + dz * (r as f32 + 1.0 + (r / 6 + 1) as f32);
        let g = m.alea.entre(0.3, 0.6);
        massif(m, [p[0], p[1], z], [g * 0.6, g], (Mat::Touffe, 2), [1.0, 0.95, 0.7]);
    }
    let sable: Vec<P2> = (0..n).map(|k| point(k, 0.0)).collect();
    m.plat(&sable, fond_ + 1.52, fini(Mat::Gravier, 0xc8b48a));
    let barriere = decaler(&sable, -0.6, true);
    let (a, z) = (fini(Mat::PlanchesPeintes, 0x8a3e34), fond_ + 1.5);
    for (p, e) in aretes(&barriere) {
        let q = [[p[0], p[1], z], [e[0], e[1], z], [e[0], e[1], z + 1.3], [p[0], p[1], z + 1.3]];
        m.deux_faces(&q, a, a.fonce(0.8));
    }
}

/// Tour d'un phare : rayon au pied, puis altitudes du soubassement et de la galerie ; la même de près
/// et de loin.
pub fn tour_de_phare(b: &Corps<'_>) -> P3 {
    let h = b.h.max(7.0);
    let r = (b.largeur().min(b.profondeur()) / 2.0 * 0.82).clamp(1.6, 5.5);
    [r, 1.4, h - 4.6f32.min(h * 0.35)]
}

/// Part du rayon que la tour d'un phare perd du pied à la galerie.
pub const FRUIT_DU_PHARE: f32 = 0.27;

/// Phare : soubassement, tour tronconique, encorbellement, galerie, lanterne et coupole.
pub fn phare(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let [r, zs, zt] = tour_de_phare(b);
    let (c, pi) = (taille(0xaaa497), taille(0xbcb6a8));
    let (blanc, rouge) = (taille(0xdedcd4), uni(0xa83c34));
    let rayon = |z: f32| r * (1.0 - FRUIT_DU_PHARE * (z - zs) / (zt - zs));
    let n = 40;
    m.prisme(&b.p, [b.fond, zs - 0.22], fini(Mat::Granite, 0xaaa497), None);
    m.moulure(&b.p, &[[0.0, zs - 0.22], [0.14, zs - 0.16], [0.14, zs], [-0.3, zs]], pi, true);
    m.plat(&decaler(&b.p, -0.1, true), zs, fini(Mat::Pave, 0xa09a8c));
    fut_perce(m, (n, zs, zt), &rayon, (c, blanc, pi));
    m.tour(&[[rayon(zs) + 0.22, zs], [rayon(zs) + 0.22, zs + 0.55], [rayon(zs), zs + 0.7]], [0.0; 2], pi, n);
    let rt = rayon(zt);
    for k in 0..24 {
        let a = k as f32 * TAU / 24.0;
        m.en([rt * a.cos(), rt * a.sin(), 0.0], a + FRAC_PI_2, |m| {
            m.boite([-0.13, 0.13], [-0.32, 0.02], [zt - 0.75, zt - 0.4], pi, "Y");
            m.boite([-0.13, 0.13], [-0.6, 0.02], [zt - 0.4, zt - 0.05], pi, "Y");
        });
    }
    let rg = rt + 0.75;
    m.tour(
        &[[rt, zt - 0.05], [rg, zt - 0.05], [rg + 0.08, zt + 0.05], [rg + 0.08, zt + 0.2], [0.0, zt + 0.2]],
        [0.0; 2],
        pi,
        n,
    );
    lanterne(m, [rt, rg, zt + 0.2], blanc.en(Mat::Uni), rouge);
    if let Some(f) = b.facade() {
        let s = b.porte_sur(&f).unwrap_or(f.l / 2.0);
        m.sur(f.a, f.b, |m, _| marches(m, [s - 0.95, s + 0.95], 0.0, (8, zs / 8.0 + 0.02, 0.3), zs, pi));
    }
    for _ in 0..16 {
        let (a, d) = (m.alea.entre(0.0, TAU), m.alea.entre(1.35, 2.0));
        let p = [r * d * a.cos() * 1.3, r * d * a.sin() * 1.3];
        if p[1] < 0.0 && p[0].abs() < 2.0 {
            continue;
        }
        let k = m.alea.entre(0.4, 1.1);
        rocher(m, [p[0], p[1], b.sol(p)], k);
    }
    herbes(m, b, 0.8, 0.45, [1.0; 3]);
}

/// Fût du phare percé de sa porte et de ses jours, face peinte en blanc vers la façade.
fn fut_perce(
    m: &mut Trousse,
    (n, zs, zt): (usize, f32, f32),
    rayon: &dyn Fn(f32) -> f32,
    (c, blanc, pi): (Fini, Fini, Fini),
) {
    let p = |r: f32, k: usize| {
        let (s, x) = (-FRAC_PI_2 + (k as f32 - 20.0) * TAU / n as f32).sin_cos();
        [r * x, r * s]
    };
    let mut trous = vec![(20usize, zs, zs + 2.3f32.min((zt - zs) * 0.5), 2usize)];
    let mut z = zs + 5.0;
    while z < zt - 2.4 {
        trous.push((20, z, z + 1.2, 1));
        trous.push((if trous.len() % 4 == 2 { 29 } else { 11 }, z + 2.2, z + 3.4, 1));
        z += 4.6;
    }
    trous.retain(|t| t.2 < zt - 0.9);
    let mut niveaux = vec![zs, zt];
    niveaux.extend(trous.iter().flat_map(|t| [t.1, t.2]));
    niveaux.sort_by(f32::total_cmp);
    niveaux.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    m.egout = zt;
    for w in niveaux.windows(2) {
        let (z0, z) = (w[0], w[1]);
        for k in 0..n {
            if trous.iter().any(|t| t.0 - t.3 <= k && k < t.0 + t.3 && t.1 <= z0 + 1e-3 && z <= t.2 + 1e-3) {
                continue;
            }
            let v = |z: f32, k: usize| {
                let q = p(rayon(z), k);
                [q[0], q[1], z]
            };
            let fi = if (13..27).contains(&k) { blanc } else { c };
            let (u0, u1) = (k as f32 * 10.0 / n as f32, (k + 1) as f32 * 10.0 / n as f32);
            let uv = [[u0, z0 / 2.4], [u1, z0 / 2.4], [u1, z / 2.4], [u0, z / 2.4]];
            m.poly_uv(&[v(z0, k), v(z0, k + 1), v(z, k + 1), v(z, k)], &uv, fi);
        }
    }
    m.egout = super::trousse::SANS_EGOUT;
    for (i, (k, za, zb, l)) in trous.into_iter().enumerate() {
        let r = rayon(za) + 0.02;
        m.sur(p(r, k - l), p(r, k + l), |m, l| {
            let o = if i == 0 {
                Ouv::axe(l / 2.0, 0.55f32.min(l * 0.4), za, zb).arc(0.4, 10).avec(Porte::new(0x3e5f52).pose())
            } else {
                let fen = Fen { h: &[0.5], c: 0xe6e2d4, ..FEN };
                Ouv::axe(l / 2.0, 0.32f32.min(l * 0.36), za + 0.05, zb - 0.1).avec(fen.pose())
            };
            pan(m, &Pan::droit(l, za, zb, pi), &[o.prof(0.45)]);
            m.boite([-0.08, l + 0.08], [-0.12, 0.3], [zb, zb + 0.22], pi, "");
            m.boite([-0.08, l + 0.08], [-0.14, 0.3], [za - 0.16, za], pi, "");
            for x in [0.0, l] {
                m.boite([x - 0.1, x + 0.1], [-0.08, 0.3], [za, zb], pi, "");
            }
        });
    }
}

/// Garde-corps, chambre de veille, vitrage, optique et coupole.
fn lanterne(m: &mut Trousse, [rt, rg, za]: P3, blanc: Fini, rouge: Fini) {
    let cercle = |r: f32, k: usize, n: usize| {
        let (s, c) = (k as f32 * TAU / n as f32).sin_cos();
        [r * c, r * s]
    };
    for k in 0..32 {
        let (p, q) = (cercle(rg - 0.06, k, 32), cercle(rg - 0.06, k + 1, 32));
        for z in [0.38, 0.72, 1.05] {
            m.tube([p[0], p[1], za + z], [q[0], q[1], za + z], [0.022; 2], rouge, 5);
        }
        if k % 2 == 0 {
            m.tube([p[0], p[1], za], [p[0], p[1], za + 1.05], [0.026; 2], rouge, 5);
        }
    }
    let rl = (rt * 0.58).clamp(0.8, 1.7);
    m.cyl([0.0; 2], [rl + 0.12; 2], [za, za + 1.15], blanc, 24, false);
    let bague = [[rl + 0.12, za + 1.15], [rl + 0.2, za + 1.17], [rl + 0.2, za + 1.27], [rl - 0.1, za + 1.27]];
    m.tour(&bague, [0.0; 2], rouge, 24);
    let (zv, hv) = (za + 1.27, 1.75);
    m.cyl([0.0; 2], [rl; 2], [zv, zv + hv], fini(Mat::Verre, 0xc8d8d8), 16, false);
    for k in 0..16 {
        let (p, q) = (cercle(rl, k, 16), cercle(rl, k + 1, 16));
        m.tube([p[0], p[1], zv], [p[0], p[1], zv + hv], [0.028; 2], rouge, 5);
        for z in [0.58, 1.17] {
            m.tube([p[0], p[1], zv + z], [q[0], q[1], zv + z], [0.02; 2], rouge, 4);
        }
    }
    let zc = zv + hv;
    let coupole = [
        [rl - 0.1, zc],
        [rl + 0.22, zc],
        [rl + 0.22, zc + 0.14],
        [rl + 0.02, zc + 0.2],
        [rl * 0.82, zc + 0.62],
        [rl * 0.5, zc + 0.98],
        [0.22, zc + 1.16],
        [0.2, zc + 1.4],
        [0.32, zc + 1.44],
        [0.3, zc + 1.62],
        [0.0, zc + 1.81],
    ];
    m.tour(&coupole, [0.0; 2], rouge, 24);
    m.tube([0.0, 0.0, zc + 1.7], [0.0, 0.0, zc + 3.1], [0.022; 2], uni(0x3a3c3e), 5);
    boule(m, [0.0, 0.0, zc + 1.95], 0.12, rouge, 9, 1.0);
}

/// Bloc de granite à demi enterré, bosselé et lissé.
fn rocher(m: &mut Trousse, [x, y, z]: P3, s: f32) {
    let teinte = m.alea.entre(0.85, 1.12);
    let fi = fini(Mat::Granite, 0x8c867a).fonce(teinte);
    let (n, k) = (9usize, 5usize);
    let (ex, ey, ez) = (m.alea.entre(0.8, 1.3), m.alea.entre(0.7, 1.1), m.alea.entre(0.5, 0.9));
    let grille: Vec<Vec<P3>> = (0..=k)
        .map(|j| {
            let (sf, cf) = (FRAC_PI_2 * j as f32 / k as f32).sin_cos();
            (0..n)
                .map(|i| {
                    let q = if j == k { s } else { s * m.alea.entre(0.86, 1.1) };
                    let (sa, ca) = (i as f32 * TAU / n as f32).sin_cos();
                    [x + q * ex * cf * ca, y + q * ey * cf * sa, z + q * ez * sf - 0.25 * s]
                })
                .collect()
        })
        .collect();
    for w in grille.windows(2) {
        for i in 0..n {
            let j = (i + 1) % n;
            m.poly(&[w[0][i], w[0][j], w[1][j]], fi);
            m.poly(&[w[0][i], w[1][j], w[1][i]], fi);
        }
    }
}
