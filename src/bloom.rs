//! Halo des lumières vives (bloom) : ce que l'image a de plus clair déborde sur ce qui l'entoure, comme dans un objectif.
//! Trois petites images (le quart, le huitième et le seizième de l'écran) de ce qui rayonne, puis leur somme rendue à
//! l'image, après le tonemapping et avant la passe pixel art.
//!
//! De jour, seuls rayonnent les pixels presque blancs (éclat du soleil sur l'eau, flammes) ; de nuit, aussi les fenêtres et
//! les lampes. Rien sur la carte, dont le papier est clair, ni en mode épilepsie : un halo agrandit tout ce qui clignote.

use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::{Core3dSystems, FullscreenShader, schedule::Core3d};
use bevy::pbr::DistanceFog;
use bevy::prelude::*;
use bevy::render::extract_component::{
    ComponentUniforms, DynamicUniformIndex, ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin,
};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::texture::{CachedTexture, TextureCache};
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

use crate::accessibilite::Accessibilite;
use crate::app::CameraPrincipale;
use crate::ciel_rendu::Nuit;
use crate::options::Graphismes;
use crate::options::effets::Effet;
use crate::plein_ecran::{self, ParFormat, Portee, description, dessiner, effacer};

/// Le halo, posé sur la caméra du monde : sans ce composant, pas de passe.
#[derive(Component, Clone, Copy, Debug, PartialEq, ExtractComponent, ShaderType)]
#[extract_app(RenderApp)]
struct Bloom {
    /// Clarté (0 à 1) où un pixel commence à rayonner, force du halo.
    reglage: Vec4,
}

impl Bloom {
    /// Celui de la part de nuit `nuit` (0 à 1).
    fn a(nuit: f32) -> Bloom {
        Bloom { reglage: Vec4::new(0.92f32.lerp(0.65, nuit), 0.35f32.lerp(0.85, nuit), 0.0, 0.0) }
    }
}

/// La caméra du monde, et si elle voit le sol : le brouillard n'est posé ni sur la carte, ni sur le globe.
type Cameras<'w, 's> = Query<'w, 's, (Entity, Has<DistanceFog>, Option<&'static Bloom>), With<CameraPrincipale>>;

/// Pose ou retire le halo selon les options, la vue et l'heure.
fn suivre((g, a, nuit): (Res<Graphismes>, Res<Accessibilite>, Res<Nuit>), cameras: Cameras, mut commands: Commands) {
    for (camera, au_sol, pose) in &cameras {
        let voulu = (au_sol && g.effets.a(Effet::Bloom) && !a.epilepsie).then(|| Bloom::a(nuit.0));
        match voulu {
            Some(b) if pose != Some(&b) => {
                commands.entity(camera).insert(b);
            }
            None if pose.is_some() => {
                commands.entity(camera).remove::<Bloom>();
            }
            _ => {}
        }
    }
}

/// Part de l'écran de chaque petite image, et nom de la passe qui l'écrit.
const REDUITES: [(u32, &str); 3] = [(4, "bloom_quart"), (8, "bloom_huitieme"), (16, "bloom_seizieme")];

/// Les petites images d'une vue.
#[derive(Component)]
struct Reduites([CachedTexture; 3]);

/// De quoi dessiner le halo.
#[derive(Resource)]
struct Passes {
    /// L'image lue, son échantillonneur, les réglages.
    lire: BindGroupLayoutDescriptor,
    /// Les mêmes, puis les trois petites images.
    rendre: BindGroupLayoutDescriptor,
    rayonner: ParFormat,
    reduire: ParFormat,
    composer: ParFormat,
    lineaire: Sampler,
}

fn creer(mut commands: Commands, assets: Res<AssetServer>, plein: Res<FullscreenShader>, dev: Res<RenderDevice>) {
    let (etape, reglages) = (ShaderStages::FRAGMENT, uniform_buffer::<Bloom>(true));
    let image = texture_2d(TextureSampleType::Float { filterable: true });
    let filtre = sampler(SamplerBindingType::Filtering);
    let lire = BindGroupLayoutEntries::sequential(etape, (image, filtre, reglages));
    let lire = BindGroupLayoutDescriptor::new("bloom_lire", &lire);
    let rendre = BindGroupLayoutEntries::sequential(etape, (image, filtre, reglages, image, image, image));
    let rendre = BindGroupLayoutDescriptor::new("bloom_rendre", &rendre);
    let shader: Handle<Shader> = assets.load("embedded://beta1_client/shaders/bloom.wesl");
    let pipeline = |entree: &'static str, layout: &BindGroupLayoutDescriptor| {
        let mut d = description(entree, shader.clone(), layout, &plein);
        if let Some(f) = d.fragment.as_mut() {
            f.entry_point = Some(entree.into());
        }
        ParFormat::new(d)
    };
    let (rayonner, reduire) = (pipeline("rayonner", &lire), pipeline("reduire", &lire));
    let composer = pipeline("composer", &rendre);
    let lineaire = dev.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    commands.insert_resource(Passes { lire, rendre, rayonner, reduire, composer, lineaire });
}

