//! Mesures d'essai (`LBDF_MESURE=1`) : toutes les 5 s, dans le journal, la fluidité
//! (images par seconde, image moyenne et la plus longue), le temps CPU du monde (les
//! systèmes du jeu) et du rendu (préparation et envoi des commandes, attente de l'image
//! de la fenêtre comprise : quand le GPU sature, il le suit), le temps GPU de l'image et
//! de chacune de ses passes, avec le détail par caméra ou par cascade d'ombre (requêtes d'horodatage de Vulkan), et ce
//! qui est dessiné : entités, maillages visibles par matériau, éléments des phases de
//! rendu (≈ appels de dessin). `LBDF_MESURE=tout` : en plus, tous les diagnostics de Bevy.
//!
//! Comme pour un service derrière une file : si le GPU met autant de temps que l'image,
//! c'est la carte graphique qui sature ; si c'est le CPU du monde ou du rendu, c'est le
//! processeur. Pendant la mesure, la synchronisation verticale est coupée : une image dure
//! ce qu'elle coûte, pas la période de l'écran.
//!
//! `LBDF_FENETRE=LxH` : fenêtre de cette taille (pixels physiques), pas agrandie, pour
//! comparer des mesures à taille égale.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::asset::AssetId;
use bevy::camera::visibility::ViewVisibility;
use bevy::core_pipeline::core_3d::{Opaque3d, Transparent3d};
use bevy::core_pipeline::prepass::Opaque3dPrepass;
use bevy::diagnostic::{DiagnosticsStore, EntityCountDiagnosticsPlugin};
use bevy::pbr::Shadow;
use bevy::prelude::*;
use bevy::render::diagnostic::{
    DiagnosticsRecorder, MeshAllocatorDiagnosticPlugin, RecordDiagnostics, RenderDiagnosticsPlugin, resolve_encoder,
};
use bevy::render::render_phase::{BinnedPhaseItem, ViewBinnedRenderPhases, ViewSortedRenderPhases};
use bevy::render::render_resource::{CommandEncoder, CommandEncoderDescriptor};
use bevy::render::renderer::{PendingCommandBuffers, RenderDevice, RenderGraph, RenderGraphSystems};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::window::{PresentMode, PrimaryWindow};

use crate::rendu;

/// La valeur de `$x`, dont le calcul se chronomètre au banc (fonction `chrono` de Cargo) sous le nom `$nom`, à part du
/// système qui le contient ; ailleurs, rien de plus que `$x`.
macro_rules! chronometrer {
    ($nom:literal, $x:expr) => {{
        #[cfg(feature = "chrono")]
        let _chrono = bevy::log::tracing::info_span!("system", name = $nom).entered();
        $x
    }};
}
pub(crate) use chronometrer;

/// Période du journal (s).
const PERIODE: f32 = 5.0;
/// Passes affichées au plus, les plus coûteuses d'abord.
const PASSES: usize = 18;

/// Les mesures sont-elles demandées (`LBDF_MESURE`) ?
pub fn active() -> bool {
    std::env::var_os("LBDF_MESURE").is_some()
}

/// Taille `LxH` (pixels).
fn taille(v: &str) -> Option<(u32, u32)> {
    let (l, h) = v.split_once(['x', 'X', '×'])?;
    let (l, h) = (l.trim().parse().ok()?, h.trim().parse().ok()?);
    (l > 0 && h > 0).then_some((l, h))
}

/// Réglages d'essai de la fenêtre : taille imposée (`LBDF_FENETRE`), sans synchronisation
/// verticale pendant la mesure.
pub fn regler(f: &mut Window) {
    if let Some((l, h)) = std::env::var("LBDF_FENETRE").ok().and_then(|v| taille(&v)) {
        f.resolution = (l, h).into();
        f.set_maximized(false);
    }
    if active() {
        f.present_mode = PresentMode::AutoNoVsync;
    }
}

