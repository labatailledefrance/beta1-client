//! Natures remarquables de la BD TOPO (B-02) : églises, chapelles, châteaux, donjons, moulins, forts,
//! monuments aux morts. Les grands édifices uniques (arcs, arènes, phares) sont dans `edifices`.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use super::corps::{Corps, Cote, Face, distance};
use super::couverture::{Batiere, Couverture, Faitage, Genre, Lucarne, Souche, couvrir, egouts, faitiere, terrasse};
use super::famille::{MAS, Murs, Projet, bois, croisee, etages, facades, perron, taille, uni};
use super::habitat::{BAIES, Baies, faitage, reguliere, toit};
use super::matiere::{Fini, Mat, fini, textes};
use super::ouvertures::{
    Claveaux, Etat, FEN, Fen, Garde, Garniture, HARPE, Harpe, Ouv, Pan, Porte, appui, cadre, chainage, claveaux,
    encadrement, fond, harpe, hauteur, noir, pan, travees, volets,
};
use super::toits::Toiture;
use super::trousse::{P2, P3, Trousse, aretes, decaler, dedans, dist};
use super::usages::boule;
use super::vegetation::{herbes, lierre_au_hasard, massif};

const HAUT: P3 = [0.0, 0.0, 1.0];

/// Verrière : verre peint, meneaux et remplage de pierre, en `lancettes` parts.
fn verriere(pi: Fini, lancettes: usize) -> Garniture {
    Box::new(move |m, o| {
        let (q, y) = (o.contour(), o.prof - 0.02);
        let verre = if m.soufflees { noir() } else { fini(Mat::Vitrail, 0x9a94a8) };
        m.sale = Some(0.0);
        m.plaque(&q, y, verre);
        m.sale = None;
        cadre(m, &q, 0.07, y - 0.12, pi);
        let (zs, w) = (o.z1 - o.fleche, o.largeur());
        let l = w / lancettes as f32;
        for k in 1..lancettes {
            let x = o.s0 + l * k as f32;
            m.boite([x - 0.05, x + 0.05], [y - 0.1, y], [o.z0, hauteur(&o.haut, x) - 0.05], pi, "YzZ");
        }
        if lancettes < 2 {
            return;
        }
        for k in 0..lancettes {
            let c = o.s0 + (k as f32 + 0.5) * l;
            let a = [
                [c - l / 2.0, zs - 0.1],
                [c - l * 0.3, zs + l * 0.35],
                [c, zs + l * 0.62],
                [c + l * 0.3, zs + l * 0.35],
                [c + l / 2.0, zs - 0.1],
            ];
            for s in a.windows(2) {
                m.poutre([s[0][0], y - 0.05, s[0][1]], [s[1][0], y - 0.05, s[1][1]], [0.1, 0.07], pi, HAUT);
            }
        }
    })
}

/// Croix dressée en (x, y, z), haute de `h`, d'épaisseur `e`.
fn croix(m: &mut Trousse, [x, y, z]: P3, h: f32, e: f32, fi: Fini) {
    let t = z + h * 0.62;
    m.boite([x - e / 2.0, x + e / 2.0], [y - e / 2.0, y + e / 2.0], [z, z + h], fi, "");
    m.boite([x - h * 0.3, x + h * 0.3], [y - e / 2.0, y + e / 2.0], [t, t + e], fi, "");
}

/// Contrefort à deux ressauts et glacis, à l'abscisse `s`, dans le repère du mur.
fn contrefort(m: &mut Trousse, s: f32, z: P2, [l, p]: P2, mur: Fini, pi: Fini) {
    let z1 = z[1];
    for (z0, zz, d) in [(z[0], z1 * 0.55, p), (z1 * 0.55, z1 * 0.9, p * 0.62)] {
        let (a, b) = (s - l / 2.0, s + l / 2.0);
        m.boite([a, b], [-d, 0.0], [z0, zz], mur, "YzZ");
        let (a, b, h) = (a - 0.05, b + 0.05, zz + d * 0.75);
        m.poly(&[[a, -d - 0.06, zz], [b, -d - 0.06, zz], [b, 0.0, h], [a, 0.0, h]], pi);
        for (x, r) in [(a, true), (b, false)] {
            m.poly_r(&[[x, -d - 0.06, zz], [x, 0.0, zz], [x, 0.0, h]], pi, r);
        }
    }
}

/// Figure drapée, simplifiée : révolution, tête, bras ; `bras` : bouts, en parts de sa taille.
pub(super) fn statue(m: &mut Trousse, [x, y, z]: P3, h: f32, fi: Fini, bras: &[P3]) {
    let e = h / 1.8;
    let q = [
        [0.30 * e, z],
        [0.27 * e, z + 0.25 * h],
        [0.22 * e, z + 0.5 * h],
        [0.27 * e, z + 0.72 * h],
        [0.24 * e, z + 0.8 * h],
        [0.08 * e, z + 0.85 * h],
    ];
    m.tour(&q, [x, y], fi, 9);
    boule(m, [x, y, z + 0.92 * h], 0.13 * e, fi, 9, 1.2);
    for b in bras {
        let bout = [x + b[0] * e, y + b[1] * e, z + 0.76 * h + b[2] * e];
        m.tube([x, y, z + 0.76 * h], bout, [0.075 * e, 0.05 * e], fi, 6);
    }
}

/// Clocher d'une église, le même de près et de loin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clocher {
    /// Emprise, sens direct ; le premier côté regarde dehors.
    pub p: [P2; 4],
    /// Côté du carré.
    pub cote: f32,
    /// Bas de la chambre des cloches.
    pub z1: f32,
    /// Haut des murs.
    pub z2: f32,
    /// Pointe.
    pub zf: f32,
}

impl Clocher {
    /// Clocher sur le bout du faîtage le plus proche de la porte ; aucun sur un petit édifice.
    pub fn new(b: &Corps<'_>, t: &Toiture) -> Option<Clocher> {
        let a = t.ailes.first()?;
        let f = a.faite?;
        let w = dist(a.murs[1], *a.murs.get(2)?) / 2.0;
        let l = dist(f[0], f[1]);
        if w < 3.0 || l < 8.0 || b.surface() < 110.0 {
            return None;
        }
        let s = (w * 0.62).clamp(3.2, 6.0);
        let porte = b.facade().map_or([0.0, b.y[0]], |c| {
            let u = b.porte_sur(&c).unwrap_or(c.l / 2.0) / c.l;
            [c.a[0] + (c.b[0] - c.a[0]) * u, c.a[1] + (c.b[1] - c.a[1]) * u]
        });
        let k = usize::from(dist(f[1], porte) < dist(f[0], porte));
        [k, 1 - k].into_iter().find_map(|k| {
            // Vers le dehors, le long du faîtage.
            let d = [(f[k][0] - f[1 - k][0]) / l, (f[k][1] - f[1 - k][1]) / l];
            (0..5).find_map(|recul| {
                let e = recul as f32 * 1.2 + s / 2.0 - 0.4;
                let c = [f[k][0] - d[0] * e, f[k][1] - d[1] * e];
                let n = [-d[1], d[0]];
                let coin =
                    |u: f32, v: f32| [c[0] + (d[0] * u + n[0] * v) * s / 2.0, c[1] + (d[1] * u + n[1] * v) * s / 2.0];
                let p = [coin(1.0, -1.0), coin(1.0, 1.0), coin(-1.0, 1.0), coin(-1.0, -1.0)];
                // Ses coins sur l'emprise, à la saillie près.
                let dehors = decaler(&b.p, 0.6, true);
                p.iter().all(|q| dedans(*q, &dehors)).then(|| {
                    let sud = b.style.habitat.ancienne == MAS;
                    let z1 = a.zr + 0.9;
                    let z2 = z1 + s.min(4.6);
                    Clocher { p, cote: s, z1, z2, zf: z2 + s * if sud { 0.42 } else { 2.2 } }
                })
            })
        })
    }
}

/// Anneau et barres de pierre d'une baie ronde.
fn rosace(m: &mut Trousse, o: &Ouv, pi: Fini) {
    let (r, z) = (o.largeur() / 2.0, (o.z0 + o.z1) / 2.0);
    let p = |a: f32, y: f32| [o.centre() + r * a.cos(), y, z + r * a.sin()];
    for k in 0..16 {
        let a = k as f32 * PI / 8.0;
        m.poutre(p(a, -0.02), p(a + PI / 8.0, -0.02), [0.16, 0.2], pi, HAUT);
    }
    for k in 0..4 {
        let a = k as f32 * FRAC_PI_4;
        m.poutre(p(a, 0.28), p(a + PI, 0.28), [0.06, 0.05], pi, HAUT);
    }
}

