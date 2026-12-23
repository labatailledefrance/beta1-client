//! Habitat (B-02) : douze modèles régionaux, chacun dessiné d'après un bâtiment réel de la BD TOPO et
//! étendu à toute emprise. Les positions se comptent en travées et en niveaux, jamais en mètres.

use super::corps::{Cote, Face};
use super::couverture::{
    Batiere, Couverture, Faitage, Genre, Lucarne, Souche, couvrir, dalle, egouts, genoise, terrasse, velux,
};
use super::famille::{Murs, Projet, bois, cours, croisee, etages, facades, facades_de, percer, perron, taille, uni};
use super::matiere::{Fini, Mat, fini, textes};
use super::ouvertures::{
    Claveaux, Etat, FEN, Fen, Garde, HARPE, Harpe, Ouv, PORTE, Pan, Porte, appui, chainage, claveaux, devanture,
    encadrement, fond, harpe, linteau, lit, noir, pan, roulant, volets,
};
use super::trousse::{P2, Trousse, dist};
use super::vegetation::{herbes, lierre_au_hasard, massif, massif_au_pied};

/// Dessine l'habitat de rang `k` (`HABITATS`).
pub fn dessiner(m: &mut Trousse, q: &Projet<'_>, k: u8) {
    match k {
        super::famille::RANGEE => rangee(m, q),
        super::famille::RAPPORT => rapport(m, q),
        super::famille::MEULIERE => meuliere(m, q),
        super::famille::PAVILLON => pavillon(m, q),
        super::famille::MAS => mas(m, q),
        super::famille::COLOMBAGES => colombages(m, q),
        super::famille::TOULOUSAINE => toulousaine(m, q),
        super::famille::CHALET => chalet(m, q),
        super::famille::CREOLE => creole(m, q),
        super::famille::ATLANTIQUE => atlantique(m, q),
        k if k > super::famille::ATLANTIQUE => barre(m, q),
        _ => pierre(m, q),
    }
}

/// Percements réguliers d'une famille.
#[derive(Clone, Copy)]
pub(super) struct Baies {
    /// Seuil du rez-de-chaussée.
    pub zs: f32,
    /// Largeur visée d'une travée, marge aux coins.
    pub pas: P2,
    /// Fenêtre : demi-largeur, allège, hauteur.
    pub f: [f32; 3],
    /// Hauteur de l'arc des fenêtres.
    pub arc: f32,
    /// Profondeur des embrasures.
    pub prof: f32,
    /// Menuiserie.
    pub fen: Fen,
    /// Porte.
    pub porte: Porte,
    /// Porte : demi-largeur, hauteur, arc.
    pub p: [f32; 3],
    /// Part des travées aveugles hors de la façade.
    pub vides: f32,
}

/// Percements ordinaires.
pub(super) const BAIES: Baies = Baies {
    zs: 0.0,
    pas: [2.9, 1.1],
    f: [0.5, 0.92, 1.35],
    arc: 0.0,
    prof: 0.25,
    fen: FEN,
    porte: PORTE,
    p: [0.5, 2.12, 0.0],
    vides: 0.35,
};

/// Baies régulières d'un côté : genre `p` pour la porte, `b` pour une boutique, `f` pour une fenêtre ;
/// rang : le niveau.
pub(super) fn reguliere(m: &mut Trousse, q: &Projet<'_>, c: &Cote, r: &Baies) -> Vec<Ouv> {
    let [w, z, h] = r.f;
    let (n, e) = etages(q.b, r.zs);
    let (x, porte) = percer(q.b, c, r.pas[0], r.pas[1], 2.0 * w);
    let mut out = Vec::new();
    let arc = |o: Ouv, a: f32| if a > 0.0 { o.arc(a, if a > 0.3 { 10 } else { 6 }) } else { o };
    if let Some(k) = porte {
        let [wp, hp, ap] = r.p;
        let o = Ouv::axe(x[k], wp, r.zs, r.zs + hp.min(e - 0.2));
        out.push(arc(o, ap).prof(r.prof + 0.04).avec(r.porte.pose()).genre('p'));
        if q.boutique && e > 2.6 {
            out.extend(boutiques(m, c, x[k], wp, r.zs + (e - 0.35).min(3.3)));
        }
    }
    for k in 0..n {
        for (j, &x) in x.iter().enumerate() {
            if k == 0 && porte == Some(j) || porte.is_none() && c.face != Face::Avant && m.alea.chance(r.vides) {
                continue;
            }
            let bas = r.zs + e * k as f32;
            let z1 = (bas + z + h).min(bas + e - 0.26);
            let z0 = (bas + z).min(z1 - h * 0.7);
            let o = arc(Ouv::axe(x, w, z0, z1), r.arc).prof(r.prof).genre('f').rang(k);
            out.push(croisee(m, q.b.style, o, r.fen, k == 0));
        }
    }
    out
}

/// Boutiques de part et d'autre d'une porte.
fn boutiques(m: &mut Trousse, c: &Cote, x: f32, w: f32, haut: f32) -> Vec<Ouv> {
    let mut out = Vec::new();
    for [a, b] in [[0.45, x - w - 0.4], [x + w + 0.4, c.l - 0.45]] {
        if b - a < 2.0 {
            continue;
        }
        let b = b.min(a + 8.0);
        let (nom, teinte, store) = m.alea.parmi(&textes::BOUTIQUES);
        let store = m.alea.chance(0.6).then_some(store);
        let pose = Box::new(move |m: &mut Trousse, o: &Ouv| devanture(m, o, (nom, teinte, store)));
        out.push(Ouv::new(a, b, 0.02, haut).prof(0.35).avec(pose).genre('b'));
    }
    out
}

/// Porte du côté, si elle est là : la marche ou le perron qui y mène.
fn seuil(m: &mut Trousse, q: &Projet<'_>, c: &Cote, ouvs: &[Ouv], zs: f32, fi: Fini) {
    if let Some(o) = ouvs.iter().find(|o| o.genre == 'p') {
        perron(m, q.b, c, o, zs, fi);
    }
}

/// Toit à pans, ou terrasse.
pub(super) fn toit(m: &mut Trousse, q: &Projet<'_>, c: &Couverture) {
    if q.t.est_plate() {
        terrasse(m, q.b, q.t.z0, 0.45, q.p.mur.fonce(0.92), fini(Mat::Gravier, 0x8d8a83));
    } else {
        couvrir(m, q.b, q.t, c, q.p.mur);
    }
}

/// Faîtage assorti à la couverture : tuiles, ou bande de zinc.
pub(super) fn faitage(toit: Fini) -> Faitage {
    match toit.mat {
        Mat::Canal | Mat::Plate | Mat::Mecanique => Faitage { fi: toit.en(Mat::Uni).fonce(0.95), r: 0.12, pas: 0.38 },
        _ => Faitage::lisse(toit.en(Mat::Uni).fonce(1.1)),
    }
}

/// Souches aux bouts du faîtage principal, `h` au-dessus de lui.
fn souches(m: &mut Trousse, q: &Projet<'_>, s: &Souche, bouts: &[usize], h: f32) {
    if let Some(a) = q.t.ailes.first().filter(|a| a.zr - a.z0 > 0.6) {
        for &k in bouts {
            s.sur_faitage(m, a, (k, 0.4, 0.05), h);
        }
    }
}

/// Lucarnes au droit des travées de la façade : tous les `pas` mètres, devant en retrait de `y`.
fn lucarnes(m: &mut Trousse, q: &Projet<'_>, (pas, y): (f32, f32), l: &Lucarne, fen: Fen) {
    let Some(e) = egouts(q.t).into_iter().next() else { return };
    // Dans le comble : la lucarne tient sous le faîtage.
    if e.pente < 0.4 || e.pente * e.w < l.h + l.dz * 0.4 {
        return;
    }
    // Son dessus peut sortir du brisis, pas son devant.
    let fond = y + (l.prof * 0.5).min(0.8);
    for x in super::ouvertures::travees(e.l, pas, 1.0, l.l) {
        if !e.libre(q.t, [x - l.l / 2.0, y]) || !e.libre(q.t, [x + l.l / 2.0, fond]) {
            continue;
        }
        m.sur(e.a, e.b, |m, _| {
            let w = l.l * 0.5 - 0.2;
            let o = Ouv::axe(l.l / 2.0, w, 0.2, l.h - 0.08).prof(0.1);
            let o = croisee(m, q.b.style, o, fen, false);
            l.pose(m, [x, y, e.z + e.pente * y - 0.12], &[o]);
        });
    }
}

/// Fenêtres de toit sur l'arrière.
fn fenetres_de_toit(m: &mut Trousse, q: &Projet<'_>, chance: f32) {
    let Some(e) = egouts(q.t).into_iter().nth(1).filter(|e| e.w > 2.6 && e.pente > 0.3) else { return };
    for x in super::ouvertures::travees(e.l, 4.4, 1.6, 0.8) {
        if m.alea.chance(chance) && e.libre(q.t, [x, 1.5]) && e.libre(q.t, [x, 2.4]) {
            m.sur(e.a, e.b, |m, _| velux(m, &e, [x, 1.5]));
        }
    }
}

