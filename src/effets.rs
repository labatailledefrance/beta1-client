//! Effets du rendu, chacun allumé ou éteint dans les options ([`crate::options::effets`]). Ceux des matières passent par
//! un tampon que tous les matériaux partagent (`effets.wesl`) : en changer un n'en prépare aucun de nouveau, et un effet
//! éteint vaut zéro. Ceux de la caméra du monde (occlusion ambiante, tonemapping) se posent ici ; la pénombre du soleil,
//! dans [`crate::ciel_rendu`] ; les reflets de l'eau, dans [`crate::reflets`] ; le halo des lumières, dans
//! [`crate::bloom`].

use bevy::asset::uuid_handle;
use bevy::core_pipeline::prepass::NormalPrepass;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::pbr::{ScreenSpaceAmbientOcclusion, ScreenSpaceAmbientOcclusionQualityLevel};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use crate::accessibilite::Accessibilite;
use crate::app::{CameraPrincipale, VueRes};
use crate::options::Graphismes;
use crate::options::effets::{Effet, Effets};

/// Le tampon des effets, le même pour tous les matériaux.
const TAMPON: Handle<ShaderBuffer> = uuid_handle!("6f0c1f5e-3b52-4b0e-9d1c-5a7e1d2c8b41");

/// Le tampon des effets, pour un matériau qui les suit.
pub(crate) fn tampon() -> Handle<ShaderBuffer> {
    TAMPON
}

/// L'image du reflet de la mer, que lisent les matériaux de l'eau et que remplit [`crate::reflets`].
const MIROIR: Handle<Image> = uuid_handle!("b1f7a3a2-54c5-4a0e-8d0c-0f6f7a9e2c17");

/// L'image du reflet de la mer, pour un matériau d'eau.
pub(crate) fn miroir() -> Handle<Image> {
    MIROIR
}

/// Les vagues de la mer et la carte de ce qui les abrite, que lisent ses matériaux et que remplit [`crate::houle`].
const HOULE: Handle<ShaderBuffer> = uuid_handle!("2f3f1c0a-7f4e-4b0b-9a55-6e1d6c1b7a30");
const AGITATION: Handle<ShaderBuffer> = uuid_handle!("a4d5b6f2-1f3e-4a86-8a0a-3c2f5d9e7b11");

/// Les vagues, pour un matériau de la mer.
pub(crate) fn houle() -> Handle<ShaderBuffer> {
    HOULE
}

/// La carte de l'agitation, pour les mêmes.
pub(crate) fn agitation() -> Handle<ShaderBuffer> {
    AGITATION
}

/// Le reflet de la mer est dessiné à cette image : sinon, l'eau montrerait un vieux reflet.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Miroir(pub bool);

/// Le reflet de la mer s'allume, ou s'éteint ([`crate::reflets`]) : l'eau suit à la même image.
#[derive(Message, Debug, Clone, Copy)]
pub(crate) struct Refleter(pub bool);

/// Ce que lit `effets.wesl` : bruit, relief, rugosité et liserés ; puis lumière diffusée, reflets, caustiques et mode
/// épilepsie.
fn valeurs(e: Effets, miroir: Miroir, epilepsie: bool) -> [[f32; 4]; 2] {
    let oui = |x: bool| if x { 1.0 } else { 0.0 };
    let v = |x: Effet| oui(e.a(x));
    [
        [v(Effet::Bruit), v(Effet::Relief), v(Effet::Rugosite), v(Effet::Liseres)],
        [v(Effet::Diffusion), oui(miroir.0), v(Effet::Caustiques), oui(epilepsie)],
    ]
}

/// Rayon (m) de l'occlusion ambiante, vue à `distance` m : de près, sous un véhicule ; de haut, au pied des murs.
fn rayon(distance: f32) -> f32 {
    (0.02 * distance).clamp(0.7, 12.0)
}

/// Écrit les effets des matières quand le joueur les change, ou que le reflet de la mer s'allume ou s'éteint.
pub(crate) fn regler(
    (g, a): (Res<Graphismes>, Res<Accessibilite>),
    mut lus: MessageReader<Refleter>,
    mut miroir: ResMut<Miroir>,
    mut tampons: ResMut<Assets<ShaderBuffer>>,
) {
    if let Some(m) = lus.read().last() {
        miroir.set_if_neq(Miroir(m.0));
    }
    if g.is_changed() || a.is_changed() || miroir.is_changed() {
        let _ = tampons.insert(TAMPON.id(), ShaderBuffer::from(valeurs(g.effets, *miroir, a.epilepsie).to_vec()));
    }
}

/// Pose sur la caméra du monde ce que le joueur veut d'elle.
fn poser(
    (g, vue): (Res<Graphismes>, Res<VueRes>),
    fenetres: Query<&Window>,
    mut cameras: Query<(Entity, &mut Tonemapping, Option<&mut ScreenSpaceAmbientOcclusion>), With<CameraPrincipale>>,
    mut commands: Commands,
) {
    let Ok((camera, mut tons, occlusion)) = cameras.single_mut() else { return };
    tons.set_if_neq(tonemapping(g.effets));
    if !g.effets.a(Effet::Occlusion) {
        if occlusion.is_some() {
            commands.entity(camera).remove::<(ScreenSpaceAmbientOcclusion, NormalPrepass)>();
        }
        return;
    }
    let hauteur = fenetres.single().map_or(720.0, Window::height);
    let rayon = rayon(vue.0.as_ref().map_or(200.0, |v| v.distance(hauteur)));
    let voulue = ScreenSpaceAmbientOcclusion {
        quality_level: ScreenSpaceAmbientOcclusionQualityLevel::Medium,
        radius: rayon,
        constant_object_thickness: 0.35 * rayon,
    };
    match occlusion {
        Some(mut o) => {
            o.set_if_neq(voulue);
        }
        None => {
            commands.entity(camera).insert(voulue);
        }
    }
}

