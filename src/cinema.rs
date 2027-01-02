//! Outils de tournage : mode cinéma, captures d'écran, suivi au clavier, trajectoires de
//! caméra par points clés. Toutes les touches se réattribuent (menu d'options).
//!
//! - **Mode cinéma** (H) : l'interface disparaît (panneaux, bandeaux, messages) ; le suivi
//!   d'une unité devient doux (la caméra glisse vers elle au lieu de s'y accrocher).
//! - **Capture** (F12) : l'image de la fenêtre, à sa définition, dans `captures/` du cache.
//! - **Suivre** (J) : la caméra suit les unités choisies, comme un clic sur leur carte.
//! - **Trajectoire** : K ajoute la vue courante comme point clé ; Y joue la trajectoire
//!   (ou l'arrête), [`DUREE_SEGMENT`] secondes d'un point au suivant, en courbe douce ;
//!   N l'efface.
//! - **Caméra libre lissée** : en mode cinéma, la caméra prend de l'élan au clavier et
//!   s'arrête en glissant ([`INERTIE`]), et la molette zoome en douceur vers le centre.
//! - **Caméra de combat** (Z) : elle trouve le combat le plus vif et le filme ([`realisateur`]).

use bevy::prelude::*;

use beta1_common::geo::Pos;

use crate::annonces::{Annonce, Annoncer};
use crate::app::{SelectionRes, VueRes};
use crate::interface::ChangerSuivi;
use crate::options::{Action, Touches};

pub(crate) mod realisateur;

/// Durée d'un segment de trajectoire (s).
pub const DUREE_SEGMENT: f32 = 6.0;
/// Constante de temps du suivi doux (s) : la caméra fait 63 % du chemin en ce temps.
pub const LISSAGE: f32 = 0.8;

/// Constante de temps de la caméra libre en mode cinéma (s) : élan au clavier, zoom à la molette.
pub const INERTIE: f32 = 0.45;

/// Rapproche `actuel` de `voulu` en `dt` secondes, avec la constante de temps `tau` :
/// 63 % du chemin en `tau` secondes, quel que soit le nombre d'images par seconde.
pub fn lisser(actuel: Vec2, voulu: Vec2, dt: f32, tau: f32) -> Vec2 {
    actuel + (voulu - actuel) * (1.0 - (-dt / tau.max(1e-3)).exp())
}

/// Mode cinéma : interface masquée, suivi doux.
#[derive(Resource, Default)]
pub struct Cinema {
    pub actif: bool,
    /// La caméra de combat filme ([`realisateur`]).
    pub combat: bool,
    /// Nœuds d'interface masqués par le mode cinéma, à remontrer.
    masques: Vec<Entity>,
}

/// Un point clé : ce que voit la caméra.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointCle {
    pub centre: Pos,
    pub echelle: f32,
    pub cap: f32,
    pub inclinaison: f32,
}

/// Trajectoire de caméra en cours de pose ou de lecture.
#[derive(Resource, Default)]
pub struct Trajectoire {
    pub points: Vec<PointCle>,
    /// Lecture en cours : secondes écoulées.
    pub lecture: Option<f32>,
}

/// Plugin des outils de tournage (jeu seulement).
pub struct CinemaPlugin;

impl Plugin for CinemaPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Cinema>().init_resource::<Trajectoire>().init_resource::<realisateur::Realisateur>();
        app.add_systems(
            Update,
            (touches, realisateur::ecouter, realisateur::realiser, masquer, jouer)
                .chain()
                .after(crate::interface::suivre)
                .before(crate::app::viser)
                .run_if(crate::chargement::jeu_ouvert)
                .in_set(crate::etapes::CommandesDuJeu),
        );
    }
}

