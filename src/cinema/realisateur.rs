//! La caméra de combat : elle trouve le combat le plus vif autour de la vue (à défaut, celui que dit la dernière alerte) et
//! le filme plan après plan, bandes noires et interface masquée, tant qu'on ne reprend pas la main.
//!
//! - **Le combat** : les coups des [`MEMOIRE`] dernières secondes. Celui qu'entourent le plus de coups, de morts et d'obus en
//!   est le foyer ; un tireur proche de lui est le sujet du plan.
//! - **Les plans** ([`Plan`]) : vue d'ensemble, par-dessus l'épaule, au ras du sol face à la horde, travelling le long de la
//!   ligne, face au tireur ; une explosion proche coupe le plan en cours. Pas de plan derrière un mur, ni du même tireur s'il
//!   s'est tu.
//! - La même touche, celle du mode cinéma, Échap ou un déplacement de la caméra rendent la main.

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::protocol::{GenreAlerte, TirVue};

use super::{Cinema, glisser};
use crate::annonces::{Annonce, Annoncer};
use crate::app::{Coupe, Extrapolees, StateRes, Viser, VueRes};
use crate::interface::ChangerSuivi;
use crate::options::{Action, Touches};
use crate::state::ClientState;
use crate::terrain::Terrain;
use crate::vue::{ORBITE_MIN, Vue};

/// Un coup compte pendant ce temps (s) ; coups retenus au plus.
const MEMOIRE: f32 = 3.0;
const COUPS_MAX: usize = 256;
/// Des coups à moins de cela l'un de l'autre (m) sont du même combat ; à moins de cela de son foyer, il dure.
const AUTOUR: f32 = 60.0;
const ALENTOUR: f32 = 160.0;
/// À cette distance de la vue (m), un combat attire deux fois moins la caméra.
const PRES: f32 = 400.0;
/// Le tireur filmé s'est tu : le plan est coupé après ce temps (s), s'il a duré assez pour se lire.
const TU: f32 = 3.0;
const PLAN_MIN: f32 = 2.5;
/// Le combat s'est tu : la caméra en cherche un autre après ce temps (s), et rend la main après celui-là.
const SILENCE: f32 = 10.0;
const FIN: f32 = 25.0;
/// Recul devant un véhicule, un navire ou une pièce d'artillerie, en fois celui devant un soldat.
const RECUL: f32 = 2.3;
/// Hauteur de chaque bande noire, en part de l'écran (%).
const BANDE: f32 = 10.0;
/// Touches qui rendent la main.
const REPRISE: [Action; 4] = [Action::CameraAvant, Action::CameraArriere, Action::CameraGauche, Action::CameraDroite];

/// Un coup parti il y a peu.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Coup {
    de: Pos,
    vers: Pos,
    /// Tiré du sol : il peut être le sujet d'un plan.
    au_sol: bool,
    gros: bool,
    /// Ce qu'il apporte à l'image.
    poids: f32,
    /// Quand (s).
    quand: f32,
}

impl Coup {
    /// Le tir `t`, à l'instant `quand` ; `None` : l'eau d'une lance n'est pas un combat.
    fn de(c: &Catalogue, t: &TirVue, quand: f32) -> Option<Coup> {
        let (arme, m) = c.armes().get(usize::from(t.arme)).zip(crate::state::munition_tir(c, t))?;
        if m.extinction.is_some() {
            return None;
        }
        let gros = arme.tourelle || arme.indirect.is_some() || m.rayon_effet > 0.0;
        let poids = 1.0 + if t.abat { 2.0 } else { 0.0 } + if gros { 4.0 } else { 0.0 };
        Some(Coup { de: t.de, vers: t.vers(), au_sol: t.hauteur == 0, gros, poids, quand })
    }
}

/// Foyer du combat qui attire le plus la caméra depuis `ici` : le coup qu'entoure le plus de feu.
fn foyer(coups: &VecDeque<Coup>, ici: Pos) -> Option<Pos> {
    let force = |c: &Coup| {
        let autour = coups.iter().filter(|x| x.de.distance(c.de) < AUTOUR).map(|x| x.poids).sum::<f32>();
        autour / (1.0 + ici.distance(c.de) / PRES)
    };
    coups.iter().map(|c| (force(c), c.de)).max_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
}

