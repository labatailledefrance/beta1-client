//! Comment tombe un zombie abattu (E-01) : c'est lui qui tombe, à sa place, dans son élan et le sens où il allait, plus ou
//! moins vite, poussé par la balle ; un obus ou une bombe le jette en l'air.
//!
//! Affichage seulement : le serveur ne connaît que le corps, là où le zombie est mort ([`super::Corps::pos`]) ; celui qu'on
//! voit s'en écarte de quelques mètres au plus.

use bevy::prelude::*;

use beta1_common::catalogue::TypeArme;
use beta1_common::geo::Pos;

use super::{COURSE, FouleRes, PoseZombie};
use crate::extrapolation::PESANTEUR;
use crate::state::ClientState;
use crate::vue::Vue;

/// Le zombie abattu est à moins de cela du point visé (m) : il a pu avancer pendant le vol de la balle.
const VISE: f32 = 2.0;
/// Son élan le porte pendant tant (s) ; il s'arrête avec cette constante de temps (s).
const ELAN: f32 = 0.28;
const FREIN: f32 = 0.22;
/// Vitesse supposée de celui qu'on ne voyait pas (m/s).
const ALLURE: f32 = 1.5;
/// De quoi le pousse une balle de fusil, et celle d'une arme lourde (m).
const POUSSEE: f32 = 0.12;
const POUSSEE_LOURDE: f32 = 0.45;

/// Un souffle prend ceux qui sont à moins de tant de fois son rayon ; ils en meurent dans ce délai (s).
const PRISE: f32 = 1.2;
const DELAI: f32 = 0.6;
/// Zombies jetés par un même souffle, au plus.
const JETES: usize = 48;
/// Au point zéro, une explosion de [`RAYON`] m jette à cette distance et à cette hauteur (m).
const JET: f32 = 6.0;
const VOL: f32 = 2.6;
const RAYON: f32 = 10.0;
/// Il tourne autour de ce point de son corps, au-dessus de ses pieds (m).
const PIVOT: f32 = 0.8;

/// La chute d'un corps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Chute {
    /// Cap du corps (rad).
    pub cap: f32,
    /// Vitesse de l'animation.
    pub rythme: f32,
    /// Où il finit, depuis là où il a été touché (m).
    pub elan: Vec2,
    /// Hauteur où un souffle le jette (m) ; 0 : il tombe sur place.
    pub vol: f32,
    /// Tours qu'il fait en l'air.
    pub tours: f32,
}

/// Le `k`-ième hasard de la graine `g`, de 0 à 1.
fn hasard(g: u32, k: u32) -> f32 {
    let x = (g ^ k.wrapping_mul(0x9E37_79B9)).wrapping_mul(2_654_435_761);
    ((x ^ (x >> 15)) % 1024) as f32 / 1023.0
}

impl Chute {
    /// D'un zombie qui allait à `vitesse` m/s au cap `cap`, touché par une balle qui va dans le sens `dir` et le pousse de
    /// `poussee` m.
    fn par_balle((cap, vitesse): (f32, f32), dir: Vec2, poussee: f32, graine: u32) -> Chute {
        let h = |k| hasard(graine, k);
        let elan = Vec2::from_angle(cap) * vitesse * ELAN * (0.6 + 0.8 * h(0)) + dir * poussee * (0.5 + h(1));
        let presse = if vitesse > COURSE { 0.25 } else { 0.0 };
        Chute { cap: cap + 0.9 * (h(2) - 0.5), rythme: 0.8 + 0.5 * h(3) + presse, elan, vol: 0.0, tours: 0.0 }
    }

    /// D'un zombie de cap `cap`, à `ecart` d'une explosion de `rayon` m.
    fn par_souffle(cap: f32, ecart: Vec2, rayon: f32, graine: u32) -> Chute {
        let h = |k| hasard(graine, k);
        let pres = (1.0 - ecart.length() / (PRISE * rayon.max(1.0))).clamp(0.0, 1.0);
        let force = (rayon / RAYON).sqrt().clamp(0.5, 1.5);
        let dir = Vec2::from_angle(0.8 * (h(0) - 0.5)).rotate(ecart.try_normalize().unwrap_or(Vec2::from_angle(cap)));
        let tours = match (pres > 0.35, h(4) < 0.5) {
            (false, _) => 0.0,
            (_, true) => 1.0,
            (_, false) => -1.0,
        };
        Chute {
            cap: cap + 2.4 * (h(2) - 0.5),
            rythme: 1.2,
            elan: dir * force * (0.6 + JET * pres) * (0.6 + 0.8 * h(1)),
            vol: force * (0.2 + VOL * pres) * (0.5 + h(3)),
            tours,
        }
    }

