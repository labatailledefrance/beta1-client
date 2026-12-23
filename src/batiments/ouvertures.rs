//! Murs percés des bâtiments vus de près (B-02) : ouvertures droites, en arc, en ogive ou rondes,
//! fenêtres, portes, volets, encadrements, chaînes d'angle, garde-corps, devantures.
//!
//! Repère du mur : x le long du mur, z vers le haut, -y vers la rue.

use std::f32::consts::PI;

use beta1_common::affichage::Style;

use super::matiere::{Fini, Mat, Rvb, Texte, fini, rvb};
use super::trousse::{P2, P3, SANS_EGOUT, Trousse, arc, aretes, decaler, dist};

/// Fond noir d'une vitre brisée ou d'un soupirail.
pub const NOIR: Rvb = [0.012, 0.014, 0.018];
/// Vitre propre.
pub const VITRE: Rvb = [0.030, 0.038, 0.048];

/// Fini d'une vitre.
pub const fn vitre() -> Fini {
    Fini { mat: Mat::Vitre, c: VITRE }
}

/// Fini d'un trou noir.
pub const fn noir() -> Fini {
    Fini { mat: Mat::Vitre, c: NOIR }
}

/// État d'une fenêtre après des années d'abandon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Etat {
    /// Vitrée.
    #[default]
    Nette,
    /// Volets fermés.
    Close,
    /// Vitre brisée.
    Brisee,
    /// Murée de parpaings.
    Muree,
    /// Barrée de planches.
    Planches,
}

/// État tiré aux parts du style ; planches parfois au rez-de-chaussée.
pub fn etat(m: &mut Trousse, s: &Style, rdc: bool) -> Etat {
    let part = |v: u8| f32::from(v) / 100.0;
    let r = m.alea.tirer();
    let close = part(s.facade.volets_fermes);
    let brisee = close + part(s.facade.vitres_brisees) * 1.4;
    let muree = brisee + part(s.facade.fenetres_murees) * 0.5;
    match r {
        r if r < close => Etat::Close,
        r if r < brisee => Etat::Brisee,
        r if r < muree => Etat::Muree,
        r if rdc && r > 0.93 => Etat::Planches,
        _ => Etat::Nette,
    }
}

/// Ce qui remplit une ouverture, posé une fois le mur percé.
pub type Garniture = Box<dyn Fn(&mut Trousse, &Ouv)>;

/// Ouverture d'un mur : de `s0` à `s1` le long du mur, de `z0` au sommet `z1`.
pub struct Ouv {
    /// Bord gauche.
    pub s0: f32,
    /// Bord droit.
    pub s1: f32,
    /// Seuil ou appui.
    pub z0: f32,
    /// Sommet.
    pub z1: f32,
    /// Hauteur de l'arc.
    pub fleche: f32,
    /// Profondeur de l'embrasure.
    pub prof: f32,
    /// Ligne du haut, de gauche à droite.
    pub haut: Vec<P2>,
    /// Ligne du bas, de gauche à droite.
    pub bas: Vec<P2>,
    /// Remplissage.
    pub garni: Option<Garniture>,
    /// Repère de la famille, pour habiller l'ouverture ensuite.
    pub genre: char,
    /// Rang (étage, travée), au choix de la famille.
    pub rang: i32,
    /// État tiré.
    pub etat: Etat,
}

impl Ouv {
    /// Ouverture droite.
    pub fn new(s0: f32, s1: f32, z0: f32, z1: f32) -> Ouv {
        Ouv {
            s0,
            s1,
            z0,
            z1,
            fleche: 0.0,
            prof: 0.2,
            haut: vec![[s0, z1], [s1, z1]],
            bas: vec![[s0, z0], [s1, z0]],
            garni: None,
            genre: ' ',
            rang: 0,
            etat: Etat::Nette,
        }
    }

    /// Ouverture droite centrée en `x`, de demi-largeur `w`.
    pub fn axe(x: f32, w: f32, z0: f32, z1: f32) -> Ouv {
        Ouv::new(x - w, x + w, z0, z1)
    }

    /// Dessus en arc de cercle de hauteur `fleche`, en `n` parts.
    pub fn arc(mut self, fleche: f32, n: usize) -> Ouv {
        let (w, c) = (self.s1 - self.s0, (self.s0 + self.s1) / 2.0);
        let r = (w * w / 4.0 + fleche * fleche) / (2.0 * fleche);
        let a = (w / 2.0 / r).min(1.0).asin();
        let a = if fleche > w / 2.0 + 1e-4 { PI - a } else { a };
        self.fleche = fleche;
        self.haut = arc([c, self.z1 - r], [r, r], PI / 2.0 + a, PI / 2.0 - a, n);
        self
    }

    /// Dessus en arc brisé de hauteur `fleche`, en `n` parts (nombre pair).
    pub fn ogive(mut self, fleche: f32, n: usize) -> Ouv {
        let (w, c, zs) = (self.s1 - self.s0, (self.s0 + self.s1) / 2.0, self.z1 - fleche);
        let r = (w * w / 4.0 + fleche * fleche) / w;
        let a = (fleche / r).min(1.0).asin();
        let a = if r < w / 2.0 { PI - a } else { a };
        self.fleche = fleche;
        let g = arc([self.s0 + r, zs], [r, r], PI, PI - a, (n / 2).max(1));
        let d: Vec<P2> = g.iter().rev().skip(1).map(|p| [2.0 * c - p[0], p[1]]).collect();
        self.haut = g.into_iter().chain(d).collect();
        self
    }

    /// Ouverture ronde (rosace, oculus), en `n` parts par demi-cercle.
    pub fn rond(mut self, n: usize) -> Ouv {
        let (c, r) = ([(self.s0 + self.s1) / 2.0, (self.z0 + self.z1) / 2.0], (self.s1 - self.s0) / 2.0);
        self.fleche = r;
        self.haut = arc(c, [r, r], PI, 0.0, n);
        self.bas = arc(c, [r, r], PI, 2.0 * PI, n);
        self
    }