/// Maison de pierre : linteaux et piédroits taillés, chaînes d'angle, souches aux pignons.
fn pierre(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let pi = q.p.mur.en(Mat::Taille).vers(0xd0cabc, 0.45);
    let maconne = matches!(q.p.mur.mat, Mat::Granite | Mat::Moellon);
    let porte = if maconne { Porte::planches(q.p.porte) } else { Porte { imposte: 0.35, ..Porte::new(q.p.porte) } };
    let r = Baies { fen: Fen { h: &[0.36, 0.68], ..FEN }, porte, pas: [2.8, 1.05], ..BAIES };
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).tableau(pi),
        |m, c| reguliere(m, q, c, &r),
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre != 'b') {
                linteau(m, o, pi, [if o.rang == 0 { 0.26 } else { 0.2 }, 0.2, 0.02]);
                for (x, s) in [(o.s0, -1.0), (o.s1, 1.0)] {
                    harpe(m, x, [o.z0, o.z1], pi, s, &Harpe { a: 0.34, b: 0.19, ..HARPE });
                }
                if o.genre == 'f' {
                    appui(m, o, pi, [0.08, 0.12, 0.1]);
                    if o.rang == 0 || b.niveaux > 1 && c.long() {
                        volets(m, o, q.p.volet, o.etat == Etat::Close, true);
                    }
                }
            }
            seuil(m, q, c, ouvs, r.zs, pi);
        },
    );
    if maconne {
        chainage(m, &b.p, [-0.3, b.h - 0.05], pi, &HARPE, |_| false);
    }
    toit(m, q, &Couverture::new(q.p.toit).faitage(faitage(q.p.toit)).rive(bois(0x8a857a)).gouttiere(0x7d8488));
    let s = Souche { d: [0.66, 1.05], fi: q.p.mur, couronne: pi, pots: 2 };
    souches(m, q, &s, if b.largeur() > 7.0 { &[0, 1] } else { &[0] }, 0.95);
    fenetres_de_toit(m, q, 0.4);
    if let Some(f) = b.facade().filter(|f| f.l > 7.0 && m.alea.chance(0.55)) {
        // Massifs d'hortensias, loin de la porte.
        for t in [0.12, 0.2, 0.88] {
            if b.porte_sur(&f).is_none_or(|s| (s - t * f.l).abs() > 1.6) {
                let k = m.alea.entre(0.45, 0.7);
                massif_au_pied(m, b, &f, [t * f.l, k], Mat::Fleurs, [0.62, 0.85, 1.9]);
            }
        }
    }
    lierre_au_hasard(m, b, 0.35);
    herbes(m, b, 1.2, 0.5, [1.0; 3]);
}

/// Maison de rangée du Nord : brique, arcs et lits vernissés, corniche à modillons.
fn rangee(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (c, bl, pi) = (q.p.mur, uni(0xd8d2c0), taille(0x8f9498));
    let porte = Porte { imposte: 0.5, ..Porte::new(q.p.porte) };
    let r = Baies {
        zs: 0.36,
        pas: [2.0, 0.42],
        f: [0.52, 0.72, 1.95],
        arc: 0.12,
        prof: 0.2,
        fen: Fen { h: &[0.68], c: 0xe6e1d4, ..FEN },
        porte,
        p: [0.47, 2.75, 0.12],
        vides: 0.4,
    };
    let (n, e) = etages(b, r.zs);
    facades(
        m,
        q,
        &Murs::new(b, c),
        |m, k| reguliere(m, q, k, &r),
        |m, k, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre != 'b') {
                claveaux(m, o, &Claveaux { c: [bl, c.fonce(0.82)], clef: Some(bl), l: 0.27, s: 0.025, n: 11 });
                if o.genre == 'f' {
                    appui(m, o, pi, [0.09, 0.13, 0.1]);
                }
            }
            seuil(m, q, k, ouvs, r.zs, pi);
            if k.face != Face::Avant || k.l < 2.5 {
                return;
            }
            super::ouvertures::socle(m, k.l, ouvs, [b.fond, 0.5], 0.045, pi);
            for i in 0..n {
                let z = r.zs + e * i as f32;
                for (d, h) in [(1.35, 0.075), (2.05, 0.075)] {
                    lit(m, [0.0, k.l], ouvs, [z + d, z + d + h], 0.018, bl);
                }
                if i > 0 {
                    lit(m, [0.0, k.l], &[], [z - 0.06, z + 0.03], 0.03, bl);
                }
            }
            corniche(m, k.l, b.h, c, bl);
        },
    );
    toit(m, q, &Couverture::new(q.p.toit).faitage(faitage(q.p.toit)).rive(bois(0xd8d2c4)).gouttiere(0x6f7478));
    let toit = Couverture::new(q.p.toit).faitage(faitage(q.p.toit)).rive(bois(0xd8d2c4));
    let l = Lucarne {
        l: 1.25,
        h: 1.35,
        prof: 2.0,
        dz: 0.5,
        deb: 0.14,
        genre: Genre::Fronton,
        mur: fini(Mat::PlanchesPeintes, 0xd8d2c4),
        joue: fini(Mat::Ardoise, 0x5c626e),
        toit,
    };
    if m.alea.chance(0.6) {
        lucarnes(m, q, (4.0, 1.1), &l, Fen { h: &[0.6], c: 0xe6e1d4, ..FEN });
    }
    souches(m, q, &Souche { d: [0.5, 1.2], fi: c, couronne: pi, pots: 3 }, &[0], 0.85);
    herbes(m, b, 0.8, 0.35, [1.0; 3]);
}

/// Corniche à modillons, sous l'égout, dans le repère du mur.
fn corniche(m: &mut Trousse, l: f32, h: f32, brique: Fini, bandeau: Fini) {
    let n = ((l / 0.34) as usize).max(2);
    for k in 0..n {
        let x = l * (k as f32 + 0.5) / n as f32;
        m.boite([x - 0.07, x + 0.07], [-0.2, 0.0], [h - 0.5, h - 0.28], brique, "Y");
    }
    m.boite([0.0, l], [-0.24, 0.0], [h - 0.28, h - 0.16], bandeau, "Y");
    m.boite([0.0, l], [-0.12, 0.0], [h - 0.62, h - 0.5], brique.fonce(0.85), "Y");
}

/// Immeuble de rapport : pierre sur rue, brique sur cour, balcons filants, comble de zinc.
fn rapport(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (c, mol) = (q.p.mur, q.p.mur.fonce(1.05));
    let cour = if c.mat == Mat::Taille { fini(Mat::Brique, 0xb79a7e) } else { c };
    let (n, e) = etages(b, 0.7);
    let zr = 0.7 + e;
    let fen = Fen { h: &[0.3, 0.74], c: 0xe9e4d8, montant: 0.06, ..FEN };
    let porte = Porte { double: true, imposte: 0.35, ..Porte::new(0x2c4438) };
    let filants = [1usize, n.saturating_sub(1).max(2)];
    for rue in [true, false] {
        // Deux matières : la façade sur rue, puis les murs sur cour.
        let murs = Murs::new(b, if rue { c } else { cour });
        facades_de(
            m,
            q,
            &murs,
            |k| (k.face == Face::Avant && k.l > 3.0) == rue,
            |m, k| {
                let (x, p) = percer(b, k, 2.75, 1.2, 1.2);
                let mut out = Vec::new();
                if let Some(j) = p {
                    let o = Ouv::axe(x[j], 0.95, 0.0, (zr - 0.5).min(3.45)).arc(0.6, 10).prof(0.4);
                    out.push(o.avec(porte.pose()).genre('p'));
                    if zr > 3.2 {
                        out.extend(boutiques(m, k, x[j], 0.95, zr - 0.6));
                    }
                }
                for i in usize::from(rue)..n {
                    let z = if i == 0 { 0.7 } else { 0.7 + e * i as f32 };
                    let noble = rue && filants.contains(&i);
                    for &x in &x {
                        let z1 = z + (e - 0.38).min(2.72);
                        let z0 = z + if noble { 0.12 } else { 0.42 };
                        let (z0, w) = if rue { (z0, 0.6) } else { (z + 0.9, 0.5) };
                        let o = Ouv::axe(x, w, z0, z1).prof(if rue { 0.32 } else { 0.18 }).genre('f').rang(i);
                        out.push(croisee(m, b.style, o, fen, false));
                    }
                }
                out
            },
            |m, k, ouvs| {
                if rue {
                    facade_de_rapport(m, q, (k.l, zr, e), &filants, ouvs, mol);
                    seuil(m, q, k, ouvs, 0.0, mol);
                }
            },
        );
    }
    cours(m, q, &Murs::new(b, cour));
    let zinc = if q.p.toit.mat == Mat::Zinc { q.p.toit } else { fini(Mat::Zinc, 0x7c8890) };
    if q.t.est_plate() {
        terrasse(m, b, q.t.z0, 0.5, mol, fini(Mat::Gravier, 0x8d8a83));
    } else {
        let couv = Couverture { raide: Some(q.p.toit.fonce(0.85)), ..Couverture::new(zinc) };
        couvrir(m, b, q.t, &couv.faitage(Faitage::lisse(zinc.fonce(1.1))).rive(zinc.fonce(1.1)), cour);
    }
    let l = Lucarne {
        l: 1.42,
        h: 1.72,
        prof: 1.1,
        dz: 0.36,
        deb: 0.1,
        genre: Genre::Cintree,
        mur: uni(0xded6c4),
        joue: zinc,
        toit: Couverture::new(zinc.fonce(1.05)),
    };
    lucarnes(m, q, (2.75, 0.28), &l, Fen { h: &[0.66], ..fen });
    // Murs coupe-feu et leurs souches, contre les mitoyens.
    if let Some(a) = q.t.ailes.first().filter(|a| a.zr - a.z0 > 1.5) {
        for (k, v, pots) in [(0, -1.4, 6), (0, 1.8, 4), (1, -1.4, 5)] {
            let s = Souche { d: [0.5, 2.2], fi: fini(Mat::Brique, 0xb08a6c), couronne: mol, pots };
            s.sur_faitage(m, a, (k, 0.27, v), 1.3);
        }
    }
    herbes(m, b, 0.3, 0.3, [1.0; 3]);
}

