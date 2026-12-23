//! Forme des toits (B-02), la même de près et de loin : une aile par corps de bâtiment.
//!
//! Une aile est le **minimum** de quelques plans (deux longs pans, une croupe à chaque bout, un
//! brisis et un terrasson pour une mansarde) ; le toit est le **maximum** de ses ailes. Les faces
//! s'en déduisent par des découpes de polygones convexes : ni booléen, ni cas particulier pour une
//! noue, une demi-croupe ou un pignon coupé par une aile plus basse.

use super::trousse::{P2, aire, aretes, decaler_par, dedans, dist};

/// Pan de toit : altitude `g · p + c`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    /// Pente, vers le haut.
    pub g: P2,
    /// Altitude à l'origine.
    pub c: f32,
    /// Brisis d'une mansarde.
    pub raide: bool,
}

impl Plan {
    /// Plan de pente `g` passant par `p` à l'altitude `z`.
    pub fn par(p: P2, z: f32, g: P2) -> Plan {
        Plan { g, c: z - g[0] * p[0] - g[1] * p[1], raide: false }
    }

    /// Altitude en `p`.
    pub fn z(&self, p: P2) -> f32 {
        self.g[0] * p[0] + self.g[1] * p[1] + self.c
    }
}

/// Rectangle orienté : centre, axe unitaire, demi-longueur le long de l'axe, demi-largeur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Centre.
    pub c: P2,
    /// Axe.
    pub a: P2,
    /// Demi-longueur.
    pub l: f32,
    /// Demi-largeur.
    pub w: f32,
}

impl Rect {
    /// Rectangle aligné sur les axes, son axe selon x.
    pub fn droit([x0, x1]: P2, [y0, y1]: P2) -> Rect {
        Rect { c: [(x0 + x1) / 2.0, (y0 + y1) / 2.0], a: [1.0, 0.0], l: (x1 - x0) / 2.0, w: (y1 - y0) / 2.0 }
    }

    /// Le même, son axe d'un quart de tour plus loin.
    pub fn tourne(self) -> Rect {
        Rect { a: [-self.a[1], self.a[0]], l: self.w, w: self.l, ..self }
    }

    /// Point aux coordonnées (u le long de l'axe, v en travers, vers la gauche).
    pub fn point(&self, u: f32, v: f32) -> P2 {
        [self.c[0] + u * self.a[0] - v * self.a[1], self.c[1] + u * self.a[1] + v * self.a[0]]
    }

    /// Coins, sens direct : égout de droite, bout, égout de gauche, bout.
    pub fn coins(&self) -> [P2; 4] {
        self.elargi([0.0; 4])
    }

    /// Coins, chaque côté poussé de `d` (dans l'ordre de [`Rect::coins`]).
    fn elargi(&self, d: [f32; 4]) -> [P2; 4] {
        [
            self.point(-self.l - d[3], -self.w - d[0]),
            self.point(self.l + d[1], -self.w - d[0]),
            self.point(self.l + d[1], self.w + d[2]),
            self.point(-self.l - d[3], self.w + d[2]),
        ]
    }
}

/// Bout d'une aile : la croupe commence à la part `depart` de la hauteur du toit (0 : croupe
/// entière) et rejoint le faîtage à `recul` mètres du mur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Croupe {
    /// Part de la hauteur où elle commence.
    pub depart: f32,
    /// Recul du faîtage (m).
    pub recul: f32,
}

/// Une aile : minimum de plans sur un domaine convexe, débords compris.
#[derive(Debug, Clone, PartialEq)]
pub struct Aile {
    /// Domaine couvert, sens direct.
    pub dom: Vec<P2>,
    /// Murs, dans l'ordre des côtés du domaine.
    pub murs: Vec<P2>,
    /// Pans.
    pub plans: Vec<Plan>,
    /// Faîtage, entre les bouts de l'aile ; aucun pour un appentis.
    pub faite: Option<[P2; 2]>,
    /// Altitude de l'égout au droit du mur.
    pub z0: f32,
    /// Altitude du faîtage.
    pub zr: f32,
}

