//! Un bâtiment de la BD TOPO ramené à ce qu'il faut pour le dessiner (B-02) : emprise simplifiée
//! dans son repère (façade en -y, celle de la porte), corps en rectangles, murs mitoyens, toit.
//!
//! Tout se déduit de la tile : le même bâtiment a toujours la même forme, de près
//! (`batiments::detail`) comme de loin (`batiments::batiment`).

use std::f32::consts::FRAC_PI_2;

use beta1_common::affichage::Style;

use super::toits::{Aile, Croupe, Rect, Toiture};
use super::trousse::{P2, P3, aire, aretes, decaler_par, dedans, dist};
use crate::relief::Sol;

/// Écart toléré en simplifiant une emprise (m).
const TOLERANCE: f32 = 0.22;
/// Distance de recherche d'un mitoyen devant un mur (m).
const ACCOLE: f32 = 0.5;
/// Au-delà de ce nombre de lignes d'une emprise d'équerre, on ne la découpe plus en corps.
const LIGNES_MAX: usize = 18;
/// Largeur (m) sous laquelle un redent de façade n'est pas un corps à lui seul.
const MINCE: f32 = 0.8;
/// Profondeur (m) et descente du pan (m) au-delà desquelles une avancée a son propre toit.
const AVANCEE: P2 = [1.6, 0.45];
/// Écart d'un sommet à son emprise redressée, loin de tout mitoyen (m).
const ECART: f32 = 0.8;
/// Côté trop court pour dire si une emprise est d'équerre (m).
const COURT: f32 = 1.5;

/// Bâtiment voisin : emprise et altitude de sa gouttière, repère de la tile.
#[derive(Debug, Clone)]
pub struct Voisin {
    /// Contour extérieur.
    pub p: Vec<P2>,
    /// Altitude du haut de ses murs.
    pub z: f32,
}

/// Côté de l'emprise vu de la façade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// Façade.
    Avant,
    /// Arrière.
    Arriere,
    /// À gauche.
    Gauche,
    /// À droite.
    Droite,
}

/// Un côté de l'emprise.
#[derive(Debug, Clone, Copy)]
pub struct Cote {
    /// Rang.
    pub i: usize,
    /// De.
    pub a: P2,
    /// Vers (extérieur à droite).
    pub b: P2,
    /// Longueur.
    pub l: f32,
    /// Orientation.
    pub face: Face,
    /// Hauteur cachée par un mitoyen (m au-dessus du rez-de-chaussée) ; 0 : libre.
    pub aveugle: f32,
}

impl Cote {
    /// Côté sans mitoyen.
    pub fn libre(&self) -> bool {
        self.aveugle <= 0.0
    }

    /// Façade, ou arrière.
    pub fn long(&self) -> bool {
        matches!(self.face, Face::Avant | Face::Arriere)
    }
}

/// Bâtiment prêt à dessiner, dans son repère : façade en -y, centre de l'emprise à l'origine,
/// z = 0 au rez-de-chaussée.
pub struct Corps<'a> {
    /// Emprise, sens direct.
    pub p: Vec<P2>,
    /// Cours intérieures, sens direct.
    pub trous: Vec<Vec<P2>>,
    /// Bornes en x.
    pub x: P2,
    /// Bornes en y.
    pub y: P2,
    /// Hauteur à la gouttière.
    pub h: f32,
    /// Hauteur du toit, si la BD TOPO la donne.
    pub dz: Option<f32>,
    /// Niveaux, rez-de-chaussée compris.
    pub niveaux: usize,
    /// Matériau principal des murs, puis de la toiture (codes `MURS` et `TOITS`).
    pub materiaux: (u8, u8),
    /// Second matériau des murs (façade en pierre, cour en brique), 0 s'il n'y en a pas.
    pub second: u8,
    /// Bas des murs, sous le sol le plus bas.
    pub fond: f32,
    /// Côté et abscisse de la porte.
    pub porte: Option<(usize, f32)>,
    /// Style régional.
    pub style: &'a Style,
    /// Graine du bâtiment.
    pub graine: u64,
    /// Emprise d'équerre : ses côtés suivent les axes.
    pub droit: bool,
    /// Hauteur cachée de chaque côté.
    aveugles: Vec<f32>,
    /// Origine (repère de la tile) et cap.
    pub origine: P3,
    /// Cap : angle de l'axe x dans la tile.
    pub ang: f32,
    sol: &'a Sol,
}

/// Ce que la tile dit d'un bâtiment, hauteurs déjà complétées.
#[derive(Debug, Clone, Copy)]
pub struct Releve<'a> {
    /// Contour extérieur, puis cours.
    pub anneaux: &'a [Vec<P2>],
    /// Porte (repère de la tile).
    pub porte: Option<P2>,
    /// Hauteur à la gouttière.
    pub h: f32,
    /// Hauteur du toit.
    pub dz: Option<f32>,
    /// Niveaux.
    pub niveaux: Option<u32>,
    /// Matériaux (murs, toit).
    pub materiaux: (u8, u8),
    /// Second matériau des murs.
    pub second: u8,
    /// Altitude du sol le plus bas, et du rez-de-chaussée.
    pub sols: P2,
    /// Graine.
    pub graine: u64,
}

