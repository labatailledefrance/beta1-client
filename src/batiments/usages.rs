//! Usages de la BD TOPO autres que l'habitat (B-02) : bâtiments publics, commerces, usines, élevages,
//! gymnases, garages, hangars, serres, silos, tribunes.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::corps::{Corps, Cote, Face};
use super::couverture::{Couverture, Souche, dalle, egouts, terrasse};
use super::famille::{
    Murs, Projet, VERRE, bois, cours, croisee, elevage, etages, facades, facades_de, percer, perron, taille, uni,
};
use super::habitat::{Baies, faitage, reguliere, toit};
use super::matiere::{Fini, Mat, Texte, fini, textes};
use super::ouvertures::{
    Claveaux, FEN, Fen, Garde, Garniture, HARPE, Harpe, Ouv, Pan, Porte, appui, cadre, chainage, claveaux, fond, harpe,
    hauteur, linteau, marches, noir, pan, socle, travees, vitre,
};
use super::trousse::{P2, P3, Trousse, decaler, dedans, dist};
use super::vegetation::{herbes, lierre_au_hasard, massif};

const HAUT: P3 = [0.0, 0.0, 1.0];

/// Châssis à petits carreaux, `n` en largeur et en hauteur, une part `brises` crevée.
pub(super) fn vitrage(n: [usize; 2], c: u32, brises: f32) -> Garniture {
    Box::new(move |m, o| {
        let (q, y, fer) = (o.contour(), o.prof - 0.03, uni(c));
        m.plaque(&q, y, vitre());
        cadre(m, &q, 0.05, y - 0.04, fer);
        let (w, h) = (o.largeur() / n[0] as f32, (o.z1 - o.z0) / n[1] as f32);
        for i in 1..n[0] {
            let x = o.s0 + i as f32 * w;
            m.boite([x - 0.015, x + 0.015], [y - 0.035, y], [o.z0, hauteur(&o.haut, x)], fer, "YzZ");
        }
        let naissance = o.z1 - o.fleche + 0.01;
        for j in 1..n[1] {
            let z = o.z0 + j as f32 * h;
            if z < naissance {
                m.boite([o.s0, o.s1], [y - 0.03, y], [z - 0.015, z + 0.015], fer, "YxX");
            }
        }
        let brises = if m.soufflees { 0.9 } else { brises };
        for i in 0..n[0] {
            for j in 0..n[1] {
                if o.z0 + (j + 1) as f32 * h > naissance || !m.alea.chance(brises) {
                    continue;
                }
                let (a, b) = (o.s0 + i as f32 * w + 0.02, o.z0 + j as f32 * h + 0.02);
                let k = m.alea.entre(0.75, 1.0);
                let (l, g) = (w - 0.04, h - 0.04);
                m.plaque(&[[a, b], [a + l, b], [a + l * k, b + g], [a + 0.1 * w, b + g * k]], y - 0.008, noir());
            }
        }
    })
}

/// Sphère, ou ellipsoïde si `k` n'est pas 1.
pub(super) fn boule(m: &mut Trousse, [x, y, z]: P3, r: f32, fi: Fini, n: usize, k: f32) {
    let profil: Vec<P2> = (0..=6)
        .map(|i| {
            let (s, c) = (PI * i as f32 / 6.0).sin_cos();
            [r * s, z - r * k * c]
        })
        .collect();
    m.tour(&profil, [x, y], fi, n);
}

/// Balle ronde de paille, couchée, axe à l'angle `cap`.
fn botte(m: &mut Trousse, [x, y, z]: P3, r: f32, cap: f32) {
    let paille = fini(Mat::Uni, 0xb89a5c);
    m.en([x, y, z + r * 0.97], cap, |m| {
        m.fut([-0.6, 0.0, 0.0], [0.6, 0.0, 0.0], [r; 2], paille, 14, true);
        for s in [-1.0, 1.0] {
            m.fut([s * 0.605, 0.0, 0.0], [s * 0.608, 0.0, 0.0], [r * 0.55; 2], paille.fonce(0.7), 10, true);
        }
    });
}

/// Drapeau tricolore sur sa hampe, oblique à la façade.
fn drapeau(m: &mut Trousse, o: P3, cap: f32) {
    m.en(o, cap, |m| {
        m.tube([0.0; 3], [0.0, -1.15, 1.15], [0.02; 2], uni(0xc8b070), 5);
        let p = |u: f32, v: f32| [0.05 * (v * 7.0 + u * 3.0).sin() + 0.02, -0.35 - 0.8 * u, 0.35 + 0.8 * u - v * 0.9];
        for (k, c) in [0x24407a, 0xdcdcd6, 0xa83232].into_iter().enumerate() {
            for i in 0..4 {
                let v = |i: usize| (k as f32 + i as f32 / 4.0) / 3.0;
                let q = [p(0.0, v(i)), p(1.0, v(i)), p(1.0, v(i + 1)), p(0.0, v(i + 1))];
                m.deux_faces(&q, uni(c), uni(c));
            }
        }
    });
}

/// Bâtiment public : travées en arc, chaînes harpées, avant-corps à inscription et fronton à horloge.
pub fn mairie(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let zs = 0.8;
    let (n, e) = etages(b, zs);
    // Une grande mairie garde ses pierres harpées aux étages nobles : à toutes ses fenêtres, elles pèseraient trop.
    let nobles = if n > 4 { 2 } else { n as i32 };
    let pi = uni(0xd8ccb2);
    let pt = taille(0xd8ccb2);
    let r = Baies {
        zs,
        pas: [2.9, 1.15],
        f: [0.6, 0.85, 2.3],
        arc: 0.14,
        prof: 0.25,
        fen: Fen { h: &[0.36, 0.7], c: 0xe4e0d4, ..FEN },
        porte: Porte { double: true, vitree: true, ..Porte::new(0x3e5348) },
        p: [0.8, 3.4, 0.7],
        vides: 0.15,
    };
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).socle(zs - 0.1, 0.08, taille(0xb0a894)),
        |m, c| {
            let mut o = reguliere(m, q, c, &r);
            o.retain(|o| o.genre != 'b');
            o
        },
        |m, c, ouvs| {
            for o in ouvs {
                let k = if o.fleche > 0.3 { 13 } else { 7 };
                claveaux(m, o, &Claveaux { c: [pi, pi.fonce(0.93)], clef: Some(pi), l: 0.3, s: 0.04, n: k });
                for (x, s) in [(o.s0, -1.0), (o.s1, 1.0)].into_iter().filter(|_| o.rang < nobles) {
                    harpe(m, x, [o.z0, o.z1 - o.fleche], pi, s, &Harpe { s: 0.03, h: 0.4, a: 0.32, b: 0.18 });
                }
                if o.genre == 'f' {
                    appui(m, o, pt, [0.12, 0.16, 0.16]);
                }
            }
            if let Some(o) = ouvs.iter().find(|o| o.genre == 'p').filter(|_| c.libre()) {
                perron(m, b, c, o, zs, taille(0xb4ac9a));
                avant_corps(m, q, c, o.centre(), (zs, e, n), textes::MAIRIE);
            }
        },
    );
    let h = b.h;
    m.moulure(&b.p, &[[0.0, zs - 0.1], [0.1, zs - 0.08], [0.1, zs + 0.04], [0.0, zs + 0.1]], pt, true);
    for k in 1..n {
        let z = zs + e * k as f32;
        m.moulure(&b.p, &[[0.0, z - 0.15], [0.1, z - 0.1], [0.1, z + 0.12], [0.17, z + 0.2], [0.0, z + 0.3]], pt, true);
    }
    let corniche = [
        [0.0, h - 0.6],
        [0.06, h - 0.58],
        [0.06, h - 0.3],
        [0.2, h - 0.16],
        [0.34, h - 0.08],
        [0.34, h + 0.02],
        [0.0, h + 0.03],
    ];
    m.moulure(&b.p, &corniche, pt, true);
    chainage(m, &b.p, [zs + 0.1, h - 0.6], pi, &Harpe { s: 0.035, h: 0.42, a: 0.62, b: 0.4 }, |_| false);
    toit(m, q, &Couverture::new(q.p.toit).faitage(faitage(q.p.toit).rayon(0.13)).gouttiere(0x7d8488));
    if let Some(a) = q.t.ailes.first() {
        let s = Souche { d: [0.6, 1.1], fi: fini(Mat::Brique, 0xa8664e), couronne: pt, pots: 3 };
        for k in [0, 1] {
            s.sur_faitage(m, a, (k, 0.8, 0.2), 0.8);
        }
    }
    herbes(m, b, 0.6, 0.45, [1.0; 3]);
}

