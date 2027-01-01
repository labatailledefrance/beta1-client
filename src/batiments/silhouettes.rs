//! Ce qui dépasse d'un bâtiment à occuper et le fait reconnaître de loin (B-02) : vigies, tours, cheminées, pylônes,
//! dômes, châteaux d'eau, enseignes de toit. Les mêmes pièces servent de près et de loin ([`Trousse::loin`]) : la
//! silhouette ne change pas quand on s'approche, seules les petites pièces s'ajoutent.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::corps::Cote;
use super::famille::{Projet, uni};
use super::lettres;
use super::matiere::{Fini, Mat, fini};
use super::ouvertures::{noir, vitre};
use super::trousse::{P2, P3, Trousse, aretes, dist};

const HAUT: P3 = [0.0, 0.0, 1.0];
/// Blanc et rouge du balisage aérien, passés.
const BALISE: [u32; 2] = [0xb23a30, 0xd8d5cc];

/// Point à `r` m de `c`, dans la direction `a` (radians).
pub fn autour(c: P2, r: f32, a: f32) -> P2 {
    let (s, x) = a.sin_cos();
    [c[0] + r * x, c[1] + r * s]
}

/// Contour à `n` pans autour de `c`, un pan face à la façade (-y).
pub fn polygone(c: P2, r: f32, n: usize) -> Vec<P2> {
    let pas = TAU / n as f32;
    (0..n).map(|k| autour(c, r, -FRAC_PI_2 + pas * (k as f32 - 0.5))).collect()
}

/// Garde-corps d'acier le long d'un contour fermé, posé à l'altitude `z`. De loin, rien.
pub fn rambarde(m: &mut Trousse, p: &[P2], z: f32, fi: Fini) {
    if m.loin {
        return;
    }
    for (a, b) in aretes(p) {
        for h in [0.55, 1.05] {
            m.tube([a[0], a[1], z + h], [b[0], b[1], z + h], [0.028; 2], fi, 5);
        }
        let n = (dist(a, b) / 1.4).ceil().max(1.0) as usize;
        for k in 0..n {
            let t = k as f32 / n as f32;
            let q = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            m.tube([q[0], q[1], z], [q[0], q[1], z + 1.05], [0.028; 2], fi, 5);
        }
    }
}

/// Échelle à crinoline le long de la direction `cap`, contre un fût de rayon `r`. De loin, rien.
pub fn echelle(m: &mut Trousse, c: P2, r: f32, cap: f32, [z0, z1]: P2) {
    if m.loin || z1 - z0 < 1.0 {
        return;
    }
    let fer = uni(0x7c8284);
    let n = ((z1 - z0) / 0.45) as usize;
    m.en([c[0], c[1], 0.0], cap, |m| {
        for y in [-0.22, 0.22] {
            m.poutre([r + 0.16, y, z0], [r + 0.16, y, z1], [0.05, 0.05], fer, [1.0, 0.0, 0.0]);
        }
        for k in 1..n {
            let z = z0 + (z1 - z0) * k as f32 / n as f32;
            m.tube([r + 0.16, -0.22, z], [r + 0.16, 0.22, z], [0.016; 2], fer, 4);
            if k.is_multiple_of(4) {
                let arceau: Vec<P2> = (0..=6).map(|i| autour([r + 0.16, 0.0], 0.38, -1.5 + 0.5 * i as f32)).collect();
                for w in arceau.windows(2) {
                    m.tube([w[0][0], w[0][1], z], [w[1][0], w[1][1], z], [0.014; 2], fer, 4);
                }
            }
        }
    });
}

/// Antenne fouet.
pub fn fouet(m: &mut Trousse, [x, y]: P2, [z0, z1]: P2) {
    m.tube([x, y, z0], [x, y, z1], [0.06, 0.03], uni(0x8d9394), 6);
}

/// Une vigie : salle vitrée à `n` pans autour de `c`.
#[derive(Debug, Clone, Copy)]
pub struct Vigie {
    /// Centre.
    pub c: P2,
    /// Rayon du plancher, et pans.
    pub r: f32,
    /// Pans.
    pub n: usize,
    /// Plancher.
    pub z: f32,
    /// Hauteur, du plancher au toit.
    pub h: f32,
    /// Allège et bandeau du toit.
    pub fi: Fini,
}

