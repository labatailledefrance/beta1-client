//! La caméra tremble (E-01) quand le souffle d'une explosion ou le départ d'un gros calibre l'atteint : d'autant plus que
//! c'est près, et quand le son arrive. Ni en mode épilepsie, ni pour qui a ralenti la caméra (C-08) ; l'effet s'éteint
//! aussi à part.

use super::*;
use crate::accessibilite::Accessibilite;
use crate::grondement::SON;
use crate::options::Graphismes;
use crate::options::effets::Effet;
use crate::state::StateRes;

/// La secousse s'éteint (par s) ; elle tourne la caméra de tant au plus (rad).
const RETOMBE: f32 = 1.5;
const AMPLITUDE: f32 = 0.02;
/// Une explosion ne se sent plus à cette distance, en fois son rayon.
const PORTEE: f32 = 12.0;
/// Départ d'un canon ou d'une pièce d'artillerie : ce qu'il ébranle (m), et sa part d'une explosion de ce rayon.
const DEPART: f32 = 5.0;
const PART_DEPART: f32 = 0.55;
/// Cadences de chaque axe (rad/s) : elles ne retombent jamais ensemble.
const CADENCES: [[f32; 2]; 3] = [[71.0, 113.0], [83.0, 127.0], [59.0, 97.0]];

/// Ce que la caméra subit.
#[derive(Resource)]
pub(crate) struct Secousse {
    /// Dernier tick dont les explosions et les tirs ont été lus.
    tick: u64,
    /// Souffles en route : quand ils arrivent (s), leur force.
    en_route: Vec<(f32, f32)>,
    /// De 0 à 1.
    force: f32,
    /// Ce dont tourne la caméra à cette image.
    pub(super) tourne: Quat,
}

impl Default for Secousse {
    fn default() -> Self {
        Secousse { tick: 0, en_route: Vec::new(), force: 0.0, tourne: Quat::IDENTITY }
    }
}

/// Force d'un souffle de `rayon` m, à `distance` m : entière dans son rayon, puis de moins en moins.
fn force(rayon: f32, distance: f32) -> f32 {
    let x = (distance / rayon.max(1.0) - 1.0) / (PORTEE - 1.0);
    (1.0 - x.clamp(0.0, 1.0)).powi(2)
}

/// De quoi tourne une caméra secouée de `force` à l'instant `t` (s).
fn tourne(force: f32, t: f32) -> Quat {
    let a = AMPLITUDE * force * force;
    let [x, y, z] = CADENCES.map(|[b, c]| 0.5 * a * ((b * t).sin() + (c * t).sin()));
    Quat::from_euler(EulerRot::XYZ, x, y, 1.5 * z)
}

impl Secousse {
    /// Le temps passe : les souffles arrivés à l'instant `t` (s) secouent, les autres approchent.
    fn avancer(&mut self, t: f32, dt: f32) {
        self.force = (self.force - RETOMBE * dt).max(0.0);
        let force = &mut self.force;
        self.en_route.retain(|(quand, f)| {
            let arrive = *quand <= t;
            if arrive {
                *force = (*force + f).min(1.0);
            }
            !arrive
        });
        self.tourne = if self.force > 0.0 { tourne(self.force, t) } else { Quat::IDENTITY };
    }
}

/// Relève les explosions et les départs de gros calibres, et secoue la caméra quand ils l'atteignent.
pub(super) fn ressentir(
    (etat, terrain, oeil, temps): (Res<StateRes>, Res<Terrain>, Res<Oeil>, Res<Time>),
    (graphismes, acces): (Res<Graphismes>, Res<Accessibilite>),
    mut s: ResMut<Secousse>,
) {
    let (e, t) = (&etat.0, temps.elapsed_secs());
    let avant = std::mem::replace(&mut s.tick, e.tick_unites);
    let permise = graphismes.effets.a(Effet::Secousses) && !acces.epilepsie && acces.camera >= 100;
    let Some((ici, haut)) = oeil.0.filter(|_| permise) else {
        s.en_route.clear();
        s.force = 0.0;
        s.tourne = Quat::IDENTITY;
        return;
    };
    let haut = haut - terrain.altitude(ici).unwrap_or(0.0);
    let distance = |p: Pos| ici.distance(p).hypot(haut);
    let explosions = e.explosions.iter().filter(|(_, recu)| *recu > avant).map(|(x, _)| {
        let d = distance(x.pos);
        (t + d / SON, force(f32::from(x.rayon), d))
    });
    let departs = e.tirs.iter().filter(|(_, recu)| *recu > avant).filter_map(|(tir, _)| {
        let c = e.catalogue.as_ref()?;
        let gros = c.armes().get(usize::from(tir.arme))?.indirect.is_some() || crate::state::rayon_tir(c, tir) > 0.0;
        let d = distance(tir.de);
        gros.then(|| (t + d / SON, PART_DEPART * force(DEPART, d)))
    });
    s.en_route.extend(explosions.chain(departs).filter(|(_, f)| *f > 0.01));
    s.avancer(t, temps.delta_secs());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plus_c_est_pres_plus_ca_secoue() {
        assert_eq!([force(20.0, 5.0), force(20.0, 20.0), force(20.0, 20.0 * PORTEE)], [1.0, 1.0, 0.0]);
        assert!(force(20.0, 60.0) > force(20.0, 120.0) && force(5.0, 60.0) < force(20.0, 60.0));
    }

    #[test]
    fn elle_attend_le_son_puis_s_apaise() {
        let mut s = Secousse { en_route: vec![(1.0, 1.0)], ..Secousse::default() };
        s.avancer(0.9, 0.1);
        assert_eq!(s.tourne, Quat::IDENTITY);
        s.avancer(1.01, 0.1);
        assert!(s.force == 1.0 && s.tourne != Quat::IDENTITY && s.en_route.is_empty());
        // Jamais plus que l'amplitude, un peu plus en roulis.
        assert!((0..500).all(|k| tourne(1.0, k as f32 * 0.013).angle_between(Quat::IDENTITY) < 2.2 * AMPLITUDE));
        (0..10).for_each(|k| s.avancer(1.1 + 0.1 * k as f32, 0.1));
        assert_eq!((s.force, s.tourne), (0.0, Quat::IDENTITY));
    }
}
