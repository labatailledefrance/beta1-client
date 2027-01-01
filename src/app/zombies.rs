//! Zombies dessinés de près : en 3D sur le relief ([`crate::foule`]), un anneau orange aux pieds de ceux qui chassent ;
//! sinon, des points. Il y en a des milliers à chaque image : plusieurs fils se partagent leurs poses.

use beta1_common::geo::cap_radians;
use beta1_common::protocol::{ETAT_CHASSE, Estime};
use bevy::camera::primitives::{Frustum, Sphere};
use bevy::tasks::{ComputeTaskPool, ParallelSlice};

use super::dessin::ANNEAU_PIEDS;
use super::*;
use crate::constructions::sommets::Sommets;
use crate::foule::{FouleRes, PoseCorps, PoseTas, PoseZombie, PosesZombies};
use crate::mesure::chronometrer;
use crate::state::ClientState;
use crate::tas;

/// Rayon affiché d'un zombie : au moins 0,4 m, au moins 1 pixel.
const RAYON: f32 = 0.4;
const PIXELS: f32 = 1.0;

/// Poses par tâche : assez pour qu'une tâche coûte plus que son lancement.
const LOT: usize = 256;

/// Marge (m) autour du champ de la caméra : un zombie juste à côté y porte encore son ombre, longue au soleil bas.
const MARGE: f32 = 30.0;

/// Ce qu'il faut pour les dessiner.
pub(super) struct Zombies<'a> {
    pub v: &'a Vue,
    pub relief: Option<&'a Terrain>,
    pub state: &'a ClientState,
    pub sommets: &'a Sommets,
    pub foule: &'a FouleRes,
    /// Champ de la caméra : hors de lui, rien à poser.
    pub champ: Frustum,
    /// Montrer l'anneau de ceux qui chassent.
    pub cercles: bool,
}

/// `f` de chacun, dans l'ordre, calculé par plusieurs fils.
fn a_plusieurs<T: Sync, R: Send + 'static>(liste: &[T], f: impl Fn(&T) -> R + Send + Sync) -> Vec<R> {
    let lot = |_, lot: &[T]| lot.iter().map(&f).collect::<Vec<R>>();
    ParallelSlice::par_chunk_map(&liste, ComputeTaskPool::get(), LOT, lot).into_iter().flatten().collect()
}

