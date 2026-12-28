//! Vol dessiné des aéronefs (logique pure, testée en natif) : l'altitude, le cap et l'allure.
//!
//! Le serveur tient leur hauteur **au-dessus du sol** : c'est elle qui compte pour le jeu
//! (se poser, larguer). Dessiné tel quel, un aéronef recopierait chaque bosse du relief et
//! sautillerait, comme une courbe de latence tracée sans moyenne glissante. Le client le
//! dessine au-dessus d'un **plafond** ([`Plafond`]) : une altitude de référence qui passe au-dessus du relief de sa route
//! des secondes qui viennent ([`montee`]) et ne change de vitesse que peu à peu : elle monte avant la crête, redescend
//! doucement après. Près du sol, le plafond rejoint le sol sous lui ([`ecart`]), pour qu'il se pose sur la piste.
//!
//! Le cap arrive au 256e de tour, et tout arrive dix fois par seconde : un [`Suiveur`] en tire un cap, une vitesse, un
//! taux de virage et une accélération sans marches, dont l'assiette se déduit ([`crate::vehicules`]).

use beta1_common::geo::Pos;

/// Anticipation (s) : le relief de sa route des 20 secondes qui viennent.
pub const ANTICIPATION: f32 = 20.0;
/// Route regardée au moins (m) : en stationnaire, un hélicoptère voit encore le talus devant lui.
pub const DEVANT_MIN: f32 = 60.0;
/// Route regardée au plus (m).
pub const DEVANT_MAX: f32 = 6000.0;
/// Points regardés sur la route, en plus de sa position : de plus en plus espacés, tous les 2 m sous un hélicoptère, tous
/// les 500 m au plus loin devant un avion de combat (une montagne est plus large).
pub const POINTS: usize = 24;
/// Il est à la hauteur d'une crête ce temps (s) avant elle.
const AVANCE: f32 = 2.0;
/// Temps (s) qu'il met au moins à rejoindre l'altitude d'un point.
const AU_PLUS_VITE: f32 = 3.0;
/// Vitesse verticale du plafond au plus (m/s) : montée, descente.
const MONTE: f32 = 60.0;
const DESCEND: f32 = 12.0;
/// Constante de temps (s) de sa vitesse verticale.
const SOUPLESSE: f32 = 0.9;
/// Hauteur au-dessus du sol (m) sous laquelle le plafond rejoint le sol : décollage, posé.
pub const RACCORD: f32 = 80.0;
/// Près du sol, il suit le sol moyen dans un rayon de cette part de sa hauteur, pas chaque bosse.
const ASSISE: f32 = 0.8;

/// Altitude de référence d'un aéronef, et sa vitesse verticale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plafond {
    pub altitude: f32,
    pub vz: f32,
}

impl Plafond {
    /// Au repos à cette altitude (m).
    pub fn a(altitude: f32) -> Plafond {
        Plafond { altitude, vz: 0.0 }
    }

    /// Après `dt` s, vers la vitesse verticale `voulue` (m/s), sans à-coup.
    pub fn avancer(&mut self, voulue: f32, dt: f32) {
        let dt = dt.max(0.0);
        self.vz += (voulue.clamp(-DESCEND, MONTE) - self.vz) * (1.0 - (-dt / SOUPLESSE).exp());
        self.altitude += self.vz * dt;
    }

    /// Vitesse verticale (m/s) qui rejoint l'`altitude` dans `delai` s.
    pub fn vers(&self, altitude: f32, delai: f32) -> f32 {
        (altitude - self.altitude) / (delai - AVANCE).max(AU_PLUS_VITE)
    }
}

/// Points de la route de `pos` au cap `cap` (radians depuis l'est) à `vitesse` m/s, pour les [`ANTICIPATION`] secondes qui
/// viennent, et dans combien de temps il y est (s).
fn route(pos: Pos, cap: f32, vitesse: f32) -> impl Iterator<Item = (Pos, f32)> {
    let longueur = (vitesse * ANTICIPATION).clamp(DEVANT_MIN, DEVANT_MAX);
    let (s, c) = cap.sin_cos();
    (0..=POINTS).map(move |i| {
        let part = (i as f32 / POINTS as f32).powi(2);
        (pos.offset([c * longueur * part, s * longueur * part]), ANTICIPATION * part)
    })
}

/// Le plus haut du relief connu sur sa route (m).
pub fn au_dessus(pos: Pos, cap: f32, vitesse: f32, altitude: impl Fn(Pos) -> Option<f32>) -> Option<f32> {
    route(pos, cap, vitesse).filter_map(|(p, _)| altitude(p)).reduce(f32::max)
}