    /// Profondeur de l'embrasure.
    pub fn prof(mut self, prof: f32) -> Ouv {
        self.prof = prof;
        self
    }

    /// Remplissage.
    pub fn avec(mut self, g: Garniture) -> Ouv {
        self.garni = Some(g);
        self
    }

    /// Repère de la famille.
    pub fn genre(mut self, g: char) -> Ouv {
        self.genre = g;
        self
    }

    /// Rang.
    pub fn rang(mut self, k: usize) -> Ouv {
        self.rang = k as i32;
        self
    }

    /// État.
    pub fn etat(mut self, e: Etat) -> Ouv {
        self.etat = e;
        self
    }

    /// Milieu.
    pub fn centre(&self) -> f32 {
        (self.s0 + self.s1) / 2.0
    }

    /// Largeur.
    pub fn largeur(&self) -> f32 {
        self.s1 - self.s0
    }

    /// Contour, sens direct vu de la rue.
    pub fn contour(&self) -> Vec<P2> {
        let mut q: Vec<P2> = Vec::with_capacity(self.bas.len() + self.haut.len());
        for p in self.bas.iter().chain(self.haut.iter().rev()) {
            if q.last().is_none_or(|l| dist(*l, *p) > 1e-4) {
                q.push(*p);
            }
        }
        if q.len() > 1 && dist(q[0], q[q.len() - 1]) < 1e-4 {
            q.pop();
        }
        q
    }
}

/// Hauteur d'une ligne brisée (de gauche à droite) à l'abscisse `x`.
pub fn hauteur(l: &[P2], x: f32) -> f32 {
    for w in l.windows(2) {
        if x >= w[0][0] - 1e-5 && x <= w[1][0] + 1e-5 && w[1][0] - w[0][0] > 1e-5 {
            return w[0][1] + (w[1][1] - w[0][1]) * (x - w[0][0]) / (w[1][0] - w[0][0]);
        }
    }
    match (l.first(), l.last()) {
        (Some(a), Some(b)) => {
            if x < a[0] {
                a[1]
            } else {
                b[1]
            }
        }
        _ => 0.0,
    }
}

/// Mur plan : du bas `z0` à la ligne brisée `haut`.
pub struct Pan {
    /// Bas du mur.
    pub z0: f32,
    /// Haut du mur, de gauche à droite.
    pub haut: Vec<P2>,
    /// Matière.
    pub fi: Fini,
    /// Matière des embrasures, sinon celle du mur.
    pub tableau: Option<Fini>,
    /// Altitude d'où partent les coulures, sinon le sommet du mur.
    pub egout: Option<f32>,
}

impl Pan {
    /// Mur de haut horizontal.
    pub fn droit(l: f32, z0: f32, z1: f32, fi: Fini) -> Pan {
        Pan { z0, haut: vec![[0.0, z1], [l, z1]], fi, tableau: None, egout: None }
    }

    /// Mur sous une ligne brisée.
    pub fn sous(haut: Vec<P2>, z0: f32, fi: Fini) -> Pan {
        Pan { z0, haut, fi, tableau: None, egout: None }
    }

    /// Matière des embrasures.
    pub fn tableau(mut self, fi: Fini) -> Pan {
        self.tableau = Some(fi);
        self
    }
}

/// Pose un mur dans son repère, percé de ses ouvertures, puis remplit celles-ci.
pub fn pan(m: &mut Trousse, p: &Pan, ouvs: &[Ouv]) {
    let (Some(g), Some(d)) = (p.haut.first(), p.haut.last()) else {
        return;
    };
    let (l0, l1) = (g[0], d[0]);
    m.egout = p.egout.unwrap_or_else(|| p.haut.iter().map(|q| q[1]).fold(f32::MIN, f32::max));
    let mut xs: Vec<f32> = p.haut.iter().map(|q| q[0]).collect();
    xs.extend(ouvs.iter().flat_map(|o| o.haut.iter().chain(&o.bas)).map(|q| q[0]));
    xs.retain(|x| *x >= l0 - 1e-5 && *x <= l1 + 1e-5);
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|b, a| *b - *a < 1e-4);
    // Bande par bande : de bas en haut, le mur entre les ouvertures.
    for w in xs.windows(2) {
        let (a, b) = (w[0], w[1]);
        let c = (a + b) / 2.0;
        let mut pile: Vec<&Ouv> = ouvs.iter().filter(|o| o.s0 < c && c < o.s1).collect();
        pile.sort_by(|x, y| x.z0.total_cmp(&y.z0));
        let (mut za, mut zb) = (p.z0, p.z0);
        for o in pile.into_iter().map(Some).chain([None]) {
            let ligne = o.map_or(&p.haut, |o| &o.bas);
            let (ha, hb) = (hauteur(ligne, a), hauteur(ligne, b));
            if ha - za > 1e-4 || hb - zb > 1e-4 {
                m.poly(&[[a, 0.0, za], [b, 0.0, zb], [b, 0.0, hb.max(zb)], [a, 0.0, ha.max(za)]], p.fi);
            }
            if let Some(o) = o {
                (za, zb) = (hauteur(&o.haut, a), hauteur(&o.haut, b));
            }
        }
    }
    for o in ouvs {
        let t = p.tableau.unwrap_or(p.fi);
        for (a, b) in aretes(&o.contour()) {
            m.poly(&[[a[0], 0.0, a[1]], [b[0], 0.0, b[1]], [b[0], o.prof, b[1]], [a[0], o.prof, a[1]]], t);
        }
    }
    m.egout = SANS_EGOUT;
    for o in ouvs {
        if let Some(g) = &o.garni {
            g(m, o);
        }
    }
}

