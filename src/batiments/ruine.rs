//! Ruines (P-27, B-02) : un bâtiment éventré garde ses murs, noircis, sans toit ; effondré, il n'en
//! reste que des pans déchiquetés autour d'un tas de gravats, qui déborde ([`super::gravats`]).

use super::BRULE;
use super::corps::{Corps, PARTI, Parti};
use super::etude::Etude;
use super::masse::{Couleur, alpha, couleur, drapeaux, emprise, murs, poser, suie};
use super::matiere::Mat;
use super::trousse::{P2, P3, dist};
use crate::nombres::hacher;
use crate::relief::Maillage;

/// Tirage dans [0, 1[ pour un bâtiment et un point : le même pour deux murs qui partagent un coin.
pub(super) fn alea_point(g: u64, p: P2) -> f32 {
    let k = (u64::from(p[0].to_bits()) << 32) | u64::from(p[1].to_bits());
    (hacher(g ^ hacher(k)) >> 40) as f32 / (1u64 << 24) as f32
}

/// Ajoute au maillage la ruine d'un bâtiment, dans l'état `etat` (éventré ou effondré, noirci ou
/// non).
pub fn ruine(m: &mut Maillage, e: &Etude<'_>, etat: u8) {
    if etat & 3 == 2 {
        eventrer(m, e, brule(suie(couleur(e.p.mur, false), 0.62), etat), etat);
    } else {
        effondrer(m, e, pans(e, etat), gravats(e, etat));
    }
}

/// Noircie, si le bâtiment a brûlé.
fn brule(c: Couleur, etat: u8) -> Couleur {
    if etat & BRULE != 0 { suie(c, 0.45) } else { c }
}

/// Pans d'un bâtiment effondré : la teinte du mur, ternie de poussière et de suie.
fn pans(e: &Etude<'_>, etat: u8) -> Couleur {
    let c = couleur(e.p.mur, false);
    let gris = 0.18 * (c[0] + c[1] + c[2]) / 3.0;
    brule([c[0] * 0.38 + gris, c[1] * 0.36 + gris, c[2] * 0.33 + gris, c[3]], etat)
}

/// Gravats : la teinte des pans, et la couche du mur, lue en mètres comme celle d'un toit.
pub(super) fn gravats(e: &Etude<'_>, etat: u8) -> Couleur {
    let mur = pans(e, etat);
    [mur[0], mur[1], mur[2], couleur(e.p.mur.en(debris(e.p.mur.mat)), true)[3]]
}

/// Toit arraché : pignons debout, l'intérieur noirci à nu, le dernier plancher sous le haut des murs.
fn eventrer(m: &mut Maillage, e: &Etude<'_>, mur: Couleur, etat: u8) {
    let b = &e.b;
    let mut charbon = suie(mur, 0.2);
    charbon[3] = alpha(Mat::Beton, true);
    murs(m, e, mur, drapeaux(e, etat), |p, q| e.t.profil(p, q), Some(charbon));
    let z = (b.h - 2.5).max(0.3);
    for t in emprise(b) {
        m.face(&t.map(|p| poser(b, p, z)), &t, charbon);
    }
}

/// Pans de murs de 0,5 à 2,5 m autour du tas de gravats.
fn effondrer(m: &mut Maillage, e: &Etude<'_>, mur: Couleur, gravats: Couleur) {
    let (b, g) = (&e.b, e.b.graine);
    let z = |p: P2| 0.5 + 2.0 * alea_point(g, p);
    murs(m, e, mur, 0, |p, q| vec![[0.0, z(p)], [dist(p, q), z(q)]], None);
    let (faces, sommet) = tas(b);
    // Bosselé : chaque sommet levé ou abaissé (le même pour les faces qui le partagent), et une
    // teinte par face, de la poussière claire aux débris noircis.
    for (n, f) in faces.iter().enumerate() {
        let q: Vec<P3> = f
            .iter()
            .map(|([x, y], h)| {
                let p = [*x, *y];
                poser(b, p, (0.3 + h * sommet + 1.2 * (alea_point(g ^ 3, p) - 0.5)).max(0.1))
            })
            .collect();
        let uv: Vec<P2> = f.iter().map(|s| s.0).collect();
        let k = 0.7 + 0.5 * ((hacher(g ^ n as u64) >> 40) as f32 / (1u64 << 24) as f32);
        m.face(&q, &uv, suie(gravats, k));
    }
}

/// Matière des débris : le bois et la tôle ne font pas un tas, l'enduit tombe avec ses moellons.
fn debris(mat: Mat) -> Mat {
    match mat {
        Mat::Brique => Mat::Brique,
        Mat::Beton | Mat::BetonLisse | Mat::Parpaing | Mat::Bac => Mat::Beton,
        _ => Mat::Moellon,
    }
}

/// Faces d'un tas en croupes sur l'emprise, hauteurs ramenées à 1 au sommet, et la hauteur du tas :
/// environ un quart de celle du bâtiment.
fn tas(b: &Corps<'_>) -> (Vec<Vec<(P2, f32)>>, f32) {
    let parti = Parti { pente: 0.5, bornes: [0.5, 0.5], croupe: Some([0.0, 0.98]), deb: 0.0, debp: 0.0, ..PARTI };
    let t = b.toiture(0.0, &parti);
    let haut = t.sommet().max(0.1);
    let faces: Vec<Vec<(P2, f32)>> = t
        .faces()
        .iter()
        .map(|f| {
            let plan = &t.ailes[f.aile].plans[f.plan];
            f.points().into_iter().map(|p| (p, (plan.z(p) / haut).max(0.0))).collect()
        })
        .collect();
    let w = b.largeur().min(b.profondeur()) / 2.0;
    (faces, (b.h * 0.28).clamp(0.8, 6.0).min(w * 0.9))
}