/// Vitesse verticale (m/s) du plafond `z` pour passer au-dessus du relief de cette route ; `None` s'il n'est pas connu.
pub fn montee(z: &Plafond, pos: Pos, cap: f32, vitesse: f32, altitude: impl Fn(Pos) -> Option<f32>) -> Option<f32> {
    route(pos, cap, vitesse).filter_map(|(p, delai)| Some(z.vers(altitude(p)?, delai))).reduce(f32::max)
}

/// Altitude moyenne (m) du sol sous un aéronef à `hauteur` m : sur un disque, d'autant plus large qu'il est haut ; `ici` :
/// l'altitude du sol en `pos`.
pub fn assise(pos: Pos, hauteur: f32, ici: f32, altitude: impl Fn(Pos) -> Option<f32>) -> f32 {
    let rayon = hauteur * ASSISE;
    if rayon < 1.0 || hauteur >= RACCORD {
        return ici;
    }
    let autour = [(1.0, 0.0), (0.5, 0.866), (-0.5, 0.866), (-1.0, 0.0), (-0.5, -0.866), (0.5, -0.866)];
    let points = [0.5, 1.0].into_iter().flat_map(|r| autour.map(|(x, y)| [x * r * rayon, y * r * rayon]));
    let (somme, n) = points.filter_map(|d| altitude(pos.offset(d))).fold((ici, 1.0), |(s, n), z| (s + z, n + 1.0));
    somme / n
}

/// Part du plafond dans l'altitude d'un aéronef à `hauteur` m du sol : 0 au sol, 1 au-dessus de [`RACCORD`].
pub fn raccord(hauteur: f32) -> f32 {
    let t = (hauteur / RACCORD).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Écart à dessiner au-dessus de sa `hauteur` au sol (m) : `ici`, l'altitude du sol sous lui ; `assise`, celle du sol
/// alentour. Nul au sol ; au-dessus d'une crête que le plafond n'a pas fini de rejoindre, il la rase sans remonter d'un
/// coup, à la moitié de sa hauteur au moins.
pub fn ecart(plafond: f32, (ici, assise): (f32, f32), hauteur: f32) -> f32 {
    let t = raccord(hauteur);
    (assise + (plafond - assise) * t - ici).max(-0.5 * hauteur)
}

/// Suit une valeur reçue par marches, sans à-coup ni dépassement, et en donne le taux de variation.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Suiveur {
    pub valeur: f32,
    /// Par seconde.
    pub taux: f32,
}

impl Suiveur {
    /// Après `dt` s, `ecart` étant ce qui le sépare de la valeur reçue ; `vivacite` (rad/s) : il en est à la moitié
    /// en 1,7 / `vivacite` s.
    pub fn avancer(&mut self, ecart: f32, vivacite: f32, dt: f32) {
        // Amortissement critique, solution exacte : stable quelle que soit la durée de l'image.
        let dt = dt.max(0.0);
        let (e, k) = (-ecart, (-vivacite * dt).exp());
        let a = self.taux + vivacite * e;
        self.valeur += ecart + (e + a * dt) * k;
        self.taux = (self.taux - vivacite * a * dt) * k;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    const O: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };
    const DT: f32 = 1.0 / 60.0;

    /// Relief : une crête de 200 m, en pente de 400 m de part et d'autre, tous les 3 km vers l'est.
    fn cretes(p: Pos) -> Option<f32> {
        let x = (O.vector_to(p)[0] - 1500.0).rem_euclid(3000.0) - 1500.0;
        Some((200.0 * (1.0 - x.abs() / 400.0)).max(0.0))
    }

    /// Altitudes dessinées à 60 images par seconde, en ligne droite vers l'est à `v` m/s et `h` m du sol.
    fn voler(v: f32, h: f32, secondes: usize, relief: fn(Pos) -> Option<f32>) -> Vec<(f32, f32)> {
        let mut plafond = Plafond::a(relief(O).unwrap());
        (0..60 * secondes)
            .map(|i| {
                let p = O.offset([v * i as f32 * DT, 0.0]);
                let ici = relief(p).unwrap();
                plafond.avancer(montee(&plafond, p, 0.0, v, relief).unwrap(), DT);
                (ici, ici + h + ecart(plafond.altitude, (ici, assise(p, h, ici, relief)), h))
            })
            .collect()
    }