/// Refends, encadrements, balcons filants sur consoles et corniche d'une façade de rapport.
fn facade_de_rapport(
    m: &mut Trousse,
    q: &Projet<'_>,
    (l, zr, e): (f32, f32, f32),
    filants: &[usize; 2],
    ouvs: &[Ouv],
    mol: Fini,
) {
    let h = q.b.h;
    let n = ((h - zr) / e).round() as i32;
    for k in 0..((zr / 0.5) as usize) {
        let z = 0.05 + k as f32 * 0.5;
        lit(m, [0.0, l], ouvs, [z, (z + 0.44).min(zr - 0.45)], 0.04, q.p.mur);
    }
    for o in ouvs.iter().filter(|o| o.genre != 'b') {
        encadrement(m, o, mol, [0.19, 0.05], (o.rang < n).then_some(mol));
        if o.genre == 'p' {
            continue;
        }
        if o.rang == 1 || o.rang == 2 {
            m.boite([o.s0 - 0.3, o.s1 + 0.3], [-0.2, 0.0], [o.z1 + 0.22, o.z1 + 0.32], mol, "Y");
        }
        if !filants.contains(&(o.rang as usize)) {
            appui(m, o, mol, [0.12, 0.12, 0.2]);
            Garde::fer(0.62).pose(m, [o.s0 + 0.02, o.s1 - 0.02], -0.03, o.z0);
        }
    }
    let consoles = super::ouvertures::travees(l, 2.75, 0.4, 0.2);
    for &k in filants.iter().filter(|k| **k as i32 <= n && l > 2.5) {
        let z = 0.7 + e * k as f32;
        m.boite([0.15, l - 0.15], [-0.92, 0.0], [z - 0.16, z + 0.02], mol, "Y");
        m.boite([0.22, l - 0.22], [-0.82, 0.0], [z - 0.26, z - 0.16], mol, "YZ");
        Garde::fer(1.0).retours(0.86).pose(m, [0.2, l - 0.2], -0.86, z + 0.02);
        for &x in &consoles {
            let p = [[-0.72, z - 0.26], [-0.55, z - 0.42], [-0.18, z - 0.82], [0.0, z - 0.95]];
            for (x, r) in [(x - 0.11, true), (x + 0.11, false)] {
                let mut f: Vec<[f32; 3]> = vec![[x, 0.0, z - 0.26]];
                f.extend(p.iter().rev().map(|p| [x, p[0], p[1]]));
                m.poly_r(&f, mol, !r);
            }
            for w in p.windows(2) {
                let ([ya, za], [yb, zb]) = (w[0], w[1]);
                m.poly(&[[x - 0.11, yb, zb], [x + 0.11, yb, zb], [x + 0.11, ya, za], [x - 0.11, ya, za]], mol);
            }
        }
    }
    let f = [[0.0, 0.0], [l, 0.0]];
    let (a, b) = (zr, h);
    let bas = [[0.0, a - 0.42], [0.07, a - 0.4], [0.07, a - 0.18], [0.2, a - 0.1], [0.2, a - 0.02], [0.0, a + 0.02]];
    m.moulure(&f, &bas, mol, false);
    let haut = [
        [0.0, b - 0.55],
        [0.08, b - 0.52],
        [0.08, b - 0.36],
        [0.2, b - 0.3],
        [0.42, b - 0.12],
        [0.46, b - 0.02],
        [0.46, b + 0.08],
        [0.0, b + 0.12],
    ];
    m.moulure(&f, &haut, mol, false);
    let nb = ((l / 0.42) as usize).min(60);
    for k in 0..nb {
        let x = l * (k as f32 + 0.5) / nb as f32;
        m.boite([x - 0.09, x + 0.09], [-0.34, 0.0], [b - 0.35, b - 0.17], mol, "YZ");
    }
}

/// Pavillon de banlieue : meulière, décor de brique, marquise, avancée à pignon.
fn meuliere(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let zs = if b.h > 5.0 { 0.95 } else { 0.4 };
    let (br, cr) = (fini(Mat::Brique, 0xa05c46), taille(0xd8ccb0));
    let lame = q.p.volet.en(Mat::Persienne);
    let porte = Porte { imposte: 0.4, vitree: true, ..Porte::new(0x5a3f2c) };
    let r = Baies {
        zs,
        pas: [3.1, 1.2],
        f: [0.55, 0.85, 1.55],
        arc: 0.14,
        prof: 0.24,
        fen: Fen { h: &[0.7], c: 0xe4dfd2, ..FEN },
        porte,
        p: [0.52, 2.65, 0.14],
        vides: 0.3,
    };
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).socle(zs - 0.2, 0.045, q.p.mur.fonce(0.85)),
        |m, c| reguliere(m, q, c, &r),
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre != 'b') {
                claveaux(m, o, &Claveaux { c: [br, br.fonce(0.85)], clef: Some(cr), l: 0.26, s: 0.03, n: 9 });
                for (x, s) in [(o.s0, -1.0), (o.s1, 1.0)] {
                    harpe(m, x, [o.z0, o.z1 - o.fleche], br, s, &Harpe { s: 0.026, h: 0.3, a: 0.3, b: 0.16 });
                }
                if o.genre == 'f' {
                    appui(m, o, cr, [0.09, 0.12, 0.12]);
                    volets(m, o, lame, o.etat == Etat::Close, false);
                } else {
                    marquise(m, o);
                }
            }
            seuil(m, q, c, ouvs, zs, taille(0xb4ac9a));
        },
    );
    if q.p.mur.mat != Mat::Brique {
        chainage(m, &b.p, [zs, b.h - 0.1], br, &Harpe { h: 0.3, ..HARPE }, |_| false);
    }
    let z = zs + etages(b, zs).1;
    m.moulure(&b.p, &[[0.0, zs - 0.22], [0.07, zs - 0.2], [0.07, zs - 0.04], [0.0, zs]], cr, true);
    if b.h > z + 1.5 {
        m.moulure(&b.p, &[[0.0, z - 0.1], [0.04, z - 0.1], [0.04, z + 0.12], [0.0, z + 0.12]], br, true);
    }
    let rive = bois(0x6a4a35);
    let couv = Couverture::new(q.p.toit).faitage(faitage(q.p.toit)).rive(rive).gouttiere(0x7d8488);
    toit(m, q, &couv);
    avancee(m, q, &couv, rive);
    souches(m, q, &Souche { d: [0.55, 1.1], fi: br, couronne: cr, pots: 3 }, &[1], 0.9);
    if let Some(a) = q.t.ailes.first()
        && let Some(f) = a.faite
    {
        for p in f {
            epi(m, p, a.zr, faitage(q.p.toit).fi);
        }
    }
    lierre_au_hasard(m, b, 0.45);
    herbes(m, b, 1.0, 0.5, [1.0; 3]);
}

/// Épi de faîtage.
fn epi(m: &mut Trousse, p: P2, z: f32, fi: Fini) {
    let q = [[0.05, z], [0.11, z + 0.15], [0.04, z + 0.28], [0.08, z + 0.42], [0.0, z + 0.8]];
    m.tour(&q, p, fi, 9);
}

/// Marquise de verre et de fer au-dessus d'une porte, dans le repère du mur.
fn marquise(m: &mut Trousse, o: &Ouv) {
    let (x0, x1, z) = (o.s0 - 0.55, o.s1 + 0.55, o.z1 + 0.3);
    let fer = uni(0x24302c);
    let verre = fini(Mat::Verre, 0x9fb4b0);
    let q = [[x0, -1.15, z], [x1, -1.15, z], [x1, 0.0, z + 0.42], [x0, 0.0, z + 0.42]];
    m.deux_faces(&q, verre, verre.fonce(0.7));
    for k in 0..6 {
        let x = x0 + (x1 - x0) * k as f32 / 5.0;
        m.poutre([x, -1.15, z], [x, 0.0, z + 0.42], [0.03, 0.05], fer, [0.0, 0.0, 1.0]);
    }
    m.boite([x0 - 0.04, x1 + 0.04], [-1.19, -1.13], [z - 0.16, z + 0.03], fer, "");
    for x in [x0 + 0.1, x1 - 0.1] {
        m.poutre([x, 0.0, z - 0.55], [x, -0.8, z + 0.05], [0.04, 0.05], fer, [0.0, 0.0, 1.0]);
    }
}

/// Avancée à pignon de bois sur la façade d'un pavillon, du côté opposé à la porte.
fn avancee(m: &mut Trousse, q: &Projet<'_>, couv: &Couverture, rive: Fini) {
    let (b, h) = (q.b, q.b.h);
    let Some(f) = b.facade().filter(|f| f.l > 7.5 && f.libre() && h > 5.2 && !q.t.est_plate()) else { return };
    let Some(e) = egouts(q.t).into_iter().find(|e| dist(e.a, f.a) < 0.1 && e.w > 2.5) else { return };
    let (lw, d) = (1.7, 0.6);
    let gauche = b.porte_sur(&f).is_some_and(|s| s > f.l / 2.0);
    let x0 = if gauche { 0.35 } else { f.l - 0.35 - 2.0 * lw };
    let enduit = fini(Mat::Enduit, 0xd8c49a);
    m.sur(f.a, f.b, |m, _| {
        m.en([x0, -d, 0.0], 0.0, |m| {
            let (l, dz) = (2.0 * lw, lw * 1.05);
            m.poly(&[[0.0, 0.0, h - 0.5], [0.0, d, h - 0.85], [l, d, h - 0.85], [l, 0.0, h - 0.5]], rive);
            for (x, r) in [(0.0, true), (l, false)] {
                let y = 2.2;
                let p = [[x, 0.0, h - 0.5], [x, d, h - 0.85], [x, y, h - 0.85], [x, y, h], [x, 0.0, h]];
                m.poly_r(&p, enduit, r);
            }
            let o = Ouv::axe(lw, 0.38, h + 0.05, h + 0.95).arc(0.3, 8).prof(0.15);
            let o = o.avec(Fen { h: &[], ..FEN }.pose());
            pan(m, &Pan::sous(vec![[0.0, h], [lw, h + dz], [l, h]], h - 0.5, enduit), &[o]);
            let haut = [0.0, 0.0, 1.0];
            for x in [0.0, l] {
                m.poutre([x, -0.05, h + 0.02], [lw, -0.05, h + dz + 0.02], [0.1, 0.18], rive, haut);
            }
            for x in [0.5, lw - 0.55, lw + 0.55, l - 0.5] {
                let z = h + dz * (1.0 - (x - lw).abs() / lw) - 0.1;
                m.poutre([x, -0.04, h - 0.1], [x, -0.04, z], [0.07, 0.13], rive, [1.0, 0.0, 0.0]);
            }
            m.poutre([0.0, -0.05, h], [l, -0.05, h], [0.1, 0.16], rive, haut);
            for x in [0.08, lw, l - 0.08] {
                m.poutre([x, d, h - 1.35], [x, 0.05, h - 0.55], [0.11, 0.11], rive, haut);
            }
            let fond = d + (dz / e.pente).min(e.w);
            Batiere { x: [0.0, l], y: [-0.7, fond], z: h, dz, deb: 0.4 }.pose(m, couv);
        });
    });
}

