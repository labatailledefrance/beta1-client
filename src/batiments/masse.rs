//! Un bâtiment vu de loin (B-02) : murs, toit et clocher de la même étude que de près, sans
//! épaisseur ni relief ; le shader des façades ([`super::facade`]) y dessine fenêtres et portes.

use super::corps::Corps;
use super::etude::Etude;
use super::famille::{Famille, etages};
use super::matiere::{Fini, Mat, fini};
use super::natures::Clocher;
use super::trousse::{P2, P3, aretes, dist};
use super::{BRULE, ENFOUI, ETAGE, facade};
use crate::grain;
use crate::relief::Maillage;

/// Teinte d'un sommet : couleur linéaire, couche du grain en alpha (`grain::alpha`).
pub type Couleur = [f32; 4];

/// Repère de façade d'un mur, lu par le shader.
#[derive(Debug, Clone, Copy)]
pub struct Travees {
    /// Travées, d'un bout à l'autre.
    pub u: P2,
    /// Rez-de-chaussée (altitude) et hauteur d'un niveau (m).
    pub niveaux: P2,
    /// Code de façade.
    pub code: P2,
}

impl Maillage {
    /// Polygone convexe plan, normale vers le haut (`dessous` : vers le bas) ; `uv` en mètres, pour
    /// le grain.
    pub fn face(&mut self, pts: &[P3], uv: &[P2], c: Couleur) {
        let a = pts[0];
        let mut n = [0.0f32; 3];
        for k in 1..pts.len() - 1 {
            let (u, v) = (sub(pts[k], a), sub(pts[k + 1], a));
            let x = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            n = [n[0] + x[0], n[1] + x[1], n[2] + x[2]];
        }
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if l < 1e-6 {
            return;
        }
        let retour = n[2] < 0.0;
        let s = if retour { -1.0 / l } else { 1.0 / l };
        let n = n.map(|x| x * s);
        let i0 = self.positions.len() as u32;
        for (p, t) in pts.iter().zip(uv) {
            self.positions.push(*p);
            self.normales.push(n);
            self.couleurs.push(c);
            self.uv.push(*t);
            self.uv_b.push([0.0, 0.0]);
        }
        for k in 1..pts.len() as u32 - 1 {
            let (j, l) = if retour { (k + 1, k) } else { (k, k + 1) };
            self.indices.extend_from_slice(&[i0, i0 + j, i0 + l]);
        }
    }

    /// Mur vertical de `a` à `b`, extérieur à droite, du pied `z0` au haut `za`, `zb`.
    pub fn mur(&mut self, [a, b]: [P2; 2], [z0, za, zb]: P3, c: Couleur, t: &Travees) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        if l < 1e-3 {
            return;
        }
        let n = [dy / l, -dx / l, 0.0];
        let i = self.positions.len() as u32;
        let [ua, ub] = t.u;
        for (p, u) in [([a[0], a[1], z0], ua), ([b[0], b[1], z0], ub), ([b[0], b[1], zb], ub), ([a[0], a[1], za], ua)] {
            self.positions.push(p);
            self.normales.push(n);
            self.couleurs.push(c);
            self.uv.push([u, (p[2] - t.niveaux[0]) / t.niveaux[1]]);
            self.uv_b.push(t.code);
        }
        self.indices.extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
    }

    /// Ajoute les pièces d'un autre maillage.
    pub fn joindre(&mut self, autre: Maillage) {
        let i0 = self.positions.len() as u32;
        self.positions.extend(autre.positions);
        self.normales.extend(autre.normales);
        self.couleurs.extend(autre.couleurs);
        self.uv.extend(autre.uv);
        self.uv_b.extend(autre.uv_b);
        self.indices.extend(autre.indices.into_iter().map(|i| i + i0));
    }
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Assombrit une couleur (suie), alpha (couche du grain) gardé.
pub fn suie(c: Couleur, k: f32) -> Couleur {
    [c[0] * k, c[1] * k, c[2] * k, c[3]]
}

/// Couche du grain (`batiments.p24t`) la plus proche d'une matière.
fn couche(mat: Mat) -> u8 {
    match mat {
        Mat::Granite | Mat::Moellon => 0,
        Mat::Meuliere => 1,
        Mat::Brique => 3,
        Mat::Bardage | Mat::Planches | Mat::PlanchesPeintes => 4,
        Mat::Canal | Mat::Plate | Mat::Mecanique => 5,
        Mat::Ardoise => 6,
        Mat::Zinc | Mat::Tole | Mat::ToleRouille | Mat::Bac => 7,
        Mat::Beton | Mat::BetonLisse | Mat::Parpaing | Mat::Gravier => 8,
        _ => 2,
    }
}

