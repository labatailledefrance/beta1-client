//! Passes plein écran : un triangle qui couvre l'image, un shader, des uniformes posés sur la caméra. La passe pixel art
//! ([`crate::pixel`]) et le filtre pour daltoniens ([`crate::daltonisme`]) sont chacune une [`PasseUnique`], placée dans
//! l'image par son plugin ; le moteur volumétrique ([`crate::volumes`]) et le halo ([`crate::bloom`]), qui en enchaînent
//! plusieurs, prennent ici ce qu'elles ont de commun.

use std::collections::HashMap;
use std::marker::PhantomData;

use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::prelude::*;
use bevy::render::diagnostic::RecordDiagnostics;
use bevy::render::extract_component::{ComponentUniforms, DynamicUniformIndex};
use bevy::render::render_resource::binding_types::{texture_2d, texture_depth_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::texture::{CachedTexture, TextureCache};
use bevy::render::view::{ExtractedView, ViewDepthStencilTexture, ViewTarget};
use bevy::render::{Render, RenderApp, RenderStartup, RenderSystems};

/// Une passe qui réécrit toute l'image, faite d'un seul shader. Il lit l'image (0), la profondeur s'il la demande, puis
/// ses uniformes : ce composant, sur la caméra. Sans lui, pas de passe.
pub(crate) trait PasseUnique: Component + ShaderType {
    /// Son nom, pour les outils et `LBDF_MESURE`.
    const NOM: &'static str;
    /// Son shader, embarqué par son plugin.
    const SHADER: &'static str;
    /// Elle lit la profondeur : celle de la prépasse ou, sans elle, celle de la passe principale, que la caméra laisse alors
    /// lire ([`crate::allegement`]).
    const PROFONDEUR: bool;
    /// Ses fonctions d'entrée, compilées d'avance : une pour chaque façon de la dessiner.
    const ENTREES: &'static [&'static str] = &["fragment"];

    /// Rang, dans [`PasseUnique::ENTREES`], de celle que demandent ses réglages.
    fn entree(&self) -> usize {
        0
    }
}

/// Prépare la passe `R` dans l'application du rendu ; son plugin la place dans l'image ([`passe`]).
pub(crate) fn brancher<R: PasseUnique>(app: &mut App) {
    if let Some(r) = app.get_sub_app_mut(RenderApp) {
        r.add_systems(RenderStartup, creer::<R>).add_systems(Render, preparer::<R>.in_set(RenderSystems::Prepare));
    }
}

/// De quoi dessiner la passe `R`.
#[derive(Resource)]
pub(crate) struct Passe<R> {
    layout: BindGroupLayoutDescriptor,
    /// Un par entrée ([`PasseUnique::ENTREES`]).
    pipelines: Vec<ParFormat>,
    de: PhantomData<fn() -> R>,
}

fn creer<R: PasseUnique>(mut commands: Commands, assets: Res<AssetServer>, plein: Res<FullscreenShader>) {
    let image = texture_2d(TextureSampleType::Float { filterable: false });
    let (etape, uniformes) = (ShaderStages::FRAGMENT, uniform_buffer::<R>(true));
    let layout = if R::PROFONDEUR {
        let entrees = BindGroupLayoutEntries::sequential(etape, (image, texture_depth_2d(), uniformes));
        BindGroupLayoutDescriptor::new(R::NOM, &entrees)
    } else {
        BindGroupLayoutDescriptor::new(R::NOM, &BindGroupLayoutEntries::sequential(etape, (image, uniformes)))
    };
    let par_entree = |entree: &&'static str| {
        let mut d = description(R::NOM, assets.load(R::SHADER), &layout, &plein);
        if let Some(f) = d.fragment.as_mut() {
            f.entry_point = Some((*entree).into());
        }
        ParFormat::new(d)
    };
    let pipelines = R::ENTREES.iter().map(par_entree).collect();
    commands.insert_resource(Passe::<R> { layout, pipelines, de: PhantomData });
}

fn preparer<R: PasseUnique>(
    p: Option<ResMut<Passe<R>>>,
    cache: Res<PipelineCache>,
    vues: Query<&ExtractedView, With<R>>,
) {
    if let Some(mut p) = p {
        p.pipelines.iter_mut().for_each(|e| e.preparer(&cache, vues.iter()));
    }
}

