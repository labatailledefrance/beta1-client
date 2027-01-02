//! Ciel, lumière, ombres, brouillard, pluie et neige : pose chaque
//! image l'[`Eclairage`](crate::ciel::Eclairage) de l'heure, du lieu et de la
//! météo reçus du serveur (A-11). Logique pure dans [`crate::ciel`].
//!
//! - **Ciel** : dôme autour de l'œil, au plan lointain (`ciel.wesl`).
//! - **Lumière** : le soleil (ou la lune) est la seule lumière directionnelle ;
//!   ses ombres en cascades suivent la distance de la caméra au sol.
//! - **Brouillard** : de la couleur de l'horizon, à la visibilité du jour ; il
//!   cache aussi la fin du rendu (plan lointain).
//! - **Pluie et neige** : particules dans une boîte autour de la caméra (`pluie.wesl`).
//!
//! Tout cela n'existe qu'au sol (relief visible) : sur la carte et le globe, rien ne change.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::image::ImageSampler;
use bevy::light::{
    CascadeShadowConfig, CascadeShadowConfigBuilder, DirectionalLightShadowMap, NotShadowCaster, NotShadowReceiver,
};
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, Extent3d, Face, RenderPipelineDescriptor, SpecializedMeshPipelineError,
    TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;

use beta1_common::geo::Pos;
use beta1_common::geodesie::geo_de;
use beta1_common::heure::a_l_heure;

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::atmosphere;
use crate::ciel::{self, Eclairage};
use crate::options::effets::{Effet, Effets};
use crate::orages::Foudre;
use crate::rendu::{CALQUE_SANS_REFLET, Soleil};
use crate::state::StateRes;

/// Particules de pluie ou de neige au plus.
const PARTICULES: u32 = 6000;
/// Côté de la boîte des particules (m).
const BOITE: f32 = 36.0;
/// Taille du soleil pour la pénombre des ombres douces, dans l'unité de Bevy : un peu plus que le vrai, dont le bord ne
/// se verrait pas ; bien plus, une ombre se détacherait du pied de ce qui la porte.
const PENOMBRE: f32 = 6.0;
/// Pluie et neige visibles seulement sous cette distance de la caméra au point visé (m).
const PRES: f32 = 900.0;

/// Éclairage de la carte de fond en vue au sol (au-delà du relief maillé) :
/// teinte (rgb multipliée) et brume (couleur, part en w). Neutre ailleurs.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct LumiereCarte {
    /// Voir [`MatPlat::teinte`](crate::rendu::MatPlat::teinte).
    pub teinte: Vec4,
    /// Voir [`MatPlat::brume`](crate::rendu::MatPlat::brume).
    pub brume: Vec4,
}

/// Part de nuit au point visé, de 0 en plein jour à 1 à la nuit tombée : ce qui allume les lumières ([`crate::lumieres`]).
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Nuit(pub f32);

impl Default for LumiereCarte {
    fn default() -> Self {
        LumiereCarte { teinte: Vec4::ONE, brume: Vec4::ZERO }
    }
}

/// L'ambiante monte d'autant sous ACES, dont la courbe noircit les ombres.
const AMBIANTE_ACES: f32 = 1.7;
/// Le ciel se repeint quand la hauteur du soleil change d'autant (sinus, un dixième de degré).
const PAS_SOLEIL: f32 = 0.0017;

/// Dôme du ciel.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct MatCiel {
    #[uniform(0)]
    soleil: Vec4,
    #[uniform(1)]
    lune: Vec4,
    #[uniform(2)]
    zenith: Vec4,
    #[uniform(3)]
    horizon: Vec4,
    #[uniform(4)]
    nuages: Vec4,
    #[uniform(5)]
    defile: Vec4,
    /// Couleur du ciel sans nuage ([`atmosphere::Ciel::carte`]).
    #[texture(6)]
    #[sampler(7)]
    carte: Option<Handle<Image>>,
}

