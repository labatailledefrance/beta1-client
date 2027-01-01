//! Trousse de pièces des bâtiments vus de près (B-02) : polygones, pavés, poutres, tubes, fûts,
//! moulures, dans un repère local. Aucun booléen : un mur percé est découpé en bandes
//! (`ouvertures::pan`), un toit en polygones convexes (`toits`).
//!
//! Mètres, z vers le haut depuis le rez-de-chaussée ; un mur se bâtit dans son repère : x le long
//! du mur, -y vers la rue.

use std::f32::consts::TAU;

use beta1_common::rng::{mix, uniform};

use super::matiere::{Fini, Mat, Texte};
use super::ouvertures::VITRE;
use crate::relief::Maillage;

/// Point du plan.
pub type P2 = [f32; 2];
/// Point de l'espace.
pub type P3 = [f32; 3];

/// Altitude du haut d'un mur sans coulures.
pub const SANS_EGOUT: f32 = 99.0;

/// La pièce derrière la vitre posée en `p` s'allume la nuit (G-04) : la même à chaque maillage.
fn allumee(p: P3) -> bool {
    let decimetres = p.map(|x| (x * 10.0).round() as i64 as u64);
    let graine = decimetres.into_iter().fold(0, |g, x| mix(g ^ x));
    uniform(graine) < super::ALLUMEES
}

/// Tirages d'un bâtiment : une suite, toujours la même pour la même graine.
#[derive(Debug, Clone)]
pub struct Alea(u64);

impl Alea {
    /// Suite d'une graine.
    pub fn new(graine: u64) -> Alea {
        Alea(graine)
    }

    /// Dans [0, 1[.
    pub fn tirer(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        uniform(mix(self.0))
    }

    /// Dans [a, b[.
    pub fn entre(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.tirer()
    }

    /// Entier dans [0, n[ (0 si `n` est nul).
    pub fn entier(&mut self, n: usize) -> usize {
        ((self.tirer() * n as f32) as usize).min(n.saturating_sub(1))
    }

    /// Vrai avec la probabilité `p`.
    pub fn chance(&mut self, p: f32) -> bool {
        self.tirer() < p
    }

    /// Un élément d'une liste non vide.
    pub fn parmi<T: Copy>(&mut self, l: &[T]) -> T {
        l[self.entier(l.len())]
    }

    /// Loi normale centrée réduite, bornée à trois écarts-types.
    pub fn normale(&mut self) -> f32 {
        let (a, b) = (self.tirer().max(1e-6), self.tirer());
        ((-2.0 * a.ln()).sqrt() * (TAU * b).cos()).clamp(-3.0, 3.0)
    }
}

/// Repère local : origine et rotation autour de z.
#[derive(Debug, Clone, Copy)]
struct Repere {
    o: P3,
    c: f32,
    s: f32,
}

impl Repere {
    fn point(&self, p: P3) -> P3 {
        let d = self.sens(p);
        [self.o[0] + d[0], self.o[1] + d[1], self.o[2] + d[2]]
    }

    fn sens(&self, p: P3) -> P3 {
        [self.c * p[0] - self.s * p[1], self.s * p[0] + self.c * p[1], p[2]]
    }
}

/// Un bâtiment en construction : deux maillages (plein, ajouré) dans le repère du bâtiment, puis
/// dans celui de la tile ([`Trousse::finir`]).
///
/// Chaque sommet porte ce que lit `detail.wesl` : teinte et hauteur au-dessus du
/// rez-de-chaussée (couleur), repère de la matière (uv), couche et salissure, puis distance sous
/// l'égout (uv_b).
pub struct Trousse {
    /// Pièces pleines.
    pub plein: Maillage,
    /// Pièces découpées (ferronneries, feuillages, inscriptions).
    pub ajoure: Maillage,
    /// Tirages du bâtiment.
    pub alea: Alea,
    /// Altitude du haut du mur en cours, d'où partent les coulures.
    pub egout: f32,
    /// Salissure imposée aux pièces suivantes, sinon celle de leur matière.
    pub sale: Option<f32>,
    /// Vitres soufflées par une explosion.
    pub soufflees: bool,
    /// Pour l'aspect lointain : la silhouette seule, sans les petites pièces.
    pub loin: bool,
    repere: Repere,
}

impl Trousse {
    /// Trousse vide.
    pub fn new(graine: u64) -> Trousse {
        Trousse {
            plein: Maillage::default(),
            ajoure: Maillage::default(),
            alea: Alea::new(graine),
            egout: SANS_EGOUT,
            sale: None,
            soufflees: false,
            loin: false,
            repere: Repere { o: [0.0; 3], c: 1.0, s: 0.0 },
        }
    }

