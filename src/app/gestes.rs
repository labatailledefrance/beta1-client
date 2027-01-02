//! Ce que fait un soldat à l'écran (E-01), d'après ce que l'état dit déjà de lui : son ordre, l'action qu'il a en cours,
//! sa santé, les tirs qui viennent de partir et les chantiers qui avancent. Le serveur n'envoie aucune animation.
//!
//! - À l'arrêt seulement : en route, il marche ou court.
//! - Il bâtit à pied d'œuvre d'un chantier qui avance ; devant un chantier bloqué, il attend.
//! - Entre plusieurs gestes possibles (la pelle, la masse ou les mains, le tir debout ou un genou à terre), son numéro
//!   choisit : un groupe n'est pas au garde-à-vous, et chacun garde le sien. Pour remuer de la terre, pas de masse.
//! - Une arme sur bipied ou servie à deux se tire à plat ventre, au loin et sans rien devant, et le second du tireur se
//!   couche à côté de lui : tourné vers une mitrailleuse, il lui passe sa bande ; près d'un tireur d'élite, il observe aux
//!   jumelles ; il ne prend son fusil que s'il tire lui-même. Un lance-roquettes se tire sur l'épaule ; un fusil se
//!   recharge un genou à terre, au bout de son chargeur ([`crate::chargeurs`]).
//! - Celui qui porte un corps l'a sur l'épaule, en route comme à l'arrêt.

use std::collections::HashMap;

use beta1_common::catalogue::Catalogue;
use beta1_common::emprise::Emprise;
use beta1_common::geo::cap_octet;
use beta1_common::protocol::{ConstructionVue, GenreAction, S_GRAVE, S_OPERE, Tache, TirVue, UniteVue};

use super::*;
use crate::fantassins::Geste;
use crate::state::ClientState;

/// Un tir parti à moins de cela d'un soldat est le sien (m).
const TIREUR: f32 = 2.0;
/// Un tir parti à moins de cela de lui (m) le secoue, pendant tant (s) ; son épaule revient avec cette constante de temps.
const A_SON_EPAULE: f32 = 0.5;
const RECUL: f32 = 0.35;
const RETOUR: f32 = 0.08;
/// Un bâtisseur est à pied d'œuvre à moins de cela de l'emprise du chantier (m), comme au serveur.
const A_PIED_D_OEUVRE: f32 = 4.0;
/// Un infirmier est au chevet d'un blessé à moins de cela (m).
const CHEVET: f32 = 3.0;

/// Un tireur ne se couche que pour une cible à plus de cela (m) : de près, il faut pouvoir se dégager.
const AU_LOIN: f32 = 40.0;
/// Rien à plat ventre à moins de cela d'une construction (m) : elle arrêterait ses balles.
const DEGAGE: f32 = 3.0;

/// Comment part un tir.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Tir {
    /// Le jet d'une lance à incendie.
    Eau,
    /// D'une arme qui se tire à plat ventre, sur une cible éloignée.
    Couche,
    /// D'un lance-roquettes, sur l'épaule.
    Epaule,
    Autre,
}

/// Ce qui se passe autour des soldats, relevé une fois par image.
#[derive(Default)]
pub(super) struct Scene<'a> {
    /// D'où partent les tirs de la dernière seconde.
    tirs: Vec<(Pos, Tir)>,
    /// D'où partent ceux des dernières [`RECUL`] secondes, et depuis quand (s) ; pas l'eau.
    departs: Vec<(Pos, f32)>,
    /// Les seconds des tireurs couchés, et ce qu'ils font près d'eux.
    seconds: HashMap<u32, Geste>,
    /// Ceux qui rechargent, et où ils en sont, en 1/256.
    rechargent: HashMap<u32, u8>,
    /// Constructions et chantiers des tiles proches.
    constructions: Option<(&'a Catalogue, &'a BTreeMap<TileId, Vec<ConstructionVue>>)>,
    /// Actions en cours, par numéro d'unité.
    actions: HashMap<u32, GenreAction>,
    /// Chantiers, réparations et démontages qui avancent, [de terre](crate::constructions::de_terre) ou non.
    chantiers: Vec<(Emprise, bool)>,
    /// Blessés graves à terre.
    blesses: Vec<Pos>,
}

