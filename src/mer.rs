//! Mer au large (E-01) : une nappe d'eau sous le relief, au niveau des cases de
//! mer des tiles ([`crate::relief::MER`]), qui prolonge l'eau côtière là où il
//! n'y a ni tile ni carte (pleine mer hors des données). Même teinte, même grain
//! et mêmes réglages de matériau que la classe « mer » du sol : lumière du soleil
//! ou de la lune, reflets, ombres et brouillard de Bevy, comme le sol. Le relief
//! la cache là où il existe ; la carte à plat écarte ses pixels de mer hors du
//! globe (`plat.wesl`), pour que la nappe prenne le relais sans couture.
//!
//! Analogie : un fond de page, posé une fois sous toutes les tuiles, au lieu de
//! colorier chaque tuile de mer vide.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::app::{GlobeRes, VueRes};
use crate::rendu::{MatMer, MerExt};
use crate::terrain::Terrain;

/// Sous les cases de mer des tiles (−3 m) : le relief la cache, sans se disputer les pixels.
const PROFONDEUR: f32 = 0.3;
/// Demi-côté minimal de la nappe (m) : au-delà de l'horizon du relief.
const DEMI: f32 = 30_000.0;

/// La nappe et son matériau.
#[derive(Resource, Default)]
struct Nappe {
    entite: Option<Entity>,
}

pub struct MerPlugin;

impl Plugin for MerPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Nappe>().add_systems(Update, poser.after(crate::app::placer_camera));
    }
}

/// Rendu de la classe « mer » du sol : teinte linéaire et force du grain, couche, répétition.
fn reglages() -> (Vec4, Vec4) {
    let r = &crate::sol::CLASSES[usize::from(crate::sol::classe::MER)];
    let c = Color::srgb_u8(r.teinte[0], r.teinte[1], r.teinte[2]).to_linear();
    (Vec4::new(c.red, c.green, c.blue, r.force), Vec4::new(f32::from(r.couche), r.echelle, 0.0, 0.0))
}

/// Crée la nappe quand le grain du sol est connu (reçu ou absent), puis la garde
/// sous la caméra ; cachée sur le globe.
#[allow(clippy::too_many_arguments)]
fn poser(
    mut commands: Commands,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    mut nappe: ResMut<Nappe>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatMer>>,
    mut q: Query<(&mut Transform, &mut Visibility)>,
) {
    let Some(v) = &vue.0 else { return };
    if nappe.entite.is_none() {
        let Some(grain) = terrain.grain_sol() else { return };
        let (teinte, reglage) = reglages();
        let teinte = if grain.is_some() { teinte } else { teinte.with_w(0.0) };
        let base =
            StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 1.0, reflectance: 0.1, ..default() };
        let (miroir, effets) = (crate::effets::miroir(), crate::effets::tampon());
        let m = mats.add(MatMer { base, extension: MerExt { teinte, reglage, grain, miroir, effets } });
        let quad = meshes.add(Plane3d::new(Vec3::Z, Vec2::splat(0.5)));
        let e = commands.spawn((
            Mesh3d(quad),
            MeshMaterial3d(m),
            Transform::default(),
            Visibility::Hidden,
            NotShadowCaster,
        ));
        nappe.entite = Some(e.id());
        return;
    }
    let (Some(e), Ok(f)) = (nappe.entite, fenetres.single()) else { return };
    let Ok((mut t, mut vis)) = q.get_mut(e) else { return };
    let voulue = if globe.actif() { Visibility::Hidden } else { Visibility::Inherited };
    if *vis != voulue {
        *vis = voulue;
    }
    // Centrée sous le point visé, assez grande pour couvrir l'écran jusqu'au plan lointain.
    let c = v.monde(v.centre);
    let demi = DEMI.max(v.distance(f.height()) * 3.0);
    *t = Transform::from_xyz(c[0], c[1], crate::relief::MER - PROFONDEUR).with_scale(Vec3::new(
        2.0 * demi,
        2.0 * demi,
        1.0,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendu_de_la_mer_du_sol() {
        let (teinte, reglage) = reglages();
        let r = &crate::sol::CLASSES[usize::from(crate::sol::classe::MER)];
        assert_eq!((reglage.x, reglage.y, teinte.w), (f32::from(r.couche), r.echelle, r.force));
        assert!(teinte.x < teinte.z, "une eau bleue, sombre");
    }
}