    /// Pièces posées par `f` dans un repère local : origine `o`, tourné de `ang` radians.
    pub fn en<T>(&mut self, o: P3, ang: f32, f: impl FnOnce(&mut Trousse) -> T) -> T {
        let avant = self.repere;
        let (s, c) = ang.sin_cos();
        self.repere = Repere { o: avant.point(o), c: avant.c * c - avant.s * s, s: avant.s * c + avant.c * s };
        let x = f(self);
        self.repere = avant;
        x
    }

    /// Pièces posées par `f` dans le repère du mur de `a` à `b` (extérieur à droite, donc en -y) ;
    /// `f` reçoit la longueur du mur.
    pub fn sur<T>(&mut self, a: P2, b: P2, f: impl FnOnce(&mut Trousse, f32) -> T) -> T {
        self.en([a[0], a[1], 0.0], (b[1] - a[1]).atan2(b[0] - a[0]), |m| f(m, dist(a, b)))
    }

    /// Passe du repère du bâtiment à celui de la tile : rotation, puis translation.
    pub fn finir(&mut self, o: P3, ang: f32) {
        let (s, c) = ang.sin_cos();
        let r = Repere { o, c, s };
        for m in [&mut self.plein, &mut self.ajoure] {
            for p in &mut m.positions {
                *p = r.point(*p);
            }
            for n in &mut m.normales {
                *n = r.sens(*n);
            }
        }
    }

    /// Polygone plan, sens direct vu de l'extérieur ; repère de matière déduit de sa pente.
    pub fn poly(&mut self, pts: &[P3], fi: Fini) {
        self.emettre(pts, None, None, fi);
    }

    /// [`Trousse::poly`], retourné si `r`.
    pub fn poly_r(&mut self, pts: &[P3], fi: Fini, r: bool) {
        if r {
            let q: Vec<P3> = pts.iter().rev().copied().collect();
            self.emettre(&q, None, None, fi);
        } else {
            self.emettre(pts, None, None, fi);
        }
    }

    /// Les deux faces d'un polygone.
    pub fn deux_faces(&mut self, pts: &[P3], fi: Fini, dos: Fini) {
        self.poly(pts, fi);
        self.poly_r(pts, dos, true);
    }

    /// Polygone au repère de matière donné (en répétitions, v vers le haut).
    pub fn poly_uv(&mut self, pts: &[P3], uv: &[P2], fi: Fini) {
        self.emettre(pts, Some(uv), None, fi);
    }

    /// Panneau d'une matière ajourée, répétée `n` fois en largeur, une en hauteur.
    pub fn panneau(&mut self, q: &[P3; 4], n: f32, fi: Fini) {
        self.poly_uv(q, &[[0.0, 0.004], [n, 0.004], [n, 0.996], [0.0, 0.996]], fi);
    }

    /// Panneau vertical posé au sol, de `a` à `b`, de `z0` à `z1`.
    pub fn voile(&mut self, a: P2, b: P2, z: P2, n: f32, fi: Fini) {
        self.panneau(&[[a[0], a[1], z[0]], [b[0], b[1], z[0]], [b[0], b[1], z[1]], [a[0], a[1], z[1]]], n, fi);
    }

    /// Rectangle vertical dans le plan `y` d'un mur.
    pub fn carre(&mut self, x: P2, y: f32, z: P2, fi: Fini) {
        self.poly(&[[x[0], y, z[0]], [x[1], y, z[0]], [x[1], y, z[1]], [x[0], y, z[1]]], fi);
    }

    /// Contour (x, z) dans le plan `y` d'un mur.
    pub fn plaque(&mut self, q: &[P2], y: f32, fi: Fini) {
        let p: Vec<P3> = q.iter().map(|p| [p[0], y, p[1]]).collect();
        self.poly(&p, fi);
    }

    /// Emprise à plat, à l'altitude `z`, vue d'en haut.
    pub fn plat(&mut self, q: &[P2], z: f32, fi: Fini) {
        let p: Vec<P3> = q.iter().map(|p| [p[0], p[1], z]).collect();
        self.poly(&p, fi);
    }

