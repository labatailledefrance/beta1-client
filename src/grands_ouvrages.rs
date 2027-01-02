//! Grands ouvrages célèbres (C-09) : ponts à haubans, suspendus, levants ou en arc, que le mod
//! décrit en données et que le client maille ici, **entiers et une seule fois**. La chaussée, ses
//! marquages et ses garde-corps restent ceux des tiles ; leurs piles générées ne sont pas
//! dessinées ([`crate::routes::Reglages`]).
//!
//! Un ouvrage ne dépend d'aucune tile : ses pylônes se voient de loin, avant que le relief à son
//! pied ne soit chargé. Le poser ([`poser`]) ne demande que l'affichage du serveur.
//!
//! Analogie : les tiles livrent la route par morceaux, à la demande ; l'ouvrage est un objet du
//! cluster entier, déclaré une fois et visible de tous les namespaces.

use std::collections::BTreeMap;

use beta1_common::affichage::Teinte;
use beta1_common::affichage::grands_ouvrages::{Arc, Barre, GrandOuvrage, Haubans, Pile, Poutre, Pylone, Suspension};
use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use bevy::prelude::*;

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::relief::{self, Maillage, lineaire};
use crate::routes::{facette, profil};
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Le dessus d'une poutre sous la chaussée (part de l'épaisseur du tablier des tiles) : dans le
/// tablier, sans dépasser.
const SOUS_LA_CHAUSSEE: f32 = 0.5;
/// Longueur d'une tranche de poutre pleine (m) : elle suit la pente et la courbe de l'axe.
const TRANCHE: f32 = 8.0;
/// Bas d'une poutre pleine, part de sa largeur : les flancs d'un caisson sont inclinés.
const BAS_DE_CAISSON: f32 = 0.62;
/// Teinte du dessus des poutres (l'asphalte, vu de loin sans les tiles).
const ASPHALTE: Teinte = [84, 84, 86];
/// Diamètre d'un câble à l'écran, au moins (m) : plus fin, il scintille.
const CABLE_MIN: f32 = 0.3;
/// Épaisseur des membrures d'un treillis : part de sa hauteur, et au moins (m).
const MEMBRURE: (f32, f32) = (0.09, 0.35);
/// De part et d'autre de l'axe.
const DES_DEUX_COTES: &[f32] = &[1.0, -1.0];
/// Côtés d'une barre ronde.
const COTES: usize = 12;
/// Morceaux d'un arc.
const MORCEAUX_ARC: usize = 32;
/// Distance d'un point de l'axe à la caméra au-delà de laquelle l'ouvrage n'est plus gardé, en
/// part de l'horizon : une marge, sinon il serait refait à chaque aller et retour.
const OUBLI: f32 = 1.5;

/// Mètres d'une longueur ou d'une altitude de l'affichage (cm).
fn m(cm: u32) -> f32 {
    cm as f32 / 100.0
}

/// Mètres d'un nombre signé de l'affichage (cm).
fn ms(cm: i32) -> f32 {
    cm as f32 / 100.0
}

fn paire(v: [u32; 2]) -> [f32; 2] {
    v.map(m)
}

/// `a` vers `b`, à la part `t`.
fn entre(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Tile du milieu de l'axe, dont le centre est l'origine du maillage.
pub fn tile(o: &GrandOuvrage) -> Option<TileId> {
    let p = o.axe[o.axe.len() / 2];
    let cote = TILE_SIZE as i32 * 100;
    TileId::from_zone(o.zone, p[0].div_euclid(cote), p[1].div_euclid(cote))
}

/// Un point de l'axe : position (m, locale), direction (unitaire, à plat).
#[derive(Clone, Copy)]
struct Repere {
    p: [f32; 3],
    u: [f32; 2],
}

impl Repere {
    /// Point `v` de ce repère (le long de l'axe, en travers vers la gauche, au-dessus de la
    /// chaussée) ; `sens` : −1 retourne le long de l'axe (un appui de la seconde moitié).
    fn point(&self, v: [f32; 3], sens: f32) -> [f32; 3] {
        let (l, t) = (v[0] * sens, v[1]);
        [self.p[0] + self.u[0] * l - self.u[1] * t, self.p[1] + self.u[1] * l + self.u[0] * t, self.p[2] + v[2]]
    }
}

/// Maillage en cours : l'axe en mètres, l'abscisse de chaque appui.
struct Chantier<'a> {
    o: &'a GrandOuvrage,
    axe: Vec<[f32; 3]>,
    /// Abscisse de chaque point de l'axe (m).
    s: Vec<f32>,
    /// Abscisse de chaque appui (m).
    appuis: Vec<f32>,
    /// Dessus des poutres sous la chaussée (m).
    jeu: f32,
    sortie: Maillage,
}