/// Ce que filme un plan : où il est, sa ligne de tir (rad), l'unité qu'on y suit.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sujet {
    numero: Option<u32>,
    ou: Pos,
    axe: f32,
    gros: bool,
}

/// Où est l'œil et ce qu'il regarde.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// D'en haut, en tournant : où l'on est.
    Ensemble,
    /// Derrière le tireur, par-dessus son épaule.
    Epaule,
    /// À côté de lui, au ras du sol, face à la horde.
    RasDuSol,
    /// Le long de sa ligne, de côté.
    Travelling,
    /// Devant lui, qui tire vers la caméra.
    Face,
    /// Une explosion, du côté des nôtres ; son rayon (m).
    Explosion(u16),
}

impl Plan {
    /// Ordre où ils s'enchaînent.
    const SUITE: [Plan; 5] = [Plan::Ensemble, Plan::Epaule, Plan::RasDuSol, Plan::Travelling, Plan::Face];

    /// Sa durée (s).
    fn duree(self) -> f32 {
        match self {
            Plan::Ensemble | Plan::RasDuSol | Plan::Explosion(_) => 5.0,
            Plan::Epaule | Plan::Travelling => 6.0,
            Plan::Face => 4.0,
        }
    }

    /// Le cadre du plan sur `s`, `t` secondes après la coupe ; `cote` : de quel côté du sujet (1 ou -1).
    fn cadre(self, s: &Sujet, cote: f32, t: f32) -> Cadre {
        let k = if s.gros { RECUL } else { 1.0 };
        match self {
            Plan::Ensemble => {
                let distance = if s.gros { 120.0 } else { 80.0 } * (1.0 - 0.02 * t);
                Cadre { centre: s.ou, distance, cap: s.axe + PI + cote * (0.7 + 0.035 * t), inclinaison: 0.32 }
            }
            Plan::Epaule => Cadre::depuis(s, Vec2::new(-3.2 * k, cote * (0.8 * k + 0.04 * t)), 1.9 * k, 0.0, 0.05),
            Plan::RasDuSol => Cadre::depuis(s, Vec2::new(1.2 * k, cote * 1.7 * k), 1.0, -0.12 * cote, -0.02),
            Plan::Travelling => {
                let place = Vec2::new(k * (1.1 * t - 4.0), cote * 11.0 * k);
                Cadre::depuis(s, place, 2.0 * k, -cote * FRAC_PI_2, 0.06)
            }
            Plan::Face => {
                let place = Vec2::new(5.5 * k, cote * 1.3 * k);
                let vers_lui = (-place.y).atan2(-place.x);
                Cadre::depuis(s, place, 1.1 * k, vers_lui, 0.0)
            }
            Plan::Explosion(rayon) => {
                let distance = (5.0 * f32::from(rayon)).clamp(50.0, 220.0);
                Cadre { centre: s.ou, distance, cap: s.axe + PI, inclinaison: 0.14 }
            }
        }
    }
}

/// Ce que demande un plan à la caméra ([`Viser`]).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cadre {
    centre: Pos,
    /// Distance de l'œil au point visé (m).
    distance: f32,
    cap: f32,
    inclinaison: f32,
}

fn sens(angle: f32) -> Vec2 {
    Vec2::from_angle(angle)
}

impl Cadre {
    /// L'œil à `place` de `s` (devant lui, à sa gauche, m), à `hauteur` m du sol, tourné à `azimut` (rad) de la ligne de tir,
    /// le regard baissé de `bas` (rad). La caméra vise un point du sol et ne descend pas sous [`ORBITE_MIN`] : le point est
    /// pris là où cette orbite-là passe par l'œil, et le regard se relève.
    fn depuis(s: &Sujet, place: Vec2, hauteur: f32, azimut: f32, bas: f32) -> Cadre {
        let distance = hauteur / ORBITE_MIN.sin();
        let regard = s.axe + azimut;
        let ecart = sens(s.axe).rotate(place) + sens(regard) * distance * ORBITE_MIN.cos();
        Cadre { centre: s.ou.offset(ecart.to_array()), distance, cap: regard + PI, inclinaison: bas }
    }