/// Murs percés de verrières en ogive et d'une rosace, contreforts entre elles, portail à la porte.
fn vaisseau(m: &mut Trousse, q: &Projet<'_>, pi: Fini, c: Option<&Clocher>, (pas, large): (f32, f32)) {
    let (b, h) = (q.b, q.b.h);
    let lancettes = if large > 1.2 { 2 } else { 1 };
    let (z0, z1) = ((h * 0.3).max(1.0), h - 0.45);
    let sous = c.map(|c| decaler(&c.p, 0.35, true));
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).tableau(pi),
        |_, k| {
            let mut out = Vec::new();
            let porte = b.porte_sur(k);
            if let Some(s) = porte {
                let w = if k.l > 5.0 { 0.75 } else { 0.5 };
                let hp = 2.9f32.min(h - 0.35);
                let o = Ouv::axe(s.clamp(w + 0.3, (k.l - w - 0.3).max(w + 0.3)), w, 0.0, hp).ogive(w * 1.3, 12);
                let p = Porte { double: w > 0.6, ..Porte::planches(0x5a4632) };
                out.push(o.prof(0.5).avec(p.pose()).genre('p'));
            }
            // Rosace dans le pignon ; `facades` l'écarte si le mur est trop bas.
            if porte.is_some() || lancettes == 1 {
                let (r, z) = ((large * 0.65).min(0.9), h + 0.6);
                let o = Ouv::axe(k.l / 2.0, r, z, z + 2.0 * r).rond(10).prof(0.35);
                out.push(o.avec(verriere(pi, 1)).genre('r'));
            }
            let n = (k.l / pas).round() as usize;
            let w = large.min(k.l * 0.32);
            for i in 0..n {
                let x = k.l * (i as f32 + 0.5) / n as f32;
                let o = Ouv::axe(x, w / 2.0, z0, z1).ogive((w * 0.72).min(z1 - z0 - 0.3), 12);
                out.push(o.prof(0.45).avec(verriere(pi, lancettes)).genre('f').rang(1));
            }
            // Sous le clocher, le mur est caché.
            if let Some(s) = &sous {
                out.retain(|o| {
                    let u = o.centre() / k.l;
                    !dedans([k.a[0] + (k.b[0] - k.a[0]) * u, k.a[1] + (k.b[1] - k.a[1]) * u], s)
                });
            }
            out
        },
        |m, k, ouvs| {
            for o in ouvs {
                if o.genre == 'r' {
                    rosace(m, o, pi);
                    continue;
                }
                encadrement(m, o, pi, [0.22, 0.05], None);
                for (x, s) in [(o.s0, -1.0), (o.s1, 1.0)] {
                    harpe(m, x, [o.z0, o.z1 - o.fleche], pi, s, &Harpe { s: 0.05, h: 0.4, a: 0.42, b: 0.24 });
                }
                if o.genre == 'f' {
                    appui(m, o, pi, [0.12, 0.2, 0.2]);
                } else {
                    perron(m, b, k, o, 0.0, pi);
                }
            }
            if !k.libre() || k.l < 3.0 {
                return;
            }
            let n = (k.l / pas).round().max(1.0) as usize;
            for i in 0..=n {
                let s = (k.l * i as f32 / n as f32).clamp(0.4, k.l - 0.4);
                if ouvs.iter().all(|o| s + 0.45 < o.s0 || s - 0.45 > o.s1) {
                    contrefort(m, s, [b.fond, h * 0.85], [0.6, 0.75], q.p.mur, pi);
                }
            }
        },
    );
    if b.trous.is_empty() {
        m.moulure(&b.p, &[[0.1, b.fond], [0.1, 0.45], [0.0, 0.58]], pi.fonce(0.92), true);
    }
}

/// Rampants de pierre sur les pignons des ailes.
fn rampants(m: &mut Trousse, q: &Projet<'_>, pi: Fini) {
    for c in q.b.cotes() {
        let p = q.t.profil(c.a, c.b);
        if p.iter().all(|p| p[1] < q.b.h + 1.0) {
            continue;
        }
        m.sur(c.a, c.b, |m, l| {
            for w in p.windows(2) {
                m.poutre([w[0][0], 0.12, w[0][1] + 0.12], [w[1][0], 0.12, w[1][1] + 0.12], [0.5, 0.24], pi, HAUT);
            }
            for x in [0.1, l - 0.1] {
                m.boite([x - 0.32, x + 0.32], [-0.15, 0.42], [q.b.h - 0.5, q.b.h + 0.25], pi, "");
            }
        });
    }
}

/// Église paroissiale : vaisseau à contreforts et verrières, clocher-porche.
pub fn eglise(m: &mut Trousse, q: &Projet<'_>, clocher: Option<&Clocher>) {
    let b = q.b;
    let pi = q.p.mur.en(Mat::Taille).vers(0xd8d2c2, 0.4);
    vaisseau(m, q, pi, clocher, (4.6, 1.5f32.min(b.h * 0.3)));
    let zinc = Faitage::lisse(fini(Mat::Zinc, 0x7d8488));
    toit(m, q, &Couverture::new(q.p.toit).faitage(zinc).rive(uni(0x4a5054)));
    rampants(m, q, pi);
    if let Some(c) = clocher {
        tour_de_cloches(m, q, c, pi);
    } else if let Some(a) = q.t.ailes.first().filter(|a| a.zr > b.h + 0.8)
        && let Some(f) = a.faite
    {
        clocheton(m, f, a.zr, pi);
    }
    lierre_au_hasard(m, b, 0.3);
    herbes(m, b, 0.9, 0.5, [1.0; 3]);
}

/// Clocher : portail, baie, chambre des cloches à abat-sons, balustrade, flèche ou toit bas.
fn tour_de_cloches(m: &mut Trousse, q: &Projet<'_>, c: &Clocher, pi: Fini) {
    let (b, mur) = (q.b, q.p.mur);
    let (z1, z2) = (c.z1, c.z2);
    let l = c.cote;
    let etroit = l < 4.0;
    for (k, (a, e)) in aretes(&c.p).enumerate() {
        m.sur(a, e, |m, l| {
            let mut o = Vec::new();
            if k == 0 {
                let w = if etroit { 0.65 } else { 0.9 };
                let p = Porte { double: true, ..Porte::planches(0x7a3a30) };
                let porte = Ouv::axe(l / 2.0, w, 0.0, 3.5f32.min(z1 * 0.45)).ogive(w * 1.3, 12).prof(0.6);
                o.push(porte.avec(p.pose()).genre('p'));
                if z1 > 9.0 {
                    let v = Ouv::axe(l / 2.0, 0.65, z1 * 0.45, z1 * 0.72).ogive(0.95, 12).prof(0.45);
                    o.push(v.avec(verriere(pi, 2)).genre('f'));
                }
            }
            pan(m, &Pan::droit(l, b.fond, z1, mur).tableau(pi), &o);
            for o in &o {
                claveaux(m, o, &Claveaux { c: [pi, pi.fonce(0.93)], clef: None, l: 0.3, s: 0.06, n: 13 });
                for (x, s) in [(o.s0, -1.0), (o.s1, 1.0)] {
                    harpe(m, x, [o.z0, o.z1 - o.fleche], pi, s, &Harpe { s: 0.05, h: 0.4, a: 0.42, b: 0.24 });
                }
                if o.genre == 'p' {
                    let repere = Cote { i: usize::MAX, a, b: e, l, face: Face::Avant, aveugle: 0.0 };
                    perron(m, b, &repere, o, 0.0, pi);
                }
            }
            let baies: Vec<Ouv> = [-1.0, 1.0]
                .iter()
                .map(|s| {
                    let w = l * 0.1;
                    Ouv::axe(l / 2.0 + s * l * 0.2, w, z1 + 0.7, z2 - 0.5).arc(w, 8).prof(0.55).avec(fond(noir()))
                })
                .collect();
            m.en([0.1, 0.0, 0.0], 0.0, |m| pan(m, &Pan::droit(l - 0.2, z1, z2, pi), &[]));
            for o in &baies {
                abat_sons(m, o);
            }
            for s in [0.4, l - 0.4] {
                contrefort(m, s, [b.fond, z1 * 0.78], [0.7, 0.7], mur, pi);
            }
        });
    }
    chainage(m, &c.p, [0.0, z1], pi, &Harpe { h: 0.42, a: 0.6, b: 0.38, ..HARPE }, |_| false);
    for z in [z1 * 0.4, z1 * 0.75, z1] {
        m.moulure(&c.p, &[[0.0, z - 0.2], [0.16, z - 0.06], [0.16, z + 0.06], [0.0, z + 0.14]], pi, true);
    }
    let haut = [[-0.1, z2 - 0.4], [0.1, z2 - 0.2], [0.35, z2], [0.35, z2 + 0.18], [-0.3, z2 + 0.18]];
    m.moulure(&c.p, &haut, pi, true);
    let centre = [(c.p[0][0] + c.p[2][0]) / 2.0, (c.p[0][1] + c.p[2][1]) / 2.0];
    if c.zf - z2 < l {
        // Midi : toit de tuiles à quatre pentes.
        let g = decaler(&c.p, 0.5, true);
        for (p, r) in aretes(&g) {
            m.poly(&[[p[0], p[1], z2 + 0.16], [r[0], r[1], z2 + 0.16], [centre[0], centre[1], c.zf]], q.p.toit);
            faitiere(m, [p[0], p[1], z2 + 0.2], [centre[0], centre[1], c.zf + 0.02], &faitage(q.p.toit));
        }
        croix(m, [centre[0], centre[1], c.zf], 1.2, 0.05, uni(0x2a2c2e));
        return;
    }
    let ang = (c.p[1][1] - c.p[0][1]).atan2(c.p[1][0] - c.p[0][0]);
    m.en([centre[0], centre[1], 0.0], ang, |m| fleche(m, q, c, pi));
}