/// Maille l'ouvrage, local au centre de sa tile ([`tile`]) ; `tablier` : épaisseur (m) de celui
/// des tiles, où se cache le dessus des poutres.
pub fn mailler(o: &GrandOuvrage, tablier: f32) -> Maillage {
    let mut c = Chantier::new(o, tablier);
    for p in &o.poutres {
        c.poutre(p);
    }
    for p in &o.piles {
        c.piles(p);
    }
    for p in &o.pylones {
        c.pylone(p);
    }
    if let Some(s) = &o.suspension {
        c.suspension(s);
    }
    for a in &o.arcs {
        c.arc(a);
    }
    c.sortie
}

impl<'a> Chantier<'a> {
    fn new(o: &'a GrandOuvrage, tablier: f32) -> Chantier<'a> {
        let cote = TILE_SIZE as i32 * 100;
        let milieu = o.axe[o.axe.len() / 2];
        let origine = [0, 1].map(|k| milieu[k].div_euclid(cote) * cote + cote / 2);
        let axe: Vec<[f32; 3]> =
            o.axe.iter().map(|p| [ms(p[0] - origine[0]), ms(p[1] - origine[1]), ms(p[2])]).collect();
        let mut s = vec![0.0f32];
        for w in axe.windows(2) {
            s.push(s[s.len() - 1] + (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
        }
        // Les travées sont mises à l'échelle de l'axe : 2 % d'écart au plus.
        let echelle = s[s.len() - 1] / o.travees.iter().map(|&t| m(t)).sum::<f32>();
        let mut appuis = vec![0.0f32];
        for &t in &o.travees {
            appuis.push(appuis[appuis.len() - 1] + m(t) * echelle);
        }
        Chantier { o, axe, s, appuis, jeu: tablier * SOUS_LA_CHAUSSEE, sortie: Maillage::default() }
    }

    fn longueur(&self) -> f32 {
        self.s[self.s.len() - 1]
    }

    fn appui(&self, k: u8) -> f32 {
        self.appuis[usize::from(k)]
    }

    /// Point de l'axe à l'abscisse `x`.
    fn repere(&self, x: f32) -> Repere {
        let k = self.s.partition_point(|&v| v < x).clamp(1, self.s.len() - 1);
        let (a, b) = (self.axe[k - 1], self.axe[k]);
        let l = (self.s[k] - self.s[k - 1]).max(1e-3);
        let t = ((x - self.s[k - 1]) / l).clamp(0.0, 1.0);
        Repere {
            p: [entre(a[0], b[0], t), entre(a[1], b[1], t), entre(a[2], b[2], t)],
            u: [(b[0] - a[0]) / l, (b[1] - a[1]) / l],
        }
    }

    /// Hauteur (m) de ce qu'il y a sous la chaussée à l'abscisse `x` : la poutre, ou le tablier
    /// des tiles seul.
    fn dessous(&self, x: f32) -> f32 {
        let dans = |p: &&Poutre| (self.appui(p.appuis[0]) - 0.1..=self.appui(p.appuis[1]) + 0.1).contains(&x);
        self.jeu + self.o.poutres.iter().find(dans).map_or(self.jeu, |p| m(p.hauteur))
    }

    /// Quadrilatère peint, tourné vers l'extérieur de la pièce de centre `centre`.
    fn face(&mut self, mut p: [[f32; 3]; 4], centre: Vec3, teinte: Teinte) {
        let v = p.map(Vec3::from_array);
        let normale = (v[2] - v[0]).cross(v[3] - v[1]);
        if normale.dot((v[0] + v[1] + v[2] + v[3]) / 4.0 - centre) < 0.0 {
            p.reverse();
        }
        let [r, g, b] = teinte.map(lineaire);
        facette(&mut self.sortie, p, [profil::PEINT, 0.0], [r, g, b, 1.0]);
    }

    /// Pièce entre deux sections de même nombre de sommets ; `bouts` : fermée (sections convexes).
    fn piece(&mut self, a: &[[f32; 3]], b: &[[f32; 3]], teinte: Teinte, bouts: bool) {
        let n = a.len();
        let centre = a.iter().chain(b).map(|&p| Vec3::from_array(p)).sum::<Vec3>() / (2 * n) as f32;
        for k in 0..n {
            let j = (k + 1) % n;
            self.face([a[k], a[j], b[j], b[k]], centre, teinte);
        }
        for s in [a, b].into_iter().filter(|_| bouts) {
            // Éventail de quadrilatères : un carré en fait un, un dodécagone cinq.
            for k in (1..n - 1).step_by(2) {
                self.face([s[0], s[k], s[k + 1], s[(k + 2) % n]], centre, teinte);
            }
        }
    }

    /// Câble ou membrure de `a` à `b`, de section carrée.
    fn cable(&mut self, a: [f32; 3], b: [f32; 3], diametre: f32, teinte: Teinte) {
        let (p, q) = (Vec3::from_array(a), Vec3::from_array(b));
        let Some(u) = (q - p).try_normalize() else { return };
        let w = u.any_orthonormal_vector();
        let v = u.cross(w);
        let r = diametre.max(CABLE_MIN) / 2.0;
        let coins = |c: Vec3| [w, v, -w, -v].map(|d| (c + d * r).to_array());
        self.piece(&coins(p), &coins(q), teinte, false);
    }

    /// Treillis le long de sections de quatre coins : membrures, cadres et diagonales alternées.
    fn treillis(&mut self, sections: &[[[f32; 3]; 4]], epaisseur: f32, teinte: Teinte) {
        for (n, w) in sections.windows(2).enumerate() {
            for k in 0..4 {
                let j = (k + 1) % 4;
                self.cable(w[0][k], w[1][k], epaisseur, teinte);
                let (a, b) = if n % 2 == 0 { (w[0][k], w[1][j]) } else { (w[0][j], w[1][k]) };
                self.cable(a, b, epaisseur * 0.7, teinte);
            }
        }
        for s in sections {
            for k in 0..4 {
                self.cable(s[k], s[(k + 1) % 4], epaisseur * 0.6, teinte);
            }
        }
    }

    fn poutre(&mut self, p: &Poutre) {
        let (x0, x1) = (self.appui(p.appuis[0]), self.appui(p.appuis[1]));
        let (demi, hauteur, jeu) = (m(p.largeur) / 2.0, m(p.hauteur), self.jeu);
        let pas = if p.treillis { hauteur } else { TRANCHE };
        let n = ((x1 - x0) / pas).ceil().max(1.0) as usize;
        let bas = if p.treillis { demi } else { demi * BAS_DE_CAISSON };
        let sections: Vec<[[f32; 3]; 4]> = (0..=n)
            .map(|k| {
                let r = self.repere(entre(x0, x1, k as f32 / n as f32));
                [(bas, -jeu - hauteur), (-bas, -jeu - hauteur), (-demi, -jeu), (demi, -jeu)]
                    .map(|(t, z)| r.point([0.0, t, z], 1.0))
            })
            .collect();
        if p.treillis {
            self.treillis(&sections, (hauteur * MEMBRURE.0).max(MEMBRURE.1), p.teinte);
        }
        for w in sections.windows(2) {
            let centre = w.iter().flatten().map(|&q| Vec3::from_array(q)).sum::<Vec3>() / 8.0;
            for k in 0..4 {
                // Le dessus porte la chaussée ; un treillis n'a que lui de plein.
                let (j, dessus) = ((k + 1) % 4, k == 2);
                if dessus || !p.treillis {
                    let teinte = if dessus { ASPHALTE } else { p.teinte };
                    self.face([w[0][k], w[1][k], w[1][j], w[0][j]], centre, teinte);
                }
            }
        }
    }

    /// Piles d'une partie de l'ouvrage, sauf là où un pylône descend au sol et sous un arc.
    fn piles(&mut self, p: &Pile) {
        for k in p.appuis[0]..=p.appuis[1] {
            let au_sol = |y: &Pylone| !y.sur_pile && y.appuis.contains(&k);
            let sous_arc = |a: &Arc| a.appuis[0] < k && k < a.appuis[1];
            if self.o.pylones.iter().any(au_sol) || self.o.arcs.iter().any(sous_arc) {
                continue;
            }
            let x = self.appui(k);
            let r = self.repere(x);
            let (haut, bas) = (-self.dessous(x), ms(p.fond) - r.p[2]);
            if haut - bas < 1.0 {
                continue;
            }
            let cotes = if p.ecart > 0 { DES_DEUX_COTES } else { &[0.0] };
            for cote in cotes {
                self.pile(p, &r, cote * m(p.ecart), haut, bas);
            }
        }
    }

    /// Une pile à l'écart `t` de l'axe, de `bas` à `haut` (m, depuis la chaussée).
    fn pile(&mut self, p: &Pile, r: &Repere, t: f32, haut: f32, bas: f32) {
        let ([hl, ht], [bl, bt]) = (paire(p.haut), paire(p.bas));
        let section = |z: f32| {
            let f = (haut - z) / (haut - bas);
            [entre(hl, bl, f), entre(ht, bt, f)]
        };
        // Quatre coins à la hauteur `z`, décalés de `l` le long de l'axe, sur la part `part` de la
        // section.
        let coins = |z: f32, l: f32, part: f32| {
            let [a, b] = section(z).map(|v| v / 2.0);
            let a = a * part;
            [(-a, -b), (a, -b), (a, b), (-a, b)].map(|(x, y)| r.point([l + x, t + y, z], 1.0))
        };
        let nu = (haut - m(p.fourche)).max(bas);
        if p.treillis {
            let n = ((haut - bas) / ((hl + bl) / 2.0).max(1.0)).ceil().clamp(1.0, 64.0) as usize;
            let sections: Vec<_> = (0..=n).map(|k| coins(entre(bas, haut, k as f32 / n as f32), 0.0, 1.0)).collect();
            self.treillis(&sections, (hl * MEMBRURE.0).max(MEMBRURE.1), p.teinte);
        } else if nu > bas {
            self.piece(&coins(bas, 0.0, 1.0), &coins(nu, 0.0, 1.0), p.teinte, true);
        }
        // Fourche : deux fûts de part et d'autre, chacun un peu plus du quart de la section.
        if p.fourche > 0 && !p.treillis {
            for cote in [-1.0, 1.0] {
                let fut = |z: f32| coins(z, cote * section(z)[0] * 0.36, 0.28);
                self.piece(&fut(nu), &fut(haut), p.teinte, true);
            }
        }
    }

    fn pylone(&mut self, p: &Pylone) {
        for &k in &p.appuis {
            let x = self.appui(k);
            // « Vers le milieu de l'ouvrage » : à rebours de l'axe dans la seconde moitié.
            let sens = if x <= self.longueur() / 2.0 { 1.0 } else { -1.0 };
            for b in &p.barres {
                self.barre(b, x, sens);
            }
            if let Some(h) = &p.haubans {
                self.haubans(h, x, sens);
            }
        }
    }

    /// Une barre et ses symétriques, au pylône d'abscisse `x`.
    fn barre(&mut self, b: &Barre, x: f32, sens: f32) {
        let r = self.repere(x);
        let (de, a) = (b.de.map(ms), b.a.map(ms));
        let d = [0, 1, 2].map(|k| (a[k] - de[k]).abs());
        // Directions de la section : les deux autres que celle où la barre s'étend le plus.
        let [i, j] = if d[2] >= d[0] && d[2] >= d[1] {
            [0, 1]
        } else if d[1] >= d[0] {
            [0, 2]
        } else {
            [1, 2]
        };
        let contour: Vec<[f32; 2]> = if b.ronde {
            (0..COTES)
                .map(|k| (k as f32 * std::f32::consts::TAU / COTES as f32).sin_cos())
                .map(|(s, c)| [c, s])
                .collect()
        } else {
            vec![[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
        };
        let [en_travers, le_long] = b.miroir.map(|double| if double { DES_DEUX_COTES } else { &[1.0] });
        for my in en_travers {
            for mx in le_long {
                let section = |p: [f32; 3], s: [u32; 2]| -> Vec<[f32; 3]> {
                    let [si, sj] = paire(s);
                    let coin = |c: &[f32; 2]| {
                        let mut q = [p[0] * mx, p[1] * my, p[2]];
                        q[i] += c[0] * si / 2.0;
                        q[j] += c[1] * sj / 2.0;
                        r.point(q, sens)
                    };
                    contour.iter().map(coin).collect()
                };
                self.piece(&section(de, b.sections[0]), &section(a, b.sections[1]), b.teinte, true);
            }
        }
    }

    /// Haubans du pylône d'abscisse `x` : côté rive, puis côté milieu.
    fn haubans(&mut self, h: &Haubans, x: f32, sens: f32) {
        let r = self.repere(x);
        let ([bas, haut], [au_tablier, en_tete]) = (paire(h.tete), paire(h.ecart));
        let decalage = h.decalage.map(ms);
        let nappes = if au_tablier > 0.0 { DES_DEUX_COTES } else { &[0.0] };
        for (cote, n, pas) in [(-1.0, h.nombre[0], m(h.pas[0])), (1.0, h.nombre[1], m(h.pas[1]))] {
            for k in 0..n {
                let au_sol = x + cote * sens * (m(h.premier) + f32::from(k) * pas);
                if !(0.0..=self.longueur()).contains(&au_sol) {
                    continue;
                }
                let f = f32::from(k) / f32::from(n.max(2) - 1);
                let (z, d) = (entre(bas, haut, f), entre(decalage[0], decalage[1], f));
                let pied = self.repere(au_sol);
                for t in nappes {
                    let tete = r.point([0.0, t * en_tete + d, z], 1.0);
                    self.cable(tete, pied.point([0.0, t * au_tablier, 0.0], 1.0), m(h.diametre), h.teinte);
                }
            }
        }
    }

    /// Altitude du câble porteur à l'abscisse `x` : une parabole entre les pylônes, et de même
    /// tension au-delà, jusqu'à ses ancrages.
    fn cable_porteur(&self, s: &Suspension, x: f32) -> f32 {
        let (x1, x2) = (self.appui(s.pylones[0]), self.appui(s.pylones[1]));
        let (x0, x3) = (self.appui(s.ancrages[0]), self.appui(s.ancrages[1]));
        let tete = ms(s.tete);
        let creux = self.repere((x1 + x2) / 2.0).p[2] + m(s.milieu);
        if (x1..=x2).contains(&x) {
            let f = (2.0 * x - x1 - x2) / (x2 - x1);
            return entre(creux, tete, f * f);
        }
        let (ancrage, pylone) = if x < x1 { (x0, x1) } else { (x3, x2) };
        let fleche = 4.0 * (tete - creux) / (x2 - x1).powi(2) * (x - ancrage) * (pylone - x);
        entre(self.repere(ancrage).p[2], tete, (x - ancrage) / (pylone - ancrage)) - fleche
    }

    fn suspension(&mut self, s: &Suspension) {
        let (x0, x3) = (self.appui(s.ancrages[0]), self.appui(s.ancrages[1]));
        let pylones = s.pylones.map(|k| self.appui(k));
        let n = ((x3 - x0) / m(s.pas)).ceil().clamp(1.0, 512.0) as usize;
        // Une suspente par pas ; un point du câble de plus en tête de chaque pylône.
        let mut points: Vec<f32> = (0..=n).map(|k| entre(x0, x3, k as f32 / n as f32)).chain(pylones).collect();
        points.sort_by(f32::total_cmp);
        let [cable, suspente] = paire(s.diametres);
        for t in [m(s.ecart), -m(s.ecart)] {
            let mut avant = None;
            for &x in &points {
                let pied = self.repere(x).point([0.0, t, 0.0], 1.0);
                let p = [pied[0], pied[1], self.cable_porteur(s, x)];
                if let Some(q) = avant.replace(p) {
                    self.cable(q, p, cable, s.teinte);
                }
                if p[2] - pied[2] > 1.5 && pylones.iter().all(|y| (y - x).abs() > 3.0) {
                    self.cable(p, pied, suspente, s.teinte);
                }
            }
        }
    }

    fn arc(&mut self, a: &Arc) {
        let (x0, x1) = (self.appui(a.appuis[0]), self.appui(a.appuis[1]));
        let (altitudes, epaisseurs, largeurs) = (a.altitudes.map(ms), paire(a.epaisseurs), paire(a.largeurs));
        // À la part `t` de l'ouverture : 0 aux naissances, 1 à la clé.
        let montee = |t: f32| 1.0 - (2.0 * t - 1.0).powi(2);
        let sections: Vec<[[f32; 3]; 4]> = (0..=MORCEAUX_ARC)
            .map(|k| {
                let t = k as f32 / MORCEAUX_ARC as f32;
                let (r, f) = (self.repere(entre(x0, x1, t)), montee(t));
                let z = entre(altitudes[0], altitudes[1], f) - r.p[2];
                let e = entre(epaisseurs[0], epaisseurs[1], f) / 2.0;
                let l = entre(largeurs[0], largeurs[1], f) / 2.0;
                [(l, z - e), (-l, z - e), (-l, z + e), (l, z + e)].map(|(y, z)| r.point([0.0, y, z], 1.0))
            })
            .collect();
        if a.treillis {
            self.treillis(&sections, (epaisseurs[1] * MEMBRURE.0).max(MEMBRURE.1), a.teinte);
        } else {
            for w in sections.windows(2) {
                self.piece(&w[0], &w[1], a.teinte, false);
            }
        }
        if a.montants == 0 {
            return;
        }
        let n = ((x1 - x0) / m(a.montants)).round().max(1.0) as usize;
        for k in 1..n {
            let t = k as f32 / n as f32;
            let (x, f) = (entre(x0, x1, t), montee(t));
            let r = self.repere(x);
            let haut = -self.dessous(x);
            let bas = entre(altitudes[0], altitudes[1], f) + entre(epaisseurs[0], epaisseurs[1], f) / 2.0 - r.p[2];
            if haut - bas < 0.5 {
                continue;
            }
            let (l, d) = (largeurs[1] * 0.4, 0.6);
            let coins = |z: f32| [(-d, -l), (d, -l), (d, l), (-d, l)].map(|(x, y)| r.point([x, y, z], 1.0));
            self.piece(&coins(bas - 0.5), &coins(haut), a.teinte, true);
        }
    }
}

/// Ouvrages posés, par rang dans l'affichage dont ils viennent.
#[derive(Resource, Default)]
struct Poses {
    /// Ouvrages de l'affichage : un autre serveur en a d'autres.
    source: Vec<GrandOuvrage>,
    entites: BTreeMap<usize, (TileId, Entity)>,
}

/// Grands ouvrages à l'écran.
pub struct GrandsOuvragesPlugin;

impl Plugin for GrandsOuvragesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Poses>().add_systems(Update, poser.in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Position d'un point donné dans la projection de sa zone (cm).
pub(crate) fn lieu(zone: u8, p: [i32; 2]) -> Option<Pos> {
    let cote = TILE_SIZE as i32 * 100;
    let tile = TileId::from_zone(zone, p[0].div_euclid(cote), p[1].div_euclid(cote))?;
    Some(Pos { tile, local: p.map(|x| ms(x.rem_euclid(cote) - cote / 2)) })
}

/// Distance (m) d'un point au plus proche point de l'axe.
fn distance(o: &GrandOuvrage, p: Pos) -> f32 {
    let point = |a: &[i32; 3]| Some(p.distance(lieu(o.zone, [a[0], a[1]])?));
    o.axe.iter().filter_map(point).fold(f32::INFINITY, f32::min)
}

/// Pose chaque ouvrage à portée de l'horizon, une fois ; le suit quand l'origine du rendu est
/// recalée (C-01) ; le cache quand la carte ou le globe remplace le relief ; le rend au loin.
fn poser(
    mut commands: Commands,
    mut poses: ResMut<Poses>,
    (etat, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    fenetres: Query<&Window>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut places: Query<(&mut Transform, &mut Visibility, &Mesh3d), Without<CameraPrincipale>>,
) {
    let (Some(a), Some(v), Some(materiau)) = (&etat.0.affichage, &vue.0, terrain.materiau_routes()) else { return };
    let ouvrages = a.grands_ouvrages();
    let change = poses.source != ouvrages;
    let visible = !globe.actif() && v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= relief::VISIBLE;
    let horizon = relief::horizon();
    let loin = |k: usize| change || ouvrages.get(k).is_none_or(|o| distance(o, v.centre) > horizon * OUBLI);
    poses.entites.retain(|&k, (_, e)| {
        if !loin(k) {
            return true;
        }
        if let Ok((_, _, h)) = places.get(*e) {
            meshes.remove(&h.0);
        }
        commands.entity(*e).despawn();
        false
    });
    if change {
        poses.source = ouvrages.to_vec();
    }
    for (tile, e) in poses.entites.values() {
        let Ok((mut t, mut vis, _)) = places.get_mut(*e) else { continue };
        let c = v.monde(Pos { tile: *tile, local: [0.0, 0.0] });
        let place = Vec3::new(c[0], c[1], 0.0);
        if t.translation != place {
            t.translation = place;
        }
        let voulue = if visible { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != voulue {
            *vis = voulue;
        }
    }
    if !visible {
        return;
    }
    // Un seul maillage par image : quelques millisecondes pour le plus long.
    let a_poser = |k: &usize| !poses.entites.contains_key(k) && distance(&ouvrages[*k], v.centre) <= horizon;
    let Some(k) = (0..ouvrages.len()).find(a_poser) else { return };
    let Some(tile) = tile(&ouvrages[k]) else { return };
    let tablier = a.marquage().ouvrages.tablier as f32 / 1000.0;
    let maillage = meshes.add(crate::terrain::mesh(mailler(&ouvrages[k], tablier)));
    let c = v.monde(Pos { tile, local: [0.0, 0.0] });
    let e = commands.spawn((Mesh3d(maillage), MeshMaterial3d(materiau), Transform::from_xyz(c[0], c[1], 0.0))).id();
    poses.entites.insert(k, (tile, e));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pont suspendu de 300 m, à 50 m d'altitude, posé sur un arc et deux piles, de 0 à 300 m à
    /// l'est du centre d'une tile.
    fn ouvrage() -> GrandOuvrage {
        let teinte = [128; 3];
        GrandOuvrage {
            id: "essai".into(),
            ponts: vec![7],
            zone: 0,
            axe: vec![[14_650_000, 683_650_000, 5_000], [14_680_000, 683_650_000, 5_000]],
            travees: vec![5_000, 20_000, 5_000],
            poutres: vec![Poutre { appuis: [0, 3], largeur: 1_200, hauteur: 300, treillis: false, teinte }],
            piles: vec![Pile {
                appuis: [1, 2],
                haut: [200, 600],
                bas: [300, 800],
                fond: -1_000,
                fourche: 0,
                ecart: 0,
                treillis: false,
                teinte,
            }],
            pylones: vec![Pylone {
                appuis: vec![1, 2],
                sur_pile: true,
                barres: vec![Barre {
                    de: [0, 700, 0],
                    a: [500, 600, 4_000],
                    sections: [[200, 100]; 2],
                    miroir: [true, false],
                    ronde: true,
                    teinte,
                }],
                haubans: None,
            }],
            suspension: Some(Suspension {
                pylones: [1, 2],
                ancrages: [0, 3],
                tete: 9_000,
                milieu: 300,
                ecart: 600,
                pas: 1_000,
                diametres: [50, 10],
                teinte,
            }),
            arcs: Vec::new(),
        }
    }

    fn bornes(m: &Maillage, k: usize) -> (f32, f32) {
        m.positions.iter().map(|p| p[k]).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)))
    }

    #[test]
    fn a_sa_place_et_a_sa_taille() {
        let o = ouvrage();
        assert!(o.valide());
        // Le milieu de l'axe est son second point, dans la tile (146, 6836).
        assert_eq!(tile(&o), TileId::from_zone(0, 146, 6836));
        let m = mailler(&o, 1.4);
        let (x, y, z) = (bornes(&m, 0), bornes(&m, 1), bornes(&m, 2));
        assert!((x.0 - 0.0).abs() < 0.5 && (x.1 - 300.0).abs() < 0.5, "{x:?}");
        // Pieds des pylônes à 7 m de l'axe, large d'un mètre.
        assert!((y.1 - 7.5).abs() < 0.05 && (y.0 + 7.5).abs() < 0.05, "{y:?}");
        // Du fond des piles à la tête des pylônes, câble compris.
        assert!((z.0 + 10.0).abs() < 1e-3 && (90.0..90.6).contains(&z.1), "{z:?}");
        assert!(m.uv_b.iter().all(|u| u[0] == profil::PEINT));
        assert_eq!((m.normales.len(), m.couleurs.len()), (m.positions.len(), m.positions.len()));
        assert!(m.positions.iter().chain(&m.normales).flatten().all(|v| v.is_finite()));
    }

    /// Le dessus de la poutre regarde le ciel, son dessous le sol, quel que soit le sens de l'axe.
    #[test]
    fn faces_vers_l_exterieur() {
        let mut o = ouvrage();
        (o.piles, o.pylones, o.suspension) = (Vec::new(), Vec::new(), None);
        for _ in 0..2 {
            let m = mailler(&o, 1.4);
            let bas = bornes(&m, 2).0;
            for f in m.positions.chunks(4).zip(m.normales.chunks(4)) {
                let plate = f.0.iter().all(|p| (p[2] - f.0[0][2]).abs() < 1e-3);
                if plate {
                    assert_eq!(f.1[0][2].signum(), if f.0[0][2] > bas + 0.1 { 1.0 } else { -1.0 });
                }
            }
            o.axe.reverse();
        }
    }

    /// Le câble passe par la tête des pylônes, rejoint le tablier aux ancrages, et les pylônes de la
    /// seconde moitié penchent vers le milieu comme ceux de la première.
    #[test]
    fn cable_et_pylones_symetriques() {
        let o = ouvrage();
        let c = Chantier::new(&o, 1.4);
        let s = o.suspension.unwrap();
        for (x, z) in [(0.0, 50.0), (50.0, 90.0), (150.0, 53.0), (250.0, 90.0), (300.0, 50.0)] {
            assert!((c.cable_porteur(&s, x) - z).abs() < 1e-2, "{x}");
        }
        assert!(c.cable_porteur(&s, 25.0) < 70.0, "le câble pend aussi dans les travées de rive");
        let mut seuls = o.clone();
        (seuls.poutres, seuls.piles, seuls.suspension) = (Vec::new(), Vec::new(), None);
        let (a, b) = bornes(&mailler(&seuls, 1.4), 0);
        assert!((a - 49.0).abs() < 0.1 && (b - 251.0).abs() < 0.1, "{a} {b}");
    }

    /// Un pylône posé au sol remplace la pile de son appui ; un arc, celles qu'il enjambe.
    #[test]
    fn piles_remplacees() {
        let sans = |o: &GrandOuvrage| bornes(&mailler(o, 1.4), 2).0 > 40.0;
        let mut o = ouvrage();
        assert!(!sans(&o));
        o.pylones[0].sur_pile = false;
        assert!(sans(&o));
        o.pylones.clear();
        o.arcs = vec![Arc {
            appuis: [0, 3],
            altitudes: [4_100, 4_500],
            epaisseurs: [50, 50],
            largeurs: [800, 600],
            montants: 0,
            treillis: true,
            teinte: [128; 3],
        }];
        assert!(sans(&o));
    }
}