    #[test]
    fn il_franchit_les_cretes_sans_a_coup() {
        for (v, h) in [(70.0, 150.0), (230.0, 300.0)] {
            let vol = voler(v, h, 120, cretes);
            let vz: Vec<f32> = vol.windows(2).map(|w| (w[1].1 - w[0].1) / DT).collect();
            // Ni saut, ni secousse : ce que ressent l'équipage reste sous un g.
            let secousse = vz.windows(2).map(|w| ((w[1] - w[0]) / DT).abs()).fold(0.0, f32::max);
            assert!(secousse < 9.8, "à {v} m/s : {secousse} m/s²");
            // Toujours bien au-dessus du sol.
            let garde = vol.iter().map(|(sol, z)| z - sol).fold(f32::INFINITY, f32::min);
            assert!(garde > 0.6 * h, "à {v} m/s : à {garde} m du sol");
        }
    }

    #[test]
    fn la_crete_passee_il_redescend_doucement() {
        let plat = |_: Pos| Some(0.0);
        let mut plafond = Plafond::a(200.0);
        let mut avant = plafond;
        for _ in 0..60 * 60 {
            plafond.avancer(montee(&plafond, O, 0.0, 70.0, plat).unwrap(), DT);
            assert!(plafond.altitude <= avant.altitude && plafond.vz >= -DESCEND);
            avant = plafond;
        }
        assert!(plafond.altitude < 10.0, "{plafond:?}");
    }

    #[test]
    fn pres_du_sol_il_ne_suit_pas_chaque_bosse() {
        // Des fossés de 2 m tous les 6 m, survolés à 40 m : on ne les voit pas dans son vol.
        let fosses = |p: Pos| Some(if O.vector_to(p)[0].rem_euclid(6.0) < 2.0 { -2.0 } else { 0.0 });
        let z: Vec<f32> = voler(20.0, 40.0, 10, fosses).iter().map(|x| x.1).collect();
        let (bas, haut) = z.iter().fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(*z), b.max(*z)));
        assert!(haut - bas < 1.5, "de {bas} à {haut} m");
        // Posé, il touche le sol.
        assert_eq!(assise(O, 0.0, 12.0, fosses), 12.0);
        assert_eq!(ecart(300.0, (100.0, 100.0), 0.0), 0.0);
        assert!((ecart(300.0, (100.0, 90.0), RACCORD) - 200.0).abs() < 1e-3);
        assert!(ecart(50.0, (100.0, 100.0), 500.0) == -50.0 && ecart(0.0, (100.0, 100.0), 100.0) == -50.0);
    }

    #[test]
    fn route_regardee_selon_la_vitesse() {
        // Une crête à 1 km : vue d'un avion à 100 m/s (2 km devant lui), pas d'un hélicoptère en stationnaire.
        let crete = |p: Pos| Some(if (O.vector_to(p)[0] - 1000.0).abs() < 80.0 { 90.0 } else { 0.0 });
        let z = Plafond::a(0.0);
        assert!(montee(&z, O, 0.0, 100.0, crete).unwrap() > 5.0);
        assert_eq!(montee(&z, O, 0.0, 0.0, crete), Some(0.0));
        // Vers l'ouest, elle est derrière.
        assert_eq!(montee(&z, O, std::f32::consts::PI, 100.0, crete), Some(0.0));
        assert_eq!(montee(&z, O, 0.0, 100.0, |_| None), None);
    }

    #[test]
    fn un_cap_recu_par_marches_tourne_regulierement() {
        // 3 degrés par seconde, reçus au 256e de tour.
        let (taux, pas) = (3f32.to_radians(), std::f32::consts::TAU / 256.0);
        let mut s = Suiveur::default();
        let mut taux_vus = Vec::new();
        for i in 0..60 * 20 {
            let recu = (taux * i as f32 * DT / pas).round() * pas;
            s.avancer(recu - s.valeur, 3.0, DT);
            taux_vus.push(s.taux);
        }
        let etabli = &taux_vus[60 * 5..];
        assert!(etabli.iter().all(|t| (t - taux).abs() < 0.25 * taux), "{etabli:?}");
        // Un échelon : sans dépassement, et le même quelle que soit la durée des images.
        let echelon = |dt: f32, n: usize| {
            let mut s = Suiveur::default();
            for _ in 0..n {
                s.avancer(1.0 - s.valeur, 6.0, dt);
                assert!((0.0..=1.0).contains(&s.valeur), "{s:?}");
            }
            s.valeur
        };
        assert!((echelon(DT, 30) - echelon(0.25, 2)).abs() < 1e-3);
    }
}
