//! Couverture des bâtiments vus de près (B-02) : pans épais et leurs rives, faîtières, gouttières
//! et descentes, souches de cheminée, lucarnes, fenêtres de toit, génoises, toits-terrasses.

use std::f32::consts::PI;

use super::corps::Corps;
use super::matiere::{Fini, Mat, fini};
use super::ouvertures::{Ouv, Pan, pan, vitre};
use super::toits::{Aile, Bord, Toiture};
use super::trousse::{P2, P3, Trousse, add, arc, aretes, croix, decaler, dist, mul, norme, sub, unite};

/// Tuiles faîtières et d'arêtier : matière, rayon, longueur d'une tuile (0 : d'un seul tenant).
#[derive(Debug, Clone, Copy)]
pub struct Faitage {
    /// Matière.
    pub fi: Fini,
    /// Rayon.
    pub r: f32,
    /// Longueur d'une tuile.
    pub pas: f32,
}

impl Faitage {
    /// Faîtage lisse (zinc, ardoise, tôle).
    pub fn lisse(fi: Fini) -> Faitage {
        Faitage { fi, r: 0.10, pas: 0.0 }
    }

    /// Le même, d'un autre rayon.
    pub fn rayon(self, r: f32) -> Faitage {
        Faitage { r, ..self }
    }
}

/// Parti d'une couverture.
#[derive(Debug, Clone, Copy)]
pub struct Couverture {
    /// Dessus.
    pub fi: Fini,
    /// Brisis d'une mansarde, sinon le dessus.
    pub raide: Option<Fini>,
    /// Épaisseur.
    pub ep: f32,
    /// Faîtières.
    pub faitage: Option<Faitage>,
    /// Chants.
    pub rive: Fini,
    /// Sous-face des débords.
    pub sous: Fini,
    /// Gouttières et descentes.
    pub gouttiere: Option<Fini>,
}

impl Couverture {
    /// Couverture épaisse de 10 cm, sous-face de planches, sans faîtage ni gouttière.
    pub fn new(fi: Fini) -> Couverture {
        Couverture {
            fi,
            raide: None,
            ep: 0.1,
            faitage: None,
            rive: fi.fonce(0.8),
            sous: fini(Mat::Planches, 0x6a5a48),
            gouttiere: None,
        }
    }

    /// Épaisseur.
    pub fn ep(self, ep: f32) -> Couverture {
        Couverture { ep, ..self }
    }

    /// Faîtières.
    pub fn faitage(self, f: Faitage) -> Couverture {
        Couverture { faitage: Some(f), ..self }
    }

    /// Chants.
    pub fn rive(self, rive: Fini) -> Couverture {
        Couverture { rive, ..self }
    }

    /// Sous-face.
    pub fn sous(self, sous: Fini) -> Couverture {
        Couverture { sous, ..self }
    }

    /// Gouttières.
    pub fn gouttiere(self, hex: u32) -> Couverture {
        Couverture { gouttiere: Some(fini(Mat::Zinc, hex)), ..self }
    }
}

/// Pose le toit d'un bâtiment : faces, rives, faîtières, gouttières, murs de refend au-dessus des
/// ailes basses.
pub fn couvrir(m: &mut Trousse, b: &Corps<'_>, t: &Toiture, c: &Couverture, refend: Fini) {
    for f in t.faces() {
        let aile = &t.ailes[f.aile];
        let plan = aile.plans[f.plan];
        let haut = |p: P2| [p[0], p[1], plan.z(p) + 0.02];
        let q: Vec<P3> = f.s.iter().map(|s| haut(s.0)).collect();
        m.poly(&q, if plan.raide { c.raide.unwrap_or(c.fi) } else { c.fi });
        let bas: Vec<P3> = q.iter().map(|p| [p[0], p[1], p[2] - c.ep]).collect();
        if f.s.iter().any(|s| matches!(s.1, Bord::Dehors(_))) {
            m.poly_r(&bas, c.sous, true);
        }
        for (k, (p, r, bord)) in f.cotes().enumerate() {
            let j = (k + 1) % q.len();
            match bord {
                Bord::Dehors(_) => {
                    m.poly(&[bas[k], bas[j], q[j], q[k]], c.rive);
                    if let Some(g) = c.gouttiere {
                        gouttiere(m, b, [p, r], q[k][2], (plan.g, aile), g);
                    }
                }
                Bord::Arete(autre) if autre > f.plan => {
                    let d = [aile.plans[autre].g[0] - plan.g[0], aile.plans[autre].g[1] - plan.g[1]];
                    if let Some(f) = c.faitage.filter(|_| d[0].hypot(d[1]) > 0.12) {
                        let leve = |p: P3| [p[0], p[1], p[2] + 0.02];
                        faitiere(m, leve(q[k]), leve(q[j]), &f);
                    }
                }
                _ => {}
            }
        }
    }
    refends(m, t, refend);
}

