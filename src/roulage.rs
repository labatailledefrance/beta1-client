//! Comment roule un véhicule (E-01) : sa caisse épouse le sol sous ses roues, plonge au freinage et penche en virage ;
//! ses roues tournent de ce qu'il a avancé, et braquent. Logique pure, une image à la fois : [`crate::app`] lui donne la
//! position dessinée et le sol, [`crate::roues`] en tire les pièces mobiles.

use bevy::math::Quat;

use beta1_common::geo::Pos;

use crate::extrapolation::{Mouvement, VITESSE_MAX};

/// Part de la longueur et de la largeur d'un véhicule qu'il y a entre ses roues.
const EMPATTEMENT: f32 = 0.62;
const VOIE: f32 = 0.84;
/// Un dénivelé plus raide que cela (m par m) sous une roue est un bord (quai, mur, tablier) : elle n'y est pas.
const BORD: f32 = 0.8;
/// Constante de temps du lissage de l'assiette (s) : assez court pour qu'aucune roue ne s'enterre à pleine vitesse.
const LISSAGE: f32 = 0.13;
/// Constantes de temps de la vitesse et du braquage (s) : les états arrivent à 10 Hz.
const LISSAGE_VITESSE: f32 = 0.3;
const LISSAGE_BRAQUAGE: f32 = 0.25;
/// Pulsation (rad/s) et amortissement de la caisse sur ses ressorts.
const PULSATION: f32 = 7.0;
const AMORTI: f32 = 0.45;
/// Tangage par m/s² d'accélération, roulis par m/s² en virage (rad), et au plus.
const PLONGE: f32 = 0.006;
const PLONGE_MAX: f32 = 0.026;
const PENCHE: f32 = 0.009;
const PENCHE_MAX: f32 = 0.04;
/// Une moto se couche dans le virage, de cet angle au plus (rad) ; un véhicule moins large que cela (m) en est une.
const COUCHE_MAX: f32 = 0.6;
const DEUX_ROUES: f32 = 1.0;
/// Courbure au plus d'un virage (1/m), et vitesse (m/s) sous laquelle les roues gardent leur braquage.
const COURBURE_MAX: f32 = 0.2;
const LENT: f32 = 0.4;
/// Au plus d'une image à l'autre (m) : une chenille dont les maillons défilent plus vite semblerait reculer.
const DEFILE_MAX: f64 = 0.05;
/// Pesanteur (m/s²).
const G: f32 = 9.81;

/// Longueur et largeur (m) d'un véhicule.
pub type Gabarit = [f32; 2];

/// Où sont ses quatre roues autour de son centre (m : vers l'avant, vers la gauche) : avant gauche, avant droite, arrière
/// gauche, arrière droite.
fn roues([longueur, largeur]: Gabarit) -> [[f32; 2]; 4] {
    let (x, y) = (longueur * EMPATTEMENT * 0.5, largeur * VOIE * 0.5);
    [[x, y], [x, -y], [-x, y], [-x, -y]]
}

/// Altitudes du sol (m) sous le centre d'un véhicule tourné vers `cap`, et sous ses quatre roues ; `sol` : celle d'un
/// point à tant de mètres vers l'est et le nord du centre. `None` : le sol n'est pas connu.
pub fn appuis(g: Gabarit, cap: f32, sol: impl Fn([f32; 2]) -> Option<f32>) -> Option<(f32, [f32; 4])> {
    let (sin, cos) = cap.sin_cos();
    let centre = sol([0.0, 0.0])?;
    let sous = |[x, y]: [f32; 2]| {
        let h = sol([x * cos - y * sin, x * sin + y * cos])?;
        ((h - centre).abs() <= BORD * x.hypot(y)).then_some(h)
    };
    Some((centre, roues(g).map(|r| sous(r).unwrap_or(centre))))
}