impl<'a> Corps<'a> {
    /// Prépare un bâtiment ; `None` si son emprise est dégénérée.
    pub fn new(r: &Releve<'_>, voisins: &[Voisin], sol: &'a Sol, style: &'a Style) -> Option<Corps<'a>> {
        let mut p = simplifier(r.anneaux.first()?, TOLERANCE);
        if p.len() < 3 || aire(&p).abs() < 1.0 {
            return None;
        }
        if aire(&p) < 0.0 {
            p.reverse();
        }
        // Façade : le côté de la porte ; à défaut, le plus long côté libre.
        let n = p.len();
        let cote = |i: usize| (p[i], p[(i + 1) % n]);
        let score = |i: usize| {
            let (a, b) = cote(i);
            match r.porte {
                Some(q) => -distance(q, a, b),
                None => dist(a, b) * if cache(voisins, a, b).is_some() { 0.1 } else { 1.0 },
            }
        };
        let f = (0..n).max_by(|i, j| score(*i).total_cmp(&score(*j)))?;
        let (a, b) = cote(f);
        let ang = (b[1] - a[1]).atan2(b[0] - a[0]);
        let colle: Vec<bool> = aretes(&p).map(|(a, b)| cache(voisins, a, b).is_some()).collect();
        let equerre = equerre(&p, ang, &colle);
        let droit = equerre.is_some();
        let (ang, mut p) = equerre.unwrap_or_else(|| (ang, tourner(&p, -ang)));
        let borne = |k: usize| {
            let v = p.iter().map(|q| q[k]);
            [v.clone().fold(f32::MAX, f32::min), v.fold(f32::MIN, f32::max)]
        };
        let (x, y) = (borne(0), borne(1));
        let o = [(x[0] + x[1]) / 2.0, (y[0] + y[1]) / 2.0];
        for q in &mut p {
            *q = [q[0] - o[0], q[1] - o[1]];
        }
        let (s1, c1) = ang.sin_cos();
        let [bas, rdc] = r.sols;
        let mut corps = Corps {
            trous: Vec::new(),
            x: [x[0] - o[0], x[1] - o[0]],
            y: [y[0] - o[1], y[1] - o[1]],
            h: r.h,
            dz: r.dz,
            niveaux: r.niveaux.map_or_else(|| (r.h / 2.9).round().max(1.0) as usize, |n| n.max(1) as usize),
            materiaux: r.materiaux,
            second: r.second,
            fond: bas - rdc - 1.5,
            porte: None,
            style,
            graine: r.graine,
            droit,
            aveugles: Vec::new(),
            origine: [o[0] * c1 - o[1] * s1, o[0] * s1 + o[1] * c1, rdc],
            ang,
            sol,
            p,
        };
        corps.trous = r
            .anneaux
            .iter()
            .skip(1)
            .map(|t| simplifier(t, TOLERANCE).iter().map(|q| corps.local(*q)).collect::<Vec<P2>>())
            .filter(|t| t.len() >= 3 && aire(t).abs() > 1.0)
            .map(|mut t| {
                if aire(&t) < 0.0 {
                    t.reverse();
                }
                t
            })
            .collect();
        corps.aveugles = aretes(&corps.p)
            .map(|(a, b)| cache(voisins, corps.monde(a), corps.monde(b)).map_or(0.0, |z| (z - rdc).max(0.0)))
            .collect();
        corps.porte = r.porte.map(|q| {
            let q = corps.local(q);
            let i = (0..corps.p.len())
                .min_by(|i, j| {
                    let d = |i: usize| distance(q, corps.p[i], corps.p[(i + 1) % corps.p.len()]);
                    d(*i).total_cmp(&d(*j))
                })
                .unwrap_or(0);
            let (a, b) = (corps.p[i], corps.p[(i + 1) % corps.p.len()]);
            let l = dist(a, b).max(1e-3);
            (i, (((q[0] - a[0]) * (b[0] - a[0]) + (q[1] - a[1]) * (b[1] - a[1])) / l).clamp(0.0, l))
        });
        Some(corps)
    }

    /// Point de la tile dans le repère du bâtiment.
    pub fn local(&self, q: P2) -> P2 {
        let (s, c) = self.ang.sin_cos();
        let d = [q[0] - self.origine[0], q[1] - self.origine[1]];
        [d[0] * c + d[1] * s, -d[0] * s + d[1] * c]
    }

    /// Point du bâtiment dans le repère de la tile.
    pub fn monde(&self, q: P2) -> P2 {
        let (s, c) = self.ang.sin_cos();
        [self.origine[0] + q[0] * c - q[1] * s, self.origine[1] + q[0] * s + q[1] * c]
    }

    /// Altitude du sol, depuis le rez-de-chaussée.
    pub fn sol(&self, q: P2) -> f32 {
        self.sol.altitude(self.monde(q)) - self.origine[2]
    }

    /// Longueur de la façade à l'arrière-plan : largeur de l'emprise.
    pub fn largeur(&self) -> f32 {
        self.x[1] - self.x[0]
    }

    /// Profondeur de l'emprise.
    pub fn profondeur(&self) -> f32 {
        self.y[1] - self.y[0]
    }

    /// Aire de l'emprise.
    pub fn surface(&self) -> f32 {
        aire(&self.p) - self.trous.iter().map(|t| aire(t)).sum::<f32>()
    }

    /// Côtés de l'emprise.
    pub fn cotes(&self) -> Vec<Cote> {
        aretes(&self.p)
            .enumerate()
            .map(|(i, (a, b))| {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let face = match (dx.abs() > dy.abs(), dx > 0.0, dy > 0.0) {
                    (true, true, _) => Face::Avant,
                    (true, false, _) => Face::Arriere,
                    (false, _, true) => Face::Droite,
                    (false, _, false) => Face::Gauche,
                };
                Cote { i, a, b, l: dist(a, b), face, aveugle: self.aveugles.get(i).copied().unwrap_or(0.0) }
            })
            .collect()
    }

    /// Côté de la façade : celui de la porte, sinon le plus long côté avant.
    pub fn facade(&self) -> Option<Cote> {
        let c = self.cotes();
        if let Some((i, _)) = self.porte {
            return c.get(i).copied();
        }
        c.into_iter().filter(|c| c.face == Face::Avant).max_by(|a, b| a.l.total_cmp(&b.l))
    }

    /// Abscisse de la porte sur un côté, si elle y est.
    pub fn porte_sur(&self, c: &Cote) -> Option<f32> {
        match self.porte {
            Some((i, s)) => (i == c.i).then_some(s),
            None => self.facade().filter(|f| f.i == c.i).map(|f| f.l / 2.0),
        }
    }

    /// Hauteur du mitoyen contre le segment `a`–`b` (sens direct du bâtiment), 0 s'il est libre.
    fn accole(&self, a: P2, b: P2) -> f32 {
        let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        self.cotes().iter().find(|c| distance(m, c.a, c.b) < 0.3 && c.aveugle > 0.0).map_or(0.0, |c| c.aveugle)
    }

    /// Le milieu de `a`–`b` est sur le pourtour, et non contre un autre corps du bâtiment.
    fn dehors(&self, a: P2, b: P2) -> bool {
        let m = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        aretes(&self.p).any(|(p, q)| distance(m, p, q) < 0.3)
    }

    /// Corps rectangulaires d'une emprise d'équerre, le plus grand d'abord ; vide si elle ne l'est
    /// pas, ou si elle est trop découpée.
    pub fn rectangles(&self) -> Vec<[P2; 2]> {
        if self.droit && self.trous.is_empty() { rectangles(&self.p) } else { Vec::new() }
    }
}

/// Sens du faîtage du corps principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sens {
    /// Le long du plus grand côté.
    Long,
    /// Parallèle à la façade.
    Facade,
    /// Perpendiculaire à la façade : pignon sur rue.
    Pignon,
}