/// Tonemapping d'une vue du monde : ACES, comme un film, ou une courbe douce qui garde les teintes.
pub(crate) fn tonemapping(e: Effets) -> Tonemapping {
    if e.a(Effet::Aces) { Tonemapping::AcesFitted } else { Tonemapping::ReinhardLuminance }
}

/// Couleur linéaire qui s'affiche `c` une fois passée par la courbe de la caméra ([`tonemapping`]) : une brume de la couleur
/// du ciel, que la courbe ne touche pas. Les deux courbes sont celles de Bevy (`tonemapping.wesl`), à l'envers.
pub(crate) fn avant_la_courbe(c: Vec3, e: Effets) -> Vec3 {
    let c = c.clamp(Vec3::ZERO, Vec3::splat(0.95));
    if !e.a(Effet::Aces) {
        let l = c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
        return c / (1.0 - l);
    }
    let film = (SORTIE_ACES.transpose().inverse() * c).clamp(Vec3::ZERO, Vec3::splat(0.98));
    let lumiere = film.map(|y| {
        let (a, b, k) = (1.0 - 0.983729 * y, 0.0245786 - 0.432951 * y, 0.000090537 + 0.238081 * y);
        (-b + (b * b + 4.0 * a * k).sqrt()) / (2.0 * a)
    });
    (ENTREE_ACES.transpose().inverse() * lumiere).max(Vec3::ZERO)
}

/// Matrices de la courbe ACES, une ligne par canal.
const ENTREE_ACES: Mat3 = Mat3::from_cols(
    Vec3::new(0.59719, 0.35458, 0.04823),
    Vec3::new(0.07600, 0.90834, 0.01566),
    Vec3::new(0.02840, 0.13383, 0.83777),
);
const SORTIE_ACES: Mat3 = Mat3::from_cols(
    Vec3::new(1.60475, -0.53108, -0.07367),
    Vec3::new(-0.10208, 1.10813, -0.00605),
    Vec3::new(-0.00327, -0.07276, 1.07602),
);

/// Effets des matières et de la caméra du monde.
pub struct EffetsPlugin;

impl Plugin for EffetsPlugin {
    fn build(&self, app: &mut App) {
        bevy::shader::load_shader_library!(app, "shaders/effets.wesl");
        bevy::shader::load_shader_library!(app, "shaders/houle.wesl");
        bevy::shader::load_shader_library!(app, "shaders/eau.wesl");
        bevy::shader::load_shader_library!(app, "shaders/matieres.wesl");
        // Le tampon existe avant le premier matériau, qui l'attendrait.
        let neutre = ShaderBuffer::from(valeurs(Effets::default(), Miroir(false), false).to_vec());
        let _ = app.world_mut().resource_mut::<Assets<ShaderBuffer>>().insert(TAMPON.id(), neutre);
        app.init_resource::<Miroir>().add_message::<Refleter>().add_systems(PostUpdate, (regler, poser));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les deux courbes de Bevy (`tonemapping.wesl`).
    fn courbe(c: Vec3, e: Effets) -> Vec3 {
        if !e.a(Effet::Aces) {
            return c / (1.0 + c.dot(Vec3::new(0.2126, 0.7152, 0.0722)));
        }
        let v = ENTREE_ACES.transpose() * c;
        let film = (v * (v + 0.0245786) - 0.000090537) / (v * (0.983729 * v + 0.432951) + 0.238081);
        SORTIE_ACES.transpose() * film
    }

    #[test]
    fn la_brume_a_la_couleur_du_ciel_apres_la_courbe() {
        let mut sans = Effets::default();
        sans.mettre(Effet::Aces, false);
        for e in [Effets::default(), sans] {
            for c in [[0.53, 0.72, 0.80], [0.67, 0.46, 0.34], [0.014, 0.022, 0.042]].map(Vec3::from) {
                let vue = courbe(avant_la_courbe(c, e), e);
                assert!((vue - c).abs().max_element() < 0.01, "{c} devient {vue}");
            }
        }
        assert!(avant_la_courbe(Vec3::ONE, Effets::default()).is_finite());
    }

    #[test]
    fn un_effet_eteint_vaut_zero() {
        assert_eq!(valeurs(Effets::default(), Miroir(true), false), [[1.0; 4], [1.0, 1.0, 1.0, 0.0]]);
        assert_eq!(valeurs(Effets::default(), Miroir(false), false)[1], [1.0, 0.0, 1.0, 0.0], "loin de la mer");
        let mut e = Effets::default();
        for x in Effet::TOUS {
            e.mettre(x, false);
        }
        assert_eq!(valeurs(e, Miroir(false), true), [[0.0; 4], [0.0, 0.0, 0.0, 1.0]]);
        e.mettre(Effet::Rugosite, true);
        assert_eq!(valeurs(e, Miroir(false), false)[0], [0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn l_occlusion_grandit_avec_la_distance() {
        assert_eq!([10.0, 100.0, 5000.0].map(rayon), [0.7, 2.0, 12.0]);
    }
}