/// Comment un véhicule se tient à cette image, et de combien ses roues ont tourné.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Roulage {
    /// Tangage (rad, positif nez haut) et roulis (rad, positif côté gauche bas) du sol sous ses roues.
    pub pente: [f32; 2],
    /// Les mêmes, de sa caisse sur ses ressorts, en plus.
    pub ressorts: [f32; 2],
    /// Hauteur de sa caisse au-dessus du sol sous son centre (m) ; négative au sommet d'une bosse.
    pub releve: f32,
    /// Gauchissement du sol (m) : de combien la roue avant gauche et l'arrière droite sont au-dessus de sa pente, et les
    /// deux autres au-dessous.
    pub gauchi: f32,
    /// Chemin parcouru (m), marche arrière déduite, et ce dont il a tourné (rad).
    pub avance: f64,
    pub tour: f64,
    /// Chemin de ses chenilles (m) : le même, moins vite que l'œil ne le suit.
    pub defile: f64,
    /// Courbure de son virage (1/m, positive vers la gauche).
    pub courbure: f32,
}

impl Roulage {
    /// À l'arrêt sur ce sol.
    pub fn pose(g: Gabarit, centre: f32, coins: [f32; 4]) -> Roulage {
        let [ag, ad, rg, rd] = coins;
        let [[x, y], ..] = roues(g);
        let tangage = ((ag + ad - rg - rd) * 0.5).atan2(2.0 * x);
        let roulis = ((ad + rd - ag - rg) * 0.5).atan2(2.0 * y);
        let releve = (ag + ad + rg + rd) * 0.25 - centre;
        Roulage { pente: [tangage, roulis], releve, gauchi: (ag - ad - rg + rd) * 0.25, ..Roulage::default() }
    }

    /// Orientation de la caisse au cap `cap` (+X avant, +Y gauche).
    pub fn rotation(&self, cap: f32) -> Quat {
        let ([t, r], [dt, dr]) = (self.pente, self.ressorts);
        Quat::from_rotation_z(cap) * Quat::from_rotation_y(-t - dt) * Quat::from_rotation_x(-r - dr)
    }

    /// Son inclinaison, dans le repère du rendu, à ajouter au cap `cap`.
    pub fn penche(&self, cap: f32) -> Quat {
        self.rotation(cap) * Quat::from_rotation_z(-cap)
    }

    /// De combien a tourné une roue de `rayon` m, à `y` m à gauche de l'axe (rad) : en virage, celle du dehors fait plus
    /// de chemin.
    pub fn angle(&self, y: f32, rayon: f32) -> f32 {
        let chemin = self.avance - self.tour * f64::from(y);
        (chemin / f64::from(rayon)).rem_euclid(std::f64::consts::TAU) as f32
    }
}

/// Un véhicule suivi d'une image à l'autre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Suivi {
    pub roulage: Roulage,
    pos: Pos,
    cap: f32,
    /// Altitude de sa caisse (m), lissée le long de la pente.
    altitude: f32,
    /// Vitesse (m/s, négative en marche arrière), lissée, et sens de la marche.
    vitesse: f32,
    sens: f32,
    /// Vitesse des ressorts (rad/s).
    vifs: [f32; 2],
}

/// Ce qu'on sait d'un véhicule à cette image.
#[derive(Debug, Clone, Copy)]
pub struct Etape {
    pub pos: Pos,
    pub cap: f32,
    pub mouvement: Mouvement,
    /// Altitudes sous son centre et sous ses roues ([`appuis`]).
    pub sol: (f32, [f32; 4]),
    /// Porté par un autre : ses roues ne tournent pas.
    pub porte: bool,
}

/// Part du chemin faite en `dt` s par un filtre de constante de temps `tau`.
fn part(dt: f32, tau: f32) -> f32 {
    1.0 - (-dt / tau).exp()
}

impl Suivi {
    pub fn new(g: Gabarit, e: &Etape) -> Suivi {
        let roulage = Roulage::pose(g, e.sol.0, e.sol.1);
        let altitude = e.sol.0 + roulage.releve;
        Suivi { roulage, pos: e.pos, cap: e.cap, altitude, vitesse: 0.0, sens: 1.0, vifs: [0.0; 2] }
    }

