//! Ombres du soleil à moindre coût. Bevy redessine à chaque image les cascades d'ombres, chacune avec tout ce qu'elle
//! couvre : c'est la passe la plus chère du jeu. Or une ombre lointaine ne change guère d'une image à l'autre : seule la
//! cascade proche est refaite à chaque image, les autres à tour de rôle, une par image, et chacune dès que la vue en sort.
//!
//! Une cascade gardée reste celle d'avant en entier, matrice comprise : l'ombre d'un mur ne bouge pas, celle d'un véhicule
//! lointain a deux images de retard au plus. Analogie : un cache rafraîchi à tour de rôle, qu'une clé de cache invalide.

use bevy::light::cascade::{Cascade, CascadeShadowConfig, Cascades};
use bevy::light::{DirectionalLightShadowMap, SimulationLightSystems};
use bevy::pbr::{LightEntity, ViewLightEntities, ViewShadowBindings};
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::TextureId;
use bevy::render::{Render, RenderApp, RenderSystems};

use beta1_common::geo::TileId;

use crate::app::{CameraPrincipale, VueRes};
use crate::rendu::Soleil;

/// Marge autour de ce que voit la caméra dans une cascade, en part de sa largeur : elle peut bouger un peu sans en sortir.
const MARGE: f32 = 0.08;
/// Cosinus de l'écart de direction de la lumière qui refait tout (un quart de degré) : une heure imposée, la lune.
const MEME_LUMIERE: f32 = 0.999_99;

/// Cascades que cette image ne redessine pas (bit `k` : la cascade `k`).
#[derive(Resource, ExtractResource, Debug, Clone, Copy, Default, PartialEq)]
#[extract_app(RenderApp)]
struct Gardees(u32);

/// Ce dont dépendent les cascades : le reste changé, aucune ne se garde.
#[derive(Debug, Clone, PartialEq)]
struct Cle {
    camera: Entity,
    origine: TileId,
    carte: usize,
    bornes: Vec<f32>,
}

/// Les cascades telles qu'elles ont été dessinées.
#[derive(Default)]
struct Memoire {
    cle: Option<Cle>,
    lumiere: Vec3,
    cascades: Vec<Cascade>,
    tour: usize,
}

/// La cascade `c` avec sa marge, en largeur et en profondeur, sur une carte de `texels` de côté. Son coin reste sur un
/// multiple de son texel, comme le fait Bevy : l'ombre ne scintille pas quand la caméra avance.
fn elargir(c: &Cascade, texels: f32) -> Cascade {
    let monde_de_lumiere = Mat4 { w_axis: Vec4::W, ..c.world_from_cascade };
    let lumiere_de_monde = monde_de_lumiere.transpose();
    // Bevy donne une largeur entière, que la division ne rend qu'à peu près.
    let largeur = (2.0 / c.clip_from_cascade.x_axis.x).round();
    let largeur = largeur + (largeur * MARGE).ceil();
    let (texel, marge) = (largeur / texels, largeur * MARGE);
    let profondeur = c.clip_from_cascade.z_axis.z.recip() + 2.0 * marge;
    let centre = lumiere_de_monde.transform_point3(c.world_from_cascade.w_axis.truncate());
    let centre = ((centre.xy() / texel).floor() * texel).extend(centre.z + marge);
    let clip_from_cascade = Mat4::from_cols(
        Vec4::X * 2.0 / largeur,
        Vec4::Y * 2.0 / largeur,
        Vec4::Z / profondeur,
        Vec4::new(0.0, 0.0, 1.0, 1.0),
    );
    Cascade {
        world_from_cascade: Mat4 { w_axis: monde_de_lumiere * centre.extend(1.0), ..monde_de_lumiere },
        clip_from_cascade,
        clip_from_world: clip_from_cascade * Mat4 { w_axis: (-centre).extend(1.0), ..lumiere_de_monde },
        texel_size: texel,
    }
}

/// La cascade couvre-t-elle encore ces points du monde ?
fn couvre(c: &Cascade, points: &[Vec3]) -> bool {
    points.iter().all(|p| {
        let q = c.clip_from_world.transform_point3(*p);
        q.x.abs() <= 1.0 && q.y.abs() <= 1.0 && (0.0..=1.0).contains(&q.z)
    })
}

/// Parmi `n` cascades, celles qui se gardent au tour `tour` : ni la première, ni celle dont c'est le tour, ni une dont la
/// vue est sortie.
fn garder(n: usize, tour: usize, couvre: impl Fn(usize) -> bool) -> u32 {
    let refaite = 1 + tour % n.saturating_sub(1).max(1);
    (1..n).filter(|&k| k != refaite && couvre(k)).fold(0, |bits, k| bits | 1 << k)
}

type Lumiere<'w, 's> = Query<
    'w,
    's,
    (&'static DirectionalLight, &'static GlobalTransform, &'static CascadeShadowConfig, &'static mut Cascades),
    With<Soleil>,
>;

