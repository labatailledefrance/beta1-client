//! Modèles des bâtiments à occuper (LOCATIONS, B-02) : gare, port, hôpital, base… Chacun se reconnaît d'abord à ce qui
//! dépasse de son toit ([`dessus`]) et à son nom en grandes lettres, puis à sa façade ([`dessiner`]).
//!
//! L'emprise est celle de la BD TOPO, quelconque : [`Ancres`] y cherche où planter une tour, un mât. Le dessus est le même
//! de près et de loin, aux petites pièces près : on reconnaît un port à deux kilomètres comme à cinquante mètres.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::corps::{Corps, Cote, distance};
use super::couverture::{Couverture, dalle, terrasse};
use super::famille::{Murs, Projet, facades, percer, perron, taille, uni};
use super::habitat::{BAIES, Baies, faitage, reguliere, toit};
use super::lettres;
use super::matiere::{Fini, Mat, fini};
use super::ouvertures::{Garde, Ouv, Porte, appui, encadrement, fond, vitre};
use super::silhouettes::{
    Vigie, autour, balisage, chateau_d_eau, cheminee, cube_a_croix, dome, echelle, fouet, helisurface, horloge,
    polygone, rambarde, sphere, titre, treillis,
};
use super::toits::Toiture;
use super::trousse::{P2, P3, Trousse, aretes, dedans, dist};
use super::usages::{atelier, boule, murs_de_halle, vitrage};
use super::vegetation::{herbes, lierre_au_hasard};
use super::vocation::Vocation;

const HAUT: P3 = [0.0, 0.0, 1.0];
/// Enseigne de toit, la même pour tous : fond et lettres.
const PANNEAU: [u32; 2] = [0x20344c, 0xf0ede2];
/// Ce qui se plante sur un toit y descend d'autant (m) : rien ne flotte au-dessus d'une pente.
const PRISE: f32 = 1.0;

/// Ce qui ne change pas d'une région à l'autre : murs, toit, couronnement, nom.
struct Livree {
    mur: Fini,
    toit: Fini,
    couronne: u32,
    nom: &'static str,
}

fn livree(v: Vocation) -> Livree {
    let gravier = fini(Mat::Gravier, 0x8d8a83);
    let (mur, toit, couronne, nom) = match v {
        Vocation::Mairie => (taille(0xd8ccb2), fini(Mat::Ardoise, 0x5c6068), 0xb0a894, "MAIRIE"),
        Vocation::Gare => (fini(Mat::Enduit, 0xd8c9a6), fini(Mat::Ardoise, 0x5c6068), 0x9a5a48, "GARE"),
        Vocation::Port => (fini(Mat::Enduit, 0xe2e1da), gravier, 0x2f5d8c, "PORT"),
        Vocation::Hopital => (fini(Mat::BetonLisse, 0xe4e3dd), gravier, 0x2a4f9a, "HÔPITAL"),
        Vocation::Militaire => (fini(Mat::Enduit, 0xb0a27e), gravier, 0x565b3a, "ARMÉE"),
        Vocation::Aerien => (fini(Mat::Panneau, 0xcdd1d2), gravier, 0xb8682c, "AÉRODROME"),
        Vocation::Centrale => (fini(Mat::Bac, 0x8d9eaa), gravier, 0x3d566a, "CENTRALE"),
        Vocation::Barrage => (fini(Mat::Beton, 0xb4afa3), gravier, 0xbf9a30, "BARRAGE"),
        Vocation::Petrole => (fini(Mat::Bac, 0xa8a598), gravier, 0xa3422e, "PÉTROLE"),
        Vocation::Armement => (fini(Mat::Brique, 0x98584a), fini(Mat::Mecanique, 0x8a5a48), 0x6a4238, "ARSENAL"),
        Vocation::Eau => (fini(Mat::Enduit, 0xd3dadc), gravier, 0x3a7ca5, "EAU"),
        Vocation::Transmissions => (fini(Mat::Beton, 0x9b9c90), gravier, 0x2f4a62, "CTM"),
    };
    Livree { mur, toit, couronne, nom }
}

/// Murs et toit d'un lieu.
pub fn teintes(v: Vocation) -> [Fini; 2] {
    let l = livree(v);
    [l.mur, l.toit]
}

/// Où planter ce qui dépasse d'une emprise quelconque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ancres {
    /// Centre du plus grand cercle de l'emprise, et son rayon (m) : la tour.
    pub tour: P2,
    /// Rayon.
    pub r: f32,
    /// À l'écart de la tour : le mât commun à tous les lieux.
    pub mat: P2,
    /// À l'écart des deux : une seconde pièce.
    pub seconde: P2,
}

/// Points sondés d'un bord à l'autre d'une emprise.
const SONDES: usize = 21;
/// Un pied de mât reste à cette distance du bord (m).
const MARGE: f32 = 1.2;

impl Ancres {
    /// Celles d'un bâtiment.
    pub fn new(b: &Corps<'_>) -> Ancres {
        let marge = |q: P2| {
            if !dedans(q, &b.p) || b.trous.iter().any(|t| dedans(q, t)) {
                return 0.0;
            }
            let bords = std::iter::once(&b.p).chain(&b.trous).flat_map(|p| aretes(p));
            bords.map(|(a, c)| distance(q, a, c)).fold(f32::MAX, f32::min)
        };
        let pas = |[a, b]: P2, k: usize| a + (b - a) * (k as f32 + 0.5) / SONDES as f32;
        let sondes = (0..SONDES * SONDES).map(|k| [pas(b.x, k % SONDES), pas(b.y, k / SONDES)]);
        let points: Vec<(P2, f32)> = sondes.map(|q| (q, marge(q))).filter(|(_, m)| *m > 0.0).collect();
        let r = points.iter().map(|p| p.1).fold(0.0, f32::max);
        let centre = |q: &P2| q[0].hypot(q[1]);
        // Une longue barre a tout un axe de centres possibles : celui du milieu.
        let larges = points.iter().filter(|(_, m)| *m >= 0.95 * r).map(|(q, _)| *q);
        let tour = larges.min_by(|a, b| centre(a).total_cmp(&centre(b))).unwrap_or([0.0; 2]);
        let a_l_ecart = |de: &[P2]| {
            let ecart = |q: &P2| de.iter().map(|d| dist(*d, *q)).fold(f32::MAX, f32::min);
            let assez = points.iter().filter(|(_, m)| *m >= MARGE.min(0.6 * r)).map(|(q, _)| *q);
            assez.max_by(|a, b| ecart(a).total_cmp(&ecart(b))).unwrap_or(tour)
        };
        let mat = a_l_ecart(&[tour]);
        Ancres { tour, r: r.max(0.5), mat, seconde: a_l_ecart(&[tour, mat]) }
    }
}

/// Pied du mât commun sur le toit d'un bâtiment (m, repère de la tile).
pub fn pied_du_mat(b: &Corps<'_>, t: &Toiture) -> P3 {
    let p = Ancres::new(b).mat;
    let q = b.monde(p);
    [q[0], q[1], b.origine[2] + t.z(p)]
}

/// Un lieu vu de près : sa façade, puis ce qui dépasse de son toit.
pub fn dessiner(m: &mut Trousse, q: &Projet<'_>, v: Vocation) {
    match v {
        Vocation::Mairie => hotel_de_ville(m, q),
        Vocation::Gare => gare(m, q),
        Vocation::Port => port(m, q),
        Vocation::Hopital => hopital(m, q),
        Vocation::Militaire => caserne(m, q),
        Vocation::Aerien => aerogare(m, q),
        Vocation::Centrale => centrale(m, q),
        Vocation::Barrage => usine_de_barrage(m, q),
        Vocation::Petrole => petrole(m, q),
        Vocation::Armement => arsenal(m, q),
        Vocation::Eau => usine_des_eaux(m, q),
        Vocation::Transmissions => transmissions(m, q),
    }
    dessus(m, q, v);
}

