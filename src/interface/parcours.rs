//! Points de passage (D-02) : Maj tenue, chaque clic droit pose un point ; Maj relâchée, les
//! choisis les rejoignent l'un après l'autre. Un clic sur le premier point referme le parcours :
//! ils y tournent sans fin. Échap l'abandonne.
//!
//! Les aéronefs survolent les points et se posent au dernier ; en boucle, ils tournent jusqu'à leur
//! réserve de carburant, chacun parti d'un point. Un cercle ou un huit : [`super::patrouille`].
//!
//! La suite d'un parcours en cours vient du serveur avec l'itinéraire des unités suivies
//! ([`crate::itineraires`]) : elle est tracée au-delà du point où elles vont.

use bevy::prelude::*;

use beta1_common::geo::Pos;
use beta1_common::protocol::{Consigne, MAX_POINTS_PARCOURS, Parcours};

use super::monde::pointilles;
use super::saisie::SaisieOrdre;
use super::{Affichage, SourisSurInterface, envoyer, formation_choisie};
use crate::annonces::{Annonce, Annoncer};
use crate::app::{Extrapolees, GlobeRes, PIXELS_CLIC, SelectionRes, StateRes, VueRes, point_sous, sol};
use crate::carte_lieux::CarteLieux;
use crate::charte::{AMI, PAPIER};
use crate::commandement::OrdreEnCours;
use crate::designation::{Contexte, Designation, Geste, Objet, Prevision};
use crate::reseau::Connection;
use crate::sons::Retour;
use crate::state::{ClientState, ConnectionStatus};
use crate::terrain::Terrain;

/// Les touches d'un parcours, dites à chaque point posé.
const AIDE: &str = "Maj + clic droit : un autre · sur le premier : en boucle · relâcher Maj : partir · Échap : annuler";

/// Parcours qu'on est en train de poser.
#[derive(Resource, Debug, Default)]
pub struct Trace(Vec<Pos>);

/// Ce que fait un clic droit de plus.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Point {
    /// Poser un point.
    Poser(Pos),
    /// Refermer le parcours sur ce premier point.
    Refermer(Pos),
    /// Rien : il a tous ses points.
    Complet,
}

impl Trace {
    /// Au moins un point est posé.
    pub fn en_cours(&self) -> bool {
        !self.0.is_empty()
    }

    /// Ce que fait un clic droit en `p` (`rayon` : celui du clic).
    fn point(&self, p: Pos, rayon: f32) -> Point {
        match self.0.first() {
            Some(&premier) if self.0.len() > 1 && premier.distance(p) <= rayon => Point::Refermer(premier),
            _ if self.0.len() >= MAX_POINTS_PARCOURS => Point::Complet,
            _ => Point::Poser(p),
        }
    }

    /// L'ordre du parcours posé, qui s'efface ; un seul point est un ordre de rejoindre.
    fn finir(&mut self, boucle: bool) -> Option<Consigne> {
        let points = std::mem::take(&mut self.0);
        if let [but] = points[..] {
            return Some(Consigne::Rejoindre { but });
        }
        (!points.is_empty()).then_some(Consigne::Parcourir(Parcours { points, boucle }))
    }
}

/// Ce que fera le clic droit en `p`, Maj tenue ; `None` : personne ne suivrait ce parcours.
pub(crate) fn prevoir(trace: &Trace, ctx: &Contexte, p: Pos) -> Option<Prevision> {
    if ctx.itinerants().is_empty() {
        return None;
    }
    Some(match trace.point(p, ctx.rayon) {
        Point::Poser(p) => Prevision::droit(Geste::Passage, Objet::Sol(p)),
        Point::Refermer(premier) => Prevision::droit(Geste::Boucler, Objet::Sol(premier)),
        Point::Complet => Prevision::refus("Pas plus de points de passage"),
    })
}