impl Aile {
    /// Deux pans sur `r`, faîtage le long de son axe, croupes facultatives (bout +, bout -) ;
    /// `deb` : débords des quatre côtés.
    pub fn pans(r: Rect, z0: f32, dz: f32, bouts: [Option<Croupe>; 2], deb: [f32; 4]) -> Aile {
        let p = dz / r.w.max(0.1);
        let v = [-r.a[1], r.a[0]];
        let mut plans = vec![
            Plan::par(r.point(0.0, -r.w), z0, [v[0] * p, v[1] * p]),
            Plan::par(r.point(0.0, r.w), z0, [-v[0] * p, -v[1] * p]),
        ];
        let mut reculs = [0.0; 2];
        for (k, s) in [(0, 1.0), (1, -1.0)] {
            let Some(b) = bouts[k] else { continue };
            let recul = b.recul.clamp(0.1, (r.l * 0.96).max(0.1));
            let zf = z0 + b.depart * dz;
            let q = (z0 + dz - zf) / recul;
            plans.push(Plan::par(r.point(s * r.l, 0.0), zf, [-s * r.a[0] * q, -s * r.a[1] * q]));
            reculs[k] = recul;
        }
        let faite = Some([r.point(-r.l + reculs[1], 0.0), r.point(r.l - reculs[0], 0.0)]);
        Aile { dom: r.elargi(deb).to_vec(), murs: r.coins().to_vec(), plans, faite, z0, zr: z0 + dz }
    }

    /// Mansarde sur `r` : brisis haut de `brisis` en retrait de `retrait`, terrasson jusqu'à `dz` ;
    /// `croupes` : brisis aux bouts aussi (bout +, bout -).
    pub fn mansarde(r: Rect, z0: f32, [brisis, retrait, dz]: [f32; 3], croupes: [bool; 2], deb: [f32; 4]) -> Aile {
        let retrait = retrait.min(r.w * 0.6);
        let mut a = Aile::pans(r, z0, dz, [None; 2], deb);
        let v = [-r.a[1], r.a[0]];
        let (q, t) = (brisis / retrait, (dz - brisis) / (r.w - retrait));
        a.plans.clear();
        let mut cotes = vec![(r.point(0.0, -r.w), v), (r.point(0.0, r.w), [-v[0], -v[1]])];
        for (k, s) in [(0, 1.0), (1, -1.0)] {
            if croupes[k] && r.l > retrait * 2.0 {
                cotes.push((r.point(s * r.l, 0.0), [-s * r.a[0], -s * r.a[1]]));
            }
        }
        for (o, d) in cotes {
            a.plans.push(Plan { raide: true, ..Plan::par(o, z0, [d[0] * q, d[1] * q]) });
            a.plans.push(Plan::par([o[0] + d[0] * retrait, o[1] + d[1] * retrait], z0 + brisis, [d[0] * t, d[1] * t]));
        }
        a
    }

    /// Un seul pan sur `r`, qui monte de `pente` le long de son axe, depuis l'altitude `z0` au
    /// bout négatif.
    pub fn appentis(r: Rect, z0: f32, pente: f32, deb: [f32; 4]) -> Aile {
        let plan = Plan::par(r.point(-r.l, 0.0), z0, [r.a[0] * pente, r.a[1] * pente]);
        Aile {
            dom: r.elargi(deb).to_vec(),
            murs: r.coins().to_vec(),
            plans: vec![plan],
            faite: None,
            z0,
            zr: z0 + pente * 2.0 * r.l,
        }
    }

