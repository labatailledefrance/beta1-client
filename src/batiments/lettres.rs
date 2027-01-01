//! Lettres découpées des enseignes (B-02) : des traits en relief, faits de poutres. Les planches d'inscriptions des
//! matières n'ont que quelques mots ([`super::matiere::textes`]) ; celles-ci écrivent le reste, lisible de loin.

use super::matiere::Fini;
use super::trousse::{P2, Trousse};

/// Épaisseur d'un trait, pour une lettre haute de 1.
const TRAIT: f32 = 0.17;
/// Blanc entre deux lettres.
const BLANC: f32 = 0.27;
/// Relief des lettres.
const RELIEF: f32 = 0.09;

/// Traits d'une lettre (x0, z0, x1, z1), sur une ligne haute de 1, et sa largeur.
fn dessin(c: char) -> (&'static [[f32; 4]], f32) {
    const GAUCHE: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    const DROITE: [f32; 4] = [0.6, 0.0, 0.6, 1.0];
    const HAUT: [f32; 4] = [0.0, 1.0, 0.6, 1.0];
    const BAS: [f32; 4] = [0.0, 0.0, 0.6, 0.0];
    const MILIEU: [f32; 4] = [0.0, 0.5, 0.6, 0.5];
    const HAUT_DROITE: [f32; 4] = [0.6, 0.5, 0.6, 1.0];
    const AIGU: [f32; 4] = [0.24, 1.2, 0.44, 1.34];
    let traits: &[[f32; 4]] = match c {
        'A' => &[[0.0, 0.0, 0.3, 1.0], [0.3, 1.0, 0.6, 0.0], [0.12, 0.34, 0.48, 0.34]],
        'B' => &[
            GAUCHE,
            [0.0, 1.0, 0.48, 1.0],
            [0.0, 0.52, 0.5, 0.52],
            BAS,
            [0.52, 0.52, 0.52, 1.0],
            [0.6, 0.0, 0.6, 0.52],
        ],
        'C' => &[GAUCHE, HAUT, BAS],
        'D' => &[
            GAUCHE,
            [0.0, 1.0, 0.42, 1.0],
            [0.0, 0.0, 0.42, 0.0],
            [0.42, 1.0, 0.6, 0.8],
            [0.6, 0.8, 0.6, 0.2],
            [0.6, 0.2, 0.42, 0.0],
        ],
        'E' => &[GAUCHE, HAUT, [0.0, 0.5, 0.5, 0.5], BAS],
        'É' => &[GAUCHE, HAUT, [0.0, 0.5, 0.5, 0.5], BAS, AIGU],
        'F' => &[GAUCHE, HAUT, [0.0, 0.5, 0.5, 0.5]],
        'G' => &[GAUCHE, HAUT, BAS, [0.6, 0.0, 0.6, 0.45], [0.34, 0.45, 0.6, 0.45]],
        'H' => &[GAUCHE, DROITE, MILIEU],
        'I' => return (&[GAUCHE], 0.0),
        'L' => &[GAUCHE, BAS],
        'M' => return (&[GAUCHE, [0.0, 1.0, 0.36, 0.4], [0.36, 0.4, 0.72, 1.0], [0.72, 0.0, 0.72, 1.0]], 0.72),
        'N' => &[GAUCHE, [0.0, 1.0, 0.6, 0.0], DROITE],
        'O' => &[GAUCHE, HAUT, DROITE, BAS],
        'Ô' => &[GAUCHE, HAUT, DROITE, BAS, [0.14, 1.18, 0.3, 1.34], [0.3, 1.34, 0.46, 1.18]],
        'P' => &[GAUCHE, HAUT, MILIEU, HAUT_DROITE],
        'R' => &[GAUCHE, HAUT, MILIEU, HAUT_DROITE, [0.22, 0.5, 0.6, 0.0]],
        'S' => &[HAUT, [0.0, 0.5, 0.0, 1.0], MILIEU, [0.6, 0.0, 0.6, 0.5], BAS],
        'T' => &[HAUT, [0.3, 0.0, 0.3, 1.0]],
        'U' => &[GAUCHE, BAS, DROITE],
        _ => &[],
    };
    (traits, 0.6)
}

/// Longueur d'un mot, pour des lettres hautes de 1.
pub fn longueur(mot: &str) -> f32 {
    let lettres: f32 = mot.chars().map(|c| dessin(c).1 + TRAIT + BLANC).sum();
    (lettres - BLANC).max(0.0)
}

/// Écrit `mot` centré en `x`, en lettres hautes de `h` posées à l'altitude `z`, devant le plan `y`, tournées vers -y.
pub fn ecrire(m: &mut Trousse, mot: &str, [x, y, z]: [f32; 3], h: f32, fi: Fini) {
    let mut u = x - longueur(mot) * h / 2.0 + TRAIT * h / 2.0;
    let section: P2 = [TRAIT * h, RELIEF * h];
    for c in mot.chars() {
        let (traits, l) = dessin(c);
        for [x0, z0, x1, z1] in traits {
            // Un trait déborde de sa demi-épaisseur : deux qui se croisent ferment leur coin.
            let d = [x1 - x0, z1 - z0];
            let k = TRAIT / 2.0 / d[0].hypot(d[1]).max(1e-3);
            let point = |a: f32, b: f32| [u + a * h, y - section[1] / 2.0, z + (b + TRAIT / 2.0) * h];
            let (a, b) = (point(x0 - d[0] * k, z0 - d[1] * k), point(x1 + d[0] * k, z1 + d[1] * k));
            m.poutre(a, b, section, fi, [0.0, -1.0, 0.0]);
        }
        u += (l + TRAIT + BLANC) * h;
    }
}

#[cfg(test)]
mod tests {
    use super::super::matiere::{Mat, fini};
    use super::super::trousse::tests::surface;
    use super::*;

    #[test]
    fn un_mot_tient_dans_sa_longueur() {
        let mut m = Trousse::new(1);
        ecrire(&mut m, "HÔPITAL", [10.0, -2.0, 5.0], 2.0, fini(Mat::Uni, 0xffffff));
        assert!(surface(&m.plein) > 10.0);
        let borne = |k: usize| {
            let v = m.plein.positions.iter().map(|p| p[k]);
            (v.clone().fold(f32::MAX, f32::min), v.fold(f32::MIN, f32::max))
        };
        let (demi, (x0, x1)) = (longueur("HÔPITAL"), borne(0));
        assert!((x0 - (10.0 - demi)).abs() < 0.05 && (x1 - (10.0 + demi)).abs() < 0.2, "{x0} à {x1}, {demi}");
        let (z0, z1) = borne(2);
        assert!((z0 - 5.0).abs() < 0.08 && z1 > 7.3 && z1 < 8.2, "l'accent dépasse : {z1}");
        assert!(borne(1).1 <= -2.0 + 1e-3, "devant le mur");
        assert_eq!(longueur(""), 0.0);
    }
}