impl Vigie {
    /// Pose la vigie ; rend l'altitude du dessus de son toit.
    pub fn pose(&self, m: &mut Trousse) -> f32 {
        let (z0, za, zv) = (self.z, self.z + self.h * 0.32, self.z + self.h);
        // Les vitres penchent vers le dehors : le ciel ne s'y reflète pas.
        let [bas, haut] = [self.r, self.r * 1.16].map(|r| polygone(self.c, r, self.n));
        let toit = polygone(self.c, self.r * 1.16 + 0.45, self.n);
        let [p, q] = [&bas, &haut].map(|p| p.as_slice());
        m.prisme(p, [z0, za], self.fi, Some(uni(0x3c4144)));
        let fer = uni(0x3a4042);
        for i in 0..self.n {
            let j = (i + 1) % self.n;
            let (a, b, c, d) = (p[i], p[j], q[j], q[i]);
            m.poly(&[[a[0], a[1], za], [b[0], b[1], za], [c[0], c[1], zv], [d[0], d[1], zv]], vitre());
            m.poutre([a[0], a[1], za], [d[0], d[1], zv], [0.12, 0.12], fer, HAUT);
            if !m.loin && m.alea.chance(0.35) {
                // Un carreau tombé.
                let t = |a: P2, d: P2, u: f32| [a[0] + (d[0] - a[0]) * u, a[1] + (d[1] - a[1]) * u];
                let (e, f) = (t(a, b, 0.2), t(a, b, 0.7));
                let (g, h) = (t(d, c, 0.62), t(d, c, 0.3));
                let k = 1.004;
                let pose = |p: P2, z: f32| [self.c[0] + (p[0] - self.c[0]) * k, self.c[1] + (p[1] - self.c[1]) * k, z];
                m.poly(&[pose(e, za + 0.06), pose(f, za + 0.06), pose(g, zv - 0.1), pose(h, zv - 0.25)], noir());
            }
        }
        m.moulure(p, &[[0.0, za - 0.08], [0.1, za - 0.06], [0.1, za + 0.04], [0.0, za + 0.06]], fer, true);
        // Dessous du débord, bandeau, couverture.
        for i in 0..self.n {
            let j = (i + 1) % self.n;
            m.poly(
                &[q[i], q[j], toit[j], toit[i]].map(|p| [p[0], p[1], zv]).into_iter().rev().collect::<Vec<P3>>(),
                fer,
            );
        }
        m.prisme(&toit, [zv, zv + 0.42], self.fi, Some(fini(Mat::Gravier, 0x8a8880)));
        zv + 0.42
    }
}

/// Cheminée : fût conique de rayons `r`, de `z[0]` à `z[1]`, le tiers du haut balisé de rouge et de blanc.
pub fn cheminee(m: &mut Trousse, c: P2, r: P2, z: P2, fi: Fini) {
    let n = if m.loin { 14 } else { 28 };
    let rayon = |t: f32| r[0] + (r[1] - r[0]) * t;
    let alt = |t: f32| z[0] + (z[1] - z[0]) * t;
    m.cyl(c, [r[0], rayon(0.62)], [z[0], alt(0.62)], fi, n, false);
    let bandes = 4;
    for k in 0..bandes {
        let (a, b) = (0.62 + 0.38 * k as f32 / bandes as f32, 0.62 + 0.38 * (k + 1) as f32 / bandes as f32);
        m.cyl(c, [rayon(a), rayon(b)], [alt(a), alt(b)], uni(BALISE[k % 2]), n, false);
    }
    // Couronne, et le conduit noir.
    let (rh, zh) = (r[1], z[1]);
    m.tour(&[[rh, zh - 0.3], [rh + 0.14, zh - 0.25], [rh + 0.14, zh], [rh * 0.72, zh]], c, fi.fonce(0.6), n);
    m.cyl(c, [0.0, rh * 0.72], [zh - 0.02, zh - 0.01], noir(), n, true);
    echelle(m, c, rayon(0.5), -0.9, [z[0] + 1.0, zh - 0.6]);
    if !m.loin {
        let p = polygone(c, rayon(0.62) + 0.7, 10);
        m.tour(
            &[[rayon(0.62), alt(0.62) - 0.1], [rayon(0.62) + 0.75, alt(0.62)], [rayon(0.62), alt(0.62)]],
            c,
            uni(0x6c7274),
            n,
        );
        rambarde(m, &p, alt(0.62), uni(0x8d9394));
    }
}