    /// Emprise convexe quelconque : un pan monte de chaque côté d'`egouts`, les autres portent un
    /// pignon ; `dz` : hauteur visée ; `deb` : débord de chaque côté.
    pub fn convexe(p: &[P2], egouts: &[usize], z0: f32, dz: f32, deb: &[f32]) -> Aile {
        let base = egouts.iter().map(|&i| dist(p[i], p[(i + 1) % p.len()])).fold(0.1, f32::max);
        let pente = dz / (aire(p) / base / 2.0).max(0.5);
        let plans: Vec<Plan> = egouts
            .iter()
            .map(|&i| {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                let l = dist(a, b).max(1e-3);
                // Vers l'intérieur : à gauche du côté.
                Plan::par(a, z0, [-(b[1] - a[1]) / l * pente, (b[0] - a[0]) / l * pente])
            })
            .collect();
        let mut a = Aile { dom: decaler_par(p, deb, true), murs: p.to_vec(), plans, faite: None, z0, zr: z0 };
        // Faîtage : le point le plus haut des pans, et ce qui le prolonge.
        let mut aretes: Vec<[P2; 2]> = Vec::new();
        for f in a.faces_brutes(0) {
            for (q, r, b) in f.cotes() {
                if matches!(b, Bord::Arete(_)) {
                    aretes.push([q, r]);
                }
            }
        }
        let haut = |s: &[P2; 2]| a.z(s[0]) + a.z(s[1]);
        a.faite = aretes.into_iter().max_by(|s, t| haut(s).total_cmp(&haut(t)));
        a.zr = a.faite.map_or(z0, |s| a.z(s[0]).max(a.z(s[1])));
        a
    }

    /// Altitude en `p`.
    pub fn z(&self, p: P2) -> f32 {
        self.plans.iter().map(|k| k.z(p)).fold(f32::MAX, f32::min)
    }

    /// `p` est sous l'aile, à `tol` mètres près.
    pub fn couvre(&self, p: P2, tol: f32) -> bool {
        aretes(&self.dom).all(|(a, b)| {
            let l = dist(a, b).max(1e-6);
            ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / l >= -tol
        })
    }

    /// Faces de l'aile seule, une par pan visible.
    fn faces_brutes(&self, aile: usize) -> Vec<Face> {
        (0..self.plans.len())
            .filter_map(|k| {
                let p = &self.plans[k];
                let mut f = Face {
                    s: self.dom.iter().enumerate().map(|(i, q)| (*q, Bord::Dehors(i))).collect(),
                    aile,
                    plan: k,
                };
                for (j, q) in self.plans.iter().enumerate().filter(|(j, _)| *j != k) {
                    f = f.couper([q.g[0] - p.g[0], q.g[1] - p.g[1]], q.c - p.c, Bord::Arete(j));
                }
                f.valide().then_some(f)
            })
            .collect()
    }
}

/// Ce que borde le côté d'une face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bord {
    /// Le vide : égout ou rive, côté du domaine de l'aile.
    Dehors(usize),
    /// Un autre pan de la même aile : faîtage, arêtier, bris.
    Arete(usize),
    /// Une autre aile, ou une découpe intérieure.
    Interne,
}

/// Face convexe d'un toit : sommets, et ce que borde le côté qui suit chacun.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    /// Sommets, sens direct vu d'en haut.
    pub s: Vec<(P2, Bord)>,
    /// Aile.
    pub aile: usize,
    /// Pan de l'aile.
    pub plan: usize,
}

impl Face {
    fn valide(&self) -> bool {
        self.s.len() >= 3 && aire(&self.points()) > 1e-3
    }

    /// Sommets seuls.
    pub fn points(&self) -> Vec<P2> {
        self.s.iter().map(|s| s.0).collect()
    }

    /// Côtés : de, vers, bord.
    pub fn cotes(&self) -> impl Iterator<Item = (P2, P2, Bord)> + '_ {
        let n = self.s.len();
        (0..n).map(move |i| (self.s[i].0, self.s[(i + 1) % n].0, self.s[i].1))
    }

    /// Garde le côté `g · p + c >= 0` ; le bord neuf prend l'étiquette `neuf`.
    fn couper(&self, g: P2, c: f32, neuf: Bord) -> Face {
        let d = |p: P2| g[0] * p[0] + g[1] * p[1] + c;
        let mut s = Vec::with_capacity(self.s.len() + 1);
        for (a, b, bord) in self.cotes() {
            let (da, db) = (d(a), d(b));
            let x = || {
                let t = da / (da - db);
                [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
            };
            match (da >= 0.0, db >= 0.0) {
                (true, true) => s.push((a, bord)),
                (true, false) => s.extend([(a, bord), (x(), neuf)]),
                (false, true) => s.push((x(), bord)),
                (false, false) => {}
            }
        }
        Face { s, aile: self.aile, plan: self.plan }
    }

    /// La face moins une région convexe (demi-plans `g · p + c > 0`).
    fn moins(self, region: &[(P2, f32)]) -> Vec<Face> {
        let mut reste = self.clone();
        for (g, c) in region {
            reste = reste.couper(*g, *c, Bord::Interne);
            if !reste.valide() {
                return vec![self];
            }
        }
        let (mut out, mut reste) = (Vec::new(), self);
        for (g, c) in region {
            let dehors = reste.couper([-g[0], -g[1]], -c, Bord::Interne);
            if dehors.valide() {
                out.push(dehors);
            }
            reste = reste.couper(*g, *c, Bord::Interne);
        }
        out
    }
}

