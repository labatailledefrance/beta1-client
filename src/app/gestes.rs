//! Ce que fait un soldat à l'écran (E-01), d'après ce que l'état dit déjà de lui : son ordre, l'action qu'il a en cours,
//! sa santé, les tirs qui viennent de partir et les chantiers qui avancent. Le serveur n'envoie aucune animation.
//!
//! - À l'arrêt seulement : en route, il marche ou court.
//! - Il bâtit à pied d'œuvre d'un chantier qui avance ; devant un chantier bloqué, il attend.
//! - Entre deux gestes possibles (la pelle ou les mains, le tir debout ou un genou à terre), son numéro choisit : un groupe
//!   n'est pas au garde-à-vous, et chacun garde le sien.

use std::collections::HashMap;

use beta1_common::emprise::Emprise;
use beta1_common::protocol::{GenreAction, S_GRAVE, S_OPERE, Tache, TirVue, UniteVue};

use super::*;
use crate::fantassins::Geste;

/// Un tir parti à moins de cela d'un soldat est le sien (m).
const TIREUR: f32 = 2.0;
/// Un bâtisseur est à pied d'œuvre à moins de cela de l'emprise du chantier (m), comme au serveur.
const A_PIED_D_OEUVRE: f32 = 4.0;
/// Un infirmier est au chevet d'un blessé à moins de cela (m).
const CHEVET: f32 = 3.0;

/// Ce qui se passe autour des soldats, relevé une fois par image.
#[derive(Default)]
pub(super) struct Scene {
    /// D'où partent les tirs de la dernière seconde, et si c'est le jet d'une lance à incendie.
    tirs: Vec<(Pos, bool)>,
    /// Actions en cours, par numéro d'unité.
    actions: HashMap<u32, GenreAction>,
    /// Chantiers, réparations et démontages qui avancent.
    chantiers: Vec<Emprise>,
    /// Blessés graves à terre.
    blesses: Vec<Pos>,
}

impl Scene {
    /// Ce qui se passe dans `state` ; rien de loin (`pres` faux), où l'on ne voit pas les soldats.
    pub(super) fn de(state: &ClientState, pres: bool) -> Scene {
        let Some(c) = state.catalogue.as_ref().filter(|_| pres) else { return Scene::default() };
        let recent = |recu: u64| state.tick_unites.saturating_sub(recu) < u64::from(TICKS_PER_SECOND);
        let eau = |t: &TirVue| crate::state::munition_tir(c, t).is_some_and(|m| m.extinction.is_some());
        let chantiers = state.constructions.iter().flat_map(|(tile, l)| {
            l.iter().filter(|x| crate::constructions::avance(x)).filter_map(|x| {
                let t = c.constructions().get(usize::from(x.genre))?;
                Some(Emprise::de(t, Pos { tile: *tile, local: x.local }, x.cap))
            })
        });
        Scene {
            tirs: state.tirs.iter().filter(|(_, recu)| recent(*recu)).map(|(t, _)| (t.de, eau(t))).collect(),
            actions: state.actions.iter().map(|a| (a.numero, a.genre)).collect(),
            chantiers: chantiers.collect(),
            blesses: state.unites.iter().filter(|u| etendu(u)).map(|u| u.pos).collect(),
        }
    }

    /// Geste du soldat `u`, qui va à `vitesse` (m/s) ; `infirmier` : son type soigne ; `perche` : en haut d'une tour.
    pub(super) fn geste(&self, u: &UniteVue, vitesse: f32, infirmier: bool, perche: bool) -> Geste {
        if let Some(g) = Geste::en_route(vitesse) {
            return g;
        }
        if etendu(u) {
            return Geste::Etendu;
        }
        if let Some((_, eau)) = self.tirs.iter().find(|(p, _)| p.distance(u.pos) < TIREUR) {
            return match eau {
                true => Geste::Lance,
                false if perche || u.numero.is_multiple_of(2) => Geste::Tir,
                false => Geste::TirAGenou,
            };
        }
        let au_chevet = || self.blesses.iter().any(|p| p.distance(u.pos) < CHEVET);
        match u.tache {
            Tache::Batir if !self.chantiers.iter().any(|e| e.contient(u.pos, A_PIED_D_OEUVRE)) => Geste::Attente,
            Tache::Batir if !u.numero.is_multiple_of(3) => Geste::Pelle,
            Tache::Batir | Tache::TraiterCorps | Tache::Depanner | Tache::RemettreEnRoute => Geste::AGenoux,
            _ if self.actions.get(&u.numero).is_some_and(|a| des_mains(*a)) => Geste::AGenoux,
            _ if infirmier && au_chevet() => Geste::AGenoux,
            _ => Geste::Attente,
        }
    }
}