impl Material for MatCiel {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/ciel.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/ciel.wesl".into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _: &MaterialPipeline,
        d: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        d.vertex.buffers = vec![layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0)])?];
        d.primitive.cull_mode = None;
        crate::options::unir(d);
        // Au plan lointain, sans écrire la profondeur : visible là où rien n'est dessiné.
        if let Some(s) = d.depth_stencil.as_mut() {
            s.depth_compare = Some(CompareFunction::GreaterEqual);
            s.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// Pluie ou neige.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct MatPluie {
    /// x : part visible ; y : neige ; z : temps (s) ; w : côté de la boîte (m).
    #[uniform(0)]
    reglage: Vec4,
    /// Vitesse (m/s, repère du rendu) ; w : longueur d'un trait (m).
    #[uniform(1)]
    chute: Vec4,
    /// Teinte ; w : opacité.
    #[uniform(2)]
    teinte: Vec4,
}

impl Material for MatPluie {
    fn vertex_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/pluie.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "embedded://beta1_client/shaders/pluie.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _: &MaterialPipeline,
        d: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        d.vertex.buffers = vec![layout.0.get_layout(&[
            Mesh::ATTRIBUTE_POSITION.at_shader_location(0),
            Mesh::ATTRIBUTE_UV_0.at_shader_location(1),
            Mesh::ATTRIBUTE_UV_1.at_shader_location(2),
        ])?];
        d.primitive.cull_mode = None::<Face>;
        Ok(())
    }
}

#[derive(Component)]
pub(crate) struct Ciel;

#[derive(Component)]
pub(crate) struct Pluie;

/// Phases des animations (bornées : pas de temps absolu dans les shaders, C-01).
#[derive(Resource, Default)]
pub(crate) struct Phases {
    /// Défilement des nuages.
    nuages: Vec2,
    /// Temps de la pluie (s).
    pluie: f32,
    /// Portée des ombres en vigueur (m).
    ombres: f32,
    /// Cascades d'ombres en vigueur.
    cascades: u8,
}

impl Phases {
    /// Les cascades d'ombres d'une caméra à `dist` m du point visé, si elles ont changé : leur portée suit cette
    /// distance, refaite par paliers.
    fn cascader(&mut self, dist: f32, cascades: u8) -> Option<CascadeShadowConfig> {
        let (portee, cascades) = ((dist * 3.0).clamp(300.0, 4000.0), cascades.clamp(1, 4));
        if (portee / self.ombres.max(1.0) - 1.0).abs() <= 0.25 && self.cascades == cascades {
            return None;
        }
        (self.ombres, self.cascades) = (portee, cascades);
        let c = CascadeShadowConfigBuilder {
            num_cascades: usize::from(cascades),
            minimum_distance: 0.5,
            maximum_distance: portee,
            first_cascade_far_bound: portee / 8.0,
            overlap_proportion: 0.2,
        };
        Some(c.build())
    }
}

/// Ciel, lumière, brouillard, pluie et neige.
pub struct CielPlugin;

/// Heure imposée au ciel par l'éditeur de scénario : heure légale
/// du territoire de la vue (h, de 0 à 24), le jour donné par le serveur ; `None` : l'heure
/// du serveur. Côté client seulement : le monde ne change pas.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct HeureImposee(pub Option<f32>);

/// L'éditeur impose cette heure au ciel, ou rend celle du serveur ([`HeureImposee`]) : à l'image suivante.
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub struct ImposerHeure(pub Option<f32>);

fn imposer(mut lues: MessageReader<ImposerHeure>, mut heure: ResMut<HeureImposee>) {
    if let Some(x) = lues.read().last() {
        heure.0 = x.0;
    }
}

impl Plugin for CielPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/ciel.wesl");
        bevy::asset::embedded_asset!(app, "shaders/pluie.wesl");
        app.add_plugins((MaterialPlugin::<MatCiel>::default(), MaterialPlugin::<MatPluie>::default()))
            // Taille des cartes d'ombres (une par cascade) : celle des réglages, posée dès la première image.
            .insert_resource(DirectionalLightShadowMap { size: crate::options::Graphismes::default().carte_ombres })
            .init_resource::<LumiereCarte>()
            .init_resource::<Nuit>()
            .init_resource::<Phases>()
            .init_resource::<HeureImposee>()
            .add_message::<ImposerHeure>()
            .add_systems(PreUpdate, imposer)
            .add_systems(Startup, creer)
            .add_systems(
                Update,
                (
                    appliquer
                        .in_set(crate::etapes::EtapeImage::Scene)
                        .after(crate::nuages::suivre)
                        .after(crate::orages::suivre),
                    peindre.after(appliquer),
                ),
            );
    }
}