/// Lames d'une baie de clocher, dans le repère du mur.
fn abat_sons(m: &mut Trousse, o: &Ouv) {
    // Percée peinte : la chambre est noire derrière ses lames.
    m.plaque(&o.contour(), -0.012, noir());
    let n = ((o.z1 - o.fleche - o.z0) / 0.42) as usize;
    let lame = bois(0x5a564e);
    for k in 0..n {
        let z = o.z0 + 0.12 + k as f32 * 0.42;
        m.poly(&[[o.s0, -0.16, z], [o.s1, -0.16, z], [o.s1, -0.02, z + 0.3], [o.s0, -0.02, z + 0.3]], lame);
    }
    let pi = fini(Mat::Taille, 0xc8c2b2);
    encadrement(m, o, pi, [0.14, 0.17], None);
}

/// Balustrade, pinacles et flèche octogonale à crochets, dans le repère du clocher.
fn fleche(m: &mut Trousse, q: &Projet<'_>, c: &Clocher, pi: Fini) {
    let (z2, s) = (c.z2, c.cote / 2.0 + 0.28);
    for k in 0..4 {
        m.en([0.0; 3], k as f32 * FRAC_PI_2, |m| {
            let g = Garde { fi: pi.en(Mat::Balustre), motif: 0.7, main: false, ..Garde::fer(0.85) };
            g.pose(m, [-s, s], -s, z2 + 0.18);
            m.boite([-s, s], [-s - 0.08, -s + 0.08], [z2 + 1.0, z2 + 1.12], pi, "");
            m.boite([-s - 0.28, -s + 0.28], [-s - 0.28, -s + 0.28], [z2 + 0.18, z2 + 1.9], pi, "z");
            m.cyl_tourne([-s, -s], [0.42, 0.02], [z2 + 1.9, z2 + 3.9], pi, (4, FRAC_PI_4), false);
        });
    }
    let (r, zf, h) = (c.cote * 0.48, z2 + 0.15, c.zf - z2);
    let pierre = q.p.mur.mat == Mat::Granite;
    let couv = if pierre { q.p.mur.fonce(1.05) } else { fini(Mat::Ardoise, 0x5c626e) };
    let arete = if pierre { pi } else { fini(Mat::Zinc, 0x7d8488) };
    m.cyl_tourne([0.0; 2], [r, 0.1], [zf, zf + h], couv, (8, PI / 8.0), false);
    for k in 0..8 {
        let (y, x) = (PI / 8.0 + k as f32 * FRAC_PI_4).sin_cos();
        let (a, b) = ([r * x, r * y, zf], [0.1 * x, 0.1 * y, zf + h]);
        m.poutre(a, b, [0.14, 0.14], arete, HAUT);
        for j in (1..9).filter(|_| pierre) {
            let u = j as f32 / 9.5;
            let d = (r + 0.05) * (1.0 - u) + 0.13 * u;
            boule(m, [d * x, d * y, zf + h * u], 0.1 * (1.2 - 0.5 * u), pi, 5, 1.0);
        }
    }
    // Gâbles des quatre faces.
    let couverture = Couverture { ep: 0.1, ..Couverture::new(couv) };
    for k in 0..4 {
        m.en([0.0, 0.0, zf], k as f32 * FRAC_PI_2, |m| {
            m.en([-0.75, -r - 0.05, 0.0], 0.0, |m| {
                let o = Ouv::new(0.4, 1.1, 0.3, 2.2).ogive(0.5, 10).prof(0.3).avec(fond(noir()));
                pan(m, &Pan::sous(vec![[0.0, 2.1], [0.75, 3.7], [1.5, 2.1]], 0.0, pi), &[o]);
                for (x, r) in [(0.0, true), (1.5, false)] {
                    m.poly_r(&[[x, 0.0, 0.0], [x, 1.2, 0.0], [x, 1.2, 2.1], [x, 0.0, 2.1]], pi, r);
                }
                Batiere { x: [0.0, 1.5], y: [-0.08, 1.4], z: 2.1, dz: 1.6, deb: 0.08 }.pose(m, &couverture);
            });
        });
    }
    boule(m, [0.0, 0.0, zf + h + 0.1], 0.2, pi, 10, 1.0);
    croix(m, [0.0, 0.0, zf + h + 0.2], 1.5, 0.05, uni(0x2a2c2e));
}

/// Clocheton à jour sur un pignon : deux piles, une cloche, une petite flèche.
fn clocheton(m: &mut Trousse, f: [P2; 2], zr: f32, pi: Fini) {
    let l = dist(f[0], f[1]).max(0.1);
    let d = [(f[1][0] - f[0][0]) / l, (f[1][1] - f[0][1]) / l];
    let z = zr - 0.35;
    m.en([f[0][0] + d[0] * 0.4, f[0][1] + d[1] * 0.4, 0.0], d[1].atan2(d[0]), |m| {
        m.boite([-0.5, 0.5], [-0.75, 0.75], [z - 0.5, z + 0.3], pi, "");
        for y in [-0.55, 0.55] {
            m.boite([-0.35, 0.35], [y - 0.17, y + 0.17], [z + 0.3, z + 1.7], pi, "z");
        }
        m.boite([-0.46, 0.46], [-0.85, 0.85], [z + 1.7, z + 1.9], pi, "");
        m.boite([-0.38, 0.38], [-0.74, 0.74], [z + 1.9, z + 2.1], pi, "");
        let b = [[-0.36, -0.6], [0.36, -0.6], [0.36, 0.6], [-0.36, 0.6]];
        for (p, q) in aretes(&b) {
            m.poly(&[[p[0], p[1], z + 2.1], [q[0], q[1], z + 2.1], [0.0, 0.0, z + 4.5]], pi);
            boule(m, [p[0], p[1], z + 2.25], 0.13, pi, 6, 1.0);
        }
        let cloche = [[0.27, z + 0.72], [0.22, z + 0.86], [0.16, z + 1.15], [0.09, z + 1.28], [0.0, z + 1.3]];
        m.tour(&cloche, [0.0; 2], fini(Mat::Patine, 0x6a7a68), 12);
        m.tube([0.0, -0.4, z + 1.36], [0.0, 0.4, z + 1.36], [0.05; 2], bois(0x5a4632), 6);
        croix(m, [0.0, 0.0, z + 4.45], 0.8, 0.05, uni(0x2a2c2e));
    });
}

/// Chapelle rurale : baies étroites, clocheton à jour, calvaire dans l'herbe.
pub fn chapelle(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let pi = q.p.mur.en(Mat::Taille).vers(0xd8d2c2, 0.4);
    vaisseau(m, q, pi, None, (4.2, 0.76));
    chainage(m, &b.p, [0.0, b.h - 0.1], pi, &Harpe { h: 0.38, ..HARPE }, |_| false);
    let zinc = Faitage::lisse(fini(Mat::Zinc, 0x7d8488)).rayon(0.09);
    toit(m, q, &Couverture::new(q.p.toit).ep(0.09).faitage(zinc).rive(uni(0x4a5054)));
    rampants(m, q, pi);
    if let Some(a) = q.t.ailes.first().filter(|a| a.zr > b.h + 0.8)
        && let Some(f) = a.faite
    {
        // Sur le pignon, plutôt que sur la croupe du chevet ; de deux pignons, le plus près de la porte.
        let porte = b.facade().map_or([0.0, b.y[0]], |c| c.a);
        let rang = |p: P2| {
            let bord = aretes(&b.p).map(|(u, v)| distance(p, u, v)).fold(f32::MAX, f32::min);
            (bord > 0.5, dist(p, porte))
        };
        let f = if rang(f[1]) < rang(f[0]) { [f[1], f[0]] } else { f };
        clocheton(m, f, a.zr, pi);
    }
    // Calvaire à l'écart de la façade.
    if let Some(f) = b.facade().filter(|f| f.libre()) {
        let n = [(f.b[1] - f.a[1]) / f.l, -(f.b[0] - f.a[0]) / f.l];
        let p = [f.a[0] + n[0] * 4.5, f.a[1] + n[1] * 4.5];
        m.en([p[0], p[1], b.sol(p)], 0.3, |m| calvaire(m, pi));
    }
    lierre_au_hasard(m, b, 0.4);
    herbes(m, b, 1.1, 0.5, [1.0; 3]);
}