/// Pylône carré en treillis : demi-côtés `l`, de `z[0]` à `z[1]`, tronçons alternés de deux teintes.
pub fn treillis(m: &mut Trousse, c: P2, l: P2, z: P2, teintes: [Fini; 2]) {
    let n = ((z[1] - z[0]) / (3.2 * (l[0] + l[1])).max(1.6)).round().clamp(2.0, 14.0) as usize;
    let demi = |k: usize| l[0] + (l[1] - l[0]) * k as f32 / n as f32;
    let alt = |k: usize| z[0] + (z[1] - z[0]) * k as f32 / n as f32;
    let coin = |k: usize, i: usize| {
        let (s, d) = ([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]][i % 4], demi(k));
        [c[0] + s[0] * d, c[1] + s[1] * d, alt(k)]
    };
    let e = (l[0] * 0.14).clamp(0.07, 0.2);
    for k in 0..n {
        let fi = teintes[k % 2];
        for i in 0..4 {
            m.poutre(coin(k, i), coin(k + 1, i), [e, e], fi, [0.0, 1.0, 0.0]);
            m.poutre(coin(k + 1, i), coin(k + 1, i + 1), [e * 0.6, e * 0.6], fi, HAUT);
            let (a, b) = if k % 2 == 0 { (i, i + 1) } else { (i + 1, i) };
            m.poutre(coin(k, a), coin(k + 1, b), [e * 0.6, e * 0.6], fi, HAUT);
        }
    }
}

/// Teintes du balisage d'un pylône.
pub fn balisage() -> [Fini; 2] {
    BALISE.map(uni)
}

/// Sphère sur ses poteaux (gaz, carburant sous pression), le bas à `z`.
pub fn sphere(m: &mut Trousse, c: P2, r: f32, z: f32, fi: Fini) {
    let n = if m.loin { 16 } else { 32 };
    let zc = z + r * 1.35;
    let profil: Vec<P2> = (1..=12)
        .map(|k| {
            let (s, x) = (PI * k as f32 / 12.0).sin_cos();
            [r * s, zc - r * x]
        })
        .collect();
    m.galbe(&profil, c, fi, n);
    for k in 0..8 {
        let p = autour(c, r * 0.96, TAU * k as f32 / 8.0);
        m.tube([p[0], p[1], z], [p[0], p[1], zc], [r * 0.045; 2], fi.fonce(0.7), 7);
    }
    m.tour(
        &[[r * 1.01, zc - 0.1], [r * 1.04, zc - 0.1], [r * 1.04, zc + 0.1], [r * 1.01, zc + 0.1]],
        c,
        fi.fonce(0.6),
        n,
    );
}

/// Dôme de béton d'un réacteur : fût de rayon `r`, du sol `z[0]` à la ceinture `z[1]`, puis la coupole.
pub fn dome(m: &mut Trousse, c: P2, r: f32, z: P2, fi: Fini) {
    let n = if m.loin { 24 } else { 56 };
    m.cyl(c, [r; 2], z, fi, n, false);
    let ceinture = [[r, z[1] - 0.9], [r * 1.05, z[1] - 0.8], [r * 1.05, z[1]], [r * 0.99, z[1] + 0.1]];
    m.tour(&ceinture, c, fi.fonce(0.88), n);
    let profil: Vec<P2> = (0..=9)
        .map(|k| {
            let (s, x) = (FRAC_PI_2 * k as f32 / 9.0).sin_cos();
            [r * 0.99 * x, z[1] + 0.1 + r * 0.55 * s]
        })
        .collect();
    m.galbe(&profil, c, fi.fonce(1.05), n);
    if m.loin {
        return;
    }
    // Contreforts où s'ancrent les câbles de précontrainte.
    for k in 0..4 {
        let a = TAU * (k as f32 + 0.5) / 4.0;
        m.en([c[0], c[1], 0.0], a, |m| {
            m.boite([r - 0.1, r + 0.45], [-0.9, 0.9], [z[0], z[1] - 0.8], fi.fonce(0.93), "x");
        });
    }
}