/// Pavillon de lotissement : enduit, volets roulants, garage, terrasse, antenne.
fn pavillon(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let pvc = 0xe6e6e2;
    let fen = Fen { h: &[], c: pvc, montant: 0.07, ..FEN };
    let beton = fini(Mat::BetonLisse, 0xb8b2a4);
    let sous_sol = b.h > 4.6 && b.niveaux <= 2 && b.largeur() > 9.0;
    let zs = if sous_sol && b.h < 6.0 { b.h - 2.75 } else { 0.18 };
    let porte = Porte { vitree: true, ..Porte::new(0x5a4030) };
    let r = Baies { zs, pas: [3.0, 1.2], f: [0.62, 0.9, 1.3], prof: 0.24, fen, porte, vides: 0.25, ..BAIES };
    let garage = b.surface() > 70.0;
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).socle(zs.max(0.35) - 0.1, 0.03, fini(Mat::Granite, 0xa3967e)),
        |m, c| {
            let mut o = reguliere(m, q, c, &r);
            for o in o.iter_mut().filter(|o| o.genre == 'f') {
                o.garni = Some(roulant(fen.en(o.etat), 0xd8d8d2));
            }
            if let Some(s) = b.porte_sur(c).filter(|_| garage && c.l > 8.0) {
                // Porte de garage à l'opposé de l'entrée.
                let x = if s > c.l / 2.0 { 1.0 } else { c.l - 3.6 };
                let g = Ouv::new(x, x + 2.6, 0.02, 2.1).prof(0.22).genre('g');
                o.insert(0, g.avec(fond(fini(Mat::Rideau, 0xb9b6a8))));
            }
            o
        },
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre == 'f') {
                appui(m, o, beton, [0.06, 0.06, 0.06]);
            }
            if zs > 0.6 {
                if let Some(o) = ouvs.iter().find(|o| o.genre == 'p') {
                    balcon_d_entree(m, q, c, o, zs);
                }
            } else {
                seuil(m, q, c, ouvs, zs, beton);
            }
        },
    );
    let sous = fini(Mat::PlanchesPeintes, 0xc8c2b2);
    let couv = Couverture::new(q.p.toit).faitage(faitage(q.p.toit)).rive(bois(0xd8d4c8)).sous(sous);
    toit(m, q, &couv.gouttiere(0xb0aca0));
    fenetres_de_toit(m, q, 0.5);
    souches(m, q, &Souche { d: [0.55, 0.75], fi: q.p.mur, couronne: beton, pots: 2 }, &[0], 0.8);
    if let Some(a) = q.t.ailes.first()
        && let Some([p, k]) = a.faite
    {
        let c = [p[0] * 0.7 + k[0] * 0.3, p[1] * 0.7 + k[1] * 0.3];
        antenne(m, [c[0], c[1], a.zr - 0.1], 1.9);
    }
    if let Some(f) = b.facade().filter(|f| f.l > 6.0) {
        for t in [0.94, 0.05] {
            if b.porte_sur(&f).is_none_or(|s| (s - t * f.l).abs() > 3.0) && m.alea.chance(0.6) {
                massif_au_pied(m, b, &f, [t * f.l, 0.7], Mat::Lierre, [0.9, 1.05, 0.8]);
            }
        }
    }
    herbes(m, b, 1.1, 0.5, [1.0; 3]);
}

/// Terrasse d'entrée d'un pavillon sur sous-sol : dalle, poteaux, escalier droit, garde-corps.
fn balcon_d_entree(m: &mut Trousse, q: &Projet<'_>, c: &Cote, o: &Ouv, zs: f32) {
    let beton = fini(Mat::BetonLisse, 0xb4afa2);
    let (xa, xb) = ((o.s0 - 0.7).max(0.1), (o.s1 + 3.2).min(c.l - 0.1));
    let pied = -q.b.fond.abs().min(1.6);
    m.boite([xa, xb], [-1.9, 0.0], [zs - 0.2, zs - 0.02], beton, "Y");
    for x in [xa + 0.15, xb - 0.15] {
        m.boite([x - 0.11, x + 0.11], [-1.85, -1.63], [pied, zs - 0.2], q.p.mur, "zZ");
    }
    let n = ((zs / 0.18).ceil() as usize).max(2);
    for k in 0..n {
        let x = xa - 0.29 * (n - k) as f32;
        let z = zs / n as f32;
        let bas = if k == 0 { pied } else { k as f32 * z };
        m.boite([x, xa], [-1.55, -0.35], [bas, (k + 1) as f32 * z], beton.fonce(0.95), "Xz");
    }
    Garde { main: true, ..Garde::barreaux(0.98, 0xe4e4e0) }.pose(m, [xa, xb], -1.86, zs);
    m.voile([xb, -1.86], [xb, 0.0], [zs, zs + 0.98], 4.0, fini(Mat::Barreaux, 0xe4e4e0));
}

/// Antenne râteau.
fn antenne(m: &mut Trousse, [x, y, z]: [f32; 3], h: f32) {
    let (gris, clair) = (uni(0x70706e), uni(0x8a8a88));
    let t = z + h - 0.1;
    m.tube([x, y, z], [x, y, z + h], [0.018; 2], gris, 4);
    m.tube([x - 0.5, y, t], [x + 0.6, y, t], [0.012; 2], clair, 4);
    for k in 0..6 {
        let (u, l) = (x - 0.45 + k as f32 * 0.2, 0.34 - 0.035 * k as f32);
        m.tube([u, y - l, t], [u, y + l, t], [0.008; 2], clair, 4);
    }
}

/// Parabole sur un mur ou un balcon.
fn parabole(m: &mut Trousse, o: [f32; 3], r: f32, cap: f32) {
    let (gris, blanc) = (uni(0x6a6a6a), uni(0xc8c8c4));
    m.en(o, cap, |m| {
        m.tube([0.0, 0.25, -0.1], [0.0; 3], [0.025; 2], gris, 5);
        let p = |k: usize| {
            let (s, c) = (k as f32 * std::f32::consts::FRAC_PI_6).sin_cos();
            [r * c, -0.12 + r * s * 0.35, r * s]
        };
        for k in 0..12 {
            m.deux_faces(&[[0.0, 0.03, 0.0], p(k), p(k + 1)], blanc, blanc);
        }
        m.tube([0.0, 0.0, -r * 0.5], [0.0, -0.42, 0.0], [0.012; 2], gris, 4);
    });
}

/// Enduit tombé : la maçonnerie apparaît, contour irrégulier, dans le repère du mur.
fn plaque_tombee(m: &mut Trousse, [x, z]: P2, [r, h]: P2, fi: Fini) {
    let q: Vec<P2> = (0..14)
        .map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::PI / 7.0).sin_cos();
            let k = m.alea.entre(0.6, 1.1);
            [x + r * c * k, z + h * s * k]
        })
        .collect();
    m.plaque(&q, -0.012, fi);
}

/// Mas et maisons de Provence : enduit qui tombe, génoise, porte en arc, treille.
fn mas(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (ta, terre) = (taille(0xcdb994), uni(0xb4684a));
    let moellon = fini(Mat::Moellon, 0x9c8a6c);
    let r = Baies {
        pas: [3.1, 1.2],
        f: [0.46, 0.95, 1.35],
        prof: 0.32,
        fen: Fen { h: &[0.36, 0.68], c: 0xd8d0bc, ..FEN },
        porte: Porte { double: b.largeur() > 9.0, ..Porte::planches(q.p.porte) },
        p: if b.largeur() > 9.0 { [0.8, 2.6, 0.55] } else { [0.52, 2.3, 0.3] },
        vides: 0.4,
        ..BAIES
    };
    let enduit = matches!(q.p.mur.mat, Mat::Enduit | Mat::EnduitUse);
    let genoises = !q.t.est_plate();
    let tuile = q.p.toit.en(Mat::Uni);
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).tableau(q.p.mur.vers(0xe6d6b8, 0.5)),
        |m, c| reguliere(m, q, c, &r),
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre != 'b') {
                if o.genre == 'p' {
                    claveaux(m, o, &Claveaux { c: [ta, ta.fonce(0.9)], clef: Some(ta), l: 0.32, s: 0.03, n: 11 });
                    for (x, s) in [(o.s0, -1.0), (o.s1, 1.0)] {
                        let g = Harpe { s: 0.03, h: 0.36, a: 0.4, b: 0.26 };
                        harpe(m, x, [o.z0, o.z1 - o.fleche], ta, s, &g);
                    }
                    continue;
                }
                linteau(m, o, bois(0x8a7050), [0.16, 0.14, 0.015]);
                appui(m, o, terre, [0.1, 0.06, 0.06]);
                volets(m, o, q.p.volet, o.etat == Etat::Close, true);
            }
            seuil(m, q, c, ouvs, 0.0, ta);
            if enduit && c.l > 3.0 && c.libre() {
                for _ in 0..((c.l / 3.4) as usize).min(8) {
                    let x = m.alea.entre(1.0, c.l - 1.0);
                    let z = m.alea.parmi(&[0.3, 0.6, b.h * 0.5, b.h - 0.9]);
                    let d = [m.alea.entre(0.35, 0.85), m.alea.entre(0.3, 0.5)];
                    if ouvs.iter().all(|o| x + d[0] < o.s0 || x - d[0] > o.s1 || z + d[1] < o.z0 || z - d[1] > o.z1) {
                        plaque_tombee(m, [x, z], d, moellon);
                    }
                }
            }
            if genoises && c.long() && c.libre() {
                genoise(m, c.l, b.h - 0.05, 2, tuile, q.p.mur.fonce(0.95));
            }
        },
    );
    let couv = Couverture::new(q.p.toit).faitage(faitage(q.p.toit).rayon(0.13)).rive(tuile);
    toit(m, q, &couv.sous(tuile.fonce(0.9)));
    souches(m, q, &Souche { d: [0.6, 0.9], fi: q.p.mur, couronne: terre, pots: 0 }, &[0, 1], 0.6);
    if let Some(f) = b.facade().filter(|f| f.l > 9.0 && f.libre() && m.alea.chance(0.6)) {
        treille(m, q, &f);
    }
    lierre_au_hasard(m, b, 0.35);
    herbes(m, b, 1.0, 0.5, [1.15, 1.05, 0.8]);
}