/// Temps et compteurs partagés entre le monde et le monde du rendu.
#[derive(Resource, Clone, Default)]
struct Partage(Arc<Mutex<Releve>>);

/// Relevé du rendu depuis le dernier journal.
#[derive(Default)]
struct Releve {
    /// Temps CPU du rendu (s) : cumul, nombre d'images, plus long.
    rendu: f64,
    images: u32,
    rendu_max: f64,
    /// Éléments des phases à la dernière image (toutes vues).
    phases: Phases,
}

/// Éléments des phases de rendu : lots multi-draw (un appel chacun), maillages groupés,
/// entités dessinées seules, éléments triés (transparents, un appel chacun).
#[derive(Default, Clone, Copy)]
struct Phases {
    opaques: Binned,
    prepasse: Binned,
    ombres: Binned,
    transparents: usize,
}

#[derive(Default, Clone, Copy)]
struct Binned {
    lots: usize,
    groupes: usize,
    seules: usize,
}

impl std::fmt::Display for Binned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} lots, {} groupés, {} seuls", self.lots, self.groupes, self.seules)
    }
}

pub struct MesurePlugin;

impl Plugin for MesurePlugin {
    fn build(&self, app: &mut App) {
        if !active() {
            return;
        }
        let partage = Partage::default();
        app.add_plugins((
            EntityCountDiagnosticsPlugin::default(),
            RenderDiagnosticsPlugin,
            MeshAllocatorDiagnosticPlugin,
        ))
        .init_resource::<Debut>()
        .insert_resource(partage.clone())
        .add_systems(First, debut_monde)
        .add_systems(Last, journal);
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.insert_resource(partage)
            .init_resource::<Debut>()
            .add_systems(Render, debut_rendu.before(RenderSystems::ExtractCommands))
            .add_systems(Render, fin_rendu.after(RenderSystems::PostCleanup))
            .add_systems(Render, compter.after(RenderSystems::PhaseSort).before(RenderSystems::Prepare))
            .add_systems(RenderGraph, debut_gpu.before(RenderGraphSystems::Begin))
            .add_systems(RenderGraph, fin_gpu.after(RenderGraphSystems::Render).before(resolve_encoder));
    }
}

/// Début de l'image en cours (une ressource dans chaque monde).
#[derive(Resource, Default)]
struct Debut(Option<Instant>);

fn debut_monde(mut d: ResMut<Debut>) {
    d.0 = Some(Instant::now());
}

/// Cumul du monde depuis le dernier journal : durée, images, CPU du monde (cumul, plus long),
/// image la plus longue.
#[derive(Default)]
struct Monde {
    duree: f32,
    images: u32,
    cpu: f64,
    cpu_max: f64,
    image_max: f32,
}

fn debut_rendu(mut d: ResMut<Debut>) {
    d.0 = Some(Instant::now());
}

fn fin_rendu(debut: Res<Debut>, p: Res<Partage>) {
    let Some(d) = debut.0 else { return };
    let t = d.elapsed().as_secs_f64();
    if let Ok(mut r) = p.0.lock() {
        r.rendu += t;
        r.images += 1;
        r.rendu_max = r.rendu_max.max(t);
    }
}

fn binned<B: BinnedPhaseItem>(phases: &ViewBinnedRenderPhases<B>) -> Binned {
    let mut b = Binned::default();
    for p in phases.0.values() {
        b.lots += p.multidrawable_meshes.len();
        b.groupes += p.batchable_meshes.len();
        b.seules += p.unbatchable_meshes.values().map(|u| u.entities.len()).sum::<usize>();
    }
    b
}

/// Éléments des phases de rendu, toutes vues confondues (caméras et cascades d'ombre).
fn compter(
    opaques: Res<ViewBinnedRenderPhases<Opaque3d>>,
    prepasse: Res<ViewBinnedRenderPhases<Opaque3dPrepass>>,
    ombres: Res<ViewBinnedRenderPhases<Shadow>>,
    transparents: Res<ViewSortedRenderPhases<Transparent3d>>,
    p: Res<Partage>,
) {
    let phases = Phases {
        opaques: binned(&opaques),
        prepasse: binned(&prepasse),
        ombres: binned(&ombres),
        transparents: transparents.0.values().map(|t| t.items.len()).sum(),
    };
    if let Ok(mut r) = p.0.lock() {
        r.phases = phases;
    }
}