/// Murs intérieurs qui dépassent des ailes plus basses : bouts d'une aile contre une autre.
fn refends(m: &mut Trousse, t: &Toiture, fi: Fini) {
    if t.ailes.len() < 2 {
        return;
    }
    for (i, aile) in t.ailes.iter().enumerate() {
        for (a, b) in aretes(&aile.murs) {
            let l = dist(a, b);
            let n = ((l / 0.25) as usize).clamp(4, 60);
            let (dx, dy) = ((b[0] - a[0]) / l.max(1e-3), (b[1] - a[1]) / l.max(1e-3));
            // Juste dedans : cette aile ; juste dehors : les autres.
            let point = |k: usize, d: f32| {
                let s = l * k as f32 / n as f32;
                [a[0] + dx * s + dy * d, a[1] + dy * s - dx * d]
            };
            let bas = |k: usize| {
                let q = point(k, 0.03);
                let autres = t.ailes.iter().enumerate().filter(|(j, o)| *j != i && o.couvre(q, 0.0));
                autres.map(|(_, o)| o.z(q)).fold(f32::MIN, f32::max)
            };
            for k in 0..n {
                let (p, q) = (point(k, 0.0), point(k + 1, 0.0));
                let (za, zb) = (bas(k), bas(k + 1));
                let (ha, hb) = (aile.z(point(k, -0.02)), aile.z(point(k + 1, -0.02)));
                if za.min(zb) == f32::MIN || (ha - za).max(hb - zb) < 0.03 {
                    continue;
                }
                let (za, zb) = (za.min(ha), zb.min(hb));
                m.poly(&[[p[0], p[1], za], [q[0], q[1], zb], [q[0], q[1], hb], [p[0], p[1], ha]], fi);
            }
        }
    }
}

/// Gouttière demi-ronde le long d'un égout de niveau, et sa descente au bout.
fn gouttiere(m: &mut Trousse, b: &Corps<'_>, [p, q]: [P2; 2], z: f32, (g, aile): (P2, &Aile), fi: Fini) {
    let l = dist(p, q);
    let dehors = [(q[1] - p[1]) / l.max(1e-3), -(q[0] - p[0]) / l.max(1e-3)];
    let pente = g[0] * dehors[0] + g[1] * dehors[1];
    let niveau = (g[0] * (q[0] - p[0]) + g[1] * (q[1] - p[1])).abs();
    if l < 0.8 || pente > -0.04 || niveau > 0.05 {
        return;
    }
    let z = z - 0.03;
    // Débord : distance du mur à l'égout.
    let deb = ((aile.z0 + 0.02 - z - 0.03) / -pente).clamp(0.0, 1.6);
    m.sale = Some(0.3);
    m.sur(p, q, |m, l| {
        let profil = [[0.0, z], [-0.015, z - 0.09], [-0.075, z - 0.13], [-0.135, z - 0.09], [-0.15, z]];
        for w in profil.windows(2) {
            let ([ya, za], [yb, zb]) = (w[0], w[1]);
            let f = [[0.0, ya, za], [l, ya, za], [l, yb, zb], [0.0, yb, zb]];
            m.deux_faces(&f, fi, fi.fonce(0.35));
        }
    });
    m.sale = None;
    if l < 3.0 {
        return;
    }
    let pied = b.sol(p).min(0.0);
    m.sur(p, q, |m, _| {
        let tuyau = fi.en(Mat::Uni);
        let (x, mur) = (0.32, deb - 0.07);
        m.tube([x, -0.07, z - 0.12], [x, mur, z - 0.22 - deb * 0.8], [0.045; 2], tuyau, 6);
        m.tube([x, mur, z - 0.22 - deb * 0.8], [x, mur, pied + 0.05], [0.045; 2], tuyau, 6);
    });
}