/// Croix de pierre sur ses degrés.
fn calvaire(m: &mut Trousse, pi: Fini) {
    for k in 0..3 {
        let (r, z) = (1.35 - 0.38 * k as f32, 0.26 * k as f32);
        let bas = if k == 0 { -0.6 } else { z };
        m.cyl_tourne([0.0; 2], [r; 2], [bas, z + 0.26], pi.fonce(0.92), (8, PI / 8.0), true);
    }
    m.boite([-0.27, 0.27], [-0.27, 0.27], [0.78, 1.35], pi, "z");
    let fut = [[0.17, 1.35], [0.12, 1.5], [0.115, 3.5], [0.2, 3.62], [0.2, 3.72], [0.09, 3.8]];
    m.tour(&fut, [0.0; 2], pi, 8);
    m.boite([-0.075, 0.075], [-0.07, 0.07], [3.75, 4.95], pi, "");
    m.boite([-0.45, 0.45], [-0.07, 0.07], [4.35, 4.5], pi, "");
    statue(m, [0.0, -0.1, 3.95], 0.62, pi.fonce(0.92), &[]);
}

/// Monument aux morts : degrés, socle gravé, obélisque à palme, obus et chaînes.
pub fn monument(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let r = (b.largeur().min(b.profondeur()) / 2.0).clamp(1.15, 3.2);
    let (pi, br, noir_) = (fini(Mat::BetonLisse, 0xa8a49c), fini(Mat::Patine, 0x7f9a86), uni(0x2f3133));
    let pt = taille(0x9a968e);
    let sommet = (b.h + b.dz.unwrap_or(0.0)).clamp(3.6, 9.0);
    for k in 0..3 {
        let e = r - 0.32 * k as f32 * (r / 2.0).min(1.0);
        let z = 0.16 * k as f32;
        m.boite([-e, e], [-e, e], [if k == 0 { b.fond } else { z }, z + 0.16], pt, "z");
    }
    let hs = 1.75;
    let p = [[-0.95, -0.95], [0.95, -0.95], [0.95, 0.95], [-0.95, 0.95]];
    let socle =
        [[0.0, 0.48], [0.0, 0.62], [-0.08, 0.72], [-0.08, hs], [0.03, hs + 0.12], [0.03, hs + 0.24], [-0.25, hs + 0.3]];
    m.moulure(&p, &socle, pi, true);
    let (z0, zt, w0, w1) = (hs + 0.3, sommet - 0.55, 0.62, 0.42);
    m.plat(&decaler(&p, -0.25, true), z0, pi);
    for s in 0..4 {
        m.en([0.0; 3], s as f32 * FRAC_PI_2, |m| {
            m.poly(&[[-w0, -w0, z0], [w0, -w0, z0], [w1, -w1, zt], [-w1, -w1, zt]], pi);
            m.poly(&[[-w1, -w1, zt], [w1, -w1, zt], [0.0, 0.0, sommet]], pi);
            m.boite([-0.7, 0.7], [-0.7, -0.5], [z0 - 0.02, z0 + 0.16], pi, "");
            m.boite([-0.84, 0.84], [-0.89, -0.86], [0.82, hs - 0.06], noir_, "Y");
            if s % 2 == 1 {
                // Colonnes de noms.
                for j in 0..2 {
                    for k in 0..8 {
                        let (x, z) = (-0.76 + 0.82 * j as f32, hs - 0.2 - 0.1 * k as f32);
                        let l = m.alea.entre(0.45, 0.68);
                        m.boite([x, x + l], [-0.895, -0.89], [z, z + 0.035], uni(0xc8a860), "Y");
                    }
                }
            }
        });
    }
    m.enseigne(0.0, -0.9, [hs - 0.4, 0.15], textes::MORTS, 0xdcb65a);
    m.enseigne(0.0, -0.9, [hs - 0.68, 0.14], textes::GUERRE, 0xdcb65a);
    let f = |z: f32| -(w0 + (w1 - w0) * (z - z0) / (zt - z0)) - 0.02;
    let grandeur = ((zt - z0) / 2.4).min(1.2);
    for k in 0..9 {
        for s in [-1.0, 1.0] {
            let z = z0 + (0.45 + k as f32 * 0.13) * grandeur;
            let l = 0.26 - (k as f32 - 4.0).abs() * 0.03;
            let q = [
                [0.0, f(z), z],
                [s * 0.02, f(z), z - 0.05],
                [s * l, f(z + 0.16), z + 0.14],
                [s * 0.1, f(z + 0.15), z + 0.16],
            ];
            m.poly_r(&q, br, s < 0.0);
        }
    }
    // Obus aux angles, chaînes sur trois côtés.
    let e = r - 0.18;
    let coins = [[-e, -e], [e, -e], [e, e], [-e, e]];
    let obus = [[0.13, 0.3], [0.135, 0.42], [0.125, 0.44], [0.13, 0.75], [0.12, 0.88], [0.075, 1.05], [0.0, 1.18]];
    for (i, (a, c)) in aretes(&coins).enumerate() {
        m.cyl(a, [0.19; 2], [0.1, 0.3], pi, 12, true);
        m.tour(&obus, a, uni(0x4e5552), 14);
        m.cyl(a, [0.137; 2], [0.38, 0.43], uni(0x8a6a3a), 14, false);
        if i == 0 {
            continue;
        }
        let n = 16;
        let g = |k: usize| {
            let t = k as f32 / n as f32;
            [a[0] + (c[0] - a[0]) * t, a[1] + (c[1] - a[1]) * t, 0.82 - 1.4 * t * (1.0 - t)]
        };
        for k in 0..n {
            let s = if k % 2 == 0 { [0.02, 0.055] } else { [0.055, 0.02] };
            m.poutre(g(k), g(k + 1), s, uni(0x2c2e2f), HAUT);
        }
    }
    for x in [-0.55, 0.1, 0.6] {
        let k = m.alea.entre(0.2, 0.26);
        massif(m, [x, -(0.95 + r) / 2.0, 0.34], [k, k], (Mat::Fleurs, 8), [0.8, 0.72, 0.55]);
    }
    herbes(m, b, 0.8, 0.4, [1.0; 3]);
}