/// Pose les points et envoie l'ordre. Avant [`crate::app::souris_unites`], qui laisse les clics
/// droits avec Maj.
#[allow(clippy::too_many_arguments)]
pub(crate) fn poser(
    connection: Option<NonSend<Connection>>,
    (vue, globe, terrain): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    (state, sel, ex): (Res<StateRes>, Res<SelectionRes>, Res<Extrapolees>),
    fenetres: Query<&Window>,
    cameras: Query<(&'static Camera, &'static GlobalTransform)>,
    (boutons, clavier): (Res<ButtonInput<MouseButton>>, Res<ButtonInput<KeyCode>>),
    (interface, affichage): (Res<SourisSurInterface>, Res<Affichage>),
    (saisie, patrouillage, ciblage, lieux): (
        Res<SaisieOrdre>,
        Res<super::patrouille::Patrouillage>,
        Res<super::dissuasion::Ciblage>,
        Res<CarteLieux>,
    ),
    mut trace: ResMut<Trace>,
    (mut toast, mut retours): (MessageWriter<Annonce>, MessageWriter<Retour>),
) {
    let maj = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let clic = maj && boutons.just_pressed(MouseButton::Right) && !interface.0;
    let Some(v) = vue.0.as_ref().filter(|_| clic || trace.en_cours()) else { return };
    let libre = *affichage == Affichage::Commandement && !patrouillage.actif && !ciblage.actif();
    if !libre || sel.selection.0.is_empty() || clavier.just_pressed(KeyCode::Escape) {
        trace.0.clear();
        return;
    }
    let ctx = Contexte::new(&state.0, &sel, &saisie, &ex, &terrain, (PIXELS_CLIC * v.echelle).max(1.5));
    let itinerants = ctx.itinerants();
    if itinerants.is_empty() {
        trace.0.clear();
        toast.montrer("Points de passage : personne à y envoyer.".to_owned());
        return;
    }
    let curseur = fenetres.single().ok().and_then(|f| f.cursor_position()).filter(|_| clic);
    let point = curseur.and_then(|c| point_sous(c, v, &globe, &terrain, &cameras)).map(|p| trace.point(p, ctx.rayon));
    match point {
        Some(Point::Poser(p)) => {
            trace.0.push(p);
            toast.montrer(format!("Point de passage {} · {AIDE}", trace.0.len()));
        }
        Some(Point::Complet) => toast.montrer(format!("Pas plus de {MAX_POINTS_PARCOURS} points de passage")),
        Some(Point::Refermer(_)) | None => {}
    }
    let boucle = matches!(point, Some(Point::Refermer(_)));
    if maj && !boucle {
        return;
    }
    let Some(consigne) = trace.finir(boucle) else { return };
    if let Some(connection) = connection
        && state.0.status == ConnectionStatus::Connected
    {
        let mut ordres = vec![(itinerants, consigne)];
        let au_sol = crate::entretien::filtrer(&mut ordres, &state.0.aeronefs, |p| lieux.entretient(&state.0, p));
        if let Some(x) = au_sol.or(crate::coques::filtrer(&mut ordres, &state.0.navires)) {
            toast.montrer(x.to_owned());
        }
        envoyer(&connection, ordres, formation_choisie(&state.0, &sel), &mut toast, &mut retours);
    }
}

/// Le même parcours, `(point où l'on va, suite)` : les mêmes points dans le même ordre ; en boucle, où qu'on en soit, les
/// aéronefs d'un même ordre partant de points différents.
fn meme((but_a, a): (Pos, &Parcours), (but_b, b): (Pos, &Parcours)) -> bool {
    let tour = |but, p: &Parcours| -> Vec<Pos> { std::iter::once(but).chain(p.points.iter().copied()).collect() };
    let (x, mut y) = (tour(but_a, a), tour(but_b, b));
    let egaux = |y: &[Pos]| x.iter().zip(y).all(|(p, q)| p.distance(*q) < 1.0);
    let boucles = a.boucle && b.boucle && x.len() == y.len();
    a == b
        || boucles
            && (0..y.len()).any(|_| {
                y.rotate_left(1);
                egaux(&y)
            })
}

/// Suites des parcours que suivent les choisis, chacune une fois : (point où ils vont, suite).
fn suites<'a>(s: &'a ClientState, sel: &SelectionRes) -> Vec<(Pos, &'a Parcours)> {
    let unites = s.unites.iter().map(|u| (u.numero, u.but.unwrap_or(u.pos)));
    let navires = s.navires.iter().map(|n| (n.numero, n.but.unwrap_or(n.pos)));
    let aeronefs = s.aeronefs.iter().map(|a| (a.numero, a.but.unwrap_or(a.pos)));
    let mut vues: Vec<(Pos, &Parcours)> = Vec::new();
    for (n, but) in unites.chain(navires).chain(aeronefs).filter(|(n, _)| sel.selection.0.contains(n)) {
        let Some(suite) = s.itineraires.get(&n).map(|i| &i.suite) else { continue };
        if !suite.points.is_empty() && !vues.iter().any(|x| meme(*x, (but, suite))) {
            vues.push((but, suite));
        }
    }
    vues
}