/// Tuiles faîtières ou d'arêtier : demi-rond le long de l'arête.
pub fn faitiere(m: &mut Trousse, a: P3, b: P3, f: &Faitage) {
    let d = sub(b, a);
    let l = norme(d);
    if l < 0.05 {
        return;
    }
    let d = mul(d, 1.0 / l);
    let s = unite(croix(d, [0.0, 0.0, 1.0]));
    let u = croix(s, d);
    let profil = [[-1.0, -0.55], [-0.72, 0.28], [0.0, 0.62], [0.72, 0.28], [1.0, -0.55]];
    let n = if f.pas > 0.0 { ((l / f.pas) as usize).max(1) } else { 1 };
    let point = |o: P3, [x, y]: P2, g: f32| add(o, add(mul(s, x * f.r * g), mul(u, y * f.r * g)));
    let e = f.fi.mat.echelle();
    for k in 0..n {
        let (o, q) = (add(a, mul(d, l * k as f32 / n as f32)), add(a, mul(d, l * (k + 1) as f32 / n as f32)));
        let g = if f.pas > 0.0 { 1.12 } else { 1.0 };
        for w in profil.windows(2) {
            let (u0, u1) = (w[0][0] * 0.1 + 0.3, w[1][0] * 0.1 + 0.3);
            let v = l / n as f32 / e;
            let pts = [point(q, w[0], g), point(q, w[1], g), point(o, w[1], 1.0), point(o, w[0], 1.0)];
            m.poly_uv(&pts, &[[u0, v], [u1, v], [u1, 0.0], [u0, 0.0]], f.fi);
        }
        if f.pas > 0.0 {
            m.poly(&profil.map(|p| point(q, p, 1.12)), f.fi.fonce(0.7));
        }
    }
    m.poly_r(&profil.map(|p| point(a, p, 1.0)), f.fi.fonce(0.8), true);
    m.poly(&profil.map(|p| point(b, p, 1.0)), f.fi.fonce(0.8));
}

/// Pan épais : dessus, dessous, chants.
pub fn dalle(m: &mut Trousse, q: &[P3], ep: f32, fi: Fini, sous: Fini, rive: Fini) {
    m.poly(q, fi);
    let b: Vec<P3> = q.iter().map(|p| [p[0], p[1], p[2] - ep]).collect();
    m.poly_r(&b, sous, true);
    for i in 0..q.len() {
        let j = (i + 1) % q.len();
        m.poly(&[b[i], b[j], q[j], q[i]], rive);
    }
}

/// Deux pans, faîtage selon y : porches, avancées, lucarnes.
#[derive(Debug, Clone, Copy)]
pub struct Batiere {
    /// Murs, en x.
    pub x: P2,
    /// Bouts du faîtage, en y.
    pub y: P2,
    /// Altitude des égouts au droit des murs.
    pub z: f32,
    /// Hauteur du faîtage au-dessus.
    pub dz: f32,
    /// Débord.
    pub deb: f32,
}

impl Batiere {
    /// Pose de la bâtière.
    pub fn pose(&self, m: &mut Trousse, c: &Couverture) {
        let ([x0, x1], [ya, yb]) = (self.x, self.y);
        let (xc, p) = ((x0 + x1) / 2.0, self.dz / ((x1 - x0) / 2.0));
        let (e, z) = (self.z - self.deb * p, self.z + self.dz);
        let (g, d) = (x0 - self.deb, x1 + self.deb);
        dalle(m, &[[g, yb, e], [g, ya, e], [xc, ya, z], [xc, yb, z]], c.ep, c.fi, c.sous, c.rive);
        dalle(m, &[[d, ya, e], [d, yb, e], [xc, yb, z], [xc, ya, z]], c.ep, c.fi, c.sous, c.rive);
        if let Some(f) = c.faitage {
            faitiere(m, [xc, ya - 0.02, z + 0.02], [xc, yb, z + 0.02], &f.rayon(f.r * 0.85));
        }
    }
}

/// Souche de cheminée : section, matière, couronnement, mitrons.
#[derive(Debug, Clone, Copy)]
pub struct Souche {
    /// Section, en x et en y.
    pub d: P2,
    /// Matière.
    pub fi: Fini,
    /// Couronnement.
    pub couronne: Fini,
    /// Mitrons.
    pub pots: usize,
}