/// Ce qui dépasse du toit, et le nom du lieu.
pub fn dessus(m: &mut Trousse, q: &Projet<'_>, v: Vocation) {
    let (a, l) = (Ancres::new(q.b), livree(v));
    let peint = uni(l.couronne);
    if q.t.est_plate() {
        let z = q.t.z0;
        let bandeau = [[0.0, z - 0.4], [0.1, z - 0.38], [0.1, z + 0.62], [-0.22, z + 0.62], [-0.22, z + 0.05]];
        m.moulure(&q.b.p, &bandeau, peint, true);
    }
    match v {
        Vocation::Mairie => beffroi(m, q, &a, l.mur),
        Vocation::Gare => tour_a_horloge(m, q, &a, l.mur),
        Vocation::Port => vigie_du_port(m, q, &a, [l.mur, peint]),
        Vocation::Hopital => toit_d_hopital(m, q, &a),
        Vocation::Militaire => mirador(m, q, &a, peint),
        Vocation::Aerien => tour_de_controle(m, q, &a, [l.mur, peint]),
        Vocation::Centrale => reacteur(m, q, &a),
        Vocation::Barrage => portique(m, q, &a, peint),
        Vocation::Petrole => colonnes(m, q, &a),
        Vocation::Armement => cheminees(m, q, &a, l.mur),
        Vocation::Eau => {
            let r = (a.r * 0.8).clamp(2.4, 6.5);
            let z = q.t.z(a.tour);
            chateau_d_eau(m, a.tour, r, [z - PRISE, z + 9.0 + r * 1.6], peint);
        }
        Vocation::Transmissions => pylone(m, q, &a),
    }
    let Some(f) = q.b.facade() else { return };
    let place = if v == Vocation::Mairie && !q.t.est_plate() { a_cote_du_fronton(q.b, &f) } else { [0.0, f.l] };
    titre(m, q, &f, place, (l.nom, PANNEAU));
}

/// La plus longue part d'une façade de mairie que son fronton, au-dessus de la porte, laisse libre (m).
fn a_cote_du_fronton(b: &Corps<'_>, f: &Cote) -> P2 {
    const DEMI_FRONTON: f32 = 2.6;
    let porte = b.porte_sur(f).unwrap_or(f.l / 2.0);
    if porte > f.l / 2.0 { [0.0, porte - DEMI_FRONTON] } else { [porte + DEMI_FRONTON, f.l] }
}

// --- Pièces communes aux façades.

/// Façade maçonnée d'un lieu.
struct Facade {
    baies: Baies,
    /// Bandeau autour des fenêtres.
    cadre: Option<Fini>,
    /// Barreaux aux fenêtres du rez-de-chaussée.
    barreaux: bool,
}

/// Murs percés de baies régulières, soubassement, toit, herbes et lierre de l'abandon.
fn immeuble(m: &mut Trousse, q: &Projet<'_>, f: &Facade) {
    let (b, zs) = (q.b, f.baies.zs);
    let beton = fini(Mat::Beton, 0xa29e94);
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).socle(zs + 0.3, 0.06, fini(Mat::BetonLisse, 0x8b877d)),
        |m, c| reguliere(m, q, c, &f.baies),
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre == 'f') {
                if let Some(fi) = f.cadre {
                    encadrement(m, o, fi, [0.16, 0.035], None);
                }
                appui(m, o, beton, [0.1, 0.1, 0.12]);
                if f.barreaux && o.rang == 0 {
                    let grille = Garde { main: false, ..Garde::barreaux(o.z1 - o.z0, 0x33383a) };
                    grille.pose(m, [o.s0, o.s1], -0.05, o.z0);
                }
            }
            if let Some(o) = ouvs.iter().find(|o| o.genre == 'p').filter(|_| c.libre()) {
                perron(m, b, c, o, zs, beton);
            }
        },
    );
    toit(m, q, &Couverture::new(q.p.toit).faitage(faitage(q.p.toit)).gouttiere(0x7d8488));
    lierre_au_hasard(m, b, 0.4);
    herbes(m, b, 0.8, 0.55, [1.0; 3]);
}

/// Halle d'un site industriel, au toit nu : ses machines y sont.
fn halle(m: &mut Trousse, q: &Projet<'_>) {
    murs_de_halle(m, q, true);
    terrasse(m, q.b, q.b.h, 0.4, q.p.mur.fonce(0.8), fini(Mat::Gravier, 0x8d8a83));
    herbes(m, q.b, 0.9, 0.6, [1.0; 3]);
}

/// Point du bâtiment à `x` m le long d'un côté et `d` m devant.
fn devant(c: &Cote, x: f32, d: f32) -> P2 {
    let u = [(c.b[0] - c.a[0]) / c.l.max(1e-3), (c.b[1] - c.a[1]) / c.l.max(1e-3)];
    [c.a[0] + u[0] * x + u[1] * d, c.a[1] + u[1] * x - u[0] * d]
}

/// Pose une pièce au sol, à `u` m de l'axe de la porte et `d` m devant : à droite, sinon à gauche, sinon nulle part.
fn au_sol(m: &mut Trousse, b: &Corps<'_>, [u, d]: P2, f: impl FnOnce(&mut Trousse)) {
    let Some(c) = b.facade().filter(Cote::libre) else { return };
    let porte = b.porte_sur(&c).unwrap_or(c.l / 2.0);
    let Some(x) = [porte + u, porte - u].into_iter().find(|x| *x > 0.3 && *x < c.l - 0.3) else { return };
    let z = b.sol(devant(&c, x, d));
    m.sur(c.a, c.b, |m, _| m.en([x, -d, z], 0.0, f));
}

/// Auvent en pente légère contre un côté, centré en `x` : long de `l`, profond de `d`, à l'altitude `z`. De près, ses
/// poteaux et ses fermes.
fn auvent(m: &mut Trousse, b: &Corps<'_>, c: &Cote, x: f32, [l, d, z]: P3, [dessus, fer]: [Fini; 2]) {
    let demi = l.min(c.l - 0.4) / 2.0;
    if !c.libre() || demi < 1.0 {
        return;
    }
    let x = x.max(demi + 0.2).min(c.l - demi - 0.2);
    let n = (demi * 2.0 / 3.6).ceil().max(1.0) as usize;
    let poteau = |k: usize| x - demi + 0.2 + (demi * 2.0 - 0.4) * k as f32 / n as f32;
    let pieds: Vec<f32> = (0..=n).map(|k| b.sol(devant(c, poteau(k), d - 0.35))).collect();
    m.sur(c.a, c.b, |m, _| {
        let bord = |y: f32, z: f32| [[x - demi, y, z], [x + demi, y, z]];
        let ([p, q], [r, s]) = (bord(-d, z - 0.3), bord(0.0, z));
        dalle(m, &[p, q, s, r], 0.1, dessus, dessus.fonce(0.7), fer);
        if m.loin {
            return;
        }
        m.poutre([p[0], -d, z - 0.42], [q[0], -d, z - 0.42], [0.14, 0.22], fer, HAUT);
        for (k, bas) in pieds.iter().enumerate() {
            let u = poteau(k);
            m.tube([u, 0.35 - d, *bas - 0.2], [u, 0.35 - d, z - 0.4], [0.07; 2], fer, 8);
            m.cyl([u, 0.35 - d], [0.13, 0.1], [*bas - 0.1, *bas + 0.4], fer, 8, true);
            m.poutre([u, -d, z - 0.36], [u, 0.0, z - 0.1], [0.08, 0.14], fer, HAUT);
            m.poutre([u, 0.35 - d, z - 1.1], [u, 1.2 - d, z - 0.36], [0.06, 0.06], fer, [1.0, 0.0, 0.0]);
        }
    });
}

/// Le plus long côté libre, hors de la façade.
fn arriere(b: &Corps<'_>) -> Option<Cote> {
    let avant = b.facade().map(|f| f.i);
    b.cotes().into_iter().filter(|c| Some(c.i) != avant && c.libre()).max_by(|a, b| a.l.total_cmp(&b.l))
}

/// Fûts, debout et couchés.
fn futs(m: &mut Trousse, teintes: &[u32]) {
    for (k, c) in teintes.iter().enumerate() {
        let (x, y) = (0.68 * (k % 3) as f32, -0.7 * (k / 3) as f32);
        m.cyl([x, y], [0.29; 2], [0.0, 0.88], uni(*c), 14, true);
        for z in [0.3, 0.6] {
            m.cyl([x, y], [0.305; 2], [z - 0.02, z + 0.02], uni(*c).fonce(0.8), 14, false);
        }
    }
    let c = uni(teintes.first().copied().unwrap_or(0x4a6a7a));
    m.fut([2.3, -0.6, 0.29], [2.9, -1.25, 0.29], [0.29; 2], c, 14, true);
}