/// Peint le ciel sans nuage quand le soleil a bougé.
fn peindre(
    ciels: Query<&MeshMaterial3d<MatCiel>, With<Ciel>>,
    mut mats: ResMut<Assets<MatCiel>>,
    mut images: ResMut<Assets<Image>>,
    mut peint: Local<Option<f32>>,
) {
    let Some(ciel) = ciels.iter().next() else { return };
    let Some(soleil) = mats.get(&ciel.0).filter(|m| m.soleil != Vec4::ZERO).map(|m| m.soleil.z) else { return };
    if peint.is_some_and(|p| (p - soleil).abs() < PAS_SOLEIL) {
        return;
    }
    *peint = Some(soleil);
    let [width, height] = atmosphere::CARTE.map(|n| n as u32);
    let mut image = Image::new(
        Extent3d { width, height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        atmosphere::Ciel::new(soleil).carte(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    if let Some(mut m) = mats.get_mut(&ciel.0) {
        m.carte = Some(images.add(image));
    }
}

/// Maillage des particules : un quad par particule, graines tirées une fois pour toutes.
fn particules() -> Mesh {
    let n = PARTICULES as usize;
    let (mut coins, mut a, mut b, mut idx) =
        (Vec::with_capacity(4 * n), Vec::with_capacity(4 * n), Vec::with_capacity(4 * n), Vec::with_capacity(6 * n));
    let hasard = |k: u64| (crate::nombres::hacher(k) >> 40) as f32 / (1u64 << 24) as f32;
    for k in 0..n as u64 {
        let g = [hasard(4 * k), hasard(4 * k + 1), hasard(4 * k + 2), hasard(4 * k + 3)];
        let base = (4 * k) as u32;
        for c in [[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 0.0]] {
            coins.push(c);
            a.push([g[0], g[1]]);
            b.push([g[2], g[3]]);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, coins)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, a)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, b)
        .with_inserted_indices(Indices::U32(idx))
}

fn creer(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats_ciel: ResMut<Assets<MatCiel>>,
    mut mats_pluie: ResMut<Assets<MatPluie>>,
) {
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(100.0).mesh().uv(48, 24))),
        MeshMaterial3d(mats_ciel.add(MatCiel::default())),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
        Ciel,
    ));
    commands.spawn((
        Mesh3d(meshes.add(particules())),
        MeshMaterial3d(mats_pluie.add(MatPluie::default())),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
        NotShadowCaster,
        NotShadowReceiver,
        Pluie,
        RenderLayers::layer(CALQUE_SANS_REFLET),
    ));
}

fn v4(c: [f32; 3], w: f32) -> Vec4 {
    Vec4::new(c[0], c[1], c[2], w)
}

/// L'heure qu'on montre dans la zone `zone` : celle que l'éditeur impose ; sinon, pour les essais, `LBDF_HEURE=h`
/// (heure UTC) ; sinon celle de la partie.
pub(crate) fn heure_montree(imposee: &HeureImposee, zone: u8, heure: i64) -> i64 {
    match imposee.0 {
        Some(h) => a_l_heure(zone, heure, h),
        None => std::env::var("LBDF_HEURE")
            .ok()
            .and_then(|h| h.parse::<f64>().ok())
            .map_or(heure, |h| heure - heure.rem_euclid(86_400_000) + (h * 3_600_000.0) as i64),
    }
}

/// L'éclairage du point visé, à l'heure montrée ([`heure_montree`]) et par le temps qu'il fait.
fn sans_eclair(etat: &crate::state::ClientState, vise: Pos, imposee: &HeureImposee) -> Option<Eclairage> {
    let (zone, heure) = (vise.tile.zone(), etat.heure(0.0)?);
    Some(ciel::eclairage(heure_montree(imposee, zone, heure), zone, geo_de(vise)?, &etat.meteo))
}

/// Le même, avec l'éclair qui tombe.
pub(crate) fn eclairage(
    etat: &crate::state::ClientState,
    vise: Pos,
    imposee: &HeureImposee,
    foudre: &Foudre,
) -> Option<Eclairage> {
    sans_eclair(etat, vise, imposee).map(|e| e.sous_un_eclair(foudre.eclat))
}