/// Avant-corps d'une mairie, dans le repère de sa façade, centré sur la porte.
fn avant_corps(m: &mut Trousse, q: &Projet<'_>, c: &Cote, x: f32, (zs, e, n): (f32, f32, usize), nom: Texte) {
    let (h, xa) = (q.b.h, 1.95);
    if x < xa + 0.5 || x > c.l - xa - 0.5 || e < 3.0 {
        return;
    }
    let (pi, pt, clair, encre) = (uni(0xd8ccb2), taille(0xd8ccb2), uni(0xe2d8c2), 0x5a2c20);
    for s in [-1.0, 1.0] {
        let u = x + s * xa;
        m.boite([u - 0.28, u + 0.28], [-0.14, 0.0], [0.0, h - 0.1], pi, "Yz");
        m.boite([u - 0.36, u + 0.36], [-0.2, 0.0], [q.b.fond, zs], taille(0xb8b09c), "Yz");
        m.boite([u - 0.36, u + 0.36], [-0.2, 0.0], [h - 0.5, h - 0.2], pt, "Y");
    }
    let z1 = if n > 1 { zs + e } else { h - 0.3 };
    m.boite([x - 1.6, x + 1.6], [-0.09, 0.0], [z1 - 0.62, z1 - 0.12], clair, "Y");
    m.enseigne(x, -0.1, [z1 - 0.56, 0.36], nom, encre);
    if n > 1 {
        m.boite([x - 1.6, x + 1.6], [-0.09, 0.0], [h - 0.62, h - 0.34], clair, "Y");
        m.enseigne(x, -0.1, [h - 0.55, 0.14], textes::DEVISE, encre);
        let z = z1 + 0.2;
        m.boite([x - 1.5, x + 1.5], [-0.95, 0.0], [z, z + 0.18], pt, "Y");
        Garde::fer(0.95).retours(0.9).pose(m, [x - 1.44, x + 1.44], -0.9, z + 0.18);
        for (s, a) in [(-0.3, -0.6), (0.0, 0.0), (0.3, 0.6)] {
            drapeau(m, [x + s, -0.9, z + 1.0], a);
        }
    }
    if q.t.est_plate() {
        return;
    }
    // Fronton à ressauts, couvert de zinc jusqu'au pan.
    let (zf, w) = (h + 0.1, xa + 0.35);
    let f =
        [[-w, zf], [-1.25, zf + 0.55], [-1.0, zf + 1.6], [0.0, zf + 2.6], [1.0, zf + 1.6], [1.25, zf + 0.55], [w, zf]];
    let zinc = fini(Mat::Zinc, 0x7d8488);
    m.en([x, -0.16, 0.0], 0.0, |m| {
        pan(m, &Pan::sous(f.to_vec(), h - 0.1, q.p.mur), &[]);
        for k in f.windows(2) {
            let ([a, za], [b, zb]) = (k[0], k[1]);
            m.poutre([a, 0.12, za + 0.05], [b, 0.12, zb + 0.05], [0.5, 0.16], pt, HAUT);
            m.poly(&[[a, 0.1, za], [b, 0.1, zb], [b, 3.2, zb], [a, 3.2, za]], zinc);
        }
        horloge(m, [0.0, zf + 1.25], pt);
        boule(m, [0.0, 0.12, zf + 2.95], 0.2, pt, 10, 1.0);
    });
}

/// Horloge ronde, dans le plan du mur.
fn horloge(m: &mut Trousse, [x, z]: P2, pierre: Fini) {
    let p = |r: f32| {
        (0..24)
            .map(|k| {
                let (s, c) = (k as f32 * PI / 12.0).sin_cos();
                [x + r * c, z + r * s]
            })
            .collect::<Vec<P2>>()
    };
    let bord = p(0.74);
    m.plaque(&bord, -0.05, pierre);
    for k in 0..24 {
        let (a, b) = (bord[k], bord[(k + 1) % 24]);
        m.poly(&[[b[0], 0.0, b[1]], [a[0], 0.0, a[1]], [a[0], -0.05, a[1]], [b[0], -0.05, b[1]]], pierre);
    }
    m.plaque(&p(0.6), -0.055, uni(0xe9e6da));
    let q = [
        [x - 0.6, -0.062, z - 0.6],
        [x + 0.6, -0.062, z - 0.6],
        [x + 0.6, -0.062, z + 0.6],
        [x - 0.6, -0.062, z + 0.6],
    ];
    m.panneau(&q, 1.0, fini(Mat::Horloge, 0x1c1c1c));
}

/// Commerce de grande surface : bardage, bandeau, entrée vitrée en saillie, quais derrière.
pub fn commerce(m: &mut Trousse, q: &Projet<'_>) {
    let (b, h) = (q.b, q.b.h);
    let teinte = m.alea.parmi(&[0xa8453a, 0x3a5f8a, 0x4a7a4a, 0xc08a3a]);
    let (gris, alu, marque) = (uni(0x6f7476), 0xc8c8c4, uni(teinte));
    let bardage = fini(Mat::Bac, 0xc9c8c2);
    let zv = 3.4f32.min(h - 1.2);
    let ze = (h - 0.9).min(3.6);
    facades(
        m,
        q,
        &Murs::new(b, bardage).socle(0.35, 0.04, fini(Mat::BetonLisse, 0x8f8c85)),
        |m, c| {
            let mut out = Vec::new();
            if let Some(s) = b.porte_sur(c).filter(|_| c.l > 9.0) {
                let x = s.clamp(3.6, c.l - 3.6);
                out.push(Ouv::axe(x, 3.0, 0.0, ze).prof(1.6).genre('e').avec(vitrage([6, 2], alu, 0.1)));
                let mut k = 0;
                for x in travees(c.l, 2.95, 1.4, 2.7) {
                    k += 1;
                    let v = Ouv::axe(x, 1.35, 0.35, zv).prof(0.15).genre('v').rang(k);
                    out.push(v.avec(vitrage([2, 1], alu, 0.05)));
                }
            } else if c.face == Face::Arriere && c.l > 14.0 {
                for k in 0..3 {
                    let x = c.l * 0.3 + 4.2 * k as f32;
                    let o = Ouv::new(x, x + 3.0, 1.1, 4.3f32.min(h - 0.5)).prof(0.35).genre('q');
                    out.push(o.avec(fond(fini(Mat::Rideau, 0xb0b0aa))));
                }
            } else if c.l > 8.0 {
                let o = Ouv::axe(c.l * m.alea.entre(0.2, 0.8), 0.5, 0.0, 2.15).prof(0.15).genre('s');
                out.push(o.avec(Porte::new(0x5a6266).pose()));
            }
            out
        },
        |m, c, ouvs| {
            for o in ouvs {
                match o.genre {
                    'v' if o.rang % 4 == 1 => {
                        for k in 0..3 {
                            let (z, d) = (0.8 + 0.95 * k as f32, m.alea.entre(-0.2, 0.2));
                            let (a, b) = ([o.s0 - 0.1, -0.03, z], [o.s1 + 0.15, -0.03, z + d]);
                            m.poutre(a, b, [0.035, 0.3], bois(0x94794f), HAUT);
                        }
                    }
                    'q' => {
                        let butoir = uni(0x2a2c2e);
                        m.boite([o.s0 - 0.25, o.s0], [-0.35, 0.0], [0.9, o.z1 + 0.25], butoir, "Y");
                        m.boite([o.s1, o.s1 + 0.25], [-0.35, 0.0], [0.9, o.z1 + 0.25], butoir, "Y");
                        m.boite([o.s0 - 0.25, o.s1 + 0.25], [-0.35, 0.0], [o.z1, o.z1 + 0.3], butoir, "Y");
                    }
                    'e' => entree(m, q, o.centre(), marque),
                    _ => {}
                }
            }
            if c.face != Face::Arriere && c.libre() && h > 4.6 {
                let (a, z) = ((h - 2.0).max(ze + 0.4), h - 0.2);
                m.boite([-0.12, c.l + 0.12], [-0.12, 0.0], [a, z], fini(Mat::Bac, teinte), "Y");
            }
        },
    );
    terrasse(m, b, h, 0.45, gris, fini(Mat::Gravier, 0x97948c));
    toit_technique(m, q);
    herbes(m, b, 0.6, 0.6, [1.0; 3]);
}

/// Avant-corps d'une entrée de magasin, enseigne et chariots, dans le repère du mur.
fn entree(m: &mut Trousse, q: &Projet<'_>, x: f32, marque: Fini) {
    let h = q.b.h;
    let (panneau, gris) = (fini(Mat::Panneau, 0xd8d6ce), uni(0x6f7476));
    let (d, z, z1) = (2.6, (h - 0.7).min(4.1), h + 1.5);
    for s in [-1.0, 1.0] {
        let u = x + s * 3.55;
        m.boite([u - 0.45, u + 0.45], [-d, 0.0], [q.b.fond, z1], panneau, "Yz");
    }
    m.boite([x - 3.1, x + 3.1], [-d, 0.0], [z, z1], panneau, "Y");
    m.boite([x - 4.15, x + 4.15], [-d - 0.1, 0.2], [z1, z1 + 0.2], gris, "");
    m.boite([x - 3.8, x + 3.8], [-d - 0.08, -d], [z + 0.6, z + 2.0], marque, "Y");
    m.enseigne(x, -d - 0.09, [z + 0.9, 0.8], textes::SUPERMARCHE, 0xefece2);
    let grille = fini(Mat::Grillage, 0x9a9c9c);
    let mut places: Vec<(f32, f32, f32)> = (0..5).map(|k| (x - 5.2 + 0.3 * k as f32, -2.2, FRAC_PI_2)).collect();
    for _ in 0..3 {
        places.push((x + m.alea.entre(-5.0, 7.0), -m.alea.entre(3.6, 7.5), m.alea.entre(0.0, TAU)));
    }
    for (u, y, cap) in places {
        m.en([u, y, 0.0], cap, |m| {
            let f = [[-0.28, -0.42], [0.28, -0.42], [0.33, 0.42], [-0.33, 0.42]];
            for k in 0..4 {
                m.voile(f[k], f[(k + 1) % 4], [0.45, 0.95], 2.0, grille);
                m.tube([f[k][0], f[k][1], 0.06], [f[k][0], f[k][1], 0.95], [0.012; 2], uni(0x8a8c8c), 4);
            }
            m.panneau(&f.map(|p| [p[0], p[1], 0.45]), 2.0, grille);
            m.tube([-0.33, 0.5, 1.03], [0.33, 0.5, 1.03], [0.02; 2], marque, 5);
        });
    }
}