/// Teinte moyenne d'un toit vieilli, telle que `detail.wesl` la donne de près : terre cuite
/// passée, mousses, zinc terni.
fn vieilli(f: Fini) -> [f32; 3] {
    let [r, v, b] = match f.mat {
        Mat::Canal | Mat::Plate | Mat::Mecanique => [f.c[0] * 0.90, f.c[1] * 0.86, f.c[2] * 0.62],
        Mat::Zinc => [f.c[0], f.c[1] * 0.94, f.c[2] * 0.86],
        _ => f.c,
    };
    let part = match f.mat {
        Mat::Ardoise | Mat::Canal | Mat::Gravier => 0.09,
        Mat::Plate | Mat::Mecanique => 0.13,
        _ => return [r, v, b],
    };
    let [r, v, b] = [r + (0.085 - r) * part, v + (0.088 - v) * part, b + (0.050 - b) * part];
    let gris = r.max(v).max(b);
    [r, v, b].map(|x| 0.92 * (gris + (x - gris) * 0.84))
}

/// Couleur d'une matière, de loin ; `toit` : son grain se lit en mètres, dans le plan de la face.
pub fn couleur(f: Fini, toit: bool) -> Couleur {
    let c = if toit { vieilli(f) } else { f.c };
    // Comme `passer` dans `detail.wesl`.
    let vif = c[0].max(c[1]).max(c[2]);
    let c = c.map(|x| vif + (x - vif) * 0.86);
    [c[0], c[1], c[2], grain::alpha(couche(f.mat), toit)]
}

/// Ce que le shader dessine sur les murs : fenêtres, vitrines, vitres soufflées.
pub fn drapeaux(e: &Etude<'_>, etat: u8) -> u32 {
    if !matches!(e.f, Famille::Habitat(_) | Famille::Mairie | Famille::Commerce | Famille::Chateau) || etat & 3 == 3 {
        return 0;
    }
    let vitrines = if e.boutique || e.f == Famille::Commerce { facade::COMMERCE } else { 0 };
    let brisees = if etat != 0 { facade::BRISEES } else { 0 };
    facade::FENETRES | vitrines | brisees
}

/// Point du bâtiment, dans la tile.
pub fn poser(b: &Corps<'_>, p: P2, z: f32) -> P3 {
    let q = b.monde(p);
    [q[0], q[1], b.origine[2] + z]
}

/// Murs d'une étude, dehors et cours. `haut` : ligne brisée (distance, altitude) du haut d'un mur ;
/// `dedans` : couleur de la face intérieure, quand le toit n'y est plus.
pub fn murs(
    m: &mut Maillage,
    e: &Etude<'_>,
    c: Couleur,
    drapeaux: u32,
    haut: impl Fn(P2, P2) -> Vec<P2>,
    dedans: Option<Couleur>,
) {
    let b = &e.b;
    let (n, niveau) = etages(b, 0.3);
    // Un magasin n'a que ses vitrines, au rez-de-chaussée du côté de l'entrée.
    let magasin = e.f == Famille::Commerce;
    let perces = if magasin { 1 } else { n };
    // Largeur visée d'une travée (style) : chaque mur en compte un nombre entier.
    let travee = f32::from(b.style.facade.travee_dm) / 10.0;
    let rdc = b.origine[2];
    let dehors = b.cotes().into_iter().map(|k| (k.a, k.b, k.libre(), b.porte_sur(&k)));
    let cours = b.trous.iter().flat_map(|t| {
        let sens: Vec<P2> = t.iter().rev().copied().collect();
        aretes(&sens).map(|(p, q)| (p, q, true, None)).collect::<Vec<_>>()
    });
    for (p, q, libre, porte) in dehors.chain(cours) {
        let l = dist(p, q);
        let tr = (l / travee).round();
        // Trop court, ou contre un voisin : sans fenêtres.
        let d = if tr >= 1.0 && libre && (!magasin || porte.is_some()) { drapeaux } else { 0 };
        let case = porte.map(|s| ((s / l * tr) as u32).min(tr.max(1.0) as u32 - 1));
        let code = facade::code(b.graine, perces as f32 * ETAGE, case, d);
        for w in haut(p, q).windows(2) {
            let ([s0, za], [s1, zb]) = (w[0], w[1]);
            let pt = |s: f32| b.monde([p[0] + (q[0] - p[0]) * s / l, p[1] + (q[1] - p[1]) * s / l]);
            let (x, y) = (pt(s0), pt(s1));
            let t = Travees { u: [tr * s0 / l, tr * s1 / l], niveaux: [rdc, niveau], code };
            m.mur([x, y], [rdc + b.fond, rdc + za, rdc + zb], c, &t);
            if let Some(c) = dedans {
                let t = Travees { u: [0.0; 2], niveaux: [rdc, niveau], code: [0.0; 2] };
                m.mur([y, x], [rdc, rdc + zb, rdc + za], c, &t);
            }
        }
    }
}