// --- Gare.

fn gare(m: &mut Trousse, q: &Projet<'_>) {
    let brique = fini(Mat::Brique, 0x9a5a48);
    let baies = Baies {
        zs: 0.25,
        pas: [3.4, 1.2],
        f: [0.75, 0.7, 2.6],
        arc: 0.5,
        porte: Porte { double: true, vitree: true, ..Porte::new(0x3a5648) },
        p: [1.0, 3.3, 0.6],
        vides: 0.2,
        ..BAIES
    };
    immeuble(m, q, &Facade { baies, cadre: Some(brique), barreaux: false });
    // Chariot à bagages et valises abandonnés devant la marquise.
    au_sol(m, q.b, [3.4, 2.2], |m| {
        let (fer, cuir) = (uni(0x4a5a52), uni(0x6a4630));
        m.boite([-0.9, 0.9], [-0.45, 0.45], [0.42, 0.5], fini(Mat::Planches, 0x7c6a4e), "");
        for x in [-0.6, 0.6] {
            m.fut([x, -0.5, 0.2], [x, 0.5, 0.2], [0.2; 2], uni(0x22201e), 12, true);
        }
        m.poutre([0.88, 0.0, 0.5], [1.05, 0.0, 1.35], [0.8, 0.05], fer, [1.0, 0.0, 0.0]);
        m.boite([-0.75, -0.1], [-0.35, 0.05], [0.5, 0.95], cuir, "z");
        m.boite([0.0, 0.6], [-0.2, 0.3], [0.5, 0.82], uni(0x3c4a5a), "z");
        m.en([-1.6, -0.5, 0.0], 0.7, |m| m.boite([-0.35, 0.35], [-0.24, 0.24], [0.0, 0.2], cuir.fonce(0.8), "z"));
    });
}

/// Mairie récente : hautes fenêtres rectangulaires cernées de pierre, double porte vitrée.
fn hotel_de_ville(m: &mut Trousse, q: &Projet<'_>) {
    let baies = Baies {
        zs: 0.6,
        pas: [3.2, 1.2],
        f: [0.8, 0.7, 2.5],
        porte: Porte { double: true, vitree: true, ..Porte::new(0x3e5348) },
        p: [1.0, 3.2, 0.5],
        vides: 0.15,
        ..BAIES
    };
    immeuble(m, q, &Facade { baies, cadre: Some(taille(0xb0a894)), barreaux: false });
}

/// Marquise de la gare sur la cour, auvent sur les quais, et sa tour.
fn tour_a_horloge(m: &mut Trousse, q: &Projet<'_>, a: &Ancres, mur: Fini) {
    let (verre, fer) = (fini(Mat::Verre, 0x8fa39c), uni(0x3a5648));
    let z = (q.b.h - 0.4).min(4.4);
    if let Some(f) = q.b.facade() {
        auvent(m, q.b, &f, q.b.porte_sur(&f).unwrap_or(f.l / 2.0), [16.0, 3.4, z], [verre, fer]);
    }
    if let Some(c) = arriere(q.b).filter(|c| c.l > 6.0) {
        auvent(m, q.b, &c, c.l / 2.0, [60.0, 5.0, z], [fini(Mat::Bac, 0x8a8f8c), fer]);
    }
    beffroi(m, q, a, mur);
}

/// Tour carrée à quatre horloges sous un toit pointu.
fn beffroi(m: &mut Trousse, q: &Projet<'_>, a: &Ancres, mur: Fini) {
    let ([x, y], s) = (a.tour, (a.r * 0.55).clamp(1.2, 2.4));
    let (pierre, ardoise) = (taille(0xc9bfa6), fini(Mat::Ardoise, 0x565b66));
    let (bas, haut) = (q.t.z0 - PRISE, q.t.sommet() + 2.8 + 2.4 * s);
    m.boite([x - s, x + s], [y - s, y + s], [bas, haut], mur, "zZ");
    let carre = |e: f32| [[x - e, y - e], [x + e, y - e], [x + e, y + e], [x - e, y + e]];
    let corniche = [[0.0, haut - 0.45], [0.12, haut - 0.4], [0.12, haut - 0.2], [0.35, haut], [0.35, haut + 0.12]];
    m.moulure(&carre(s), &corniche, pierre, true);
    m.moulure(
        &carre(s),
        &[[0.0, haut - 2.3 * s], [0.12, haut - 2.3 * s + 0.05], [0.0, haut - 2.3 * s + 0.3]],
        pierre,
        true,
    );
    let (e, pointe) = (s + 0.42, haut + 2.5 * s);
    for (p, n) in aretes(&carre(e)) {
        m.poly(&[[p[0], p[1], haut + 0.12], [n[0], n[1], haut + 0.12], [x, y, pointe]], ardoise);
    }
    m.poly_r(&carre(e).map(|p| [p[0], p[1], haut + 0.12]), pierre, true);
    m.tube([x, y, pointe - 0.3], [x, y, pointe + 1.1], [0.06, 0.02], uni(0x3a4042), 6);
    boule(m, [x, y, pointe + 0.15], 0.17, fini(Mat::Zinc, 0x7d8488), 8, 1.0);
    for k in 0..4 {
        m.en([x, y, 0.0], FRAC_PI_2 * k as f32, |m| {
            m.en([0.0, -s, 0.0], 0.0, |m| {
                horloge(m, [0.0, haut - 0.55 - s * 0.8], s * 0.72);
                if m.loin {
                    return;
                }
                for x in [-s, s - 0.32] {
                    m.boite([x, x + 0.32], [-0.07, 0.0], [bas, haut - 0.45], pierre, "YzZ");
                }
                let z = [q.t.sommet() + 0.4, haut - 2.3 * s - 0.3];
                if z[1] - z[0] > 0.8 {
                    m.boite([-0.42, 0.42], [-0.04, 0.0], z, fini(Mat::Persienne, 0x6a7470), "Y");
                }
            });
        });
    }
}

// --- Port.

fn port(m: &mut Trousse, q: &Projet<'_>) {
    let baies = Baies {
        zs: 0.2,
        f: [0.65, 0.9, 1.3],
        porte: Porte { vitree: true, ..Porte::new(0x2f5d8c) },
        vides: 0.25,
        ..BAIES
    };
    immeuble(m, q, &Facade { baies, cadre: Some(uni(0x2f5d8c)), barreaux: false });
    // Bouée échouée, ancre, bittes d'amarrage.
    au_sol(m, q.b, [3.6, 2.2], |m| {
        let (rouge, fer) = (uni(0xa8382c), uni(0x3a3533));
        m.tour(&[[0.35, -0.1], [0.85, 0.25], [0.95, 0.75], [0.6, 1.05], [0.3, 1.15]], [0.0, 0.0], rouge, 18);
        for k in 0..3 {
            let (p, h) =
                (autour([0.0, 0.0], 0.45, TAU * k as f32 / 3.0), autour([0.0, 0.0], 0.14, TAU * k as f32 / 3.0));
            m.tube([p[0], p[1], 1.0], [h[0], h[1], 2.5], [0.035; 2], rouge.fonce(0.8), 5);
        }
        m.cyl([0.0, 0.0], [0.2, 0.2], [2.45, 2.8], fer, 10, true);
    });
    for u in [2.0, 6.0] {
        au_sol(m, q.b, [u, 4.2], |m| {
            let fonte = uni(0x2b2c2d);
            m.tour(
                &[[0.24, -0.1], [0.17, 0.12], [0.16, 0.42], [0.27, 0.5], [0.25, 0.62], [0.0, 0.66]],
                [0.0; 2],
                fonte,
                14,
            );
        });
    }
    au_sol(m, q.b, [-4.6, 1.4], |m| {
        let fer = uni(0x35322f);
        m.poutre([0.0, 0.0, 0.1], [0.0, 0.9, 2.1], [0.16, 0.16], fer, HAUT);
        m.poutre([-0.7, 0.75, 1.75], [0.7, 0.75, 1.75], [0.1, 0.1], fer, HAUT);
        for s in [-1.0, 1.0] {
            m.poutre([0.0, 0.0, 0.12], [s * 0.65, 0.12, 0.42], [0.15, 0.15], fer, HAUT);
            m.poutre([s * 0.65, 0.12, 0.42], [s * 0.85, 0.3, 0.8], [0.22, 0.08], fer, HAUT);
        }
    });
}