    /// Où est l'œil, et sa hauteur au-dessus du point visé (m).
    fn oeil(&self) -> (Pos, f32) {
        let i = self.inclinaison.max(ORBITE_MIN);
        (self.centre.offset((sens(self.cap) * self.distance * i.cos()).to_array()), self.distance * i.sin())
    }

    /// Aucun bâtiment entre l'œil et `sujet`.
    fn degage(&self, terrain: &Terrain, etat: &ClientState, sujet: Pos) -> bool {
        let (oeil, h) = self.oeil();
        let Some(sol) = terrain.altitude(self.centre) else { return true };
        let z = (sol + h).max(terrain.altitude(oeil).unwrap_or(sol) + crate::vue::OEIL_SOL);
        terrain.batiment_regarde(etat, Some((oeil, z)), sujet).is_none()
    }
}

/// Un combat filmé.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scene {
    foyer: Pos,
    sujet: Sujet,
    plan: Plan,
    cote: f32,
    /// Quand le plan a commencé, et quand on a tiré au foyer pour la dernière fois (s).
    debut: f32,
    feu: f32,
    /// Plans depuis le début.
    rang: usize,
}

/// Le réalisateur : ce qu'il entend, ce qu'il filme.
#[derive(Resource, Default)]
pub(crate) struct Realisateur {
    coups: VecDeque<Coup>,
    /// La dernière explosion, son rayon (m), quand (s).
    explosion: Option<(Pos, u16, f32)>,
    /// Dernier tick dont les tirs ont été lus.
    tick: u64,
    scene: Option<Scene>,
}

/// Ce qu'il faut voir du monde pour choisir un plan.
struct Monde<'a> {
    etat: &'a ClientState,
    terrain: &'a Terrain,
    t: f32,
}

impl Realisateur {
    /// Quand a commencé le plan qu'il filme (s) ; `None` : il ne filme pas.
    #[cfg(test)]
    pub(crate) fn plan(&self) -> Option<f32> {
        self.scene.map(|s| s.debut)
    }

    /// Le plus fort combat d'ici ; à défaut, l'alerte de combat la plus proche dans cette projection. `loin` : pas celui-là.
    fn trouver(&self, m: &Monde, ici: Pos, loin: Option<Pos>) -> Option<Pos> {
        let ailleurs = |p: &Pos| loin.is_none_or(|l| l.distance(*p) > ALENTOUR);
        let alertes = m.etat.alertes.iter().filter(|a| a.genre == GenreAlerte::Attaquee).map(|a| a.pos);
        let ici_meme = alertes.filter(|p| p.tile.zone() == ici.tile.zone() && ailleurs(p));
        let alerte = || ici_meme.min_by(|a, b| a.distance(ici).total_cmp(&b.distance(ici)));
        foyer(&self.coups, ici).filter(ailleurs).or_else(alerte)
    }

    /// Un tireur du combat de `foyer`, le `rang`-ième ; à défaut, le lieu lui-même.
    fn sujet(&self, m: &Monde, foyer: Pos, rang: usize) -> Sujet {
        let tireurs = || self.coups.iter().filter(|c| c.au_sol && c.de.distance(foyer) < AUTOUR);
        let n = tireurs().count().max(1);
        let Some(c) = tireurs().nth(rang.wrapping_mul(31) % n) else {
            return Sujet { numero: None, ou: foyer, axe: 0.7, gros: false };
        };
        let ecart = |p: Pos| p.distance(c.de);
        let unite = m.etat.unites.iter().filter(|u| ecart(u.pos) < 6.0);
        let numero = unite.min_by(|a, b| ecart(a.pos).total_cmp(&ecart(b.pos))).map(|u| u.numero);
        let d = c.de.vector_to(c.vers);
        Sujet { numero, ou: c.de, axe: d[1].atan2(d[0]), gros: c.gros }
    }

