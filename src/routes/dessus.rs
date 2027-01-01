//! Le dessus des ponts de la carte, en logique pure : sur le pont, une unité se dessine sur son tablier, et pas sur le sol
//! d'en dessous, où il la cacherait. Le serveur ne connaît que des cases, sans hauteur : qui est sous un pont et qui est
//! dessus se devine.

use beta1_common::tile::sections::Bridge;

use super::{ALTITUDE_INCONNUE, DESSUS, Reglages, demi_tablier, metres};

/// Ce qui dépasse encore du bout d'un tablier le touche (m).
const BOUT: f32 = 0.5;
/// Au-delà de cet angle avec l'axe du pont (cosinus, 60°), on le croise.
const CROISE: f32 = 0.5;

/// Le dessus d'un tablier.
#[derive(Debug, Clone, PartialEq)]
pub struct Dessus {
    /// Son axe (m, local à la tile) et son altitude.
    axe: Vec<[f32; 3]>,
    /// Sa demi-largeur, accotement compris (m).
    demi: f32,
    /// Rectangle qui le contient : coin bas, coin haut.
    bornes: [[f32; 2]; 2],
}

impl Dessus {
    fn new(axe: Vec<[f32; 3]>, demi: f32) -> Dessus {
        let bord = |k: usize, sens: f32| sens * axe.iter().map(|p| sens * p[k]).fold(f32::MIN, f32::max) + sens * demi;
        let bornes = [[bord(0, -1.0), bord(1, -1.0)], [bord(0, 1.0), bord(1, 1.0)]];
        Dessus { axe, demi, bornes }
    }

    /// Altitude en `p` (m) et direction de l'axe ; `None` à côté.
    fn en(&self, p: [f32; 2]) -> Option<(f32, [f32; 2])> {
        let [bas, haut] = self.bornes;
        if (0..2).any(|k| p[k] < bas[k] || p[k] > haut[k]) {
            return None;
        }
        let dernier = self.axe.len() - 2;
        let morceaux = self.axe.windows(2).enumerate().filter_map(|(k, w)| {
            let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
            let l = d[0].hypot(d[1]);
            if l <= 0.0 {
                return None;
            }
            let u = d.map(|x| x / l);
            let v = [p[0] - w[0][0], p[1] - w[0][1]];
            let long = v[0] * u[0] + v[1] * u[1];
            if (k == 0 && long < -BOUT) || (k == dernier && long > l + BOUT) {
                return None;
            }
            let t = (long / l).clamp(0.0, 1.0);
            let ecart = (v[0] - d[0] * t).hypot(v[1] - d[1] * t);
            Some((ecart, w[0][2] + (w[1][2] - w[0][2]) * t, u))
        });
        let (ecart, z, u) = morceaux.min_by(|a, b| a.0.total_cmp(&b.0))?;
        (ecart <= self.demi).then_some((z + DESSUS, u))
    }
}

/// Les tabliers dessinés de ces ponts.
pub(super) fn relever(ponts: &[Bridge], reglages: &Reglages) -> Vec<Dessus> {
    let m = &reglages.marquage;
    let connus = ponts.iter().flat_map(|p| &p.decks).filter(|d| d.points.len() >= 2);
    let connus = connus.filter(|d| d.points.iter().all(|q| q[2] > ALTITUDE_INCONNUE));
    connus.map(|d| Dessus::new(d.points.clone(), demi_tablier(d, m) + metres(m.accotement))).collect()
}

/// Altitude (m) du plus haut tablier qui porte ce qui est en `p`, tourné vers `cap` (radians) s'il est connu. Sur une voie
/// qui passe sous le pont (`voie`), qui croise l'axe du pont est dessous.
pub fn porte(ponts: &[Dessus], p: [f32; 2], cap: Option<f32>, voie: impl Fn() -> bool) -> Option<f32> {
    let dessous = |u: [f32; 2]| cap.is_some_and(|c| (c.cos() * u[0] + c.sin() * u[1]).abs() < CROISE) && voie();
    let portent = ponts.iter().filter_map(|d| d.en(p)).filter(|(_, u)| !dessous(*u));
    portent.map(|(z, _)| z).reduce(f32::max)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    #[test]
    fn on_est_sur_le_pont_ou_sur_la_voie_qui_passe_dessous() {
        // Un coude : 40 m vers l'est en montant de 2 m, puis 30 m vers le nord.
        let pont = [Dessus::new(vec![[0.0, 0.0, 10.0], [40.0, 0.0, 12.0], [40.0, 30.0, 12.0]], 3.0)];
        let z = |p, cap, voie: bool| porte(&pont, p, cap, || voie);
        let pres = |a: Option<f32>, b: f32| assert!(a.is_some_and(|a| (a - b - DESSUS).abs() < 1e-3), "{a:?} pour {b}");
        pres(z([20.0, 2.5], None, false), 11.0);
        pres(z([41.0, 20.0], None, false), 12.0);
        pres(z([-0.4, 0.0], None, false), 10.0);
        for a_cote in [[20.0, 3.5], [-1.0, 0.0], [40.0, 31.0], [20.0, 20.0]] {
            assert_eq!(z(a_cote, None, false), None, "{a_cote:?}");
        }
        // Une route passe dessous, du sud au nord : qui la suit est dessous, qui suit le pont est dessus.
        assert_eq!(z([20.0, 0.0], Some(FRAC_PI_2), true), None);
        pres(z([20.0, 0.0], Some(0.1), true), 11.0);
        pres(z([20.0, 0.0], None, true), 11.0);
        // Sans voie dessous, un homme qui regarde par-dessus le garde-corps reste sur le pont.
        pres(z([20.0, 0.0], Some(FRAC_PI_2), false), 11.0);
    }
}