/// Vigie vitrée de la capitainerie, et mât à signaux : vergue, boules de marée, pavillons.
fn vigie_du_port(m: &mut Trousse, q: &Projet<'_>, a: &Ancres, [mur, peint]: [Fini; 2]) {
    let (r, z) = ((a.r * 0.6).clamp(1.4, 3.2), q.t.z(a.tour));
    let etage = z + 2.4 + 0.5 * r;
    let beton = fini(Mat::Beton, 0xb8b4a8);
    m.prisme(&polygone(a.tour, r * 0.86, 8), [z - PRISE, etage], mur, None);
    // Coursive autour de la salle de veille.
    let coursive = polygone(a.tour, r + 1.15, 8);
    m.prisme(&coursive, [etage - 0.22, etage], beton, Some(beton));
    m.poly_r(&coursive.iter().map(|p| [p[0], p[1], etage - 0.22]).collect::<Vec<P3>>(), beton, true);
    rambarde(m, &polygone(a.tour, r + 1.05, 8), etage, uni(0xd8d5cc));
    let haut = Vigie { c: a.tour, r, n: 8, z: etage, h: 3.0, fi: peint }.pose(m);
    let [x, y] = a.tour;
    m.tube([x, y, haut - 0.1], [x, y, haut + 1.6], [0.09, 0.07], uni(0x8d9394), 8);
    m.en([x, y, haut + 1.6], 0.5, |m| m.boite([-1.3, 1.3], [-0.12, 0.12], [0.0, 0.26], uni(0xd8d5cc), ""));
    fouet(m, [x + r * 0.6, y], [haut - 0.1, haut + 3.2]);
    // Le mât à signaux.
    let ([x, y], z) = (a.seconde, q.t.z(a.seconde));
    let (blanc, noir) = (uni(0xdedbd2), uni(0x23211f));
    m.tube([x, y, z - PRISE], [x, y, z + 9.5], [0.13, 0.06], blanc, 10);
    m.poutre([x - 2.3, y, z + 6.6], [x + 2.3, y, z + 6.6], [0.1, 0.1], blanc, HAUT);
    for s in [-1.0, 1.0] {
        m.tube([x + s * 2.25, y, z + 6.6], [x, y, z + 9.0], [0.018; 2], noir, 4);
        m.tube([x + s * 2.25, y, z + 6.6], [x + s * 0.6, y, z], [0.018; 2], noir, 4);
    }
    for k in 0..2 {
        boule(m, [x + 1.9, y, z + 4.9 + 0.85 * k as f32], 0.33, noir, 12, 1.0);
    }
    // Pavillons du code des signaux, sur la drisse de gauche.
    for (k, [c, d]) in [[0xc8a83a, 0x2f5d8c], [0xb23a30, 0xdedbd2], [0xdedbd2, 0x2f5d8c]].into_iter().enumerate() {
        let (h, x0) = (z + 5.4 - 1.15 * k as f32, x - 2.0 + 0.42 * k as f32);
        for (u, c) in [([0.0, 0.62], c), ([0.62, 1.25], d)] {
            let p = [[x0 + u[0], y, h], [x0 + u[1], y, h - 0.06], [x0 + u[1], y, h + 0.84], [x0 + u[0], y, h + 0.9]];
            m.deux_faces(&p, uni(c), uni(c));
        }
    }
}

// --- Hôpital.

fn hopital(m: &mut Trousse, q: &Projet<'_>) {
    let baies = Baies {
        zs: 0.15,
        pas: [2.7, 1.0],
        f: [0.95, 0.85, 1.5],
        porte: Porte { double: true, vitree: true, ..Porte::new(0xa9b0b2) },
        p: [1.1, 2.4, 0.0],
        vides: 0.2,
        ..BAIES
    };
    immeuble(m, q, &Facade { baies, cadre: None, barreaux: false });
    // Un brancard laissé devant les urgences.
    au_sol(m, q.b, [3.0, 3.0], |m| {
        let (chrome, drap) = (uni(0xa9b0b2), uni(0xcfd0c8));
        m.boite([-1.0, 1.0], [-0.33, 0.33], [0.78, 0.9], drap, "");
        m.boite([0.55, 0.95], [-0.28, 0.28], [0.9, 1.02], uni(0xe4e2da), "z");
        for x in [-0.8, 0.8] {
            for y in [-0.28, 0.28] {
                m.tube([x, y, 0.12], [-x * 0.6, y, 0.78], [0.02; 2], chrome, 5);
                m.fut([x, y - 0.02, 0.08], [x, y + 0.02, 0.08], [0.08; 2], uni(0x22201e), 10, true);
            }
        }
        m.poutre([-0.4, -0.35, 0.86], [-0.1, -0.35, 0.35], [0.5, 0.02], uni(0x7a2a24), [0.0, -1.0, 0.0]);
    });
}

/// Hélisurface si le toit la porte, croix en relief sur un cube, auvent des urgences.
fn toit_d_hopital(m: &mut Trousse, q: &Projet<'_>, a: &Ancres) {
    let (blanc, rouge) = (uni(0xe4e3dd), uni(0xa8302a));
    if let Some(f) = q.b.facade() {
        let x = q.b.porte_sur(&f).unwrap_or(f.l / 2.0);
        let (l, z) = (9.0f32.min(f.l - 0.4), (q.b.h - 0.5).min(3.6));
        auvent(m, q.b, &f, x, [l, 4.6, z], [blanc, uni(0x8d9394)]);
        if l > 6.0 && f.libre() {
            let h = 0.62;
            let x = x.max(l / 2.0 + 0.2).min(f.l - l / 2.0 - 0.2);
            m.sur(f.a, f.b, |m, _| lettres::ecrire(m, "URGENCES", [x, -4.5, z - 0.28], h, rouge));
        }
    }
    let z = q.t.z(a.tour);
    if a.r >= 4.6 {
        let zp = helisurface(m, a.tour, (a.r - 0.4).min(8.5), z);
        cube_a_croix(m, a.seconde, [z - PRISE, zp + 1.2], 2.6);
        let bord = autour(a.tour, (a.r - 0.4).min(8.5) * 0.9, 0.9);
        manche_a_air(m, bord, [zp - 0.2, zp + 2.4], 0.5);
    } else {
        cube_a_croix(m, a.tour, [z - PRISE, z + 2.2], (a.r * 0.9).clamp(1.6, 3.0));
    }
}

/// Manche à air rouge et blanche en haut d'un mât, à l'échelle `k`.
fn manche_a_air(m: &mut Trousse, [x, y]: P2, [z0, z1]: P2, k: f32) {
    m.tube([x, y, z0], [x, y, z1], [0.07, 0.05], uni(0xd8d5cc), 8);
    let [rouge, blanc] = balisage();
    m.en([x, y, z1 - 0.3 * k], 0.6, |m| {
        let point = |t: f32| [0.1 + 3.4 * k * t, 0.0, -0.9 * k * t * t];
        for i in 0..5 {
            let (t, u) = (i as f32 / 5.0, (i + 1) as f32 / 5.0);
            let r = |t: f32| (0.42 - 0.2 * t) * k;
            m.tube(point(t), point(u), [r(t), r(u)], if i % 2 == 0 { rouge } else { blanc }, 10);
        }
    });
}

// --- Base militaire.