impl<'a> Scene<'a> {
    /// Ce qui se passe dans `state` à l'instant `serveur` (s, à son heure) ; rien de loin (`pres` faux), où l'on ne voit
    /// pas les soldats.
    pub(super) fn de(state: &'a ClientState, pres: bool, serveur: f64) -> Scene<'a> {
        let Some(c) = state.catalogue.as_ref().filter(|_| pres) else { return Scene::default() };
        let recent = |recu: u64| state.tick_unites.saturating_sub(recu) < u64::from(TICKS_PER_SECOND);
        let tir = |t: &TirVue| match crate::state::munition_tir(c, t) {
            Some(m) if m.extinction.is_some() => Tir::Eau,
            _ if crate::chargeurs::couche(c, t) && t.de.distance(t.vers()) > AU_LOIN => Tir::Couche,
            _ if crate::chargeurs::epaule(c, t) => Tir::Epaule,
            _ => Tir::Autre,
        };
        let chantiers = state.constructions.iter().flat_map(|(tile, l)| {
            l.iter().filter(|x| crate::constructions::avance(x)).filter_map(|x| {
                let t = c.constructions().get(usize::from(x.genre))?;
                Some((Emprise::de(t, Pos { tile: *tile, local: x.local }, x.cap), crate::constructions::de_terre(t)))
            })
        });
        let age = |recu: u64| (serveur - crate::horloge::secondes(recu)) as f32;
        let departs = state.tirs.iter().filter(|(t, recu)| (0.0..RECUL).contains(&age(*recu)) && tir(t) != Tir::Eau);
        let mut scene = Scene {
            departs: departs.map(|(t, recu)| (t.de, age(*recu))).collect(),
            tirs: state.tirs.iter().filter(|(_, recu)| recent(*recu)).map(|(t, _)| (t.de, tir(t))).collect(),
            seconds: HashMap::new(),
            rechargent: state.chargeurs.rechargent(c, serveur),
            constructions: Some((c, &state.constructions)),
            actions: state.actions.iter().map(|a| (a.numero, a.genre)).collect(),
            chantiers: chantiers.collect(),
            blesses: state.unites.iter().filter(|u| etendu(u)).map(|u| u.pos).collect(),
        };
        let recents = state.tirs.iter().filter(|(t, recu)| recent(*recu) && tir(t) == Tir::Couche);
        let couches = recents.filter(|(t, _)| scene.degage(t.de));
        scene.seconds = couches.filter_map(|(t, _)| pres_du_tireur(c, &state.unites, t)).collect();
        scene
    }

    /// Geste du soldat `u`, qui va à `vitesse` (m/s) ; `infirmier` : son type soigne ; `perche` : en haut d'une tour.
    pub(super) fn geste(&self, u: &UniteVue, vitesse: f32, infirmier: bool, perche: bool) -> Geste {
        if let Some(g) = Geste::en_route(vitesse) {
            return if u.tache == Tache::PorterCorps { Geste::PorteEnMarche } else { g };
        }
        if etendu(u) {
            return Geste::Etendu;
        }
        if let Some(g) = self.seconds.get(&u.numero).filter(|_| !perche && self.degage(u.pos)) {
            let tire = self.tirs.iter().any(|(p, tir)| *tir == Tir::Autre && p.distance(u.pos) < TIREUR);
            return if tire { Geste::TirCouche } else { *g };
        }
        if let Some(part) = self.rechargent.get(&u.numero) {
            return Geste::Recharge(*part);
        }
        if let Some((_, tir)) = self.tirs.iter().find(|(p, _)| p.distance(u.pos) < TIREUR) {
            return match tir {
                Tir::Eau => Geste::Lance,
                Tir::Couche if !perche && self.degage(u.pos) => Geste::TirCouche,
                Tir::Epaule if !perche => Geste::TirALEpaule,
                _ if perche || u.numero.is_multiple_of(2) => Geste::Tir,
                _ => Geste::TirAGenou,
            };
        }
        let au_chevet = || self.blesses.iter().any(|p| p.distance(u.pos) < CHEVET);
        match u.tache {
            Tache::PorterCorps => Geste::Porte,
            Tache::Batir => self.batir(u),
            Tache::TraiterCorps | Tache::Depanner | Tache::RemettreEnRoute | Tache::Reparer => Geste::AGenoux,
            _ if self.actions.get(&u.numero).is_some_and(|a| des_mains(*a)) => Geste::AGenoux,
            _ if infirmier && au_chevet() => Geste::AGenoux,
            _ => Geste::Attente,
        }
    }

    /// Ce que le tireur en `p` encaisse de son arme, de 0 à 1 : tout quand le coup part, puis son épaule revient.
    pub(super) fn recul(&self, p: Pos) -> f32 {
        let siens = self.departs.iter().filter(|(de, _)| de.distance(p) < A_SON_EPAULE);
        siens.map(|(_, age)| (-age / RETOUR).exp()).sum::<f32>().min(1.0)
    }

    /// Ce que fait le bâtisseur `u` sur son chantier.
    fn batir(&self, u: &UniteVue) -> Geste {
        match self.chantiers.iter().find(|(e, _)| e.contient(u.pos, A_PIED_D_OEUVRE)) {
            None => Geste::Attente,
            Some(_) if u.numero.is_multiple_of(3) => Geste::AGenoux,
            Some((_, false)) if u.numero % 3 == 1 => Geste::Masse,
            Some(_) => Geste::Pelle,
        }
    }

    /// Aucune construction autour de `p`, dans sa tile.
    fn degage(&self, p: Pos) -> bool {
        let Some((c, tiles)) = self.constructions else { return true };
        let autour = |x: &ConstructionVue| {
            let t = c.constructions().get(usize::from(x.genre));
            t.is_some_and(|t| Emprise::de(t, Pos { tile: p.tile, local: x.local }, x.cap).contient(p, DEGAGE))
        };
        !tiles.get(&p.tile).is_some_and(|l| l.iter().any(autour))
    }
}

/// Le second du tireur couché d'où part `t`, et ce qu'il fait : il passe la bande, tourné vers l'arme, ou il observe.
fn pres_du_tireur(c: &Catalogue, unites: &[UniteVue], t: &TirVue) -> Option<(u32, Geste)> {
    let numero = crate::chargeurs::second(c, unites, t)?;
    if !crate::chargeurs::a_bande(c, t) {
        return Some((numero, Geste::Jumelles));
    }
    let second = unites.iter().find(|u| u.numero == numero)?;
    let [x, y] = second.pos.vector_to(t.de);
    Some((numero, Geste::Bande(cap_octet(y.atan2(x)))))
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
    use beta1_common::catalogue::Contenu;
    use beta1_common::protocol::{ActionVue, BATIE, INTACTE, SanteVue};

    use super::*;
    use crate::commandement::tests::{BREST, u};

    fn sante(etat: u8) -> Option<SanteVue> {
        Some(SanteVue { etat, ..SanteVue::default() })
    }

    #[test]
    fn en_route_il_marche_quoi_qu_il_fasse() {
        let s = Scene { tirs: vec![(BREST, Tir::Autre)], ..Scene::default() };
        let blesse = UniteVue { sante: sante(S_GRAVE), ..u(1, 0, [0.0; 2]) };
        assert_eq!(s.geste(&blesse, 1.4, false, false), Geste::Marche);
        assert_eq!(s.geste(&blesse, 3.5, false, false), Geste::Course);
        assert_eq!(s.geste(&blesse, 0.0, false, false), Geste::Etendu);
    }

    #[test]
    fn un_corps_sur_l_epaule_en_route_ou_a_l_arret() {
        let (s, porteur) = (Scene::default(), UniteVue { tache: Tache::PorterCorps, ..u(1, 0, [0.0; 2]) });
        let geste = |u: &UniteVue, vitesse| s.geste(u, vitesse, false, false);
        assert_eq!([0.0, 1.0].map(|v| geste(&porteur, v)), [Geste::Porte, Geste::PorteEnMarche]);
        let cherche = UniteVue { tache: Tache::TraiterCorps, ..porteur };
        assert_eq!([0.0, 1.0].map(|v| geste(&cherche, v)), [Geste::AGenoux, Geste::Marche]);
    }

    #[test]
    fn il_tire_debout_ou_un_genou_a_terre() {
        let s = Scene { tirs: vec![(BREST, Tir::Autre), (BREST.offset([50.0, 0.0]), Tir::Eau)], ..Scene::default() };
        assert_eq!(s.geste(&u(2, 0, [0.0; 2]), 0.0, false, false), Geste::Tir);
        assert_eq!(s.geste(&u(3, 0, [0.0; 2]), 0.0, false, false), Geste::TirAGenou);
        assert_eq!(s.geste(&u(3, 0, [0.0; 2]), 0.0, false, true), Geste::Tir, "en haut d'une tour, il voit debout");
        assert_eq!(s.geste(&u(3, 0, [50.0, 0.0]), 0.0, false, false), Geste::Lance);
        assert_eq!(s.geste(&u(3, 0, [20.0, 0.0]), 0.0, false, false), Geste::Attente);
    }

    #[test]
    fn son_arme_le_repousse_puis_il_revient() {
        use crate::chargeurs::tests::{FUSIL, armes, coup};
        let tirs = vec![(coup(BREST, 60.0, FUSIL), 20)];
        let s = ClientState { catalogue: Some(armes()), tirs, tick_unites: 20, ..ClientState::default() };
        let recul = |serveur, x| Scene::de(&s, true, serveur).recul(BREST.offset([x, 0.0]));
        assert_eq!(recul(1.0, 0.0), 1.0);
        assert!((0.2..0.4).contains(&recul(1.1, 0.0)));
        assert_eq!(
            [recul(1.5, 0.0), recul(0.9, 0.0), recul(1.0, 1.0)],
            [0.0; 3],
            "revenu, pas encore parti, un voisin"
        );
    }

    #[test]
    fn la_mitrailleuse_se_tire_a_plat_ventre() {
        use crate::chargeurs::tests::{FUSIL, MITRAILLEUSE, ROQUETTES, armes, coup};
        use crate::constructions::tests::types;
        let catalogue = Catalogue::new(Contenu { constructions: types(), ..armes().contenu().clone() }).unwrap();
        let tir = |arme, loin, constructions: BTreeMap<_, _>| {
            let s = ClientState {
                catalogue: Some(catalogue.clone()),
                tirs: vec![(coup(BREST, loin, arme), 0)],
                constructions,
                ..ClientState::default()
            };
            [false, true].map(|perche| Scene::de(&s, true, 0.0).geste(&u(2, 1, [0.0; 2]), 0.0, false, perche))
        };
        let rien = BTreeMap::new;
        assert_eq!(tir(MITRAILLEUSE, 80.0, rien()), [Geste::TirCouche, Geste::Tir], "pas en haut d'une tour");
        assert_eq!(tir(MITRAILLEUSE, 20.0, rien())[0], Geste::Tir, "de près, il reste sur ses pieds");
        assert_eq!(tir(FUSIL, 80.0, rien())[0], Geste::Tir);
        assert_eq!(
            tir(ROQUETTES, 80.0, rien()),
            [Geste::TirALEpaule, Geste::Tir],
            "un genou à terre, pas dans une tour"
        );
        let sacs = ConstructionVue {
            numero: 1,
            genre: 0,
            local: BREST.offset([2.0, 0.0]).local,
            cap: 0,
            niveau: 0,
            avancement: BATIE,
            drapeaux: 0,
            vie: INTACTE,
        };
        assert_eq!(tir(MITRAILLEUSE, 80.0, [(BREST.tile, vec![sacs])].into())[0], Geste::Tir, "derrière un muret");
    }

    #[test]
    fn le_second_se_couche_a_cote_du_tireur() {
        use beta1_common::catalogue::ArmeServie;

        use crate::chargeurs::tests::{MITRAILLEUSE, armes, coup};
        let mut contenu = armes().contenu().clone();
        contenu.armes[usize::from(MITRAILLEUSE)].servie =
            Some(ArmeServie { portee: 6.0, rechargement_seul: 2.0, precision_seul: 0.5 });
        let catalogue = Catalogue::new(contenu).unwrap();
        // Le tireur (2), un camarade à 3 m (3), un autre à 5 m (4).
        let couches = |secondee, loin| {
            let s = ClientState {
                catalogue: Some(catalogue.clone()),
                unites: vec![UniteVue { secondee, ..u(2, 1, [0.0; 2]) }, u(3, 1, [3.0, 0.0]), u(4, 1, [5.0, 0.0])],
                tirs: vec![(coup(BREST, loin, MITRAILLEUSE), 0)],
                ..ClientState::default()
            };
            let scene = Scene::de(&s, true, 0.0);
            let bande = scene.geste(&s.unites[1], 0.0, false, false);
            (bande, s.unites.iter().map(|x| scene.geste(x, 0.0, false, false).allonge()).collect::<Vec<_>>())
        };
        let (geste, a_terre) = couches(true, 80.0);
        assert_eq!(a_terre, [true, true, false], "le plus proche, et lui seul");
        assert_eq!(geste, Geste::Bande(128), "tourné vers l'arme, à l'ouest");
        assert_eq!(couches(false, 80.0).1, [true, false, false], "il tire seul");
        assert_eq!(couches(true, 20.0).1, [false; 3], "de près, personne ne se couche");
    }

    #[test]
    fn le_second_n_observe_que_s_il_ne_tire_pas() {
        let seconds = HashMap::from([(3, Geste::Jumelles)]);
        let scene = |tirs| Scene { tirs, seconds: seconds.clone(), ..Scene::default() };
        let geste = |tirs, x| scene(tirs).geste(&u(3, 1, [x, 0.0]), 0.0, false, false);
        assert_eq!(geste(vec![(BREST, Tir::Couche)], 1.0), Geste::Jumelles, "le coup est celui du tireur");
        assert_eq!(geste(vec![(BREST, Tir::Autre)], 1.0), Geste::TirCouche);
        assert_eq!(geste(vec![(BREST, Tir::Autre)], 6.0), Geste::Jumelles, "un autre a tiré");
    }

    #[test]
    fn il_recharge_avant_de_tirer_encore() {
        let s = Scene { tirs: vec![(BREST, Tir::Autre)], rechargent: [(2, 90)].into(), ..Scene::default() };
        assert_eq!(s.geste(&u(2, 1, [0.0; 2]), 0.0, false, false), Geste::Recharge(90));
        assert_eq!(s.geste(&u(4, 1, [0.0; 2]), 0.0, false, false), Geste::Tir);
        assert_eq!(s.geste(&u(2, 1, [0.0; 2]), 3.0, false, false), Geste::Course, "en route, il court");
    }

    #[test]
    fn il_batit_un_chantier_qui_avance() {
        let batir = |numero, x| UniteVue { tache: Tache::Batir, ..u(numero, 0, [x, 0.0]) };
        let chantier = |terre| Scene { chantiers: vec![(Emprise::new(BREST, 0, 6.0, 4.0), terre)], ..Scene::default() };
        let gestes = |terre| [1, 2, 3].map(|n| chantier(terre).geste(&batir(n, 5.0), 0.0, false, false));
        assert_eq!(gestes(false), [Geste::Masse, Geste::Pelle, Geste::AGenoux]);
        assert_eq!(gestes(true), [Geste::Pelle, Geste::Pelle, Geste::AGenoux], "de la terre");
        let s = chantier(false);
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
        let scene = Scene::de(&s, true, 0.0);
        assert_eq!(scene.geste(&s.unites[0], 0.0, false, false), Geste::AGenoux);
        assert_eq!(scene.blesses, [BREST.offset([8.0, 0.0])]);
        assert!(Scene::de(&s, false, 0.0).actions.is_empty(), "de loin, on ne les voit pas");
    }
}