impl Souche {
    /// Pose au point `c`, du bas `z[0]` (noyé dans le toit) au haut `z[1]`.
    pub fn pose(&self, m: &mut Trousse, c: P2, z: P2) {
        let ([lx, ly], [x, y], z1) = (self.d, c, z[1]);
        let carre = |e: f32| ([x - lx / 2.0 - e, x + lx / 2.0 + e], [y - ly / 2.0 - e, y + ly / 2.0 + e]);
        let (a, b) = carre(0.0);
        m.egout = z1;
        m.boite(a, b, z, self.fi, "zZ");
        m.egout = super::trousse::SANS_EGOUT;
        let (a, b) = carre(0.07);
        m.boite(a, b, [z1 - 0.32, z1 - 0.22], self.couronne, "");
        let (a, b) = carre(0.09);
        m.boite(a, b, [z1, z1 + 0.1], self.couronne, "");
        for k in 0..self.pots {
            let t = ((k as f32 + 0.5) / self.pots as f32 - 0.5) * lx.max(ly) * 0.92;
            let p = if lx > ly { [x + t, y] } else { [x, y + t] };
            let h = z1 + 0.52 + 0.1 * ((k * 7) % 3) as f32;
            m.cyl(p, [0.12, 0.095], [z1 + 0.1, h], fini(Mat::Uni, 0xa0583c), 10, false);
            m.cyl(p, [0.085; 2], [h - 0.02, h - 0.015], fini(Mat::Uni, 0x1a1a1a), 8, true);
        }
    }

    /// Pose sur le faîtage d'une aile, à `t` mètres du bout `bout` (0 ou 1), écartée de `v`
    /// mètres en travers, dépassant le faîtage de `h` ; la souche est noyée dans le toit.
    pub fn sur_faitage(&self, m: &mut Trousse, a: &Aile, (bout, t, v): (usize, f32, f32), h: f32) {
        let Some(f) = a.faite else { return };
        let (p, q) = (f[bout], f[1 - bout]);
        let l = dist(p, q);
        if l < 0.4 {
            return;
        }
        let d = [(q[0] - p[0]) / l, (q[1] - p[1]) / l];
        let t = t.min(l - 0.2);
        let c = [p[0] + d[0] * t - d[1] * v, p[1] + d[1] * t + d[0] * v];
        // Section donnée dans le repère du faîtage : x le long, y en travers.
        let s = if d[0].abs() > 0.7 { *self } else { Souche { d: [self.d[1], self.d[0]], ..*self } };
        s.pose(m, c, [a.z(c) - 0.6, a.zr + h]);
    }
}

/// Un égout du corps principal, repère d'un mur : x le long, y vers le faîtage, le toit montant
/// de `pente` depuis `z`.
#[derive(Debug, Clone, Copy)]
pub struct Egout {
    /// De.
    pub a: P2,
    /// Vers.
    pub b: P2,
    /// Longueur.
    pub l: f32,
    /// Altitude au droit du mur.
    pub z: f32,
    /// Pente du pan.
    pub pente: f32,
    /// Distance du mur au faîtage.
    pub w: f32,
}

/// Longs pans du corps principal : celui de la façade d'abord ; le brisis pour une mansarde.
pub fn egouts(t: &Toiture) -> Vec<Egout> {
    let Some(a) = t.ailes.first().filter(|a| a.murs.len() == 4 && a.plans.len() >= 2) else { return Vec::new() };
    let pas = if a.plans.iter().any(|p| p.raide) { 2 } else { 1 };
    let mut out: Vec<Egout> = [0usize, 2]
        .iter()
        .zip(a.plans.iter().step_by(pas))
        .map(|(&k, plan)| {
            let (p, q) = (a.murs[k], a.murs[k + 1]);
            let pente = plan.g[0].hypot(plan.g[1]);
            Egout { a: p, b: q, l: dist(p, q), z: a.z0, pente, w: dist(a.murs[1], a.murs[2]) / 2.0 }
        })
        .collect();
    // Façade en -y.
    out.sort_by(|p, q| (p.a[1] + p.b[1]).total_cmp(&(q.a[1] + q.b[1])));
    out
}

