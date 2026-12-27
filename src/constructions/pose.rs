//! La souris de l'affichage Construction (F2) : ce qui est en main sous elle, jugé comme le
//! serveur le jugera, et l'ordre `Construire` d'un clic (un élément, un plan) ou d'un glisser (une
//! ligne).

use std::collections::{BTreeSet, HashSet};

use bevy::prelude::*;

use beta1_common::catalogue::{Catalogue, Emplacement, Plan, Remise, TypeConstruction};
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};
use beta1_common::piste::{sommaire, tiles_autour};
use beta1_common::protocol::{Consigne, ElementPose, UniteVue};

use super::deplacement;
use super::plan::{self, PlanPose};
use super::{
    Accroche, EPAVE, GLISSER, Ligne, Outil, Placement, Pose, QUART, TERRAIN, Vue, accuse, chaine, emprise_refusee,
    pistes, placer_avec, ponts, sous_voisins, valider_ligne_sur, vues,
};
use crate::annonces::{Annonce, Annoncer};
use crate::app::{GlobeRes, SelectionRes, StateRes, VueRes, point_sous};
use crate::crateres;
use crate::interface::{Affichage, SourisSurInterface};
use crate::reseau::Connection;
use crate::state::{ClientState, ConnectionStatus};
use crate::terrain::Terrain;

/// Voisins examinés pour l'accroche, à moins de cette distance du curseur (m).
const RAYON_VOISINS: f32 = 40.0;
/// Rayon où l'on cherche, parmi les constructions vues, un incinérateur de la même commune (m).
const RAYON_INCINERATEURS: f32 = 3000.0;
/// Rayon où l'on cherche les tronçons des pistes sommaires qui serviraient un emplacement d'avion (m).
const RAYON_PISTES: f32 = 2000.0;
/// Le chantier d'une mairie en ruine se place seul devant sa porte, la réparation d'une voie ferrée sur sa coupure, à
/// moins de cette distance du curseur (m).
const AIMANT: f32 = 40.0;
/// Le déblaiement d'une épave, sur elle : elles sont nombreuses, il faut viser la bonne (m).
const AIMANT_EPAVE: f32 = 8.0;
/// Un seizième de tour, en 1/256 de tour : le pas de R en pose libre.
const PAS_ROTATION: u8 = 16;
/// Un plan est jugé à nouveau quand son pivot bouge de plus que cela (m)…
const PAS_PLAN: f32 = 0.05;
/// … ou au bout de ce temps (s) : zombies, chantiers et relief changent sous lui.
const REVOIR_PLAN: f32 = 0.5;

/// Accusés de pose du serveur : les refus, au joueur qui a posé.
pub(crate) fn accuses(state: Res<StateRes>, mut toast: MessageWriter<Annonce>, mut vu: Local<u64>) {
    let dernier = *vu;
    for (serie, _, elements, refus) in state.0.accuses.iter().filter(|a| a.0 > dernier) {
        if let Some(t) = accuse(*elements, refus) {
            toast.montrer(t);
        }
        *vu = *serie;
    }
}

/// Un incinérateur : un seul par commune ; des fosses communes, autant qu'on veut (A-16).
fn incinerateur(t: &TypeConstruction) -> bool {
    t.traitement.is_some_and(|x| !x.fosse())
}

/// Ce que le client sait du monde, pour juger une pose comme le ferait le serveur.
struct Monde<'a> {
    state: &'a ClientState,
    catalogue: &'a Catalogue,
    terrain: &'a Terrain,
}