impl Zombies<'_> {
    /// Les corps, les tas et les zombies en vie, `dt` ticks après le dernier message, à l'heure `maintenant` (s) du rendu.
    pub(super) fn dessiner(&self, dt: f32, maintenant: f32, poses: &mut PosesZombies, gizmos: &mut Gizmos) {
        let suivis: Vec<(u16, Pos, &Estime)> = self.state.zombies.suivis(dt).collect();
        // En chasse : plus vif.
        let (rouge, orange) = (crate::charte::ZOMBIE, crate::charte::CHASSE);
        if self.relief.is_some() && self.foule.prete() {
            let corps = self.foule.tombes(maintenant);
            let corps =
                corps.map(|(id, p, h)| PoseCorps { id, pieds: pied_porte(self.v, self.relief, p, None) + Vec3::Z * h });
            poses.corps.extend(corps);
            poses.tas.montrer(maintenant, self.v.origine, || self.tas());
            let pose = |&(n, p, e): &(u16, Pos, &Estime)| self.pose(n, p, e);
            let vus = chronometrer!("app::dessin : poses des zombies", a_plusieurs(&suivis, pose));
            poses.zombies = vus.into_iter().flatten().collect();
            for z in poses.zombies.iter().filter(|z| z.chasse && self.cercles) {
                let anneau = Isometry3d::from_translation(z.pieds + Vec3::Z * TRACES);
                gizmos.circle(anneau, ANNEAU_PIEDS, orange).resolution(12);
            }
            return;
        }
        let rayon = RAYON.max(PIXELS * self.v.echelle);
        for (_, p, e) in suivis {
            let couleur = if e.etat() == ETAT_CHASSE { orange } else { rouge };
            gizmos.circle(Isometry3d::from_translation(self.pieds(p, e)), rayon, couleur).resolution(8);
        }
    }

    /// Ses pieds : sur le relief ou un pont, ou en haut de la construction qu'il escalade.
    fn pieds(&self, p: Pos, e: &Estime) -> Vec3 {
        let dessus = self.relief.map_or(0.0, |t| self.sommets.hauteur(p, |q| t.altitude(q)));
        pied_porte(self.v, self.relief, p, Some(cap_radians(e.cap))) + Vec3::Z * dessus
    }

    /// Sa pose, s'il est dans le champ ou tout près : ils sont des milliers autour, une centaine à l'écran.
    fn pose(&self, n: u16, p: Pos, e: &Estime) -> Option<PoseZombie> {
        let pieds = self.pieds(p, e);
        if !self.champ.intersects_sphere(&Sphere { center: pieds.into(), radius: MARGE }, false) {
            return None;
        }
        let (chasse, vitesse) = (e.etat() == ETAT_CHASSE, e.vitesse());
        Some(PoseZombie {
            n,
            pieds,
            cap: cap_radians(e.cap),
            vitesse,
            chasse,
            mur: chasse && self.sommets.au_mur(p, crate::foule::a_l_arret(vitesse)),
            feu: self.state.feux.get(&p.tile).is_some_and(|f| f.en_feu.contient(crate::feux::case(p.local))),
        })
    }

    /// Tas de corps tenus par le serveur (A-16, module `tas`) : les cases à moins de [`tas::PORTEE`] du point visé, les plus
    /// proches d'abord. Les corps tombés sous nos yeux (`foule`) restent où ils sont tombés et sont décomptés de leur case.
    fn tas(&self) -> Vec<PoseTas> {
        let mut locaux: BTreeMap<(TileId, u16), u16> = BTreeMap::new();
        for (_, p) in self.foule.corps() {
            if let Some(c) = tas::case_de(p) {
                *locaux.entry((p.tile, c)).or_default() += 1;
            }
        }
        let mut cases: Vec<(f32, TileId, u16, u16)> = Vec::new();
        for (tile, liste) in &self.state.corps {
            // Tile entière trop loin : rien à voir (demi-diagonale d'une tile, 710 m).
            if (Pos { tile: *tile, local: [0.0, 0.0] }).distance(self.v.centre) > tas::PORTEE + 710.0 {
                continue;
            }
            for &(case, n) in liste {
                let d = tas::centre(*tile, case).distance(self.v.centre);
                let n = n.saturating_sub(locaux.get(&(*tile, case)).copied().unwrap_or(0));
                if d <= tas::PORTEE && n > 0 {
                    cases.push((d, *tile, case, n));
                }
            }
        }
        cases.sort_by(|a, b| a.0.total_cmp(&b.0));
        let corps = cases.into_iter().flat_map(|(_, tile, case, n)| tas::generer(tile, case, n));
        let corps: Vec<tas::CorpsTas> = corps.take(tas::MAX_CORPS).collect();
        a_plusieurs(&corps, |c| {
            let pieds = pied_porte(self.v, self.relief, c.pos, None) + Vec3::Z * c.hauteur;
            PoseTas { pieds, cap: c.cap, graine: c.graine }
        })
    }
}

#[cfg(test)]
mod tests {
    use bevy::tasks::TaskPool;

    use super::*;

    #[test]
    fn hors_du_champ_un_zombie_ne_se_pose_pas() {
        let centre = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };
        // L'œil à 50 m au sud du point visé, qui regarde vers le nord.
        let oeil = Transform::from_xyz(0.0, -50.0, 20.0).looking_at(Vec3::ZERO, Vec3::Z);
        let (state, sommets, foule) = (ClientState::default(), Sommets::default(), FouleRes::default());
        let zombies = Zombies {
            v: &Vue::new(centre),
            relief: None,
            state: &state,
            sommets: &sommets,
            foule: &foule,
            champ: Projection::default().compute_frustum(&GlobalTransform::from(oeil)),
            cercles: false,
        };
        let pose = |local: [f32; 2]| {
            let pos = centre.offset(local);
            zombies.pose(1, pos, &Estime { pos, tick: 0, cap: 0, ve: 0 }).is_some()
        };
        assert!(pose([0.0, 0.0]) && pose([20.0, 300.0]), "devant");
        assert!(!pose([0.0, -200.0]) && !pose([300.0, 0.0]), "derrière, et loin sur le côté");
        assert!(pose([0.0, -60.0]), "juste derrière : son ombre se voit peut-être");
    }

    #[test]
    fn a_plusieurs_dans_l_ordre() {
        ComputeTaskPool::get_or_init(TaskPool::new);
        let liste: Vec<usize> = (0..3 * LOT + 7).collect();
        assert_eq!(a_plusieurs(&liste, |x| x * 2), liste.iter().map(|x| x * 2).collect::<Vec<_>>());
        assert!(a_plusieurs(&[], |x: &usize| *x).is_empty());
    }
}