/// Château : hautes croisées encadrées, corniche, lucarnes de pierre, souches de brique, perron.
pub fn chateau(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let zs = 0.5;
    let (n, e) = etages(b, zs);
    let pi = q.p.mur.en(Mat::Taille).vers(0xf0e8d4, 0.4);
    let lame = fini(Mat::Persienne, 0x8f9a94);
    let r = Baies {
        zs,
        pas: [2.8, 1.2],
        f: [0.56, 0.5, 2.1],
        prof: 0.3,
        fen: Fen { h: &[0.33, 0.66], c: 0xe6e2d4, ..FEN },
        porte: Porte { double: true, vitree: true, ..Porte::new(0x5a4a3a) },
        p: [0.75, 2.9, 0.65],
        vides: 0.1,
        ..BAIES
    };
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).socle(zs, 0.08, fini(Mat::Granite, 0xa89f8c)),
        |m, c| {
            let mut o = reguliere(m, q, c, &r);
            o.retain(|o| o.genre != 'b');
            o
        },
        |m, c, ouvs| {
            for o in ouvs {
                if o.genre == 'p' {
                    claveaux(m, o, &Claveaux { c: [pi, pi.fonce(0.94)], clef: Some(pi), l: 0.34, s: 0.05, n: 11 });
                    m.boite([o.s0 - 0.75, o.s1 + 0.75], [-0.3, 0.0], [o.z1 + 0.42, o.z1 + 0.62], pi, "Y");
                    for x in [o.s0 - 0.55, o.s1 + 0.55] {
                        m.boite([x - 0.16, x + 0.16], [-0.16, 0.0], [0.0, o.z1 + 0.42], pi, "Yz");
                    }
                    perron(m, b, c, o, zs, pi);
                    continue;
                }
                encadrement(m, o, pi, [0.2, 0.05], None);
                appui(m, o, pi, [0.12, 0.16, 0.2]);
                m.boite([o.s0 - 0.28, o.s1 + 0.28], [-0.14, 0.0], [o.z1 + 0.24, o.z1 + 0.34], pi, "Y");
                if o.etat == Etat::Close {
                    volets(m, o, lame, true, false);
                }
            }
        },
    );
    let h = b.h;
    for k in 1..n {
        let z = zs + e * k as f32;
        m.moulure(&b.p, &[[0.0, z - 0.1], [0.08, z - 0.05], [0.08, z + 0.15], [0.0, z + 0.22]], pi, true);
    }
    let corniche = [
        [0.0, h - 0.55],
        [0.08, h - 0.5],
        [0.08, h - 0.3],
        [0.2, h - 0.15],
        [0.3, h - 0.04],
        [0.3, h + 0.02],
        [0.0, h + 0.03],
    ];
    m.moulure(&b.p, &corniche, pi, true);
    chainage(m, &b.p, [zs, h - 0.55], pi, &Harpe { s: 0.035, h: 0.42, a: 0.65, b: 0.42 }, |_| false);
    let zinc = fini(Mat::Zinc, 0x7d8488);
    let couv = Couverture::new(q.p.toit).faitage(Faitage::lisse(zinc).rayon(0.13)).rive(uni(0x4a5054));
    toit(m, q, &couv.gouttiere(0x7d8488));
    lucarnes_de_pierre(m, q, pi, zinc, r.fen);
    let brique = fini(Mat::Brique, 0xa8705a);
    for a in &q.t.ailes {
        let Some(f) = a.faite.filter(|f| dist(f[0], f[1]) > 3.0) else { continue };
        for (k, p) in f.into_iter().enumerate() {
            let z = a.zr;
            let epi =
                [[0.09, z], [0.17, z + 0.18], [0.07, z + 0.35], [0.13, z + 0.55], [0.03, z + 0.7], [0.0, z + 1.75]];
            m.tour(&epi, p, zinc, 9);
            let s = Souche { d: [1.5, 0.75], fi: brique, couronne: pi, pots: 4 };
            s.sur_faitage(m, a, (k, dist(f[0], f[1]) * 0.28, 0.6), 1.3);
        }
    }
    lierre_au_hasard(m, b, 0.6);
    herbes(m, b, 0.9, 0.5, [1.0; 3]);
}

/// Lucarnes de pierre à fronton et ailerons, au droit de la façade.
fn lucarnes_de_pierre(m: &mut Trousse, q: &Projet<'_>, pi: Fini, zinc: Fini, fen: Fen) {
    let toit = Couverture::new(q.p.toit).faitage(Faitage::lisse(zinc).rayon(0.08));
    let l = Lucarne { l: 1.7, h: 2.05, prof: 1.9, dz: 1.0, deb: 0.14, genre: Genre::Fronton, mur: pi, joue: pi, toit };
    for e in egouts(q.t) {
        if e.pente * e.w < 3.6 {
            continue;
        }
        for x in travees(e.l, 5.6, 1.6, 2.4) {
            if !e.libre(q.t, [x - 1.0, 0.9]) || !e.libre(q.t, [x + 1.0, 1.6]) {
                continue;
            }
            m.sur(e.a, e.b, |m, _| {
                let h = e.z;
                m.boite([x - 1.05, x + 1.05], [-0.05, 0.3], [h - 0.05, h + 0.3], pi, "");
                let o = Ouv::axe(0.85, 0.43, 0.3, 1.85).arc(0.14, 6).prof(0.22);
                let o = croisee(m, q.b.style, o, fen, false);
                l.pose(m, [x, 0.0, h + 0.05], &[o]);
                m.boite([x - 1.0, x + 1.0], [-0.18, 0.02], [h + 2.02, h + 2.18], pi, "");
                for s in [-1.0, 1.0] {
                    let (a, b) = ([x + s, -0.08, h + 2.15], [x, -0.08, h + 3.22]);
                    m.poutre(a, b, [0.24, 0.14], pi, HAUT);
                    let y = 0.06;
                    let q = [[x + s * 0.85, y, h + 0.25], [x + s * 1.3, y, h + 0.25], [x + s * 0.85, y, h + 1.2]];
                    m.poly_r(&q, pi, s < 0.0);
                }
                boule(m, [x, -0.08, h + 3.4], 0.15, pi, 9, 1.0);
            });
        }
    }
}

/// Donjon ou tour : soubassement en glacis, archères, mâchicoulis, toit raide ou crénelage.
pub fn tour(m: &mut Trousse, q: &Projet<'_>) {
    let (b, h) = (q.b, q.b.h);
    let mur = q.p.mur;
    let pi = mur.en(Mat::Taille).vers(0xe0d8c4, 0.35);
    let zm = (h - 2.1).max(h * 0.7);
    let perimetre: f32 = aretes(&b.p).map(|(a, c)| dist(a, c)).sum();
    let mut k = 0usize;
    facades(
        m,
        q,
        &Murs { haut: Some(h), ..Murs::new(b, mur).tableau(pi) },
        |m, c| {
            let mut out = Vec::new();
            if let Some(s) = b.porte_sur(c).filter(|_| c.l > 1.3) {
                let w = 0.5f32.min(c.l * 0.32);
                let o = Ouv::axe(s.clamp(w + 0.12, c.l - w - 0.12), w, 0.0, 2.3).arc(w, 10).prof(0.4).genre('p');
                out.push(o.avec(Porte::planches(0x5a4632).pose()));
            }
            // Archères et petites baies, une par niveau et par six mètres de pourtour.
            let mut z = 4.4;
            while z < zm - 1.6 {
                k += 1;
                let part = (c.l / 6.0).min(1.0);
                if m.alea.chance(part * 0.6) {
                    let x = c.l * m.alea.entre(0.3, 0.7);
                    let baie = k.is_multiple_of(3) && c.l > 1.6;
                    let o = if baie { Ouv::axe(x, 0.38, z, z + 1.3) } else { Ouv::axe(x, 0.09, z, z + 1.25) };
                    let o = o.prof(0.4).genre(if baie { 'f' } else { 'a' });
                    let fen = Fen { h: &[0.5], c: 0x6a5a44, ..FEN };
                    out.push(if baie { croisee(m, b.style, o, fen, false) } else { o.avec(fond(noir())) });
                }
                z += 3.2;
            }
            out
        },
        |m, c, ouvs| {
            for o in ouvs {
                encadrement(m, o, pi, [if o.genre == 'a' { 0.13 } else { 0.2 }, 0.04], None);
                if o.genre == 'p' {
                    perron(m, b, c, o, 0.0, pi);
                }
            }
        },
    );
    let glacis = 2.4f32.min(h * 0.2);
    let porte = b.porte.map(|p| p.0);
    for (_, (a, c)) in aretes(&b.p).enumerate().filter(|(i, _)| Some(*i) != porte) {
        m.sur(a, c, |m, l| {
            m.poly(&[[0.0, -0.5, b.fond], [l, -0.5, b.fond], [l, 0.0, glacis], [0.0, 0.0, glacis]], mur);
        });
    }
    // Encorbellement sur consoles.
    let s = 0.55;
    let n = ((perimetre / 0.75) as usize).clamp(12, 120);
    for (a, c) in aretes(&b.p) {
        m.sur(a, c, |m, l| {
            let k = ((l / perimetre * n as f32).round() as usize).max(1);
            for i in 0..k {
                let x = l * (i as f32 + 0.5) / k as f32;
                for j in 0..3 {
                    let (d, z) = (0.18 * (j + 1) as f32, zm - 0.1 + 0.24 * j as f32);
                    m.boite([x - 0.12, x + 0.12], [-d, 0.05], [z, z + 0.24], pi, "Y");
                }
            }
        });
    }
    let zc = zm + 0.62;
    let couvert = !q.t.est_plate();
    let haut = if couvert { h + 0.02 } else { h - 0.1 };
    m.moulure(
        &b.p,
        &[[-0.05, zc], [s, zc], [s, haut], [s - 0.4, haut], [s - 0.4, zc + 0.3], [-1.0, zc + 0.3]],
        mur,
        true,
    );
    m.moulure(&b.p, &[[s, zc + 0.2], [s + 0.06, zc + 0.24], [s + 0.06, zc + 0.36], [s, zc + 0.4]], pi, true);
    if couvert {
        let deborde = Couverture::new(q.p.toit).faitage(Faitage::lisse(fini(Mat::Zinc, 0x7d8488)).rayon(0.06));
        couvrir(m, b, q.t, &deborde.rive(uni(0x4a5054)), mur);
        // Égout prolongé au-dessus du chemin de ronde.
        let e = decaler(&b.p, s + 0.25, true);
        let i = decaler(&b.p, 0.2, true);
        for k in 0..e.len() {
            let j = (k + 1) % e.len();
            let z = |p: P2, d: f32| [p[0], p[1], h + 0.12 - d];
            m.poly(&[z(e[k], 0.55), z(e[j], 0.55), z(i[j], 0.0), z(i[k], 0.0)], q.p.toit);
        }
        if let Some(a) = q.t.ailes.first()
            && let Some([p, _]) = a.faite
        {
            girouette(m, [p[0], p[1], a.zr]);
        }
    } else {
        creneaux(m, &b.p, (s, haut), mur, pi, perimetre);
        m.plat(&decaler(&b.p, -0.3, true), zc + 0.32, fini(Mat::Pave, 0xa09a8c));
    }
    lierre_au_hasard(m, b, 0.7);
    herbes(m, b, 1.0, 0.55, [1.0; 3]);
}