fn caserne(m: &mut Trousse, q: &Projet<'_>) {
    let baies = Baies {
        zs: 0.2,
        pas: [3.1, 1.1],
        f: [0.5, 1.05, 1.15],
        porte: Porte { double: true, ..Porte::new(0x474c32) },
        p: [0.9, 2.4, 0.0],
        vides: 0.4,
        ..BAIES
    };
    immeuble(m, q, &Facade { baies, cadre: Some(uni(0x565b3a)), barreaux: true });
    // Guérite rayée, barrière levée, sacs de sable devant la porte.
    au_sol(m, q.b, [4.2, 3.4], |m| {
        let (kaki, blanc) = (uni(0x4d5236), uni(0xd3cfc0));
        for k in 0..6 {
            let z = 0.4 * k as f32;
            let fi = if k % 2 == 0 { kaki } else { blanc };
            m.boite([-0.55, -0.47], [-0.55, 0.55], [z, z + 0.4], fi, "zZ");
            m.boite([0.47, 0.55], [-0.55, 0.55], [z, z + 0.4], fi, "zZ");
            m.boite([-0.55, 0.55], [0.47, 0.55], [z, z + 0.4], fi, "zZ");
        }
        m.boite([-0.7, 0.7], [-0.7, 0.7], [2.4, 2.5], kaki.fonce(0.8), "");
        m.cyl([-1.1, -0.2], [0.14, 0.12], [-0.1, 1.05], kaki, 10, true);
        let [rouge, blanc] = balisage();
        for k in 0..6 {
            let p = |t: f32| [-1.1 - 3.0 * t, -0.2, 1.0 + 2.4 * t];
            m.poutre(p(k as f32 / 6.0), p((k + 1) as f32 / 6.0), [0.09, 0.12], [rouge, blanc][k % 2], HAUT);
        }
    });
    for u in [2.3, -2.3] {
        au_sol(m, q.b, [u, 1.7], |m| sacs_de_sable(m, 1.6, 4));
    }
}

/// Muret de sacs de sable, long de `l`, de `n` rangs, centré.
fn sacs_de_sable(m: &mut Trousse, l: f32, n: usize) {
    let long = 0.62;
    for k in 0..n {
        let sacs = (l / long) as usize + usize::from(k % 2 == 0);
        for j in 0..sacs {
            let x = (j as f32 - (sacs as f32 - 1.0) / 2.0) * long + m.alea.entre(-0.03, 0.03);
            let (y, z) = (m.alea.entre(-0.03, 0.03), 0.12 + 0.2 * k as f32);
            let toile = fini(Mat::Uni, 0x9a8a66).fonce(m.alea.entre(0.8, 1.1));
            // Un sac s'écrase : plus large que haut, ses bouts pincés.
            let bosse = [[0.0, 0.09], [0.12, 0.14], [0.5, 0.14], [0.62, 0.09]];
            for w in bosse.windows(2) {
                let (a, b) = (x - long / 2.0 + w[0][0], x - long / 2.0 + w[1][0]);
                m.tube([a, y - 0.05, z], [b, y - 0.05, z], [w[0][1], w[1][1]], toile, 8);
                m.tube([a, y + 0.07, z], [b, y + 0.07, z], [w[0][1], w[1][1]], toile, 8);
            }
        }
    }
}

/// Mirador sur ses quatre jambes, antennes et projecteur.
fn mirador(m: &mut Trousse, q: &Projet<'_>, a: &Ancres, peint: Fini) {
    let (z, s) = (q.t.z(a.tour), (a.r * 0.5).clamp(1.0, 1.7));
    let ([x, y], bois) = (a.tour, fini(Mat::Planches, 0x6f6448));
    let (acier, tole) = (uni(0x4a4f3c), fini(Mat::Tole, 0x6b6e55));
    let (zp, zt) = (z + 4.8, z + 7.4);
    treillis(m, a.tour, [s * 1.15, s * 0.95], [z - 0.4, zp], [acier; 2]);
    let e = s + 0.35;
    m.boite([x - e, x + e], [y - e, y + e], [zp, zp + 0.16], bois, "");
    for k in 0..4 {
        m.en([x, y, 0.0], FRAC_PI_2 * k as f32, |m| {
            m.boite([-e, e], [-e, -e + 0.08], [zp + 0.16, zp + 1.2], peint, "");
            m.boite([-e, -e + 0.12], [-e, -e + 0.12], [zp + 1.2, zt], acier, "zZ");
            let (d, h) = (e + 0.4, zt + 0.9);
            m.poly(&[[-d, -d, zt - 0.05], [d, -d, zt - 0.05], [0.0, 0.0, h]], tole);
            m.poly(&[[d, -d, zt - 0.05], [-d, -d, zt - 0.05], [0.0, 0.0, h - 0.08]], tole.fonce(0.6));
        });
    }
    // Projecteur, tourné vers la rue.
    m.fut([x, y - e - 0.55, zp + 1.5], [x, y - e - 0.1, zp + 1.6], [0.3, 0.2], uni(0x33363a), 12, true);
    m.fut([x, y - e - 0.57, zp + 1.5], [x, y - e - 0.55, zp + 1.5], [0.26; 2], uni(0xd8d5c0), 12, true);
    if !m.loin {
        m.en([x, y - e + 0.3, zp + 0.16], 0.0, |m| sacs_de_sable(m, e * 1.4, 3));
        echelle(m, a.tour, s * 1.1, 0.0, [z, zp + 1.2]);
    }
    let ([x, y], z) = (a.seconde, q.t.z(a.seconde));
    fouet(m, [x, y], [z - PRISE, z + 9.0]);
    fouet(m, [x + 0.7, y], [z - PRISE, z + 6.5]);
    parabole(m, [x, y, z + 2.2], [0.75, -0.9, 0.5], uni(0x7b7f66));
    // Barbelés au bord du toit.
    if q.t.est_plate() && !m.loin {
        for (a, b) in aretes(&q.b.p) {
            let n = dist(a, b).round().max(1.0);
            m.voile(a, b, [q.t.z0 + 0.6, q.t.z0 + 1.35], n, fini(Mat::Grillage, 0x5e6262));
        }
    }
}

/// Parabole de rayon `r`, au bout d'un bras, tournée de `cap` et levée de `site` radians.
fn parabole(m: &mut Trousse, [x, y, z]: P3, [r, cap, site]: P3, fi: Fini) {
    let n = if m.loin { 12 } else { 24 };
    let (ss, cs) = site.sin_cos();
    m.en([x, y, z], cap, |m| {
        // Le plat regarde vers +x, relevé : profil (rayon, avancée) tourné autour de son axe.
        let point = |rho: f32, d: f32, k: usize| {
            let (s, c) = (TAU * k as f32 / n as f32).sin_cos();
            let (u, v) = (rho * c, rho * s);
            [d * cs - v * ss, -u, d * ss + v * cs]
        };
        let profil = |t: f32| (r * t, 0.1 + 0.32 * r * t * t);
        for i in 0..4 {
            let ((r0, d0), (r1, d1)) = (profil(i as f32 / 4.0), profil((i + 1) as f32 / 4.0));
            for k in 0..n {
                let p = [point(r0, d0, k), point(r1, d1, k), point(r1, d1, k + 1), point(r0, d0, k + 1)];
                m.deux_faces(&p, fi, fi.fonce(0.85));
            }
        }
        let foyer = [(0.9 * r) * cs, 0.0, (0.9 * r) * ss];
        m.tube([0.0; 3], foyer, [0.03; 2], uni(0x5a6062), 5);
        boule(m, foyer, r * 0.09, uni(0x3a4042), 8, 1.0);
        m.tube([0.0; 3], [-0.5, 0.0, -0.4], [0.07; 2], uni(0x5a6062), 6);
    });
}

// --- Aérodrome.

fn aerogare(m: &mut Trousse, q: &Projet<'_>) {
    let baies = Baies {
        zs: 0.1,
        pas: [2.9, 0.7],
        f: [1.25, 0.32, 2.7],
        prof: 0.18,
        porte: Porte { double: true, vitree: true, ..Porte::new(0xb8682c) },
        p: [1.1, 2.5, 0.0],
        vides: 0.1,
        ..BAIES
    };
    immeuble(m, q, &Facade { baies, cadre: None, barreaux: false });
    // Cales et cônes de piste oubliés, bidon d'huile.
    for u in [2.4, 3.3, 5.2] {
        au_sol(m, q.b, [u, 2.0 + 0.3 * u], |m| {
            let orange = uni(0xc05a24);
            m.boite([-0.2, 0.2], [-0.2, 0.2], [0.0, 0.05], orange.fonce(0.7), "z");
            m.cyl([0.0; 2], [0.15, 0.08], [0.05, 0.38], orange, 12, false);
            m.cyl([0.0; 2], [0.08, 0.06], [0.38, 0.5], uni(0xdedbd2), 12, false);
            m.cyl([0.0; 2], [0.06, 0.03], [0.5, 0.68], orange, 12, true);
        });
    }
    au_sol(m, q.b, [6.8, 1.0], |m| futs(m, &[0xb8682c, 0x4a6a7a, 0xb8682c, 0x4a6a7a]));
}