/// Treille sur piles de moellon, le long de la façade.
fn treille(m: &mut Trousse, q: &Projet<'_>, f: &Cote) {
    let b = q.b;
    let (pile, poutre) = (fini(Mat::Moellon, 0xc8b894), bois(0x7a6248));
    let (xa, xb) = (0.6, (f.l * 0.6).min(9.0));
    let pied = b.sol([f.a[0] + 0.5, f.a[1] - 2.9]).clamp(b.fond, 0.0) - 0.2;
    let haut = [0.0, 0.0, 1.0];
    m.sur(f.a, f.b, |m, _| {
        for x in [xa, (xa + xb) / 2.0, xb] {
            m.boite([x - 0.16, x + 0.16], [-3.1, -2.78], [pied, 2.55], pile, "zZ");
            m.poutre([x, -3.25, 2.66], [x, 0.0, 2.86], [0.1, 0.13], poutre, haut);
        }
        for k in 0..9 {
            let (y, z) = (-3.1 + k as f32 * 0.37, 2.76 + k as f32 * 0.024);
            m.poutre([xa - 0.3, y, z], [xb + 0.3, y, z], [0.05, 0.06], poutre, haut);
        }
        // Vigne : feuillage couché sur les lattes.
        for _ in 0..(xb - xa) as usize * 8 {
            let (x, y) = (m.alea.entre(xa - 0.3, xb + 0.3), -m.alea.entre(0.1, 3.3));
            let (s, a) = (m.alea.entre(0.3, 0.55), m.alea.entre(0.0, 3.0));
            let (v, u) = a.sin_cos();
            let (u, v, z) = (u * s, v * s, 2.9 + m.alea.entre(-0.12, 0.16));
            let g = m.alea.entre(0.8, 1.3);
            let p = [
                [x - u + v, y - v - u, z],
                [x + u + v, y + v - u, z],
                [x + u - v, y + v + u, z],
                [x - u - v, y - v + u, z],
            ];
            m.panneau(&p, 1.0, Fini { mat: Mat::Lierre, c: [g, g * 1.08, g * 0.7] });
        }
    });
}

/// Maison à colombages : rez-de-chaussée maçonné, étages à pans de bois.
fn colombages(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (n, e) = etages(b, 0.0);
    let (en, bo, gr) = (q.p.mur, bois(0x6a4a35), taille(0xb8846a));
    let z1 = if n > 1 { e } else { 0.0 };
    let r = Baies {
        pas: [2.3, 0.9],
        f: [0.45, 0.88, 1.15],
        prof: 0.14,
        fen: Fen { h: &[0.55], c: 0xe8e0cc, ..FEN },
        porte: Porte { double: true, ..Porte::planches(0x5a4030) },
        p: [0.62, 2.2, 0.3],
        vides: 0.3,
        ..BAIES
    };
    facades(
        m,
        q,
        &Murs::new(b, en).tableau(bo),
        |m, c| {
            let mut o = reguliere(m, q, c, &r);
            // Fenêtres du pignon.
            if q.t.profil(c.a, c.b).iter().any(|p| p[1] > b.h + 2.4) {
                for s in [-0.72, 0.72] {
                    let f = Ouv::axe(c.l / 2.0 + s, 0.4, b.h + 0.55, b.h + 1.5).prof(0.14).genre('t').rang(n);
                    o.push(croisee(m, b.style, f, r.fen, false));
                }
            }
            o
        },
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.rang == 0 && z1 > 0.0 && o.genre != 'b') {
                encadrement(m, o, gr, [0.15, 0.03], None);
                if o.genre == 'f' {
                    appui(m, o, gr, [0.08, 0.1, 0.1]);
                }
            }
            if c.libre() {
                pans_de_bois(m, q, c, ouvs, (z1, e), bo);
            }
            for o in ouvs.iter().filter(|o| o.genre == 'f' && c.long()) {
                volets(m, o, q.p.volet, o.etat == Etat::Close, true);
                if c.face == Face::Avant && o.rang > 0 {
                    jardiniere(m, o);
                }
            }
            seuil(m, q, c, ouvs, 0.0, gr);
        },
    );
    if z1 > 0.0 {
        chainage(m, &b.p, [-0.2, z1 - 0.1], gr, &HARPE, |_| false);
    }
    let couv = Couverture::new(q.p.toit).ep(0.12).faitage(faitage(q.p.toit)).rive(bo).gouttiere(0x8a6a52);
    toit(m, q, &couv);
    let l = Lucarne {
        l: 1.15,
        h: 0.85,
        prof: 1.4,
        dz: 0.55,
        deb: 0.15,
        genre: Genre::Croupe,
        mur: bo,
        joue: bo,
        toit: Couverture::new(q.p.toit).faitage(faitage(q.p.toit)).rive(bo),
    };
    lucarnes(m, q, (3.2, 1.15), &l, Fen { h: &[], ..r.fen });
    souches(m, q, &Souche { d: [0.62, 0.62], fi: fini(Mat::Enduit, 0xcfc4ac), couronne: gr, pots: 0 }, &[0], 0.95);
    lierre_au_hasard(m, b, 0.3);
    herbes(m, b, 1.0, 0.5, [1.0; 3]);
}

/// Jardinière fleurie sous une fenêtre.
fn jardiniere(m: &mut Trousse, o: &Ouv) {
    m.boite([o.s0 - 0.05, o.s1 + 0.05], [-0.34, -0.08], [o.z0 - 0.1, o.z0 + 0.06], bois(0x5a4030), "");
    for k in 0..3 {
        let x = o.s0 + (0.2 + 0.3 * k as f32) * o.largeur();
        massif(m, [x, -0.22, o.z0 + 0.04], [0.2, 0.24], (Mat::Fleurs, 4), [1.0; 3]);
    }
}

/// Sablières, poteaux, écharpes et croix d'un mur à pans de bois, posés en saillie.
fn pans_de_bois(m: &mut Trousse, q: &Projet<'_>, c: &Cote, ouvs: &[Ouv], (z1, e): (f32, f32), bo: Fini) {
    let (h, l) = (q.b.h, c.l);
    let mut piece = |a: P2, b: P2, large: f32| {
        let haut = [-(b[1] - a[1]), 0.0, b[0] - a[0]];
        m.poutre([a[0], -0.015, a[1]], [b[0], -0.015, b[1]], [0.07, large], bo, haut);
    };
    let n = ((h - z1) / e).round().max(1.0) as usize;
    for k in 0..n {
        let (bas, top) = (z1 + e * k as f32, z1 + e * (k + 1) as f32);
        piece([0.0, bas + 0.1], [l, bas + 0.1], 0.22);
        piece([0.0, top - 0.2], [l, top - 0.2], 0.2);
        let ici: Vec<&Ouv> = ouvs.iter().filter(|o| o.z0 > bas - 0.05 && o.z1 < top && o.genre != 'b').collect();
        let mut po: Vec<f32> = vec![0.1, l - 0.1];
        po.extend(ici.iter().flat_map(|o| [o.s0 - 0.09, o.s1 + 0.09]));
        po.sort_by(f32::total_cmp);
        for &x in &po {
            piece([x, bas + 0.2], [x, top - 0.3], 0.17);
        }
        for o in &ici {
            piece([o.s0 - 0.02, o.z1 + 0.07], [o.s1 + 0.02, o.z1 + 0.07], 0.12);
            if o.z0 > bas + 0.5 {
                piece([o.s0 - 0.02, o.z0 - 0.08], [o.s1 + 0.02, o.z0 - 0.08], 0.14);
                piece([o.s0, bas + 0.22], [o.s1, o.z0 - 0.15], 0.11);
                piece([o.s0, o.z0 - 0.15], [o.s1, bas + 0.22], 0.11);
            }
        }
        for w in po.windows(2) {
            let (a, b) = (w[0], w[1]);
            let c = (a + b) / 2.0;
            if b - a < 0.55 || ici.iter().any(|o| o.s0 < c && c < o.s1) {
                continue;
            }
            piece([a + 0.05, (bas + top) / 2.0], [b - 0.05, (bas + top) / 2.0], 0.13);
            let (u, v) = if c < l / 2.0 { (a + 0.1, b - 0.1) } else { (b - 0.1, a + 0.1) };
            piece([u, bas + 0.2], [v, top - 0.3], 0.13);
        }
    }
    // Pignon : entraits, poinçons, arbalétriers le long du toit.
    let profil = q.t.profil(c.a, c.b);
    let sommet = profil.iter().map(|p| p[1]).fold(h, f32::max);
    if sommet < h + 1.0 {
        return;
    }
    let sous = |x: f32| super::ouvertures::hauteur(&profil, x);
    for w in profil.windows(2) {
        piece([w[0][0], w[0][1] - 0.18], [w[1][0], w[1][1] - 0.18], 0.2);
    }
    let mut z = h + 0.35;
    while z < sommet - 0.6 {
        let large: Vec<f32> = (0..=40).map(|k| l * k as f32 / 40.0).filter(|x| sous(*x) > z + 0.2).collect();
        if let (Some(a), Some(b)) = (large.first(), large.last()) {
            piece([*a, z], [*b, z], 0.17);
        }
        z += 1.35;
    }
    for k in 1..8 {
        let x = l * k as f32 / 8.0;
        let t = sous(x) - 0.25;
        if t > h + 0.4 && !ouvs.iter().any(|o| o.genre == 't' && o.s0 - 0.1 < x && x < o.s1 + 0.1) {
            piece([x, h], [x, t], 0.15);
        }
    }
}