    /// Part de son vol, de 0 à 1, `age` s après.
    fn part(&self, age: f32) -> f32 {
        let duree = 2.0 * (2.0 * self.vol / PESANTEUR).sqrt();
        if duree > 0.0 { (age / duree).clamp(0.0, 1.0) } else { 1.0 }
    }

    /// De combien il s'est écarté, `age` s après (m).
    pub fn ecart(&self, age: f32) -> Vec3 {
        if self.vol <= 0.0 {
            return (self.elan * (1.0 - (-age.max(0.0) / FREIN).exp())).extend(0.0);
        }
        let x = self.part(age);
        (self.elan * x).extend(4.0 * self.vol * x * (1.0 - x))
    }

    /// Comment il est tourné, `age` s après, et ce que sa culbute déplace ses pieds (m).
    pub fn pose(&self, age: f32) -> (Quat, Vec3) {
        let cap = Quat::from_rotation_z(self.cap);
        let culbute = Quat::from_rotation_y(std::f32::consts::TAU * self.tours * self.part(age));
        let pivot = Vec3::Z * PIVOT;
        (cap * culbute, cap * (pivot - culbute * pivot))
    }
}

/// Un zombie pris dans un souffle : s'il disparaît du monde à l'instant, c'est qu'il en est mort.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Pris {
    n: u16,
    pos: Pos,
    chute: Chute,
    /// Quand (s).
    quand: f32,
}

/// Celui que visait en `m` (repère du rendu) la balle qui vient d'abattre.
fn vise(zombies: &[PoseZombie], m: Vec2) -> Option<&PoseZombie> {
    let distance = |p: &PoseZombie| p.pieds.truncate().distance_squared(m);
    let plus_pres = zombies.iter().min_by(|a, b| distance(a).total_cmp(&distance(b)));
    plus_pres.filter(|p| distance(p) < VISE * VISE)
}

impl FouleRes {
    /// La balle de `arme`, tirée de `de`, abat en `vers`, à l'instant `t` ; `zombies` : ceux de l'image d'avant.
    pub(super) fn abattre(
        &mut self,
        arme: Option<&TypeArme>,
        (de, vers): (Pos, Pos),
        (v, zombies): (&Vue, &[PoseZombie]),
        t: f32,
    ) {
        let dir = Vec2::from(de.vector_to(vers)).normalize_or_zero();
        let lourde = arme.is_some_and(|a| a.tourelle || a.servie.is_some());
        let poussee = if lourde { POUSSEE_LOURDE } else { POUSSEE };
        let vu = vise(zombies, Vec2::from(v.monde(vers)));
        // Celui qu'on ne voyait pas allait vers le tireur.
        let (pos, allure) = match vu {
            Some(p) => (v.position(p.pieds.truncate().to_array()), (p.cap, p.vitesse)),
            None => (vers, ((-dir).to_angle(), ALLURE)),
        };
        let graine = vu.map_or_else(|| self.graine_suivante(), |p| super::graine(p.n));
        self.tomber(pos, graine, Chute::par_balle(allure, dir, poussee, graine), t);
    }

    /// Une explosion de `rayon` m en `ou`, à l'instant `t` : retient ceux qu'elle prend, les plus proches d'abord.
    pub(super) fn souffler(&mut self, (ou, rayon): (Pos, f32), (v, zombies): (&Vue, &[PoseZombie]), t: f32) {
        let centre = Vec2::from(v.monde(ou));
        let ecart = |p: &PoseZombie| p.pieds.truncate() - centre;
        let mut pris: Vec<&PoseZombie> = zombies.iter().filter(|p| ecart(p).length() < PRISE * rayon).collect();
        pris.sort_by(|a, b| ecart(a).length_squared().total_cmp(&ecart(b).length_squared()));
        self.pris.extend(pris.into_iter().take(JETES).map(|p| Pris {
            n: p.n,
            pos: v.position(p.pieds.truncate().to_array()),
            chute: Chute::par_souffle(p.cap, ecart(p), rayon, super::graine(p.n)),
            quand: t,
        }));
    }