/// Pose l'éclairage de l'heure, du lieu et de la météo.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn appliquer(
    mut commands: Commands,
    etat: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    temps: Res<Time>,
    fenetres: Query<&Window>,
    mut phases: ResMut<Phases>,
    mut ambiante: ResMut<GlobalAmbientLight>,
    mut lumiere_carte: ResMut<LumiereCarte>,
    mut lumieres: Query<(Entity, &mut DirectionalLight, &mut Transform), (With<Soleil>, Without<Ciel>, Without<Pluie>)>,
    cameras: Query<
        (Entity, &Transform, &Projection),
        (With<CameraPrincipale>, With<Camera>, Without<DirectionalLight>),
    >,
    mut ciels: Query<(&mut Transform, &mut Visibility, &MeshMaterial3d<MatCiel>), (With<Ciel>, Without<Camera>)>,
    mut pluies: Query<
        (&mut Visibility, &MeshMaterial3d<MatPluie>),
        (With<Pluie>, Without<Ciel>, Without<DirectionalLight>),
    >,
    mut mats_ciel: ResMut<Assets<MatCiel>>,
    mut mats_pluie: ResMut<Assets<MatPluie>>,
    ((imposee, foudre), graphismes, volume, mut nuit): (
        (Res<HeureImposee>, Res<Foudre>),
        Option<Res<crate::options::Graphismes>>,
        Res<crate::nuages::Nuages>,
        ResMut<Nuit>,
    ),
) {
    let reglages = graphismes.as_deref().copied().unwrap_or_default();
    let Some(v) = &vue.0 else { return };
    let zone = v.centre.tile.zone();
    let Some(g) = geo_de(v.centre) else { return };
    let m = etat.0.meteo;
    let Some(e) = sans_eclair(&etat.0, v.centre, &imposee) else { return };
    // Avant l'éclair, dont l'éclat ne dépend pas de ce réglage.
    let e = e.plus_clair_la_nuit(reglages.clarte_de_nuit()).sous_un_eclair(foudre.eclat);
    nuit.set_if_neq(Nuit(1.0 - e.jour));
    let dist = v.distance(fenetres.single().map_or(720.0, |f| f.height()));
    let au_sol = !globe.actif() && dist <= crate::relief::VISIBLE;
    let dt = temps.delta_secs();
    // Vent dans le repère du rendu.
    let (est, nord) = ciel::repere(zone, g);
    let [u, w] = m.vent_ms();
    let vent = Vec2::new(u * est[0] + w * nord[0], u * est[1] + w * nord[1]);
    phases.nuages = (phases.nuages + vent * dt * 0.0025 * 3.0).map(|x| x.rem_euclid(1000.0));
    phases.pluie = (phases.pluie + dt).rem_euclid(1000.0);

    // Lumière : soleil ou lune, ombres au sol seulement.
    for (ent, mut l, mut t) in &mut lumieres {
        l.illuminance = e.lux;
        l.color = Color::linear_rgb(e.couleur[0], e.couleur[1], e.couleur[2]);
        let d = Vec3::from(e.lumiere);
        let haut = if d.z.abs() > 0.99 { Vec3::Y } else { Vec3::Z };
        *t = Transform::default().looking_to(-d, haut);
        let ombres = reglages.ombres && au_sol && e.lux > 30.0 && d.z > 0.02;
        if l.shadow_maps_enabled != ombres {
            l.shadow_maps_enabled = ombres;
        }
        l.soft_shadow_size = reglages.effets.a(Effet::OmbresDouces).then_some(PENOMBRE);
        if ombres && let Some(c) = phases.cascader(dist, reglages.cascades) {
            commands.entity(ent).insert(c);
        }
    }
    ambiante.brightness = e.ambiante * if reglages.effets.a(Effet::Aces) { AMBIANTE_ACES } else { 1.0 };
    ambiante.color = Color::linear_rgb(e.couleur_ambiante[0], e.couleur_ambiante[1], e.couleur_ambiante[2]);

    // Brouillard de la couleur de l'horizon : visibilité du jour, et fin du rendu cachée.
    if let Ok((cam, ct, proj)) = cameras.single() {
        let far = match proj {
            Projection::Perspective(p) => p.far,
            _ => 60_000.0,
        };
        let voulue = if au_sol {
            let (brume, carte) = embrumer(&e, reglages.effets, dist, far);
            commands.entity(cam).insert(brume);
            carte
        } else {
            commands.entity(cam).remove::<DistanceFog>();
            LumiereCarte::default()
        };
        if (voulue.teinte - lumiere_carte.teinte).abs().max_element() > 0.004
            || (voulue.brume - lumiere_carte.brume).abs().max_element() > 0.004
        {
            *lumiere_carte = voulue;
        }
        // Ciel autour de la caméra.
        for (mut t, mut vis, mat) in &mut ciels {
            t.translation = ct.translation;
            let voulue = if au_sol { Visibility::Inherited } else { Visibility::Hidden };
            vis.set_if_neq(voulue);
            if let Some(mut mc) = mats_ciel.get_mut(&mat.0) {
                mc.soleil = v4(e.soleil, e.jour);
                mc.lune = v4(e.lune, e.lune_eclairee);
                mc.zenith = v4(e.zenith, (1.0 - e.jour) * (1.0 - e.nuages));
                mc.horizon = v4(e.horizon, e.voile);
                mc.nuages = v4(e.nuages_couleur, volume.sur_le_dome(&m));
                mc.defile = Vec4::new(phases.nuages.x, phases.nuages.y, 0.0, 0.0);
            }
        }
    }

    // Pluie ou neige, de près.
    let (pluie, neige) = (m.pluie_mmh(), m.neige_mmh());
    let intensite = (pluie / 6.0).max(neige / 1.5).min(1.0);
    for (mut vis, mat) in &mut pluies {
        let voulue = if au_sol && dist < PRES && intensite > 0.0 { Visibility::Inherited } else { Visibility::Hidden };
        vis.set_if_neq(voulue);
        if voulue == Visibility::Hidden {
            continue;
        }
        if let Some(mut mp) = mats_pluie.get_mut(&mat.0) {
            precipiter(&mut mp, neige > pluie, intensite, vent, phases.pluie, e.jour);
        }
    }
}