/// Maison de ville toulousaine : brique foraine, clefs de pierre, mirandes sous le toit.
fn toulousaine(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (c, bl) = (q.p.mur, uni(0xd6c8aa));
    let pi = taille(0xd6c8aa);
    let mirandes = b.niveaux >= 3 && b.h > 9.0;
    let zm = if mirandes { b.h - 2.3 } else { b.h };
    let r = Baies {
        pas: [2.6, 0.9],
        f: [0.5, 0.45, 2.1],
        arc: 0.12,
        prof: 0.24,
        fen: Fen { h: &[0.3, 0.7], c: 0xe2dccb, ..FEN },
        porte: Porte { imposte: 0.5, ..Porte::new(0x4a5e6a) },
        p: [0.65, 3.0, 0.45],
        vides: 0.35,
        ..BAIES
    };
    let lame = q.p.volet.en(Mat::Persienne);
    facades(
        m,
        q,
        &Murs::new(b, c),
        |m, k| {
            let mut o = reguliere(m, q, k, &r);
            if mirandes && k.long() {
                o.retain(|o| o.z1 < zm - 0.1);
                for x in super::ouvertures::travees(k.l, 1.3, 0.4, 0.58) {
                    let a = Ouv::axe(x, 0.29, zm + 0.35, b.h - 0.45).arc(0.29, 8).prof(0.3);
                    o.push(a.avec(fond(noir())).genre('m'));
                }
            }
            o
        },
        |m, k, ouvs| {
            for o in ouvs {
                match o.genre {
                    'f' => {
                        let cl = Claveaux { c: [bl.fonce(0.92), bl], clef: Some(bl), l: 0.24, s: 0.035, n: 7 };
                        claveaux(m, o, &cl);
                        for (x, s) in [(o.s0, -1.0), (o.s1, 1.0)] {
                            let g = Harpe { s: 0.02, h: 0.36, a: 0.24, b: 0.15 };
                            harpe(m, x, [o.z0, o.z1 - 0.12], bl, s, &g);
                        }
                        volets(m, o, lame, o.etat == Etat::Close, false);
                        appui(m, o, pi, [0.1, 0.12, 0.1]);
                        if o.rang > 0 {
                            Garde::fer(0.55).pose(m, [o.s0, o.s1], -0.04, o.z0);
                        }
                    }
                    'p' => {
                        let cl = Claveaux { c: [c, c.fonce(0.86)], clef: Some(bl), l: 0.4, s: 0.03, n: 15 };
                        claveaux(m, o, &cl);
                    }
                    'm' => encadrement(m, o, c.fonce(1.08), [0.1, 0.03], None),
                    _ => {}
                }
            }
            seuil(m, q, k, ouvs, 0.0, pi);
            if !k.long() || k.l < 2.5 {
                return;
            }
            let (n, e) = etages(b, 0.0);
            let f = [[0.0, 0.0], [k.l, 0.0]];
            for i in 1..n {
                let z = e * i as f32;
                let p =
                    [[0.0, z - 0.3], [0.05, z - 0.28], [0.05, z - 0.14], [0.13, z - 0.08], [0.13, z], [0.0, z + 0.02]];
                m.moulure(&f, &p, pi, false);
            }
            if !q.t.est_plate() {
                chevrons(m, q, k);
            }
        },
    );
    chainage(m, &b.p, [0.0, zm - 0.2], bl, &Harpe { h: 0.4, a: 0.4, b: 0.26, ..HARPE }, |_| false);
    let tuile = q.p.toit.en(Mat::Uni);
    let couv = Couverture::new(q.p.toit).faitage(faitage(q.p.toit).rayon(0.13)).rive(tuile);
    toit(m, q, &couv.sous(tuile.fonce(0.9)).gouttiere(0x7d8488));
    souches(m, q, &Souche { d: [0.5, 1.4], fi: c, couronne: pi, pots: 4 }, &[0, 1], 0.8);
    herbes(m, b, 0.6, 0.35, [1.0; 3]);
}

/// Chevrons d'un avant-toit, dans le repère du mur.
fn chevrons(m: &mut Trousse, q: &Projet<'_>, c: &Cote) {
    let Some(e) = egouts(q.t).into_iter().find(|e| dist(e.a, c.a) < 0.2) else { return };
    let n = (c.l / 0.62) as usize;
    for k in 0..n {
        let x = c.l * (k as f32 + 0.5) / n as f32;
        let z = q.b.h - 0.17;
        let bout = [x, -0.6, z - 0.6 * e.pente];
        m.poutre([x, 0.1, z], bout, [0.09, 0.14], bois(0x7a6248), [0.0, 0.0, 1.0]);
    }
}

/// Chalet : bois sur rez-de-chaussée maçonné, grands débords sur pannes, balcon découpé.
fn chalet(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (n, e) = etages(b, 0.0);
    let z1 = if n > 1 { e } else { 0.6 };
    let bo = if q.p.mur.mat == Mat::Bardage { q.p.mur } else { fini(Mat::Bardage, 0x7a5638) };
    let sombre = bo.en(Mat::Planches).fonce(0.8);
    let bas = if q.p.mur.mat == Mat::Bardage { fini(Mat::Enduit, 0xd6cfc0) } else { q.p.mur };
    let r = Baies {
        pas: [2.7, 1.1],
        f: [0.52, 0.95, 1.15],
        prof: 0.16,
        fen: Fen { h: &[0.34, 0.67], c: 0xd8c8a8, montant: 0.06, ..FEN },
        porte: Porte::planches(0x5a3c26),
        p: [0.55, 2.15, 0.0],
        ..BAIES
    };
    // Tout le mur en bois, le bas doublé de maçonnerie.
    facades(
        m,
        q,
        &Murs::new(b, bo).tableau(sombre).socle(z1, 0.09, bas),
        |m, c| {
            let mut o = reguliere(m, q, c, &r);
            if q.t.profil(c.a, c.b).iter().any(|p| p[1] > b.h + 1.7) {
                for s in [-0.75, 0.75] {
                    let f = Ouv::axe(c.l / 2.0 + s, 0.42, b.h + 0.25, b.h + 1.3).prof(0.14).genre('t').rang(n);
                    o.push(croisee(m, b.style, f, r.fen, false));
                }
            }
            o
        },
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre != 'b') {
                if o.rang == 0 {
                    m.en([0.0, -0.09, 0.0], 0.0, |m| linteau(m, o, sombre, [0.18, 0.16, 0.03]));
                    continue;
                }
                encadrement(m, o, sombre, [0.11, 0.04], None);
                if o.genre == 'f' {
                    volets(m, o, q.p.volet, o.etat == Etat::Close, true);
                }
            }
            if n > 1 && c.face == Face::Avant && c.libre() && c.l > 4.0 {
                balcon_de_bois(m, c.l, z1, bo.en(Mat::Planches));
            }
            seuil(m, q, c, ouvs, 0.0, fini(Mat::Granite, 0x9a948a));
        },
    );
    let dessous = bo.en(Mat::Planches);
    let couv = Couverture::new(q.p.toit).ep(0.2).sous(dessous.fonce(0.9)).rive(dessous.fonce(0.7));
    toit(m, q, &couv.faitage(faitage(q.p.toit).rayon(0.16)));
    pannes(m, q, sombre);
    let pi = taille(0x8f8a80);
    souches(m, q, &Souche { d: [0.8, 0.8], fi: fini(Mat::Granite, 0xa09a90), couronne: pi, pots: 0 }, &[0], 0.75);
    herbes(m, b, 0.9, 0.5, [1.0; 3]);
}

/// Pannes et aisseliers sous les débords de pignon.
fn pannes(m: &mut Trousse, q: &Projet<'_>, fi: Fini) {
    let haut = [0.0, 0.0, 1.0];
    for c in q.b.cotes().iter().filter(|c| c.libre()) {
        let profil = q.t.profil(c.a, c.b);
        if profil.iter().all(|p| p[1] < q.b.h + 0.8) {
            continue;
        }
        m.sur(c.a, c.b, |m, l| {
            for t in [0.02, 0.26, 0.5, 0.74, 0.98] {
                let x = l * t;
                let z = super::ouvertures::hauteur(&profil, x) - 0.34;
                m.poutre([x, -1.1, z], [x, 0.1, z], [0.2, 0.26], fi, haut);
                m.poutre([x, -0.02, z - 0.85], [x, -0.85, z - 0.1], [0.12, 0.14], fi, haut);
            }
        });
    }
}

/// Balcon de planches découpées sur toute la façade, à l'altitude `z`.
fn balcon_de_bois(m: &mut Trousse, l: f32, z: f32, fi: Fini) {
    let (sombre, haut, y) = (fi.fonce(0.8), [0.0, 0.0, 1.0], -1.2);
    m.boite([0.0, l], [y, 0.0], [z - 0.12, z], fi.fonce(0.9), "Y");
    for t in [0.02, 0.34, 0.66, 0.98] {
        let x = l * t;
        m.poutre([x, 0.0, z - 0.22], [x, y + 0.05, z - 0.22], [0.14, 0.2], sombre, haut);
        m.poutre([x, -0.02, z - 1.0], [x, y + 0.3, z - 0.3], [0.1, 0.12], sombre, haut);
        m.boite([x - 0.06, x + 0.06], [y, y + 0.12], [z, z + 1.02], sombre, "");
    }
    let g = Garde { fi: fi.en(Mat::Balustre).fonce(1.1), motif: 0.6, main: false, ..Garde::fer(0.98) };
    g.retours(1.15).pose(m, [0.0, l], y + 0.05, z);
    m.boite([-0.03, l + 0.03], [y - 0.03, y + 0.13], [z + 0.98, z + 1.06], sombre, "");
    for t in [0.15, 0.5, 0.82] {
        let x = l * t;
        m.boite([x - 0.55, x + 0.55], [y - 0.24, y - 0.02], [z + 0.62, z + 0.82], fi.fonce(0.7), "");
        for k in 0..4 {
            let c = [x - 0.42 + k as f32 * 0.28, y - 0.14, z + 0.8];
            massif(m, c, [0.22, 0.25], (Mat::Fleurs, 4), [1.0; 3]);
        }
    }
}