/// Château d'eau : fût évasé en cuve de rayon `r`, haut de `z[1]`, bandeau peint.
pub fn chateau_d_eau(m: &mut Trousse, c: P2, r: f32, z: P2, bandeau: Fini) {
    let n = if m.loin { 20 } else { 48 };
    let beton = fini(Mat::BetonLisse, 0xc9c5b8);
    let (rf, zc) = (r * 0.36, z[1] - r * 0.95);
    m.galbe(&[[rf * 1.15, z[0]], [rf, z[0] + (zc - z[0]) * 0.4], [rf, zc - r * 0.75]], c, beton, n);
    let evase: Vec<P2> = (0..=7)
        .map(|k| {
            let t = k as f32 / 7.0;
            [rf + (r - rf) * (1.0 - (FRAC_PI_2 * t).cos()), zc - r * 0.75 + r * 0.75 * (FRAC_PI_2 * t).sin()]
        })
        .collect();
    m.galbe(&evase, c, beton, n);
    let zb = [zc + (z[1] - zc) * 0.3, zc + (z[1] - zc) * 0.62];
    m.cyl(c, [r; 2], [zc, zb[0]], beton, n, false);
    m.cyl(c, [r * 1.004; 2], zb, bandeau, n, false);
    m.cyl(c, [r; 2], [zb[1], z[1]], beton, n, false);
    m.tour(
        &[[r, z[1] - 0.25], [r + 0.25, z[1] - 0.2], [r + 0.25, z[1]], [r * 0.98, z[1] + 0.12]],
        c,
        beton.fonce(0.85),
        n,
    );
    m.galbe(
        &[[r * 0.98, z[1] + 0.1], [r * 0.5, z[1] + r * 0.13], [0.0, z[1] + r * 0.17]],
        c,
        fini(Mat::Beton, 0xaaa698),
        n,
    );
    m.cyl(c, [r * 0.14; 2], [z[1] + r * 0.1, z[1] + r * 0.17 + 1.1], beton, 12, true);
    echelle(m, c, rf, 0.6, [z[0] + 1.0, zc - r * 0.7]);
    rambarde(m, &polygone(c, r * 0.93, 18), z[1] + 0.05, uni(0x8d9394));
}

/// Croix de `l` m de haut, en relief sur les quatre faces d'un cube posé sur un pied : le H des hôpitaux est au sol, la
/// croix se voit de partout.
pub fn cube_a_croix(m: &mut Trousse, [x, y]: P2, [z0, z1]: P2, l: f32) {
    let (bleu, blanc, d) = (uni(0x2a4f9a), uni(0xe9e8e2), l / 2.0);
    m.boite([x - 0.14, x + 0.14], [y - 0.14, y + 0.14], [z0, z1], uni(0x8d9394), "zZ");
    m.boite([x - d, x + d], [y - d, y + d], [z1, z1 + l], bleu, "");
    for k in 0..4 {
        m.en([x, y, z1 + d], FRAC_PI_2 * k as f32, |m| {
            let (b, e) = (l * 0.36, l * 0.13);
            m.boite([-e, e], [-d - 0.08, -d], [-b, b], blanc, "Y");
            m.boite([-b, -e], [-d - 0.08, -d], [-e, e], blanc, "YX");
            m.boite([e, b], [-d - 0.08, -d], [-e, e], blanc, "Yx");
        });
    }
}