impl Monde<'_> {
    fn zombies(&self, p: Pos, rayon: f32) -> Vec<Pos> {
        self.state.zombies.positions(0.0).filter(|z| z.distance(p) < rayon).collect()
    }

    /// Le terrain refuserait-il l'élément ? `sous` : cases sous les voisins ([`sous_voisins`]).
    fn mauvais_terrain(&self, x: &Placement, sous: &HashSet<(TileId, usize)>) -> bool {
        emprise_refusee(self.catalogue, x, sous, |t, k| self.terrain.constructible(t, k))
    }

    /// Le placement, avec le refus que les cratères, les épaves, les pistes, la pente et les incinérateurs de la
    /// commune lui opposeraient.
    fn controler(&self, x: Placement) -> Placement {
        let lieu = || {
            let t = self.catalogue.constructions().get(usize::from(x.genre))?;
            let emprise = Emprise::de(t, x.pos, x.cap);
            if let Some(e) = &t.emplacement {
                self.refus_emplacement(&emprise, e)
            } else if t.piste.is_some_and(|q| self.en_pente(&emprise, q.denivele)) {
                Some("Terrain trop en pente")
            } else if incinerateur(t) && self.commune_servie(x.pos) {
                Some("Un incinérateur est déjà dans cette commune")
            } else {
                match t.remise {
                    Some(Remise::Mairie) => {
                        (!self.ruines().any(|r| emprise.contient(r, 0.0))).then_some("Aucune mairie en ruine ici")
                    }
                    Some(Remise::Epaves) => (!self.terrain.epave_sous(&emprise)).then_some("Aucune épave ici"),
                    _ if x.niveau == 0 => crateres::refus(&self.state.coupures, t, &emprise),
                    _ => None,
                }
            }
        };
        let refus = match x.refus {
            Some(TERRAIN) if self.sur_une_epave(&x) => Some(EPAVE),
            r => r.or_else(lieu),
        };
        Placement { refus, ..x }
    }

    /// Les éléments d'une même pose, avec ces refus-là et ceux des ponts du génie, dont chaque module s'appuie sur ceux
    /// d'avant.
    fn controler_pose(&self, elements: Vec<Placement>, voisins: &[Vue]) -> Vec<Placement> {
        let elements = elements.into_iter().map(|x| self.controler(x));
        let modules = ponts::modules(self.catalogue, voisins);
        ponts::juger(self.catalogue, elements, modules, |t, k| self.terrain.dessous(t, k))
    }

    /// Refus de l'emplacement d'avion `e` posé sur une piste, ou sans piste à sa portée, en dur ou sommaire.
    fn refus_emplacement(&self, emprise: &Emprise, e: &Emplacement) -> Option<&'static str> {
        let p = emprise.centre;
        let sommaires = pistes::sommaires(self.catalogue, &vues(self.state, p, RAYON_PISTES));
        pistes::refus(pistes::autour(self.terrain.pistes_autour(p), &sommaires, p), emprise, e)
    }

    /// Le relief monte de plus de `max` m sous un tronçon de piste.
    fn en_pente(&self, e: &Emprise, max: f32) -> bool {
        sommaire::denivele(e, |q| self.terrain.altitude_d_avant(q.normalized())).is_some_and(|d| d > max)
    }

    /// Un incinérateur, en chantier ou bâti, est déjà dans la commune de `p` (A-16) ; le serveur le dit
    /// par commune, les constructions vues le disent pour celles qu'il n'a pas encore comptées.
    fn commune_servie(&self, p: Pos) -> bool {
        let Some(Some(code)) = self.terrain.commune(p) else { return false };
        let vu = vues(self.state, p, RAYON_INCINERATEURS).iter().any(|v| {
            let t = self.catalogue.constructions().get(usize::from(v.genre));
            t.is_some_and(incinerateur) && self.terrain.commune(v.pos) == Some(Some(code))
        });
        vu || self.state.communes.get(&code).is_some_and(|e| e.incinerateur)
    }

    /// Une épave est sur une des cases de l'élément.
    fn sur_une_epave(&self, x: &Placement) -> bool {
        let t = self.catalogue.constructions().get(usize::from(x.genre));
        t.is_some_and(|t| Emprise::de(t, x.pos, x.cap).cases().iter().any(|c| self.terrain.encombree(c.0, c.1)))
    }

    /// Portes des mairies en ruine (B-02) : là où se posent les chantiers qui les rebâtissent.
    fn ruines(&self) -> impl Iterator<Item = Pos> {
        self.state.depots.iter().filter_map(|d| d.ruine)
    }

    /// Où la remise en état de type `t` se place d'elle-même quand la souris est en `p`.
    fn aimant(&self, t: &TypeConstruction, p: Pos) -> Option<Pos> {
        let autour = tiles_autour(p.tile);
        let (places, portee): (Vec<Pos>, f32) = match t.remise? {
            Remise::Mairie => (self.ruines().collect(), AIMANT),
            Remise::Voie => (autour.flat_map(|v| crateres::voies(&self.state.coupures, v)).collect(), AIMANT),
            Remise::Epaves => (autour.flat_map(|v| self.terrain.epaves(v)).map(|x| x.1.pos).collect(), AIMANT_EPAVE),
            _ => return None,
        };
        let proches = places.into_iter().filter(|r| r.distance(p) < portee);
        proches.min_by(|a, b| a.distance(p).total_cmp(&b.distance(p)))
    }

    /// L'élément `genre` sous la souris en `p` (`libre` : sans accroche ; `dessus` : il s'empile).
    fn element(&self, genre: u16, p: Pos, cap: u8, (libre, dessus): (bool, bool)) -> Option<Placement> {
        let aimant = self.catalogue.constructions().get(usize::from(genre)).and_then(|t| self.aimant(t, p));
        let (p, libre) = (aimant.unwrap_or(p), libre || aimant.is_some());
        let voisins = vues(self.state, p, RAYON_VOISINS);
        let zombies = self.zombies(p, RAYON_VOISINS);
        let altitude = |q| self.terrain.altitude_d_avant(q);
        let mut x = placer_avec(self.catalogue, genre, p, cap, libre, dessus, &voisins, &zombies, altitude)?;
        if x.refus.is_none() && self.mauvais_terrain(&x, &sous_voisins(self.catalogue, &voisins)) {
            x.refus = Some(TERRAIN);
        }
        self.controler_pose(vec![x], &voisins).pop()
    }

    /// La ligne `l` tirée jusqu'en `vers` ; `None` si elle ne change pas.
    fn ligne(&self, l: &Ligne, vers: Pos) -> Option<Ligne> {
        let premier = &l.premier;
        let t = self.catalogue.constructions().get(usize::from(premier.genre))?;
        let centres = chaine(premier.pos, premier.cap, t.longueur, t.largeur, vers);
        if centres == l.centres {
            return None;
        }
        let rayon = centres.iter().map(|c| c.distance(premier.pos)).fold(0.0f32, f32::max) + RAYON_VOISINS;
        let voisins = vues(self.state, premier.pos, rayon);
        let zombies = self.zombies(premier.pos, rayon);
        let elements = valider_ligne_sur(self.terrain, self.catalogue, premier, &centres, &voisins, &zombies);
        let elements = self.controler_pose(elements, &voisins);
        Some(Ligne { premier: premier.clone(), centres, elements })
    }

    /// Le plan d'indice `plan`, son pivot en `pivot`, tourné de `tour`.
    fn plan(&self, plan: u16, pivot: Pos, tour: u8) -> Option<PlanPose> {
        let x = self.catalogue.plans().get(usize::from(plan))?;
        Some(PlanPose { plan: Some(plan), pivot, tour, elements: self.elements(x, pivot, tour) })
    }

    /// Le bloc qu'on déplace, son milieu en `pivot`, tourné de `tour`.
    fn bloc(&self, bloc: &[Vue], pivot: Pos, tour: u8) -> Option<PlanPose> {
        let mut elements = self.elements(&deplacement::plan(bloc)?, pivot, tour);
        deplacement::a_portee(self.catalogue, bloc, &mut elements);
        Some(PlanPose { plan: None, pivot, tour, elements })
    }

    /// Les éléments du plan `x` posé là, chacun jugé.
    fn elements(&self, x: &Plan, pivot: Pos, tour: u8) -> Vec<Placement> {
        let rayon = plan::rayon(self.catalogue, x) + RAYON_VOISINS;
        let voisins = vues(self.state, pivot, rayon);
        let zombies = self.zombies(pivot, rayon);
        let (altitude, constructible) = (|q| self.terrain.altitude_d_avant(q), |t, k| self.terrain.constructible(t, k));
        let elements = plan::valider(self.catalogue, x, (pivot, tour), &voisins, &zombies, altitude, constructible);
        self.controler_pose(elements, &voisins)
    }
}

