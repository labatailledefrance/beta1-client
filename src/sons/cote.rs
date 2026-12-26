//! De quel côté vient un bruit : le volume dit sa distance ([`super::volume`]), la stéréo son côté.
//!
//! Un bruit situé est un enfant de la caméra, posé tout contre elle, à gauche ou à droite : l'audio de Bevy n'y change que
//! le partage entre les deux voies. L'oreille la plus éloignée entend encore la moitié : rien ne se perd avec un seul
//! écouteur, ou une seule oreille.

use bevy::audio::{PlaybackSettings, SpatialListener, Volume};
use bevy::prelude::*;

use crate::app::CameraPrincipale;

/// Distance des bruits à la caméra, et entre les deux oreilles (m) : sous un mètre, Bevy n'affaiblit rien.
const RAYON: f32 = 0.5;
const OREILLES: f32 = 0.1;
/// Bevy rend un bruit de face aux trois quarts de son volume : ce qui l'y ramène.
const FACE: f32 = 4.0 / 3.0;

/// Ce que la caméra entend d'un point : à quelle distance (m), et de quel côté, de −1 (à gauche) à 1 (à droite).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Ecoute {
    pub distance: f32,
    pub cote: f32,
}

/// Donne ses oreilles à la caméra du jeu.
pub(super) fn tendre(app: &mut App) {
    app.register_required_components_with::<CameraPrincipale, SpatialListener>(|| SpatialListener::new(OREILLES));
}

/// Ce que la caméra posée en `oeil` entend du point `p`.
pub(super) fn ecouter(oeil: &Transform, p: Vec3) -> Ecoute {
    let vers = p - oeil.translation;
    Ecoute { distance: vers.length(), cote: vers.normalize_or_zero().dot(*oeil.right()).clamp(-1.0, 1.0) }
}

/// Place, dans le repère de la caméra, d'un bruit qui vient de `cote` : de l'autre côté. Si près, rodio donne le plus fort à
/// l'oreille la plus éloignée ; au-delà d'un mètre seulement, l'affaiblissement par la distance la fait taire.
pub(super) fn place(cote: f32) -> Transform {
    Transform::from_translation(RAYON * Vec3::new(-cote, 0.0, -(1.0 - cote * cote).max(0.0).sqrt()))
}

/// Volume à demander pour que `volume` s'entende de face.
pub(super) fn de_face(volume: f32) -> Volume {
    Volume::Linear(volume * FACE)
}

/// Lance un bruit : situé s'il a un côté et qu'il y a une caméra pour l'entendre, partout sinon.
pub(super) fn lancer(
    commands: &mut Commands,
    camera: Option<Entity>,
    (son, volume, cote): (impl Bundle, f32, Option<f32>),
    reglages: PlaybackSettings,
) -> Entity {
    match camera.zip(cote) {
        Some((camera, cote)) => {
            let reglages = PlaybackSettings { volume: de_face(volume), spatial: true, ..reglages };
            commands.spawn((son, reglages, place(cote), ChildOf(camera))).id()
        }
        None => commands.spawn((son, PlaybackSettings { volume: Volume::Linear(volume), ..reglages })).id(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_bruit_vient_de_son_cote() {
        // La caméra regarde vers l'est : le sud est à sa droite.
        let oeil = Transform::from_xyz(100.0, 0.0, 50.0).looking_to(Vec3::X, Vec3::Z);
        let e = |x: f32, y: f32, z: f32| ecouter(&oeil, Vec3::new(x, y, z));
        assert_eq!(e(400.0, 0.0, 50.0), Ecoute { distance: 300.0, cote: 0.0 });
        assert!((e(100.0, -20.0, 50.0).cote - 1.0).abs() < 1e-6 && (e(100.0, 20.0, 50.0).cote + 1.0).abs() < 1e-6);
        assert!(e(100.0, 0.0, 0.0).cote.abs() < 1e-6, "sous elle : de face");
        assert_eq!(e(100.0, 0.0, 50.0), Ecoute { distance: 0.0, cote: 0.0 });
    }

    /// La formule de l'audio de Bevy (rodio, `Spatial::set_positions`), sur les places données : le côté ne change que le
    /// partage. À relire à chaque nouvelle version de rodio, avant de changer celle d'ici.
    #[test]
    fn le_volume_reste_celui_de_la_distance() {
        assert!(include_str!("../../Cargo.lock").contains("name = \"rodio\"\nversion = \"0.22.2\"\n"));
        let voies = |cote: f32| {
            let p = place(cote).translation;
            let [g, d] = [-1.0, 1.0].map(|k| p.distance(Vec3::X * k * OREILLES / 2.0));
            assert!(g.max(d) < 1.0, "au-delà d'un mètre, Bevy affaiblirait");
            [g - d, d - g].map(|x| FACE * ((x / OREILLES + 1.0) / 4.0 + 0.5).min(1.0))
        };
        let [g, d] = voies(0.0);
        assert!((g - 1.0).abs() < 1e-3 && (d - 1.0).abs() < 1e-3, "{g} {d}");
        let [g, d] = voies(1.0);
        assert!((d - FACE).abs() < 0.01 && (g - FACE / 2.0).abs() < 0.01, "à droite : {g} {d}");
        let [g2, d2] = voies(-1.0);
        assert!((g2 - d).abs() < 1e-3 && (d2 - g).abs() < 1e-3);
    }
}