/// Encodeur à part, envoyé dans l'ordre des autres : l'horodatage du début de l'image ou de
/// sa fin. Systèmes exclusifs : Bevy apparie le début et la fin d'un intervalle par thread,
/// et un système exclusif tourne toujours sur le thread de l'ordonnanceur.
fn span_gpu(world: &mut World, f: impl FnOnce(&DiagnosticsRecorder, &mut CommandEncoder)) {
    let Some(rec) = world.get_resource::<DiagnosticsRecorder>() else { return };
    let device = world.resource::<RenderDevice>().clone();
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor { label: Some("mesure") });
    f(rec, &mut encoder);
    world.resource_mut::<PendingCommandBuffers>().push_encoder(encoder, "mesure");
}

fn debut_gpu(world: &mut World) {
    span_gpu(world, |rec, e| rec.begin_time_span(e, "image".into()));
}

fn fin_gpu(world: &mut World) {
    span_gpu(world, |rec, e| rec.end_time_span(e));
}

/// Moyenne récente d'un diagnostic.
fn moyenne(store: &DiagnosticsStore, chemin: &str) -> Option<f64> {
    store.iter().find(|d| d.path().as_str() == chemin).and_then(|d| d.average())
}

/// Une passe peut revenir plusieurs fois dans une image (une par caméra, une par cascade d'ombre), toujours dans le même
/// ordre : ses mesures d'une même image portent le même instant. Moyenne de chaque occurrence, sur les images de
/// l'historique ; la plus ancienne, dont l'historique a pu perdre le début, ne compte pas s'il y manque une occurrence.
fn par_occurrence<T: PartialEq + Copy>(mesures: impl Iterator<Item = (T, f64)>) -> Vec<f64> {
    let mut images: Vec<(T, Vec<f64>)> = Vec::new();
    for (t, v) in mesures {
        match images.last_mut() {
            Some(i) if i.0 == t => i.1.push(v),
            _ => images.push((t, vec![v])),
        }
    }
    let fois = images.iter().map(|i| i.1.len()).max().unwrap_or(0);
    if images.len() > 1 && images[0].1.len() < fois {
        images.remove(0);
    }
    let n = images.len().max(1) as f64;
    (0..fois).map(|k| images.iter().filter_map(|i| i.1.get(k)).sum::<f64>() / n).collect()
}

/// Temps GPU d'une passe : le total, puis chaque occurrence s'il y en a plusieurs.
fn detail(occurrences: &[f64]) -> String {
    let total: f64 = occurrences.iter().sum();
    match occurrences {
        [] | [_] => format!("{total:.2} ms GPU"),
        _ => {
            let chacune: Vec<String> = occurrences.iter().map(|v| format!("{v:.2}")).collect();
            format!("{total:.2} ms GPU ({})", chacune.join(" + "))
        }
    }
}

/// Maillages visibles par matériau.
#[derive(bevy::ecs::system::SystemParam)]
struct Materiaux<'w, 's> {
    standard: Query<'w, 's, &'static ViewVisibility, With<MeshMaterial3d<StandardMaterial>>>,
    modeles: Query<'w, 's, &'static ViewVisibility, With<MeshMaterial3d<rendu::MatModele>>>,
    batiments: Query<'w, 's, &'static ViewVisibility, With<MeshMaterial3d<rendu::MatBatiment>>>,
    sol: Query<'w, 's, &'static ViewVisibility, With<MeshMaterial3d<rendu::MatSol>>>,
    arbres: Query<'w, 's, &'static ViewVisibility, With<MeshMaterial3d<rendu::MatArbre>>>,
    foule: Query<'w, 's, &'static ViewVisibility, With<MeshMaterial3d<rendu::MatFoule>>>,
    plats: Query<'w, 's, &'static ViewVisibility, With<MeshMaterial3d<rendu::MatPlat>>>,
}

