//! Altitude dessinée des aéronefs (logique pure, testée en natif).
//!
//! Le serveur tient leur hauteur **au-dessus du sol** : c'est elle qui compte pour le jeu
//! (se poser, larguer). Dessiné tel quel, un aéronef recopierait chaque bosse du relief et
//! sautillerait, comme une courbe de latence tracée sans moyenne glissante. Le client le
//! dessine au-dessus d'un **plafond** : le relief le plus haut de sa route des secondes qui
//! viennent, lissé dans le temps, qui monte vite (avant la crête) et redescend lentement
//! (après) ; près du sol, le plafond rejoint le sol sous lui, pour qu'il se pose sur la piste.

use beta1_common::geo::Pos;

/// Anticipation (s) : le relief de sa route des 20 secondes qui viennent.
pub const ANTICIPATION: f32 = 20.0;
/// Route regardée au moins (m) : en stationnaire, un hélicoptère regarde encore devant lui.
pub const DEVANT_MIN: f32 = 300.0;
/// Route regardée au plus (m).
pub const DEVANT_MAX: f32 = 6000.0;
/// Points regardés sur la route, en plus de sa position : tous les 42 m pour un hélicoptère
/// à 50 m/s, tous les 250 m pour un avion de combat (une colline est plus large).
pub const POINTS: usize = 24;
/// Constante de temps (s) du plafond qui monte.
pub const MONTEE: f32 = 1.5;
/// Constante de temps (s) du plafond qui descend.
pub const DESCENTE: f32 = 8.0;
/// Hauteur au-dessus du sol (m) sous laquelle le plafond rejoint le sol : décollage, posé.
pub const RACCORD: f32 = 80.0;

/// Relief le plus haut (altitude, m) sur la route de `pos` au cap `cap` (radians depuis
/// l'est) à `vitesse` m/s, pour les [`ANTICIPATION`] secondes qui viennent ; `-∞` si le
/// relief n'y est pas connu.
pub fn devant(pos: Pos, cap: f32, vitesse: f32, altitude: impl Fn(Pos) -> Option<f32>) -> f32 {
    let longueur = (vitesse * ANTICIPATION).clamp(DEVANT_MIN, DEVANT_MAX);
    let (s, c) = cap.sin_cos();
    (0..=POINTS)
        .filter_map(|i| {
            let d = longueur * i as f32 / POINTS as f32;
            altitude(pos.offset([c * d, s * d]))
        })
        .fold(f32::NEG_INFINITY, f32::max)
}

/// Plafond après `dt` s, vers l'altitude `voulue` : vite en montée, lentement en descente.
pub fn lisser(plafond: f32, voulue: f32, dt: f32) -> f32 {
    let tau = if voulue > plafond { MONTEE } else { DESCENTE };
    plafond + (voulue - plafond) * (1.0 - (-dt.max(0.0) / tau).exp())
}

/// Écart à dessiner au-dessus de sa `hauteur` au sol (m), le sol sous lui à l'altitude
/// `ici` : jamais sous la hauteur reçue du serveur, et nul au sol.
pub fn ecart(plafond: f32, ici: f32, hauteur: f32) -> f32 {
    let t = (hauteur / RACCORD).clamp(0.0, 1.0);
    (plafond - ici).max(0.0) * t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    const O: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    /// Relief en créneaux : 0 m, et une crête de 200 m, large de 100 m, tous les 500 m vers l'est.
    fn scie(p: Pos) -> Option<f32> {
        let x = O.vector_to(p)[0];
        Some(if x.rem_euclid(500.0) < 100.0 && x > 0.0 { 200.0 } else { 0.0 })
    }

    #[test]
    fn il_vole_au_dessus_des_cretes_sans_sautiller() {
        // Un hélicoptère à 50 m/s vers l'est, 150 m au-dessus du sol, à 60 images par seconde.
        let (v, h, dt) = (50.0, 150.0, 1.0 / 60.0);
        let mut plafond = devant(O, 0.0, v, scie);
        let mut altitudes = Vec::new();
        for i in 0..(60 * 30) {
            let p = O.offset([v * i as f32 * dt, 0.0]);
            let ici = scie(p).unwrap_or(0.0);
            plafond = lisser(plafond, devant(p, 0.0, v, scie).max(ici), dt);
            altitudes.push(ici + h + ecart(plafond, ici, h));
        }
        // Au-dessus des crêtes, toujours ; et sans les à-coups de 200 m du sol sous lui.
        assert!(altitudes.iter().all(|&z| z >= 150.0));
        let saut = altitudes.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(saut < 1.0, "saut de {saut} m d'une image à l'autre");
        // La crête est toujours devant : il se tient au-dessus d'elle.
        assert!(altitudes[60 * 25..].iter().all(|&z| (z - 350.0).abs() < 1.0), "{:?}", &altitudes[60 * 25..][..5]);
    }

    #[test]
    fn la_crete_passee_il_redescend_doucement() {
        let mut plafond = 200.0;
        let mut avant = plafond;
        for _ in 0..60 {
            plafond = lisser(plafond, 0.0, 1.0 / 60.0);
            assert!(plafond < avant && avant - plafond < 0.5);
            avant = plafond;
        }
        // Plus vite en montée qu'en descente.
        assert!(lisser(0.0, 100.0, 1.0) > 100.0 - lisser(100.0, 0.0, 1.0));
    }

    #[test]
    fn au_sol_il_est_sur_la_piste() {
        assert_eq!(ecart(300.0, 100.0, 0.0), 0.0);
        assert!((ecart(300.0, 100.0, RACCORD) - 200.0).abs() < 1e-4);
        assert!(ecart(300.0, 100.0, RACCORD / 2.0) > 0.0 && ecart(300.0, 100.0, RACCORD / 2.0) < 200.0);
        // Jamais sous la hauteur reçue du serveur.
        assert_eq!(ecart(50.0, 100.0, 500.0), 0.0);
    }

    #[test]
    fn route_regardee_selon_la_vitesse() {
        // Une crête à 1 km : vue d'un avion à 100 m/s (2 km devant lui), pas d'un hélicoptère
        // en stationnaire (300 m devant lui).
        let crete = |p: Pos| Some(if (O.vector_to(p)[0] - 1000.0).abs() < 60.0 { 90.0 } else { 0.0 });
        assert_eq!(devant(O, 0.0, 100.0, crete), 90.0);
        assert_eq!(devant(O, 0.0, 0.0, crete), 0.0);
        // Vers l'ouest, elle est derrière.
        assert_eq!(devant(O, std::f32::consts::PI, 100.0, crete), 0.0);
        assert_eq!(devant(O, 0.0, 100.0, |_| None), f32::NEG_INFINITY);
    }
}
