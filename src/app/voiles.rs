//! Ce qui descend sous voile (D-05) : plateformes de largage et parachutistes, en traits quand leurs modèles manquent ou
//! de loin. Leurs modèles sont posés par [`crate::constructions::afficher_plateformes`] ; le parachutiste, lui, est un
//! fantassin comme un autre, pendu à sa voile. L'équipage éjecté d'un avion perdu descend de même : il n'est pas encore
//! une unité, son modèle est celui de son type.

use bevy::prelude::*;

use beta1_common::geo::cap_radians;
use beta1_common::protocol::{PlateformeVue, SousVoile};

use super::{Extrapolees, pied, sol};
use crate::constructions::PlateformesPosees;
use crate::fantassins::{DEFAUT, FantassinsRes, Geste, PoseFantassin};
use crate::state::ClientState;
use crate::terrain::Terrain;
use crate::vue::Vue;

/// Taille minimale à l'écran d'une plateforme sans modèle, comme un aéronef (pixels).
const PIXELS: f32 = super::PIXELS_AERONEF;
/// Voile d'un parachutiste : son rayon, et la hauteur de sa jupe au-dessus de ses pieds (m), comme son modèle.
const RAYON_VOILE: f32 = 4.0;
const HAUTEUR_VOILE: f32 = 7.4;
const EPAULES: f32 = 1.5;

/// Dessine ce qui descend. `posees` : les modèles posés, `None` de loin ; `personnages` : où poser les fantassins.
pub(super) fn dessiner(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    ex: &Extrapolees,
    posees: Option<&PlateformesPosees>,
    (fantassins, poses): (&FantassinsRes, &mut Vec<PoseFantassin>),
    gizmos: &mut Gizmos,
) {
    // De loin, une taille minimale à l'écran.
    let loin = (PIXELS * v.echelle / crate::selection::RAYON_AERONEF).max(1.0);
    for p in &state.plateformes {
        let pos = ex.position(p.numero).unwrap_or(p.pos);
        let bas = sol(v, relief, pos);
        let h = ex.hauteur(p.numero).filter(|_| relief.is_some()).unwrap_or(0.0);
        match p.charge {
            SousVoile::Fret(_) => {
                let k = if posees.is_some_and(|x| x.modeles) { None } else { Some(loin) };
                plateforme(p, bas, h, k, gizmos);
            }
            SousVoile::Parachutiste(_) | SousVoile::Ejecte(_) => {
                let pieds = pied(v, relief, pos) + Vec3::Z * h;
                let (numero, modele) = match p.charge {
                    SousVoile::Parachutiste(unite) => (unite, None),
                    SousVoile::Ejecte(genre) => (p.numero, super::dessin::modele_unite(state, genre)),
                    SousVoile::Fret(_) => (p.numero, None),
                };
                let modele = modele.filter(|m| fantassins.a_modele(m)).unwrap_or(DEFAUT);
                if relief.is_some() && fantassins.a_modele(modele) {
                    let cap = cap_radians(p.cap);
                    let geste = Geste::SousVoile;
                    poses.push(PoseFantassin {
                        numero,
                        place: 0,
                        modele: modele.to_owned(),
                        pieds,
                        cap,
                        pente: 0.0,
                        penche: Quat::IDENTITY,
                        geste,
                    });
                }
                let k = if posees.is_some_and(|x| x.parachute) { None } else { Some(loin) };
                parachutiste(bas, pieds, k, gizmos);
            }
        }
    }
}

/// Un parachutiste, ses pieds en `pieds` : son ombre, et sa voile à l'échelle `traits` si elle est en traits.
fn parachutiste(bas: Vec3, pieds: Vec3, traits: Option<f32>, gizmos: &mut Gizmos) {
    if let Some(k) = traits {
        let voile = Color::srgb(0.55, 0.6, 0.45);
        let jupe = pieds + Vec3::Z * HAUTEUR_VOILE * k;
        gizmos.circle(Isometry3d::from_translation(jupe), RAYON_VOILE * k, voile).resolution(16);
        for a in 0..4 {
            let bord = Vec2::from_angle(a as f32 * std::f32::consts::FRAC_PI_2) * RAYON_VOILE * k;
            gizmos.line(pieds + Vec3::Z * EPAULES * k, jupe + bord.extend(0.0), voile.with_alpha(0.4));
        }
    }
    let ombre = Color::srgba(0.0, 0.0, 0.0, 0.4);
    gizmos.circle(Isometry3d::from_translation(bas), RAYON_VOILE / 2.0 * traits.unwrap_or(1.0), ombre).resolution(12);
}

/// Une plateforme (6 × 2,7 m) à `h` m du sol `bas`, ses suspentes et trois voiles rondes au-dessus ; au sol, la voile
/// affalée à côté (le temps de l'état suivant). `traits` : leur échelle ; `None` : son modèle est posé, il ne reste que
/// l'ombre.
fn plateforme(p: &PlateformeVue, bas: Vec3, h: f32, traits: Option<f32>, gizmos: &mut Gizmos) {
    let caisse = crate::charte::CUIVRE;
    let voile = Color::srgb(0.55, 0.6, 0.45);
    let k = traits.unwrap_or(1.0);
    let c = bas + Vec3::Z * h;
    let cap = Quat::from_rotation_z(cap_radians(p.cap));
    let coins = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y)| c + cap * Vec3::new(3.05 * k * x, 1.35 * k * y, 0.0));
    if traits.is_some() {
        for i in 0..4 {
            gizmos.line(coins[i], coins[(i + 1) % 4], caisse);
            gizmos.line(coins[i], coins[i] + Vec3::Z * 1.2 * k, caisse);
        }
    }
    if h > 1.0 {
        // Trois voiles de 15 m, à 25 m au-dessus, reliées aux coins.
        if traits.is_some() {
            for place in crate::constructions::voiles_en_vol() {
                let centre = c + place.translation * k;
                gizmos.circle(Isometry3d::from_translation(centre), 7.5 * k, voile).resolution(16);
                for coin in &coins {
                    gizmos.line(*coin, centre, voile.with_alpha(0.4));
                }
            }
        }
        let ombre = Color::srgba(0.0, 0.0, 0.0, 0.4);
        gizmos.circle(Isometry3d::from_translation(bas), 4.0 * k, ombre).resolution(12);
    } else if traits.is_some() {
        // Au sol : la voile affalée, une tache allongée sous le vent.
        gizmos.ellipse(
            Isometry3d::from_translation(bas + Vec3::new(10.0 * k, 0.0, 0.0)),
            Vec2::new(8.0 * k, 3.0 * k),
            voile,
        );
    }
}