impl Materiaux<'_, '_> {
    fn bilan(&self) -> String {
        fn n<F: bevy::ecs::query::QueryFilter>(q: &Query<&ViewVisibility, F>) -> usize {
            q.iter().filter(|v| v.get()).count()
        }
        format!(
            "standard {}, modèles {}, bâtiments {}, sol {}, arbres {}, zombies {}, couches {}",
            n(&self.standard),
            n(&self.modeles),
            n(&self.batiments),
            n(&self.sol),
            n(&self.arbres),
            n(&self.foule),
            n(&self.plats),
        )
    }
}

/// La lumière du monde, soleil ou lune.
type LumiereDuMonde<'w, 's> = Query<'w, 's, &'static DirectionalLight, With<crate::rendu::Soleil>>;

/// Cumule l'image du monde ; à la fin de la période, écrit le relevé dans le journal.
fn journal(
    (debut, temps, store, p): (Res<Debut>, Res<Time>, Res<DiagnosticsStore>, Res<Partage>),
    mut cumul: Local<Monde>,
    visibles: Query<(&Mesh3d, &ViewVisibility)>,
    (lumieres, fenetres): (LumiereDuMonde, Query<&Window, With<PrimaryWindow>>),
    (materiaux, vue): (Materiaux, Res<crate::app::VueRes>),
) {
    let Some(d) = debut.0 else { return };
    let cpu = d.elapsed().as_secs_f64();
    let dt = temps.delta_secs();
    cumul.duree += dt;
    cumul.images += 1;
    cumul.cpu += cpu;
    cumul.cpu_max = cumul.cpu_max.max(cpu);
    cumul.image_max = cumul.image_max.max(dt);
    if cumul.duree < PERIODE {
        return;
    }
    let m = std::mem::take(&mut *cumul);
    let (rendu, rendu_max, phases) = match p.0.lock() {
        Ok(mut r) => {
            let x = (r.rendu / f64::from(r.images.max(1)), r.rendu_max, r.phases);
            r.rendu = 0.0;
            r.images = 0;
            r.rendu_max = 0.0;
            x
        }
        Err(_) => return,
    };
    let images = m.images.max(1);
    let ms = |s: f64| s * 1000.0;
    let gpu = moyenne(&store, "render/image/elapsed_gpu");
    let taille =
        fenetres.single().map_or(String::new(), |f| format!(" en {}×{}", f.physical_width(), f.physical_height()));
    // Caméra : un essai où elle a bougé (touches, molette) ne se compare pas aux autres.
    let camera = vue.0.as_ref().map_or(String::new(), |v| {
        let km = |i: i32, l: f32| f64::from(i) + (f64::from(l) + 500.0) / 1000.0;
        format!(
            " ; caméra {:.3},{:.3},{}",
            km(v.centre.tile.ix, v.centre.local[0]),
            km(v.centre.tile.iy, v.centre.local[1]),
            v.echelle
        )
    });
    info!(
        "mesure{taille} : {:.1} images/s, image {:.2} ms (pire {:.1} ms) ; CPU monde {:.2} ms (pire {:.1}), rendu \
         {:.2} ms (pire {:.1}) ; GPU {}{camera}",
        m.images as f32 / m.duree,
        m.duree * 1000.0 / images as f32,
        m.image_max * 1000.0,
        ms(m.cpu / f64::from(images)),
        ms(m.cpu_max),
        ms(rendu),
        ms(rendu_max),
        gpu.map_or("inconnu (pas d'horodatage)".to_owned(), |g| format!("{g:.2} ms")),
    );
    // Passes, par image : temps GPU de chaque occurrence, temps CPU d'encodage, primitives après découpe.
    let mut passes: BTreeMap<&str, (Vec<f64>, [f64; 2])> = BTreeMap::new();
    for d in store.iter() {
        // Les passes encodées sur le thread de l'ordonnanceur sont rangées sous « image ».
        let Some(reste) = d.path().as_str().strip_prefix("render/") else { continue };
        let Some((passe, champ)) = reste.strip_prefix("image/").unwrap_or(reste).rsplit_once('/') else { continue };
        let occurrences = || par_occurrence(d.measurements().map(|m| (m.time, m.value)));
        match champ {
            "elapsed_gpu" => passes.entry(passe).or_default().0 = occurrences(),
            "elapsed_cpu" => passes.entry(passe).or_default().1[0] = occurrences().iter().sum(),
            "clipper_primitives_out" => passes.entry(passe).or_default().1[1] = occurrences().iter().sum(),
            _ => {}
        }
    }
    let mut passes: Vec<_> = passes.into_iter().collect();
    passes.sort_by(|a, b| b.1.0.iter().sum::<f64>().total_cmp(&a.1.0.iter().sum()));
    let lignes: Vec<String> = passes
        .iter()
        .take(PASSES)
        .map(|(n, (gpu, [cpu, prim]))| {
            let prim = if *prim > 0.0 { format!(", {:.0} k triangles", prim / 1000.0) } else { String::new() };
            format!("{n} {} / {cpu:.2} ms CPU{prim}", detail(gpu))
        })
        .collect();
    if !lignes.is_empty() {
        info!("mesure GPU : {}", lignes.join(" ; "));
    }
    // `LBDF_MESURE=tout` : tous les diagnostics de Bevy, par image.
    if std::env::var("LBDF_MESURE").is_ok_and(|v| v == "tout") {
        for d in store.iter() {
            let o = par_occurrence(d.measurements().map(|m| (m.time, m.value)));
            info!("mesure tout : {} = {:.3} (×{})", d.path().as_str(), o.iter().sum::<f64>(), o.len());
        }
    }
    // Ce qui est dessiné.
    let mut distincts = std::collections::HashSet::<AssetId<Mesh>>::new();
    let mut vus = 0usize;
    for (m, v) in &visibles {
        if v.get() {
            vus += 1;
            distincts.insert(m.0.id());
        }
    }
    info!("mesure matériaux (visibles) : {}", materiaux.bilan());
    let entites = moyenne(&store, "entity_count").unwrap_or(0.0);
    let ombres = lumieres.iter().any(|l| l.shadow_maps_enabled);
    info!(
        "mesure dessin : {entites:.0} entités, {vus} maillages visibles ({} distincts) ; opaques {} ; prépasse {} ; \
         ombres{} {} ; transparents {}",
        distincts.len(),
        phases.opaques,
        phases.prepasse,
        if ombres { "" } else { " (coupées)" },
        phases.ombres,
        phases.transparents,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_occurrence_a_sa_moyenne() {
        // Le début de la première image est perdu ; deux entières, de trois cascades.
        let m = [(1, 9.0), (2, 1.0), (2, 2.0), (2, 3.0), (3, 3.0), (3, 2.0), (3, 1.0)];
        assert_eq!(par_occurrence(m.into_iter()), [2.0, 2.0, 2.0]);
        assert_eq!(detail(&[2.0, 0.5]), "2.50 ms GPU (2.00 + 0.50)");
        assert_eq!(detail(&par_occurrence([(1, 1.0), (2, 2.0)].into_iter())), "1.50 ms GPU");
        assert!(par_occurrence(std::iter::empty::<(u8, f64)>()).is_empty());
    }

    #[test]
    fn taille_de_la_fenetre() {
        assert_eq!(taille("1280x720"), Some((1280, 720)));
        assert_eq!(taille("3440×1440"), Some((3440, 1440)));
        assert_eq!(taille("1280"), None);
        assert_eq!(taille("0x720"), None);
    }
}