/// Les vues où la passe `R` se dessine : celles qui portent encore son composant. Bevy laisse son rang d'uniformes à une
/// vue qui l'a perdu, et vide le tampon : sans ce filtre, la passe continuerait avec des réglages nuls (image d'une seule
/// couleur, ou noire) jusqu'à ce que le jeu soit relancé.
pub(crate) type Portee<R> = (With<DynamicUniformIndex<R>>, With<R>);

/// La passe `R` sur la vue en cours.
#[allow(clippy::type_complexity)]
pub(crate) fn passe<R: PasseUnique>(
    vue: ViewQuery<
        (
            &ViewTarget,
            &ExtractedView,
            (&R, &DynamicUniformIndex<R>),
            Option<&ViewPrepassTextures>,
            Option<&ViewDepthStencilTexture>,
        ),
        Portee<R>,
    >,
    p: Option<Res<Passe<R>>>,
    cache: Res<PipelineCache>,
    uni: Res<ComponentUniforms<R>>,
    dev: Res<RenderDevice>,
    mut ctx: RenderContext,
) {
    let (cible, ev, (reglages, idx), prepasse, principale) = vue.into_inner();
    let Some(p) = p else { return };
    let pipeline = p.pipelines.get(reglages.entree()).and_then(|e| e.pret(&cache, ev));
    let (Some(pl), Some(u)) = (pipeline, uni.uniforms().binding()) else { return };
    let lisible = |t: &&ViewDepthStencilTexture| t.texture().usage().contains(TextureUsages::TEXTURE_BINDING);
    let profondeur = prepasse
        .and_then(ViewPrepassTextures::depth_only_view)
        .or_else(|| principale.filter(lisible).map(|t| &t.attachment.texture.default_view))
        .filter(|_| R::PROFONDEUR);
    if R::PROFONDEUR && profondeur.is_none() {
        return;
    }
    let layout = cache.get_bind_group_layout(&p.layout);
    let post = cible.post_process_write();
    let bg = match profondeur {
        Some(d) => dev.create_bind_group(R::NOM, &layout, &BindGroupEntries::sequential((post.source, d, u))),
        None => dev.create_bind_group(R::NOM, &layout, &BindGroupEntries::sequential((post.source, u))),
    };
    dessiner(&mut ctx, R::NOM, &[effacer(post.destination)], pl, (&bg, idx.index()));
}

/// Un pipeline par format de cible, mis en file à la première vue qui le demande.
pub(crate) struct ParFormat {
    desc: RenderPipelineDescriptor,
    par_format: HashMap<TextureFormat, CachedRenderPipelineId>,
}

impl ParFormat {
    pub(crate) fn new(desc: RenderPipelineDescriptor) -> ParFormat {
        ParFormat { desc, par_format: HashMap::new() }
    }

    /// Met en file les pipelines que les `vues` n'ont pas encore.
    pub(crate) fn preparer<'a>(&mut self, cache: &PipelineCache, vues: impl Iterator<Item = &'a ExtractedView>) {
        for v in vues {
            let desc = &self.desc;
            self.par_format.entry(v.target_format).or_insert_with(|| {
                let mut d = desc.clone();
                if let Some(t) = d.fragment.as_mut().and_then(|f| f.targets.first_mut()).and_then(Option::as_mut) {
                    t.format = v.target_format;
                }
                cache.queue_render_pipeline(d)
            });
        }
    }

    /// Le pipeline de `vue` ; `None` : son shader se compile encore.
    pub(crate) fn pret<'a>(&self, cache: &'a PipelineCache, vue: &ExtractedView) -> Option<&'a RenderPipeline> {
        cache.get_render_pipeline(*self.par_format.get(&vue.target_format)?)
    }
}