/// Axes des travées d'un mur de longueur `l` : en nombre entier au plus près du pas, réparties,
/// les coins pleins sur `marge`, chaque baie large de `larg`.
pub fn travees(l: f32, pas: f32, marge: f32, larg: f32) -> Vec<f32> {
    let n = if l > larg + 2.0 * marge * 0.6 {
        ((l - 2.0 * marge + (pas - larg)) / pas).round().max(1.0) as usize
    } else {
        usize::from(l > larg + 0.7)
    };
    match n {
        0 => Vec::new(),
        1 => vec![l / 2.0],
        _ => {
            let e = (l - 2.0 * marge - larg) / (n - 1) as f32;
            (0..n).map(|i| marge + larg / 2.0 + i as f32 * e).collect()
        }
    }
}

/// Cadre d'épaisseur `e` à l'intérieur du contour `q`, sa face en `y`, profond de 5 cm ; rend le
/// contour intérieur.
pub fn cadre(m: &mut Trousse, q: &[P2], e: f32, y: f32, fi: Fini) -> Vec<P2> {
    let r = decaler(q, -e, true);
    let n = q.len();
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b, c, d) = (q[i], q[j], r[j], r[i]);
        m.poly(&[[a[0], y, a[1]], [b[0], y, b[1]], [c[0], y, c[1]], [d[0], y, d[1]]], fi);
        let f = y + 0.05;
        m.poly(&[[d[0], y, d[1]], [c[0], y, c[1]], [c[0], f, c[1]], [d[0], f, d[1]]], fi);
    }
    r
}

/// Fenêtre : dormant, montants, traverses, rideaux.
#[derive(Debug, Clone, Copy)]
pub struct Fen {
    /// État.
    pub etat: Etat,
    /// Teinte des bois.
    pub c: u32,
    /// Montants entre les vitres.
    pub bois: u32,
    /// Traverses, aux parts de la hauteur.
    pub h: &'static [f32],
    /// Largeur des bois (m).
    pub montant: f32,
    /// Part des fenêtres à rideaux.
    pub rideaux: f32,
    /// Profondeur de la vitre, sinon celle de l'embrasure.
    pub y: Option<f32>,
}

/// Fenêtre à la française, à deux vantaux et une traverse.
pub const FEN: Fen =
    Fen { etat: Etat::Nette, c: 0xe8e4da, bois: 1, h: &[0.62], montant: 0.055, rideaux: 0.55, y: None };

impl Fen {
    /// La même, dans l'état `e`.
    pub fn en(self, e: Etat) -> Fen {
        Fen { etat: e, ..self }
    }

    /// Garniture d'une ouverture.
    pub fn pose(self) -> Garniture {
        Box::new(move |m, o| fenetre(m, o, &self))
    }
}

fn fenetre(m: &mut Trousse, o: &Ouv, f: &Fen) {
    let q = o.contour();
    let yv = f.y.unwrap_or(o.prof) - 0.02;
    let (zb, zt, w) = (o.z0, o.z1, o.largeur());
    if f.etat == Etat::Muree {
        m.plaque(&q, yv - 0.08, fini(Mat::Parpaing, 0x8d8c86));
        return;
    }
    let e = f.montant;
    let bois = fini(Mat::Uni, f.c);
    let r = cadre(m, &q, e, yv - 0.05, bois);
    let brisee = m.soufflees || f.etat == Etat::Brisee;
    m.plaque(&r, yv, if brisee { noir() } else { vitre() });
    if brisee {
        // Éclats restés dans les feuillures.
        let (c, s) = (o.centre(), zb + (zt - zb) * 0.45);
        for _ in 0..5 {
            let i = m.alea.entier(r.len());
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            let t = m.alea.entre(0.1, 0.5) * 0.6;
            let p = [(a[0] + b[0]) / 2.0 + (c - a[0]) * t, (a[1] + b[1]) / 2.0 + (s - a[1]) * t];
            m.plaque(&[a, b, p], yv - 0.012, Fini { mat: Mat::Vitre, c: [0.10, 0.13, 0.15] });
        }
    } else if m.alea.chance(f.rideaux) {
        let c = rvb(m.alea.parmi(&[0xb9b2a2, 0xc9c5ba, 0x8f8474, 0xa7aeb0])).map(|v| v * 0.55);
        let l = w * m.alea.entre(0.18, 0.34);
        let (g, d) = (o.s0 + e, o.s1 - e);
        for (a, b, ta, tb) in [(g, g + l, g, g + l * 0.65), (d - l, d, d - l * 0.65, d)] {
            let t = hauteur(&o.haut, a).min(hauteur(&o.haut, b)) - e;
            m.plaque(&[[a, zb + e], [b, zb + e], [tb, t], [ta, t]], yv - 0.008, Fini { mat: Mat::Vitre, c });
        }
    }
    for i in 0..f.bois {
        let x = o.s0 + w * (i + 1) as f32 / (f.bois + 1) as f32;
        let t = hauteur(&o.haut, x) - e;
        m.boite([x - e * 0.55, x + e * 0.55], [yv - 0.06, yv], [zb + e, t], bois, "YzZ");
    }
    for p in f.h {
        let z = zb + (zt - zb) * p;
        m.boite([o.s0 + e, o.s1 - e], [yv - 0.035, yv], [z - 0.017, z + 0.017], bois, "YxX");
    }
    if f.etat == Etat::Planches {
        for k in 0..3 + m.alea.entier(2) {
            let z = zb + (zt - zb) * (0.16 + 0.22 * k as f32) + m.alea.entre(-0.05, 0.05);
            let d = m.alea.entre(-0.12, 0.12);
            let (a, b) = ([o.s0 - 0.14, -0.03, z - d], [o.s1 + 0.14, -0.03, z + d]);
            m.poutre(a, b, [0.03, 0.15], fini(Mat::Planches, 0x8a7254), [0.0, 0.0, 1.0]);
        }
    }
}