    /// Nappe courbe, aux normales lissées : rangées de même longueur, du bas vers le haut, chacune de
    /// gauche à droite vue de l'extérieur ; matière projetée à plat.
    pub fn nappe(&mut self, g: &[Vec<P3>], fi: Fini) {
        let e = fi.mat.echelle();
        let normale = |j: usize, k: usize| {
            let l = &g[j];
            let du = sub(l[(k + 1).min(l.len() - 1)], l[k.saturating_sub(1)]);
            let dv = sub(g[(j + 1).min(g.len() - 1)][k], g[j.saturating_sub(1)][k]);
            let n = croix(du, dv);
            if norme(n) > 1e-6 { unite(n) } else { [0.0, 0.0, 1.0] }
        };
        for j in 0..g.len().saturating_sub(1) {
            for k in 0..g[j].len().min(g[j + 1].len()).saturating_sub(1) {
                let q = [(j, k), (j, k + 1), (j + 1, k + 1), (j + 1, k)];
                for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                    let p = t.map(|(j, k)| g[j][k]);
                    let n = t.map(|(j, k)| normale(j, k));
                    self.emettre(&p, Some(&p.map(|p| [p[0] / e, p[1] / e])), Some(&n), fi);
                }
            }
        }
    }

    fn emettre(&mut self, pts: &[P3], uv: Option<&[P2]>, normales: Option<&[P3]>, fi: Fini) {
        // Sommets confondus retirés.
        let mut q: Vec<usize> = Vec::with_capacity(pts.len());
        for k in 0..pts.len() {
            if q.last().is_none_or(|&j| dist3(pts[j], pts[k]) > 1e-5) {
                q.push(k);
            }
        }
        if q.len() > 1 && dist3(pts[q[0]], pts[q[q.len() - 1]]) < 1e-5 {
            q.pop();
        }
        if q.len() < 3 {
            return;
        }
        let p: Vec<P3> = q.iter().map(|&k| pts[k]).collect();
        let Some(n) = normale(&p) else { return };
        let e = fi.mat.echelle();
        // Une vitre n'a pas de salissure : elle dit à la place si sa pièce s'allume la nuit (G-04).
        let sale = match fi.mat {
            Mat::Vitre if fi.c == VITRE && allumee(self.repere.point(p[0])) => 15.0,
            Mat::Vitre => 0.0,
            m => (self.sale.unwrap_or(m.sale()).clamp(0.0, 1.0) * 15.0).round(),
        };
        let couche = f32::from(fi.mat as u8) + 64.0 * sale;
        let (t, b) = base(n);
        let (r, egout) = (self.repere, self.egout);
        let m = if fi.mat.ajouree() { &mut self.ajoure } else { &mut self.plein };
        let i0 = m.positions.len() as u32;
        for (&k, &l) in q.iter().zip(&p) {
            m.positions.push(r.point(l));
            m.normales.push(r.sens(normales.map_or(n, |v| v[k])));
            m.couleurs.push([fi.c[0], fi.c[1], fi.c[2], r.o[2] + l[2]]);
            let c = uv.map_or_else(|| [dot(l, t) / e, dot(l, b) / e], |v| v[k]);
            m.uv.push([c[0], -c[1]]);
            m.uv_b.push([couche, (egout - l[2]).min(50.0)]);
        }
        if convexe(&p, n) {
            for k in 1..p.len() as u32 - 1 {
                m.indices.extend_from_slice(&[i0, i0 + k, i0 + k + 1]);
            }
        } else {
            // Contour rentrant : triangulé dans son plan.
            let plan: Vec<f64> = p.iter().flat_map(|l| [f64::from(dot(*l, t)), f64::from(dot(*l, b))]).collect();
            for c in earcutr::earcut(&plan, &[], 2).unwrap_or_default().as_chunks::<3>().0 {
                let [i, j, k] = *c;
                let direct = (plan[2 * j] - plan[2 * i]) * (plan[2 * k + 1] - plan[2 * i + 1])
                    > (plan[2 * j + 1] - plan[2 * i + 1]) * (plan[2 * k] - plan[2 * i]);
                let (j, k) = if direct { (j, k) } else { (k, j) };
                m.indices.extend_from_slice(&[i0 + i as u32, i0 + j as u32, i0 + k as u32]);
            }
        }
    }

    /// Pavé ; `sans` : faces omises parmi `x X y Y z Z` (minuscule : du côté le plus petit).
    pub fn boite(&mut self, x: P2, y: P2, z: P2, fi: Fini, sans: &str) {
        let ([x0, x1], [y0, y1], [z0, z1]) = (x, y, z);
        let faces: [(char, [P3; 4]); 6] = [
            ('y', [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]]),
            ('Y', [[x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1]]),
            ('x', [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]]),
            ('X', [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]]),
            ('Z', [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]]),
            ('z', [[x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0]]),
        ];
        for (f, q) in faces {
            if !sans.contains(f) {
                self.poly(&q, fi);
            }
        }
    }

    /// Pièce droite de `a` à `b`, section `l` × `h`, dans un sens quelconque, `haut` vers le haut
    /// de la section.
    pub fn poutre(&mut self, a: P3, b: P3, [l, h]: P2, fi: Fini, haut: P3) {
        let d = sub(b, a);
        let long = norme(d);
        if long < 1e-4 {
            return;
        }
        let d = mul(d, 1.0 / long);
        let mut s = croix(d, haut);
        if norme(s) < 1e-3 {
            s = croix(d, [1.0, 0.0, 0.0]);
        }
        if norme(s) < 1e-3 {
            s = croix(d, [0.0, 1.0, 0.0]);
        }
        let s = mul(s, 1.0 / norme(s));
        let u = croix(s, d);
        let coins = [[-l / 2.0, -h / 2.0], [l / 2.0, -h / 2.0], [l / 2.0, h / 2.0], [-l / 2.0, h / 2.0]];
        let bout = |o: P3| coins.map(|[x, y]| add(o, add(mul(s, x), mul(u, y))));
        let (pa, pb) = (bout(a), bout(b));
        let e = fi.mat.echelle();
        for i in 0..4 {
            let j = (i + 1) % 4;
            let w = if i % 2 == 0 { l } else { h };
            let uv = [[0.0, 0.0], [w / e, 0.0], [w / e, long / e], [0.0, long / e]];
            self.poly_uv(&[pb[i], pb[j], pa[j], pa[i]], &uv, fi);
        }
        self.poly(&pa, fi);
        self.poly_r(&pb, fi, true);
    }

    /// Tube de `a` à `b`, de rayon `r[0]` à `r[1]`, à `n` pans lissés.
    pub fn tube(&mut self, a: P3, b: P3, r: P2, fi: Fini, n: usize) {
        self.fut(a, b, r, fi, n, false);
    }

    /// [`Trousse::tube`], bouts fermés si `bouts`.
    pub fn fut(&mut self, a: P3, b: P3, r: P2, fi: Fini, n: usize, bouts: bool) {
        let d = sub(b, a);
        let long = norme(d);
        if long < 1e-4 {
            return;
        }
        let d = mul(d, 1.0 / long);
        let s = croix(d, if d[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] });
        let s = mul(s, 1.0 / norme(s));
        let u = croix(d, s);
        let e = fi.mat.echelle();
        let rayon = |k: usize| {
            let (y, x) = (k as f32 * TAU / n as f32).sin_cos();
            add(mul(s, x), mul(u, y))
        };
        // Pente du cône, pour la normale.
        let pente = (r[0] - r[1]) / long;
        let w = TAU * r[0].max(r[1]) / n as f32 / e;
        for k in 0..n {
            let (q0, q1) = (rayon(k), rayon(k + 1));
            let nor = |q: P3| unite(add(q, mul(d, pente)));
            let pts = [add(a, mul(q0, r[0])), add(a, mul(q1, r[0])), add(b, mul(q1, r[1])), add(b, mul(q0, r[1]))];
            let (u0, u1) = (k as f32 * w, (k + 1) as f32 * w);
            let uv = [[u0, 0.0], [u1, 0.0], [u1, long / e], [u0, long / e]];
            self.emettre(&pts, Some(&uv), Some(&[nor(q0), nor(q1), nor(q1), nor(q0)]), fi);
        }
        if bouts {
            let cercle = |o: P3, r: f32| (0..n).map(|k| add(o, mul(rayon(k), r))).collect::<Vec<P3>>();
            self.poly_r(&cercle(a, r[0]), fi, true);
            self.poly(&cercle(b, r[1]), fi);
        }
    }

    /// Fût ou cône vertical autour de `c`, de rayon `r[0]` en `z[0]` à `r[1]` en `z[1]` ; dessus
    /// fermé si `haut`.
    pub fn cyl(&mut self, c: P2, r: P2, z: P2, fi: Fini, n: usize, haut: bool) {
        self.cyl_tourne(c, r, z, fi, (n, 0.0), haut);
    }

    /// [`Trousse::cyl`] à `n` pans, le premier sommet à l'angle `dep`.
    pub fn cyl_tourne(&mut self, c: P2, r: P2, z: P2, fi: Fini, (n, dep): (usize, f32), haut: bool) {
        let e = fi.mat.echelle();
        let rm = r[0].max(r[1]);
        // Un nombre entier de répétitions autour d'un gros fût : pas de couture.
        let tour = if rm > 0.5 { (TAU * rm / e).round().max(1.0) } else { TAU * rm / e };
        let long = (z[1] - z[0]).hypot(r[1] - r[0]);
        let sens = |i: usize| {
            let (y, x) = (dep + i as f32 * TAU / n as f32).sin_cos();
            [x, y]
        };
        let point = |i: usize, r: f32, z: f32| {
            let d = sens(i);
            [c[0] + r * d[0], c[1] + r * d[1], z]
        };
        // Sous huit pans, des arêtes franches (pilier) ; au-delà, un fût rond. Un profil qui
        // redescend tourne ses faces vers l'axe (trou d'une meule), la normale suit.
        let dz = z[1] - z[0];
        let nor = |i: usize| {
            let d = sens(i);
            unite([d[0] * dz, d[1] * dz, r[0] - r[1]])
        };
        for i in 0..n {
            let (u0, u1) = (i as f32 / n as f32 * tour, (i + 1) as f32 / n as f32 * tour);
            let (v0, v1) = (z[0] / e, (z[0] + long) / e);
            let pts = [point(i, r[0], z[0]), point(i + 1, r[0], z[0]), point(i + 1, r[1], z[1]), point(i, r[1], z[1])];
            let lisses = [nor(i), nor(i + 1), nor(i + 1), nor(i)];
            let uv = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
            self.emettre(&pts, Some(&uv), (n > 8).then_some(&lisses[..]), fi);
        }
        if haut && r[1] > 1e-4 {
            let q: Vec<P3> = (0..n).map(|i| point(i, r[1], z[1])).collect();
            self.poly(&q, fi);
        }
    }

    /// Solide de révolution autour de `c` : profil (rayon, z) de bas en haut.
    pub fn tour(&mut self, profil: &[P2], c: P2, fi: Fini, n: usize) {
        for w in profil.windows(2) {
            let ([r0, z0], [r1, z1]) = (w[0], w[1]);
            if (z1 - z0).abs() >= 1e-4 {
                self.cyl(c, [r0, r1], [z0, z1], fi, n, false);
                continue;
            }
            let point = |i: usize, r: f32| {
                let (y, x) = (i as f32 * TAU / n as f32).sin_cos();
                [c[0] + r * x, c[1] + r * y, z0]
            };
            for i in 0..n {
                self.poly_r(&[point(i, r0), point(i + 1, r0), point(i + 1, r1), point(i, r1)], fi, r1 > r0);
            }
        }
    }

    /// Solide de révolution au galbe lisse, autour de `c` : profil (rayon, z) de bas en haut. [`Trousse::tour`] garde
    /// ses arêtes, celui-ci les arrondit : dômes, sphères, châteaux d'eau.
    pub fn galbe(&mut self, profil: &[P2], c: P2, fi: Fini, n: usize) {
        let e = fi.mat.echelle();
        let tours = (TAU * profil.iter().map(|p| p[0]).fold(0.0, f32::max) / e).round().max(1.0);
        let dir = |i: usize| (i as f32 * TAU / n as f32).sin_cos();
        // Normale du profil en un point, entre ses voisins : (vers l'extérieur, vers le haut).
        let penche = |k: usize| {
            let (a, b) = (profil[k.saturating_sub(1)], profil[(k + 1).min(profil.len() - 1)]);
            [b[1] - a[1], a[0] - b[0]]
        };
        let mut v = 0.0;
        for (k, w) in profil.windows(2).enumerate() {
            let (na, nb, v1) = (penche(k), penche(k + 1), v + dist(w[0], w[1]) / e);
            let point = |i: usize, [r, z]: P2| {
                let (s, x) = dir(i);
                [c[0] + r * x, c[1] + r * s, z]
            };
            let nor = |i: usize, [r, z]: P2| {
                let (s, x) = dir(i);
                unite([r * x, r * s, z])
            };
            for i in 0..n {
                let (u0, u1) = (i as f32 / n as f32 * tours, (i + 1) as f32 / n as f32 * tours);
                let pts = [point(i, w[0]), point(i + 1, w[0]), point(i + 1, w[1]), point(i, w[1])];
                let normales = [nor(i, na), nor(i + 1, na), nor(i + 1, nb), nor(i, nb)];
                self.emettre(&pts, Some(&[[u0, v], [u1, v], [u1, v1], [u0, v1]]), Some(&normales), fi);
            }
            v = v1;
        }
    }

    /// Emprise (sens direct) extrudée de `z[0]` à `z[1]`, couverte de `haut` s'il est donné.
    pub fn prisme(&mut self, p: &[P2], z: P2, fi: Fini, haut: Option<Fini>) {
        for (a, b) in aretes(p) {
            self.poly(&[[a[0], a[1], z[0]], [b[0], b[1], z[0]], [b[0], b[1], z[1]], [a[0], a[1], z[1]]], fi);
        }
        if let Some(h) = haut {
            self.plat(p, z[1], h);
        }
    }

    /// Profil (saillie, z) de bas en haut, traîné le long de l'emprise `p` (sens direct), onglets
    /// faits ; `ferme` : tout le tour, sinon une ligne ouverte aux bouts fermés.
    pub fn moulure(&mut self, p: &[P2], profil: &[P2], fi: Fini, ferme: bool) {
        let rangs: Vec<Vec<P3>> =
            profil.iter().map(|&[d, z]| decaler(p, d, ferme).into_iter().map(|q| [q[0], q[1], z]).collect()).collect();
        let n = if ferme { p.len() } else { p.len().saturating_sub(1) };
        for w in rangs.windows(2) {
            for i in 0..n {
                let j = (i + 1) % p.len();
                self.poly(&[w[0][i], w[0][j], w[1][j], w[1][i]], fi);
            }
        }
        let (Some(bas), Some(haut)) = (profil.first(), profil.last()) else {
            return;
        };
        if ferme || p.is_empty() {
            return;
        }
        for (i, r) in [(0, true), (p.len() - 1, false)] {
            let mut q: Vec<P3> = rangs.iter().map(|r| r[i]).collect();
            q.push([p[i][0], p[i][1], haut[1]]);
            q.push([p[i][0], p[i][1], bas[1]]);
            self.poly_r(&q, fi, r);
        }
    }

    /// Inscription centrée en `x`, lettres de hauteur `h` posées à l'altitude `z`, dans le plan `y`.
    pub fn enseigne(&mut self, x: f32, y: f32, [z, h]: P2, t: Texte, hex: u32) {
        let w = h * t.allonge / 2.0;
        let q = [[x - w, y, z], [x + w, y, z], [x + w, y, z + h], [x - w, y, z + h]];
        // Lignes de 64 pixels sur une planche de 512, 4 pixels de marge.
        let (haut, bas) = ((f32::from(t.rang) * 64.0 + 4.0) / 512.0, (f32::from(t.rang) * 64.0 + 60.0) / 512.0);
        let (g, d) = (4.0 / 512.0, 508.0 / 512.0);
        self.poly_uv(
            &q,
            &[[g, -bas], [d, -bas], [d, -haut], [g, -haut]],
            Fini { mat: t.mat, c: super::matiere::rvb(hex) },
        );
    }
}