/// Parti d'un toit à pans.
#[derive(Debug, Clone, Copy)]
pub struct Parti {
    /// Pente quand la hauteur du toit est inconnue.
    pub pente: f32,
    /// Pentes extrêmes admises.
    pub bornes: P2,
    /// Croupes aux deux bouts : part de la hauteur, recul en part de la demi-largeur.
    pub croupe: Option<P2>,
    /// Débord de l'égout.
    pub deb: f32,
    /// Débord du pignon.
    pub debp: f32,
    /// Sens du faîtage.
    pub sens: Sens,
}

/// Toit à deux pans ordinaire.
pub const PARTI: Parti =
    Parti { pente: 0.75, bornes: [0.15, 1.6], croupe: None, deb: 0.35, debp: 0.15, sens: Sens::Long };

impl Corps<'_> {
    /// Toit à pans de toute l'emprise, selon `parti`, égout à l'altitude `z0`.
    pub fn toiture(&self, z0: f32, parti: &Parti) -> Toiture {
        let mut r = self.rectangles();
        let Some(&grand) = r.first() else {
            return self.toiture_irreguliere(z0, parti);
        };
        let pan = self.aile(grand, z0, parti, &[]);
        r.retain(|q| *q == grand || !avancee(q, &grand, &pan, parti.croupe.is_some()));
        // Redents de façade trop minces pour un corps à eux : le pan voisin descend jusque-là.
        let couvert = |p: &P2| r.iter().any(|q| (0..2).all(|k| q[k][0] - 0.02 < p[k] && p[k] < q[k][1] + 0.02));
        let redents: Vec<P2> = self.p.iter().copied().filter(|p| !couvert(p)).collect();
        let mut ailes = vec![self.aile(r[0], z0, parti, &redents)];
        let mut poses = vec![r[0]];
        let mut reste: Vec<[P2; 2]> = r[1..].to_vec();
        // Chaque corps s'appuie sur celui dont il partage le plus long côté.
        while !reste.is_empty() {
            let mut mieux: Option<(f32, usize, usize)> = None;
            for (i, q) in reste.iter().enumerate() {
                for (j, p) in poses.iter().enumerate() {
                    let l = contact(q, p).map_or(0.0, |c| c.1);
                    if l > mieux.map_or(0.05, |m| m.0) {
                        mieux = Some((l, i, j));
                    }
                }
            }
            let Some((_, i, j)) = mieux else { break };
            let q = reste.remove(i);
            // Un appentis ne porte pas d'autre toit : c'est le corps principal qui en borne la hauteur.
            let mere = if ailes[j].plans.len() > 1 { j } else { 0 };
            ailes.push(self.aile_accolee((q, &poses[j]), z0, &ailes[mere], parti, &redents));
            poses.push(q);
        }
        Toiture { ailes, decoupe: Vec::new(), z0 }
    }

    /// Débords des quatre côtés d'un rectangle : nuls contre un voisin ou un autre corps, assez
    /// grands pour couvrir les `redents` qui dépassent du côté.
    fn debords(&self, r: &Rect, deb: f32, debp: f32, redents: &[P2]) -> [f32; 4] {
        let c = r.coins();
        [0, 1, 2, 3].map(|k| {
            let (a, b) = (c[k], c[(k + 1) % 4]);
            let d = if k % 2 == 0 { deb } else { debp };
            let l = dist(a, b).max(1e-3);
            let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
            let depasse = redents.iter().filter_map(|p| {
                let v = [p[0] - a[0], p[1] - a[1]];
                let (long, dehors) = (v[0] * u[0] + v[1] * u[1], v[0] * u[1] - v[1] * u[0]);
                (-0.05 < long && long < l + 0.05 && 0.0 < dehors && dehors < AVANCEE[0] + 0.05).then_some(dehors)
            });
            let depasse = depasse.fold(0.0, f32::max);
            if depasse > 0.0 {
                d.max(depasse + d.min(0.25))
            } else if self.accole(a, b) > 0.0 || !self.dehors(a, b) {
                0.0
            } else {
                d
            }
        })
    }

    /// Hauteur du toit pour une demi-largeur : la BD TOPO, bornée, sinon la pente du parti.
    fn monte(&self, w: f32, parti: &Parti) -> f32 {
        self.dz.map_or(w * parti.pente, |d| d.clamp(w * parti.bornes[0], w * parti.bornes[1]))
    }

    fn aile(&self, [x, y]: [P2; 2], z0: f32, parti: &Parti, redents: &[P2]) -> Aile {
        let r = Rect::droit(x, y);
        let long = r.l >= r.w * 0.98;
        let r = match parti.sens {
            Sens::Facade => r,
            Sens::Pignon => r.tourne(),
            Sens::Long if long => r,
            Sens::Long => r.tourne(),
        };
        let deb = self.debords(&r, parti.deb, parti.debp, redents);
        let croupe = |k: usize| {
            parti
                .croupe
                .filter(|_| deb[k] > 0.0 || parti.debp <= 0.0)
                .map(|[f, l]| Croupe { depart: f, recul: (l * r.w).min(r.l * 0.9) })
        };
        let bouts = [croupe(1), croupe(3)];
        // Sous une croupe entière, le débord est celui d'un égout.
        let sous = |k: usize, b: Option<Croupe>| {
            if b.is_some_and(|b| b.depart <= 0.0) { deb[k].max(parti.deb) } else { deb[k] }
        };
        let deb = [deb[0], sous(1, bouts[0]), deb[2], sous(3, bouts[1])];
        Aile::pans(r, z0, self.monte(r.w, parti), bouts, deb)
    }

    /// Aile d'un corps `q` appuyé sur `p`, de toit `mere` : faîtage perpendiculaire au contact,
    /// prolongé sous le toit voisin ; en appentis si elle est plate ; dans sa longueur si elle
    /// déborde largement de son appui.
    fn aile_accolee(&self, (q, p): ([P2; 2], &[P2; 2]), z0: f32, mere: &Aile, parti: &Parti, redents: &[P2]) -> Aile {
        let (vers, commun) = contact(&q, p).unwrap_or(([0.0, 1.0], 0.0));
        let ([x0, x1], [y0, y1]) = (q[0], q[1]);
        let (prof, large) = if vers[0].abs() > 0.5 { (x1 - x0, y1 - y0) } else { (y1 - y0, x1 - x0) };
        if commun < 0.6 * large && prof >= 2.4 {
            return self.aile(q, z0, &Parti { sens: Sens::Long, ..*parti }, redents);
        }
        let voisin = if vers[0].abs() > 0.5 { p[0][1] - p[0][0] } else { p[1][1] - p[1][0] };
        let c = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
        let r = Rect { c, a: vers, l: prof / 2.0, w: large / 2.0 };
        let deb = self.debords(&r, parti.deb, parti.debp, redents);
        let monte = mere.zr - z0;
        if prof < 2.4 || prof < 0.4 * large {
            // Appentis : une pente moitié moindre, qui rejoint le grand pan.
            let pente = (monte / (voisin / 2.0).max(1.0) * 0.5).clamp(0.08, 0.35);
            let long = Rect { c: decale(c, vers, prof / 2.0), l: prof, ..r };
            let bas = if deb[3] > 0.0 { deb[3].max(parti.deb) } else { 0.0 };
            return Aile::appentis(long, z0, pente, [deb[0], 0.0, deb[2], bas]);
        }
        // Prolongée jusqu'à l'axe du corps voisin, et jamais plus haute que lui.
        let sous = voisin / 2.0;
        let long = Rect { c: decale(c, vers, sous / 2.0), l: (prof + sous) / 2.0, ..r };
        let pente = parti.pente.min(monte / (voisin / 2.0).max(0.5)).max(parti.bornes[0]);
        let dz = (pente * r.w).min(monte - 0.06).max(0.1);
        let bout =
            parti.croupe.filter(|_| deb[3] > 0.0).map(|[f, l]| Croupe { depart: f, recul: (l * r.w).min(prof * 0.8) });
        let bas = if bout.is_some_and(|b| b.depart <= 0.0) { deb[3].max(parti.deb) } else { deb[3] };
        Aile::pans(long, z0, dz, [None, bout], [deb[0], 0.0, deb[2], bas])
    }

    /// Toit d'une emprise de travers : pans depuis la façade et l'arrière d'une parcelle convexe,
    /// sinon deux pans ou quatre sur le rectangle englobant, découpés par l'emprise.
    fn toiture_irreguliere(&self, z0: f32, parti: &Parti) -> Toiture {
        let cotes = self.cotes();
        let deb: Vec<f32> = cotes.iter().map(|c| if c.libre() { parti.deb } else { 0.0 }).collect();
        let n = self.p.len();
        let convexe = self.trous.is_empty()
            && n <= 8
            && (0..n).all(|i| {
                let (a, b, c) = (self.p[i], self.p[(i + 1) % n], self.p[(i + 2) % n]);
                (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) > 0.0
            });
        if convexe && let Some(f) = self.facade() {
            let sens = |c: &Cote| [(c.b[0] - c.a[0]) / c.l, (c.b[1] - c.a[1]) / c.l];
            let dot = |c: &Cote, d: P2| sens(c)[0] * d[0] + sens(c)[1] * d[1];
            // Égouts sur la façade et le côté qui lui fait face, ou sur les longs côtés.
            let long = cotes.iter().copied().max_by(|a, b| a.l.total_cmp(&b.l)).unwrap_or(f);
            let premier = if parti.sens == Sens::Facade || !f.libre() { f } else { long };
            let d = sens(&premier);
            let face = cotes.iter().min_by(|a, b| dot(a, d).total_cmp(&dot(b, d))).map_or(premier.i, |c| c.i);
            let mut egouts = vec![premier.i, face];
            let croupes = parti.croupe.is_some_and(|c| c[0] <= 0.0);
            if croupes || self.dz.is_none() && n > 4 {
                // Le chevet a ses pans ; le grand mur en travers, en face, reste un pignon.
                let large = self.surface() / premier.l;
                let pignon = |c: &Cote| !croupes && dot(c, d).abs() < 0.3 && c.l > 0.6 * large;
                egouts.extend(cotes.iter().filter(|c| c.libre() && !pignon(c)).map(|c| c.i));
            }
            egouts.sort_unstable();
            egouts.dedup();
            let rive = |c: &Cote| if egouts.contains(&c.i) { parti.deb } else { parti.debp };
            let deb: Vec<f32> = cotes.iter().map(|c| if c.libre() { rive(c) } else { 0.0 }).collect();
            if egouts.len() >= 2 {
                let w = self.surface() / premier.l / 2.0;
                return Toiture {
                    ailes: vec![Aile::convexe(&self.p, &egouts, z0, self.monte(w, parti), &deb)],
                    decoupe: Vec::new(),
                    z0,
                };
            }
        }
        let r = englobant(&self.p);
        let plein = self.surface() / (4.0 * r.l * r.w).max(1.0);
        let dz = if plein > 0.6 { self.monte(r.w, parti) } else { self.monte(r.w, parti).min(5.0) };
        let bouts = if plein > 0.6 { [None; 2] } else { [Some(Croupe { depart: 0.0, recul: r.w }); 2] };
        Toiture { ailes: vec![Aile::pans(r, z0, dz, bouts, [parti.deb + 0.5; 4])], decoupe: self.triangles(&deb), z0 }
    }

    /// Emprise (débords compris) en triangles, chacun de ses côtés marqué s'il donne dehors.
    fn triangles(&self, deb: &[f32]) -> Vec<[(P2, bool); 3]> {
        let ext = decaler_par(&self.p, deb, true);
        let ext = if aire(&ext) > 0.0 { ext } else { self.p.clone() };
        let mut pts = ext.clone();
        let mut trous = Vec::new();
        let mut anneaux = vec![(0, ext.len())];
        for t in &self.trous {
            trous.push(pts.len());
            anneaux.push((pts.len(), t.len()));
            pts.extend(t);
        }
        let plat: Vec<f64> = pts.iter().flat_map(|p| [f64::from(p[0]), f64::from(p[1])]).collect();
        let bord = |i: usize, j: usize| {
            anneaux.iter().any(|&(o, n)| {
                (o..o + n).contains(&i) && (o..o + n).contains(&j) && {
                    let e = (i - o).abs_diff(j - o);
                    e == 1 || e == n - 1
                }
            })
        };
        let tri = earcutr::earcut(&plat, &trous, 2).unwrap_or_default();
        tri.as_chunks::<3>()
            .0
            .iter()
            .map(|&[i, j, k]| {
                let direct = aire(&[pts[i], pts[j], pts[k]]) > 0.0;
                let [i, j, k] = if direct { [i, j, k] } else { [i, k, j] };
                [(pts[i], bord(i, j)), (pts[j], bord(j, k)), (pts[k], bord(k, i))]
            })
            .collect()
    }
}