/// Fenêtre à volet roulant, baissé à une part tirée.
pub fn roulant(f: Fen, tablier: u32) -> Garniture {
    Box::new(move |m, o| {
        fenetre(m, o, &f);
        let q = m.alea.parmi(&[0.0, 0.0, 0.0, 0.3, 0.55, 1.0]);
        let y = f.y.unwrap_or(o.prof);
        if q > 0.0 && !m.soufflees {
            let z = o.z1 - (o.z1 - o.z0) * q;
            m.boite([o.s0, o.s1], [y - 0.13, y - 0.1], [z, o.z1], fini(Mat::Rideau, tablier), "YxXZ");
        }
        m.boite([o.s0, o.s1], [y - 0.2, y], [o.z1 - 0.2, o.z1], fini(Mat::Uni, f.c), "YxXZ");
    })
}

/// Fond uni au bout de l'embrasure : soupirail, rideau de fer, baie vide.
pub fn fond(fi: Fini) -> Garniture {
    Box::new(move |m, o| m.plaque(&o.contour(), o.prof, fi))
}

/// Battant articulé en `x`, de `z[0]` à `z[1]`, ouvert de `ang` degrés (0 fermé, 180 rabattu) ;
/// `cote` : -1 à gauche de la baie, 1 à droite.
fn battant(m: &mut Trousse, x: f32, z: P2, (l, ang, cote): (f32, f32, f32), fi: Fini, (plein, y): (bool, f32)) {
    let ep = 0.0175;
    let a = if cote < 0.0 { -ang.to_radians() } else { PI + ang.to_radians() };
    m.en([x, y, 0.0], a, |m| {
        m.boite([0.0, l], [-ep, ep], z, fi, "");
        if plein {
            let barre = fini(Mat::Uni, 0).en(Mat::Uni);
            let barre = Fini { c: fi.fonce(0.92).c, ..barre };
            for t in [0.16, 0.84] {
                let zz = z[0] + (z[1] - z[0]) * t;
                m.boite([0.03, l - 0.03], [-ep - 0.02, -ep], [zz - 0.05, zz + 0.05], barre, "Y");
                m.boite([0.03, l - 0.03], [ep, ep + 0.02], [zz - 0.05, zz + 0.05], barre, "y");
            }
        }
    });
}

/// Paire de volets : clos, sinon rabattus, quelques-uns à demi ; `plein` : à barres, sinon
/// persiennes.
pub fn volets(m: &mut Trousse, o: &Ouv, fi: Fini, clos: bool, plein: bool) {
    let w = o.largeur() / 2.0;
    let w = if clos { w } else { w.min(0.62) };
    let z = [o.z0 + 0.02, o.z1 - o.fleche - 0.01];
    for (cote, x) in [(-1.0, o.s0), (1.0, o.s1)] {
        let a = if clos { m.alea.entre(0.0, 3.0) } else { m.alea.parmi(&[176.0, 176.0, 178.0, 172.0, 150.0, 118.0]) };
        battant(m, x, z, (w - 0.01, a, cote), fi, (plein, if clos { 0.03 } else { -0.045 }));
    }
}

/// Appui saillant de `s`, haut de `h`, débordant de `deb`.
pub fn appui(m: &mut Trousse, o: &Ouv, fi: Fini, [s, h, deb]: P3) {
    m.boite([o.s0 - deb, o.s1 + deb], [-s, o.prof * 0.5], [o.z0 - h, o.z0], fi, "Y");
}

/// Linteau droit, haut de `h`, débordant de `deb`, saillant de `s`.
pub fn linteau(m: &mut Trousse, o: &Ouv, fi: Fini, [h, deb, s]: P3) {
    m.boite([o.s0 - deb, o.s1 + deb], [-s, 0.0], [o.z1, o.z1 + h], fi, "Y");
}

/// Bandeau lisse autour de la baie, arc compris, large de `l`, saillant de `s`, avec clef.
pub fn encadrement(m: &mut Trousse, o: &Ouv, fi: Fini, [l, s]: P2, clef: Option<Fini>) {
    let q = &o.haut;
    let n = q.len();
    let ext: Vec<P2> = if o.fleche <= 0.0 && n == 2 {
        vec![[o.s0 - l, o.z1 + l], [o.s1 + l, o.z1 + l]]
    } else {
        (0..n)
            .map(|i| match i {
                0 => [o.s0 - l, q[0][1]],
                i if i == n - 1 => [o.s1 + l, q[i][1]],
                i => {
                    let (a, b) = (q[i - 1], q[i + 1]);
                    let d = dist(a, b).max(1e-4);
                    [q[i][0] - (b[1] - a[1]) / d * l, q[i][1] + (b[0] - a[0]) / d * l]
                }
            })
            .collect()
    };
    for i in 0..n - 1 {
        let (a, b, c, d) = (q[i], q[i + 1], ext[i + 1], ext[i]);
        m.plaque(&[a, b, c, d], -s, fi);
        m.poly(&[[d[0], -s, d[1]], [c[0], -s, c[1]], [c[0], 0.0, c[1]], [d[0], 0.0, d[1]]], fi);
        m.poly(&[[b[0], -s, b[1]], [a[0], -s, a[1]], [a[0], 0.0, a[1]], [b[0], 0.0, b[1]]], fi);
    }
    let zt = q[0][1];
    for x in [[o.s0 - l, o.s0], [o.s1, o.s1 + l]] {
        m.boite(x, [-s, 0.0], [o.z0, zt], fi, if o.fleche <= 0.0 { "YZ" } else { "Y" });
    }
    let Some(k) = clef else { return };
    let (c, zb, zh) = (o.centre(), o.z1 - 0.03, o.z1 + l + 0.08);
    let (y0, y1) = (-s - 0.05, -s - 0.07);
    m.poly(&[[c - 0.09, y0, zb], [c + 0.09, y0, zb], [c + 0.14, y1, zh], [c - 0.14, y1, zh]], k);
    for d in [-1.0, 1.0] {
        let (a, b) = (c + d * 0.09, c + d * 0.14);
        m.poly_r(&[[a, y0, zb], [a, 0.0, zb], [b, 0.0, zh], [b, y1, zh]], k, d < 0.0);
    }
}