    /// Coupe : le plan suivant sur le combat de `foyer`, le premier dont un mur ne cache pas le sujet.
    fn couper(&self, m: &Monde, foyer: Pos, rang: usize, feu: f32) -> Scene {
        let sujet = self.sujet(m, foyer, rang);
        let scene = |plan, cote| Scene { foyer, sujet, plan, cote, debut: m.t, feu, rang };
        let vus = (0..Plan::SUITE.len()).map(|k| Plan::SUITE[(rang + k) % Plan::SUITE.len()]);
        // Sans tireur à montrer, le lieu seul.
        let vus = vus.filter(|p| *p == Plan::Ensemble || sujet.numero.is_some());
        let cotes = if rang.is_multiple_of(2) { [1.0, -1.0] } else { [-1.0, 1.0] };
        vus.flat_map(|p| cotes.map(|c| scene(p, c)))
            .find(|s| s.plan.cadre(&sujet, s.cote, 0.0).degage(m.terrain, m.etat, sujet.ou))
            .unwrap_or(scene(Plan::Ensemble, cotes[0]))
    }

    /// Le plan sur une explosion proche du combat filmé, si celui en cours s'est assez lu.
    fn souffle(&mut self, s: &Scene, t: f32) -> Option<Scene> {
        let (ou, rayon, quand) = self.explosion.take_if(|_| !matches!(s.plan, Plan::Explosion(_)))?;
        if t - quand > 1.0 || t - s.debut < PLAN_MIN || ou.distance(s.foyer) > 2.0 * ALENTOUR {
            return None;
        }
        let d = s.foyer.vector_to(ou);
        let sujet = Sujet { numero: None, ou, axe: d[1].atan2(d[0]), gros: false };
        Some(Scene { sujet, plan: Plan::Explosion(rayon), debut: t, ..*s })
    }

    /// La suite de la scène `s` à cette image ; `None` : plus rien à filmer.
    fn suivre(&mut self, m: &Monde, mut s: Scene) -> Option<Scene> {
        let dernier = |p: Pos, r: f32| self.coups.iter().rev().find(|c| c.de.distance(p) < r).map(|c| c.quand);
        s.feu = dernier(s.foyer, ALENTOUR).unwrap_or(s.feu);
        let age = m.t - s.debut;
        let muet = s.sujet.numero.is_some() && dernier(s.sujet.ou, 8.0).is_none_or(|q| m.t - q > TU);
        let (silence, fini) = (m.t - s.feu, age > s.plan.duree() || (muet && age > PLAN_MIN));
        if let Some(x) = self.souffle(&s, m.t) {
            return Some(x);
        }
        if !fini {
            return Some(s);
        }
        let ailleurs = if silence > SILENCE { self.trouver(m, s.foyer, Some(s.foyer)) } else { None };
        match ailleurs {
            Some(p) => Some(self.couper(m, p, 0, m.t)),
            None if silence > FIN => None,
            None => {
                // Le combat bouge : son foyer aussi, d'un plan au suivant.
                let ici = foyer(&self.coups, s.foyer).filter(|p| p.distance(s.foyer) < ALENTOUR);
                Some(self.couper(m, ici.unwrap_or(s.foyer), s.rang + 1, s.feu))
            }
        }
    }
}

/// Une bande noire, en haut ou en bas de l'image.
#[derive(Component)]
pub(super) struct Bande;

/// Écoute les tirs et les explosions, qu'il filme ou non : il sait où aller quand on l'appelle.
pub(super) fn ecouter(etat: Res<StateRes>, temps: Res<Time>, mut r: ResMut<Realisateur>) {
    let (s, t) = (&etat.0, temps.elapsed_secs());
    while r.coups.front().is_some_and(|c| t - c.quand > MEMOIRE) {
        r.coups.pop_front();
    }
    if s.tick_unites == r.tick {
        return;
    }
    let avant = std::mem::replace(&mut r.tick, s.tick_unites);
    let Some(c) = &s.catalogue else { return };
    let neufs = s.tirs.iter().filter(|(_, recu)| *recu > avant);
    r.coups.extend(neufs.filter_map(|(tir, _)| Coup::de(c, tir, t)));
    let trop = r.coups.len().saturating_sub(COUPS_MAX);
    r.coups.drain(..trop);
    let souffles = s.explosions.iter().filter(|(_, recu)| *recu > avant).map(|(x, _)| (x.pos, x.rayon, t));
    r.explosion = souffles.max_by_key(|x| x.1).or(r.explosion);
}