/// Pan de mur intérieur : une aile y dépasse les autres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Refend {
    /// Bouts, l'extérieur de l'aile à droite.
    pub mur: [P2; 2],
    /// Altitude des autres ailes à chaque bout.
    pub bas: P2,
    /// Altitude de l'aile à chaque bout.
    pub haut: P2,
}

/// Toit d'un bâtiment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Toiture {
    /// Ailes, la principale d'abord ; aucune : toit plat.
    pub ailes: Vec<Aile>,
    /// Découpe par l'emprise (triangles, et si chaque côté donne sur le dehors), quand le domaine
    /// des ailes la déborde.
    pub decoupe: Vec<[(P2, bool); 3]>,
    /// Altitude d'un toit plat.
    pub z0: f32,
}

impl Refend {
    /// `r`, qui suit, est dans l'alignement : un seul pan suffit.
    fn prolonge(&self, r: &Refend) -> bool {
        let t = dist(self.mur[0], self.mur[1]) / dist(self.mur[0], r.mur[1]).max(1e-3);
        let droit = |a: P2, b: P2| (a[0] + (b[1] - a[0]) * t - a[1]).abs() < 0.015;
        droit(self.bas, r.bas) && droit(self.haut, r.haut)
    }
}

impl Toiture {
    /// Toit plat à l'altitude `z0`.
    pub fn plate(z0: f32) -> Toiture {
        Toiture { ailes: Vec::new(), decoupe: Vec::new(), z0 }
    }

    /// Vrai si le toit est plat.
    pub fn est_plate(&self) -> bool {
        self.ailes.is_empty()
    }

    /// Altitude du toit au-dessus de `p` : la plus haute des ailes qui le couvrent.
    pub fn z(&self, p: P2) -> f32 {
        let sur = |tol: f32| self.ailes.iter().filter(|a| a.couvre(p, tol)).map(|a| a.z(p)).fold(f32::MIN, f32::max);
        let z = sur(0.02);
        if z > f32::MIN {
            return z;
        }
        self.ailes.first().map_or(self.z0, |a| a.z(p))
    }

    /// Altitude la plus haute.
    pub fn sommet(&self) -> f32 {
        self.ailes.iter().map(|a| a.zr).fold(self.z0, f32::max)
    }