/// Appareil d'une chaîne harpée : saillie, hauteur d'assise, longueurs des pierres longues et courtes.
#[derive(Debug, Clone, Copy)]
pub struct Harpe {
    /// Saillie.
    pub s: f32,
    /// Hauteur d'une assise.
    pub h: f32,
    /// Pierre longue.
    pub a: f32,
    /// Pierre courte.
    pub b: f32,
}

/// Chaîne d'angle ordinaire.
pub const HARPE: Harpe = Harpe { s: 0.022, h: 0.34, a: 0.46, b: 0.28 };

/// Pierres alternées, longues et courtes, d'un côté de l'arête `x` (`cote` : 1 vers la droite).
pub fn harpe(m: &mut Trousse, x: f32, z: P2, fi: Fini, cote: f32, g: &Harpe) {
    let n = ((z[1] - z[0]) / g.h).round().max(1.0) as usize;
    let e = (z[1] - z[0]) / n as f32;
    for k in 0..n {
        let l = (if k % 2 == 0 { g.a } else { g.b }) * m.alea.entre(0.92, 1.08);
        let c = fi.fonce(m.alea.entre(0.88, 1.08));
        let za = z[0] + e * k as f32;
        let xs = if cote > 0.0 { [x, x + l] } else { [x - l, x] };
        m.boite(xs, [-g.s, 0.0], [za + 0.006, za + e - 0.006], c, "Y");
    }
}

/// Chaînes harpées aux coins saillants de l'emprise, sauf ceux que `sauf` écarte (rang du coin).
pub fn chainage(m: &mut Trousse, p: &[P2], z: P2, fi: Fini, g: &Harpe, sauf: impl Fn(usize) -> bool) {
    let n = p.len();
    for i in 0..n {
        let (a, b, c) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
        let tourne = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        if tourne <= 0.2 * dist(a, b) * dist(b, c) || sauf(i) {
            continue;
        }
        // Mêmes tirages des deux côtés : une pierre d'angle garde sa teinte en tournant.
        let tirages = m.alea.clone();
        m.sur(a, b, |m, l| harpe(m, l + g.s, z, fi, -1.0, g));
        m.alea = tirages;
        m.sur(b, c, |m, _| harpe(m, -g.s, z, fi, 1.0, &Harpe { a: g.b, b: g.a, ..*g }));
    }
}

/// Arc appareillé : claveaux alternés en éventail, larges de `l`, saillants de `s`.
#[derive(Debug, Clone, Copy)]
pub struct Claveaux {
    /// Teintes alternées.
    pub c: [Fini; 2],
    /// Clef, plus haute et plus saillante.
    pub clef: Option<Fini>,
    /// Hauteur des claveaux.
    pub l: f32,
    /// Saillie.
    pub s: f32,
    /// Nombre, impair.
    pub n: usize,
}

/// Pose des claveaux au-dessus d'une ouverture droite ou en arc.
pub fn claveaux(m: &mut Trousse, o: &Ouv, k: &Claveaux) {
    let (c, w, f) = (o.centre(), o.largeur(), o.fleche);
    let r = if f > 0.0 { (w * w / 4.0 + f * f) / (2.0 * f) } else { w * 1.1 };
    let zc = if f > 0.0 { o.z1 - r } else { o.z1 - (r * r - w * w / 4.0).sqrt() };
    let a = (w / 2.0 / r).min(1.0).asin();
    let a = if f > w / 2.0 + 1e-4 { PI - a } else { a };
    let point = |t: f32, e: f32| -> P2 {
        if f > 0.0 {
            [c + (r + e) * t.sin(), zc + (r + e) * t.cos()]
        } else {
            [c + (o.z1 - zc + e) * t.tan(), o.z1 + e]
        }
    };
    for i in 0..k.n {
        let t = |i: usize| -a + 2.0 * a * i as f32 / k.n as f32;
        let milieu = k.clef.filter(|_| i == k.n / 2);
        let (l, y) =
            (if milieu.is_some() { k.l * 1.25 } else { k.l }, -k.s - if milieu.is_some() { 0.03 } else { 0.0 });
        let (p0, p1, p2, p3) = (point(t(i), 0.0), point(t(i + 1), 0.0), point(t(i + 1), l), point(t(i), l));
        let fi = milieu.unwrap_or(k.c[usize::from(i % 2 == 0)]);
        m.plaque(&[p0, p1, p2, p3], y, fi);
        m.poly(&[[p3[0], y, p3[1]], [p2[0], y, p2[1]], [p2[0], 0.0, p2[1]], [p3[0], 0.0, p3[1]]], fi);
        if milieu.is_some() {
            m.poly(&[[p1[0], y, p1[1]], [p1[0], 0.0, p1[1]], [p2[0], 0.0, p2[1]], [p2[0], y, p2[1]]], fi);
            m.poly(&[[p3[0], y, p3[1]], [p3[0], 0.0, p3[1]], [p0[0], 0.0, p0[1]], [p0[0], y, p0[1]]], fi);
        }
    }
}

/// Porte : planches ou panneaux, vitrée ou non, imposte au-dessus.
#[derive(Debug, Clone, Copy)]
pub struct Porte {
    /// Teinte.
    pub c: u32,
    /// À planches, sinon à panneaux.
    pub planches: bool,
    /// Hauteur de l'imposte vitrée.
    pub imposte: f32,
    /// Panneau du haut vitré.
    pub vitree: bool,
    /// Deux vantaux.
    pub double: bool,
    /// Matière des panneaux.
    pub mat: Mat,
}