/// Prend la caméra à la touche, filme, et la rend.
pub(super) fn realiser(
    (clavier, touches): (Res<ButtonInput<KeyCode>>, Res<Touches>),
    (etat, ex, terrain): (Res<StateRes>, Res<Extrapolees>, Res<Terrain>),
    (temps, fenetres, vue): (Res<Time>, Query<&Window>, Res<VueRes>),
    (mut cinema, mut r, mut coupe): (ResMut<Cinema>, ResMut<Realisateur>, ResMut<Coupe>),
    (mut viser, mut suivi, mut toast): (MessageWriter<Viser>, MessageWriter<ChangerSuivi>, MessageWriter<Annonce>),
    mut commands: Commands,
    bandes: Query<Entity, With<Bande>>,
) {
    let Some(v) = &vue.0 else { return };
    let m = Monde { etat: &etat.0, terrain: &terrain, t: temps.elapsed_secs() };
    let demande = touches.juste(Action::CameraDeCombat, &clavier);
    let avant = r.scene;
    let bouge = || clavier.just_pressed(KeyCode::Escape) || REPRISE.iter().any(|a| touches.tenue(*a, &clavier));
    let repris = !cinema.actif || demande || bouge();
    let scene = match avant {
        Some(_) if repris => None,
        Some(s) => r.suivre(&m, s),
        None if demande => r.trouver(&m, v.centre, None).map(|p| r.couper(&m, p, 0, m.t)),
        None => return,
    };
    r.scene = scene;
    let Some(s) = &mut r.scene else {
        if avant.is_some() {
            (cinema.actif, cinema.combat) = (false, false);
            bandes.iter().for_each(|e| commands.entity(e).despawn());
        }
        if !repris || avant.is_none() {
            let dit = if avant.is_some() { "Le combat est fini" } else { "Aucun combat à filmer : personne ne tire" };
            toast.montrer(dit.to_owned());
        }
        return;
    };
    if avant.is_none() {
        (cinema.actif, cinema.combat) = (true, true);
        suivi.write(ChangerSuivi(None));
        commands.spawn(bande(true));
        commands.spawn(bande(false));
    }
    coupe.0 |= avant.is_none_or(|a| a.debut != s.debut);
    if let Some(p) = s.sujet.numero.and_then(|n| ex.position(n)) {
        s.sujet.ou = glisser(s.sujet.ou, p, temps.delta_secs());
    }
    let c = s.plan.cadre(&s.sujet, s.cote, m.t - s.debut);
    viser.write(Viser {
        centre: c.centre,
        echelle: Some(Vue::echelle_de(c.distance, crate::app::hauteur(&fenetres))),
        cap: Some(c.cap),
        inclinaison: Some(c.inclinaison),
    });
}