/// Pipeline de la passe `nom` vers une cible en couleurs, dont [`ParFormat`] fixe le format.
pub(crate) fn description(
    nom: &'static str,
    shader: Handle<Shader>,
    layout: &BindGroupLayoutDescriptor,
    plein: &FullscreenShader,
) -> RenderPipelineDescriptor {
    let cible = ColorTargetState { format: TextureFormat::Rgba8UnormSrgb, blend: None, write_mask: ColorWrites::ALL };
    RenderPipelineDescriptor {
        label: Some(nom.into()),
        layout: vec![layout.clone()],
        vertex: plein.to_vertex_state(),
        fragment: Some(FragmentState { shader, targets: vec![Some(cible)], ..default() }),
        ..default()
    }
}

/// Dessine le triangle de la passe `nom` dans ses `cibles` ; `decalage` : ses uniformes parmi ceux de toutes les vues. Son
/// temps est relevé pour `LBDF_MESURE` (rien sans le plugin des diagnostics).
pub(crate) fn dessiner(
    ctx: &mut RenderContext,
    nom: &'static str,
    cibles: &[Option<RenderPassColorAttachment<'_>>],
    pipeline: &RenderPipeline,
    (bg, decalage): (&BindGroup, u32),
) {
    let recorder = ctx.diagnostic_recorder();
    let diagnostics = recorder.as_deref();
    let mut rp = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some(nom),
        color_attachments: cibles,
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    let span = diagnostics.pass_span(&mut rp, nom);
    rp.set_pipeline(pipeline);
    rp.set_bind_group(0, bg, &[decalage]);
    rp.draw(0..3, 0..1);
    span.end(&mut rp);
}

/// Image de travail d'une passe, reprise d'une image à l'autre : la taille de la vue divisée par `part`.
pub(crate) fn texture(
    cache: &mut TextureCache,
    dev: &RenderDevice,
    nom: &'static str,
    (vue, part): (UVec2, u32),
    format: TextureFormat,
) -> CachedTexture {
    let [width, height] = vue.to_array().map(|cote| cote.div_ceil(part).max(1));
    let desc = TextureDescriptor {
        label: Some(nom),
        size: Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    cache.get(dev, desc)
}

/// Cible d'une passe, effacée puis écrite.
pub(crate) fn effacer(v: &TextureView) -> Option<RenderPassColorAttachment<'_>> {
    Some(RenderPassColorAttachment { view: v, depth_slice: None, resolve_target: None, ops: Operations::default() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::CameraPrincipale;
    use crate::app::essai::{Banc, dans_un_fil};
    use crate::daltonisme::{CameraFiltree, FiltreDaltonisme};
    use crate::lancement::{Lancement, Mode};
    use crate::pixel::Pixel;

    /// Vues où la passe `R` se dessinerait à la prochaine image.
    fn dessinees<R: PasseUnique>(b: &mut Banc, quand: &str) -> usize {
        b.images(2, quand);
        let m = b.app.sub_app_mut(RenderApp).world_mut();
        let mut vues = m.query_filtered::<(), Portee<R>>();
        vues.iter(m).count()
    }

    /// Pose la passe `R` sur la caméra `C`, la retire, la repose.
    fn couper<R: PasseUnique + Copy, C: Component>(b: &mut Banc, r: R) {
        let mut cameras = b.app.world_mut().query_filtered::<Entity, With<C>>();
        let camera = cameras.single(b.app.world()).unwrap();
        b.app.world_mut().entity_mut(camera).insert(r);
        assert_eq!(dessinees::<R>(b, R::NOM), 1, "{} : posée", R::NOM);
        b.app.world_mut().entity_mut(camera).remove::<R>();
        assert_eq!(dessinees::<R>(b, R::NOM), 0, "{} : retirée, elle dessinerait des réglages nuls", R::NOM);
        b.app.world_mut().entity_mut(camera).insert(r);
        assert_eq!(dessinees::<R>(b, R::NOM), 1, "{} : remise", R::NOM);
    }

    #[test]
    fn une_passe_retiree_ne_dessine_plus() {
        dans_un_fil(|| {
            let mut b = Banc::new(Mode::Jeu, Lancement::Menu { ouverture: false, message: None }, |_| {});
            b.images(2, "les caméras posées");
            couper::<_, CameraPrincipale>(&mut b, Pixel::retenu(0.5));
            let neutre = FiltreDaltonisme { m0: Vec4::X, m1: Vec4::Y, m2: Vec4::Z };
            couper::<_, CameraFiltree>(&mut b, neutre);
        });
    }
}
