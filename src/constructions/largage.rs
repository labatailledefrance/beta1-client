//! Largages (SYSTEMES.md) : la plateforme de fret sous ses trois voiles, puis au sol, où elle
//! devient une construction, ses voiles affalées autour d'elle ; vidée, elle les garde. Le parachute d'une personne, ou
//! d'un drone qu'on récupère, posé au-dessus d'elle ou de lui ([`crate::app`] les dessine).

use std::collections::HashMap;
use std::f32::consts::TAU;

use bevy::prelude::*;

use beta1_common::catalogue::{Catalogue, IdAeronef};
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, cap_radians};
use beta1_common::protocol::{AeronefVue, PhaseVol, SousVoile};

use super::{ModelesConstructions, Prets};
use crate::app::{GlobeRes, VueRes};
use crate::lancement::Mode;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Modèles d'une plateforme de largage, de ses élingues et de ses voiles, ouverte et affalée.
pub(super) const PLATEFORME: &str = "plateforme-largage-lourd";
const ELINGUES: &str = "elingues-largage";
pub(super) const VOILE: &str = "voile-largage";
const VOILE_AFFALEE: &str = "voile-largage-affalee";
/// Parachute d'une personne, ouvert : son origine est à ses pieds.
pub(super) const PARACHUTE: &str = "parachute";

/// Place d'une voile en vol : écart à l'axe et hauteur du centre de sa jupe (m), ceux que le
/// modèle suppose pour que ses suspentes rejoignent les élingues.
const ECART: f32 = 9.0;
const HAUTEUR: f32 = 25.0;
/// Angle entre deux voiles affalées (rad).
const OUVERTURE: f32 = 0.8;
/// Longueur d'une voile affalée, suspentes comprises, et sa demi-largeur (m).
const LONGUEUR_AFFALEE: f32 = 14.0;
const DEMI_LARGEUR_AFFALEE: f32 = 2.5;
/// Part de la lumière qui traverse la toile d'une voile.
pub(super) const TOILE_TRAVERSEE: f32 = 0.35;

/// Hauteur des épaules sur le modèle du parachute : un drone pend de là (m).
const EPAULES: f32 = 1.5;

/// Ce qui pend sous une voile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Pendu {
    Plateforme,
    Personne,
    Drone,
}

/// Ce qui descend sous voile.
struct Descente {
    /// Ce que c'est, et son numéro.
    cle: (Pendu, u32),
    pos: Pos,
    /// Hauteur dessinée au-dessus du sol (m).
    hauteur: f32,
    cap: u8,
    /// Pas encore au sol.
    en_vol: bool,
}

/// Plateformes et parachutes dessinés avec leurs modèles : (racine, en vol) ; vide
/// tant que les modèles manquent (ils restent alors en traits, `app::voiles`).
#[derive(Resource, Default)]
pub(crate) struct PlateformesPosees {
    /// Les modèles sont là : les traits ne dessinent plus que l'ombre.
    pub(crate) modeles: bool,
    /// Le modèle du parachute est là.
    pub(crate) parachute: bool,
    posees: HashMap<(Pendu, u32), (Entity, bool)>,
}

/// Places des trois voiles d'une plateforme en vol, depuis la plateforme : tournées d'un tiers
/// de tour, leurs suspentes se rejoignent au-dessus d'elle.
pub(crate) fn voiles_en_vol() -> [Transform; 3] {
    std::array::from_fn(|j| {
        let a = j as f32 / 3.0 * TAU;
        Transform::from_translation((Vec2::from_angle(a) * ECART).extend(HAUTEUR))
            .with_rotation(Quat::from_rotation_z(a))
    })
}