fn decale(c: P2, a: P2, d: f32) -> P2 {
    [c[0] + a[0] * d, c[1] + a[1] * d]
}

/// Avancée du corps `p`, de toit `pan`, que celui-ci couvre en descendant à peine : elle n'a pas de
/// toit à elle ; `croupe` : il a aussi des pans aux bouts.
fn avancee(q: &[P2; 2], p: &[P2; 2], pan: &Aile, croupe: bool) -> bool {
    let Some((vers, commun)) = contact(q, p) else { return false };
    let k = usize::from(vers[0].abs() < 0.5);
    let (prof, large) = (q[k][1] - q[k][0], q[1 - k][1] - q[1 - k][0]);
    let [a, b, c, ..] = pan.murs[..] else { return false };
    let pignon = (b[k] - a[k]).abs() > 0.5 * dist(a, b);
    let pente = (pan.zr - pan.z0) / (dist(b, c) / 2.0).max(0.1);
    let chute = if pignon && !croupe { 0.0 } else { prof * pente };
    commun > large - 0.05 && prof < AVANCEE[0] && chute < AVANCEE[1]
}

/// Côté commun de deux corps, à un redent près : direction de `q` vers `p`, et sa longueur.
fn contact(q: &[P2; 2], p: &[P2; 2]) -> Option<(P2, f32)> {
    let commun = |k: usize| (q[k][1].min(p[k][1]) - q[k][0].max(p[k][0])).max(0.0);
    let (cx, cy) = (commun(0), commun(1));
    let touche = |de: f32, a: f32| (-0.05..MINCE).contains(&(a - de));
    if touche(q[0][1], p[0][0]) && cy > 0.0 {
        Some(([1.0, 0.0], cy))
    } else if touche(p[0][1], q[0][0]) && cy > 0.0 {
        Some(([-1.0, 0.0], cy))
    } else if touche(q[1][1], p[1][0]) && cx > 0.0 {
        Some(([0.0, 1.0], cx))
    } else if touche(p[1][1], q[1][0]) && cx > 0.0 {
        Some(([0.0, -1.0], cx))
    } else {
        None
    }
}

