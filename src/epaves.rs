//! Épaves des routes à l'écran (B-05, SYSTEMES.md, véhicules) : les véhicules civils abandonnés que
//! [`crate::terrain`] sème comme le serveur, posés tile par tile autour de la caméra, sur le relief qu'ils ont sous
//! eux. Celles qu'on dégage disparaissent. Elles arrêtent les unités : aucun réglage ne les retire. Avec elles, les
//! bateaux échoués près des ports ([`crate::naufrages`]).

use std::collections::HashMap;
use std::time::Duration;

use beta1_common::catalogue::ReglesEpaves;
use beta1_common::epaves::Epave;
use beta1_common::geo::{Pos, TileId, cap_radians};
use bevy::prelude::*;
use bevy::time::common_conditions::on_timer;

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::carte_lieux::CarteLieux;
use crate::constructions::ModelesConstructions;
use crate::naufrages::{self, Echoue};
use crate::relief;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Du centre d'une tile à la caméra, au plus, pour que ses épaves se posent (m) : elles se voient jusqu'à
/// [`crate::constructions::FIN_EPAVES`].
const PORTEE: f32 = crate::constructions::FIN_EPAVES + 708.0;
/// Une tile posée ne s'en va qu'un peu plus loin qu'elle n'est venue (m).
const RETOUR: f32 = 200.0;
/// Écart entre deux vérifications de ce qui est posé.
const PERIODE: Duration = Duration::from_millis(500);

/// Ce qui est posé dans une tile : le rang de chaque épave et l'altitude (dm) de son centre, puis celle de la grève sous
/// chaque bateau échoué.
type Empreinte = (Vec<(u32, i32)>, Vec<i32>);

/// Les épaves posées d'une tile.
struct Posee {
    racine: Entity,
    echoues: Vec<Echoue>,
    empreinte: Empreinte,
    /// Les ports étaient connus : ses bateaux échoués le sont.
    ports: bool,
}

/// Tiles dont les épaves sont posées.
#[derive(Resource, Default)]
struct Posees(HashMap<TileId, Posee>);

/// Épaves des routes à l'écran.
pub struct EpavesPlugin;

impl Plugin for EpavesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Posees>().add_systems(
            Update,
            (reprendre.run_if(on_timer(PERIODE)), placer, poser).chain().in_set(crate::etapes::EtapeImage::Scene),
        );
    }
}

fn empreinte(terrain: &Terrain, t: TileId, echoues: &[Echoue]) -> Empreinte {
    let altitude = |p: Pos| terrain.fond(p).map_or(0, |z| (z * 10.0).round() as i32);
    let greve = echoues.iter().map(|e| altitude(Pos { tile: t, local: e.pos })).collect();
    (terrain.epaves(t).map(|(rang, x)| (rang, altitude(x.pos))).collect(), greve)
}

/// Origine d'une tile dans le rendu.
fn origine(v: &crate::vue::Vue, t: TileId) -> Vec3 {
    Vec2::from(v.monde(Pos { tile: t, local: [0.0, 0.0] })).extend(0.0)
}

/// Retire les tiles trop loin, et celles où une épave a été dégagée ou le sol creusé sous elle : elles se reposent.
fn reprendre(
    mut commands: Commands,
    mut posees: ResMut<Posees>,
    (vue, terrain, lieux): (Res<VueRes>, Res<Terrain>, Res<CarteLieux>),
    cameras: Query<&Transform, With<CameraPrincipale>>,
) {
    let (Some(v), Ok(camera)) = (&vue.0, cameras.single()) else { return };
    posees.0.retain(|&t, x| {
        let pres = origine(v, t).xy().distance(camera.translation.xy()) < PORTEE + RETOUR;
        let garde = pres && x.ports == lieux.places() && x.empreinte == empreinte(&terrain, t, &x.echoues);
        if !garde {
            commands.entity(x.racine).despawn();
        }
        garde
    });
}

/// Les épaves posées suivent l'origine du rendu quand elle est recalée (C-01), et se cachent sous la carte et le globe.
fn placer(
    posees: Res<Posees>,
    (vue, globe): (Res<VueRes>, Res<GlobeRes>),
    fenetres: Query<&Window>,
    mut places: Query<(&mut Transform, &mut Visibility)>,
) {
    let Some(v) = &vue.0 else { return };
    let visible = visible(v, &globe, &fenetres);
    for (&t, x) in &posees.0 {
        let Ok((mut place, mut vis)) = places.get_mut(x.racine) else { continue };
        place.set_if_neq(Transform::from_translation(origine(v, t)));
        vis.set_if_neq(if visible { Visibility::Inherited } else { Visibility::Hidden });
    }
}

/// Le relief est à l'écran, pas la carte ni le globe.
fn visible(v: &crate::vue::Vue, globe: &GlobeRes, fenetres: &Query<&Window>) -> bool {
    !globe.actif() && v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= relief::VISIBLE
}