/// Merlons au-dessus d'un parapet en saillie de `s`.
fn creneaux(m: &mut Trousse, p: &[P2], (s, z): (f32, f32), mur: Fini, pi: Fini, perimetre: f32) {
    let e = decaler(p, s, true);
    let total = (perimetre / 2.0).round().clamp(6.0, 60.0);
    for (a, c) in aretes(&e) {
        m.sur(a, c, |m, l| {
            let n = ((l / perimetre * total).round() as usize).max(1);
            let w = l / n as f32;
            for k in 0..n {
                if m.alea.chance(0.07) {
                    continue;
                }
                let x = [w * (k as f32 + 0.18), w * (k as f32 + 0.82)];
                m.boite(x, [0.0, 0.4], [z, z + 0.85], mur, "zZ");
                m.boite([x[0] - 0.06, x[1] + 0.06], [-0.06, 0.46], [z + 0.85, z + 0.97], pi, "");
            }
        });
    }
}

/// Épi de zinc et girouette.
pub(super) fn girouette(m: &mut Trousse, [x, y, z]: P3) {
    let zinc = fini(Mat::Zinc, 0x7d8488);
    let q = [[0.24, z - 0.2], [0.13, z + 0.2], [0.2, z + 0.35], [0.05, z + 0.55], [0.03, z + 1.5], [0.0, z + 1.52]];
    m.tour(&q, [x, y], zinc, 10);
    m.en([x, y, z + 1.15], 0.5, |m| {
        let f = [[0.0, 0.0, -0.12], [0.9, 0.0, -0.12], [0.75, 0.0, 0.02], [0.9, 0.0, 0.18], [0.0, 0.0, 0.18]];
        m.deux_faces(&f, uni(0x3a3c3e), uni(0x3a3c3e));
    });
}

/// Fût d'un moulin : rayon du haut, altitude du haut, rayon au pied ; le même de près et de loin.
pub fn fut_de_moulin(b: &Corps<'_>) -> P3 {
    let r = (b.largeur().min(b.profondeur()) / 2.0).clamp(1.8, 5.0);
    [0.91 * r, b.h.max(5.5) * 0.72, r]
}

/// Ailes d'un moulin, d'après son fût : ordonnée de leur plan, altitude de l'axe, longueur.
pub fn ailes([rt, z1, r]: P3) -> P3 {
    [-rt - 0.95, z1 + 0.81, (z1 * 0.78).min(r * 1.95)]
}

/// Cap des ailes d'un moulin, depuis sa façade (rad), et inclinaison de la première (°).
pub const POSE_DES_AILES: P2 = [0.3, 38.0];

/// Moulin-tour : fût conique enduit, calotte de bardeaux, ailes à treillis, queue de manœuvre.
pub fn moulin(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let [rt, z1, r] = fut_de_moulin(b);
    let h = b.h.max(5.5);
    let (c, bo, pi) = (fini(Mat::Enduit, 0xdcd6c8), bois(0x6f5f4c), taille(0xa8a090));
    let n = 40;
    let rayon = |z: f32| r - 0.09 * r * z / z1;
    let p = |z: f32, k: usize| {
        let (s, x) = (-FRAC_PI_2 + (k as f32 - 20.0) * TAU / n as f32).sin_cos();
        [rayon(z) * x, rayon(z) * s]
    };
    // (facette, bas, haut, demi-largeur en facettes) ; la porte regarde la façade.
    let trous = [
        (20, 0.0, 2.15, 2),
        (15, 0.47 * z1, 0.6 * z1, 1),
        (24, 0.65 * z1, 0.78 * z1, 1),
        (30, 0.44 * z1, 0.57 * z1, 1),
    ];
    let mut niveaux = vec![b.fond, 0.0, z1];
    niveaux.extend(trous.iter().flat_map(|t| [t.1, t.2]));
    niveaux.sort_by(f32::total_cmp);
    niveaux.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    m.egout = z1;
    for w in niveaux.windows(2) {
        let (z0, z) = (w[0], w[1]);
        for k in 0..n {
            let perce =
                |t: &(usize, f32, f32, usize)| t.0 - t.3 <= k && k < t.0 + t.3 && t.1 <= z0 + 1e-3 && z <= t.2 + 1e-3;
            if trous.iter().any(perce) {
                continue;
            }
            let (u0, u1) = (k as f32 * 5.0 / n as f32, (k + 1) as f32 * 5.0 / n as f32);
            let v = |p: P2, z: f32| [p[0], p[1], z];
            let q = [v(p(z0, k), z0), v(p(z0, k + 1), z0), v(p(z, k + 1), z), v(p(z, k), z)];
            m.poly_uv(&q, &[[u0, z0 / 4.0], [u1, z0 / 4.0], [u1, z / 4.0], [u0, z / 4.0]], c);
        }
    }
    m.egout = super::trousse::SANS_EGOUT;
    for (i, (k, za, zb, l)) in trous.into_iter().enumerate() {
        m.sur(p(za, k - l), p(za, k + l), |m, l| {
            let o = Ouv::new(0.0, l, za, zb).prof(0.45);
            let fen = Fen { h: &[0.5], c: 0x4a7a8a, ..FEN };
            let o = if i == 0 {
                o.avec(Porte { double: true, ..Porte::planches(0x4a7a8a) }.pose())
            } else {
                o.avec(fen.en(if i == 2 { Etat::Planches } else { Etat::Nette }).pose())
            };
            pan(m, &Pan::droit(l, za, zb, c), std::slice::from_ref(&o));
            m.boite([-0.18, l + 0.18], [-0.1, 0.4], [zb, zb + 0.24], pi, "");
            for (x, s) in [(0.0, -1.0), (l, 1.0)] {
                harpe(m, x, [za, zb], pi, s, &Harpe { s: 0.03, h: 0.3, a: 0.28, b: 0.15 });
            }
            m.boite([-0.15, l + 0.15], [if i == 0 { -0.5 } else { -0.12 }, 0.3], [za - 0.14, za + 0.01], pi, "");
        });
    }
    let bardeau = fini(Mat::Ardoise, 0x77695a);
    let calotte = [
        [rt - 0.3, z1 - 0.02],
        [rt + 0.32, z1 - 0.06],
        [rt + 0.32, z1 + 0.05],
        [rt * 0.55, z1 + (h - z1) * 0.6 + 0.1],
        [0.1, h],
    ];
    m.tour(&calotte, [0.0; 2], bardeau, n);
    m.cyl([0.0; 2], [0.12, 0.03], [h - 0.05, h + 0.8], fini(Mat::Zinc, 0x7d8488), 9, true);
    m.en([0.0; 3], POSE_DES_AILES[0], |m| ailes_de_moulin(m, [rt, z1, r], bo));
    // Meules posées contre le mur.
    m.en([r + 0.5, -r * 0.9, b.sol([r + 0.5, -r * 0.9])], 0.4, |m| {
        let q = [[0.12, 0.0], [0.62, 0.0], [0.62, 0.24], [0.12, 0.24], [0.12, 0.0]];
        m.tour(&q, [0.0; 2], fini(Mat::Granite, 0xa8a296), 20);
    });
    herbes(m, b, 1.3, 0.6, [1.0; 3]);
}