/// La bande du haut, ou celle du bas : l'image d'un film.
fn bande(haut: bool) -> impl Bundle {
    let bord = |ici: bool| if ici { Val::Px(0.0) } else { Val::Auto };
    let place = Node {
        position_type: PositionType::Absolute,
        width: Val::Percent(100.0),
        height: Val::Percent(BANDE),
        top: bord(haut),
        bottom: bord(!haut),
        ..default()
    };
    (Bande, place, BackgroundColor(Color::BLACK), GlobalZIndex(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, u};

    fn coup(x: f32, poids: f32, quand: f32) -> Coup {
        let de = BREST.offset([x, 0.0]);
        Coup { de, vers: de.offset([0.0, 50.0]), au_sol: true, gros: false, poids, quand }
    }

    /// Un tireur en BREST, qui tire vers le nord.
    const TIREUR: Sujet = Sujet { numero: Some(1), ou: BREST, axe: FRAC_PI_2, gros: false };

    #[test]
    fn le_combat_le_plus_vif_l_emporte() {
        let isole = coup(0.0, 1.0, 0.0);
        let groupe = (0..5).map(|k| coup(300.0 + 5.0 * k as f32, 1.0, 0.0));
        let coups: VecDeque<Coup> = [isole].into_iter().chain(groupe).collect();
        assert!(foyer(&coups, BREST).unwrap().distance(BREST) > 290.0);
        // Très loin, il ne vaut plus le détour.
        let coups: VecDeque<Coup> = [isole, coup(9000.0, 5.0, 0.0)].into();
        assert_eq!(foyer(&coups, BREST), Some(BREST));
        assert_eq!(foyer(&VecDeque::new(), BREST), None);
    }

    #[test]
    fn chaque_plan_a_l_oeil_ou_il_faut() {
        // Dans le repère du tireur : devant (nord), à sa gauche (ouest).
        let oeil = |p: Plan, cote: f32| {
            let c = p.cadre(&TIREUR, cote, 0.0);
            let (o, h) = c.oeil();
            let v = BREST.vector_to(o);
            (v[1], -v[0], h, sens(c.cap + PI))
        };
        for cote in [1.0, -1.0] {
            let (devant, gauche, h, regard) = oeil(Plan::Epaule, cote);
            assert!((devant + 3.2).abs() < 0.05 && (gauche - 0.8 * cote).abs() < 0.05, "{devant} {gauche}");
            assert!((h - 1.9).abs() < 0.01 && regard.y > 0.99, "{h} {regard}");
            let (devant, gauche, h, regard) = oeil(Plan::RasDuSol, cote);
            assert!(devant > 1.0 && gauche * cote > 1.5 && (h - 1.0).abs() < 0.01 && regard.y > 0.9);
            // De côté, il regarde la ligne ; de face, le tireur.
            let (_, gauche, _, regard) = oeil(Plan::Travelling, cote);
            assert!((gauche - 11.0 * cote).abs() < 0.1 && regard.x * cote > 0.99, "{gauche} {regard}");
            let (devant, gauche, _, regard) = oeil(Plan::Face, cote);
            let vers_lui = Vec2::new(gauche, -devant).normalize();
            assert!(devant > 5.0 && regard.dot(vers_lui) > 0.999, "{regard} {vers_lui}");
        }
    }

    #[test]
    fn les_plans_s_enchainent_puis_la_main_est_rendue() {
        let (etat, terrain) =
            (ClientState { unites: vec![u(1, 0, [0.0; 2])], ..ClientState::default() }, Terrain::default());
        let mut r = Realisateur::default();
        let monde = |t| Monde { etat: &etat, terrain: &terrain, t };
        assert_eq!(r.trouver(&monde(0.0), BREST, None), None);
        r.coups.push_back(coup(0.0, 1.0, 0.0));
        let foyer = r.trouver(&monde(0.0), BREST, None).unwrap();
        let mut s = r.couper(&monde(0.0), foyer, 0, 0.0);
        assert_eq!((s.plan, s.sujet.numero), (Plan::Ensemble, Some(1)));
        let (mut t, mut plans) = (0.0, vec![s.plan]);
        // Trente secondes de feu : tous les plans, aucun deux fois de suite.
        while t < 30.0 {
            t += 0.1;
            r.coups = [coup(0.0, 1.0, t)].into();
            let suite = r.suivre(&monde(t), s).unwrap();
            if suite.debut != s.debut {
                plans.push(suite.plan);
            }
            s = suite;
        }
        assert!(Plan::SUITE.iter().all(|p| plans.contains(p)) && plans.windows(2).all(|w| w[0] != w[1]), "{plans:?}");
        // Une explosion coupe le plan.
        while t - s.debut < PLAN_MIN + 0.1 {
            t += 0.1;
            r.coups = [coup(0.0, 1.0, t)].into();
            s = r.suivre(&monde(t), s).unwrap();
        }
        r.explosion = Some((BREST.offset([80.0, 0.0]), 20, t));
        s = r.suivre(&monde(t), s).unwrap();
        assert_eq!((s.plan, s.sujet.axe), (Plan::Explosion(20), 0.0));
        // Plus personne ne tire : la main est rendue.
        r.coups.clear();
        let fin = t + FIN + 10.0;
        while let Some(x) = r.suivre(&monde(t), s) {
            (s, t) = (x, t + 0.1);
            assert!(t < fin, "il filme encore");
        }
    }
}
