//! Pistes en service et ponts d'envol (B-07), en surbrillance dans le monde, sur la carte et sur le globe tant que Se poser
//! ou Décoller attend sa cible : d'un trait plein ce qui convient aux aéronefs choisis, en pointillés ce qui ne convient
//! pas (le curseur dit pourquoi, [`crate::designation`]).
//!
//! De près, une piste se cerne ; de loin, où elle ne ferait qu'un trait, un anneau de taille fixe à l'écran la montre.

use bevy::prelude::*;

use beta1_common::geo::Pos;

use super::Affichage;
use super::monde::pointilles;
use super::saisie::SaisieOrdre;
use crate::app::{CameraPrincipale, Extrapolees, GlobeRes, SelectionRes, VueRes, sol};
use crate::charte::{DOUX, ENCRE, PAPIER, alerte};
use crate::commandement::Ordre;
use crate::designation::{Designation, Objet};
use crate::liseres;
use crate::pistes;
use crate::positions::Planche;
use crate::selection::rayon_navire;
use crate::state::StateRes;
use crate::terrain::Terrain;
use crate::vue::Vue;

/// Sous cette longueur à l'écran, une piste se montre d'un anneau (pixels).
const PIXELS_PISTE: f32 = 60.0;
/// Rayon d'un anneau (pixels), et de combien il s'élargit sous le curseur.
const PIXELS_ANNEAU: f32 = 16.0;
const SURVOLE: f32 = 1.35;
/// Écart de son liseré sombre (pixels) : l'un des deux tranche toujours sur le fond (C-08).
const LISERE: f32 = 2.0;
/// Morceaux d'un anneau en pointillés, un sur deux dessiné.
const MORCEAUX: u8 = 16;
/// Pas des traits qui suivent le sol (m), et longueur de ceux des pointillés (pixels).
const PAS: f32 = 50.0;
const PIXELS_TRAIT: f32 = 9.0;

/// Le tour fermé de ces `coins`, un point au moins tous les [`PAS`] mètres : il épouse le sol.
fn tour(coins: &[Pos]) -> Vec<Pos> {
    let mut v = Vec::new();
    for (k, a) in coins.iter().enumerate() {
        let d = a.vector_to(coins[(k + 1) % coins.len()]);
        let n = (d[0].hypot(d[1]) / PAS).ceil().max(1.0);
        v.extend((0..n as u16).map(|i| f32::from(i) / n).map(|t| a.offset([d[0] * t, d[1] * t])));
    }
    v.extend(coins.first());
    v
}

/// De quoi tracer des anneaux de taille fixe à l'écran.
struct Anneaux {
    oeil: Vec3,
    /// Taille d'un pixel à un mètre de l'œil.
    pixel: f32,
}

impl Anneaux {
    /// Longueur à l'écran de `longueur`, vue de face en `p` (pixels).
    fn a_l_ecran(&self, p: Vec3, longueur: f32) -> f32 {
        longueur / (self.pixel * self.oeil.distance(p)).max(f32::MIN_POSITIVE)
    }

    /// Anneau de `pixels` px de rayon autour de `centre`, face à l'œil, et son liseré ; `plein`, ou en pointillés. Il est
    /// avancé vers l'œil de son rayon : le sol n'en cache pas la moitié.
    fn tracer(&self, gizmos: &mut Gizmos, centre: Vec3, pixels: f32, plein: bool, couleur: Color) {
        let vers = self.oeil - centre;
        let (pixel, axe) = (self.pixel * vers.length(), vers.normalize_or(Vec3::Z));
        let ici = Isometry3d::new(centre + axe * pixels * pixel, Quat::from_rotation_arc(Vec3::Z, axe));
        for (rayon, couleur) in [(pixels + LISERE, ENCRE.with_alpha(0.7)), (pixels, couleur)] {
            let rayon = rayon * pixel;
            if plein {
                gizmos.circle(ici, rayon, couleur).resolution(32);
                continue;
            }
            let bord = |k: u8| {
                let a = f32::from(k) / f32::from(MORCEAUX) * std::f32::consts::TAU;
                ici * (Vec2::from_angle(a) * rayon).extend(0.0)
            };
            for k in (0..MORCEAUX).step_by(2) {
                gizmos.line(bord(k), bord(k + 1), couleur);
            }
        }
    }
}