/// Lanterneaux et groupes froids d'un toit plat.
fn toit_technique(m: &mut Trousse, q: &Projet<'_>) {
    let (b, z) = (q.b, q.t.z0 + 0.1);
    let interieur = decaler(&b.p, -1.8, true);
    let pose = |p: P2| dedans(p, &interieur) && !b.trous.iter().any(|t| dedans(p, t));
    let (nx, ny) = ((b.largeur() / 9.0) as usize, (b.profondeur() / 9.0) as usize);
    for i in 0..nx.min(8) {
        for j in 0..ny.min(8) {
            let x = b.x[0] + b.largeur() * (i as f32 + 0.5) / nx.min(8) as f32;
            let y = b.y[0] + b.profondeur() * (j as f32 + 0.5) / ny.min(8) as f32;
            if !pose([x, y]) {
                continue;
            }
            if (i * 3 + j) % 5 == 2 {
                let gaine = fini(Mat::Zinc, 0x9a9ea0);
                m.boite([x - 1.1, x + 1.1], [y - 1.5, y + 1.5], [z + 0.25, z + 1.8], fini(Mat::Panneau, 0xb4b6b2), "z");
                for s in [-0.75, 0.75] {
                    m.cyl([x, y + s], [0.5; 2], [z + 1.8, z + 1.95], uni(0x4a4e50), 12, true);
                }
                m.boite([x + 1.1, x + 2.9], [y - 0.3, y + 0.3], [z + 0.4, z + 0.9], gaine, "");
                continue;
            }
            m.boite([x - 0.8, x + 0.8], [y - 1.2, y + 1.2], [z, z + 0.4], uni(0xb8b8b2), "z");
            let p = [[x - 0.75, y - 1.15], [x + 0.75, y - 1.15], [x + 0.75, y + 1.15], [x - 0.75, y + 1.15]];
            m.plat(&p, z + 0.42, fini(Mat::Panneau, 0xc8d0ce));
        }
    }
}

/// Bâtiment d'activité : brique et sheds d'une filature, sinon halle de bardage.
pub fn industriel(m: &mut Trousse, q: &Projet<'_>) {
    let filature = q.t.ailes.iter().any(|a| a.plans.iter().any(|p| p.raide)) || q.p.mur.mat == Mat::Brique;
    if filature {
        atelier(m, q, Some(textes::FILATURE));
    } else {
        halle(m, q, true);
    }
}

/// Atelier de brique, sheds ou terrasse ; `nom` : l'inscription au-dessus de la porte.
pub(super) fn atelier(m: &mut Trousse, q: &Projet<'_>, nom: Option<Texte>) {
    let (b, h) = (q.b, q.b.h);
    let (c, fonce, pi) = (q.p.mur, q.p.mur.fonce(0.8), taille(0xa8a294));
    let bas = h < 4.2;
    facades(
        m,
        q,
        &Murs::new(b, c),
        |m, k| {
            let (x, p) = percer(b, k, 4.6, 0.9, 3.0);
            let mut out = Vec::new();
            for (j, x) in x.into_iter().enumerate() {
                let z1 = 4.7f32.min(h - 0.35);
                if p == Some(j) {
                    let o = Ouv::axe(x, 1.6, 0.0, 4.4f32.min(h - 0.4)).arc(0.6, 10).prof(0.35).genre('p');
                    out.push(o.avec(Porte { double: true, ..Porte::planches(0x4a5a54) }.pose()));
                } else if k.long() || m.alea.chance(0.7) {
                    let o = Ouv::axe(x, 1.35, if bas { 1.0 } else { 1.3 }, z1).arc(0.45, 10).prof(0.28).genre('f');
                    out.push(o.avec(vitrage([6, 6], 0x3c4a48, 0.22)));
                    if h > 8.6 {
                        let o = Ouv::axe(x, 1.35, 5.6, 8.2f32.min(h - 0.4)).arc(0.45, 10).prof(0.28).genre('f').rang(1);
                        out.push(o.avec(vitrage([6, 5], 0x3c4a48, 0.22)));
                    }
                }
            }
            out
        },
        |m, k, ouvs| {
            for o in ouvs {
                claveaux(m, o, &Claveaux { c: [fonce, fonce.fonce(0.85)], clef: None, l: 0.36, s: 0.04, n: 15 });
                if o.genre == 'f' {
                    appui(m, o, pi, [0.1, 0.14, 0.12]);
                }
            }
            if !k.libre() || k.l < 3.0 {
                return;
            }
            let n = (k.l / 4.6).round().max(1.0) as usize;
            for i in 0..=n {
                let x = (k.l * i as f32 / n as f32).clamp(0.3, k.l - 0.3);
                if ouvs.iter().any(|o| o.s0 - 0.3 < x && x < o.s1 + 0.3) {
                    continue;
                }
                m.boite([x - 0.3, x + 0.3], [-0.16, 0.0], [b.fond, h - 0.35], c.fonce(0.94), "Yz");
                m.boite([x - 0.38, x + 0.38], [-0.24, 0.0], [h - 0.35, h - 0.1], pi, "Y");
                for s in [-1.0, 1.0] {
                    let z = h - 1.0;
                    m.poutre(
                        [x - 0.22, -0.18, z - s * 0.22],
                        [x + 0.22, -0.18, z + s * 0.22],
                        [0.03, 0.06],
                        uni(0x1e1f20),
                        HAUT,
                    );
                }
            }
            for w in q.t.profil(k.a, k.b).windows(2).filter(|w| w[1][0] - w[0][0] > 0.1) {
                m.poutre([w[0][0], 0.1, w[0][1] + 0.06], [w[1][0], 0.1, w[1][1] + 0.06], [0.5, 0.12], pi, HAUT);
            }
            let place = ouvs.iter().find(|o| o.genre == 'p').filter(|_| h > 5.6 && k.l > 14.0);
            if let Some((o, nom)) = place.zip(nom) {
                m.boite(
                    [o.centre() - 3.0, o.centre() + 3.0],
                    [-0.06, 0.0],
                    [h - 0.95, h - 0.4],
                    fini(Mat::Enduit, 0xcfc4aa),
                    "Y",
                );
                m.enseigne(o.centre(), -0.07, [h - 0.88, 0.42], nom, 0x4a2a20);
            }
        },
    );
    if q.t.est_plate() {
        terrasse(m, b, h, 0.5, c.fonce(0.9), fini(Mat::Gravier, 0x8d8a83));
        toit_technique(m, q);
    } else {
        let verriere = Fini { mat: Mat::Vitre, c: [0.06, 0.075, 0.08] };
        let couv = Couverture { raide: Some(verriere), ..Couverture::new(q.p.toit) };
        super::couverture::couvrir(m, b, q.t, &couv, c);
        fers_de_sheds(m, q);
        cour_d_usine(m, q);
    }
    lierre_au_hasard(m, b, 0.5);
    herbes(m, b, 1.0, 0.7, [1.0; 3]);
}

/// Fers des verrières et chéneaux entre les travées.
fn fers_de_sheds(m: &mut Trousse, q: &Projet<'_>) {
    let (fer, zinc) = (uni(0x6a7472), fini(Mat::Zinc, 0x6f7679));
    for a in q.t.ailes.iter().filter(|a| a.plans.iter().any(|p| p.raide)) {
        let Some([p, f]) = a.faite else { continue };
        let (x0, z0, z1) = (a.murs.iter().map(|c| c[0]).fold(f32::MAX, f32::min), a.z0 + 0.04, a.zr + 0.04);
        let n = ((f[1] - p[1]) / 1.5).round().clamp(2.0, 40.0) as usize;
        for j in 0..=n {
            let y = p[1] + 0.2 + (f[1] - p[1] - 0.4) * j as f32 / n as f32;
            m.poutre([x0, y, z0], [p[0], y, z1], [0.06, 0.06], fer, HAUT);
            if j < n && m.alea.chance(0.3) {
                // Un carreau tombé.
                let (t0, t1) = m.alea.parmi(&[(0.05, 0.3), (0.36, 0.63), (0.7, 0.95)]);
                let g = |t: f32, y: f32| [x0 + (p[0] - x0) * t - 0.02, y, z0 + (z1 - z0) * t];
                m.poly(&[g(t0, y + 1.2), g(t0, y + 0.1), g(t1, y + 0.1), g(t1, y + 1.2)], noir());
            }
        }
        m.poutre([p[0], p[1], z1], [f[0], f[1], z1], [0.3, 0.1], zinc, HAUT);
    }
}

/// Palettes et fûts laissés contre la façade.
fn cour_d_usine(m: &mut Trousse, q: &Projet<'_>) {
    let Some(f) = q.b.facade().filter(|f| f.l > 14.0 && f.libre()) else { return };
    let s = q.b.porte_sur(&f).unwrap_or(0.0);
    let x = if s > f.l / 2.0 { 2.0 } else { f.l - 5.5 };
    let t = x / f.l;
    let z = q.b.sol([f.a[0] + (f.b[0] - f.a[0]) * t, f.a[1] + (f.b[1] - f.a[1]) * t - 1.0]);
    m.sur(f.a, f.b, |m, _| {
        m.en([x, 0.0, z], 0.0, |m| {
            let clair = bois(0x94805c);
            for k in 0..5 {
                let z = 0.15 * k as f32;
                m.boite([0.0, 1.2], [-1.6, -0.6], [z + 0.11, z + 0.14], clair, "");
                for y in [-1.55, -1.15, -0.75] {
                    m.boite([0.0, 1.2], [y, y + 0.1], [z, z + 0.11], clair.fonce(0.85), "zZ");
                }
            }
            for (u, y, c) in [(2.4, -0.7, 0x4a6a7a), (3.05, -0.8, 0x8a4a34), (2.7, -1.4, 0x4a6a7a)] {
                m.cyl([u, y], [0.29; 2], [0.0, 0.88], uni(c), 12, true);
            }
        });
    });
}

/// Poteaux d'une halle.
const POTEAU: u32 = 0xd0cdc4;