/// Distance d'un point à un segment.
pub fn distance(q: P2, a: P2, b: P2) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l2 = (d[0] * d[0] + d[1] * d[1]).max(1e-9);
    let t = (((q[0] - a[0]) * d[0] + (q[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0);
    dist(q, [a[0] + d[0] * t, a[1] + d[1] * t])
}

/// Altitude du haut du voisin accolé au mur de `a` à `b` (extérieur à droite) : il faut que deux
/// des trois points sondés devant le mur tombent dans un voisin.
fn cache(voisins: &[Voisin], a: P2, b: P2) -> Option<f32> {
    let l = dist(a, b).max(1e-3);
    let n = [(b[1] - a[1]) / l * ACCOLE, -(b[0] - a[0]) / l * ACCOLE];
    let sonde = |t: f32| {
        let q = [a[0] + (b[0] - a[0]) * t + n[0], a[1] + (b[1] - a[1]) * t + n[1]];
        voisins
            .iter()
            .filter(|v| dedans(q, &v.p))
            .map(|v| v.z)
            .fold(None, |m: Option<f32>, z| Some(m.map_or(z, |m| m.max(z))))
    };
    let mut z: Vec<f32> = [0.2, 0.5, 0.8].into_iter().filter_map(sonde).collect();
    z.sort_by(f32::total_cmp);
    (z.len() >= 2).then(|| z[0])
}

/// Contour sans les sommets presque alignés (à `e` mètres près).
pub fn simplifier(r: &[P2], e: f32) -> Vec<P2> {
    let mut r = r.to_vec();
    if r.len() > 1 && dist(r[0], r[r.len() - 1]) < 1e-3 {
        r.pop();
    }
    while r.len() > 3 {
        let n = r.len();
        let ecart = |i: usize| {
            let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
            let l = dist(a, c);
            if l < 1e-4 {
                return 0.0;
            }
            ((c[0] - a[0]) * (b[1] - a[1]) - (c[1] - a[1]) * (b[0] - a[0])).abs() / l
        };
        // Le moins saillant d'abord : le résultat ne dépend pas du premier point du contour.
        let Some(i) = (0..n).min_by(|i, j| ecart(*i).total_cmp(&ecart(*j))) else {
            break;
        };
        if ecart(i) >= e {
            break;
        }
        r.remove(i);
    }
    r
}

fn tourner(p: &[P2], ang: f32) -> Vec<P2> {
    let (s, c) = ang.sin_cos();
    p.iter().map(|q| [q[0] * c - q[1] * s, q[0] * s + q[1] * c]).collect()
}

/// Emprise d'équerre, si elle l'est à peu près : cap de ses axes, et contour aligné sur eux.
///
/// Tous ses côtés suivent celui de la façade (cap `ang`) ; à défaut, ses longs côtés donnent les
/// axes, un pan coupé ou un redent de travers n'y change rien, et aucun sommet ne s'écarte trop
/// (`colle` : côtés contre un mitoyen).
fn equerre(p: &[P2], ang: f32, colle: &[bool]) -> Option<(f32, Vec<P2>)> {
    let biais = |(a, b): (P2, P2)| (b[0] - a[0]).abs().min((b[1] - a[1]).abs());
    let n = p.len();
    if n < 4 {
        return None;
    }
    let aligner = |r: &[P2], part: f32| {
        let q = redresser(r);
        let meme = q.len() >= 4 && (aire(&q) - aire(r)).abs() < part * aire(r);
        (meme && aretes(&q).all(|c| biais(c) < 1e-3)).then_some(q)
    };
    let r = tourner(p, -ang);
    if aretes(&r).all(|c| biais(c) < 0.16 * dist(c.0, c.1)) {
        return aligner(&r, 0.12).map(|q| (ang, q));
    }
    // Cap dominant, au quart de tour près : moyenne des caps quadruplés, pondérée par longueur.
    let (s, c) = aretes(p).fold((0.0, 0.0), |(s, c), (a, b)| {
        let (l, t) = (dist(a, b), 4.0 * (b[1] - a[1]).atan2(b[0] - a[0]));
        (s + l * t.sin(), c + l * t.cos())
    });
    let d = s.atan2(c) / 4.0 - ang;
    let d = d - (d / FRAC_PI_2).round() * FRAC_PI_2;
    let r = tourner(p, -ang - d);
    let long = |c: (P2, P2)| dist(c.0, c.1) > COURT;
    if d.abs() > 0.15 || aretes(&r).any(|c| long(c) && biais(c) > 0.15 * dist(c.0, c.1)) {
        return None;
    }
    let q = aligner(&r, 0.08)?;
    let pres = |s: P2, contour: &[P2], e: f32| aretes(contour).any(|(a, b)| distance(s, a, b) < e);
    let tenu = |i: usize| colle[i] || colle[(i + n - 1) % n];
    let fidele = r.iter().enumerate().all(|(i, s)| pres(*s, &q, if tenu(i) { TOLERANCE } else { ECART }))
        && q.iter().all(|s| pres(*s, &r, ECART));
    fidele.then_some((ang + d, q))
}

/// Emprise presque d'équerre : côtés alignés sur les axes, à leur position moyenne.
fn redresser(p: &[P2]) -> Vec<P2> {
    let n = p.len();
    let suivant = |i: usize| p[(i + 1) % n];
    let h: Vec<bool> = (0..n).map(|i| (suivant(i)[0] - p[i][0]).abs() > (suivant(i)[1] - p[i][1]).abs()).collect();
    // Côtés consécutifs de même sens : une seule position, pondérée par leur longueur.
    let Some(debut) = (0..n).find(|&i| h[(i + n - 1) % n] != h[i]) else {
        return p.to_vec();
    };
    let mut suites: Vec<(bool, f32, f32)> = Vec::new();
    for k in 0..n {
        let i = (debut + k) % n;
        let l = dist(p[i], suivant(i));
        let axe = usize::from(h[i]);
        let pos = (p[i][axe] + suivant(i)[axe]) / 2.0;
        match suites.last_mut() {
            Some(s) if s.0 == h[i] => {
                s.1 += pos * l;
                s.2 += l;
            }
            _ => suites.push((h[i], pos * l, l)),
        }
    }
    let m = suites.len();
    (0..m)
        .map(|i| {
            let (a, b) = (suites[(i + m - 1) % m], suites[i]);
            let (pa, pb) = (a.1 / a.2.max(1e-6), b.1 / b.2.max(1e-6));
            if b.0 { [pa, pb] } else { [pb, pa] }
        })
        .collect()
}

/// Découpe d'une emprise d'équerre en rectangles, le plus grand d'abord.
fn rectangles(p: &[P2]) -> Vec<[P2; 2]> {
    let lignes = |k: usize| {
        let mut v: Vec<f32> = p.iter().map(|q| q[k]).collect();
        v.sort_by(f32::total_cmp);
        v.dedup_by(|b, a| *b - *a < 1e-2);
        v
    };
    let (xs, ys) = (lignes(0), lignes(1));
    let (nx, ny) = (xs.len().saturating_sub(1), ys.len().saturating_sub(1));
    if nx == 0 || ny == 0 || nx > LIGNES_MAX || ny > LIGNES_MAX {
        return Vec::new();
    }
    let mut plein: Vec<bool> = (0..nx * ny)
        .map(|k| {
            let (i, j) = (k % nx, k / nx);
            dedans([(xs[i] + xs[i + 1]) / 2.0, (ys[j] + ys[j + 1]) / 2.0], p)
        })
        .collect();
    let mut out = Vec::new();
    while plein.contains(&true) && out.len() < 12 {
        let mut mieux: Option<(f32, [usize; 4])> = None;
        for j0 in 0..ny {
            // Colonnes pleines de j0 à j1, resserrées ligne après ligne.
            let mut libre = vec![true; nx];
            for j1 in j0..ny {
                for (i, l) in libre.iter_mut().enumerate() {
                    *l &= plein[j1 * nx + i];
                }
                let mut i0 = 0;
                for i in 0..=nx {
                    if i < nx && libre[i] {
                        continue;
                    }
                    if i > i0 {
                        let a = (xs[i] - xs[i0]) * (ys[j1 + 1] - ys[j0]);
                        if mieux.is_none_or(|m| a > m.0) {
                            mieux = Some((a, [i0, i, j0, j1 + 1]));
                        }
                    }
                    i0 = i + 1;
                }
            }
        }
        let Some((_, [i0, i1, j0, j1])) = mieux else { break };
        for j in j0..j1 {
            for i in i0..i1 {
                plein[j * nx + i] = false;
            }
        }
        if xs[i1] - xs[i0] > MINCE && ys[j1] - ys[j0] > MINCE {
            out.push([[xs[i0], xs[i1]], [ys[j0], ys[j1]]]);
        }
    }
    out
}

/// Rectangle orienté d'aire minimale, sur les directions des côtés, son axe le plus long.
pub fn englobant(p: &[P2]) -> Rect {
    let mut mieux: Option<(f32, Rect)> = None;
    for (a, b) in aretes(p) {
        let l = dist(a, b);
        if l < 0.5 {
            continue;
        }
        let d = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
        let mut e = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
        for s in p {
            let (u, v) = (s[0] * d[0] + s[1] * d[1], -s[0] * d[1] + s[1] * d[0]);
            e = [e[0].min(u), e[1].max(u), e[2].min(v), e[3].max(v)];
        }
        let (uc, vc) = ((e[0] + e[1]) / 2.0, (e[2] + e[3]) / 2.0);
        let c = [uc * d[0] - vc * d[1], uc * d[1] + vc * d[0]];
        let r = Rect { c, a: d, l: (e[1] - e[0]) / 2.0, w: (e[3] - e[2]) / 2.0 };
        let s = r.l * r.w;
        if mieux.is_none_or(|m| s < m.0) {
            mieux = Some((s, if r.l >= r.w { r } else { r.tourne() }));
        }
    }
    mieux.map_or(Rect { c: p.first().copied().unwrap_or_default(), a: [1.0, 0.0], l: 1.0, w: 1.0 }, |m| m.1)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use beta1_common::tile::relief::Nodes;

    /// Sol plat à l'altitude 0.
    pub fn sol_plat() -> Sol {
        let mut r = Nodes::new(2);
        r.cm.iter_mut().for_each(|v| *v = 0);
        Sol::new(&r, None).unwrap_or_else(|| panic!())
    }

    pub fn style() -> Style {
        crate::batiments::tests::affichage().style("D029").clone()
    }

    fn corps<'a>(p: &[P2], porte: Option<P2>, v: &[Voisin], s: &'a Sol, st: &'a Style) -> Corps<'a> {
        let anneaux = [p.to_vec()];
        let r = Releve {
            anneaux: &anneaux,
            porte,
            h: 6.0,
            dz: Some(3.0),
            niveaux: None,
            materiaux: (1, 2),
            second: 0,
            sols: [0.0, 0.0],
            graine: 5,
        };
        Corps::new(&r, v, s, st).unwrap_or_else(|| panic!())
    }

    fn tourne(p: &[P2], a: f32) -> Vec<P2> {
        let (s, c) = a.sin_cos();
        p.iter().map(|q| [100.0 + q[0] * c - q[1] * s, -40.0 + q[0] * s + q[1] * c]).collect()
    }

    #[test]
    fn repere_de_la_facade() {
        let (sol, st) = (sol_plat(), style());
        let p = tourne(&[[0.0, 0.0], [12.0, 0.1], [12.1, 7.0], [0.0, 7.1]], 0.7);
        // Porte sur le deuxième côté.
        let porte = [(p[1][0] + p[2][0]) / 2.0, (p[1][1] + p[2][1]) / 2.0];
        let c = corps(&p, Some(porte), &[], &sol, &st);
        assert!(c.droit && c.p.len() == 4);
        assert!((c.largeur() - 7.0).abs() < 0.2 && (c.profondeur() - 12.05).abs() < 0.2);
        let f = c.facade().unwrap();
        assert_eq!(f.face, Face::Avant);
        assert!((f.a[1] - c.y[0]).abs() < 1e-3, "façade en -y");
        assert!((c.porte_sur(&f).unwrap() - 3.5).abs() < 0.2);
        let q = c.monde(c.local(p[0]));
        assert!(dist(q, p[0]) < 1e-3);
    }

    #[test]
    fn mitoyens_aveugles() {
        let (sol, st) = (sol_plat(), style());
        let p = [[0.0, 0.0], [5.0, 0.0], [5.0, 9.0], [0.0, 9.0]];
        let v = [Voisin { p: vec![[5.1, 0.0], [10.0, 0.0], [10.0, 9.0], [5.1, 9.0]], z: 4.0 }];
        let c = corps(&p, Some([2.0, 0.0]), &v, &sol, &st);
        let cotes = c.cotes();
        assert_eq!(cotes.iter().filter(|c| !c.libre()).count(), 1);
        let d = cotes.iter().find(|c| c.face == Face::Droite).unwrap();
        assert!((d.aveugle - 4.0).abs() < 1e-3);
        // Pas de débord chez le voisin.
        let t = c.toiture(6.0, &PARTI);
        let xmax = t.ailes[0].dom.iter().map(|p| p[0]).fold(f32::MIN, f32::max);
        assert!((xmax - 2.5).abs() < 1e-3, "{xmax}");
    }

    #[test]
    fn corps_en_l() {
        let (sol, st) = (sol_plat(), style());
        let p = [[0.0, 0.0], [14.0, 0.0], [14.0, 12.0], [9.0, 12.0], [9.0, 7.0], [0.0, 7.0]];
        let c = corps(&p, Some([4.0, 0.0]), &[], &sol, &st);
        let r = c.rectangles();
        assert_eq!(r.len(), 2);
        let aires: f32 = r.iter().map(|[x, y]| (x[1] - x[0]) * (y[1] - y[0])).sum();
        assert!((aires - c.surface()).abs() < 1e-2);
        let t = c.toiture(6.0, &PARTI);
        assert_eq!(t.ailes.len(), 2);
        assert!(t.ailes[1].zr < t.ailes[0].zr);
        // Tout point de l'emprise est couvert, au-dessus de l'égout.
        for k in 0..400 {
            let q = [c.x[0] + (k % 20) as f32 * 0.7, c.y[0] + (k / 20) as f32 * 0.6];
            if dedans(q, &c.p) {
                assert!(t.z(q) > 6.0 - 1e-3, "{q:?} : {}", t.z(q));
            }
        }
    }

    #[test]
    fn redent_sous_le_pan_voisin() {
        let (sol, st) = (sol_plat(), style());
        // Une moitié de la façade avance de 60 cm, un bout de pignon de 50 cm.
        let p = [[0.0, 0.0], [6.0, 0.0], [6.0, -0.6], [12.0, -0.6], [12.0, 4.0], [12.5, 4.0], [12.5, 8.0], [0.0, 8.0]];
        let c = corps(&p, Some([3.0, 0.0]), &[], &sol, &st);
        assert_eq!(c.rectangles().len(), 1);
        for parti in [PARTI, Parti { croupe: Some([0.0, 1.0]), ..PARTI }, Parti { deb: 0.0, debp: 0.0, ..PARTI }] {
            let t = c.toiture(3.0, &parti);
            for (a, b) in aretes(&c.p) {
                for q in [a, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]] {
                    assert!(t.ailes[0].couvre(q, 0.02), "{q:?} sans toit");
                }
            }
            assert!(t.z([c.p[3][0] - 1.0, c.p[3][1]]) < 3.0, "le pan descend sur le redent");
        }
    }

    #[test]
    fn aile_plus_longue_que_son_appui() {
        let (sol, st) = (sol_plat(), style());
        // Un logis, une bande de 40 cm, une aile de 25 m qui ne le touche que sur 6 m, et une
        // avancée de façade.
        let p = [
            [0.0, 0.0],
            [16.0, 0.0],
            [16.0, 11.0],
            [6.0, 11.0],
            [6.0, 16.6],
            [-19.0, 16.6],
            [-19.0, 11.4],
            [-14.0, 11.4],
            [-14.0, 10.2],
            [0.0, 10.2],
        ];
        let c = corps(&p, Some([8.0, 0.0]), &[], &sol, &st);
        let parti = Parti { pente: 1.3, bornes: [0.9, 1.9], croupe: Some([0.0, 0.7]), ..PARTI };
        let t = c.toiture(6.0, &parti);
        let aile = t.ailes.iter().find(|a| dist(a.murs[0], a.murs[1]) > 20.0).unwrap();
        assert!(aile.plans.len() >= 2 && aile.zr < t.ailes[0].zr, "à deux pans, sous le logis");
        let f = aile.faite.unwrap();
        assert!((f[0][1] - f[1][1]).abs() < 1e-3 && dist(f[0], f[1]) > 15.0, "faîtage dans sa longueur");
        for k in 0..2400 {
            let q = [c.x[0] + (k % 60) as f32 * 0.6, c.y[0] + (k / 60) as f32 * 0.45];
            if dedans(q, &c.p) && aretes(&c.p).all(|(a, b)| distance(q, a, b) > 0.05) {
                assert!(t.ailes.iter().any(|a| a.couvre(q, 0.42)), "{q:?} sans toit");
            }
        }
    }

    #[test]
    fn avancee_sous_le_meme_pan() {
        let (sol, st) = (sol_plat(), style());
        // Une moitié de façade avance d'un mètre : sous un toit de mas, le pan descend jusque-là ;
        // sous un toit raide, elle a le sien.
        let p = [[0.0, 0.0], [8.0, 0.0], [8.0, 1.0], [14.0, 1.0], [14.0, 11.0], [0.0, 11.0]];
        let c = corps(&p, Some([4.0, 0.0]), &[], &sol, &st);
        let mas = c.toiture(6.0, &Parti { pente: 0.33, bornes: [0.2, 0.4], ..PARTI });
        assert_eq!(mas.ailes.len(), 1);
        assert!(c.p.iter().all(|q| mas.ailes[0].couvre(*q, 0.02)));
        let raide = c.toiture(6.0, &Parti { pente: 1.2, bornes: [1.0, 1.4], ..PARTI });
        assert_eq!(raide.ailes.len(), 2);
    }

    #[test]
    fn redressee_par_ses_longs_cotes() {
        let (sol, st) = (sol_plat(), style());
        // Un corps et son aile, un coin abattu, un côté dévié de 6 degrés, un redent de 10 cm.
        let p = [
            [0.0, 0.0],
            [14.0, 0.0],
            [14.0, -0.1],
            [20.0, 0.4],
            [20.0, 14.0],
            [13.0, 14.0],
            [13.0, 8.0],
            [0.6, 8.0],
            [0.0, 7.4],
        ];
        let q = tourne(&p, 0.4);
        let porte = tourne(&[[7.0, 0.0]], 0.4)[0];
        let c = corps(&q, Some(porte), &[], &sol, &st);
        assert!(c.droit);
        assert!(c.rectangles().len() >= 2, "{:?}", c.p);
        assert!((c.ang - 0.4).abs() < 0.05);
        assert!((c.surface() - aire(&p)).abs() < 0.05 * aire(&p));
        // Contre un mitoyen, le mur ne bouge pas : l'emprise reste telle quelle.
        let v = [Voisin { p: tourne(&[[14.0, -0.1], [14.0, -6.0], [20.0, -6.0], [20.0, 0.4]], 0.4), z: 5.0 }];
        let c = corps(&q, Some(porte), &v, &sol, &st);
        for s in &q[2..4] {
            let s = c.local(*s);
            assert!(aretes(&c.p).any(|(a, b)| distance(s, a, b) < TOLERANCE + 1e-3));
        }
    }

    #[test]
    fn emprises_de_travers() {
        let (sol, st) = (sol_plat(), style());
        // Convexe : égouts de niveau. Rentrante : découpée par l'emprise.
        let trapeze = [[0.0, 0.0], [9.0, 1.5], [8.0, 11.0], [0.5, 9.0]];
        let c = corps(&trapeze, Some([4.0, 0.67]), &[], &sol, &st);
        assert!(!c.droit);
        let t = c.toiture(6.0, &PARTI);
        assert!(t.decoupe.is_empty() && t.sommet() > 7.0);
        let etoile = [[0.0, 0.0], [10.0, 2.0], [7.0, 6.0], [11.0, 11.0], [1.0, 9.0], [3.0, 5.0]];
        let c = corps(&etoile, None, &[], &sol, &st);
        let t = c.toiture(6.0, &Parti { deb: 0.0, ..PARTI });
        let somme: f32 = t.faces().iter().map(|f| aire(&f.points())).sum();
        assert!((somme - c.surface()).abs() < 0.3, "{somme} contre {}", c.surface());
        // Chapelle à chevet : des pans autour du chevet, un pignon en face.
        let nef = [[4.05, -2.68], [4.95, -0.58], [4.75, 1.51], [3.59, 3.11], [-8.96, 2.3], [-8.38, -3.67]];
        let mut c = corps(&nef, Some([-2.0, -3.17]), &[], &sol, &st);
        c.dz = None;
        let t = c.toiture(6.0, &PARTI);
        let haut = |k: &Cote| t.profil(k.a, k.b).iter().map(|p| p[1]).fold(f32::MIN, f32::max);
        let (pans, longs): (Vec<Cote>, Vec<Cote>) = c.cotes().into_iter().partition(|k| k.l < 3.0);
        assert!(pans.len() == 3 && pans.iter().all(|k| haut(k) < 6.1), "chevet");
        assert_eq!(longs.iter().filter(|k| haut(k) > 7.0).count(), 1, "un seul pignon");
    }

    #[test]
    fn simplification() {
        let p = [[0.0, 0.0], [5.0, 0.05], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0], [0.05, 4.0]];
        assert_eq!(simplifier(&p, TOLERANCE).len(), 4);
        let r = englobant(&tourne(&[[0.0, 0.0], [10.0, 0.0], [10.0, 4.0], [0.0, 4.0]], 0.4));
        assert!((r.l - 5.0).abs() < 1e-3 && (r.w - 2.0).abs() < 1e-3);
    }
}