/// Case créole : bois peint, tôle, varangue à lambrequins en avant de la façade.
fn creole(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let zs = 0.45;
    let bl = uni(0xece8de);
    let r = Baies {
        zs,
        pas: [2.15, 1.0],
        f: [0.46, 0.85, 1.55],
        prof: 0.1,
        fen: Fen { h: &[0.4, 0.7], c: 0xece8de, ..FEN },
        porte: Porte { double: true, vitree: true, ..Porte::new(q.p.porte) },
        p: [0.55, 2.35, 0.0],
        vides: 0.2,
        ..BAIES
    };
    let lame = q.p.volet.en(Mat::Persienne);
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).tableau(bl).socle(zs, 0.05, fini(Mat::Granite, 0x8a8078)),
        |m, c| reguliere(m, q, c, &r),
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre != 'b') {
                encadrement(m, o, bl, [0.12, 0.04], None);
                m.boite([o.s0 - 0.2, o.s1 + 0.2], [-0.13, 0.0], [o.z1 + 0.12, o.z1 + 0.18], bl, "Y");
                if o.genre == 'f' {
                    volets(m, o, lame, o.etat == Etat::Close, false);
                }
            }
            if c.libre() && !q.t.est_plate() && c.l > 1.0 {
                // Lambrequin sous l'égout.
                let z = b.h - 0.24;
                m.voile([0.0, -0.4], [c.l, -0.4], [z - 0.26, z], (c.l / 0.5).round().max(1.0), bl.en(Mat::Lambrequin));
            }
            let varangue = c.face == Face::Avant && c.libre() && c.l > 5.0;
            match ouvs.iter().find(|o| o.genre == 'p').filter(|_| varangue) {
                Some(o) => porche_creole(m, q, c, o.centre(), zs, bl),
                None => seuil(m, q, c, ouvs, zs, fini(Mat::Granite, 0x9a9088)),
            }
        },
    );
    let dessous = fini(Mat::PlanchesPeintes, 0xece8de);
    let couv = Couverture::new(q.p.toit).ep(0.06).sous(dessous).rive(bl);
    toit(m, q, &couv.faitage(Faitage::lisse(q.p.toit.en(Mat::Uni).fonce(0.8)).rayon(0.09)));
    if let Some(f) = b.facade().filter(|f| f.l > 4.0) {
        for (t, mat) in [(0.08, Mat::Fleurs), (0.92, Mat::Lierre), (0.8, Mat::Fleurs)] {
            if b.porte_sur(&f).is_none_or(|s| (s - t * f.l).abs() > 1.4) {
                let k = m.alea.entre(0.55, 0.85);
                m.en([0.0, -1.9, 0.0], 0.0, |m| massif_au_pied(m, b, &f, [t * f.l, k], mat, [1.0, 1.1, 0.85]));
            }
        }
    }
    herbes(m, b, 1.2, 0.7, [0.8, 1.05, 0.7]);
}

/// Varangue : plancher, poteaux à goussets, garde-corps, toit de tôle et lambrequins.
fn porche_creole(m: &mut Trousse, q: &Projet<'_>, c: &Cote, x: f32, zs: f32, bl: Fini) {
    let (d, l) = (1.9, c.l);
    let (ze, zf) = ((q.b.h - 0.32).min(zs + 3.1), (q.b.h - 0.85).min(zs + 2.6));
    let tole = if q.p.toit.mat == Mat::Gravier { fini(Mat::Tole, 0x8c3a32) } else { q.p.toit };
    m.boite([-0.02, l + 0.02], [-d, 0.0], [q.b.fond, zs], fini(Mat::Granite, 0x8a8078), "Yz");
    let p = [[0.0, -d, zs + 0.005], [l, -d, zs + 0.005], [l, 0.0, zs + 0.005], [0.0, 0.0, zs + 0.005]];
    m.poly(&p, bois(0x9a8468));
    let t = [[-0.3, -d - 0.4, zf], [l + 0.3, -d - 0.4, zf], [l + 0.3, -0.02, ze], [-0.3, -0.02, ze]];
    dalle(m, &t, 0.05, tole, fini(Mat::PlanchesPeintes, 0xece8de), bl);
    let frise = bl.en(Mat::Lambrequin);
    m.voile([-0.3, -d - 0.42], [l + 0.3, -d - 0.42], [zf - 0.26, zf], (l / 0.5).round(), frise);
    for u in [-0.32, l + 0.32] {
        m.voile([u, 0.0], [u, -d - 0.4], [zf - 0.2, zf + 0.06], 4.0, frise);
    }
    let n = (l / 2.4).round().max(2.0) as usize;
    let y = -d + 0.14;
    let pos = |k: usize| 0.12 + (l - 0.24) * k as f32 / n as f32;
    for k in 0..=n {
        let u = pos(k);
        m.boite([u - 0.06, u + 0.06], [y - 0.06, y + 0.06], [zs, zf + 0.1], bl, "zZ");
        m.boite([u - 0.1, u + 0.1], [y - 0.1, y + 0.1], [zs, zs + 0.16], bl, "z");
        for s in [-1.0, 1.0] {
            if (s < 0.0 && k > 0) || (s > 0.0 && k < n) {
                let (a, b) = ([u + s * 0.05, y, zf - 0.55], [u + s * 0.5, y, zf - 0.08]);
                m.poutre(a, b, [0.04, 0.06], bl, [0.0, 0.0, 1.0]);
            }
        }
        // Garde-corps, sauf devant la porte.
        if k < n && !(pos(k) < x && x < pos(k + 1)) {
            Garde::barreaux(0.82, 0xece8de).pose(m, [u + 0.06, pos(k + 1) - 0.06], y, zs + 0.05);
        }
    }
    m.poutre([0.0, y, zf + 0.02], [l, y, zf + 0.02], [0.1, 0.12], bl, [0.0, 0.0, 1.0]);
    m.en([0.0, -d, 0.0], 0.0, |m| {
        let o = Ouv::axe(x, 0.7, 0.0, 2.0);
        perron(m, q.b, c, &o, zs, fini(Mat::Granite, 0x9a9088));
    });
}

/// Maison de l'archipel : bois peint, fenêtres à guillotine, tambour d'entrée.
fn atlantique(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (zs, bl) = (0.5, uni(0xe8e4dc));
    let fen = Fen { bois: 0, h: &[0.5], c: 0xe8e4dc, montant: 0.06, rideaux: 0.7, ..FEN };
    let porte = Porte { vitree: true, ..Porte::new(0xe8e4dc) };
    let r = Baies { zs, pas: [2.6, 1.1], f: [0.43, 0.85, 1.4], prof: 0.08, fen, porte, vides: 0.25, ..BAIES };
    let chambranle = |m: &mut Trousse, o: &Ouv| {
        for (x, z, s) in [
            ([o.s0 - 0.13, o.s0], [o.z0 - 0.05, o.z1], 0.05),
            ([o.s1, o.s1 + 0.13], [o.z0 - 0.05, o.z1], 0.05),
            ([o.s0 - 0.17, o.s1 + 0.17], [o.z1, o.z1 + 0.18], 0.08),
            ([o.s0 - 0.17, o.s1 + 0.17], [o.z0 - 0.13, o.z0 - 0.05], 0.08),
        ] {
            m.boite(x, [-s, 0.0], z, bl, "Y");
        }
    };
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur).tableau(bl).socle(zs, 0.02, fini(Mat::BetonLisse, 0x8f8c84)),
        |m, c| {
            let mut o = reguliere(m, q, c, &r);
            if q.t.profil(c.a, c.b).iter().any(|p| p[1] > b.h + 2.2) {
                let f = Ouv::axe(c.l / 2.0, 0.4, b.h + 0.6, b.h + 1.7).prof(0.08).genre('t');
                o.push(croisee(m, b.style, f, fen, false));
            }
            o
        },
        |m, c, ouvs| {
            for o in ouvs.iter().filter(|o| o.genre != 'b') {
                chambranle(m, o);
            }
            if c.libre() {
                for x in [[-0.03, 0.15], [c.l - 0.15, c.l + 0.03]] {
                    m.boite(x, [-0.03, 0.0], [zs, b.h - 0.05], bl, "Y");
                }
                lit(m, [0.0, c.l], ouvs, [zs - 0.05, zs + 0.16], 0.05, bl);
            }
            if let Some(o) = ouvs.iter().find(|o| o.genre == 'p').filter(|_| c.libre()) {
                let x = o.centre();
                if x > 1.4 && x < c.l - 1.4 && b.h > zs + 3.4 {
                    tambour(m, q, c, x, (zs, fen, porte), bl);
                } else {
                    perron(m, b, c, o, zs, bois(0x9a9484));
                }
            }
        },
    );
    let couv = Couverture::new(q.p.toit).ep(0.09).rive(bl).sous(fini(Mat::PlanchesPeintes, 0xe8e4dc));
    let couv = couv.faitage(faitage(q.p.toit).rayon(0.09));
    toit(m, q, &couv);
    let (mur, joue) = (q.p.mur, q.p.mur);
    let l = Lucarne { l: 1.5, h: 1.35, prof: 2.0, dz: 0.75, deb: 0.2, genre: Genre::Fronton, mur, joue, toit: couv };
    lucarnes(m, q, (5.2, 0.8), &l, fen);
    let s =
        Souche { d: [0.6, 0.6], fi: fini(Mat::Brique, 0x8c4e3a), couronne: fini(Mat::BetonLisse, 0xa8a49a), pots: 1 };
    souches(m, q, &s, &[0], 0.85);
    herbes(m, b, 1.0, 0.5, [1.0; 3]);
}