/// Pose les épaves de la tile la plus proche qui n'a pas encore les siennes : une tile par image.
fn poser(
    mut commands: Commands,
    mut posees: ResMut<Posees>,
    (etat, vue, globe): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>),
    (terrain, lieux, modeles): (Res<Terrain>, Res<CarteLieux>, Res<ModelesConstructions>),
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
) {
    let (Some(c), Some(v), Ok(camera)) = (&etat.0.catalogue, &vue.0, cameras.single()) else { return };
    let Some(regles) = c.epaves().filter(|_| modeles.prets() && visible(v, &globe, &fenetres)) else { return };
    let absentes = terrain.tiles_a_epaves().chain(terrain.greves()).filter(|t| !posees.0.contains_key(t));
    let distances = absentes.map(|t| (origine(v, t).xy().distance(camera.translation.xy()), t));
    let Some((_, t)) = distances.filter(|x| x.0 < PORTEE).min_by(|a, b| a.0.total_cmp(&b.0)) else { return };
    let racine = commands.spawn((Transform::from_translation(origine(v, t)), Visibility::Inherited)).id();
    let greve = |local| terrain.fond(Pos { tile: t, local });
    let sol = |local| greve(local).unwrap_or(0.0);
    for (_, x) in terrain.epaves(t) {
        if let Some((modele, place)) = assise(regles, x, sol) {
            modeles.poser_modele(&mut commands, racine, modele, place);
        }
    }
    let echoues = naufrages::semer(t, terrain.estran(t), &lieux.ports_autour(&etat.0, t), greve);
    for e in &echoues {
        if let Some(place) = e.place(greve) {
            modeles.poser_modele(&mut commands, racine, e.modele, place);
        }
    }
    let empreinte = empreinte(&terrain, t, &echoues);
    posees.0.insert(t, Posee { racine, echoues, empreinte, ports: lieux.places() });
}

/// Le modèle d'une épave et sa place dans le repère de sa tile : au sol, dans la pente qu'elle a sous elle.
fn assise<'a>(r: &'a ReglesEpaves, x: &Epave, sol: impl Fn([f32; 2]) -> f32) -> Option<(&'a str, Transform)> {
    let m = x.modele(r)?;
    let (sin, cos) = cap_radians(x.cap).sin_cos();
    let en = |long: f32, travers: f32| {
        let p = [x.pos.local[0] + long * cos - travers * sin, x.pos.local[1] + long * sin + travers * cos];
        Vec3::new(p[0], p[1], sol(p))
    };
    let [bouts, flancs] = [m.longueur, m.largeur].map(|d| d / 2.0);
    let (avant, arriere) = (en(bouts, 0.0), en(-bouts, 0.0));
    let axe = (avant - arriere).normalize_or(Vec3::X);
    let haut = axe.cross(en(0.0, flancs) - en(0.0, -flancs)).normalize_or(Vec3::Z);
    let tour = Quat::from_mat3(&Mat3::from_cols(axe, haut.cross(axe), haut));
    Some((m.modele.as_str(), Transform::from_translation((avant + arriere) / 2.0).with_rotation(tour)))
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::{IdRessource, ModeleEpave};

    use super::*;

    #[test]
    fn une_epave_suit_la_pente() {
        let modele = ModeleEpave {
            modele: "epave-break".into(),
            longueur: 4.6,
            largeur: 1.8,
            hauteur: 1.4,
            poids: 1,
            pieces: 1,
            unite: None,
        };
        let r = ReglesEpaves {
            ecart: 40.0,
            parts: [0.1; 6],
            travers: 0.1,
            largeur_min: 5.0,
            libre: 1.6,
            empiete: 1.0,
            cout: 10,
            ressource: IdRessource(0),
            modeles: vec![modele],
            remise: None,
        };
        let pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [100.0, 50.0] };
        // Vers le nord ; le sol monte d'un mètre tous les dix vers l'est, donc sur sa droite.
        let x = Epave { modele: 0, pos, cap: 64, barre: false };
        let (nom, place) = assise(&r, &x, |p| 20.0 + (p[0] - 100.0) / 10.0).unwrap();
        assert_eq!(nom, "epave-break");
        assert!(place.translation.distance(Vec3::new(100.0, 50.0, 20.0)) < 1e-3, "{:?}", place.translation);
        assert!((place.rotation * Vec3::X).distance(Vec3::Y) < 1e-3, "l'avant au nord");
        assert!((place.rotation * -Vec3::Y).distance(Vec3::new(1.0, 0.0, 0.1).normalize()) < 1e-3, "la droite monte");
        assert!(assise(&r, &Epave { modele: 1, ..x }, |_| 0.0).is_none(), "modèle inconnu");
    }
}