/// Tour de contrôle : fût, vigie, antennes ; manche à air et radar.
fn tour_de_controle(m: &mut Trousse, q: &Projet<'_>, a: &Ancres, [mur, peint]: [Fini; 2]) {
    let (z, r) = (q.t.z(a.tour), (a.r * 0.45).clamp(1.3, 2.8));
    let etage = (z + 7.0).max(14.0);
    let fut = polygone(a.tour, r, 8);
    m.prisme(&fut, [z - PRISE, etage], fini(Mat::BetonLisse, 0xd6d4cb), None);
    // Encorbellement sous la salle.
    let (rv, beton) = (r * 1.3, fini(Mat::Beton, 0xb8b4a8));
    let (bas, haut) = (polygone(a.tour, r, 8), polygone(a.tour, rv + 0.9, 8));
    for i in 0..8 {
        let j = (i + 1) % 8;
        let (p, q, s, t) = (bas[i], bas[j], haut[j], haut[i]);
        let (z0, z1) = (etage - 1.1, etage - 0.25);
        m.poly(&[[p[0], p[1], z0], [q[0], q[1], z0], [s[0], s[1], z1], [t[0], t[1], z1]], beton);
    }
    m.prisme(&haut, [etage - 0.25, etage], peint, Some(beton));
    rambarde(m, &polygone(a.tour, rv + 0.8, 8), etage, uni(0xd8d5cc));
    let toit = Vigie { c: a.tour, r: rv, n: 8, z: etage, h: 3.3, fi: mur }.pose(m);
    let [x, y] = a.tour;
    fouet(m, [x - rv * 0.7, y], [toit - 0.1, toit + 3.4]);
    fouet(m, [x + rv * 0.7, y + 0.3], [toit - 0.1, toit + 2.6]);
    // Radar : un bras et sa grille courbe.
    m.cyl(a.tour, [0.35, 0.28], [toit - 0.05, toit + 1.0], uni(0xd8d5cc), 12, true);
    m.en([x, y, toit + 1.0], 0.9, |m| {
        for k in 0..6 {
            let p = |k: usize| {
                let t = k as f32 / 6.0 * 2.0 - 1.0;
                [1.7 * t, 0.35 * t * t]
            };
            let ([a, c], [b, d]) = (p(k), p(k + 1));
            let q = [[a, c, 0.05], [b, d, 0.05], [b, d + 0.12, 1.0], [a, c + 0.12, 1.0]];
            m.deux_faces(&q, uni(0xb8682c), uni(0x8a4c22));
        }
    });
    if !m.loin {
        // Meurtrières de l'escalier, sur le pan de la façade.
        for k in 0..((etage - z - 2.0) / 1.7).max(0.0) as usize {
            let (y, h) = (y - r * (PI / 8.0).cos(), z + 0.9 + 1.7 * k as f32);
            m.boite([x - 0.16, x + 0.16], [y - 0.03, y], [h, h + 0.95], vitre(), "Y");
        }
    }
    let p = a.seconde;
    let zs = q.t.z(p);
    manche_a_air(m, p, [zs - PRISE, zs + 6.0], 1.0);
}

// --- Énergie.

fn centrale(m: &mut Trousse, q: &Projet<'_>) {
    halle(m, q);
    let Some(f) = q.b.facade().filter(|f| f.l > 5.0) else { return };
    let r = (q.b.h * 0.14).clamp(0.45, 1.2);
    m.sur(f.a, f.b, |m, _| trefle(m, [2.55, q.b.h - r - 0.6], r));
    au_sol(m, q.b, [3.4, 1.0], |m| futs(m, &[0xc2a130, 0xc2a130, 0xc2a130, 0xc2a130, 0xc2a130]));
    tuyaux(m, q, [uni(0x8d9394), uni(0x6c7f8c)]);
}

/// Trèfle des rayonnements, sur un disque jaune, dans le plan du mur.
fn trefle(m: &mut Trousse, c: P2, r: f32) {
    let disque = |r: f32| (0..28).map(|k| autour(c, r, TAU * k as f32 / 28.0)).collect::<Vec<P2>>();
    let (jaune, noir) = (uni(0xd0ab2a), uni(0x1c1b1a));
    m.tube([c[0], 0.0, c[1]], [c[0], -0.2, c[1]], [r; 2], noir, 28);
    m.plaque(&disque(r), -0.2, noir);
    m.plaque(&disque(r * 0.94), -0.21, jaune);
    m.plaque(&disque(r * 0.15), -0.22, noir);
    for k in 0..3 {
        let a0 = TAU * k as f32 / 3.0;
        let arc = |r: f32, sens: bool| {
            (0..=6).map(move |i| {
                let t = i as f32 / 6.0;
                autour(c, r, a0 + PI / 3.0 * if sens { t } else { 1.0 - t })
            })
        };
        let lame: Vec<P2> = arc(r * 0.82, true).chain(arc(r * 0.24, false)).collect();
        m.plaque(&lame, -0.22, noir);
    }
}

/// Conduites le long d'un mur, d'un coude à l'autre, sur leurs colliers.
fn tuyaux(m: &mut Trousse, q: &Projet<'_>, teintes: [Fini; 2]) {
    let Some(c) = arriere(q.b).filter(|c| c.l > 5.0) else { return };
    let h = q.b.h;
    m.sur(c.a, c.b, |m, l| {
        for (k, fi) in teintes.into_iter().enumerate() {
            let (y, r, z) = (-0.55 - 0.5 * k as f32, 0.2 - 0.04 * k as f32, h * 0.55 - 0.6 * k as f32);
            let (x0, x1) = (0.8 + 0.7 * k as f32, l - 0.9);
            let points = [[x0, y, q.b.fond + 1.0], [x0, y, z], [x1, y, z], [x1, y, h + 0.7], [x1, 0.8, h + 0.7]];
            for w in points.windows(2) {
                m.tube(w[0], w[1], [r; 2], fi, 12);
            }
            for p in &points[1..4] {
                boule(m, *p, r * 1.12, fi.fonce(0.9), 12, 1.0);
            }
            let n = ((x1 - x0) / 3.0) as usize;
            for i in 1..=n {
                let x = x0 + (x1 - x0) * i as f32 / (n + 1) as f32;
                m.boite([x - 0.05, x + 0.05], [y - r - 0.04, 0.0], [z - r - 0.1, z - r], uni(0x4a4f52), "Y");
                m.fut([x - 0.06, y, z], [x + 0.06, y, z], [r * 1.2; 2], fi.fonce(0.8), 12, true);
            }
        }
    });
}

/// Bâtiment réacteur au-dessus de la salle des machines, cheminée de rejet balisée.
fn reacteur(m: &mut Trousse, q: &Projet<'_>, a: &Ancres) {
    let beton = fini(Mat::BetonLisse, 0xc4c2b8);
    let (r, z) = ((a.r * 0.78).clamp(2.2, 13.0), q.t.z(a.tour));
    dome(m, a.tour, r, [z - PRISE, z + 2.0 + r * 0.75], beton);
    let (z, k) = (q.t.z(a.seconde), (r / 9.0).clamp(0.55, 1.1));
    cheminee(m, a.seconde, [1.5 * k, 0.95 * k], [z - PRISE, z + 16.0 + r * 1.3], beton);
}