/// Porte pleine à panneaux.
pub const PORTE: Porte =
    Porte { c: 0x4a3628, planches: false, imposte: 0.0, vitree: false, double: false, mat: Mat::Uni };

impl Porte {
    /// Porte pleine d'une teinte.
    pub const fn new(c: u32) -> Porte {
        Porte { c, ..PORTE }
    }

    /// Porte de planches d'une teinte.
    pub const fn planches(c: u32) -> Porte {
        Porte { c, planches: true, ..PORTE }
    }

    /// Garniture d'une ouverture.
    pub fn pose(self) -> Garniture {
        Box::new(move |m, o| porte(m, o, &self))
    }
}

fn porte(m: &mut Trousse, o: &Ouv, p: &Porte) {
    let y = o.prof - 0.02;
    let c = fini(p.mat, p.c);
    let clair = fini(Mat::Uni, p.c).fonce(1.1);
    let r = cadre(m, &o.contour(), 0.07, y - 0.06, clair);
    let mut zi = o.z1 - o.fleche - p.imposte;
    if p.imposte > 0.0 || o.fleche > 0.0 {
        m.plaque(&r, y, if m.soufflees { noir() } else { vitre() });
        m.boite([o.s0 + 0.06, o.s1 - 0.06], [y - 0.06, y], [zi - 0.04, zi + 0.04], clair, "Y");
        let n = if o.largeur() > 1.3 { 4 } else { 3 };
        for k in 1..n {
            let x = o.s0 + o.largeur() * k as f32 / n as f32;
            m.boite([x - 0.015, x + 0.015], [y - 0.03, y], [zi, hauteur(&o.haut, x) - 0.06], clair, "YzZ");
        }
    } else {
        zi = o.z1 - 0.07;
    }
    let n = if p.double { 2 } else { 1 };
    let w = (o.largeur() - 0.14) / n as f32;
    for k in 0..n {
        let x = [o.s0 + 0.07 + k as f32 * w, o.s0 + 0.07 + (k + 1) as f32 * w];
        if p.planches {
            m.carre(x, y - 0.03, [o.z0, zi], fini(Mat::PlanchesPeintes, p.c));
            for z in [o.z0 + 0.35, zi - 0.35] {
                let ferrure = fini(Mat::Uni, 0x23211f);
                m.boite([x[0] + 0.02, x[0] + w * 0.8], [y - 0.045, y - 0.03], [z - 0.025, z + 0.025], ferrure, "Y");
            }
            continue;
        }
        m.carre(x, y - 0.02, [o.z0, zi], c.fonce(0.8));
        let e = (w * 0.17).min(0.13);
        let h = zi - o.z0;
        for b in [[x[0], x[0] + e], [x[1] - e, x[1]]] {
            m.boite(b, [y - 0.05, y - 0.02], [o.z0, zi], c, "YzZ");
        }
        for [a, b] in [[0.0, 0.12], [0.36, 0.43], [0.93, 1.0]] {
            m.boite([x[0] + e, x[1] - e], [y - 0.05, y - 0.02], [o.z0 + a * h, o.z0 + b * h], c, "Y");
        }
        if p.vitree {
            let v = if m.soufflees { noir() } else { vitre() };
            m.carre([x[0] + e, x[1] - e], y - 0.03, [o.z0 + 0.43 * h, o.z0 + 0.93 * h], v);
        }
    }
    let x = o.s0 + 0.07 + w;
    let poignee = fini(Mat::Uni, 0xa58a4a);
    m.boite([x - 0.12, x - 0.08], [y - 0.12, y - 0.05], [o.z0 + 0.98, o.z0 + 1.1], poignee, "");
}

/// Perron de `n` marches devant le mur, hautes de `h`, profondes de `g`, la dernière à `z1`.
pub fn marches(m: &mut Trousse, x: P2, y: f32, (n, h, g): (usize, f32, f32), z1: f32, fi: Fini) {
    for k in 0..n {
        let d = 0.12 * (n - 1 - k) as f32;
        let z = z1 - h * (n - 1 - k) as f32;
        m.boite([x[0] - d, x[1] + d], [y - g * (n - k) as f32, y], [z - h, z], fi, "Yz");
    }
}

/// Garde-corps ajouré.
#[derive(Debug, Clone, Copy)]
pub struct Garde {
    /// Matière et teinte du panneau.
    pub fi: Fini,
    /// Hauteur.
    pub h: f32,
    /// Largeur d'un motif.
    pub motif: f32,
    /// Longueur des retours vers le mur.
    pub retours: f32,
    /// Lisse au-dessus.
    pub main: bool,
}

impl Garde {
    /// Fer forgé noir.
    pub fn fer(h: f32) -> Garde {
        Garde { fi: fini(Mat::Ferronnerie, 0x1c1d1f), h, motif: 0.5, retours: 0.0, main: true }
    }

    /// Barreaux droits d'une teinte.
    pub fn barreaux(h: f32, c: u32) -> Garde {
        Garde { fi: fini(Mat::Barreaux, c), ..Garde::fer(h) }
    }

    /// Le même, avec des retours vers le mur.
    pub fn retours(self, r: f32) -> Garde {
        Garde { retours: r, ..self }
    }

    /// Pose de `x[0]` à `x[1]` dans le plan `y`, au-dessus de `z`.
    pub fn pose(&self, m: &mut Trousse, x: P2, y: f32, z: f32) {
        let mut pan = |a: P2, b: P2| {
            let n = (dist(a, b) / self.motif).round().max(1.0);
            m.voile(a, b, [z, z + self.h], n, self.fi);
        };
        pan([x[0], y], [x[1], y]);
        if self.retours > 0.0 {
            pan([x[0], y + self.retours], [x[0], y]);
            pan([x[1], y], [x[1], y + self.retours]);
        }
        if self.main {
            let t = [z + self.h - 0.02, z + self.h + 0.03];
            m.boite([x[0] - 0.02, x[1] + 0.02], [y - 0.03, y + 0.03], t, self.fi.en(Mat::Uni), "");
        }
    }
}

