//! Reflet du monde dans la mer : une seconde caméra, image de celle du joueur sous le plan de la mer, dessine ce que l'eau
//! renvoie dans une petite image que lisent les matériaux de l'eau (`eau.wesl`).
//!
//! La mer se dessine à une altitude fixe, [`relief::MER`], où flottent les navires : la marée ne déplace pas le miroir. Il
//! coûte presque un second rendu du monde, d'où ses limites : 1024 × 576, des objets à moins de [`PORTEE`] m, ni ombre portée,
//! ni prépasse, ni nuages volumétriques, rien de très haut, et la seule partie de l'écran où se voit la mer.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{CameraProjection, CameraUpdateSystems, RenderTarget, SubCameraView, Viewport};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::{Cascades, SimulationLightSystems};
use bevy::math::Vec3A;
use bevy::pbr::DistanceFog;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;

use crate::app::{CALQUE_MONDE, CameraPrincipale, VueRes};
use crate::effets::{self, Refleter};
use crate::options::Graphismes;
use crate::options::effets::Effet;
use crate::relief;
use crate::terrain::Terrain;

/// Taille du reflet (pixels) : les vagues en brouillent les détails.
const TAILLE: UVec2 = UVec2::new(1024, 576);
/// Au-delà (m), un objet ne se reflète pas.
const PORTEE: f32 = 3500.0;
/// Le miroir s'éteint quand la caméra est plus loin (m) du point visé : l'eau n'est plus qu'un aplat.
const HAUT: f32 = 3000.0;
/// Le miroir commence à cette hauteur (m) au-dessus de la mer, qui sinon se refléterait elle-même.
const DESSUS: f32 = 0.05;
/// Marge autour de l'eau visible, en part de l'écran : les vagues lisent le reflet un peu à côté (`eau.wesl`).
const MARGE: f32 = 0.06;
/// Le cadre du reflet s'arrondit à ce nombre de pixels.
const PAS: f32 = 32.0;

/// La caméra du reflet.
#[derive(Component)]
struct CameraMiroir;

/// Projection de la caméra du joueur, coupée au plan de la mer. Bevy donnerait à une projection ordinaire les proportions
/// de l'image où elle dessine ; le reflet garde celles de l'écran, où l'eau le relit pixel pour pixel.
#[derive(Debug, Clone)]
struct Renversee {
    ecran: PerspectiveProjection,
    /// Agrandit le cadre du reflet à toute la vue : ce qui n'y est pas n'est pas dessiné.
    cadrage: Mat4,
}

impl CameraProjection for Renversee {
    fn get_clip_from_view(&self) -> Mat4 {
        self.cadrage * self.ecran.get_clip_from_view()
    }
    fn get_clip_from_view_for_sub(&self, sub_view: &SubCameraView) -> Mat4 {
        self.cadrage * self.ecran.get_clip_from_view_for_sub(sub_view)
    }
    fn update(&mut self, _: f32, _: f32) {}
    fn far(&self) -> f32 {
        self.ecran.far
    }
    fn get_frustum_corners(&self, z_near: f32, z_far: f32) -> [Vec3A; 8] {
        self.ecran.get_frustum_corners(z_near, z_far)
    }
}

/// L'image d'une caméra dans la mer à l'altitude `mer` (m) : sa place, et sa projection, qui ne garde que ce qui est
/// au-dessus de l'eau.
fn renverser(camera: &Transform, p: &PerspectiveProjection, mer: f32) -> (Transform, PerspectiveProjection) {
    let miroir = Mat4::from_translation(2.0 * mer * Vec3::Z) * Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0));
    let bas = camera.rotation.inverse() * Vec3::NEG_Z;
    let coupee = PerspectiveProjection {
        far: p.far.min(PORTEE),
        near_clip_plane: bas.extend(mer - DESSUS - camera.translation.z),
        ..*p
    };
    (Transform::from_matrix(miroir * camera.to_matrix()), coupee)
}

/// Partie de l'écran (de −1 à 1) où une caméra de matrice `ecran` voit ces carrés du plan de la mer : centre, demi-côté.
fn cadre(ecran: Mat4, nappes: impl Iterator<Item = (Vec3, f32)>) -> Option<Rect> {
    /// Devant l'œil : au-delà, un point se projette.
    const DEVANT: f32 = 0.1;
    let mut cadre: Option<Rect> = None;
    for (c, d) in nappes {
        let coins = [(-d, -d), (d, -d), (d, d), (-d, d)].map(|(x, y)| ecran * (c + Vec3::new(x, y, 0.0)).extend(1.0));
        let mut vu: Option<Rect> = None;
        let mut voir = |p: Vec4| {
            let q = p.xy() / p.w;
            vu = Some(vu.map_or(Rect { min: q, max: q }, |r| r.union_point(q)));
        };
        for (k, &a) in coins.iter().enumerate() {
            let b = coins[(k + 1) % 4];
            if a.w >= DEVANT {
                voir(a);
            }
            if (a.w >= DEVANT) != (b.w >= DEVANT) {
                voir(a.lerp(b, (DEVANT - a.w) / (b.w - a.w)));
            }
        }
        let vu = vu.map(|r| r.intersect(Rect::new(-1.0, -1.0, 1.0, 1.0))).filter(|r| !r.is_empty());
        cadre = match (cadre, vu) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (a, b) => a.or(b),
        };
    }
    cadre
}