// --- Vecteurs.

pub(super) fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(super) fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn mul(a: P3, k: f32) -> P3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub(super) fn dot(a: P3, b: P3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn croix(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(super) fn norme(a: P3) -> f32 {
    dot(a, a).sqrt()
}

pub(super) fn unite(a: P3) -> P3 {
    mul(a, 1.0 / norme(a).max(1e-9))
}

fn dist3(a: P3, b: P3) -> f32 {
    norme(sub(a, b))
}

/// Distance dans le plan.
pub fn dist(a: P2, b: P2) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// Normale d'un polygone (Newell), `None` s'il est dégénéré.
fn normale(q: &[P3]) -> Option<P3> {
    let mut n = [0.0f32; 3];
    for i in 0..q.len() {
        // Relatif au premier sommet : un petit polygone loin de l'origine garde sa précision.
        let (a, b) = (sub(q[i], q[0]), sub(q[(i + 1) % q.len()], q[0]));
        n = add(n, croix(a, b));
    }
    let l = norme(n);
    (l > 1e-9).then(|| mul(n, 1.0 / l))
}

/// Repère de matière d'un plan de normale `n` : u à l'horizontale, v vers le haut de la pente.
fn base(n: P3) -> (P3, P3) {
    if n[2].abs() > 0.999 {
        return ([1.0, 0.0, 0.0], [0.0, n[2].signum(), 0.0]);
    }
    let l = n[0].hypot(n[1]);
    let t = [-n[1] / l, n[0] / l, 0.0];
    (t, croix(n, t))
}

fn convexe(q: &[P3], n: P3) -> bool {
    let k = q.len();
    k == 3
        || (0..k).all(|i| {
            let (a, b, c) = (q[i], q[(i + 1) % k], q[(i + 2) % k]);
            dot(croix(sub(b, a), sub(c, b)), n) > -1e-5
        })
}

/// Côtés d'une emprise : couples de sommets consécutifs, le dernier refermant le contour.
pub fn aretes(p: &[P2]) -> impl Iterator<Item = (P2, P2)> + '_ {
    (0..p.len()).map(move |i| (p[i], p[(i + 1) % p.len()]))
}

/// Emprise (sens direct) agrandie de `d`, coins à onglet ; `ferme` à faux : une ligne ouverte.
pub fn decaler(p: &[P2], d: f32, ferme: bool) -> Vec<P2> {
    decaler_par(p, &vec![d; p.len()], ferme)
}

/// [`decaler`], d'un décalage propre à chaque côté.
pub fn decaler_par(p: &[P2], d: &[f32], ferme: bool) -> Vec<P2> {
    let n = p.len();
    let cote = |i: usize| -> Option<(P2, f32)> {
        let (a, b) = (p[i], p[(i + 1) % n]);
        let l = dist(a, b);
        (l > 1e-6 && (ferme || i + 1 < n)).then(|| ([(b[1] - a[1]) / l, -(b[0] - a[0]) / l], d[i]))
    };
    (0..n)
        .map(|i| {
            let avant = if ferme || i > 0 { cote((i + n - 1) % n) } else { None };
            let (Some((u, du)), Some((v, dv))) = (avant.or(cote(i)), cote(i).or(avant)) else {
                return p[i];
            };
            let det = u[0] * v[1] - u[1] * v[0];
            let cos = u[0] * v[0] + u[1] * v[1];
            if det.abs() < 0.05 || cos < -0.75 {
                // Presque alignés, ou pointe très aiguë : on pousse sans chercher l'onglet.
                let m = du.max(dv);
                let k = 1.0 / (1.0 + cos).max(0.5);
                return [p[i][0] + (u[0] + v[0]) * m * k, p[i][1] + (u[1] + v[1]) * m * k];
            }
            [p[i][0] + (du * v[1] - dv * u[1]) / det, p[i][1] + (dv * u[0] - du * v[0]) / det]
        })
        .collect()
}

/// Aire signée d'une emprise (positive : sens direct).
pub fn aire(p: &[P2]) -> f32 {
    aretes(p).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f32>() / 2.0
}

/// Le point `q` est dans l'emprise.
pub fn dedans(q: P2, p: &[P2]) -> bool {
    let mut r = false;
    for (a, b) in aretes(p) {
        if (a[1] > q[1]) != (b[1] > q[1]) && q[0] < (b[0] - a[0]) * (q[1] - a[1]) / (b[1] - a[1]) + a[0] {
            r = !r;
        }
    }
    r
}

/// Points d'un cercle ou d'un arc, de `a0` à `a1` radians, en `n` parts (n + 1 points).
pub fn arc(c: P2, r: P2, a0: f32, a1: f32, n: usize) -> Vec<P2> {
    (0..=n)
        .map(|i| {
            let (y, x) = (a0 + (a1 - a0) * i as f32 / n as f32).sin_cos();
            [c[0] + r[0] * x, c[1] + r[1] * y]
        })
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use std::f32::consts::PI;

    use super::super::matiere::{Mat, fini};
    use super::*;

    /// Aire des triangles d'un maillage, et vérification de leur sens.
    pub fn surface(m: &Maillage) -> f32 {
        m.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|k| m.positions[k as usize]);
                let n = croix(sub(b, a), sub(c, a));
                assert!(dot(n, m.normales[t[0] as usize]) > -1e-4, "triangle à l'envers");
                norme(n) / 2.0
            })
            .sum()
    }

    #[test]
    fn pave_et_reperes() {
        let mut m = Trousse::new(1);
        m.en([10.0, 0.0, 1.0], PI / 2.0, |m| {
            m.boite([0.0, 2.0], [0.0, 1.0], [0.0, 3.0], fini(Mat::Taille, 0xffffff), "")
        });
        assert!((surface(&m.plein) - 22.0).abs() < 1e-3);
        // Tourné d'un quart de tour : x local vers y, y local vers -x.
        let x: Vec<f32> = m.plein.positions.iter().map(|p| p[0]).collect();
        assert!(x.iter().all(|x| (9.0 - 1e-3..=10.0 + 1e-3).contains(x)));
        assert!(m.plein.couleurs.iter().all(|c| (1.0..=4.0).contains(&c[3])));
        // Chaque face regarde dehors.
        let c = [9.5, 1.0, 2.5];
        for (p, n) in m.plein.positions.iter().zip(&m.plein.normales) {
            assert!(dot(sub(*p, c), *n) > 0.0);
        }
    }

    #[test]
    fn nappe_lissee() {
        // Un talus qui tourne autour d'un coin : tout regarde vers le haut et dehors.
        let mut m = Trousse::new(1);
        let rang = |r: f32, z: f32| -> Vec<P3> {
            (0..7)
                .map(|k| {
                    let (s, c) = (k as f32 * 0.25).sin_cos();
                    [r * c, r * s, z]
                })
                .collect()
        };
        m.nappe(&[rang(3.0, 0.0), rang(1.5, 0.8), rang(0.0, 2.0)], fini(Mat::Gravier, 0xffffff));
        assert_eq!(m.plein.indices.len(), 3 * (12 + 6));
        for (p, n) in m.plein.positions.iter().zip(&m.plein.normales) {
            assert!((norme(*n) - 1.0).abs() < 1e-4 && n[2] > 0.0);
            assert!(p[0] * n[0] + p[1] * n[1] > -1e-4);
        }
        for t in m.plein.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|k| m.plein.positions[k as usize]);
            assert!(croix(sub(b, a), sub(c, a))[2] > 0.0);
        }
    }

    #[test]
    fn contour_rentrant() {
        let l = [[0.0, 0.0], [4.0, 0.0], [4.0, 1.0], [1.0, 1.0], [1.0, 3.0], [0.0, 3.0]];
        let mut m = Trousse::new(1);
        m.plat(&l, 2.0, fini(Mat::Gravier, 0x808080));
        assert!((surface(&m.plein) - 6.0).abs() < 1e-3);
        assert!((aire(&l) - 6.0).abs() < 1e-6);
        // Vu d'en dessous, il tourne dans l'autre sens.
        let mut m = Trousse::new(1);
        m.poly_r(&l.map(|p| [p[0], p[1], 2.0]), fini(Mat::Gravier, 0x808080), true);
        assert_eq!(m.plein.normales[0], [0.0, 0.0, -1.0]);
        for t in m.plein.indices.as_chunks::<3>().0 {
            let q = t.map(|i| m.plein.positions[i as usize]);
            assert!(croix(sub(q[1], q[0]), sub(q[2], q[0]))[2] < 0.0);
        }
        assert!(dedans([0.5, 2.0], &l) && !dedans([2.0, 2.0], &l));
    }

    #[test]
    fn decalages() {
        let c = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]];
        assert!((aire(&decaler(&c, 0.5, true)) - 15.0).abs() < 1e-4);
        // Un côté mitoyen reste en place.
        let q = decaler_par(&c, &[0.5, 0.0, 0.5, 0.5], true);
        assert!((q[1][0] - 4.0).abs() < 1e-5 && (q[1][1] + 0.5).abs() < 1e-5);
        assert!((q[0][0] + 0.5).abs() < 1e-5);
        // Une ligne ouverte se décale d'équerre à ses bouts.
        let l = decaler(&[[0.0, 0.0], [3.0, 0.0]], 0.2, false);
        assert!((l[0][0]).abs() < 1e-5 && (l[0][1] + 0.2).abs() < 1e-5 && (l[1][0] - 3.0).abs() < 1e-5);
    }

    #[test]
    fn futs_fermes() {
        let mut m = Trousse::new(1);
        m.fut([0.0, 0.0, 0.0], [0.0, 0.0, 2.0], [0.5, 0.5], fini(Mat::Uni, 0xffffff), 16, true);
        let attendu = 2.0 * PI * 0.5 * 2.0 + 2.0 * PI * 0.25;
        assert!((surface(&m.plein) - attendu).abs() < 0.15);
        for n in &m.plein.normales {
            assert!((norme(*n) - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn galbe_lisse() {
        // Une boule de 2 m : son aire, des normales qui s'écartent toutes du centre.
        let mut m = Trousse::new(1);
        let profil: Vec<P2> = (0..=16)
            .map(|k| {
                let (s, c) = (PI * k as f32 / 16.0).sin_cos();
                [2.0 * s, 5.0 - 2.0 * c]
            })
            .collect();
        m.galbe(&profil, [1.0, 1.0], fini(Mat::Uni, 0xffffff), 32);
        assert!((surface(&m.plein) / (16.0 * PI) - 1.0).abs() < 0.03);
        for (p, n) in m.plein.positions.iter().zip(&m.plein.normales) {
            let rayon = mul(sub(*p, [1.0, 1.0, 5.0]), 0.5);
            assert!((norme(*n) - 1.0).abs() < 1e-3 && dot(rayon, *n) > 0.95, "{p:?} {n:?}");
        }
    }

    #[test]
    fn matieres_rangees_dans_leur_maillage() {
        let mut m = Trousse::new(1);
        m.voile([0.0, 0.0], [1.0, 0.0], [0.0, 1.0], 2.0, fini(Mat::Barreaux, 0xffffff));
        assert!(m.plein.indices.is_empty() && m.ajoure.indices.len() == 6);
        assert_eq!(m.ajoure.uv_b[0][0].round() as u32 & 63, u32::from(Mat::Barreaux as u8));
        m.enseigne(0.0, 0.0, [2.0, 0.5], super::super::matiere::textes::MAIRIE, 0xffffff);
        assert!(m.ajoure.uv[4..].iter().all(|c| (0.0..=0.125).contains(&c[1])), "première ligne, en haut de l'image");
    }

    #[test]
    fn tirages_reproductibles() {
        let (mut a, mut b) = (Alea::new(7), Alea::new(7));
        for _ in 0..100 {
            let x = a.tirer();
            assert_eq!(x, b.tirer());
            assert!((0.0..1.0).contains(&x));
        }
        assert!((0..200).all(|_| a.entier(3) < 3));
        assert_eq!(a.entier(0), 0);
    }
}