impl Egout {
    /// Le pan est à nu au point (x, y) : ni bout de croupe, ni autre aile par-dessus.
    pub fn libre(&self, t: &Toiture, [x, y]: P2) -> bool {
        let d = [(self.b[0] - self.a[0]) / self.l, (self.b[1] - self.a[1]) / self.l];
        let p = [self.a[0] + d[0] * x - d[1] * y, self.a[1] + d[1] * x + d[0] * y];
        (t.z(p) - self.z - self.pente * y).abs() < 0.06
    }
}

/// Couvrement d'une lucarne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    /// Fronton : deux pans.
    Fronton,
    /// Croupe sur le devant.
    Croupe,
    /// Dessus cintré.
    Cintree,
}

/// Lucarne : largeur, hauteur des joues, profondeur, hauteur du fronton.
pub struct Lucarne {
    /// Largeur.
    pub l: f32,
    /// Hauteur du devant.
    pub h: f32,
    /// Profondeur des joues.
    pub prof: f32,
    /// Hauteur du fronton.
    pub dz: f32,
    /// Débord du toit.
    pub deb: f32,
    /// Couvrement.
    pub genre: Genre,
    /// Devant.
    pub mur: Fini,
    /// Joues.
    pub joue: Fini,
    /// Couverture.
    pub toit: Couverture,
}

impl Lucarne {
    /// Pose : milieu en `x`, devant en `y`, pied en `z`, dans le repère d'un égout.
    pub fn pose(&self, m: &mut Trousse, [x, y, z]: P3, ouvs: &[Ouv]) {
        let (l, h, dz, prof) = (self.l, self.h, self.dz, self.prof);
        let t = Couverture { ep: 0.07, ..self.toit };
        m.en([x - l / 2.0, y, z], 0.0, |m| {
            let r = (l * l / 4.0 + dz * dz) / (2.0 * dz);
            let a = (l / 2.0 / r).min(1.0).asin();
            let haut = match self.genre {
                Genre::Fronton => vec![[0.0, h], [l / 2.0, h + dz], [l, h]],
                Genre::Cintree => arc([l / 2.0, h + dz - r], [r, r], PI / 2.0 + a, PI / 2.0 - a, 8),
                _ => vec![[0.0, h], [l, h]],
            };
            pan(m, &Pan::sous(haut, 0.0, self.mur), ouvs);
            for (x, r) in [(0.0, true), (l, false)] {
                m.poly_r(&[[x, 0.0, 0.0], [x, prof, 0.0], [x, prof, h], [x, 0.0, h]], self.joue, r);
            }
            let deb = self.deb;
            match self.genre {
                Genre::Fronton => {
                    Batiere { x: [0.0, l], y: [-deb * 1.2, prof + dz * 1.2], z: h, dz, deb }.pose(m, &t);
                }
                Genre::Croupe => {
                    let c = l / 2.0;
                    let (a, b) = ([-deb, -deb * 1.4, h - 0.03], [l + deb, -deb * 1.4, h - 0.03]);
                    let (r, s) = ([c, c * 0.8, h + dz], [c, prof + 1.4, h + dz]);
                    let (d, g) = ([l + deb, prof + 1.4, h - 0.03], [-deb, prof + 1.4, h - 0.03]);
                    for q in [&[a, b, r][..], &[b, d, s, r], &[g, a, r, s]] {
                        dalle(m, q, t.ep, t.fi, t.sous, t.rive);
                    }
                    if let Some(f) = t.faitage {
                        for p in [a, b, s] {
                            faitiere(m, p, r, &f.rayon(0.09));
                        }
                    }
                }
                Genre::Cintree => {
                    let c = [l / 2.0, h + dz - r];
                    let (bas, haut) = (r + 0.05, r + 0.11);
                    let arcs = |r: f32| arc(c, [r, r], PI / 2.0 + a * 1.06, PI / 2.0 - a * 1.06, 8);
                    let (bas, haut) = (arcs(bas), arcs(haut));
                    let y1 = prof + 1.2;
                    for i in 0..8 {
                        let ([xa, za], [xb, zb], [xc, zc], [xd, zd]) = (haut[i], haut[i + 1], bas[i + 1], bas[i]);
                        m.poly(&[[xa, -deb, za], [xb, -deb, zb], [xb, y1, zb], [xa, y1, za]], t.fi);
                        m.poly(&[[xd, -deb, zd], [xc, -deb, zc], [xb, -deb, zb], [xa, -deb, za]], t.fi);
                        m.poly(&[[xc, -deb, zc], [xd, -deb, zd], [xd, 0.0, zd], [xc, 0.0, zc]], t.fi.fonce(0.6));
                    }
                }
            }
        });
    }
}