/// Rend leur ancienne matrice aux cascades qui se gardent.
fn economiser(
    (vue, carte): (Res<VueRes>, Res<DirectionalLightShadowMap>),
    cameras: Query<(Entity, &GlobalTransform, &Projection), With<CameraPrincipale>>,
    mut lumieres: Lumiere,
    mut memoire: Local<Memoire>,
    mut gardees: ResMut<Gardees>,
) {
    let mut bits = 0;
    if let (Some(v), Ok((camera, oeil, projection)), Ok((lumiere, place, config, mut cascades))) =
        (&vue.0, cameras.single(), lumieres.single_mut())
        && lumiere.shadow_maps_enabled
        && let Some(neuves) = cascades.cascades.get_mut(&camera)
    {
        let m = &mut *memoire;
        let cle = Cle { camera, origine: v.origine, carte: carte.size, bornes: config.bounds.clone() };
        let vers = *place.back();
        let n = neuves.len();
        if m.cle.as_ref() == Some(&cle) && m.cascades.len() == n && m.lumiere.dot(vers) >= MEME_LUMIERE {
            let monde = oeil.to_matrix();
            m.tour += 1;
            bits = garder(n, m.tour, |k| {
                let pres = config.bounds[k - 1] * (1.0 - config.overlap_proportion);
                let coins = projection.get_frustum_corners(-pres, -config.bounds[k]);
                couvre(&m.cascades[k], &coins.map(|p| monde.transform_point3(p.into())))
            });
        } else {
            (m.cle, m.lumiere) = (Some(cle), vers);
            m.cascades.resize(n, Cascade::default());
        }
        for (k, (neuve, gardee)) in neuves.iter_mut().zip(&mut m.cascades).enumerate() {
            if bits >> k & 1 == 0 {
                *gardee = elargir(neuve, carte.size as f32);
            }
            *neuve = gardee.clone();
        }
    } else {
        memoire.cle = None;
    }
    gardees.set_if_neq(Gardees(bits));
}

/// Ôte de la passe des ombres les cascades qui se gardent, sauf si leur carte vient d'être créée (elle est vide).
fn sauter(
    gardees: Res<Gardees>,
    mut vues: Query<(&mut ViewLightEntities, &ViewShadowBindings)>,
    cascades: Query<&LightEntity>,
    mut derniere: Local<Option<TextureId>>,
) {
    let carte = vues.iter().next().map(|(_, b)| b.directional_light_depth_texture.id());
    if std::mem::replace(&mut *derniere, carte) != carte || gardees.0 == 0 {
        return;
    }
    let gardee = |e: Entity| match cascades.get(e) {
        Ok(LightEntity::Directional { cascade_index, .. }) => gardees.0 >> cascade_index & 1 == 1,
        _ => false,
    };
    for (mut lumieres, _) in &mut vues {
        lumieres.lights.retain(|&e| !gardee(e));
    }
}

/// Ombres du soleil gardées d'une image à l'autre.
pub struct OmbresPlugin;

impl Plugin for OmbresPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Gardees>().add_plugins(ExtractResourcePlugin::<Gardees>::default()).add_systems(
            PostUpdate,
            economiser
                .after(SimulationLightSystems::UpdateDirectionalLightCascades)
                .before(SimulationLightSystems::UpdateLightFrusta),
        );
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.init_resource::<Gardees>()
            .add_systems(Render, sauter.after(RenderSystems::PrepareBindGroups).before(RenderSystems::Render));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une cascade de 100 m de large et 40 m de profondeur, telle que Bevy la pose, vue par une lumière qui penche.
    fn cascade() -> Cascade {
        let lumiere = Mat4::from_quat(Quat::from_rotation_x(-0.7));
        let centre = Vec3::new(12.5, -37.5, 20.0);
        let clip_from_cascade = Mat4::from_cols(
            Vec4::X * 2.0 / 100.0,
            Vec4::Y * 2.0 / 100.0,
            Vec4::Z / 40.0,
            Vec4::new(0.0, 0.0, 1.0, 1.0),
        );
        Cascade {
            world_from_cascade: Mat4 { w_axis: lumiere * centre.extend(1.0), ..lumiere },
            clip_from_cascade,
            clip_from_world: clip_from_cascade * Mat4 { w_axis: (-centre).extend(1.0), ..lumiere.transpose() },
            texel_size: 100.0 / 1024.0,
        }
    }

    #[test]
    fn une_cascade_elargie_couvre_ce_qu_elle_couvrait_et_un_peu_plus() {
        let (c, large) = (cascade(), elargir(&cascade(), 1024.0));
        let monde = |p: Vec3| c.world_from_cascade.transform_point3(p);
        let coins = [Vec3::new(-50.0, -50.0, 0.0), Vec3::new(50.0, 50.0, -40.0)].map(monde);
        assert!(couvre(&large, &coins));
        let pas = [Vec3::new(-53.0, 0.0, 5.0), Vec3::new(53.0, 0.0, -45.0)].map(monde);
        assert!(couvre(&large, &pas) && !couvre(&c, &pas), "la caméra a fait trois mètres");
        assert!(!couvre(&large, &[monde(Vec3::new(60.0, 0.0, -20.0))]));
        assert_eq!(large.texel_size, 108.0 / 1024.0);
        // Les trois matrices disent la même chose.
        let aller_retour = large.clip_from_world * large.world_from_cascade * Vec4::new(3.0, -4.0, -5.0, 1.0);
        assert!((aller_retour - large.clip_from_cascade * Vec4::new(3.0, -4.0, -5.0, 1.0)).length() < 1e-4);
    }

    #[test]
    fn les_cascades_lointaines_passent_a_tour_de_role() {
        assert_eq!([0, 1, 2, 3].map(|t| garder(4, t, |_| true)), [0b1100, 0b1010, 0b0110, 0b1100]);
        assert_eq!(garder(4, 0, |k| k != 3), 0b0100, "la vue est sortie de la dernière");
        assert_eq!([garder(1, 5, |_| true), garder(2, 5, |_| true)], [0, 0], "rien à garder");
    }
}