fn preparer(p: Option<ResMut<Passes>>, cache: Res<PipelineCache>, vues: Query<&ExtractedView, With<Bloom>>) {
    if let Some(p) = p {
        let Passes { rayonner, reduire, composer, .. } = p.into_inner();
        for passe in [rayonner, reduire, composer] {
            passe.preparer(&cache, vues.iter());
        }
    }
}

fn textures(
    mut commands: Commands,
    mut cache: ResMut<TextureCache>,
    dev: Res<RenderDevice>,
    vues: Query<(Entity, &ExtractedView), With<Bloom>>,
) {
    for (e, v) in &vues {
        let reduites = REDUITES
            .map(|(part, nom)| plein_ecran::texture(&mut cache, &dev, nom, (v.viewport.zw(), part), v.target_format));
        commands.entity(e).insert(Reduites(reduites));
    }
}

/// Les quatre passes du halo sur la vue en cours.
#[allow(clippy::type_complexity)]
fn passe(
    vue: ViewQuery<(&ViewTarget, &ExtractedView, &DynamicUniformIndex<Bloom>, &Reduites), Portee<Bloom>>,
    p: Option<Res<Passes>>,
    cache: Res<PipelineCache>,
    uni: Res<ComponentUniforms<Bloom>>,
    dev: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (cible, ev, idx, Reduites([quart, huitieme, seizieme])) = vue.into_inner();
    let Some(p) = p else { return };
    let (Some(rayonner), Some(reduire), Some(composer), Some(u)) = (
        p.rayonner.pret(&cache, ev),
        p.reduire.pret(&cache, ev),
        p.composer.pret(&cache, ev),
        uni.uniforms().binding(),
    ) else {
        return;
    };
    let [quart, huitieme, seizieme] = [quart, huitieme, seizieme].map(|t| &t.default_view);
    let post = cible.post_process_write();
    let lire = cache.get_bind_group_layout(&p.lire);
    let etapes = [(post.source, quart, rayonner), (quart, huitieme, reduire), (huitieme, seizieme, reduire)];
    for ((source, vers, pipeline), (_, nom)) in etapes.into_iter().zip(REDUITES) {
        let entrees = BindGroupEntries::sequential((source, &p.lineaire, u.clone()));
        let bg = dev.create_bind_group(nom, &lire, &entrees);
        dessiner(&mut ctx, nom, &[effacer(vers)], pipeline, (&bg, idx.index()));
    }
    let bg = dev.create_bind_group(
        "bloom",
        &cache.get_bind_group_layout(&p.rendre),
        &BindGroupEntries::sequential((post.source, &p.lineaire, u, quart, huitieme, seizieme)),
    );
    dessiner(&mut ctx, "bloom", &[effacer(post.destination)], composer, (&bg, idx.index()));
}

/// Halo des lumières vives.
pub struct BloomPlugin;

impl Plugin for BloomPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/bloom.wesl");
        app.add_plugins((ExtractComponentPlugin::<Bloom>::default(), UniformComponentPlugin::<Bloom>::default()))
            .add_systems(PostUpdate, suivre);
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.add_systems(RenderStartup, creer)
            .add_systems(Render, preparer.in_set(RenderSystems::Prepare))
            .add_systems(Render, textures.in_set(RenderSystems::PrepareResources))
            .add_systems(
                Core3d,
                passe
                    .in_set(Core3dSystems::PostProcess)
                    .after(tonemapping)
                    .after(crate::volumes::passe)
                    .before(plein_ecran::passe::<crate::pixel::Pixel>),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le halo de la caméra du monde une fois les options lues, `nuit` tombée ou non, au sol ou sur la carte.
    fn pose(au_sol: bool, allume: bool, epilepsie: bool, nuit: f32) -> Option<Bloom> {
        let mut g = Graphismes::default();
        g.effets.mettre(Effet::Bloom, allume);
        let mut app = App::new();
        app.insert_resource(g)
            .insert_resource(Accessibilite { epilepsie, ..default() })
            .insert_resource(Nuit(nuit))
            .add_systems(PostUpdate, suivre);
        // Posé d'abord : une option qui change doit aussi le retirer.
        let camera = app.world_mut().spawn((CameraPrincipale, Bloom::a(0.5))).id();
        if au_sol {
            app.world_mut().entity_mut(camera).insert(DistanceFog::default());
        }
        app.update();
        app.world().get::<Bloom>(camera).copied()
    }

    #[test]
    fn le_halo_suit_la_vue_les_options_et_l_epilepsie() {
        assert_eq!(pose(true, true, false, 0.0), Some(Bloom::a(0.0)));
        assert_eq!(pose(true, true, false, 1.0), Some(Bloom::a(1.0)));
        assert_eq!(pose(true, false, false, 1.0), None, "éteint");
        assert_eq!(pose(true, true, true, 1.0), None, "mode épilepsie");
        assert_eq!(pose(false, true, false, 1.0), None, "sur la carte");
    }

    #[test]
    fn la_nuit_les_lampes_rayonnent_plus() {
        let (jour, nuit) = (Bloom::a(0.0).reglage, Bloom::a(1.0).reglage);
        assert!(nuit.x < jour.x && nuit.y > jour.y, "{jour} {nuit}");
    }
}