/// Fenêtre de toit posée sur un pan : milieu bas en (x, y), repère de l'égout.
pub fn velux(m: &mut Trousse, e: &Egout, [x, y]: P2) {
    let (l, h) = (0.78, 1.18);
    let n = 1.0f32.hypot(e.pente);
    // Repère du pan : u le long, v vers le haut de la pente, w au-dessus.
    let p = |u: f32, v: f32, w: f32| {
        [x + u, y + v / n - w * e.pente / n, e.z + e.pente * y + v * e.pente / n + w / n + 0.02]
    };
    let cadre = fini(Mat::Uni, 0x3a3b3d);
    let rect = |a: f32, v0: f32, v1: f32, w: f32| [p(-a, v0, w), p(a, v0, w), p(a, v1, w), p(-a, v1, w)];
    let (haut, bas) = (rect(l / 2.0, 0.0, h, 0.07), rect(l / 2.0, 0.0, h, -0.02));
    m.poly(&haut, cadre);
    for i in 0..4 {
        let j = (i + 1) % 4;
        m.poly(&[bas[i], bas[j], haut[j], haut[i]], cadre);
    }
    m.poly(&rect(l / 2.0 - 0.08, 0.07 * h, 0.93 * h, 0.075), vitre());
}

/// Génoise : rangs de tuiles canal en encorbellement sous l'égout, dans le repère du mur.
pub fn genoise(m: &mut Trousse, l: f32, z: f32, rangs: usize, tuile: Fini, mortier: Fini) {
    let n = ((l / 0.21) as usize).max(1);
    let e = l / n as f32;
    for r in 0..rangs {
        let (y0, zb) = (-0.16 * r as f32, z - 0.15 * (rangs - r) as f32);
        m.boite([0.0, l], [y0 - 0.04, 0.0], [zb, zb + 0.15], mortier, "YxX");
        for k in 0..n {
            let q = arc([(k as f32 + 0.5) * e, zb + 0.012], [0.095, 0.1], 0.0, PI, 4);
            for w in q.windows(2) {
                let ([xa, za], [xb, zb]) = (w[0], w[1]);
                let (f, g) = (y0 - 0.19, y0 - 0.03);
                m.poly(&[[xb, f, zb], [xa, f, za], [xa, g, za], [xb, g, zb]], tuile.fonce(0.9));
            }
            m.plaque(&q, y0 - 0.10, tuile.fonce(0.28));
        }
        m.boite([0.0, l], [y0 - 0.2, 0.0], [zb + 0.125, zb + 0.152], tuile.fonce(0.95), "Y");
    }
}

/// Toit-terrasse : acrotère en saillie, haut de `acrotere`, étanchéité ou gravier en retrait.
pub fn terrasse(m: &mut Trousse, b: &Corps<'_>, z: f32, acrotere: f32, bord: Fini, sol: Fini) {
    let h = acrotere;
    m.moulure(&b.p, &[[0.0, z - 0.02], [0.08, z], [0.08, z + h], [-0.2, z + h], [-0.2, z + 0.1]], bord, true);
    // Les cours restent ouvertes : terrasse triangulée avec ses trous.
    let ext = decaler(&b.p, -0.1, true);
    let mut pts = ext.clone();
    let mut trous = Vec::new();
    for t in &b.trous {
        trous.push(pts.len());
        pts.extend(t);
        let inverse: Vec<P2> = t.iter().rev().copied().collect();
        for (a, c) in aretes(&inverse) {
            m.poly(&[[a[0], a[1], b.fond], [c[0], c[1], b.fond], [c[0], c[1], z + h], [a[0], a[1], z + h]], bord);
            m.poly(&[[c[0], c[1], z + 0.1], [a[0], a[1], z + 0.1], [a[0], a[1], z + h], [c[0], c[1], z + h]], bord);
        }
    }
    if trous.is_empty() {
        m.plat(&ext, z + 0.12, sol);
        return;
    }
    let plat: Vec<f64> = pts.iter().flat_map(|p| [f64::from(p[0]), f64::from(p[1])]).collect();
    for &[i, j, k] in earcutr::earcut(&plat, &trous, 2).unwrap_or_default().as_chunks::<3>().0 {
        let q = [pts[i], pts[j], pts[k]];
        let q = if super::trousse::aire(&q) > 0.0 { q } else { [q[0], q[2], q[1]] };
        m.plat(&q, z + 0.12, sol);
    }
}