/// Halle de bardage : poteaux, portes sectionnelles, bandeau translucide.
fn halle(m: &mut Trousse, q: &Projet<'_>, usine: bool) {
    murs_de_halle(m, q, usine);
    let poteau = uni(POTEAU);
    if q.t.est_plate() {
        terrasse(m, q.b, q.b.h, 0.4, poteau.fonce(0.8), fini(Mat::Gravier, 0x97948c));
        toit_technique(m, q);
    } else {
        let metal = if matches!(q.p.toit.mat, Mat::Bac | Mat::Tole) { q.p.toit } else { fini(Mat::Bac, 0x9a9e9c) };
        toit(m, q, &Couverture::new(metal).ep(0.12).faitage(faitage(metal)).rive(poteau).gouttiere(0xb8b8b2));
        plaques_translucides(m, q, fini(Mat::Panneau, 0xccd6d2), 7.5);
    }
    herbes(m, q.b, 0.8, 0.6, [1.0; 3]);
}

/// Murs d'une halle : soubassement, bardage, poteaux, bandeau.
pub(super) fn murs_de_halle(m: &mut Trousse, q: &Projet<'_>, usine: bool) {
    let (b, h) = (q.b, q.b.h);
    let (bac, poteau) = (if q.p.mur.mat == Mat::Bac { q.p.mur } else { fini(Mat::Bac, 0x9aa2a4) }, uni(POTEAU));
    let bas = if q.p.mur.mat == Mat::Bac { fini(Mat::BetonLisse, 0xb4aea2) } else { q.p.mur };
    let zb = if usine { 1.1f32.min(h * 0.3) } else { 2.9f32.min(h * 0.45) };
    let bandeau = [h - 1.9, h - 0.7];
    let zp = 4.2f32.min(h - 0.5);
    facades(
        m,
        q,
        &Murs::new(b, bac).socle(zb, 0.05, bas),
        |m, c| {
            let (x, p) = percer(b, c, 5.0, 0.8, 3.4);
            let mut out = Vec::new();
            for (j, x) in x.into_iter().enumerate() {
                if p == Some(j) || usine && c.long() && m.alea.chance(0.3) {
                    let o = Ouv::axe(x, 1.7, 0.0, zp).prof(0.2).genre('q');
                    out.push(o.avec(fond(fini(Mat::Rideau, 0x8f9a98))));
                } else if m.alea.chance(0.3) {
                    let o = Ouv::axe(x, 0.7, 1.7, 2.6).prof(0.12).genre('f');
                    out.push(o.avec(vitrage([2, 1], 0xc8c8c4, 0.15)));
                }
            }
            if p.is_some() && c.l > 6.0 {
                let o = Ouv::new(0.8, 1.75, 0.0, 2.15).prof(0.15).genre('s');
                out.push(o.avec(Porte::new(0x5a6266).pose()));
            }
            out
        },
        |m, c, ouvs| {
            if !c.libre() || c.l < 2.0 {
                return;
            }
            let n = (c.l / 5.0).round().max(1.0) as usize;
            if h > 4.6 {
                m.boite([0.2, c.l - 0.2], [-0.015, 0.0], bandeau, fini(Mat::Panneau, 0xc4d0cc), "Y");
            }
            for k in 0..=n {
                let x = (c.l * k as f32 / n as f32).clamp(0.16, c.l - 0.16);
                if ouvs.iter().all(|o| x + 0.2 < o.s0 || x - 0.2 > o.s1) {
                    m.boite([x - 0.14, x + 0.14], [-0.18, 0.0], [b.fond, h - 0.2], poteau, "Yz");
                }
            }
            super::ouvertures::lit(m, [0.0, c.l], ouvs, [zb - 0.05, zb + 0.06], 0.07, poteau);
            for o in ouvs.iter().filter(|o| o.genre == 'q') {
                perron(m, b, c, o, 0.0, fini(Mat::Beton, 0xa29e94));
            }
        },
    );
}

/// Plaques éclairantes sur les longs pans, tous les `pas` mètres.
fn plaques_translucides(m: &mut Trousse, q: &Projet<'_>, fi: Fini, pas: f32) {
    for e in egouts(q.t) {
        for x in travees(e.l, pas, 2.0, 1.2) {
            let (y0, y1) = (e.w * 0.25, e.w * 0.75);
            if !e.libre(q.t, [x, y0]) || !e.libre(q.t, [x, y1]) {
                continue;
            }
            let z = |y: f32| e.z + e.pente * y + 0.05;
            let p = [[x - 0.6, y0, z(y0)], [x + 0.6, y0, z(y0)], [x + 0.6, y1, z(y1)], [x - 0.6, y1, z(y1)]];
            m.sur(e.a, e.b, |m, _| m.poly(&p, fi));
        }
    }
}

/// Gymnase : béton, bardage de couleur, bandeau translucide, hall vitré.
pub fn sportif(m: &mut Trousse, q: &Projet<'_>) {
    let (b, h) = (q.b, q.b.h);
    if b.surface() < 260.0 || h < 5.0 {
        halle(m, q, false);
        return;
    }
    let teinte = m.alea.parmi(&[0x54788a, 0x8a5a4a, 0x5f7f5c]);
    let (ac, be, blanc) = (fini(Mat::Bac, teinte), q.p.mur, uni(0xd0cdc4));
    let z = [h * 0.37, h * 0.65, h * 0.88];
    facades(
        m,
        q,
        &Murs::new(b, ac).socle(z[0], 0.04, be),
        |_, c| {
            let mut out = Vec::new();
            if let Some(s) = b.porte_sur(c) {
                let o = Ouv::axe(s.clamp(1.6, (c.l - 1.6).max(1.6)), 1.0, 0.0, 2.3).prof(0.2).genre('p');
                out.push(o.avec(Porte { double: true, vitree: true, ..Porte::new(0x8a3e34) }.pose()));
            } else if c.l > 8.0 {
                let o = Ouv::axe(c.l - 2.0, 0.6, 0.0, 2.2).prof(0.2).genre('s');
                out.push(o.avec(Porte::new(0x8a3e34).pose()));
            }
            out
        },
        |m, c, ouvs| {
            if !c.libre() || c.l < 3.0 {
                return;
            }
            m.boite([0.1, c.l - 0.1], [-0.02, 0.0], [z[1], z[2]], fini(Mat::Panneau, 0xc4d0cc), "Y");
            let n = (c.l / 5.0).round().max(1.0) as usize;
            let e = c.l / n as f32;
            for k in 0..=n {
                let x = (e * k as f32).clamp(0.2, c.l - 0.2);
                if ouvs.iter().all(|o| x + 0.2 < o.s0 || x - 0.2 > o.s1) {
                    m.boite([x - 0.18, x + 0.18], [-0.22, 0.0], [b.fond, h - 0.2], blanc, "Yz");
                }
                if k < n && m.alea.chance(0.3) {
                    let a = x + e * m.alea.parmi(&[0.2, 0.4, 0.6]);
                    let p = [[a, z[1] + 0.05], [a + 0.9, z[1] + 0.05], [a + 0.75, z[2] - 0.3], [a + 0.2, z[2] - 0.6]];
                    m.plaque(&p, -0.03, noir());
                }
            }
            for zz in z {
                super::ouvertures::lit(m, [0.0, c.l], ouvs, [zz - 0.06, zz + 0.06], 0.06, blanc);
            }
            if let Some(o) = ouvs.iter().find(|o| o.genre == 'p') {
                auvent(m, q, c, o.centre(), blanc);
            }
        },
    );
    if q.t.est_plate() {
        terrasse(m, b, h, 0.4, blanc, fini(Mat::Gravier, 0x97948c));
        toit_technique(m, q);
    } else {
        let metal = if q.p.toit.mat == Mat::Bac { q.p.toit } else { fini(Mat::Bac, 0x9a9e9c) };
        toit(m, q, &Couverture::new(metal).ep(0.12).faitage(faitage(metal)).rive(blanc).gouttiere(0xb8b8b2));
        plaques_translucides(m, q, fini(Mat::Panneau, 0xccd6d2), 8.0);
    }
    herbes(m, b, 0.8, 0.6, [1.0; 3]);
}

/// Auvent d'entrée d'un équipement, son nom, ses arceaux, dans le repère du mur.
fn auvent(m: &mut Trousse, q: &Projet<'_>, c: &Cote, x: f32, blanc: Fini) {
    let w = 4.0f32.min(x - 0.3).min(c.l - x - 0.3);
    if w > 1.0 {
        m.boite([x - w, x + w], [-2.4, 0.0], [3.0, 3.3], uni(0x8a3e34), "Y");
        for u in [x - w + 0.3, x + w - 0.3] {
            m.cyl([u, -2.1], [0.09; 2], [q.b.fond, 3.0], blanc, 10, false);
        }
    }
    if c.l > 14.0 {
        let l = 0.8f32.min((x.min(c.l - x) * 1.6) / textes::GYMNASE.allonge);
        m.enseigne(x, -0.06, [q.b.h * 0.51 - l / 2.0, l], textes::GYMNASE, 0xe8e6dc);
    }
    let fer = uni(0x8a8f8e);
    for k in 0..5 {
        let u = x + w + 1.2 + 0.9 * k as f32;
        if u < c.l {
            m.tube([u, -2.6, -0.1], [u, -2.6, 0.8], [0.025; 2], fer, 5);
            m.tube([u, -2.6, 0.8], [u, -1.9, 0.8], [0.025; 2], fer, 5);
            m.tube([u, -1.9, 0.8], [u, -1.9, -0.1], [0.025; 2], fer, 5);
        }
    }
}

/// Long pan ouvert d'une étable : le plus long côté libre sans porte, au sud si deux se valent.
fn pan_ouvert(b: &Corps<'_>) -> Option<Cote> {
    let valeur = |c: &Cote| c.l * (1.0 + 0.1 * (b.monde(c.b)[0] - b.monde(c.a)[0]) / c.l);
    b.cotes()
        .into_iter()
        .filter(|c| c.libre() && c.l > 12.0 && b.h > 3.6 && b.porte_sur(c).is_none())
        .max_by(|c, d| valeur(c).total_cmp(&valeur(d)))
}