fn usine_de_barrage(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (beton, h) = (fini(Mat::Beton, 0xa29e94), b.h);
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).socle(0.8f32.min(h * 0.25), 0.1, fini(Mat::Beton, 0x8a867b)),
        |_, c| {
            let (x, porte) = percer(b, c, 4.4, 1.1, 2.6);
            let baie = |(j, x): (usize, f32)| {
                if porte == Some(j) {
                    let o = Ouv::axe(x, 1.5, 0.0, 4.2f32.min(h - 0.6)).prof(0.35).genre('p');
                    return o.avec(fond(fini(Mat::Rideau, 0x8a7a3a)));
                }
                let (z0, z1) = (1.3f32.min(h * 0.4), h - 0.9);
                let carreaux = ((z1 - z0) / 0.6).clamp(2.0, 12.0) as usize;
                Ouv::axe(x, 1.1, z0, z1).prof(0.3).genre('f').avec(vitrage([4, carreaux], 0x4a5552, 0.2))
            };
            x.into_iter().enumerate().map(baie).collect()
        },
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre == 'f') {
                appui(m, o, beton, [0.12, 0.14, 0.1]);
            }
            if let Some(o) = ouvs.iter().find(|o| o.genre == 'p').filter(|_| c.libre()) {
                perron(m, b, c, o, 0.0, beton);
            }
            // Contreforts entre les baies.
            for x in ouvs.windows(2).map(|w| (w[0].s1 + w[1].s0) / 2.0) {
                if ouvs.iter().all(|o| x + 0.3 < o.s0 || x - 0.3 > o.s1) {
                    m.boite([x - 0.28, x + 0.28], [-0.3, 0.0], [b.fond, h - 0.45], q.p.mur.fonce(0.94), "Yz");
                }
            }
        },
    );
    terrasse(m, b, h, 0.4, q.p.mur.fonce(0.85), fini(Mat::Gravier, 0x8d8a83));
    herbes(m, b, 0.8, 0.6, [1.0; 3]);
    // Roue de turbine démontée, posée contre la façade.
    au_sol(m, b, [4.4, 1.6], |m| {
        let (acier, axe) = (fini(Mat::Patine, 0x7a6a50), uni(0x4a4640));
        m.cyl([0.0; 2], [0.32, 0.26], [0.0, 1.0], axe, 14, true);
        for k in 0..12 {
            let a = TAU * k as f32 / 12.0;
            let (p, q) = (autour([0.0; 2], 0.28, a), autour([0.0; 2], 1.2, a + 0.5));
            m.poutre([p[0], p[1], 0.75], [q[0], q[1], 0.35], [0.06, 0.5], acier, HAUT);
        }
        m.tour(&[[1.2, 0.08], [1.3, 0.08], [1.3, 0.24], [1.2, 0.24]], [0.0; 2], acier, 24);
    });
}

/// Portique roulant sur le toit, et pylône de la ligne à haute tension.
fn portique(m: &mut Trousse, q: &Projet<'_>, a: &Ancres, jaune: Fini) {
    let ([x, y], z) = (a.tour, q.t.z(a.tour));
    let (lx, ly) = ((a.r * 0.62).clamp(1.2, 6.0), (a.r * 0.62).clamp(1.2, 4.5));
    let (h, e, noir) = (z + 4.4 + 0.35 * lx, 0.34, uni(0x23211f));
    m.en([x, y, 0.0], 0.0, |m| {
        for sy in [-ly, ly] {
            // Rail, sommier bas, deux jambes, poutre.
            m.boite([-lx * 1.12, lx * 1.12], [sy - 0.16, sy + 0.16], [z - 0.1, z + 0.22], uni(0x5a5048), "z");
            for sx in [-lx, lx] {
                m.poutre([sx, sy, z + 0.3], [sx * 0.72, sy, h], [e, e], jaune, [0.0, 1.0, 0.0]);
                m.boite([sx - 0.45, sx + 0.45], [sy - 0.24, sy + 0.24], [z + 0.2, z + 0.62], noir, "");
            }
            m.poutre([-lx * 0.86, sy, (z + h) / 2.0], [lx * 0.86, sy, (z + h) / 2.0], [e * 0.7; 2], jaune, HAUT);
        }
        for sx in [-lx * 0.72, lx * 0.72] {
            m.poutre([sx, -ly - 0.5, h + 0.25], [sx, ly + 0.5, h + 0.25], [0.42, 0.62], jaune, HAUT);
        }
        // Chariot, câbles et crochet.
        let c = ly * 0.25;
        m.boite([-lx * 0.86, lx * 0.86], [c - 0.55, c + 0.55], [h + 0.56, h + 1.15], noir.fonce(1.6), "");
        for s in [-0.2, 0.2] {
            m.tube([s, c, h + 0.6], [s * 0.5, c, z + 2.3], [0.03; 2], noir, 5);
        }
        m.boite([-0.25, 0.25], [c - 0.14, c + 0.14], [z + 1.8, z + 2.35], jaune.fonce(0.9), "");
    });
    let ([x, y], z) = (a.seconde, q.t.z(a.seconde));
    let (acier, haut) = (uni(0x8d9394), z + 15.0);
    treillis(m, a.seconde, [0.75, 0.22], [z - PRISE, haut], [acier; 2]);
    for (dz, l) in [(-1.0, 2.0), (-3.4, 2.7), (-5.8, 2.2)] {
        for s in [-1.0, 1.0] {
            let bout = [x + s * l, y, haut + dz];
            m.poutre([x, y, haut + dz], bout, [0.12, 0.12], acier, HAUT);
            m.poutre([x, y, haut + dz + 0.7], bout, [0.08, 0.08], acier, HAUT);
            // Chaîne d'isolateurs.
            m.tube(bout, [bout[0], y, bout[2] - 1.0], [0.09, 0.09], fini(Mat::Verre, 0x5a7a72), 8);
        }
    }
}

fn petrole(m: &mut Trousse, q: &Projet<'_>) {
    halle(m, q);
    tuyaux(m, q, [uni(0xa3422e), uni(0x8d9394)]);
    au_sol(m, q.b, [3.2, 1.1], |m| futs(m, &[0xa3422e, 0x2a2c2e, 0xa3422e, 0x2a2c2e, 0xa3422e, 0x2a2c2e]));
    // Pompe de chargement, son flexible par terre.
    au_sol(m, q.b, [-3.6, 2.4], |m| {
        let rouge = uni(0xa3422e);
        m.boite([-0.42, 0.42], [-0.3, 0.3], [0.0, 1.55], rouge, "z");
        m.boite([-0.3, 0.3], [-0.33, -0.3], [0.95, 1.35], uni(0xd8d5cc), "Y");
        let flexible = [[0.42, 0.0, 1.2], [0.8, -0.1, 0.7], [0.9, -0.4, 0.06], [0.2, -1.2, 0.06], [-0.9, -1.0, 0.06]];
        for w in flexible.windows(2) {
            m.tube(w[0], w[1], [0.045; 2], uni(0x1c1b1a), 7);
        }
    });
}

/// Colonnes de distillation, sphère de gaz, torchère.
fn colonnes(m: &mut Trousse, q: &Projet<'_>, a: &Ancres) {
    let ([x, y], z) = (a.tour, q.t.z(a.tour));
    let r = (a.r * 0.26).clamp(0.6, 1.5);
    let (inox, passerelle) = (fini(Mat::Zinc, 0xb2b5b3), uni(0x6c7274));
    let n = if m.loin { 14 } else { 28 };
    let grande = [x - r * 1.5, y];
    for (c, r, h) in [(grande, r, 17.0), ([x + r * 1.3, y - r * 0.6], r * 0.75, 11.5)] {
        let (z0, z1) = (z - PRISE, z + h);
        m.cyl(c, [r * 1.12; 2], [z0, z + 1.2], fini(Mat::Beton, 0xa29e94), n, true);
        m.cyl(c, [r; 2], [z + 1.2, z1], inox, n, false);
        m.galbe(&[[r, z1], [r * 0.8, z1 + r * 0.38], [r * 0.4, z1 + r * 0.55], [0.0, z1 + r * 0.6]], c, inox, n);
        for k in 1..=3 {
            let zp = z + h * k as f32 / 3.4;
            m.tour(&[[r, zp - 0.12], [r + 0.75, zp - 0.12], [r + 0.75, zp], [r, zp]], c, passerelle, n);
            rambarde(m, &polygone(c, r + 0.68, 10), zp, uni(0xc2a130));
        }
        echelle(m, c, r, -1.2, [z + 1.0, z1 - 1.0]);
    }
    // Conduite de tête, de l'une à l'autre.
    let (haut, bas) = ([grande[0], y, z + 17.0 + r * 0.55], [x + r * 1.3, y - r * 0.6, z + 11.5 + r * 0.4]);
    for w in [haut, [haut[0], y, haut[2] + 0.8], [bas[0], bas[1], haut[2] + 0.8], bas].windows(2) {
        m.tube(w[0], w[1], [r * 0.17; 2], inox.fonce(0.85), 10);
    }
    if a.r > 6.5 {
        let rs = (a.r * 0.24).min(3.2);
        sphere(m, [x, y + a.r * 0.62], rs, z - 0.2, uni(0xd4d2c8));
    }
    // Torchère éteinte.
    let ([x, y], z) = (a.seconde, q.t.z(a.seconde));
    let [rouge, blanc] = balisage();
    treillis(m, a.seconde, [0.7, 0.4], [z - PRISE, z + 15.0], [rouge, blanc]);
    m.tube([x, y, z - PRISE], [x, y, z + 19.0], [0.22; 2], inox.fonce(0.8), 10);
    m.fut([x, y, z + 19.0], [x, y, z + 20.4], [0.3, 0.36], uni(0x2a2622), 12, true);
}