/// Blessé grave, ou sur la table d'opération : il ne se tient pas debout.
fn etendu(u: &UniteVue) -> bool {
    u.sante.is_some_and(|s| s.etat & (S_GRAVE | S_OPERE) != 0)
}

/// Action qu'un homme à pied fait de ses mains, baissé sur son ouvrage.
fn des_mains(a: GenreAction) -> bool {
    use GenreAction::*;
    matches!(a, Chargement | Dechargement | Munitions | Decontamination | Emballage | Deballage | Attelage | Reparation)
}

#[cfg(test)]
mod tests {
    use beta1_common::protocol::{ActionVue, SanteVue};

    use super::*;
    use crate::commandement::tests::{BREST, u};

    fn sante(etat: u8) -> Option<SanteVue> {
        Some(SanteVue { etat, ..SanteVue::default() })
    }

    #[test]
    fn en_route_il_marche_quoi_qu_il_fasse() {
        let s = Scene { tirs: vec![(BREST, false)], ..Scene::default() };
        let blesse = UniteVue { sante: sante(S_GRAVE), ..u(1, 0, [0.0; 2]) };
        assert_eq!(s.geste(&blesse, 1.4, false, false), Geste::Marche);
        assert_eq!(s.geste(&blesse, 3.5, false, false), Geste::Course);
        assert_eq!(s.geste(&blesse, 0.0, false, false), Geste::Etendu);
    }

    #[test]
    fn il_tire_debout_ou_un_genou_a_terre() {
        let s = Scene { tirs: vec![(BREST, false), (BREST.offset([50.0, 0.0]), true)], ..Scene::default() };
        assert_eq!(s.geste(&u(2, 0, [0.0; 2]), 0.0, false, false), Geste::Tir);
        assert_eq!(s.geste(&u(3, 0, [0.0; 2]), 0.0, false, false), Geste::TirAGenou);
        assert_eq!(s.geste(&u(3, 0, [0.0; 2]), 0.0, false, true), Geste::Tir, "en haut d'une tour, il voit debout");
        assert_eq!(s.geste(&u(3, 0, [50.0, 0.0]), 0.0, false, false), Geste::Lance);
        assert_eq!(s.geste(&u(3, 0, [20.0, 0.0]), 0.0, false, false), Geste::Attente);
    }

    #[test]
    fn il_batit_un_chantier_qui_avance() {
        let batir = |numero, x| UniteVue { tache: Tache::Batir, ..u(numero, 0, [x, 0.0]) };
        let s = Scene { chantiers: vec![Emprise::new(BREST, 0, 6.0, 4.0)], ..Scene::default() };
        assert_eq!(s.geste(&batir(1, 5.0), 0.0, false, false), Geste::Pelle);
        assert_eq!(s.geste(&batir(3, 5.0), 0.0, false, false), Geste::AGenoux);
        assert_eq!(s.geste(&batir(1, 12.0), 0.0, false, false), Geste::Attente, "pas à pied d'œuvre");
        assert_eq!(Scene::default().geste(&batir(1, 5.0), 0.0, false, false), Geste::Attente, "chantier bloqué");
    }

    #[test]
    fn il_travaille_de_ses_mains() {
        let s = Scene {
            actions: [(4, GenreAction::Munitions), (5, GenreAction::Instruction)].into(),
            blesses: vec![BREST],
            ..Scene::default()
        };
        assert_eq!(s.geste(&u(4, 0, [20.0, 0.0]), 0.0, false, false), Geste::AGenoux);
        assert_eq!(s.geste(&u(5, 0, [20.0, 0.0]), 0.0, false, false), Geste::Attente);
        // Un infirmier au chevet d'un blessé grave le soigne ; un autre soldat attend.
        assert_eq!(s.geste(&u(6, 0, [1.5, 0.0]), 0.0, true, false), Geste::AGenoux);
        assert_eq!(s.geste(&u(6, 0, [1.5, 0.0]), 0.0, false, false), Geste::Attente);
        assert_eq!(s.geste(&u(6, 0, [9.0, 0.0]), 0.0, true, false), Geste::Attente);
    }

    #[test]
    fn la_scene_se_releve_de_l_etat() {
        let s = ClientState {
            catalogue: Some(crate::commandement::tests::avec_navires()),
            unites: vec![u(1, 0, [0.0; 2]), UniteVue { sante: sante(S_OPERE), ..u(2, 0, [8.0, 0.0]) }],
            actions: vec![ActionVue { numero: 1, genre: GenreAction::Emballage, part: 10 }],
            ..ClientState::default()
        };
        let scene = Scene::de(&s, true);
        assert_eq!(scene.geste(&s.unites[0], 0.0, false, false), Geste::AGenoux);
        assert_eq!(scene.blesses, [BREST.offset([8.0, 0.0])]);
        assert!(Scene::de(&s, false).actions.is_empty(), "de loin, on ne les voit pas");
    }
}