    /// L'image suivante, `dt` s plus tard. Un bond trop grand n'est pas un déplacement : il repart de là, posé.
    pub fn avancer(&mut self, g: Gabarit, e: &Etape, dt: f32) {
        let [dx, dy] = self.pos.vector_to(e.pos);
        if dx.hypot(dy) > VITESSE_MAX * 2.0 * dt + 1.0 {
            let Roulage { avance, tour, defile, .. } = self.roulage;
            *self = Suivi::new(g, e);
            self.roulage = Roulage { avance, tour, defile, ..self.roulage };
            return;
        }
        if dt <= 0.0 {
            return;
        }
        let (sin, cos) = e.cap.sin_cos();
        let avance = dx * cos + dy * sin;
        if avance.abs() > 1e-4 {
            self.sens = avance.signum();
        }
        let demi_tour = std::f32::consts::PI;
        let tour = (e.cap - self.cap + demi_tour).rem_euclid(2.0 * demi_tour) - demi_tour;
        (self.pos, self.cap) = (e.pos, e.cap);
        let r = &mut self.roulage;
        if !e.porte {
            r.avance += f64::from(avance);
            r.tour += f64::from(tour);
            r.defile += f64::from(avance).clamp(-DEFILE_MAX, DEFILE_MAX);
        }
        // L'assiette du sol, et l'altitude qui suit la pente sans retard.
        let voulu = Roulage::pose(g, e.sol.0, e.sol.1);
        let k = part(dt, LISSAGE);
        self.altitude += r.pente[0].tan() * avance;
        self.altitude += (e.sol.0 + voulu.releve - self.altitude) * k;
        r.releve = self.altitude - e.sol.0;
        r.gauchi += (voulu.gauchi - r.gauchi) * k;
        for (a, b) in r.pente.iter_mut().zip(voulu.pente) {
            *a += (b - *a) * k;
        }
        self.balancer(g, e.mouvement, dt);
    }