/// Hélisurface à huit pans, sur ses pieds, au-dessus d'un toit d'altitude `z` : cercle, H, feux. Rend son altitude.
pub fn helisurface(m: &mut Trousse, c: P2, r: f32, z: f32) -> f32 {
    let (zp, bord, blanc) = (z + 1.9, uni(0xb23a30), uni(0xe4e2da));
    let p = polygone(c, r, 8);
    m.prisme(&p, [zp - 0.4, zp], bord, Some(fini(Mat::Beton, 0x5f6466)));
    m.poly(&p.iter().rev().map(|q| [q[0], q[1], zp - 0.4]).collect::<Vec<P3>>(), uni(0x565b5d));
    // Peintures, à plat : elles ne montent que de quoi ne pas se confondre avec le béton.
    let n = 32;
    let (r0, r1) = (r * 0.7, r * 0.8);
    for k in 0..n {
        let (a, b) = (TAU * k as f32 / n as f32, TAU * (k + 1) as f32 / n as f32);
        m.plat(&[autour(c, r0, a), autour(c, r1, a), autour(c, r1, b), autour(c, r0, b)], zp + 0.02, blanc);
    }
    let (l, e, h) = (r * 0.26, r * 0.09, r * 0.42);
    let carre =
        |x: P2, y: P2| [[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]].map(|q| [c[0] + q[0], c[1] + q[1]]);
    for x in [[-l - e, -l + e], [l - e, l + e]] {
        m.plat(&carre(x, [-h, h]), zp + 0.02, blanc);
    }
    m.plat(&carre([-l + e, l - e], [-e, e]), zp + 0.02, blanc);
    for (k, q) in p.iter().enumerate() {
        let dedans = [c[0] + (q[0] - c[0]) * 0.8, c[1] + (q[1] - c[1]) * 0.8];
        m.tube([dedans[0], dedans[1], z - 0.3], [dedans[0], dedans[1], zp - 0.3], [0.13; 2], uni(0x8d9394), 7);
        if !m.loin {
            let s = p[(k + 1) % p.len()];
            m.cyl([(q[0] + s[0]) / 2.0, (q[1] + s[1]) / 2.0], [0.09; 2], [zp, zp + 0.16], uni(0xc8b84a), 8, true);
            // Filet de sécurité, qui déborde.
            let hors = |q: P2, k: f32| [c[0] + (q[0] - c[0]) * k, c[1] + (q[1] - c[1]) * k];
            let (a, b, d) = (hors(*q, 1.0), hors(s, 1.0), 1.0 + 1.1 / r);
            let (e, f) = (hors(s, d), hors(*q, d));
            let filet =
                [[a[0], a[1], zp - 0.1], [f[0], f[1], zp + 0.05], [e[0], e[1], zp + 0.05], [b[0], b[1], zp - 0.1]];
            m.panneau(&filet, 4.0, fini(Mat::Grillage, 0x6a6f70));
        }
    }
    zp
}

/// Horloge ronde de rayon `r`, dans le plan du mur, centrée en (`x`, `z`) : cadran, cerclage, aiguilles arrêtées.
pub fn horloge(m: &mut Trousse, [x, z]: P2, r: f32) {
    let n = if m.loin { 16 } else { 32 };
    let cercle = |r: f32| (0..n).map(|k| autour([x, z], r, TAU * k as f32 / n as f32)).collect::<Vec<P2>>();
    let (fer, bord, dedans) = (uni(0x2c3032), cercle(r), cercle(r * 0.88));
    m.plaque(&dedans, -0.1, uni(0xe9e6da));
    for k in 0..n {
        let (a, b, c, d) = (bord[k], bord[(k + 1) % n], dedans[(k + 1) % n], dedans[k]);
        m.poly(&[[a[0], -0.16, a[1]], [b[0], -0.16, b[1]], [c[0], -0.16, c[1]], [d[0], -0.16, d[1]]], fer);
        m.poly(&[[b[0], 0.0, b[1]], [a[0], 0.0, a[1]], [a[0], -0.16, a[1]], [b[0], -0.16, b[1]]], fer);
        m.poly(&[[c[0], -0.1, c[1]], [c[0], -0.16, c[1]], [d[0], -0.16, d[1]], [d[0], -0.1, d[1]]], fer);
    }
    for k in 0..12 {
        let a = TAU * k as f32 / 12.0;
        let (p, q) = (autour([x, z], r * 0.68, a), autour([x, z], r * 0.82, a));
        m.poutre([p[0], -0.12, p[1]], [q[0], -0.12, q[1]], [r * 0.07, 0.03], fer, [0.0, -1.0, 0.0]);
    }
    for (l, e, a) in [(0.46, 0.1, 2.3), (0.7, 0.07, 0.5)] {
        let q = autour([x, z], r * l, a);
        m.poutre([x, -0.14, z], [q[0], -0.14, q[1]], [r * e, 0.03], fer, [0.0, -1.0, 0.0]);
    }
}