/// Habille le long pan ouvert d'une étable : poteaux d'acier, muret, cornadis, bandeau de planches,
/// paille et abreuvoir. Les autres murs se voient alors du dedans.
fn ouvrir(m: &mut Trousse, q: &Projet<'_>, c: &Cote, [be, bo]: [Fini; 2]) {
    let b = q.b;
    for k in b.cotes().iter().filter(|k| k.i != c.i) {
        let haut = q.t.profil(k.a, k.b);
        m.sur(k.a, k.b, |m, _| {
            for w in haut.windows(2).filter(|w| w[1][0] - w[0][0] > 0.01) {
                let ([u, hu], [v, hv]) = (w[0], w[1]);
                let p = [[u, 0.06, b.fond], [v, 0.06, b.fond], [v, 0.06, hv], [u, 0.06, hu]];
                m.poly_r(&p, be.fonce(0.45), true);
            }
        });
    }
    m.plat(&b.p, 0.02, fini(Mat::Beton, 0x6e675a));
    let haut = q.t.profil(c.a, c.b);
    m.sur(c.a, c.b, |m, l| {
        let n = (l / 5.0).round().max(2.0) as usize;
        for k in 0..=n {
            let x = (l * k as f32 / n as f32).clamp(0.15, l - 0.15);
            m.boite([x - 0.1, x + 0.1], [-0.02, 0.24], [0.0, hauteur(&haut, x) - 0.05], uni(0x6f3a30), "zZ");
        }
        m.boite([0.0, l], [0.0, 0.2], [b.fond, 1.1], be, "zxX");
        for z in [1.45, 1.8] {
            m.tube([0.0, 0.1, z], [l, 0.1, z], [0.03; 2], uni(0x8a8f8e), 5);
        }
        for w in haut.windows(2).filter(|w| w[1][0] - w[0][0] > 0.01) {
            let ([u, hu], [v, hv]) = (w[0], w[1]);
            let p = |y: f32| [[u, y, hu - 1.7], [v, y, hv - 1.7], [v, y, hv], [u, y, hu]];
            m.poly(&p(0.0), bo);
            m.poly_r(&p(0.06), bo.fonce(0.6), true);
        }
        for (d, z) in [(3.2, 0.02), (4.9, 0.02), (6.6, 0.02), (4.05, 1.32), (13.0, 0.02), (14.7, 0.02)] {
            if d < l - 1.0 {
                botte(m, [l - d, 1.4, z], 0.75, FRAC_PI_2);
            }
        }
        if l > 14.0 {
            let (x, t) = ([l - 11.4, l - 9.0], (l - 10.2) / l);
            let z = b.sol([c.a[0] + (c.b[0] - c.a[0]) * t, c.a[1] + (c.b[1] - c.a[1]) * t]);
            m.boite(x, [-1.3, -0.5], [z - 0.2, z + 0.6], fini(Mat::Zinc, 0x9a9ea0), "zZ");
            m.poly(
                &[[x[0], -1.3, z + 0.59], [x[1], -1.3, z + 0.59], [x[1], -0.5, z + 0.59], [x[0], -0.5, z + 0.59]],
                vitre(),
            );
        }
    });
}

/// Bâtiment d'élevage : murs bas, claire-voie de planches, long pan ouvert, portail coulissant, balles
/// de paille.
pub fn agricole(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    if !elevage(b, q.p.mur.mat) {
        grange(m, q);
        return;
    }
    let (be, bo) = (fini(Mat::Beton, 0xa8a398), q.p.mur);
    let ouvert = pan_ouvert(b);
    let zb = 2.2f32.min(b.h * 0.45);
    let zp = 4.6f32.min(b.h - 0.35);
    let murs = Murs::new(b, uni(0x141210)).socle(zb, 0.02, be);
    facades_de(
        m,
        q,
        &murs,
        |c| ouvert.is_none_or(|o| o.i != c.i),
        |_, c| {
            let mut out = Vec::new();
            if let Some(s) = b.porte_sur(c).filter(|_| c.l > 7.0) {
                let w = 2.4f32.min(c.l * 0.3);
                out.push(Ouv::axe(s.clamp(w + 0.3, c.l - w - 0.3), w, 0.0, zp).prof(0.1).genre('p').avec(fond(noir())));
            }
            out
        },
        |m, c, ouvs| {
            if !c.libre() {
                return;
            }
            claire_voie(m, q, c, ouvs, zb, bo);
            for o in ouvs {
                // Portail coulissant entrouvert sur son rail.
                let (a, e, bac) = (o.s0, o.s1, fini(Mat::Bac, 0x5e7466));
                let rail = [(a - 2.4).max(0.1), (e + 2.4).min(c.l - 0.1)];
                m.poutre([rail[0], -0.1, zp + 0.1], [rail[1], -0.1, zp + 0.1], [0.1, 0.14], uni(0x5a5e5e), HAUT);
                for x in [[(a - 2.2).max(0.1), a + 0.25], [e - 0.9, (e + 1.6).min(c.l - 0.1)]] {
                    m.boite(x, [-0.13, -0.06], [0.06, zp], bac, "");
                    for z in [0.2, zp / 2.0, zp - 0.2] {
                        m.boite(x, [-0.16, -0.13], [z - 0.06, z + 0.06], uni(0x4c6054), "Y");
                    }
                }
                perron(m, b, c, o, 0.0, be);
            }
        },
    );
    cours(m, q, &murs);
    // Contre un voisin plus bas, le muret monte jusqu'à son toit, et la claire-voie le dépasse.
    for c in b.cotes().iter().filter(|c| !c.libre()) {
        let z = zb.max(c.aveugle).min(b.h);
        m.sur(c.a, c.b, |m, l| {
            socle(m, l, &[], [b.fond, z], 0.02, be);
            claire_voie(m, q, c, &[], z, bo);
        });
    }
    if let Some(c) = &ouvert {
        ouvrir(m, q, c, [be, bo]);
    }
    let metal = if q.p.toit.mat == Mat::Gravier { fini(Mat::Tole, 0x8f918c) } else { q.p.toit };
    toit(
        m,
        q,
        &Couverture::new(metal).ep(0.06).faitage(faitage(metal).rayon(0.18)).sous(uni(0x5a5650)).gouttiere(0x8f9290),
    );
    if matches!(metal.mat, Mat::Tole | Mat::Bac) {
        plaques_translucides(m, q, fini(Mat::Tole, 0xc2cabc), 5.0);
    }
    if let Some(f) = b.facade().filter(|f| f.l > 8.0 && f.libre()) {
        let s = b.porte_sur(&f).unwrap_or(f.l / 2.0);
        m.sur(f.a, f.b, |m, l| {
            let x = if s > l / 2.0 { s - 4.6 } else { s + 4.6 };
            if x > 1.0 && x < l - 1.0 {
                for (dx, y, a) in [(0.0, -1.2, 0.4), (1.5, -2.2, 1.3), (-0.4, -3.0, 0.1)] {
                    let p = [f.a[0] + (x + dx) * (f.b[0] - f.a[0]) / l, f.a[1] + y];
                    botte(m, [x + dx, y, b.sol(p)], 0.72, a);
                }
            }
        });
    }
    herbes(m, b, 0.9, 0.65, [1.0; 3]);
}

/// Planches ajourées au-dessus d'un mur bas, interrompues aux portails, quelques-unes tombées.
fn claire_voie(m: &mut Trousse, q: &Projet<'_>, c: &Cote, ouvs: &[Ouv], zb: f32, bo: Fini) {
    let haut = q.t.profil(c.a, c.b);
    super::ouvertures::lit(m, [0.0, c.l], ouvs, [zb - 0.1, zb + 0.05], 0.04, bo.fonce(0.8));
    // Un grand bâtiment garde le même nombre de planches, plus larges.
    let pas = (c.l / 120.0).max(0.245);
    let mut x = 0.06;
    while x < c.l - pas * 0.7 {
        let (u, v) = (x, x + pas * 0.78);
        x += pas;
        if m.alea.chance(0.035) {
            continue;
        }
        let bas = ouvs.iter().find(|o| u < o.s1 && v > o.s0).map_or(zb + 0.02, |o| o.z1);
        let (hu, hv) = (hauteur(&haut, u), hauteur(&haut, v));
        if hu.min(hv) - bas < 0.1 {
            continue;
        }
        let k = m.alea.entre(0.8, 1.12);
        let uv = [[k, bas / 2.0], [k + 0.1, bas / 2.0], [k + 0.1, hv / 2.0], [k, hu / 2.0]];
        m.poly_uv(&[[u, -0.03, bas], [v, -0.03, bas], [v, -0.03, hv], [u, -0.03, hu]], &uv, bo.fonce(k));
    }
}