/// Boutique en applique : soubassement, vitrines, bandeau d'enseigne, store banne de teinte `store`.
pub fn devanture(m: &mut Trousse, o: &Ouv, (nom, teinte, store): (Texte, u32, Option<u32>)) {
    let (x0, x1, z, zt) = (o.s0, o.s1, o.z0, o.z1);
    let t = fini(Mat::Uni, teinte);
    m.carre([x0, x1], 0.3, [z, zt], if m.soufflees { noir() } else { vitre() });
    let n = ((x1 - x0) / 1.35).round().max(2.0) as usize;
    let w = (x1 - x0) / n as f32;
    let porte = m.alea.entier(n);
    for k in 0..=n {
        let x = x0 + k as f32 * w;
        m.boite([x0.max(x - 0.06), x1.min(x + 0.06)], [0.12, 0.3], [z, zt - 0.6], t, "YzZ");
    }
    for k in 0..n {
        let (a, b) = (x0 + k as f32 * w + 0.06, x0 + (k + 1) as f32 * w - 0.06);
        if k == porte {
            m.boite([a, b], [0.2, 0.3], [z, z + 0.25], t.fonce(0.8), "Yz");
            let p = [a + (b - a) * 0.08, a + (b - a) * 0.12];
            m.boite(p, [0.16, 0.22], [z + 0.9, z + 1.25], fini(Mat::Uni, 0xa58a4a), "");
        } else {
            m.boite([a, b], [0.14, 0.3], [z, z + 0.62], t, "Yz");
            m.boite([a + 0.1, b - 0.1], [0.12, 0.14], [z + 0.12, z + 0.5], t.fonce(1.25), "Y");
        }
        m.boite([a, b], [0.18, 0.3], [zt - 1.0, zt - 0.95], t, "Y");
        if m.alea.chance(0.22) && k != porte {
            m.carre([a, b], 0.27, [z + 0.6, zt - 0.95], fini(Mat::Rideau, 0x8b8f90));
        }
    }
    m.boite([x0 - 0.12, x1 + 0.12], [-0.14, 0.3], [zt - 0.62, zt], t, "Y");
    m.boite([x0 - 0.16, x1 + 0.16], [-0.22, 0.0], [zt, zt + 0.09], t.fonce(1.2), "Y");
    for x in [x0 - 0.12, x1 - 0.06] {
        m.boite([x, x + 0.18], [-0.1, 0.0], [z, zt - 0.62], t, "YZ");
    }
    // Lettres réduites si le bandeau est trop court pour elles.
    let h = 0.3f32.min((x1 - x0) * 0.86 / nom.allonge);
    m.enseigne((x0 + x1) / 2.0, -0.15, [zt - 0.32 - h / 2.0, h], nom, 0xdcc48a);
    if let Some(c) = store {
        banne(m, [x0 + 0.1, x1 - 0.1], zt - 0.66, c);
    }
}

/// Store banne à rayures, lambrequin froissé.
fn banne(m: &mut Trousse, [a, b]: P2, z: f32, teinte: u32) {
    let d = 1.25;
    let k = (((b - a) / 0.32) as usize).max(2);
    m.sale = Some(0.0);
    for i in 0..k {
        let (u, v) = (a + (b - a) * i as f32 / k as f32, a + (b - a) * (i + 1) as f32 / k as f32);
        let c = fini(Mat::EnduitUse, if i % 2 == 0 { teinte } else { 0xd9d2c0 });
        let f = 0.05 * (i as f32 * 0.7).sin();
        m.deux_faces(&[[u, -d, z - 0.62], [v, -d, z - 0.62], [v, -0.12, z], [u, -0.12, z]], c, c.fonce(0.7));
        m.plaque(&[[u, z - 0.84 + f], [v, z - 0.84 - f], [v, z - 0.62], [u, z - 0.62]], -d, c);
    }
    m.sale = None;
    for x in [a + 0.05, b - 0.05] {
        m.tube([x, -0.05, z - 0.75], [x, -d + 0.03, z - 0.62], [0.015, 0.015], fini(Mat::Uni, 0x3a3a3a), 4);
    }
}

/// Soubassement en saillie de `s`, de `z[0]` à `z[1]`, interrompu aux ouvertures.
pub fn socle(m: &mut Trousse, l: f32, ouvs: &[Ouv], z: P2, s: f32, fi: Fini) {
    let mut pieces = vec![[-s, l + s, z[0], z[1]]];
    for o in ouvs.iter().filter(|o| o.z0 < z[1]) {
        pieces = pieces
            .into_iter()
            .flat_map(|[a, b, u, v]| {
                if a >= o.s1 || b <= o.s0 {
                    return vec![[a, b, u, v]];
                }
                let (g, d) = (a.max(o.s0), b.min(o.s1));
                vec![[a, b.min(o.s0), u, v], [a.max(o.s1), b, u, v], [g, d, u, o.z0], [g, d, o.z1, v]]
            })
            .filter(|p| p[1] - p[0] > 0.01 && p[3] - p[2] > 0.01)
            .collect();
    }
    for [a, b, u, v] in pieces {
        m.boite([a, b], [-s, 0.0], [u, v], fi, "Y");
    }
}