    /// Haut d'un mur de `a` à `b` : ligne brisée (distance depuis `a`, altitude).
    pub fn profil(&self, a: P2, b: P2) -> Vec<P2> {
        let l = dist(a, b);
        if self.est_plate() {
            return vec![[0.0, self.z0], [l, self.z0]];
        }
        let n = ((l / 0.1) as usize).clamp(8, 160);
        let q: Vec<P2> = (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                [l * t, self.z([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])]
            })
            .collect();
        let mut garde = vec![0];
        simplifier(&q, 0, n, &mut garde);
        garde.into_iter().map(|i| q[i]).collect()
    }

    /// Faces visibles : chaque pan, moins ce que cachent les autres ailes.
    pub fn faces(&self) -> Vec<Face> {
        let mut out = Vec::new();
        for (i, a) in self.ailes.iter().enumerate() {
            for f in a.faces_brutes(i) {
                let p = a.plans[f.plan];
                let mut morceaux = vec![f];
                for (o, autre) in self.ailes.iter().enumerate().filter(|(o, _)| *o != i) {
                    // Deux pans confondus : la première aile l'emporte.
                    let e = if o < i { 2e-3 } else { -2e-3 };
                    let mut region: Vec<(P2, f32)> =
                        autre.plans.iter().map(|q| ([q.g[0] - p.g[0], q.g[1] - p.g[1]], q.c - p.c + e)).collect();
                    // Ses murs, pas son débord : sous un débord plus haut, le pan continue.
                    region.extend(aretes(&autre.murs).map(|(a, b)| {
                        let g = [a[1] - b[1], b[0] - a[0]];
                        (g, -g[0] * a[0] - g[1] * a[1])
                    }));
                    morceaux = morceaux.into_iter().flat_map(|f| f.moins(&region)).collect();
                }
                out.extend(morceaux);
            }
        }
        if self.decoupe.is_empty() { out } else { self.decouper(&out) }
    }

    /// Le toit garde ce point : dans la découpe, s'il en a une.
    pub fn garde(&self, q: P2) -> bool {
        self.decoupe.is_empty() || self.decoupe.iter().any(|t| dedans(q, &t.map(|c| c.0)))
    }

    /// Murs intérieurs qui dépassent des ailes plus basses : bouts d'une aile contre une autre.
    pub fn refends(&self) -> Vec<Refend> {
        let mut out: Vec<Refend> = Vec::new();
        if self.ailes.len() < 2 {
            return out;
        }
        for (i, aile) in self.ailes.iter().enumerate() {
            for (a, b) in aretes(&aile.murs) {
                let l = dist(a, b).max(1e-3);
                let n = ((l / 0.25) as usize).clamp(4, 60);
                let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
                // Juste dedans : cette aile ; juste dehors : les autres.
                let point = |k: usize, d: f32| {
                    let s = l * k as f32 / n as f32;
                    [a[0] + u[0] * s + u[1] * d, a[1] + u[1] * s - u[0] * d]
                };
                let bas = |k: usize| {
                    let q = point(k, 0.03);
                    let autres = self.ailes.iter().enumerate().filter(|(j, o)| *j != i && o.couvre(q, 0.0));
                    autres.map(|(_, o)| o.z(q)).fold(f32::MIN, f32::max)
                };
                let mut suite = false;
                for k in 0..n {
                    let mur = [point(k, 0.0), point(k + 1, 0.0)];
                    let (za, zb) = (bas(k), bas(k + 1));
                    let (ha, hb) = (aile.z(point(k, -0.02)), aile.z(point(k + 1, -0.02)));
                    let vu =
                        za.min(zb) > f32::MIN && (ha - za).max(hb - zb) >= 0.03 && mur.iter().all(|q| self.garde(*q));
                    if !vu {
                        suite = false;
                        continue;
                    }
                    let r = Refend { mur, bas: [za.min(ha), zb.min(hb)], haut: [ha, hb] };
                    match out.last_mut().filter(|_| suite) {
                        Some(d) if d.prolonge(&r) => (d.mur[1], d.bas[1], d.haut[1]) = (r.mur[1], r.bas[1], r.haut[1]),
                        _ => out.push(r),
                    }
                    suite = true;
                }
            }
        }
        out
    }

    /// Faces coupées par l'emprise.
    fn decouper(&self, faces: &[Face]) -> Vec<Face> {
        let mut out = Vec::new();
        for f in faces {
            for t in &self.decoupe {
                let mut g = f.clone();
                for k in 0..3 {
                    let ((a, dehors), (b, _)) = (t[k], t[(k + 1) % 3]);
                    let n = [a[1] - b[1], b[0] - a[0]];
                    let bord = if dehors { Bord::Dehors(k) } else { Bord::Interne };
                    g = g.couper(n, -n[0] * a[0] - n[1] * a[1], bord);
                }
                if g.valide() {
                    out.push(g);
                }
            }
        }
        out
    }
}