/// Places des trois voiles affalées, dans le repère de la plateforme : en éventail depuis son
/// bord, d'un côté tiré de son numéro, couchées sur le sol (`sol` : sa hauteur en un point).
fn voiles_au_sol(demi: [f32; 2], numero: u32, sol: impl Fn(Vec2) -> f32) -> [Transform; 3] {
    let cote = (numero % 256) as f32 * 2.4;
    std::array::from_fn(|j| {
        let d = Vec2::from_angle(cote + (j as f32 - 1.0) * OUVERTURE);
        let bord = d * (demi[0] / d.x.abs()).min(demi[1] / d.y.abs());
        let point = |s: f32, t: f32| {
            let p = bord + d * s + d.perp() * t;
            p.extend(sol(p))
        };
        let depart = point(0.0, 0.0);
        let axe = (point(LONGUEUR_AFFALEE, 0.0) - depart).normalize();
        let milieu = LONGUEUR_AFFALEE * 0.6;
        let travers = point(milieu, DEMI_LARGEUR_AFFALEE) - point(milieu, -DEMI_LARGEUR_AFFALEE);
        let haut = axe.cross(travers).normalize();
        Transform::from_translation(depart).with_rotation(Quat::from_mat3(&Mat3::from_cols(axe, haut.cross(axe), haut)))
    })
}

/// Pose les voiles affalées d'une plateforme au sol sous sa racine, à l'altitude `base`.
pub(super) fn poser_voiles_au_sol(
    commands: &mut Commands,
    prets: &Prets,
    terrain: &Terrain,
    racine: Entity,
    e: &Emprise,
    numero: u32,
    base: f32,
) {
    let Some(voile) = prets.modeles.get(VOILE_AFFALEE) else { return };
    let [ax, ay] = e.axe;
    // Hors des tiles chargées : au niveau de la plateforme.
    let sol = |p: Vec2| {
        let monde = e.centre.offset([p.x * ax - p.y * ay, p.x * ay + p.y * ax]);
        terrain.altitude(monde).map_or(0.0, |z| z - base)
    };
    for place in voiles_au_sol(e.demi, numero, sol) {
        voile.poser(commands, racine, place, None);
    }
}

/// Un drone lancé par catapulte redescend sous un parachute.
fn sous_parachute(a: &AeronefVue, c: &Catalogue) -> bool {
    matches!(a.phase, PhaseVol::Descente | PhaseVol::Panne)
        && c.aeronef(IdAeronef(a.genre)).is_some_and(|t| t.catapulte)
}

/// Tout ce qui descend sous voile, là où on le dessine.
fn descentes(state: &StateRes, ex: &crate::app::Extrapolees) -> Vec<Descente> {
    let plateformes = state.0.plateformes.iter().map(|x| {
        let pendu = if matches!(x.charge, SousVoile::Fret(_)) { Pendu::Plateforme } else { Pendu::Personne };
        let recue = f32::from(x.hauteur) / 10.0;
        let hauteur = ex.hauteur(x.numero).unwrap_or(recue);
        let pos = ex.position(x.numero).unwrap_or(x.pos);
        Descente { cle: (pendu, x.numero), pos, hauteur, cap: x.cap, en_vol: recue > 1.0 }
    });
    let drones = state.0.catalogue.iter().flat_map(|c| state.0.aeronefs.iter().filter(move |a| sous_parachute(a, c)));
    let drones = drones.map(|a| {
        let hauteur = ex.hauteur(a.numero).unwrap_or(f32::from(a.hauteur) / 10.0);
        let pos = ex.position(a.numero).unwrap_or(a.pos);
        Descente { cle: (Pendu::Drone, a.numero), pos, hauteur: hauteur - EPAULES, cap: a.cap, en_vol: true }
    });
    plateformes.chain(drones).collect()
}

