//! Traits lisibles sur tout sol (C-08) : trajets, circuits, axes et portées se tracent en couleur claire, qui se perd sur le
//! sable, la neige ou un toit d'ardoise clair. Chacun est donc doublé, d'un seul côté, d'un liseré sombre : l'un des deux
//! tranche toujours sur le fond, sans rien demander à la couleur.

use bevy::prelude::*;

use crate::accessibilite;
use crate::charte::{ENCRE, PAPIER};
use crate::vue::Vue;

/// Écart du liseré au trait (pixels) : la largeur d'un trait, pour qu'ils se touchent.
const ECART: f32 = 2.0;
/// Opacité du liseré, pour un trait opaque.
const OPACITE: f32 = 0.7;

/// Couleur du trait d'une unité vers son but : discret, sauf en contraste élevé.
pub fn vers_but() -> Color {
    PAPIER.with_alpha(if accessibilite::contraste() { 1.0 } else { 0.5 })
}

/// Trait de `a` à `b`, et son liseré.
pub fn trait_(gizmos: &mut Gizmos, v: &Vue, a: Vec3, b: Vec3, couleur: Color) {
    gizmos.line(a, b, couleur);
    border(gizmos, v, a, b, couleur);
}

/// Trait qui passe par tous les `points`, et son liseré.
pub fn suite(gizmos: &mut Gizmos, v: &Vue, points: impl IntoIterator<Item = Vec3>, couleur: Color) {
    let points: Vec<Vec3> = points.into_iter().collect();
    for w in points.windows(2) {
        border(gizmos, v, w[0], w[1], couleur);
    }
    gizmos.linestrip(points, couleur);
}

fn border(gizmos: &mut Gizmos, v: &Vue, a: Vec3, b: Vec3, couleur: Color) {
    let d = ecart(a, b) * ECART * v.echelle;
    gizmos.line(a + d, b + d, ENCRE.with_alpha(OPACITE * couleur.alpha()));
}

/// Vers où s'écarte le liseré du trait de `a` à `b` : à sa droite vu du ciel, toujours du même côté d'une ligne qui tourne ;
/// et vers le bas, pour un trait qui monte ou qu'on voit au ras du sol.
fn ecart(a: Vec3, b: Vec3) -> Vec3 {
    let d = (b - a).truncate();
    Vec2::new(d.y, -d.x).normalize_or_zero().extend(-0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_lisere_reste_du_meme_cote() {
        // Vers le nord, il est à l'est ; vers le sud, à l'ouest ; toujours sous le trait.
        let (o, n) = (Vec3::ZERO, Vec3::new(0.0, 30.0, 2.0));
        assert_eq!(ecart(o, n), Vec3::new(1.0, 0.0, -0.5));
        assert_eq!(ecart(n, o), Vec3::new(-1.0, 0.0, -0.5));
        // D'un cercle parcouru dans le sens direct, il fait le tour par dehors.
        for k in 0..8 {
            let p = |k: usize| Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4).extend(0.0);
            assert!(ecart(p(k), p(k + 1)).dot(p(k) + p(k + 1)) > 0.0);
        }
        // Un trait vertical n'a pas de côté.
        assert_eq!(ecart(o, Vec3::Z), Vec3::new(0.0, 0.0, -0.5));
    }
}