/// La brume du jour, à la couleur de l'horizon, et ce qu'en reçoit la carte de fond ; `dist` : distance au point visé (m),
/// `far` : fin du rendu (m).
fn embrumer(e: &Eclairage, effets: Effets, dist: f32, far: f32) -> (DistanceFog, LumiereCarte) {
    // Visibilité météo à partir d'un peu avant le point visé ; la fin du rendu s'y fond.
    let (debut, fin) = ciel::brouillard(e.visibilite, dist, far);
    let couleur = crate::effets::avant_la_courbe(Vec3::from(e.horizon), effets);
    let brume = DistanceFog {
        color: Color::LinearRgba(LinearRgba::from_vec3(couleur)),
        falloff: FogFalloff::Linear { start: debut, end: fin },
        ..default()
    };
    // Carte de fond : au-delà du relief maillé, vers la fin du rendu.
    let loin = crate::relief::niveaux()[3];
    let part = ((loin - debut) / (fin - debut).max(1.0)).clamp(0.0, 1.0);
    (brume, LumiereCarte { teinte: v4(e.teinte_sol, 1.0), brume: v4(e.horizon, part) })
}

/// Règle ce qui tombe : pluie ou neige, son intensité (0 à 1), le vent (m/s) qui la pousse, le temps de sa chute (s) et la
/// part du jour qui l'éclaire.
fn precipiter(mp: &mut MatPluie, neige: bool, intensite: f32, vent: Vec2, temps: f32, jour: f32) {
    let chute = if neige { 1.2 } else { 8.0 };
    let d = if neige { 0.8 } else { 1.0 };
    mp.reglage = Vec4::new(0.08 + 0.92 * intensite, if neige { 1.0 } else { 0.0 }, temps, BOITE);
    mp.chute = Vec4::new(vent.x * d, vent.y * d, -chute, if neige { 0.0 } else { 0.9 });
    let clair = 0.35 + 0.65 * jour;
    mp.teinte = if neige {
        Vec4::new(0.95 * clair, 0.95 * clair, clair, 0.85)
    } else {
        Vec4::new(0.6 * clair, 0.65 * clair, 0.72 * clair, 0.32)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_cascades_ne_se_refont_que_par_paliers() {
        let mut p = Phases::default();
        assert!(p.cascader(200.0, 4).is_some());
        assert!(p.cascader(220.0, 4).is_none(), "à un quart près, celles d'avant");
        assert!(p.cascader(220.0, 2).is_some(), "le joueur en veut moins");
        assert!(p.cascader(400.0, 2).is_some(), "deux fois plus loin");
        assert_eq!((p.ombres, p.cascades), (1200.0, 2));
    }
}