/// Grande enseigne au-dessus de la façade `f`, entre deux distances de son début : un panneau sur ses montants, lu des
/// deux côtés. Une place trop étroite pour des lettres lisibles n'en a pas.
pub fn titre(m: &mut Trousse, q: &Projet<'_>, f: &Cote, [de, a]: P2, (mot, [fond, encre]): (&str, [u32; 2])) {
    let long = lettres::longueur(mot) + 1.0;
    let h = (0.94 * (a - de) / long).min(2.2);
    if h < 0.5 {
        return;
    }
    // Au bas de la pente, sur un long pan ; au ras de l'acrotère, sur une terrasse.
    let haut = q.t.profil(f.a, f.b);
    let z = haut.iter().map(|p| p[1]).fold(f32::MAX, f32::min) + if q.t.est_plate() { 0.55 } else { 0.35 };
    let (x, l, y) = ((de + a) / 2.0, long * h / 2.0, if q.t.est_plate() { -0.05 } else { -0.75 });
    let (fond, encre, fer) = (uni(fond), uni(encre), uni(0x4a5052));
    m.sur(f.a, f.b, |m, _| {
        m.boite([x - l, x + l], [y - 0.16, y], [z, z + h * 1.75], fond, "");
        lettres::ecrire(m, mot, [x, y - 0.16, z + h * 0.24], h, encre);
        m.en([x, y, 0.0], PI, |m| lettres::ecrire(m, mot, [0.0, 0.0, z + h * 0.24], h, encre));
        let n = (l * 2.0 / 3.0).ceil().max(1.0) as usize;
        for k in 0..=n {
            let u = x - l * 0.94 + l * 1.88 * k as f32 / n as f32;
            m.poutre([u, y - 0.08, z - 0.6], [u, y - 0.08, z + 0.1], [0.12, 0.12], fer, [0.0, 1.0, 0.0]);
            if !m.loin {
                m.poutre([u, y + 0.06, z + h], [u, y + 1.1, z - 0.4], [0.07, 0.07], fer, HAUT);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::trousse::tests::surface;
    use super::*;

    /// Une pièce, et son nom.
    type Piece<'a> = (&'a str, &'a dyn Fn(&mut Trousse));

    /// Chaque pièce se ferme, regarde dehors et garde sa silhouette de loin.
    #[test]
    fn pieces_de_pres_et_de_loin() {
        let beton = fini(Mat::Beton, 0xb0aca0);
        let pieces: [Piece; 10] = [
            ("vigie", &|m| {
                Vigie { c: [1.0, 2.0], r: 3.0, n: 8, z: 10.0, h: 3.4, fi: beton }.pose(m);
            }),
            ("cheminée", &|m| cheminee(m, [0.0, 0.0], [2.0, 1.3], [0.0, 40.0], beton)),
            ("treillis", &|m| treillis(m, [0.0, 0.0], [1.2, 0.4], [3.0, 40.0], balisage())),
            ("sphère", &|m| sphere(m, [0.0, 0.0], 5.0, 0.0, beton)),
            ("dôme", &|m| dome(m, [0.0, 0.0], 12.0, [0.0, 20.0], beton)),
            ("château d'eau", &|m| chateau_d_eau(m, [0.0, 0.0], 6.0, [0.0, 25.0], uni(0x3a6ea5))),
            ("croix", &|m| cube_a_croix(m, [0.0, 0.0], [8.0, 10.0], 3.0)),
            ("hélisurface", &|m| {
                helisurface(m, [0.0, 0.0], 8.0, 12.0);
            }),
            ("horloge", &|m| horloge(m, [0.0, 5.0], 1.2)),
            ("fouet", &|m| fouet(m, [0.0, 0.0], [0.0, 5.0])),
        ];
        for (nom, piece) in pieces {
            let [pres, loin] = [false, true].map(|loin| {
                let mut m = Trousse::new(3);
                m.loin = loin;
                piece(&mut m);
                assert!(surface(&m.plein) > 0.0, "{nom}");
                assert!(m.plein.positions.iter().flatten().all(|x| x.is_finite()), "{nom}");
                let z = m.plein.positions.iter().map(|p| p[2]);
                (z.clone().fold(f32::MAX, f32::min), z.fold(f32::MIN, f32::max), m.plein.indices.len() / 3)
            });
            assert!((pres.1 - loin.1).abs() < 1.2 && loin.2 <= pres.2, "{nom} : {pres:?} de près, {loin:?} de loin");
        }
    }
}