/// Pixels du reflet que couvre cette partie de l'écran, sa marge comprise, et ce qui l'agrandit à toute la vue.
fn cadrer(r: Rect) -> (Viewport, Mat4) {
    let taille = TAILLE.as_vec2();
    let pixels = |x: f32, y: f32| Vec2::new(x * 0.5 + 0.5, 0.5 - y * 0.5) * taille;
    let bas = (pixels(r.min.x, r.max.y) - MARGE * taille).max(Vec2::ZERO);
    let haut = (pixels(r.max.x, r.min.y) + MARGE * taille).min(taille);
    let (bas, haut) = ((bas / PAS).floor() * PAS, ((haut / PAS).ceil() * PAS).min(taille));
    let (demi, centre) = ((haut - bas) / taille, (haut + bas) / taille - 1.0);
    let cadrage = Mat4::from_scale(Vec3::new(1.0 / demi.x, 1.0 / demi.y, 1.0))
        * Mat4::from_translation(Vec3::new(-centre.x, centre.y, 0.0));
    let vue = Viewport { physical_position: bas.as_uvec2(), physical_size: (haut - bas).as_uvec2(), ..default() };
    (vue, cadrage)
}

fn creer(mut commands: Commands) {
    commands.spawn((
        CameraMiroir,
        Camera3d::default(),
        // Avant toutes les autres, aperçus compris. Le miroir retourne les faces.
        Camera { order: -4, is_active: false, invert_culling: true, ..default() },
        RenderTarget::Image(effets::miroir().into()),
        Msaa::Off,
        Tonemapping::AcesFitted,
        Transform::default(),
        Projection::custom(Renversee { ecran: PerspectiveProjection::default(), cadrage: Mat4::IDENTITY }),
        // Ni la carte à plat, qui le boucherait vue d'en dessous, ni la pluie.
        RenderLayers::layer(CALQUE_MONDE),
    ));
}