/// Grange de maçonnerie : grande porte de planches, jours étroits.
fn grange(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let pi = q.p.mur.en(Mat::Taille).vers(0xd0cabc, 0.4);
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).tableau(pi),
        |m, c| {
            let mut out = Vec::new();
            let zp = 3.4f32.min(b.h - 0.35);
            if let Some(s) = b.porte_sur(c).filter(|_| c.l > 3.4) {
                let w = 1.5f32.min(c.l * 0.3);
                let o = Ouv::axe(s.clamp(w + 0.3, c.l - w - 0.3), w, 0.0, zp).prof(0.3).genre('p');
                out.push(o.avec(Porte { double: true, ..Porte::planches(q.p.porte) }.pose()));
            }
            for x in travees(c.l, 3.6, 1.2, 0.5) {
                if m.alea.chance(0.6) {
                    let o = Ouv::axe(x, 0.22, 1.4, 2.3f32.min(b.h - 0.4)).prof(0.35).genre('j');
                    out.push(o.avec(fond(noir())));
                }
            }
            out
        },
        |m, c, ouvs| {
            for o in ouvs {
                linteau(m, o, bois(0x7a6448), [0.24, 0.2, 0.015]);
                for (x, s) in [(o.s0, -1.0), (o.s1, 1.0)] {
                    harpe(m, x, [o.z0, o.z1], pi, s, &Harpe { a: 0.36, b: 0.2, ..HARPE });
                }
                if o.genre == 'p' {
                    perron(m, b, c, o, 0.0, pi);
                }
            }
        },
    );
    if q.p.mur.mat != Mat::Brique {
        chainage(m, &b.p, [-0.2, b.h - 0.1], pi, &HARPE, |_| false);
    }
    toit(m, q, &Couverture::new(q.p.toit).faitage(faitage(q.p.toit)).rive(bois(0x8a857a)));
    lierre_au_hasard(m, b, 0.6);
    herbes(m, b, 1.3, 0.65, [1.0; 3]);
}

/// Garage ou remise : porte basculante, lucarne barrée, tôles lestées, bois et bidons.
pub fn annexe(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let garage = b.facade().is_some_and(|f| f.l > 2.6) && b.surface() > 11.0;
    let zp = 2.05f32.min(b.h - 0.2);
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur),
        |m, c| {
            let mut out = Vec::new();
            if let Some(s) = b.porte_sur(c) {
                if garage {
                    let w = 1.2f32.min(c.l * 0.4);
                    let o = Ouv::axe(s.clamp(w + 0.15, (c.l - w - 0.15).max(w + 0.15)), w, 0.0, zp).genre('g');
                    out.push(o.prof(0.12).avec(Box::new(basculante)));
                } else {
                    let w = 0.4f32.min(c.l * 0.35);
                    let o = Ouv::axe(s.clamp(w + 0.12, (c.l - w - 0.12).max(w + 0.12)), w, 0.0, zp).genre('p');
                    out.push(o.prof(0.12).avec(Porte::planches(q.p.porte).pose()));
                }
            } else if c.l > 2.4 && m.alea.chance(0.5) {
                let o = Ouv::axe(c.l * m.alea.entre(0.3, 0.7), 0.4, 1.15, 1.8f32.min(b.h - 0.25)).prof(0.12);
                out.push(croisee(m, b.style, o.genre('f'), Fen { h: &[], c: 0x8a7a5a, ..FEN }, true));
            }
            out
        },
        |m, c, ouvs| {
            for o in ouvs {
                linteau(m, o, fini(Mat::Beton, 0x9a968c), [0.18, 0.2, 0.005]);
                if o.genre != 'f' {
                    perron(m, b, c, o, 0.0, fini(Mat::Beton, 0xa29e94));
                }
            }
        },
    );
    if q.t.est_plate() {
        terrasse(m, b, b.h, 0.12, q.p.mur.fonce(0.9), q.p.toit.en(Mat::Gravier));
    } else {
        toit(m, q, &Couverture::new(q.p.toit).ep(0.06).faitage(faitage(q.p.toit).rayon(0.09)).rive(bois(0x7a6a54)));
        leste(m, q);
    }
    bricoles(m, q);
    lierre_au_hasard(m, b, 0.35);
    herbes(m, b, 1.4, 0.6, [1.0; 3]);
}

/// Porte basculante entrebâillée.
fn basculante(m: &mut Trousse, o: &Ouv) {
    let (y, w) = (-0.32, 0.1);
    let peinte = fini(Mat::PlanchesPeintes, 0x7a8a86);
    m.carre([o.s0, o.s1], 0.3, [0.0, 0.4], noir());
    let (a, b) = (o.s0 + 0.02, o.s1 - 0.02);
    m.poly(&[[a, y, 0.16], [b, y, 0.16], [b, w, o.z1], [a, w, o.z1]], peinte);
    for (x, r) in [(a, false), (b, true)] {
        m.poly_r(&[[x, y, 0.16], [x, w, 0.16], [x, w, o.z1]], noir(), r);
    }
    let c = o.centre();
    m.boite([c - 0.1, c + 0.1], [y + 0.12, y + 0.2], [0.95, 1.0], uni(0x23211f), "");
}

/// Parpaings posés sur un toit de tôle pour le tenir.
fn leste(m: &mut Trousse, q: &Projet<'_>) {
    if !matches!(q.p.toit.mat, Mat::Tole | Mat::ToleRouille | Mat::Bac) {
        return;
    }
    let dedans_du_toit = decaler(&q.b.p, -0.3, true);
    for _ in 0..4 {
        let p = [m.alea.entre(q.b.x[0], q.b.x[1]), m.alea.entre(q.b.y[0], q.b.y[1])];
        if dedans(p, &dedans_du_toit) {
            let cap = m.alea.entre(0.0, 3.0);
            m.en([p[0], p[1], q.t.z(p) + 0.02], cap, |m| {
                m.boite([-0.22, 0.22], [-0.1, 0.1], [0.0, 0.18], fini(Mat::Parpaing, 0x98948a), "z");
            });
        }
    }
}

/// Bois de chauffage, pneus et bidon contre un mur aveugle.
fn bricoles(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let libres: Vec<Cote> =
        b.cotes().into_iter().filter(|c| c.libre() && c.l > 2.6 && b.porte_sur(c).is_none()).collect();
    if libres.is_empty() || !m.alea.chance(0.7) {
        return;
    }
    let c = m.alea.parmi(&libres);
    let n = [(c.b[1] - c.a[1]) / c.l, -(c.b[0] - c.a[0]) / c.l];
    let z = b.sol([(c.a[0] + c.b[0]) / 2.0 + n[0] * 0.4, (c.a[1] + c.b[1]) / 2.0 + n[1] * 0.4]);
    m.sur(c.a, c.b, |m, l| {
        m.en([0.0, 0.0, z], 0.0, |m| {
            let k = (((l - 1.6) / 0.17) as usize).min(9);
            for i in 0..k {
                for j in 0..5 {
                    let (x, z) = (0.4 + 0.17 * i as f32 + 0.085 * (j % 2) as f32, 0.08 + 0.15 * j as f32);
                    let t = m.alea.entre(0.6, 1.05);
                    m.fut([x, -0.55, z], [x, -0.04, z], [0.078; 2], bois(0xa8875c).fonce(t), 6, true);
                }
            }
            for i in 0..3 {
                let z = 0.2 * i as f32;
                let p = [[0.16, z], [0.3, z + 0.02], [0.31, z + 0.1], [0.3, z + 0.18], [0.16, z + 0.2]];
                m.tour(&p, [l - 0.5, -0.45], uni(0x1c1d1e), 12);
            }
        });
    });
}

/// Hangar de poteaux : fermes de bois, un long pan ouvert, paille et remorque.
pub fn legere(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let bo = if q.p.mur.mat == Mat::Planches { q.p.mur } else { bois(0x7d6b54) };
    let ouvert = b.facade().map_or(0, |f| f.i);
    let sol = fini(Mat::Gravier, 0x7d7058);
    let z0 = b.fond + 1.5;
    for c in b.cotes() {
        let haut = q.t.profil(c.a, c.b);
        let l = c.l;
        m.sur(c.a, c.b, |m, _| {
            let n = (l / 3.6).round().max(1.0) as usize;
            for k in 0..=n {
                let x = (l * k as f32 / n as f32).clamp(0.12, (l - 0.12).max(0.12));
                let t = hauteur(&haut, x) - 0.08;
                m.boite([x - 0.11, x + 0.11], [0.02, 0.24], [z0, t], bo, "zZ");
                m.boite([x - 0.2, x + 0.2], [-0.07, 0.33], [b.fond, z0 + 0.14], fini(Mat::Beton, 0x98948a), "z");
                for s in [-1.0, 1.0] {
                    let u = x + s * 0.8;
                    if c.i == ouvert && u > 0.0 && u < l {
                        m.poutre([x, 0.13, t - 0.85], [u, 0.13, hauteur(&haut, u) - 0.12], [0.1, 0.12], bo, HAUT);
                    }
                }
            }
            for w in haut.windows(2) {
                let (a, b) = (w[0], w[1]);
                m.poutre([a[0], 0.13, a[1] - 0.14], [b[0], 0.13, b[1] - 0.14], [0.14, 0.18], bo, HAUT);
            }
            // Planches jointives, un quart de la façade seulement.
            let fin = if c.i == ouvert { l * 0.25 } else { l };
            let pas = (l / 70.0).max(0.2);
            let mut x = 0.02;
            while x < fin - pas * 0.5 {
                let w = pas * m.alea.entre(0.86, 1.1);
                let v = (x + w).min(l);
                if !m.alea.chance(0.04) {
                    let (k, j) = (m.alea.entre(0.75, 1.15), m.alea.entre(0.0, 0.12));
                    let bas = z0 + 0.12 + j;
                    let (hu, hv) = (hauteur(&haut, x) - 0.05, hauteur(&haut, v) - 0.05);
                    let p = [[x, 0.0, bas], [v, 0.0, bas], [v, 0.0, hv], [x, 0.0, hu]];
                    let uv = [[k, 0.0], [k + 0.1, 0.0], [k + 0.1, hv / 2.0], [k, hu / 2.0]];
                    m.poly_uv(&p, &uv, bo.fonce(k));
                    m.poly_r(&p.map(|p| [p[0], 0.02, p[2]]), bo.fonce(k * 0.8), true);
                }
                x += w + 0.025;
            }
        });
    }
    m.plat(&b.p, z0 + 0.03, sol);
    if q.t.est_plate() {
        terrasse(m, b, b.h, 0.08, bo, fini(Mat::ToleRouille, 0x80583a));
    } else {
        let tole = if q.p.toit.mat == Mat::Gravier { fini(Mat::ToleRouille, 0x80583a) } else { q.p.toit };
        let couv = Couverture::new(tole).ep(0.04).rive(uni(0x6a4a3a)).sous(tole.fonce(0.5));
        toit(m, q, &couv.faitage(faitage(tole).rayon(0.14)));
    }
    let interieur = decaler(&b.p, -1.0, true);
    if b.surface() > 60.0 {
        let y = b.y[1] - 1.6;
        for k in 0..3 {
            for j in 0..3 - k {
                let p = [b.x[0] + 2.2 + 1.3 * j as f32 + 0.65 * k as f32, y];
                if dedans(p, &interieur) {
                    botte(m, [p[0], p[1], z0 + 1.08 * k as f32], 0.62, FRAC_PI_2);
                }
            }
        }
        let p = [b.x[0] + b.largeur() * 0.68, b.y[0] + b.profondeur() * 0.42];
        if [[-3.4, 0.0], [2.1, 1.0], [2.1, -1.0]].iter().all(|d| dedans([p[0] + d[0], p[1] + d[1]], &interieur)) {
            remorque(m, [p[0], p[1], z0]);
        }
    }
    herbes(m, b, 1.0, 0.65, [1.0; 3]);
}