/// Triangles de l'emprise, cours comprises, dans le repère du bâtiment.
pub fn emprise(b: &Corps<'_>) -> Vec<[P2; 3]> {
    let mut plat: Vec<f64> = Vec::new();
    let mut trous = Vec::new();
    for (k, r) in std::iter::once(&b.p).chain(&b.trous).enumerate() {
        if k > 0 {
            trous.push(plat.len() / 2);
        }
        plat.extend(r.iter().flat_map(|p| [f64::from(p[0]), f64::from(p[1])]));
    }
    let pt = |i: usize| [plat[2 * i] as f32, plat[2 * i + 1] as f32];
    earcutr::earcut(&plat, &trous, 2).unwrap_or_default().as_chunks::<3>().0.iter().map(|t| t.map(pt)).collect()
}

/// Ajoute au maillage un bâtiment debout (états 0 et 1, noirci ou non), posé dans la tile.
pub fn masse(m: &mut Maillage, e: &Etude<'_>, etat: u8) {
    let noir = |c: Couleur| if etat & BRULE != 0 { suie(c, 0.45) } else { c };
    let (b, mur, toit) = (&e.b, noir(couleur(e.p.mur, false)), noir(couleur(e.p.toit, true)));
    murs(m, e, mur, drapeaux(e, etat), |p, q| e.t.profil(p, q), None);
    if e.t.est_plate() {
        let c = match e.f {
            Famille::Fort | Famille::Arc | Famille::Arene | Famille::Monument | Famille::Tour | Famille::Phare => {
                [mur[0], mur[1], mur[2], grain::alpha(8, true)]
            }
            Famille::Annexe => toit,
            Famille::Legere => noir(couleur(fini(Mat::ToleRouille, 0x80583a), true)),
            _ => noir(couleur(fini(Mat::Gravier, 0x8d8a83), true)),
        };
        for t in emprise(b) {
            m.face(&t.map(|p| poser(b, p, e.t.z0)), &t, c);
        }
    }
    let verriere = noir([0.05, 0.06, 0.065, grain::alpha(7, true)]);
    for f in e.t.faces() {
        let plan = &e.t.ailes[f.aile].plans[f.plan];
        let pts = f.points();
        // Rangs de tuiles parallèles à l'égout.
        let k = plan.g[0].hypot(plan.g[1]);
        let d = if k > 1e-4 { [plan.g[0] / k, plan.g[1] / k] } else { [0.0, 1.0] };
        let long = (1.0 + k * k).sqrt();
        let uv: Vec<P2> =
            pts.iter().map(|p| [p[0] * d[1] - p[1] * d[0], -(p[0] * d[0] + p[1] * d[1]) * long]).collect();
        let q: Vec<P3> = pts.iter().map(|p| poser(b, *p, plan.z(*p))).collect();
        m.face(&q, &uv, if plan.raide && e.f == Famille::Industriel { verriere } else { toit });
    }
    let rdc = b.origine[2];
    for r in e.t.refends() {
        let t = Travees { u: [0.0, dist(r.mur[0], r.mur[1]) / 2.5], niveaux: [rdc, ETAGE], code: [0.0; 2] };
        let bas = r.bas[0].min(r.bas[1]);
        m.mur(r.mur.map(|p| b.monde(p)), [rdc + bas, rdc + r.haut[0], rdc + r.haut[1]], mur, &t);
    }
    if let Some(c) = &e.clocher {
        clocher(m, e, c, mur, toit);
    }
}

/// Clocher : quatre murs, et sa flèche ou son toit.
fn clocher(m: &mut Maillage, e: &Etude<'_>, c: &Clocher, mur: Couleur, toit: Couleur) {
    let (b, rdc) = (&e.b, e.b.origine[2]);
    let centre = [(c.p[0][0] + c.p[2][0]) / 2.0, (c.p[0][1] + c.p[2][1]) / 2.0];
    // Une flèche de granite dans un pays de granite, sinon d'ardoise.
    let bas = c.zf - c.z2 < c.cote;
    let fleche = match e.p.mur.mat {
        _ if bas => toit,
        Mat::Granite => mur,
        _ => [0.107, 0.122, 0.156, grain::alpha(6, true)],
    };
    for (p, q) in aretes(&c.p) {
        let t = Travees { u: [0.0, dist(p, q) / 2.5], niveaux: [rdc, ETAGE], code: [0.0; 2] };
        m.mur([b.monde(p), b.monde(q)], [rdc + b.fond.min(-ENFOUI), rdc + c.z2, rdc + c.z2], mur, &t);
        let k = if bas { 1.1 } else { 0.94 };
        let coin = |p: P2| [centre[0] + (p[0] - centre[0]) * k, centre[1] + (p[1] - centre[1]) * k];
        let h = [poser(b, coin(p), c.z2), poser(b, coin(q), c.z2), poser(b, centre, c.zf)];
        m.face(&h, &[[0.0, 0.0], [c.cote, 0.0], [c.cote / 2.0, c.zf - c.z2]], fleche);
    }
    for t in [[0, 1, 2], [0, 2, 3]] {
        let q = t.map(|i: usize| c.p[i]);
        m.face(&q.map(|p| poser(b, p, c.z2)), &q, mur);
    }
}