#[cfg(test)]
mod tests {
    use super::super::corps::tests::{sol_plat, style};
    use super::super::corps::{PARTI, Releve};
    use super::super::ouvertures::FEN;
    use super::super::trousse::tests::surface;
    use super::*;

    fn maison<'a>(sol: &'a crate::relief::Sol, st: &'a beta1_common::affichage::Style) -> Corps<'a> {
        let anneaux = [vec![[0.0, 0.0], [14.0, 0.0], [14.0, 12.0], [9.0, 12.0], [9.0, 7.0], [0.0, 7.0]]];
        let r = Releve {
            anneaux: &anneaux,
            porte: Some([4.0, 0.0]),
            h: 6.0,
            dz: Some(3.0),
            niveaux: Some(2),
            materiaux: (1, 1),
            second: 0,
            sols: [0.0, 0.0],
            graine: 5,
        };
        Corps::new(&r, &[], sol, st).unwrap_or_else(|| panic!())
    }

    #[test]
    fn toit_complet() {
        let (sol, st) = (sol_plat(), style());
        let b = maison(&sol, &st);
        let t = b.toiture(b.h, &PARTI);
        let mut m = Trousse::new(1);
        let tuiles = Faitage { fi: fini(Mat::Uni, 0x9a5a44), r: 0.12, pas: 0.38 };
        let c = Couverture::new(fini(Mat::Mecanique, 0xa06048)).faitage(tuiles).gouttiere(0x7d8488);
        couvrir(&mut m, &b, &t, &c, fini(Mat::Enduit, 0xd8d0c0));
        surface(&m.plein);
        let tuiles: f32 = m
            .plein
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| m.plein.uv_b[t[0] as usize][0] as u32 & 63 == u32::from(Mat::Mecanique as u8))
            .map(|t| {
                let [a, b, c] = t.map(|k| m.plein.positions[k as usize]);
                (((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0).max(0.0)
            })
            .sum();
        assert!(tuiles > b.surface() && tuiles < b.surface() * 1.35, "{tuiles} pour {}", b.surface());
        let haut = m.plein.positions.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!((haut - t.sommet()).abs() < 0.3);
    }

    #[test]
    fn egouts_et_lucarnes() {
        let (sol, st) = (sol_plat(), style());
        let b = maison(&sol, &st);
        let t = b.toiture(b.h, &PARTI);
        let e = egouts(&t);
        assert_eq!(e.len(), 2);
        assert!(e[0].a[1] <= e[1].a[1]);
        assert!((e[0].pente * e[0].w - 3.0).abs() < 1e-3);
        for genre in [Genre::Fronton, Genre::Croupe, Genre::Cintree] {
            let mut m = Trousse::new(1);
            let mur = fini(Mat::Enduit, 0xffffff);
            let toit = Couverture::new(fini(Mat::Zinc, 0x808080)).faitage(Faitage::lisse(mur));
            let l = Lucarne { l: 1.3, h: 1.4, prof: 2.0, dz: 0.4, deb: 0.15, genre, mur, joue: mur, toit };
            m.sur(e[0].a, e[0].b, |m, _| {
                l.pose(m, [3.0, 0.5, 6.0], &[Ouv::axe(0.65, 0.4, 0.2, 1.3).avec(FEN.pose())]);
                velux(m, &e[0], [6.0, 1.0]);
            });
            surface(&m.plein);
        }
    }

    #[test]
    fn terrasse_a_cour() {
        let (sol, st) = (sol_plat(), style());
        let mut b = maison(&sol, &st);
        b.trous = vec![vec![[-5.0, -5.0], [-3.0, -5.0], [-3.0, -3.0], [-5.0, -3.0]]];
        let mut m = Trousse::new(1);
        terrasse(&mut m, &b, 6.0, 0.5, fini(Mat::Beton, 0xffffff), fini(Mat::Gravier, 0xffffff));
        surface(&m.plein);
        genoise(&mut m, 6.0, 5.0, 2, fini(Mat::Uni, 0xffffff), fini(Mat::Enduit, 0xffffff));
        surface(&m.plein);
    }
}