/// Remorque plateau.
fn remorque(m: &mut Trousse, o: P3) {
    let (plateau, rouge, noir) = (bois(0x8a7a5a), uni(0xa8683a), uni(0x1c1d1e));
    m.en(o, 0.12, |m| {
        m.boite([-2.1, 2.1], [-1.0, 1.0], [0.75, 0.9], plateau, "");
        m.boite([-2.1, 2.1], [-0.06, 0.06], [0.6, 0.75], rouge, "");
        m.boite([2.0, 2.1], [-1.0, 1.0], [0.9, 1.5], plateau, "");
        m.poutre([-2.1, 0.0, 0.7], [-3.4, 0.0, 0.45], [0.1, 0.1], rouge, HAUT);
        for x in [-0.55, 0.55] {
            for y in [-0.95, 0.95] {
                m.fut([x, y - 0.12, 0.42], [x, y + 0.12, 0.42], [0.42; 2], noir, 14, true);
                m.fut([x, y - 0.13, 0.42], [x, y + 0.13, 0.42], [0.2; 2], rouge, 10, true);
            }
        }
    });
}

/// Serre de verre et d'acier : muret, montants, carreaux manquants, plants restés.
pub fn serre(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (al, muret) = (uni(0xc4c8c6), fini(Mat::Beton, 0xa8a398));
    let verre = |m: &mut Trousse, p: &[P3], trou: f32| {
        let r = m.alea.tirer();
        if r > trou {
            let c = fini(Mat::Verre, if r > 0.22 { VERRE } else { 0xbcc6be });
            m.deux_faces(p, c, c.fonce(0.8));
        }
    };
    let zb = 0.55;
    // Un grand vitrage a des panneaux plus larges : le nombre de pièces reste borné.
    let pas = (b.surface() / 700.0).sqrt().clamp(1.05, 3.0);
    m.sale = Some(0.1);
    for c in b.cotes() {
        let haut = q.t.profil(c.a, c.b);
        let porte = b.porte_sur(&c);
        m.sur(c.a, c.b, |m, l| {
            let n = (l / pas).round().max(1.0) as usize;
            for k in 0..n {
                let (x, v) = (l * k as f32 / n as f32, l * (k + 1) as f32 / n as f32);
                let seuil = porte.is_some_and(|s| x < s && s <= v);
                if !seuil {
                    m.boite([x, v], [-0.06, 0.12], [b.fond, zb], muret, "zxX");
                }
                let bas = if seuil { 2.3 } else { zb };
                verre(
                    m,
                    &[[x, 0.0, bas], [v, 0.0, bas], [v, 0.0, hauteur(&haut, v)], [x, 0.0, hauteur(&haut, x)]],
                    0.07,
                );
                m.boite([x - 0.03, x + 0.03], [-0.03, 0.03], [b.fond, hauteur(&haut, x)], al, "zZ");
            }
            for w in haut.windows(2) {
                m.poutre([w[0][0], 0.0, w[0][1]], [w[1][0], 0.0, w[1][1]], [0.1, 0.08], al, HAUT);
            }
        });
    }
    for a in &q.t.ailes {
        for (g, k) in [(0usize, 0usize), (2, 1)] {
            let (Some(p), Some(plan)) = (a.murs.get(g), a.plans.get(k)) else { continue };
            let r = a.murs[(g + 1) % a.murs.len()];
            let w = dist(a.murs[1], a.murs[2]) / 2.0;
            let pente = plan.g[0].hypot(plan.g[1]);
            m.sur(*p, r, |m, l| {
                let n = (l / pas).round().max(1.0) as usize;
                for k in 0..n {
                    let (x, v) = (l * k as f32 / n as f32, l * (k + 1) as f32 / n as f32);
                    for j in 0..2 {
                        let (y0, y1) = (w * j as f32 / 2.0, w * (j + 1) as f32 / 2.0);
                        let z = |y: f32| a.z0 + pente * y + 0.03;
                        // Quelques châssis d'aération relevés.
                        let leve = if j == 1 && g == 0 && k % 6 < 2 { 0.45 } else { 0.0 };
                        let p = [[x, y0, z(y0) + leve], [v, y0, z(y0) + leve], [v, y1, z(y1)], [x, y1, z(y1)]];
                        verre(m, &p, 0.08);
                    }
                    m.poutre([x, 0.0, a.z0], [x, w, a.z0 + pente * w], [0.05, 0.07], al, HAUT);
                }
                m.poutre([0.0, 0.0, a.z0], [l, 0.0, a.z0], [0.1, 0.08], al, HAUT);
                m.poutre([0.0, w, a.zr], [l, w, a.zr], [0.1, 0.08], al, HAUT);
            });
        }
    }
    m.sale = None;
    // Rangs de culture.
    let z = b.fond + 1.52;
    m.plat(&b.p, z, fini(Mat::Gravier, 0x6a5a3c));
    let interieur = decaler(&b.p, -0.8, true);
    let mut y = b.y[0] + 1.0;
    let mut poses = 0;
    while y < b.y[1] - 0.8 && poses < 160 {
        let mut x = b.x[0] + 1.2;
        while x < b.x[1] - 1.0 && poses < 160 {
            if dedans([x, y], &interieur) && m.alea.chance(0.7) {
                let c = if m.alea.chance(0.7) { [1.1, 1.2, 0.55] } else { [1.2, 0.8, 0.4] };
                let h = m.alea.entre(0.7, 1.7);
                massif(m, [x, y, z], [0.36, h], (Mat::Lierre, 4), c);
                poses += 1;
            }
            x += 0.95;
        }
        y += 1.5;
    }
    herbes(m, b, 1.5, 0.8, [1.0; 3]);
}

/// Silo à grain : cylindres de tôle, échelle à crinoline, élévateur ; plusieurs sur une emprise longue.
pub fn silo(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (l, w) = (b.largeur(), b.profondeur());
    let r = l.min(w) / 2.0;
    let n = ((l.max(w) / (2.0 * r)).round() as usize).clamp(1, 8);
    for k in 0..n {
        let t = (k as f32 + 0.5) / n as f32 - 0.5;
        let c = if l >= w { [t * l, 0.0] } else { [0.0, t * w] };
        cellule(m, q, c, r * 0.99, k == 0);
    }
    herbes(m, b, 0.8, 0.6, [1.0; 3]);
}

/// Une cellule de silo, de rayon `r`, avec ou sans échelle.
fn cellule(m: &mut Trousse, q: &Projet<'_>, c: P2, r: f32, echelle: bool) {
    let (b, h) = (q.b, q.b.h);
    let n = if r > 3.0 { 40 } else { 24 };
    let (tole, zinc) = (fini(Mat::Tole, 0xb4b8b8), fini(Mat::Zinc, 0x9a9e9e));
    m.cyl(c, [r + 0.35; 2], [b.fond, 0.35], fini(Mat::Beton, 0xa8a398), n, true);
    let v = ((h / 1.4).round() as usize).clamp(3, 16);
    let dv = (h - 0.35) / v as f32;
    m.egout = h;
    for j in 0..v {
        let (z0, z1) = (0.35 + dv * j as f32, 0.35 + dv * (j + 1) as f32);
        let p = |i: usize, z: f32| {
            let (s, x) = (i as f32 * TAU / n as f32).sin_cos();
            [c[0] + r * x, c[1] + r * s, z]
        };
        for i in 0..n {
            // Ondes horizontales, une teinte par tôle.
            let g = 1.0 - 0.02 * (((i / 4) * 7 + j * 5) % 4) as f32;
            let (u0, u1) = (i as f32 * 1.1 * r / 8.0, (i + 1) as f32 * 1.1 * r / 8.0);
            let uv = [[z0 / 1.12, u0], [z0 / 1.12, u1], [z1 / 1.12, u1], [z1 / 1.12, u0]];
            m.poly_uv(&[p(i, z0), p(i + 1, z0), p(i + 1, z1), p(i, z1)], &uv, tole.fonce(g));
        }
        m.cyl(c, [r + 0.02; 2], [z1 - 0.03, z1 + 0.03], uni(0x8f9494), n, false);
    }
    m.egout = super::trousse::SANS_EGOUT;
    for i in (0..n).step_by(2) {
        let a = (i as f32 + 0.5) * TAU / n as f32;
        m.en([c[0] + (r + 0.05) * a.cos(), c[1] + (r + 0.05) * a.sin(), 0.0], a, |m| {
            m.boite([-0.03, 0.09], [-0.06, 0.06], [0.35, h], zinc, "xzZ");
        });
    }
    let ht = r * 0.5;
    m.tour(&[[r + 0.3, h - 0.12], [r + 0.3, h - 0.04], [r * 0.14, h + ht * 0.89]], c, fini(Mat::Bac, 0xa8acac), n);
    m.cyl(c, [r * 0.145; 2], [h + ht * 0.84, h + ht * 0.89 + 0.5], zinc, 16, true);
    if !echelle {
        return;
    }
    let jaune = uni(0xc8a63a);
    let a = -FRAC_PI_2 - 0.45;
    m.en([c[0] + r * a.cos(), c[1] + r * a.sin(), 0.0], a + FRAC_PI_2, |m| {
        for s in [-0.24, 0.24] {
            m.tube([s, -0.28, 0.4], [s, -0.28, h + 0.9], [0.025; 2], jaune, 5);
        }
        for k in 0..((h / 0.3) as usize).min(90) {
            let z = 0.6 + 0.3 * k as f32;
            m.tube([-0.24, -0.28, z], [0.24, -0.28, z], [0.014; 2], jaune, 4);
        }
        let arceau = |k: usize, z: f32| {
            let (s, x) = (PI * k as f32 / 7.0).sin_cos();
            [0.36 * x, -0.36 - 0.42 * s, z]
        };
        let mut z = 2.6;
        while z < h + 0.6 {
            for k in 0..7 {
                m.poutre(arceau(k, z), arceau(k + 1, z), [0.012, 0.05], jaune, HAUT);
            }
            z += 1.1;
        }
        for k in [1, 3, 4, 6] {
            m.poutre(arceau(k, 2.6), arceau(k, h + 0.5), [0.04, 0.012], jaune, [0.0, 1.0, 0.0]);
        }
    });
    elevateur(m, q, c, r, h + ht);
}