/// Arbre, ailes à treillis et leurs lambeaux de voile, queue de manœuvre.
fn ailes_de_moulin(m: &mut Trousse, [rt, z1, r]: P3, bo: Fini) {
    let za = z1 + 0.75;
    m.boite([-0.55, 0.55], [-rt - 0.15, -0.6], [za - 0.55, za + 0.55], bo, "");
    let [ay, zc, la] = ailes([rt, z1, r]);
    m.fut([0.0, -0.5, za - 0.1], [0.0, ay - 0.12, za + 0.08], [0.2; 2], bo.fonce(0.8), 10, true);
    let avant = [0.0, 1.0, 0.0];
    for k in 0..4 {
        let (s, c) = (POSE_DES_AILES[1] + 90.0 * k as f32).to_radians().sin_cos();
        let q = |l: f32, t: f32, y: f32| [c * l - s * t, ay + y, zc + s * l + c * t];
        m.poutre(q(0.0, 0.0, 0.0), q(la, 0.0, 0.0), [0.15, 0.13], bo, avant);
        for t in [-0.32, 0.55, 1.0] {
            let y = -0.02 - 0.05 * t;
            m.poutre(q(1.1, t, y), q(la - 0.1, t, y), [0.05, 0.05], bo, avant);
        }
        for j in 0..12 {
            let l = 1.1 + j as f32 * (la - 1.25) / 11.0;
            if !m.alea.chance(0.07) {
                m.poutre(q(l, -0.36, 0.02), q(l, 1.05, -0.07), [0.05, 0.04], bo, avant);
            }
        }
        if k == 1 || k == 2 {
            let e = k as f32 * 0.4;
            let v = [[1.2, 0.02], [1.2, 0.98], [2.8 + e, 0.95], [2.5 + e, 0.5], [3.2 + e, 0.04]];
            let p: Vec<P3> = v.iter().map(|v| q(v[0].min(la), v[1], -0.09)).collect();
            m.deux_faces(&p, uni(0xc8bfa8), uni(0xb8af98));
        }
    }
    m.boite([-0.2, 0.2], [ay - 0.2, ay + 0.2], [zc - 0.2, zc + 0.2], uni(0x2c2c2c), "");
    m.poutre([0.0, rt * 0.8, z1 + 0.3], [0.0, rt + z1 * 0.65, 0.4], [0.2, 0.2], bo, HAUT);
    for s in [-1.0, 1.0] {
        m.poutre([s * 1.2, rt * 0.7, z1 + 0.2], [0.0, rt + z1 * 0.42, z1 * 0.4], [0.1, 0.12], bo, HAUT);
    }
}

/// Fort : blockhaus de béton enterré, ou rempart de pierre selon la taille.
pub fn fort(m: &mut Trousse, q: &Projet<'_>) {
    if q.b.surface() > 700.0 || matches!(q.b.materiaux.0, 1 | 2) && q.b.h > 5.0 {
        rempart(m, q);
    } else {
        blockhaus(m, q);
    }
    herbes(m, q.b, 1.4, 0.6, [1.1, 1.05, 0.8]);
}

/// Blockhaus : embrasure à redans, porte blindée, dalle épaisse, terre et landes.
fn blockhaus(m: &mut Trousse, q: &Projet<'_>) {
    let (b, h) = (q.b, q.b.h.max(2.4));
    let be = fini(Mat::Beton, 0xa39d90);
    let rouille = fini(Mat::ToleRouille, 0x8a6450);
    let hw = h - (h * 0.33).min(1.5);
    // Embrasure sur le plus long côté libre sans porte.
    let front = b
        .cotes()
        .into_iter()
        .filter(|c| b.porte_sur(c).is_none() && c.l > 3.0)
        .max_by(|a, c| a.l.total_cmp(&c.l))
        .map(|c| c.i);
    facades(
        m,
        q,
        &Murs { haut: Some(hw), ..Murs::new(b, be) },
        |_, c| {
            if Some(c.i) == front {
                let w = 2.6f32.min(c.l * 0.36);
                return vec![Ouv::axe(c.l / 2.0, w, 0.75f32.min(hw * 0.3), hw - 0.05).prof(0.55).genre('e')];
            }
            let porte = b.porte_sur(c).filter(|_| c.l > 1.6);
            let axe = porte.map(|s| Ouv::axe(s.clamp(0.7, (c.l - 0.7).max(0.7)), 0.55, 0.0, 2.0f32.min(hw - 0.1)));
            axe.map(|o| o.prof(1.2).genre('p').avec(fond(noir()))).into_iter().collect()
        },
        |m, c, ouvs| {
            for o in ouvs {
                if o.genre == 'e' {
                    embrasure(m, o, be, rouille);
                } else {
                    m.en([o.s0 + 0.05, 0.9, 0.0], -0.5, |m| {
                        m.boite([0.0, 1.0], [-0.04, 0.04], [0.05, o.z1 - 0.08], rouille, "");
                    });
                    perron(m, b, c, o, 0.0, be);
                }
            }
            if Some(c.i) == front {
                // Impacts sur le front.
                for _ in 0..5 {
                    let (x, z) = (m.alea.entre(0.4, c.l - 0.4), m.alea.entre(0.5, hw - 0.4));
                    let s = m.alea.entre(0.15, 0.34);
                    if ouvs.iter().all(|o| x + s < o.s0 || x - s > o.s1) {
                        impact(m, [x, z], s, fini(Mat::Gravier, 0x8a8478), -0.012);
                        impact(m, [x + 0.03, z], s * 0.45, uni(0x2c2a27), -0.018);
                    }
                }
            }
        },
    );
    let clair = be.fonce(1.05);
    let d = decaler(&b.p, 0.28, true);
    m.prisme(&d, [hw, h - 0.35], clair, None);
    m.poly_r(&d.iter().map(|p| [p[0], p[1], hw]).collect::<Vec<P3>>(), clair.fonce(0.7), true);
    m.moulure(&d, &[[0.0, h - 0.35], [-0.12, h - 0.12], [-0.4, h]], clair, true);
    m.plat(&decaler(&d, -0.4, true), h, be);
    // Fers à béton d'un angle éclaté.
    let coin = d[1 % d.len()];
    for _ in 0..7 {
        let (a, l) = (m.alea.entre(-1.2, 0.4), m.alea.entre(0.4, 0.9));
        let o = [coin[0] - 0.3 + m.alea.entre(-0.2, 0.2), coin[1] + 0.3 + m.alea.entre(-0.2, 0.3), h - 0.5];
        let s = [o[0] + l * 0.6 * a.cos(), o[1] + l * 0.6 * a.sin(), o[2] + m.alea.entre(0.05, 0.35)];
        m.tube(o, s, [0.013; 2], rouille, 4);
        m.tube(s, [s[0] + 0.1, s[1], s[2] - 0.3], [0.013; 2], rouille, 4);
    }
    let sur = decaler(&b.p, -0.9, true);
    if b.surface() > 40.0 && dedans([0.0; 2], &sur) {
        // Cuve de guet sur la dalle.
        m.tour(
            &[[1.15, h], [1.15, h + 0.28], [0.62, h + 0.28], [0.62, h + 0.02], [0.0, h + 0.02]],
            [0.0; 2],
            clair,
            20,
        );
        m.cyl([0.0; 2], [0.61; 2], [h + 0.02, h + 0.03], noir(), 20, true);
    }
    talus(m, q, hw * 0.75, front);
    for _ in 0..(b.surface() * 0.5).min(60.0) as usize {
        let p = [m.alea.entre(b.x[0], b.x[1]), m.alea.entre(b.y[0], b.y[1])];
        if dedans(p, &sur) && dist(p, [0.0; 2]) > 1.3 {
            let k = m.alea.entre(0.3, 0.55);
            massif(m, [p[0], p[1], h], [k * 0.7, k], (Mat::Touffe, 2), [0.95, 0.9, 0.6]);
        }
    }
}

/// Redans d'une embrasure, chambre noire et tube rouillé, dans le repère du mur.
fn embrasure(m: &mut Trousse, o: &Ouv, be: Fini, rouille: Fini) {
    let (c, w) = (o.centre(), o.largeur() / 2.0);
    let (dw, dz) = (w * 0.21, (o.z1 - o.z0) * 0.09);
    for k in 0..3 {
        let f = k as f32;
        let (w0, w1) = (w - dw * f, w - dw * (f + 1.0));
        let (za, ta) = (o.z0 + dz * f, o.z1 - dz * 0.7 * f);
        let trou = Ouv::axe(c, w1, za + dz, ta - dz * 0.7).prof(0.55);
        m.en([c - w0, 0.55 * (f + 1.0), 0.0], 0.0, |m| {
            let trou = Ouv::axe(w0, trou.largeur() / 2.0, trou.z0, trou.z1).prof(0.55);
            pan(m, &Pan::droit(2.0 * w0, za, ta, be.fonce(1.0 - 0.06 * f)), &[trou]);
        });
    }
    let wn = w - dw * 3.0;
    m.carre([c - wn, c + wn], 2.2, [o.z0 + dz * 3.0, o.z1 - dz * 2.1], noir());
    let z = (o.z0 + o.z1) / 2.0;
    m.fut([c, 2.2, z - 0.05], [c + 0.1, -0.5, z + 0.05], [0.1, 0.075], rouille, 12, true);
    m.boite([c - wn * 0.6, c + wn * 0.6], [1.6, 1.75], [z - 0.5, z + 0.5], rouille, "");
}