// --- Armement.

fn arsenal(m: &mut Trousse, q: &Projet<'_>) {
    atelier(m, q, None);
    // Deux obus dressés de part et d'autre de l'entrée.
    for u in [2.6, -2.6] {
        au_sol(m, q.b, [u, 1.5], |m| {
            m.boite([-0.55, 0.55], [-0.55, 0.55], [-0.3, 0.4], taille(0xa8a294), "z");
            let (acier, cuivre) = (uni(0x4b5140), fini(Mat::Patine, 0x9a6a3c));
            m.cyl([0.0; 2], [0.33; 2], [0.4, 0.62], acier, 20, false);
            m.cyl([0.0; 2], [0.35; 2], [0.62, 0.78], cuivre, 20, false);
            let ogive = [[0.33, 0.78], [0.33, 1.7], [0.3, 2.05], [0.22, 2.4], [0.1, 2.72], [0.07, 2.8]];
            m.galbe(&ogive, [0.0; 2], acier, 20);
            m.cyl([0.0; 2], [0.08, 0.05], [2.76, 2.95], cuivre, 12, true);
        });
    }
}

/// Deux cheminées de brique.
fn cheminees(m: &mut Trousse, q: &Projet<'_>, a: &Ancres, brique: Fini) {
    let k = (a.r / 6.0).clamp(0.6, 1.2);
    for (c, h) in [(a.tour, 20.0), (a.seconde, 14.0)] {
        cheminee(m, c, [1.35 * k, 0.85 * k], [q.t.z0 - PRISE, q.t.sommet() + h * k.max(0.8)], brique.fonce(0.92));
    }
}

// --- Eau, transmissions.

fn usine_des_eaux(m: &mut Trousse, q: &Projet<'_>) {
    let baies = Baies {
        zs: 0.15,
        pas: [3.2, 1.2],
        f: [0.7, 0.9, 2.2],
        arc: 0.3,
        porte: Porte { double: true, ..Porte::new(0x3a7ca5) },
        p: [0.9, 2.6, 0.0],
        vides: 0.25,
        ..BAIES
    };
    immeuble(m, q, &Facade { baies, cadre: Some(uni(0x3a7ca5)), barreaux: false });
    let bleu = uni(0x3a7ca5);
    tuyaux(m, q, [bleu, bleu.fonce(0.75)]);
    // Grosse vanne à volant, sortie de terre.
    au_sol(m, q.b, [3.6, 1.8], |m| {
        for s in [-1.0, 1.0] {
            m.tube([s * 1.15, 0.0, -0.3], [s * 1.15, 0.0, 0.7], [0.24; 2], bleu, 14);
            boule(m, [s * 1.15, 0.0, 0.7], 0.27, bleu, 14, 1.0);
            m.fut([s * 0.38, 0.0, 0.7], [s * 0.46, 0.0, 0.7], [0.38; 2], bleu.fonce(0.8), 16, true);
        }
        m.tube([-1.15, 0.0, 0.7], [1.15, 0.0, 0.7], [0.24; 2], bleu, 14);
        m.cyl([0.0; 2], [0.3, 0.2], [0.7, 1.25], bleu, 14, true);
        m.cyl([0.0; 2], [0.05; 2], [1.25, 1.6], uni(0x8d9394), 8, true);
        let rouge = uni(0xa3322a);
        for k in 0..12 {
            let p = |k: usize| autour([0.0; 2], 0.4, TAU * k as f32 / 12.0);
            let (a, b) = (p(k), p(k + 1));
            m.tube([a[0], a[1], 1.55], [b[0], b[1], 1.55], [0.035; 2], rouge, 6);
            if k.is_multiple_of(3) {
                m.tube([0.0, 0.0, 1.55], [a[0], a[1], 1.55], [0.025; 2], rouge, 5);
            }
        }
    });
}

fn transmissions(m: &mut Trousse, q: &Projet<'_>) {
    let baies = Baies {
        zs: 0.1,
        pas: [4.0, 1.4],
        f: [0.55, 1.7, 0.45],
        prof: 0.45,
        porte: Porte { double: true, mat: Mat::Tole, ..Porte::new(0x4b5a62) },
        p: [0.9, 2.3, 0.0],
        vides: 0.5,
        ..BAIES
    };
    immeuble(m, q, &Facade { baies, cadre: None, barreaux: true });
    au_sol(m, q.b, [2.4, 1.6], |m| sacs_de_sable(m, 2.2, 5));
    au_sol(m, q.b, [5.6, 1.2], |m| {
        // Groupe électrogène, son échappement.
        m.boite([-1.1, 1.1], [-0.55, 0.55], [0.12, 1.45], uni(0x55603f), "");
        m.boite([-0.95, -0.1], [-0.57, -0.55], [0.4, 1.2], fini(Mat::Persienne, 0x3e4630), "Y");
        m.boite([0.25, 0.85], [-0.57, -0.55], [0.85, 1.25], uni(0x23211f), "Y");
        m.tube([0.8, 0.2, 1.4], [0.8, 0.2, 2.1], [0.06; 2], uni(0x5a3f30), 8);
    });
}

/// Pylône balisé, haubans et paraboles, radôme.
fn pylone(m: &mut Trousse, q: &Projet<'_>, a: &Ancres) {
    let ([x, y], z) = (a.tour, q.t.z(a.tour));
    let (l, haut) = ((a.r * 0.2).clamp(0.55, 1.2), z + 27.0);
    treillis(m, a.tour, [l, l * 0.45], [z - PRISE, haut], balisage());
    fouet(m, [x, y], [haut - 0.5, haut + 4.0]);
    for (k, (h, r, cap)) in [(12.0, 1.0, -1.2), (17.5, 0.8, 0.6), (21.5, 0.65, 2.6)].into_iter().enumerate() {
        let d = l * (1.0 - h / 27.0 * 0.55) + 0.55;
        let p = autour([x, y], d, cap);
        parabole(m, [p[0], p[1], z + h], [r, cap, 0.12 * k as f32], uni(0xdedbd2));
    }
    // Haubans, au plus large de l'emprise.
    for k in 0..4 {
        let p = autour([x, y], a.r * 0.92, PI / 4.0 + FRAC_PI_2 * k as f32);
        let pied = q.t.z(p);
        for h in [13.0, 24.0] {
            m.tube([p[0], p[1], pied], [x, y, z + h], [0.025; 2], uni(0x5a6062), 4);
        }
        m.boite([p[0] - 0.25, p[0] + 0.25], [p[1] - 0.25, p[1] + 0.25], [pied - 0.2, pied + 0.35], uni(0x8a867b), "z");
    }
    // Radôme.
    let (c, z, n) = (a.seconde, q.t.z(a.seconde), if m.loin { 14 } else { 28 });
    let (r, blanc) = ((a.r * 0.3).clamp(0.9, 2.2), uni(0xe2e0d8));
    m.cyl(c, [r * 0.7; 2], [z - PRISE, z + 0.9], fini(Mat::Beton, 0xa29e94), n, true);
    let profil: Vec<P2> = (2..=12)
        .map(|k| {
            let (s, x) = (PI * k as f32 / 12.0).sin_cos();
            [r * s, z + 0.8 + r * 0.8 - r * x]
        })
        .collect();
    m.galbe(&profil, c, blanc, n);
}