/// Élévateur à godets dans son pylône, et sa goulotte vers le sommet `z` du silo.
fn elevateur(m: &mut Trousse, q: &Projet<'_>, c: P2, r: f32, z: f32) {
    let (bleu, gris) = (uni(0x7f9aa0), uni(0x8f9494));
    let (x, y, zt) = (c[0], c[1] + r + 1.7, z + 2.6);
    let pied = q.b.sol([x, y]) - 0.2;
    for s in [-0.32, 0.32] {
        m.boite([x + s - 0.17, x + s + 0.17], [y - 0.22, y + 0.22], [pied, zt], bleu, "z");
    }
    m.boite([x - 0.7, x + 0.7], [y - 0.4, y + 0.4], [zt, zt + 1.1], bleu.fonce(0.85), "");
    m.boite([x - 0.7, x + 0.7], [y - 0.4, y + 0.4], [pied, pied + 1.3], bleu.fonce(0.85), "z");
    let coins = [[x - 0.95, y - 0.95], [x + 0.95, y - 0.95], [x + 0.95, y + 0.95], [x - 0.95, y + 0.95]];
    for p in coins {
        m.boite([p[0] - 0.06, p[0] + 0.06], [p[1] - 0.06, p[1] + 0.06], [pied, zt - 0.4], gris, "zZ");
    }
    let n = ((zt - pied - 1.0) / 2.6) as usize;
    for k in 0..n {
        let z = pied + 2.6 * k as f32;
        for i in 0..4 {
            let (p, q) = (coins[i], coins[(i + 1) % 4]);
            let (p, q) = if (k + i) % 2 == 0 { (q, p) } else { (p, q) };
            m.poutre([p[0], p[1], z + 2.6], [q[0], q[1], z + 2.6], [0.06, 0.06], gris, HAUT);
            m.poutre([p[0], p[1], z], [q[0], q[1], z + 2.6], [0.05, 0.05], gris, HAUT);
        }
    }
    m.tube([x, y - 0.3, zt + 0.1], [c[0], c[1], z + 0.4], [0.2; 2], fini(Mat::Zinc, 0xa0a4a4), 10);
}

/// Tribune de stade : gradins de béton face à la porte, sièges, auvent en porte-à-faux.
pub fn tribune(m: &mut Trousse, q: &Projet<'_>) {
    let (b, h) = (q.b, q.b.h);
    // Gradins vers le long côté libre le plus grand ; repère tourné si l'emprise est en profondeur.
    let tourne = b.profondeur() > b.largeur();
    let (l, d) = if tourne { (b.profondeur(), b.largeur()) } else { (b.largeur(), b.profondeur()) };
    m.en([0.0; 3], if tourne { FRAC_PI_2 } else { 0.0 }, |m| gradins(m, b.fond, [l, d, h]));
    herbes(m, b, 0.6, 0.5, [1.0; 3]);
}

fn gradins(m: &mut Trousse, fond: f32, [l, d, h]: P3) {
    let (be, ac, blanc) = (fini(Mat::Beton, 0xaca79c), fini(Mat::Bac, 0x5f7f8c), uni(0xd4d2ca));
    let (x0, x1, y0, y1) = (-l / 2.0, l / 2.0, -d / 2.0, d / 2.0);
    let zg = 1.0f32.min(h * 0.2);
    let n = (((d - 1.6) / 0.85) as usize).clamp(2, 30);
    let g = (d - 1.6) / n as f32;
    let dm = ((h - 2.6 - zg) / n as f32).clamp(0.18, 0.5);
    let allees: Vec<f32> = travees(l, 7.0, 2.5, 1.1).iter().map(|x| x + x0).collect();
    let ya = y0 + 0.6;
    m.boite([x0, x1], [y0, ya], [fond, zg], be, "z");
    // Au-delà de ce nombre, un siège sur deux en plus large.
    let pas = (0.52 * (l * n as f32 / 700.0).max(1.0)).min(2.0);
    for k in 0..n {
        let (a, z) = (ya + g * k as f32, zg + dm * (k + 1) as f32);
        m.boite([x0, x1], [a, a + g], [fond, z], be, "zY");
        let mut x = x0 + 0.7;
        while x < x1 - 0.6 {
            if allees.iter().all(|q| (x - q).abs() > 0.8) && !m.alea.chance(0.07) {
                let c = uni(if (((x - x0) / 7.0) as usize).is_multiple_of(2) { 0x5f7f8c } else { 0xb8553f });
                let w = pas * 0.38;
                m.boite([x - w, x + w], [a + 0.28, a + 0.66], [z + 0.02, z + 0.1], c, "z");
                m.boite([x - w, x + w], [a + 0.62, a + 0.68], [z + 0.1, z + 0.38], c, "z");
            }
            x += pas;
        }
        for q in allees.iter().filter(|_| k > 0) {
            m.boite([q - 0.55, q + 0.55], [a - 0.3, a], [z - dm, z - dm / 2.0], be.fonce(1.12), "zY");
        }
    }
    let (zt, yh) = (zg + dm * n as f32, ya + g * n as f32);
    m.boite([x0, x1], [yh, y1], [fond, zt], be, "z");
    for z in [0.5, 1.0] {
        m.tube([x0, y0 + 0.1, zg + z], [x1, y0 + 0.1, zg + z], [0.025; 2], blanc, 5);
    }
    // Fond et pignons bardés.
    m.sur([x1, y1], [x0, y1], |m, l| {
        let o: Vec<Ouv> = travees(l, 6.0, 2.0, 0.95)
            .into_iter()
            .map(|x| Ouv::axe(x, 0.48, 0.0, 2.1f32.min(zt - 0.2)).prof(0.12).avec(Porte::new(0x4a6a5a).pose()))
            .collect();
        pan(m, &Pan::droit(l, fond, zt, be), &o);
        pan(m, &Pan::droit(l, zt, h - 0.1, ac), &[]);
    });
    m.sur([x0, y1 - 0.06], [x1, y1 - 0.06], |m, l| pan(m, &Pan::droit(l, zt, h - 0.1, ac.fonce(0.8)), &[]));
    let (av, zf) = (y0 - 0.5, h + 0.5);
    let pignon = yh - (d * 0.25);
    for (x, r) in [(x0, true), (x1, false)] {
        let p = [[x, pignon, zt - dm * 2.0], [x, y1, zt - dm * 2.0], [x, y1, h - 0.1], [x, pignon, h + 0.1]];
        m.poly_r(&p, ac, r);
        m.poly_r(&p.map(|p| [p[0] * 0.999, p[1], p[2]]), ac.fonce(0.8), !r);
    }
    // Auvent : portiques, pannes, bac.
    let k = (l / 5.0).round().max(2.0) as usize;
    for i in 0..=k {
        let x = x0 + 0.15 + (l - 0.3) * i as f32 / k as f32;
        m.boite([x - 0.1, x + 0.1], [y1 - 0.34, y1 - 0.06], [0.0, h - 0.12], blanc, "zZ");
        m.poutre([x, y1 - 0.06, h - 0.22], [x, av, zf - 0.16], [0.12, 0.24], blanc, HAUT);
    }
    for i in 0..6 {
        let t = i as f32 / 5.0;
        let (y, z) = (y1 - 0.1 + (av - y1 + 0.2) * t, h - 0.06 + (zf - h) * t);
        m.poutre([x0 - 0.3, y, z], [x1 + 0.3, y, z], [0.07, 0.12], blanc, HAUT);
    }
    let toit =
        [[x0 - 0.4, av, zf + 0.06], [x1 + 0.4, av, zf + 0.06], [x1 + 0.4, y1 + 0.35, h], [x0 - 0.4, y1 + 0.35, h]];
    dalle(m, &toit, 0.05, fini(Mat::Bac, 0x9a9e9c), fini(Mat::Bac, 0xb4b6b2), uni(0x5f7f8c));
    // Escaliers du terrain aux allées.
    for x in allees {
        m.en([x, y0, 0.0], 0.0, |m| {
            let k = ((zg - fond - 1.4) / 0.17).ceil().clamp(1.0, 12.0);
            marches(m, [-0.55, 0.55], 0.0, (k as usize, 0.17, 0.29), zg, be);
        });
    }
}