/// Éclat dans un mur, contour irrégulier.
fn impact(m: &mut Trousse, [x, z]: P2, r: f32, fi: Fini, y: f32) {
    let q: Vec<P2> = (0..12)
        .map(|i| {
            let (s, c) = (i as f32 * PI / 6.0).sin_cos();
            let k = r * m.alea.entre(0.6, 1.1);
            [x + c * k, z + s * k]
        })
        .collect();
    m.plaque(&q, y, fi);
}

/// Point d'un mur enterré : où, vers où la terre s'étale, et jusqu'où au plus.
type Pied = (P2, P2, f32);

/// Pourtour enterré, en suites de côtés ; la terre tourne en éventail aux saillants, et s'arrête à
/// la bissectrice des angles rentrants.
fn enterres(b: &Corps<'_>, front: Option<usize>) -> Vec<Vec<Pied>> {
    let cotes = b.cotes();
    let n = cotes.len();
    let plein: Vec<bool> = cotes
        .iter()
        .map(|c| c.libre() && b.porte_sur(c).is_none() && c.face != Face::Avant && Some(c.i) != front)
        .collect();
    let dehors = |c: &Cote| [(c.b[1] - c.a[1]) / c.l.max(1e-3), (c.a[0] - c.b[0]) / c.l.max(1e-3)];
    let tour = |i: usize, j: usize| {
        let (o, d) = (dehors(&cotes[i]), dehors(&cotes[j]));
        (o[0] * d[1] - o[1] * d[0]).atan2(o[0] * d[0] + o[1] * d[1])
    };
    let borne = |i: usize, j: usize, s: f32| {
        let a = tour(i, j);
        if plein[i] && plein[j] && a < -0.05 { s * ((PI + a) / 2.0).tan() } else { f32::MAX }
    };
    let debut = plein.iter().position(|p| !p).unwrap_or(0);
    let mut suites: Vec<Vec<Pied>> = Vec::new();
    let mut suite: Vec<Pied> = Vec::new();
    for c in (0..n).map(|k| &cotes[(debut + k) % n]) {
        if !plein[c.i] {
            suites.extend((!suite.is_empty()).then(|| std::mem::take(&mut suite)));
            continue;
        }
        let (avant, apres) = ((c.i + n - 1) % n, (c.i + 1) % n);
        if let Some((_, o, _)) = suite.last().copied() {
            let a = tour(avant, c.i);
            let pas = (a / 0.3).ceil().max(1.0) as usize;
            for k in 1..pas {
                let (s, co) = (a * k as f32 / pas as f32).sin_cos();
                suite.push((c.a, [o[0] * co - o[1] * s, o[0] * s + o[1] * co], f32::MAX));
            }
        }
        let k = ((c.l / 0.7) as usize).clamp(1, 40);
        for i in 0..=k {
            let t = i as f32 / k as f32;
            let loin = borne(avant, c.i, c.l * t).min(borne(c.i, apres, c.l * (1.0 - t)));
            suite.push(([c.a[0] + (c.b[0] - c.a[0]) * t, c.a[1] + (c.b[1] - c.a[1]) * t], dehors(c), loin));
        }
    }
    suites.extend((!suite.is_empty()).then_some(suite));
    suites
}

/// Remblai contre les murs, sauf devant la porte et l'embrasure `front`, semé de landes ; il monte à
/// `z`, et meurt aux deux bouts.
fn talus(m: &mut Trousse, q: &Projet<'_>, z: f32, front: Option<usize>) {
    const RANGS: usize = 6;
    let b = q.b;
    for pied in enterres(b, front) {
        // Avancée le long du remblai, prise à mi-pente : un éventail compte aussi.
        let mut s = vec![0.0];
        for w in pied.windows(2) {
            let milieu = |(p, d, l): Pied| [p[0] + d[0] * l.min(1.6), p[1] + d[1] * l.min(1.6)];
            s.push(s[s.len() - 1] + dist(milieu(w[0]), milieu(w[1])));
        }
        let long = s[s.len() - 1];
        let part: Vec<f32> = s.iter().map(|x| (x.min(long - x) / 3.2).clamp(0.0, 1.0).powf(0.7)).collect();
        let rang = |j: usize| -> Vec<P3> {
            let u = 1.0 - j as f32 / RANGS as f32;
            let point = |(k, (p, d, loin)): (usize, &Pied)| {
                // Régulier près d'un angle rentrant : les deux pentes s'y rejoignent.
                let libre = if *loin < 6.0 { 0.0 } else { 1.0 };
                let plein = (3.4 + 0.45 * libre * (s[k] * 0.9).sin()) * (0.12 + 0.88 * part[k]);
                let e = (u * plein).min(*loin);
                let u = e / plein;
                let p = [p[0] + d[0] * e, p[1] + d[1] * e];
                let onde = 1.0 + 0.32 * libre * (s[k] * 2.3 + j as f32).sin() * u * (1.0 - u);
                let sol = b.sol(p);
                [p[0], p[1], sol - 0.08 + (z * part[k] - sol).max(0.0) * (1.0 - u).powf(1.3) * onde]
            };
            pied.iter().enumerate().map(point).collect()
        };
        let g: Vec<Vec<P3>> = (0..=RANGS).map(rang).collect();
        m.nappe(&g, fini(Mat::Gravier, 0x6b6f42));
        for _ in 0..(pied.len() * 2).min(90) {
            let p = g[m.alea.entier(RANGS)][m.alea.entier(pied.len())];
            let h = m.alea.entre(0.35, 0.7);
            massif(m, [p[0], p[1], p[2] - 0.05], [h * 0.6, h], (Mat::Touffe, 2), [0.95, 0.9, 0.6]);
        }
    }
}

/// Rempart : escarpe en fruit, cordon, embrasures, parapet, échauguettes aux saillants.
fn rempart(m: &mut Trousse, q: &Projet<'_>) {
    let (b, h) = (q.b, q.b.h);
    let mur = if matches!(q.p.mur.mat, Mat::Granite | Mat::Moellon | Mat::Brique) {
        q.p.mur
    } else {
        fini(Mat::Moellon, 0xb0a690)
    };
    let pi = mur.en(Mat::Taille).vers(0xd8d0bc, 0.4);
    let zc = h * 0.78;
    facades(
        m,
        q,
        &Murs { haut: Some(h), ..Murs::new(b, mur).tableau(pi) },
        |_, c| {
            let mut out = Vec::new();
            if let Some(s) = b.porte_sur(c).filter(|_| c.l > 6.0) {
                let o = Ouv::axe(s.clamp(2.2, c.l - 2.2), 1.6, 0.0, 3.6f32.min(zc - 0.4)).arc(1.2, 12).prof(0.8);
                out.push(o.genre('p').avec(Porte { double: true, ..Porte::planches(0x5a4632) }.pose()));
            }
            for x in travees(c.l, 7.5, 3.0, 1.2) {
                let o = Ouv::axe(x, 0.35, (zc * 0.45).max(1.2), (zc * 0.45).max(1.2) + 0.9).prof(0.6);
                out.push(o.genre('e').avec(fond(noir())));
            }
            out
        },
        |m, c, ouvs| {
            for o in ouvs {
                encadrement(m, o, pi, [0.3, 0.05], None);
                if o.genre == 'p' {
                    perron(m, b, c, o, 0.0, pi);
                }
            }
        },
    );
    m.moulure(&b.p, &[[0.0, zc - 0.14], [0.16, zc - 0.05], [0.16, zc + 0.05], [0.0, zc + 0.14]], pi, true);
    chainage(m, &b.p, [0.0, zc - 0.2], pi, &Harpe { h: 0.45, a: 0.8, b: 0.5, ..HARPE }, |_| false);
    terrasse(m, b, h - 0.6, 0.6, pi, fini(Mat::Gravier, 0x7d8058));
    // Échauguettes aux angles saillants.
    let n = b.p.len();
    let mut posees = 0;
    for i in 0..n {
        let (a, c, d) = (b.p[(i + n - 1) % n], b.p[i], b.p[(i + 1) % n]);
        let saillant = (c[0] - a[0]) * (d[1] - c[1]) - (c[1] - a[1]) * (d[0] - c[0]) > 0.0;
        if !saillant || posees > 5 || dist(a, c) < 6.0 || dist(c, d) < 6.0 {
            continue;
        }
        posees += 1;
        let z = h;
        let profil = [
            [0.05, z - 2.2],
            [0.45, z - 1.5],
            [0.95, z - 0.7],
            [0.95, z + 1.7],
            [1.12, z + 1.75],
            [1.12, z + 1.9],
            [0.55, z + 2.5],
            [0.0, z + 2.8],
        ];
        m.tour(&profil, c, pi, 14);
        boule(m, [c[0], c[1], z + 2.95], 0.18, pi, 9, 1.0);
    }
}