/// Pose ce qui descend sous voile avec ses modèles : la plateforme chargée, et en vol ses
/// élingues et ses trois voiles ; au sol, la construction (et son dépôt) prend le relais. D'un parachutiste ou d'un drone,
/// sa voile.
#[allow(clippy::too_many_arguments)]
pub(crate) fn afficher_plateformes(
    mut commands: Commands,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    m: Res<ModelesConstructions>,
    mut p: ResMut<PlateformesPosees>,
    mut transforms: Query<&mut Transform>,
    mode: Res<Mode>,
    ex: Res<crate::app::Extrapolees>,
) {
    let modele = |nom: &str| m.prets.as_ref().and_then(|x| x.modeles.get(nom));
    let modeles = modele(PLATEFORME).zip(modele(VOILE));
    let parachute = modele(PARACHUTE);
    (p.modeles, p.parachute) = (modeles.is_some(), modeles.is_some() && parachute.is_some());
    let h = fenetres.single().map_or(720.0, |f| f.height());
    let visible = |v: &crate::vue::Vue| !globe.actif() && v.distance(h) <= crate::relief::VISIBLE;
    let (Some((plateforme, voile)), Some(v)) =
        (modeles, vue.0.as_ref().filter(|v| visible(v) && *mode != Mode::Editeur))
    else {
        for (racine, _) in p.posees.drain().map(|(_, x)| x) {
            commands.entity(racine).despawn();
        }
        return;
    };
    let descentes = descentes(&state, &ex);
    p.posees.retain(|cle, (racine, _)| {
        let garde = descentes.iter().any(|x| x.cle == *cle);
        if !garde {
            commands.entity(*racine).despawn();
        }
        garde
    });
    for x in &descentes {
        let en_vol = x.en_vol;
        // Au cap qu'elle garde au sol, une fois construction.
        let t = Transform::from_translation(crate::app::pied(v, Some(&terrain), x.pos) + Vec3::Z * x.hauteur)
            .with_rotation(Quat::from_rotation_z(cap_radians(x.cap)));
        match p.posees.get(&x.cle) {
            Some((racine, vol)) if *vol == en_vol => {
                if let Ok(mut tr) = transforms.get_mut(*racine) {
                    *tr = t;
                }
            }
            ancienne => {
                if let Some((racine, _)) = ancienne {
                    commands.entity(*racine).despawn();
                }
                let racine = commands.spawn((t, Visibility::Visible)).id();
                let fret = x.cle.0 == Pendu::Plateforme;
                let modele_pendu = if fret { Some(plateforme) } else { parachute };
                if let Some(m) = modele_pendu {
                    m.poser(&mut commands, racine, Transform::IDENTITY, None);
                }
                if en_vol && fret {
                    if let Some(elingues) = modele(ELINGUES) {
                        elingues.poser(&mut commands, racine, Transform::IDENTITY, None);
                    }
                    for place in voiles_en_vol() {
                        voile.poser(&mut commands, racine, place, None);
                    }
                }
                p.posees.insert(x.cle, (racine, en_vol));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les suspentes des trois voiles arrivent au même point, à 5 m au-dessus de la plateforme.
    #[test]
    fn suspentes_rejointes() {
        for place in voiles_en_vol() {
            let noeud = place.transform_point(Vec3::new(-9.0, 0.0, -20.0));
            assert!(noeud.distance(Vec3::new(0.0, 0.0, 5.0)) < 1e-3, "{noeud}");
        }
    }

    /// Les voiles affalées partent du bord de la plateforme et suivent la pente du sol.
    #[test]
    fn voiles_couchees_sur_la_pente() {
        let pente = |p: Vec2| 0.2 * p.x - 0.1 * p.y;
        for numero in [0, 1, 7, 4_000_000_001] {
            for place in voiles_au_sol([3.05, 1.35], numero, pente) {
                let p = place.translation;
                assert!(p.x.abs() < 3.06 && p.y.abs() < 1.36, "{p}");
                assert!((p.x.abs() - 3.05).abs() < 1e-3 || (p.y.abs() - 1.35).abs() < 1e-3, "{p}");
                for coin in [Vec3::ZERO, Vec3::new(14.0, 0.0, 0.0), Vec3::new(8.0, 2.5, 0.0), Vec3::new(8.0, -2.5, 0.0)]
                {
                    let q = place.transform_point(coin);
                    assert!((q.z - pente(q.truncate())).abs() < 1e-3, "{q}");
                }
                assert!((place.rotation * Vec3::Z).z > 0.9, "à l'envers");
            }
        }
    }
}
