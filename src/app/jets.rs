//! L'eau des pompiers à l'écran (A-06), en traits : le jet d'une lance et le rideau d'un largage.

use super::*;

/// Brins d'un jet, et segments de chacun.
const BRINS: i32 = 1;
const SEGMENTS: u32 = 10;
/// Flèche d'un jet, et écart de ses brins à l'arrivée, en parts de sa longueur.
const FLECHE: f32 = 0.12;
const ECART: f32 = 0.03;
/// Traînées d'un rideau, de part et d'autre de son axe, et leur longueur (m).
const TRAINEES: i32 = 5;
const RIDEAU: f32 = 25.0;
/// Longueur d'un rideau à l'écran, au moins (pixels).
const PIXELS_RIDEAU: f32 = 10.0;

/// Eau, ou retardant.
fn couleur(retardant: bool, alpha: f32) -> Color {
    if retardant { Color::srgba(0.78, 0.16, 0.1, alpha) } else { Color::srgba(0.8, 0.9, 0.97, alpha) }
}

/// Point d'un jet en cloche de `depart` à `vers`, à la part `x` (0 à 1) de son chemin.
fn cloche(depart: Vec3, vers: Vec3, x: f32) -> Vec3 {
    depart.lerp(vers, x) + Vec3::Z * (4.0 * FLECHE * depart.distance(vers) * x * (1.0 - x))
}

/// Jet d'une lance à incendie, de `depart` à `vers` ; sa tête en est à la part `part` du chemin.
pub(super) fn jet(gizmos: &mut Gizmos, depart: Vec3, vers: Vec3, part: f32) {
    let travers = (vers - depart).cross(Vec3::Z) * ECART;
    for b in -BRINS..=BRINS {
        let bout = vers + travers * b as f32;
        let alpha = if b == 0 { 0.8 } else { 0.4 };
        let points = (0..=SEGMENTS).map(|k| cloche(depart, bout, part * k as f32 / SEGMENTS as f32));
        gizmos.linestrip(points, couleur(false, alpha));
    }
}

/// Part d'un largage d'eau ou de retardant qui tombe, en `c`, le long de `avant` : des traînées
/// serrées sous l'avion, écartées de `rayon` m de part et d'autre (`cote`) vers le sol. `echelle` :
/// mètres par pixel.
pub(super) fn rideau(
    gizmos: &mut Gizmos,
    c: Vec3,
    (avant, cote): (Vec3, Vec3),
    rayon: f32,
    retardant: bool,
    echelle: f32,
) {
    let longueur = RIDEAU.max(PIXELS_RIDEAU * echelle);
    for k in -TRAINEES..=TRAINEES {
        let e = k as f32 / TRAINEES as f32;
        let queue = c - avant * longueur + cote * (0.3 * e * rayon);
        // Les bords, moins denses, traînent derrière le milieu.
        let tete = c - avant * (0.3 * longueur * e * e) + cote * (e * rayon);
        gizmos.line(queue, tete, couleur(retardant, 0.75 - 0.45 * e.abs()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_jet_en_cloche() {
        let (a, b) = (Vec3::new(0.0, 0.0, 2.0), Vec3::new(40.0, 0.0, 0.0));
        assert_eq!((cloche(a, b, 0.0), cloche(a, b, 1.0)), (a, b));
        let haut = cloche(a, b, 0.5).z;
        assert!((haut - 1.0 - FLECHE * a.distance(b)).abs() < 1e-3, "{haut}");
    }
}