/// Tambour : sas d'entrée et son perron de bois, contre la façade.
fn tambour(m: &mut Trousse, q: &Projet<'_>, c: &Cote, x: f32, (zs, fen, porte): (f32, Fen, Porte), bl: Fini) {
    let (w, d) = (1.15, 1.55);
    let mur = q.p.mur;
    m.en([x, -d, 0.0], 0.0, |m| {
        let t = [[-w, 0.0], [w, 0.0], [w, d], [-w, d]];
        for (k, (a, b)) in [(t[3], t[0]), (t[0], t[1]), (t[1], t[2])].into_iter().enumerate() {
            let l = dist(a, b);
            let (haut, o) = if k == 1 {
                let o = Ouv::axe(l / 2.0, 0.46, zs + 0.1, zs + 2.15).prof(0.08).avec(porte.pose());
                (vec![[0.0, zs + 2.4], [w, zs + 3.2], [2.0 * w, zs + 2.4]], o)
            } else {
                let o = Ouv::axe(l / 2.0, 0.33, zs + 1.0, zs + 1.9).prof(0.07).avec(fen.pose());
                (vec![[0.0, zs + 2.4], [l, zs + 2.4]], o)
            };
            m.sur(a, b, |m, l| {
                pan(m, &Pan::sous(haut, zs - 0.05, mur).tableau(bl), std::slice::from_ref(&o));
                encadrement(m, &o, bl, [0.13, 0.05], None);
                for u in [0.0, l - 0.13] {
                    m.boite([u, u + 0.13], [-0.03, 0.0], [zs, zs + 2.4], bl, "Y");
                }
            });
        }
        let couv = Couverture::new(q.p.toit).ep(0.08).rive(bl).faitage(faitage(q.p.toit));
        Batiere { x: [-w, w], y: [-0.28, d + 0.1], z: zs + 2.4, dz: 0.8, deb: 0.22 }.pose(m, &couv);
        m.boite([-w, w], [0.0, d], [q.b.fond, zs], fini(Mat::BetonLisse, 0x8f8c84), "ZzY");
        // Repère décalé : le perron part du devant du sas.
        let devant = Cote { a: c.a, b: c.b, ..*c };
        let o = Ouv::axe(0.0, 0.7, zs, zs + 2.0);
        m.en([0.0, 0.0, 0.0], 0.0, |m| perron(m, q.b, &devant, &o, zs, bois(0x9a9484)));
    });
}

/// Barre ou tour de logements : panneaux de béton, loggias, halls, toit-terrasse.
fn barre(m: &mut Trousse, q: &Projet<'_>) {
    let b = q.b;
    let (n, e) = etages(b, 0.4);
    let palette = [0xb9744c, 0x5f7f8c, 0xc8b06a];
    let g = m.alea.entier(3);
    let joint = uni(0x77726a);
    let fen = Fen { h: &[], c: 0xe2e2de, montant: 0.06, rideaux: 0.6, ..FEN };
    // Au-delà de ce nombre de travées, les loggias deviennent de simples fenêtres.
    let riche = b.cotes().iter().map(|c| c.l).sum::<f32>() * n as f32 / 2.8 < 700.0;
    facades(
        m,
        q,
        &Murs::new(b, q.p.mur),
        |m, c| {
            if !c.long() && b.largeur() > 14.0 && c.l < 16.0 {
                return Vec::new();
            }
            let nb = (c.l / 2.8).round().max(1.0) as usize;
            let w = c.l / nb as f32;
            let hall = b.porte_sur(c).map(|s| ((s / w) as usize).min(nb - 1));
            let mut out = Vec::new();
            let mut j = 0;
            while j < nb {
                let x = w * j as f32;
                let entree = hall.is_some_and(|k| k == j) || c.face == Face::Avant && nb > 9 && j % 9 == 4;
                if entree {
                    let o = Ouv::new(x + 0.5, x + w - 0.5, 0.0, 2.35).prof(0.5).genre('p');
                    let p = Porte { vitree: true, double: true, ..Porte::new(0x5a6266) };
                    out.push(o.avec(p.pose()));
                    for k in 1..n {
                        let z = 0.4 + e * k as f32 - 0.6;
                        let o = Ouv::axe(x + w / 2.0, 0.35, z, z + 1.5).prof(0.15).genre('e').rang(k);
                        out.push(croisee(m, b.style, o, Fen { bois: 0, h: &[0.5], c: 0x8a8f92, ..fen }, false));
                    }
                    j += 1;
                    continue;
                }
                let double = riche && c.long() && matches!(j % 9, 1 | 6) && j + 1 < nb && hall != Some(j + 1);
                for k in 0..n {
                    let z = 0.4 + e * k as f32;
                    if double && k > 0 {
                        let c = ((k + j) % 2 == 1).then_some(palette[(j / 9 + g) % 3]);
                        let o = Ouv::new(x + 0.35, x + 2.0 * w - 0.35, z + 0.08, z + e - 0.3).prof(1.25);
                        out.push(o.avec(loggia(fen, c)).genre('l').rang(k));
                        continue;
                    }
                    let l = if double { 2.0 * w } else { w };
                    let z1 = (z + 2.3).min(z + e - 0.2);
                    let o = Ouv::new(x + 0.55, x + l.min(3.4) - 0.55, z + 0.95, z1).prof(0.18).genre('f').rang(k);
                    let mut o = croisee(m, b.style, o, fen, k == 0);
                    o.garni = Some(roulant(fen.en(o.etat), 0xcfcfc8));
                    out.push(o);
                }
                j += if double { 2 } else { 1 };
            }
            out
        },
        |m, c, ouvs| {
            for k in 1..n {
                let z = 0.4 + e * k as f32;
                lit(m, [0.0, c.l], ouvs, [z - 0.015, z + 0.015], 0.006, joint);
            }
            if ouvs.is_empty() && c.l > 6.0 && c.libre() {
                // Pignon aveugle : bandes peintes.
                for (k, t) in palette.iter().enumerate() {
                    let x = c.l * 0.3 + 1.3 * k as f32;
                    let haut = b.h - 1.2 - k as f32 * b.h * 0.2;
                    m.carre([x, x + 1.1], -0.012, [1.4, haut], fini(Mat::EnduitUse, *t));
                }
            }
            for o in ouvs.iter().filter(|o| o.genre == 'p') {
                let gris = fini(Mat::BetonLisse, 0xb8b2a6);
                m.boite([o.s0 - 0.7, o.s1 + 0.7], [-1.6, 0.0], [2.55, 2.75], gris, "Y");
                for x in [o.s0 - 0.5, o.s1 + 0.5] {
                    m.tube([x, -1.45, b.fond], [x, -1.45, 2.55], [0.06; 2], uni(0x54575a), 8);
                }
                perron(m, b, c, o, 0.0, gris);
            }
        },
    );
    if !q.t.est_plate() {
        toit(m, q, &Couverture::new(q.p.toit).faitage(faitage(q.p.toit)).gouttiere(0x7d8488));
        return;
    }
    let gris = fini(Mat::BetonLisse, 0xb4aea2);
    terrasse(m, b, q.t.z0, 0.6, q.p.mur.fonce(0.95), fini(Mat::Gravier, 0x8d8a83));
    // Édicules d'ascenseur et sorties d'air.
    let long = b.largeur().max(b.profondeur());
    for k in 0..((long / 25.0).ceil() as usize).min(6) {
        let t = (k as f32 + 0.5) / (long / 25.0).ceil() - 0.5;
        let p = if b.largeur() >= b.profondeur() { [t * long, 0.0] } else { [0.0, t * long] };
        if !super::trousse::dedans(p, &b.p) || b.surface() < 60.0 {
            continue;
        }
        let z = q.t.z0 + 0.1;
        m.boite([p[0] - 1.8, p[0] + 1.8], [p[1] - 1.4, p[1] + 1.4], [z, z + 2.4], gris, "z");
        m.boite([p[0] - 1.9, p[0] + 1.9], [p[1] - 1.5, p[1] + 1.5], [z + 2.4, z + 2.55], gris.fonce(0.85), "");
        antenne(m, [p[0] + 1.2, p[1], z + 2.5], 2.2);
        m.cyl([p[0] - 2.9, p[1]], [0.22; 2], [z, z + 0.7], fini(Mat::Zinc, 0x9a9ea0), 9, true);
    }
    herbes(m, b, 0.4, 0.4, [1.0; 3]);
}

/// Loggia : fond d'enduit, porte-fenêtre, garde-corps plein, linge ou parabole.
fn loggia(fen: Fen, panneau: Option<u32>) -> super::ouvertures::Garniture {
    Box::new(move |m, o| {
        m.plaque(&o.contour(), o.prof, fini(Mat::Enduit, 0xbdb6a8));
        let v = Ouv::new(o.s0 + 0.3, o.s1 - 0.9, o.z0 + 0.05, o.z1 - 0.25).prof(o.prof - 0.02);
        let e = if m.alea.chance(0.1) { Etat::Brisee } else { Etat::Nette };
        (Fen { bois: 2, rideaux: 0.8, ..fen }.en(e).pose())(m, &v);
        let plein = panneau.map_or(fini(Mat::BetonLisse, 0xb8b2a6), uni);
        m.boite([o.s0, o.s1], [-0.04, 0.06], [o.z0 - 0.02, o.z0 + 1.0], plein, "xX");
        m.boite([o.s0, o.s1], [-0.06, 0.08], [o.z0 + 1.0, o.z0 + 1.06], uni(0x54575a), "xX");
        let r = m.alea.tirer();
        if r < 0.1 {
            let mut x = o.s0 + 0.3;
            while x < o.s1 - 0.7 {
                let w = m.alea.entre(0.3, 0.6);
                let c = m.alea.parmi(&[0xc8c4b8, 0x7a8a9a, 0xa86a5a, 0x6a7a5a, 0xd8c8a0]);
                let z = [o.z0 + 1.22, (o.z0 + 1.95).min(o.z1 - 0.1)];
                let q = [[x, 0.02, z[0]], [x + w, 0.02, z[0]], [x + w, 0.02, z[1]], [x, 0.02, z[1]]];
                m.deux_faces(&q, uni(c), uni(c));
                x += w + 0.07;
            }
        } else if r < 0.22 {
            let cap = m.alea.entre(-0.8, 0.3);
            parabole(m, [o.s1 - 0.4, -0.15, o.z0 + 1.35], 0.36, cap);
        }
    })
}