/// Affichage Construction : juge ce qui est en main sous la souris ; R le fait pivoter, Alt pose
/// librement, Maj empile, un clic bref pose l'élément ou le plan, un glisser trace une ligne posée
/// d'un coup (avec un plan, il déplace la caméra), Échap lâche ce qui est en main.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn poser(
    connection: Option<NonSend<Connection>>,
    (state, vue, globe, terrain, sel): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>, Res<SelectionRes>),
    (affichage, interface, clavier, boutons): (
        Res<Affichage>,
        Res<SourisSurInterface>,
        Res<ButtonInput<KeyCode>>,
        Res<ButtonInput<MouseButton>>,
    ),
    (touches, temps): (Res<crate::options::Touches>, Res<Time>),
    (fenetres, cameras): (Query<&Window>, Query<(&Camera, &GlobalTransform)>),
    mut pose: ResMut<Pose>,
    mut toast: MessageWriter<Annonce>,
    (mut appui, mut jeton, mut revu): (Local<Option<(Vec2, bool)>>, Local<u16>, Local<f32>),
) {
    let actif = *affichage == Affichage::Construction && !globe.actif();
    if actif && clavier.just_pressed(KeyCode::Escape) && pose.posable(*affichage).is_some() {
        pose.prendre(Outil::Aucun);
    }
    let maj = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if actif && touches.juste(crate::options::Action::Tourner, &clavier) {
        // Accroché sur le côté d'un voisin : un quart de tour depuis l'orientation montrée ;
        // en pose libre, un seizième de tour.
        let (depart, pas) = match &pose.placement {
            Some(p) if matches!(p.accroche, Accroche::Cote(_)) => (p.cap, QUART),
            _ => (pose.cap, PAS_ROTATION),
        };
        pose.cap = if maj { depart.wrapping_sub(pas) } else { depart.wrapping_add(pas) };
    }
    let libre = clavier.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let curseur = fenetres.single().ok().and_then(|f| f.cursor_position());
    let (Some(v), Some(catalogue)) = (&vue.0, &state.0.catalogue) else { return };
    // Point du sol sous la souris, hors des panneaux.
    let sol = curseur.filter(|_| actif && !interface.0).and_then(|c| point_sous(c, v, &globe, &terrain, &cameras));
    let monde = Monde { state: &state.0, catalogue, terrain: &terrain };
    // Ce qui est sous la souris (le premier élément d'une ligne en cours ne bouge plus).
    let placement = match (pose.outil, sol) {
        (Outil::Element(genre), Some(p)) => monde.element(genre, p, pose.cap, (libre, maj)),
        _ => None,
    };
    if pose.placement != placement {
        pose.placement = placement;
    }
    let modele = match pose.outil {
        Outil::Plan(k) => Some(Some(k)),
        _ => (!pose.bloc.is_empty()).then_some(None),
    };
    match (modele, sol) {
        (Some(k), Some(p)) => {
            let place = |x: &PlanPose| (x.plan, x.tour) == (k, pose.cap) && x.pivot.distance(p) <= PAS_PLAN;
            let maintenant = temps.elapsed_secs();
            if maintenant - *revu >= REVOIR_PLAN || !pose.plan.as_ref().is_some_and(place) {
                *revu = maintenant;
                pose.plan = match k {
                    Some(k) => monde.plan(k, p, pose.cap),
                    None => monde.bloc(&pose.bloc, p, pose.cap),
                };
            }
        }
        _ if pose.plan.is_some() => pose.plan = None,
        _ => {}
    }
    // Appui : le premier élément d'une ligne, si l'on glisse ; un clic bref le pose seul.
    if boutons.just_pressed(MouseButton::Left) {
        *appui = curseur.filter(|_| !interface.0 && pose.posable(*affichage).is_some() && actif).map(|c| (c, false));
        pose.ligne = appui.and(pose.placement.clone()).map(|premier| Ligne {
            premier: premier.clone(),
            centres: vec![premier.pos],
            elements: vec![premier],
        });
    }
    if let (Some((debut, bouge)), Some(c)) = (appui.as_mut(), curseur) {
        *bouge |= debut.distance(c) > GLISSER;
    }
    // Glisser : les éléments alignés du premier au curseur, revus quand ils changent.
    if boutons.pressed(MouseButton::Left)
        && appui.is_some_and(|(_, bouge)| bouge)
        && let (Some(l), Some(p)) = (&pose.ligne, sol)
        && let Some(revue) = monde.ligne(l, p)
    {
        pose.ligne = Some(revue);
    }
    if !boutons.just_released(MouseButton::Left) {
        return;
    }
    let Some((_, bouge)) = appui.take() else { return };
    let ligne = pose.ligne.take();
    let (elements, source) = match (bouge, ligne, &pose.plan) {
        (true, Some(l), _) => (l.elements, Source::Elements),
        (false, None, Some(p)) => (p.elements.clone(), p.plan.map_or(Source::Bloc(&pose.bloc), Source::Plan)),
        (false, _, _) => (pose.placement.iter().cloned().collect(), Source::Elements),
        (true, None, _) => return,
    };
    let dit = envoyer(connection.as_deref(), &monde, &sel, (&elements, source), &mut jeton);
    // Posé, le bloc n'est plus en main ; là où rien ne tient, il y reste.
    if elements.iter().any(|x| x.refus.is_none()) && !pose.bloc.is_empty() {
        pose.prendre(Outil::Deplacer);
    }
    if let Some(t) = dit {
        toast.montrer(t);
    }
}