    /// Jette ceux qu'un souffle vient de tuer.
    pub(super) fn jeter(&mut self, etat: &ClientState, t: f32) {
        for p in std::mem::take(&mut self.pris) {
            if !etat.zombies.estimes.contains_key(&p.n) {
                self.tomber(p.pos, super::graine(p.n), p.chute, t);
            } else if t - p.quand < DELAI {
                self.pris.push(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;

    fn zombie(n: u16, x: f32, cap: f32) -> PoseZombie {
        PoseZombie { n, pieds: Vec3::new(x, 0.0, 0.0), cap, vitesse: 3.0, chasse: true, mur: false, feu: false }
    }

    #[test]
    fn il_tombe_dans_son_elan() {
        // Il courait vers l'ouest, vers un tireur à qui il faisait face.
        let ouest = std::f32::consts::PI;
        for graine in 0..200 {
            let c = Chute::par_balle((ouest, 3.0), Vec2::X, POUSSEE, graine);
            assert!((c.cap - ouest).abs() < 0.46 && c.elan.x < -0.2 && c.elan.x > -1.5, "{c:?}");
            assert_eq!(c.ecart(0.0), Vec3::ZERO);
            assert!((c.ecart(3.0).truncate() - c.elan).length() < 1e-3 && c.pose(0.2).1 == Vec3::ZERO);
        }
        let caps = |g| Chute::par_balle((0.0, 0.0), Vec2::X, POUSSEE, g).cap;
        assert_ne!(caps(1), caps(2), "deux chutes ne se ressemblent pas");
    }

    #[test]
    fn un_souffle_le_jette_au_loin_et_il_retombe() {
        for graine in 0..200 {
            let c = Chute::par_souffle(0.3, Vec2::new(2.0, 0.0), 12.0, graine);
            let haut = (0..40).map(|k| c.ecart(k as f32 * 0.05).z).fold(0.0, f32::max);
            assert!(haut > 0.5 && haut < 7.0 && c.elan.x > 1.0 && c.elan.length() < 15.0, "{c:?}");
            // Au sol, à plat, comme s'il n'avait pas tourné.
            let (rotation, pieds) = c.pose(5.0);
            assert!(c.ecart(5.0).z.abs() < 1e-3 && pieds.length() < 1e-3, "{pieds}");
            assert!(rotation.angle_between(Quat::from_rotation_z(c.cap)) < 1e-2);
        }
        // Au bord, il est à peine soulevé.
        assert!(Chute::par_souffle(0.3, Vec2::new(14.0, 0.0), 12.0, 5).vol < 0.6);
    }

    #[test]
    fn c_est_le_zombie_vise_qui_tombe() {
        let (mut f, v) = (FouleRes::default(), Vue::new(BREST));
        let zombies = [zombie(3, 20.0, 1.0), zombie(4, 21.5, 2.0)];
        f.abattre(None, (BREST, BREST.offset([21.0, 0.0])), (&v, &zombies), 5.0);
        let c = &f.corps[0];
        assert!(c.pos.distance(BREST.offset([21.5, 0.0])) < 0.01 && (c.chute.cap - 2.0).abs() < 0.46);
        assert_eq!(c.graine, super::super::graine(4));
        // Personne là : il allait vers le tireur.
        f.abattre(None, (BREST, BREST.offset([0.0, 60.0])), (&v, &zombies), 5.0);
        assert!((f.corps[1].chute.cap + std::f32::consts::FRAC_PI_2).abs() < 0.46, "{}", f.corps[1].chute.cap);
    }

    #[test]
    fn seuls_les_morts_du_souffle_sont_jetes() {
        let (mut f, v) = (FouleRes::default(), Vue::new(BREST));
        let zombies = [zombie(3, 2.0, 1.0), zombie(4, 5.0, 2.0), zombie(5, 80.0, 0.0)];
        f.souffler((BREST, 10.0), (&v, &zombies), 1.0);
        assert_eq!(f.pris.iter().map(|p| p.n).collect::<Vec<_>>(), [3, 4]);
        // Aucun n'est plus dans le monde : tous deux sont morts ; un seul souffle ne les jette qu'une fois.
        let etat = ClientState::default();
        f.jeter(&etat, 1.1);
        f.jeter(&etat, 1.2);
        assert_eq!((f.corps.len(), f.pris.len()), (2, 0));
        assert!(f.corps.iter().all(|c| c.chute.vol > 0.0));
    }
}