/// Écart d'angle le plus court de `a` à `b` (radians).
fn ecart_angle(a: f32, b: f32) -> f32 {
    (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// Catmull-Rom (centripète simplifiée : uniforme) entre `p1` et `p2`, à `t` dans [0, 1].
fn catmull(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * (2.0 * p1 + (p2 - p0) * t + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2 + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t3)
}

/// Vue de la trajectoire `points` à `s` secondes : courbe passant par chaque point (centre
/// en Catmull-Rom, échelle en logarithme), cap et inclinaison lissés ; `None` après la fin.
pub fn vue_a(points: &[PointCle], s: f32) -> Option<PointCle> {
    let n = points.len();
    if n == 0 {
        return None;
    }
    if n == 1 {
        return (s <= DUREE_SEGMENT).then_some(points[0]);
    }
    let segment = (s / DUREE_SEGMENT).floor() as usize;
    if segment >= n - 1 {
        return None;
    }
    let t = s / DUREE_SEGMENT - segment as f32;
    let get = |k: isize| points[k.clamp(0, n as isize - 1) as usize];
    let k = segment as isize;
    let (a, b, c, d) = (get(k - 1), get(k), get(k + 1), get(k + 2));
    // Positions relatives au point de départ du segment.
    let o = b.centre;
    let v = |p: &PointCle| o.vector_to(p.centre);
    let (va, vb, vc, vd) = (v(&a), v(&b), v(&c), v(&d));
    let x = catmull(va[0], vb[0], vc[0], vd[0], t);
    let y = catmull(va[1], vb[1], vc[1], vd[1], t);
    let e = catmull(a.echelle.ln(), b.echelle.ln(), c.echelle.ln(), d.echelle.ln(), t).exp();
    // Cap et inclinaison : en douceur (smoothstep), par le plus court.
    let u = t * t * (3.0 - 2.0 * t);
    let cap = b.cap + ecart_angle(b.cap, c.cap) * u;
    let inclinaison = b.inclinaison + (c.inclinaison - b.inclinaison) * u;
    Some(PointCle { centre: o.offset([x, y]), echelle: e, cap, inclinaison })
}

/// Touches des outils de tournage.
#[allow(clippy::too_many_arguments)]
fn touches(
    clavier: Res<ButtonInput<KeyCode>>,
    t: Res<Touches>,
    mut cinema: ResMut<Cinema>,
    mut trajectoire: ResMut<Trajectoire>,
    vue: Res<VueRes>,
    sel: Res<SelectionRes>,
    mut suivi: MessageWriter<ChangerSuivi>,
    mut toast: MessageWriter<Annonce>,
    mut commands: Commands,
) {
    if t.juste(Action::Cinema, &clavier) {
        cinema.actif = !cinema.actif;
    }
    if t.juste(Action::Capture, &clavier) {
        let dossier = crate::dossiers::cache().map(|c| c.join("captures"));
        match dossier.map(|d| std::fs::create_dir_all(&d).map(|()| d)) {
            Some(Ok(d)) => {
                let ms =
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |x| x.as_millis());
                let f = d.join(format!("capture-{ms}.png"));
                toast.montrer(format!("Capture : {}", f.display()));
                commands
                    .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
                    .observe(bevy::render::view::screenshot::save_to_disk(f));
            }
            _ => toast.montrer("Capture impossible : pas de dossier de cache".to_owned()),
        }
    }
    if t.juste(Action::SuivreUnite, &clavier) {
        let n = sel.selection.numeros();
        if n.is_empty() {
            suivi.write(ChangerSuivi(None));
        } else {
            suivi.write(ChangerSuivi(Some(n)));
        }
    }
    if t.juste(Action::PointCle, &clavier)
        && let Some(v) = &vue.0
    {
        trajectoire.points.push(PointCle {
            centre: v.centre,
            echelle: v.echelle,
            cap: v.cap,
            inclinaison: v.inclinaison,
        });
        toast.montrer(format!("Trajectoire : point clé {} ajouté", trajectoire.points.len()));
    }
    if t.juste(Action::EffacerTrajectoire, &clavier) {
        trajectoire.points.clear();
        trajectoire.lecture = None;
        toast.montrer("Trajectoire effacée".to_owned());
    }
    if t.juste(Action::Trajectoire, &clavier) {
        if trajectoire.lecture.is_some() {
            trajectoire.lecture = None;
        } else if trajectoire.points.len() >= 2 {
            trajectoire.lecture = Some(0.0);
            suivi.write(ChangerSuivi(None));
        } else {
            toast.montrer("Trajectoire : au moins deux points clés (K)".to_owned());
        }
    }
}

/// Un nœud d'interface de premier niveau, sauf les bandes noires de la caméra de combat.
type Racine = (With<Node>, Without<ChildOf>, Without<realisateur::Bande>);

/// Mode cinéma : masque les nœuds d'interface de premier niveau, et les remontre en sortant.
fn masquer(mut cinema: ResMut<Cinema>, mut racines: Query<(Entity, &mut Visibility), Racine>) {
    if cinema.actif {
        for (e, mut v) in &mut racines {
            if *v != Visibility::Hidden {
                *v = Visibility::Hidden;
                cinema.masques.push(e);
            }
        }
    } else if !cinema.masques.is_empty() {
        for e in std::mem::take(&mut cinema.masques) {
            if let Ok((_, mut v)) = racines.get_mut(e) {
                *v = Visibility::Inherited;
            }
        }
    }
}

/// Lecture de la trajectoire : la vue suit la courbe ; à la fin, elle s'arrête sur le
/// dernier point.
fn jouer(
    temps: Res<Time>,
    mut trajectoire: ResMut<Trajectoire>,
    vue: Res<VueRes>,
    mut viser: MessageWriter<crate::app::Viser>,
) {
    let Some(s) = trajectoire.lecture else { return };
    if vue.0.is_none() {
        return;
    }
    let s = s + temps.delta_secs();
    match vue_a(&trajectoire.points, s) {
        Some(p) => {
            viser.write(crate::app::Viser {
                centre: p.centre,
                echelle: Some(p.echelle),
                cap: Some(p.cap),
                inclinaison: Some(p.inclinaison),
                coupe: false,
            });
            trajectoire.lecture = Some(s);
        }
        None => trajectoire.lecture = None,
    }
}

/// Suivi doux (mode cinéma) : le point visé glisse vers `but` en [`LISSAGE`] secondes.
pub fn glisser(de: Pos, but: Pos, dt: f32) -> Pos {
    let k = 1.0 - (-dt / LISSAGE).exp();
    let d = de.vector_to(but);
    de.offset([d[0] * k, d[1] * k])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elan_lisse() {
        // Une seconde à 60 images par seconde ou à 20 : le même chemin.
        let mut a = Vec2::ZERO;
        for _ in 0..60 {
            a = lisser(a, Vec2::X, 1.0 / 60.0, INERTIE);
        }
        let mut b = Vec2::ZERO;
        for _ in 0..20 {
            b = lisser(b, Vec2::X, 1.0 / 20.0, INERTIE);
        }
        assert!((a - b).length() < 1e-4, "{a} {b}");
        assert!(a.x > 0.85 && a.x < 1.0);
        // Au bout de INERTIE : 63 %.
        assert!((lisser(Vec2::ZERO, Vec2::X, INERTIE, INERTIE).x - 0.632).abs() < 1e-3);
    }
    use beta1_common::geo::TileId;

    const O: Pos = Pos { tile: TileId { ix: 140, iy: 6828 }, local: [0.0, 0.0] };

    fn p(x: f32, e: f32, cap: f32) -> PointCle {
        PointCle { centre: O.offset([x, 0.0]), echelle: e, cap, inclinaison: 0.5 }
    }

    #[test]
    fn trajectoire_par_les_points() {
        let pts = [p(0.0, 1.0, 0.0), p(600.0, 4.0, 1.0), p(1200.0, 1.0, 6.0)];
        // Sur chaque point au début de son segment.
        let a = vue_a(&pts, 0.0).unwrap();
        assert!(a.centre.distance(pts[0].centre) < 0.01 && (a.echelle - 1.0).abs() < 1e-4);
        let b = vue_a(&pts, DUREE_SEGMENT).unwrap();
        assert!(b.centre.distance(pts[1].centre) < 0.01 && (b.echelle - 4.0).abs() < 1e-3);
        // Échelle en logarithme : à mi-chemin, la moyenne géométrique (2).
        let m = vue_a(&[p(0.0, 1.0, 0.0), p(600.0, 4.0, 0.0)], DUREE_SEGMENT / 2.0).unwrap();
        assert!((m.echelle - 2.0).abs() < 1e-3, "{}", m.echelle);
        // Cap par le plus court : de 1 à 6 rad, en reculant (6 − 2π ≈ −0,28).
        let c = vue_a(&pts, DUREE_SEGMENT * 1.5).unwrap();
        assert!(c.cap < 1.0, "{}", c.cap);
        // Fin.
        assert!(vue_a(&pts, 2.0 * DUREE_SEGMENT + 0.1).is_none());
        assert!(vue_a(&[], 0.0).is_none());
    }

    #[test]
    fn suivi_doux() {
        let but = O.offset([100.0, 0.0]);
        let x = glisser(O, but, LISSAGE);
        assert!((O.distance(x) - 63.2).abs() < 0.1);
        assert!(glisser(O, but, 100.0).distance(but) < 0.01);
    }
}