    /// La caisse sur ses ressorts, et le braquage.
    fn balancer(&mut self, g: Gabarit, m: Mouvement, dt: f32) {
        let avant = self.vitesse;
        self.vitesse += (m.vitesse * self.sens - avant) * part(dt, LISSAGE_VITESSE);
        let (accelere, tourne) = ((self.vitesse - avant) / dt, self.vitesse * m.virage);
        let roulis = if g[1] < DEUX_ROUES {
            (tourne / G).atan().clamp(-COUCHE_MAX, COUCHE_MAX)
        } else {
            (-tourne * PENCHE).clamp(-PENCHE_MAX, PENCHE_MAX)
        };
        let voulus = [(accelere * PLONGE).clamp(-PLONGE_MAX, PLONGE_MAX), roulis];
        let r = &mut self.roulage;
        // Par petits pas : une image longue ne fait pas diverger le ressort.
        let dt_court = dt.min(0.25);
        let pas = (dt_court / 0.02).ceil().max(1.0);
        let h = dt_court / pas;
        for _ in 0..pas as usize {
            for ((x, v), but) in r.ressorts.iter_mut().zip(&mut self.vifs).zip(voulus) {
                *v += (PULSATION * PULSATION * (but - *x) - 2.0 * AMORTI * PULSATION * *v) * h;
                *x += *v * h;
            }
        }
        if m.vitesse > LENT {
            let voulue = (m.virage / (m.vitesse * self.sens)).clamp(-COURBURE_MAX, COURBURE_MAX);
            r.courbure += (voulue - r.courbure) * part(dt, LISSAGE_BRAQUAGE);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::*;
    use crate::commandement::tests::BREST;

    const CAMION: Gabarit = [8.0, 2.5];
    const DT: f32 = 1.0 / 60.0;

    fn mouvement(vitesse: f32, virage: f32) -> Mouvement {
        Mouvement { vitesse, virage, ..Mouvement::default() }
    }

    /// Un camion qui part de Brest au cap `cap`, sur le sol `sol` (m à l'est et au nord de Brest), pendant `n` s à la vitesse
    /// `v` (m/s, négative en marche arrière) ; ce qu'il devient, et son relevé à chaque image.
    fn rouler(cap: f32, v: f32, virage: f32, n: f32, sol: impl Fn([f32; 2]) -> f32) -> (Suivi, Vec<Roulage>) {
        let etape = |x: f32, cap: f32| {
            let ici = [x * cap.cos(), x * cap.sin()];
            Etape {
                pos: BREST.offset(ici),
                cap,
                mouvement: mouvement(v.abs(), virage),
                sol: appuis(CAMION, cap, |[a, b]| Some(sol([ici[0] + a, ici[1] + b]))).unwrap(),
                porte: false,
            }
        };
        let mut s = Suivi::new(CAMION, &etape(0.0, cap));
        let mut releves = Vec::new();
        for k in 1..=(n / DT).round() as usize {
            s.avancer(CAMION, &etape(v * DT * k as f32, cap), DT);
            releves.push(s.roulage);
        }
        (s, releves)
    }

    #[test]
    fn il_epouse_la_pente_a_l_arret_comme_en_marche() {
        // Le sol monte de 20 % vers l'est.
        let cote = |[x, _]: [f32; 2]| 0.2 * x;
        for v in [0.0, 12.0, -3.0] {
            let (s, _) = rouler(0.0, v, 0.0, 3.0, cote);
            assert!((s.roulage.pente[0] - 0.2f32.atan()).abs() < 1e-3, "{v} m/s : {:?}", s.roulage);
            assert!(s.roulage.pente[1].abs() < 1e-3 && s.roulage.releve.abs() < 0.01, "{v} m/s : {:?}", s.roulage);
            assert!((s.roulage.rotation(0.0) * Vec3::X).z > 0.19, "le nez monte");
        }
        // Vers le nord, à flanc : son côté gauche est en bas.
        let (s, _) = rouler(std::f32::consts::FRAC_PI_2, 5.0, 0.0, 2.0, cote);
        assert!((s.roulage.pente[1] - 0.2f32.atan()).abs() < 1e-3, "{:?}", s.roulage);
        assert!((s.roulage.rotation(std::f32::consts::FRAC_PI_2) * Vec3::Y).z < -0.19);
    }

    #[test]
    fn ni_tremblement_a_l_arret_ni_saut_sur_un_sol_bossele() {
        let bosses = |[x, y]: [f32; 2]| 0.15 * (x * 0.9).sin() + 0.1 * (y * 1.3).cos();
        let (_, arret) = rouler(0.7, 0.0, 0.0, 1.0, bosses);
        assert!(arret.windows(2).all(|w| w[0] == w[1]), "immobile");
        let (_, marche) = rouler(0.7, 15.0, 0.0, 4.0, bosses);
        let saut = marche.windows(2).map(|w| (w[1].pente[0] - w[0].pente[0]).abs()).fold(0.0, f32::max);
        assert!(saut < 0.02, "{saut} rad d'une image à l'autre");
        let ecart = marche.iter().map(|r| r.releve.abs()).fold(0.0, f32::max);
        assert!(ecart < 0.3, "{ecart} m au-dessus ou au-dessous du sol");
    }

    #[test]
    fn un_quai_n_est_pas_une_pente() {
        // La mer, 6 m plus bas, à 1 m devant ses roues arrière.
        let quai = |[x, _]: [f32; 2]| Some(if x > 1.0 { -6.0 } else { 0.0 });
        let (centre, coins) = appuis(CAMION, 0.0, quai).unwrap();
        assert_eq!((centre, coins), (0.0, [0.0; 4]));
        assert_eq!(appuis(CAMION, 0.0, |_| None), None);
    }

    #[test]
    fn les_roues_tournent_du_chemin_parcouru() {
        let plat = |_: [f32; 2]| 0.0;
        let (s, _) = rouler(1.0, 10.0, 0.0, 2.0, plat);
        assert!((s.roulage.avance - 20.0).abs() < 0.05, "{:?}", s.roulage);
        // Une roue de 50 cm : 40 rad.
        assert!((s.roulage.angle(0.0, 0.5) - 40f32.rem_euclid(std::f32::consts::TAU)).abs() < 0.1);
        let (s, _) = rouler(1.0, -4.0, 0.0, 2.0, plat);
        assert!((s.roulage.avance + 8.0).abs() < 0.05, "en marche arrière : {:?}", s.roulage);
        // À gauche de l'axe d'un véhicule qui a tourné vers la gauche : moins de chemin.
        let r = Roulage { avance: 1.0, tour: 0.5, ..Roulage::default() };
        assert!((r.angle(1.0, 1.0) - 0.5).abs() < 1e-6 && (r.angle(-1.0, 1.0) - 1.5).abs() < 1e-6);
    }

    #[test]
    fn la_caisse_plonge_au_freinage_et_penche_en_virage() {
        let e = |v: f32, virage: f32| Etape {
            pos: BREST,
            cap: 0.0,
            mouvement: mouvement(v, virage),
            sol: (0.0, [0.0; 4]),
            porte: false,
        };
        let pendant = |s: &mut Suivi, g: Gabarit, etape: Etape, n: f32| {
            for _ in 0..(n / DT) as usize {
                s.avancer(g, &etape, DT);
            }
            s.roulage.ressorts
        };
        let mut s = Suivi::new(CAMION, &e(0.0, 0.0));
        assert!(pendant(&mut s, CAMION, e(12.0, 0.0), 0.3)[0] > 0.005, "il se cabre");
        assert!(pendant(&mut s, CAMION, e(12.0, 0.0), 5.0)[0].abs() < 1e-3, "puis plus rien");
        assert!(pendant(&mut s, CAMION, e(0.0, 0.0), 0.3)[0] < -0.005, "il plonge");
        // Vers la gauche : la caisse penche à droite, une moto se couche à gauche.
        let mut s = Suivi::new(CAMION, &e(0.0, 0.0));
        let [_, roulis] = pendant(&mut s, CAMION, e(12.0, 0.3), 4.0);
        assert!(roulis < -0.02 && roulis > -PENCHE_MAX - 1e-3, "{roulis}");
        assert!(s.roulage.courbure > 0.02, "{:?}", s.roulage);
        let moto = [2.2, 0.9];
        let mut s = Suivi::new(moto, &e(0.0, 0.0));
        let [_, roulis] = pendant(&mut s, moto, e(12.0, 0.3), 4.0);
        assert!((roulis - (12.0f32 * 0.3 / G).atan()).abs() < 0.02, "{roulis}");
    }

    #[test]
    fn un_bond_n_est_pas_un_deplacement() {
        let e = |x: f32, h: f32| Etape {
            pos: BREST.offset([x, 0.0]),
            cap: 0.0,
            mouvement: Mouvement::default(),
            sol: (h, [h + 0.4, h + 0.4, h, h]),
            porte: false,
        };
        let mut s = Suivi::new(CAMION, &e(0.0, 0.0));
        s.avancer(CAMION, &e(500.0, 80.0), DT);
        assert_eq!(s.roulage.avance, 0.0);
        // Reposé sur place, à l'arrondi près : le sol n'y est pas lu à la même altitude.
        let pose = Roulage::pose(CAMION, 80.0, [80.4, 80.4, 80.0, 80.0]);
        let ecarts = [0, 1].map(|k| s.roulage.pente[k] - pose.pente[k]);
        let ecarts = [ecarts[0], ecarts[1], s.roulage.releve - pose.releve, s.roulage.gauchi - pose.gauchi];
        assert!(ecarts.iter().all(|e| e.abs() < 1e-4), "{:?} au lieu de {pose:?}", s.roulage);
        assert_eq!(s.roulage.ressorts, pose.ressorts);
        // Porté par un autre, ses roues ne tournent pas.
        s.avancer(CAMION, &Etape { porte: true, ..e(500.2, 80.0) }, DT);
        assert_eq!(s.roulage.avance, 0.0);
    }
}