/// Ordre en cours `o` des choisis, dit `(nom, detail)` : avec la suite de leur parcours, s'ils en
/// suivent un seul.
pub(super) fn annoter(
    s: &ClientState,
    sel: &SelectionRes,
    o: &OrdreEnCours,
    (nom, detail): (&'static str, String),
) -> (&'static str, String) {
    let [(_, suite)] = suites(s, sel)[..] else { return (nom, detail) };
    let detail = match o {
        OrdreEnCours::Rejoindre { .. } => detail,
        // Arrivés, ils attendent les autres pour repartir.
        OrdreEnCours::Tenir => "attend les autres".to_owned(),
        OrdreEnCours::Divers if suite.boucle => "chacun vers son point".to_owned(),
        _ => return (nom, detail),
    };
    let n = suite.points.len();
    if suite.boucle {
        ("Patrouiller", format!("{detail} · en boucle, {} points", n + 1))
    } else {
        ("Points de passage", format!("{detail} · puis {n} point{}", if n > 1 { "s" } else { "" }))
    }
}

/// Trace au sol le parcours qu'on pose, et la suite de ceux que suivent les choisis.
#[allow(clippy::too_many_arguments)]
pub(super) fn dessiner(
    (vue, globe, terrain): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    affichage: Res<Affichage>,
    trace: Res<Trace>,
    d: Res<Designation>,
    fenetres: Query<&Window>,
    mut gizmos: Gizmos,
) {
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    if globe.actif() || *affichage != Affichage::Commandement {
        return;
    }
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let mut tracer = |ligne: &[Pos], points: &[Pos], couleur: Color| {
        pointilles(&mut gizmos, v, relief, ligne, 8.0 * v.echelle, couleur);
        for p in points {
            let centre = Isometry3d::from_translation(sol(v, relief, *p));
            gizmos.circle(centre, (6.0 * v.echelle).max(1.0), couleur).resolution(16);
        }
    };
    for (but, suite) in suites(&state.0, &sel) {
        let retour = suite.boucle.then_some(but);
        let ligne: Vec<Pos> = [but].into_iter().chain(suite.points.iter().copied()).chain(retour).collect();
        tracer(&ligne, &suite.points, AMI);
    }
    if trace.en_cours() {
        // Jusqu'au curseur : le point que poserait le prochain clic.
        let prochain = match &d.prevision {
            Prevision { geste: Geste::Passage | Geste::Boucler, objet: Some(Objet::Sol(p)), .. } => Some(*p),
            _ => None,
        };
        let ligne: Vec<Pos> = trace.0.iter().copied().chain(prochain).collect();
        tracer(&ligne, &trace.0, PAPIER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::itineraires::ItineraireRecu;
    use beta1_common::geo::TileId;
    use beta1_common::protocol::{EtatItineraire, UniteVue};

    const BREST: Pos = Pos { tile: TileId { ix: 145, iy: 6838 }, local: [0.0, 0.0] };

    fn a(x: f32) -> Pos {
        BREST.offset([x, 0.0])
    }

    fn unite(numero: u32) -> UniteVue {
        UniteVue {
            numero,
            genre: 0,
            pos: BREST,
            cap: 0,
            drapeaux: 0,
            but: Some(a(100.0)),
            vehicule: None,
            munitions: [None; 4],
            secondee: false,
            tourelle: None,
            sante: None,
            tache: Default::default(),
        }
    }

    fn choisies(n: &[u32]) -> SelectionRes {
        SelectionRes { selection: crate::selection::Selection(n.iter().copied().collect()), ..default() }
    }

    #[test]
    fn points_poses_puis_ordre() {
        let mut t = Trace::default();
        assert_eq!(t.finir(false), None);
        assert_eq!(t.point(a(0.0), 5.0), Point::Poser(a(0.0)));
        t.0.push(a(0.0));
        // Le premier point ne se referme pas sur lui-même : un second au même endroit.
        assert_eq!(t.point(a(3.0), 5.0), Point::Poser(a(3.0)));
        t.0.push(a(200.0));
        assert_eq!(t.point(a(3.0), 5.0), Point::Refermer(a(0.0)));
        assert_eq!(t.point(a(8.0), 5.0), Point::Poser(a(8.0)));
        let points = vec![a(0.0), a(200.0)];
        assert_eq!(t.finir(true), Some(Consigne::Parcourir(Parcours { points, boucle: true })));
        assert!(!t.en_cours());
        // Un seul point : y aller.
        t.0.push(a(50.0));
        assert_eq!(t.finir(false), Some(Consigne::Rejoindre { but: a(50.0) }));
        // Plein : plus de point, mais il se referme encore.
        t.0 = (0..MAX_POINTS_PARCOURS).map(|k| a(100.0 * k as f32)).collect();
        assert_eq!(t.point(a(5_000.0), 5.0), Point::Complet);
        assert_eq!(t.point(a(0.0), 5.0), Point::Refermer(a(0.0)));
    }

    #[test]
    fn maj_annonce_le_point_pose() {
        let s = ClientState { unites: vec![unite(1)], ..ClientState::default() };
        let (saisie, ex, terrain) = (SaisieOrdre::default(), Extrapolees::default(), Terrain::default());
        let geste = |trace: &Trace, n: &[u32], x: f32| {
            let sel = choisies(n);
            prevoir(trace, &Contexte::new(&s, &sel, &saisie, &ex, &terrain, 5.0), a(x)).map(|p| p.geste)
        };
        assert_eq!(geste(&Trace::default(), &[], 0.0), None, "rien de choisi");
        assert_eq!(geste(&Trace::default(), &[1], 0.0), Some(Geste::Passage));
        let t = Trace(vec![a(0.0), a(200.0)]);
        assert_eq!(geste(&t, &[1], 300.0), Some(Geste::Passage));
        assert_eq!(geste(&t, &[1], 1.0), Some(Geste::Boucler));
    }

    #[test]
    fn la_suite_d_un_parcours_se_dit() {
        let mut s = ClientState { unites: vec![unite(1), unite(2), unite(3)], ..ClientState::default() };
        let suivre = |s: &mut ClientState, n: u32, points: Vec<Pos>, boucle: bool| {
            let suite = Parcours { points, boucle };
            let i = ItineraireRecu { etat: EtatItineraire::Aucun, depart: BREST, points: vec![], suite };
            s.itineraires.insert(n, i);
        };
        let dit = |s: &ClientState, n: &[u32], o: &OrdreEnCours| annoter(s, &choisies(n), o, ("Tenir", "tient".into()));
        suivre(&mut s, 1, vec![a(200.0), a(300.0)], false);
        suivre(&mut s, 2, vec![a(200.0), a(300.0)], false);
        suivre(&mut s, 3, vec![], false);
        let attend = |quoi: &str| format!("attend les autres · {quoi}");
        assert_eq!(dit(&s, &[1, 2], &OrdreEnCours::Tenir), ("Points de passage", attend("puis 2 points")));
        assert_eq!(dit(&s, &[3], &OrdreEnCours::Tenir), ("Tenir", "tient".to_owned()));
        // En boucle, le point où elle va compte aussi.
        suivre(&mut s, 2, vec![a(200.0)], true);
        assert_eq!(dit(&s, &[2], &OrdreEnCours::Tenir), ("Patrouiller", attend("en boucle, 2 points")));
        // Des aéronefs partis chacun de son point : la même boucle, dite une fois.
        let vol = |numero, x| beta1_common::protocol::AeronefVue {
            but: Some(a(x)),
            ..crate::selection::tests::nh90(numero, [0.0, 0.0], beta1_common::protocol::PhaseVol::Croisiere)
        };
        s.aeronefs = vec![vol(4, 0.0), vol(5, 200.0), vol(6, 200.0)];
        suivre(&mut s, 4, vec![a(100.0), a(200.0)], true);
        suivre(&mut s, 5, vec![a(0.0), a(100.0)], true);
        let chacun = "chacun vers son point · en boucle, 3 points".to_owned();
        assert_eq!(dit(&s, &[4, 5], &OrdreEnCours::Divers), ("Patrouiller", chacun));
        // Dans l'autre sens, c'est un autre tour.
        suivre(&mut s, 6, vec![a(100.0), a(0.0)], true);
        assert_eq!(suites(&s, &choisies(&[4, 5, 6])).len(), 2);
        // Deux parcours différents : on ne dit que l'ordre.
        assert_eq!(dit(&s, &[1, 2], &OrdreEnCours::Tenir), ("Tenir", "tient".to_owned()));
        assert_eq!(suites(&s, &choisies(&[1, 2])).len(), 2);
    }
}