/// D'où viennent les éléments d'une pose.
#[derive(Clone, Copy)]
enum Source<'a> {
    /// Un seul, ou une ligne.
    Elements,
    /// Un plan du catalogue.
    Plan(u16),
    /// Des constructions qu'on déplace, dans le même ordre.
    Bloc(&'a [Vue]),
}

/// Envoie ce qui est posable d'une pose (les `elements`, et d'où ils viennent), en une seule zone, et y
/// envoie les bâtisseurs choisis ; rend ce qu'il faut en dire au joueur. D'un bloc, ce qui se pose est à démonter là
/// où il était, dans la même zone ; le reste ne bouge pas.
fn envoyer(
    connexion: Option<&Connection>,
    monde: &Monde,
    sel: &SelectionRes,
    (elements, source): (&[Placement], Source),
    jeton: &mut u16,
) -> Option<String> {
    let bons: Vec<&Placement> = elements.iter().filter(|x| x.refus.is_none()).collect();
    let Some(premier) = bons.first() else {
        return elements.first().map(|x| x.refus.unwrap_or("Refusé").to_owned());
    };
    let Some(connexion) = connexion.filter(|_| monde.state.status == ConnectionStatus::Connected) else {
        warn!("chantier non envoyé : pas de connexion");
        return None;
    };
    let types = monde.catalogue.constructions();
    let genres: BTreeSet<u16> = bons.iter().map(|x| x.genre).collect();
    let bati =
        |u: &UniteVue| genres.iter().filter_map(|g| types.get(usize::from(*g))).any(|t| monde.state.sait_batir(t, u));
    let choisies = monde.state.unites.iter().filter(|u| sel.selection.0.contains(&u.numero));
    let batisseurs = choisies.filter(|u| bati(u)).count();
    let a_poser: Vec<ElementPose> =
        bons.iter().map(|x| ElementPose { construction: x.genre, pos: x.pos, cap: x.cap, niveau: x.niveau }).collect();
    let quittes: Vec<&Vue> = match source {
        Source::Bloc(bloc) => bloc.iter().zip(elements).filter(|(_, x)| x.refus.is_none()).map(|(v, _)| v).collect(),
        _ => Vec::new(),
    };
    let ancien = |v: &&Vue| ElementPose { construction: v.genre, pos: v.pos, cap: v.cap, niveau: v.niveau };
    let anciens: Vec<ElementPose> = quittes.iter().map(ancien).collect();
    let messages = crate::state::construire(sel.selection.0.iter().copied().collect(), &a_poser, &anciens, *jeton);
    *jeton = jeton.wrapping_add(messages.len() as u16);
    let constructions: Vec<u32> = quittes.iter().map(|v| v.numero).collect();
    let demonter = (!constructions.is_empty()).then_some(Consigne::Demonter { constructions, annuler: false });
    let demontage = demonter.and_then(|c| crate::state::ordre(Vec::new(), c));
    if !demontage.into_iter().chain(messages).all(|b| connexion.send(&b)) {
        return None;
    }
    let textes = sel.textes.as_ref();
    let nom = || {
        let sans_texte = || format!("construction {}", premier.genre);
        textes.map_or_else(sans_texte, |x| x.nom_construction(monde.catalogue, premier.genre))
    };
    let quoi = match (source, bons.len()) {
        (Source::Plan(k), n) => {
            let nom = textes.map_or_else(|| format!("plan {k}"), |x| x.nom_plan(monde.catalogue, k));
            format!("{nom} : {n} chantiers")
        }
        (Source::Bloc(_), n) => format!("À déplacer : {n} × {}", nom()),
        (Source::Elements, 1) => format!("Chantier : {}", nom()),
        (Source::Elements, n) => format!("Ligne : {n} × {}", nom()),
    };
    let ecartes = match elements.len() - bons.len() {
        0 => String::new(),
        n => format!(" ({n} impossibles, laissés)"),
    };
    Some(match batisseurs {
        0 => format!("{quoi}{ecartes} — sans bâtisseur"),
        1 => format!("{quoi}{ecartes} — 1 bâtisseur"),
        n => format!("{quoi}{ecartes} — {n} bâtisseurs"),
    })
}