type Principale<'w, 's> = Query<
    'w,
    's,
    (&'static Transform, &'static Projection, &'static DistanceFog),
    (With<CameraPrincipale>, Without<CameraMiroir>),
>;
type Reflet<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut Camera, &'static mut Transform, &'static mut Projection, &'static mut Tonemapping),
    With<CameraMiroir>,
>;

/// Place le miroir sous la caméra du joueur, ou l'éteint.
fn suivre(
    (g, vue, terrain): (Res<Graphismes>, Res<VueRes>, Res<Terrain>),
    fenetres: Query<&Window>,
    principale: Principale,
    mut reflet: Reflet,
    mut refleter: MessageWriter<Refleter>,
    mut commands: Commands,
) {
    let Ok((entite, mut camera, mut place, mut projection, mut tons)) = reflet.single_mut() else { return };
    let hauteur = fenetres.single().map_or(720.0, Window::height);
    // Le brouillard n'est posé que sur une vue du sol : ni la carte, ni le globe.
    let vise = vue.0.as_ref().filter(|v| v.distance(hauteur) <= HAUT && g.effets.a(Effet::Reflets));
    let vu = vise.zip(principale.single().ok()).and_then(|(v, (oeil, p, brouillard))| {
        let Projection::Perspective(p) = p else { return None };
        let nappes = terrain.nappes(v.centre.tile).map(|(c, demi)| {
            let [x, y] = v.monde(c);
            (Vec3::new(x, y, relief::MER), demi)
        });
        let eau = cadre(p.get_clip_from_view() * oeil.to_matrix().inverse(), nappes)?;
        Some((oeil, p, brouillard, eau))
    });
    if camera.is_active != vu.is_some() {
        camera.is_active = vu.is_some();
        refleter.write(Refleter(camera.is_active));
    }
    let Some((oeil, p, brouillard, eau)) = vu else { return };
    let (sous, ecran) = renverser(oeil, p, relief::MER);
    let (partie, cadrage) = cadrer(eau);
    *place = sous;
    *projection = Projection::custom(Renversee { ecran, cadrage });
    camera.viewport = Some(partie);
    tons.set_if_neq(effets::tonemapping(g.effets));
    commands.entity(entite).insert(brouillard.clone());
}

/// Pas d'ombre portée dans le reflet : sans cascade à elle, sa vue n'en dessine ni n'en lit aucune.
fn sans_ombres(miroirs: Query<Entity, With<CameraMiroir>>, mut lumieres: Query<&mut Cascades>) {
    for mut lumiere in &mut lumieres {
        for m in &miroirs {
            if let Some(cascades) = lumiere.cascades.get_mut(&m) {
                cascades.clear();
            }
        }
    }
}

/// Reflet du monde dans la mer.
pub struct RefletsPlugin;

impl Plugin for RefletsPlugin {
    fn build(&self, app: &mut App) {
        let image = Image::new_target_texture(TAILLE.x, TAILLE.y, TextureFormat::Rgba8UnormSrgb, None);
        let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(effets::miroir().id(), image);
        app.add_systems(Startup, creer).add_systems(
            PostUpdate,
            (
                suivre.before(TransformSystems::Propagate).before(CameraUpdateSystems).before(effets::regler),
                sans_ombres
                    .after(SimulationLightSystems::UpdateDirectionalLightCascades)
                    .before(SimulationLightSystems::UpdateLightFrusta),
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Où une caméra voit le point `x` : place à l'écran (−1 à 1), profondeur (1 au plus près, 0 à l'infini).
    fn vu(t: &Transform, p: &PerspectiveProjection, x: Vec3) -> Vec3 {
        let clip = p.get_clip_from_view() * t.to_matrix().inverse() * x.extend(1.0);
        assert!(clip.w > 0.0, "derrière l'œil : {x}");
        clip.truncate() / clip.w
    }

    #[test]
    fn le_miroir_montre_ce_que_l_eau_renvoie() {
        let mer = -3.0;
        let oeil = Transform::from_xyz(40.0, -250.0, 120.0).looking_at(Vec3::new(0.0, 30.0, 5.0), Vec3::Z);
        let ecran = PerspectiveProjection { aspect_ratio: 1.6, near: 2.0, far: 9000.0, ..default() };
        let (sous, coupee) = renverser(&oeil, &ecran, mer);
        assert_eq!(coupee.far, PORTEE);
        assert!((sous.translation - Vec3::new(40.0, -250.0, -126.0)).length() < 1e-3, "{}", sous.translation);
        for (x, y) in [(0.0, 0.0), (-60.0, 80.0), (90.0, 300.0)] {
            // Au ras de l'eau, le reflet touche ce qui flotte.
            let (droit, reflete) = (vu(&oeil, &ecran, Vec3::new(x, y, mer)), vu(&sous, &coupee, Vec3::new(x, y, mer)));
            assert!((droit.xy() - reflete.xy()).length() < 1e-3, "{droit} {reflete}");
            // Un mât se reflète la tête en bas, aussi loin sous l'eau qu'il est haut.
            let (haut, bas) = (Vec3::new(x, y, mer + 20.0), Vec3::new(x, y, mer - 20.0));
            assert!((vu(&oeil, &ecran, bas).xy() - vu(&sous, &coupee, haut).xy()).length() < 1e-3);
            // Au-dessus de l'eau, dans l'image ; dessous, coupé.
            assert!((0.0..=1.0).contains(&vu(&sous, &coupee, haut).z), "{}", vu(&sous, &coupee, haut));
            assert!(vu(&sous, &coupee, bas).z > 1.0, "{}", vu(&sous, &coupee, bas));
        }
    }

    #[test]
    fn le_reflet_garde_les_proportions_de_l_ecran() {
        let ecran = PerspectiveProjection { aspect_ratio: 2.4, ..default() };
        let mut p = Renversee { ecran, cadrage: Mat4::IDENTITY };
        p.update(1024.0, 576.0);
        assert_eq!(p.ecran.aspect_ratio, 2.4);
    }

    #[test]
    fn le_miroir_ne_dessine_que_l_eau_visible() {
        let oeil = Transform::from_xyz(0.0, 0.0, 50.0).looking_at(Vec3::new(0.0, 100.0, 40.0), Vec3::Z);
        let ecran = PerspectiveProjection { aspect_ratio: 16.0 / 9.0, near: 1.0, far: 9000.0, ..default() };
        let clip = ecran.get_clip_from_view() * oeil.to_matrix().inverse();
        let vu = |x: f32, y: f32, d: f32| cadre(clip, [(Vec3::new(x, y, 0.0), d)].into_iter());
        assert_eq!((vu(0.0, -500.0, 100.0), vu(3000.0, 500.0, 50.0)), (None, None), "derrière, et hors champ");
        // Sous l'œil et jusqu'au large : toute la largeur, et le bas de l'écran.
        let r = vu(0.0, 0.0, 5000.0).unwrap();
        assert!(r.min.x == -1.0 && r.max.x == 1.0 && r.min.y == -1.0 && (0.1..0.4).contains(&r.max.y), "{r:?}");
        // Une anse au loin : une petite partie de l'image, où un point garde sa place à l'écran.
        let anse = Vec3::new(200.0, 1000.0, 0.0);
        let (v, cadrage) = cadrer(vu(200.0, 1000.0, 50.0).unwrap());
        assert!(v.physical_size.x < 300 && v.physical_size.y < 150, "{v:?}");
        let (droit, coupe) = (clip.project_point3(anse).xy(), (cadrage * clip).project_point3(anse).xy());
        let pixel = |q: Vec2, bas: Vec2, taille: Vec2| bas + Vec2::new(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5) * taille;
        let entier = pixel(droit, Vec2::ZERO, TAILLE.as_vec2());
        let ici = pixel(coupe, v.physical_position.as_vec2(), v.physical_size.as_vec2());
        assert!((entier - ici).length() < 0.05, "{entier} {ici}");
    }
}