/// Points à garder d'une ligne brisée, à 1,2 cm près (Douglas-Peucker).
fn simplifier(q: &[P2], i: usize, j: usize, garde: &mut Vec<usize>) {
    let droite = |k: usize| q[i][1] + (q[j][1] - q[i][1]) * (k - i) as f32 / (j - i).max(1) as f32;
    let pire = (i + 1..j).map(|k| (k, (q[k][1] - droite(k)).abs())).max_by(|a, b| a.1.total_cmp(&b.1));
    match pire {
        Some((k, e)) if e > 0.012 => {
            simplifier(q, i, k, garde);
            simplifier(q, k, j, garde);
        }
        _ => garde.push(j),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(f: &[Face]) -> f32 {
        f.iter().map(|f| aire(&f.points())).sum()
    }

    fn deux_pans() -> Aile {
        Aile::pans(Rect::droit([-5.0, 5.0], [-3.0, 3.0]), 4.0, 2.4, [None; 2], [0.3, 0.1, 0.3, 0.1])
    }

    #[test]
    fn maison_simple() {
        let t = Toiture { ailes: vec![deux_pans()], ..Toiture::default() };
        let f = t.faces();
        assert_eq!(f.len(), 2);
        assert!((plan(&f) - 10.2 * 6.6).abs() < 1e-2);
        assert!((t.z([0.0, 0.0]) - 6.4).abs() < 1e-4 && (t.z([0.0, 3.0]) - 4.0).abs() < 1e-4);
        // Pignon : une pointe ; long pan : droit.
        let p = t.profil([5.0, -3.0], [5.0, 3.0]);
        assert_eq!(p.len(), 3);
        assert!((p[1][0] - 3.0).abs() < 0.06 && (p[1][1] - 6.4).abs() < 0.05);
        assert_eq!(t.profil([-5.0, -3.0], [5.0, -3.0]).len(), 2);
        // Un seul faîtage, vu des deux pans.
        let aretes = f.iter().flat_map(Face::cotes).filter(|c| matches!(c.2, Bord::Arete(_))).count();
        assert_eq!(aretes, 2);
    }

    #[test]
    fn croupes_et_demi_croupes() {
        let r = Rect::droit([-6.0, 6.0], [-3.0, 3.0]);
        let entiere = Aile::pans(r, 3.0, 3.0, [Some(Croupe { depart: 0.0, recul: 3.0 }); 2], [0.3; 4]);
        assert!((entiere.z([6.0, 0.0]) - 3.0).abs() < 1e-4 && (entiere.z([3.0, 0.0]) - 6.0).abs() < 1e-4);
        let t = Toiture { ailes: vec![entiere], ..Toiture::default() };
        assert_eq!(t.faces().len(), 4);
        assert_eq!(t.profil([6.0, -3.0], [6.0, 3.0]).len(), 2, "égout horizontal sous une croupe entière");
        let demi = Aile::pans(r, 3.0, 3.0, [Some(Croupe { depart: 0.5, recul: 1.0 }), None], [0.3; 4]);
        let t = Toiture { ailes: vec![demi], ..Toiture::default() };
        assert_eq!(t.faces().len(), 3);
        assert_eq!(t.profil([6.0, -3.0], [6.0, 3.0]).len(), 4, "pignon coupé");
    }

    #[test]
    fn ailes_en_equerre() {
        // Une aile basse, faîtage perpendiculaire, prolongée sous le grand toit.
        let a = Aile::pans(Rect::droit([-8.0, 8.0], [-4.0, 4.0]), 5.0, 4.0, [None; 2], [0.0; 4]);
        let b = Aile::pans(Rect::droit([-10.0, 0.0], [2.0, 6.0]).tourne().tourne(), 5.0, 2.0, [None; 2], [0.0; 4]);
        let r = Rect { c: [4.0, -5.0], a: [0.0, 1.0], l: 5.0, w: 2.0 };
        let c = Aile::pans(r, 5.0, 2.0, [None; 2], [0.0; 4]);
        let t = Toiture { ailes: vec![a.clone(), c], ..Toiture::default() };
        let f = t.faces();
        // Emprise couverte une fois : 16 × 8, plus 4 × 6 dehors.
        assert!((plan(&f) - (128.0 + 24.0)).abs() < 0.05, "{}", plan(&f));
        for face in &f {
            let q = face.points();
            let n = q.len() as f32;
            let m = [q.iter().map(|p| p[0]).sum::<f32>() / n, q.iter().map(|p| p[1]).sum::<f32>() / n];
            let z = t.ailes[face.aile].plans[face.plan].z(m);
            assert!((z - t.z(m)).abs() < 5e-3, "face cachée en {m:?} : {z} contre {}", t.z(m));
        }
        // Deux ailes confondues ne se dessinent pas deux fois.
        let double = Toiture { ailes: vec![a.clone(), a], ..Toiture::default() };
        assert!((plan(&double.faces()) - 128.0).abs() < 0.05);
        assert!(b.z([-5.0, 4.0]) > 6.9);
    }

    #[test]
    fn debord_au_dessus_d_une_aile() {
        // Un appentis plus haut que l'égout du grand toit : le pan continue sous son débord, et un
        // refend ferme l'écart au droit de son mur.
        let a = Aile::pans(Rect::droit([-5.0, 5.0], [-3.0, 3.0]), 4.0, 1.5, [None; 2], [0.0; 4]);
        let r = Rect { c: [0.0, -3.0], a: [0.0, 1.0], l: 2.0, w: 2.0 };
        let b = Aile::appentis(r, 4.0, 0.35, [0.5, 0.0, 0.5, 0.3]);
        let t = Toiture { ailes: vec![a, b], ..Toiture::default() };
        let sous = t.faces().iter().filter(|f| f.aile == 0).any(|f| {
            let q = f.points();
            dedans([2.25, -2.8], &q)
        });
        assert!(sous, "le grand pan manque sous le débord");
        let cotes = t.refends().iter().filter(|r| r.mur.iter().all(|p| (p[0] - 2.0).abs() < 1e-3)).count();
        assert!(cotes >= 1, "{:?}", t.refends());
        assert!(t.refends().len() < 12, "pans alignés réunis");
        assert!(t.refends().iter().all(|r| r.haut[0] >= r.bas[0] && r.haut[1] >= r.bas[1]));
    }

    #[test]
    fn mansarde_et_appentis() {
        let r = Rect::droit([-6.0, 6.0], [-5.0, 5.0]);
        let m = Aile::mansarde(r, 18.0, [3.0, 1.0, 4.0], [false; 2], [0.0; 4]);
        assert!((m.z([0.0, -5.0]) - 18.0).abs() < 1e-3 && (m.z([0.0, -4.0]) - 21.0).abs() < 1e-3);
        assert!((m.z([0.0, 0.0]) - 22.0).abs() < 1e-3);
        let t = Toiture { ailes: vec![m], ..Toiture::default() };
        assert_eq!(t.faces().len(), 4);
        assert!((plan(&t.faces()) - 120.0).abs() < 0.05);
        let a = Aile::appentis(Rect { c: [0.0, 0.0], a: [0.0, 1.0], l: 1.5, w: 3.0 }, 2.5, 0.3, [0.2; 4]);
        assert!((a.z([0.0, -1.5]) - 2.5).abs() < 1e-4 && (a.z([2.0, 1.5]) - 3.4).abs() < 1e-4);
    }

    #[test]
    fn emprise_convexe_de_travers() {
        // Parcelle en trapèze : deux égouts non parallèles, deux pignons.
        let p = [[0.0, 0.0], [8.0, 0.0], [7.0, 10.0], [1.0, 9.0]];
        let a = Aile::convexe(&p, &[1, 3], 6.0, 2.0, &[0.0; 4]);
        assert!(a.faite.is_some() && a.zr > 7.0 && a.zr < 9.5, "{}", a.zr);
        let t = Toiture { ailes: vec![a], ..Toiture::default() };
        assert!((plan(&t.faces()) - aire(&p)).abs() < 0.05);
        assert!((t.z([7.5, 5.0]) - 6.0).abs() < 1e-3, "égout de niveau");
    }

    #[test]
    fn decoupe_par_l_emprise() {
        let mut t = Toiture { ailes: vec![deux_pans()], ..Toiture::default() };
        t.decoupe = vec![[([0.0, 0.0], true), ([4.0, 0.0], false), ([0.0, 2.0], true)]];
        let f = t.faces();
        assert!((plan(&f) - 4.0).abs() < 1e-3);
        assert!(f.iter().flat_map(Face::cotes).any(|c| matches!(c.2, Bord::Dehors(_))));
    }
}