/// Montre les pistes, et les ponts d'envol où se poser, à tout zoom.
pub(super) fn dessiner(
    (vue, globe, terrain): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    (state, sel, ex): (Res<StateRes>, Res<SelectionRes>, Res<Extrapolees>),
    (saisie, affichage, designation): (Res<SaisieOrdre>, Res<Affichage>, Res<Designation>),
    fenetres: Query<&Window>,
    cameras: Query<&GlobalTransform, With<CameraPrincipale>>,
    mut gizmos: Gizmos,
) {
    let poser = match saisie.viser {
        Some(Ordre::SePoser) => true,
        Some(Ordre::Decoller) => false,
        _ => return,
    };
    let (Some(v), Ok(f), Ok(camera)) = (&vue.0, fenetres.single(), cameras.single()) else { return };
    if *affichage != Affichage::Commandement {
        return;
    }
    let s = &state.0;
    let relief = (!globe.actif() && v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let oeil = camera.translation();
    let planche = Planche::new(v, &globe, oeil);
    let place = |p: Pos| Some(planche.pos(p, f32::INFINITY)? + Vec3::Z * relief.map_or(0.0, |t| hauteur(v, t, p)));
    let anneaux = Anneaux { oeil, pixel: 2.0 * (crate::vue::FOV / 2.0).tan() / f.height().max(1.0) };
    let vise = designation.prevision.objet.as_ref();
    let choisis = pistes::choisis(s, &sel.selection.0, &sel.connues.aeronefs(&s.aeronefs));
    // Un hélicoptère se passe de piste.
    let avions = choisis.iter().any(|a| a.voilure().is_some());
    for x in s.pistes.iter().filter(|_| avions) {
        let Some(centre) = place(x.milieu()) else { continue };
        let convient = !poser || pistes::refus(x, &choisis).is_none();
        let coins = pistes::contour(x);
        let couleur = if convient { alerte() } else { DOUX };
        if !globe.actif() && anneaux.a_l_ecran(centre, x.piste.longueur) >= PIXELS_PISTE {
            let bord = tour(&coins);
            if convient {
                liseres::suite(&mut gizmos, v, bord.iter().map(|p| sol(v, relief, *p)), couleur);
            } else {
                pointilles(&mut gizmos, v, relief, &bord, PIXELS_TRAIT * v.echelle, couleur);
            }
            continue;
        }
        let survolee = vise.is_some_and(|o| matches!(o, Objet::Contour(c) if *c == coins));
        let (large, couleur) = if survolee { (SURVOLE, PAPIER) } else { (1.0, couleur) };
        anneaux.tracer(&mut gizmos, centre, PIXELS_ANNEAU * large, convient, couleur);
    }
    if !poser {
        return;
    }
    for (n, genre, pos) in pistes::ponts(s, &choisis) {
        let Some(centre) = place(ex.position(n).unwrap_or(pos)) else { continue };
        let (large, couleur) = if vise == Some(&Objet::Numero(n)) { (SURVOLE, PAPIER) } else { (1.0, alerte()) };
        let coque = anneaux.a_l_ecran(centre, rayon_navire(s.catalogue.as_ref(), genre));
        anneaux.tracer(&mut gizmos, centre, coque.max(PIXELS_ANNEAU) * large, true, couleur);
    }
}

/// Hauteur du sol en `p`, où le trait se pose.
fn hauteur(v: &Vue, terrain: &Terrain, p: Pos) -> f32 {
    sol(v, Some(terrain), p).z
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pistes::tests::piste;

    #[test]
    fn le_tour_d_une_piste_epouse_le_sol() {
        let coins = pistes::contour(&piste(0, 0.0));
        let v = tour(&coins);
        assert_eq!(v.first(), v.last(), "refermé");
        assert!(coins.iter().all(|c| v.contains(c)));
        let traits: Vec<f32> = v.windows(2).map(|w| w[0].distance(w[1])).collect();
        assert!(traits.iter().all(|d| *d <= PAS + 0.1), "{traits:?}");
        assert!((traits.iter().sum::<f32>() - 2.0 * (1200.0 + 30.0)).abs() < 1.0);
    }

    #[test]
    fn un_anneau_garde_sa_taille_a_l_ecran() {
        let a = Anneaux { oeil: Vec3::new(0.0, 0.0, 2_000.0), pixel: 0.001 };
        assert!((a.a_l_ecran(Vec3::ZERO, 1200.0) - 600.0).abs() < 0.1);
        let loin = Anneaux { oeil: Vec3::new(0.0, 0.0, 200_000.0), ..a };
        assert!(loin.a_l_ecran(Vec3::ZERO, 1200.0) < PIXELS_PISTE);
    }
}