/// Lit horizontal saillant, de `z[0]` à `z[1]`, interrompu aux ouvertures qu'il croise.
pub fn lit(m: &mut Trousse, x: P2, ouvs: &[Ouv], z: P2, s: f32, fi: Fini) {
    let mut segs = vec![x];
    for o in ouvs.iter().filter(|o| o.z0 < z[1] && z[0] < o.z1 + 0.3) {
        segs = segs
            .into_iter()
            .flat_map(|[a, b]| [[a, b.min(o.s0 - 0.02)], [a.max(o.s1 + 0.02), b]])
            .filter(|s| s[1] - s[0] > 0.04)
            .collect();
    }
    for seg in segs {
        m.boite(seg, [-s, 0.0], z, fi, "Y");
    }
}

#[cfg(test)]
mod tests {
    use super::super::trousse::tests::surface;
    use super::*;

    #[test]
    fn mur_perce() {
        let mut m = Trousse::new(1);
        let o = [Ouv::axe(2.0, 0.5, 1.0, 2.0), Ouv::axe(5.0, 0.5, 0.0, 2.0).prof(0.3)];
        pan(&mut m, &Pan::droit(8.0, -1.0, 3.0, fini(Mat::Enduit, 0xffffff)), &o);
        let face: f32 = 8.0 * 4.0 - 1.0 - 2.0;
        // Mur, plus les embrasures : 4 m de tour sur 20 cm, 6 m sur 30 cm.
        assert!((surface(&m.plein) - (face + 0.8 + 1.8)).abs() < 1e-2, "{}", surface(&m.plein));
        // Le mur regarde dehors, les embrasures le milieu de leur ouverture.
        for (p, n) in m.plein.positions.iter().zip(&m.plein.normales) {
            if n[1].abs() > 0.5 {
                assert!(n[1] < 0.0);
            } else {
                let c = if p[0] < 3.5 { [2.0, 1.5] } else { [5.0, 1.0] };
                assert!(n[0] * (c[0] - p[0]) + n[2] * (c[1] - p[2]) > 0.0, "{p:?} {n:?}");
            }
        }
    }

    #[test]
    fn pignon_et_arc() {
        let mut m = Trousse::new(1);
        let haut = vec![[0.0, 3.0], [4.0, 6.0], [8.0, 3.0]];
        let o = [Ouv::axe(4.0, 1.0, 0.0, 3.0).arc(1.0, 16)];
        pan(&mut m, &Pan::sous(haut, 0.0, fini(Mat::Taille, 0xffffff)), &o);
        let dedans = 2.0 * 2.0 + PI / 2.0;
        let mur: f32 = m
            .plein
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| t.iter().all(|k| m.plein.positions[*k as usize][1].abs() < 1e-4))
            .map(|t| {
                let [a, b, c] = t.map(|k| m.plein.positions[k as usize]);
                ((b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0])) / 2.0
            })
            .sum();
        assert!((mur - (24.0 + 12.0 - dedans)).abs() < 0.05, "{mur}");
    }

    #[test]
    fn contours() {
        for o in [
            Ouv::axe(0.0, 1.0, 0.0, 3.0),
            Ouv::axe(0.0, 1.0, 0.0, 3.0).arc(0.4, 8),
            Ouv::axe(0.0, 1.0, 0.0, 3.0).arc(1.0, 8),
            Ouv::axe(0.0, 1.0, 0.0, 4.0).ogive(1.6, 8),
            Ouv::axe(0.0, 1.0, 1.0, 3.0).rond(8),
        ] {
            let q = o.contour();
            assert!(super::super::trousse::aire(&q) > 0.0, "sens direct vu de la rue");
            assert!(o.haut.iter().all(|p| p[1] <= o.z1 + 1e-3 && p[0] >= -1.0 - 1e-3 && p[0] <= 1.0 + 1e-3));
            assert!((hauteur(&o.haut, 0.0) - o.z1).abs() < 1e-3);
        }
    }

    #[test]
    fn travees_entieres() {
        assert!(travees(1.2, 3.0, 1.0, 1.0).is_empty());
        assert_eq!(travees(2.4, 3.0, 1.0, 1.0), vec![1.2]);
        let t = travees(12.0, 2.75, 1.1, 1.0);
        assert!(t.len() >= 4 && (t[0] + t[t.len() - 1] - 12.0).abs() < 1e-3, "réparties");
        assert!(t.windows(2).all(|w| (w[1] - w[0] - 2.75).abs() < 0.7));
    }

    #[test]
    fn garnitures_sans_triangle_a_l_envers() {
        let mut m = Trousse::new(3);
        let ouvs = vec![
            Ouv::axe(2.0, 0.5, 1.0, 2.4).arc(0.15, 6).avec(FEN.pose()),
            Ouv::axe(4.0, 0.5, 1.0, 2.4).avec(FEN.en(Etat::Planches).pose()),
            Ouv::axe(6.0, 0.5, 1.0, 2.4).avec(FEN.en(Etat::Muree).pose()),
            Ouv::axe(8.0, 0.6, 0.0, 2.6).avec(Porte { imposte: 0.4, vitree: true, ..PORTE }.pose()),
            Ouv::axe(10.0, 0.6, 0.0, 2.6).avec(roulant(FEN, 0xd8d8d2)),
        ];
        pan(&mut m, &Pan::droit(12.0, -1.0, 3.0, fini(Mat::Enduit, 0xffffff)), &ouvs);
        for o in &ouvs {
            let p = fini(Mat::Taille, 0xffffff);
            encadrement(&mut m, o, p, [0.16, 0.03], Some(p));
            claveaux(&mut m, o, &Claveaux { c: [p, p], clef: Some(p), l: 0.25, s: 0.03, n: 9 });
            volets(&mut m, o, p, false, true);
            appui(&mut m, o, p, [0.07, 0.07, 0.08]);
        }
        socle(&mut m, 12.0, &ouvs, [-1.0, 0.5], 0.04, fini(Mat::Taille, 0xffffff));
        surface(&m.plein);
        surface(&m.ajoure);
    }
}
