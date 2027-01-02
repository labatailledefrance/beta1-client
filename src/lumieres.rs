//! Lumières de la nuit (G-04) : là où la région a le courant, les lampadaires éclairent la rue et des fenêtres
//! restent allumées ; ailleurs, la nuit est noire. Une centrale qui redémarre rallume toute sa région d'un coup.
//!
//! - De près, chaque lampe est une lumière du moteur ([`crate::mobilier::Lampe`]) : elle éclaire le sol, les murs
//!   et ceux qui passent, sans ombre portée.
//! - À toute distance, un halo par lampe, un maillage par tile ([`MatHalo`]) : une ville se voit de loin.
//! - Les fenêtres sont dessinées par les shaders des bâtiments ; l'étiquette de leur maillage
//!   ([`Eclairable`]) leur dit la force des lumières.
//!
//! La région se lit au centre de la tile : une centrale en dessert des milliers, la limite est à un kilomètre près.
//! La force monte au crépuscule, par degrés, sans clignoter (C-08).

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, MeshTag, PrimitiveTopology};
use bevy::prelude::*;

use beta1_common::affichage::mobilier::Element;
use beta1_common::communes::Communes;
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::CratereVue;

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::ciel_rendu::Nuit;
use crate::communes::CommunesRes;
use crate::mobilier::{Lampe, emporte};
use crate::options::Graphismes;
use crate::rendu::{Eclairable, FORCE_MAX, MatHalo};
use crate::routes::mobilier::Pose;
use crate::state::{ClientState, StateRes};
use crate::terrain::Terrain;

/// Part de nuit où les lumières s'allument, et où elles sont à pleine force : autour du coucher du soleil.
const ALLUMAGE: [f32; 2] = [0.35, 0.8];
/// Rayon d'un halo (m).
const RAYON: f32 = 1.6;

/// Halos d'une tile.
struct Halos {
    /// `None` : aucune lampe debout.
    pose: Option<(Entity, Handle<Mesh>)>,
    /// Cratères de la tile quand ils ont été faits.
    crateres: usize,
}

/// Halos posés, et leur matériau.
#[derive(Resource, Default)]
struct Lumieres {
    tiles: HashMap<TileId, Halos>,
    materiau: Option<Handle<MatHalo>>,
}

/// Lumières de la nuit.
pub struct LumieresPlugin;

impl Plugin for LumieresPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Lumieres>()
            .add_systems(Update, (allumer, poser_halos).in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Force des lumières pour cette part de nuit, de 0 à [`FORCE_MAX`].
fn force(nuit: f32) -> u32 {
    let [debut, fin] = ALLUMAGE;
    (((nuit - debut) / (fin - debut)).clamp(0.0, 1.0) * FORCE_MAX as f32).round() as u32
}

/// La région d'une tile a le courant.
fn alimentee(s: &ClientState, communes: &Communes, terrain: &Terrain, t: TileId) -> bool {
    let commune = terrain.commune_de(t).and_then(|c| communes.commune(c));
    commune.is_some_and(|c| s.energie.region(communes, c).alimentee())
}

/// Allume ou éteint les fenêtres et les lampes proches : toutes quand la nuit ou les régions changent, sinon celles
/// qui viennent d'être posées.
fn allumer(
    (etat, nuit, terrain, communes): (Res<StateRes>, Res<Nuit>, Res<Terrain>, Option<Res<CommunesRes>>),
    mut fenetres: Query<(Ref<Eclairable>, &mut MeshTag)>,
    mut lampes: Query<(Ref<Lampe>, &mut PointLight, &mut Visibility)>,
    mut montre: Local<Option<(u32, u64, bool)>>,
) {
    let communes = communes.as_ref().and_then(|c| c.lues());
    let force = force(nuit.0);
    let voulu = Some((force, etat.0.energie.version, communes.is_some()));
    let tout = std::mem::replace(&mut *montre, voulu) != voulu;
    let mut tiles: HashMap<TileId, u32> = HashMap::new();
    let mut de = |t: TileId| {
        let allumee = || communes.is_some_and(|c| alimentee(&etat.0, c, &terrain, t));
        *tiles.entry(t).or_insert_with(|| if force > 0 && allumee() { force } else { 0 })
    };
    for (e, mut etiquette) in &mut fenetres {
        if tout || e.is_added() {
            etiquette.set_if_neq(MeshTag::new(de(e.0)));
        }
    }
    for (l, mut lumiere, mut vis) in &mut lampes {
        if tout || l.is_added() {
            let f = de(l.tile);
            lumiere.intensity = l.flux * f as f32 / FORCE_MAX as f32;
            vis.set_if_neq(if f > 0 { Visibility::Inherited } else { Visibility::Hidden });
        }
    }
}

/// Un carré par lampe debout, à la teinte de sa lumière ; `None` : aucune.
fn maillage(poses: &[Pose], mobilier: &[Element], crateres: &[CratereVue]) -> Option<Mesh> {
    let debout = poses.iter().filter(|p| !emporte(p, crateres));
    let lampe = |p: &Pose| mobilier.get(usize::from(p.element)).and_then(|e| p.lampe(e)).map(|(o, l)| (o, l.couleur));
    carres(&debout.filter_map(lampe).collect::<Vec<_>>())
}

/// Un carré de halo par lampe : sa place, et la teinte de sa lumière ; `None` : aucune.
pub(crate) fn carres(lampes: &[([f32; 3], [u8; 3])]) -> Option<Mesh> {
    let (mut positions, mut coins, mut couleurs) = (Vec::new(), Vec::new(), Vec::new());
    for &(lampe, [r, v, b]) in lampes {
        positions.extend([lampe; 4]);
        coins.extend([[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]);
        couleurs.extend([Color::srgb_u8(r, v, b).to_linear().to_f32_array(); 4]);
    }
    let indices = (0..positions.len() as u32).step_by(4).flat_map(|i| [i, i + 1, i + 2, i, i + 2, i + 3]).collect();
    (!positions.is_empty()).then(|| {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, coins)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, couleurs)
            .with_inserted_indices(Indices::U32(indices))
    })
}

/// Distances (m) où le brouillard de la caméra commence et cache tout ; sans brouillard, au bout du monde.
pub(crate) fn brume(brouillard: Option<&DistanceFog>) -> (f32, f32) {
    match brouillard.map(|b| &b.falloff) {
        Some(FogFalloff::Linear { start, end }) => (*start, *end),
        _ => (f32::MAX / 4.0, f32::MAX / 2.0),
    }
}

/// Pose les halos des tiles éclairées, la plus proche d'abord, une par image ; les suit quand l'origine du rendu est
/// recalée (C-01) ; les retire au jour, ou quand un cratère a emporté des lampes.
#[allow(clippy::too_many_arguments)]
fn poser_halos(
    mut commands: Commands,
    mut l: ResMut<Lumieres>,
    (etat, nuit, terrain, communes): (Res<StateRes>, Res<Nuit>, Res<Terrain>, Option<Res<CommunesRes>>),
    (vue, globe, graphismes): (Res<VueRes>, Res<GlobeRes>, Res<Graphismes>),
    fenetres: Query<&Window>,
    cameras: Query<(&Transform, Option<&DistanceFog>), With<CameraPrincipale>>,
    mut places: Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    (mut meshes, mut mats): (ResMut<Assets<Mesh>>, ResMut<Assets<MatHalo>>),
) {
    let (Some(v), Ok((camera, brouillard)), Some(affichage)) = (&vue.0, cameras.single(), &etat.0.affichage) else {
        return;
    };
    let visible =
        !globe.actif() && v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= crate::relief::VISIBLE;
    // Sans mobilier (réglage), pas de lampadaires : pas de halos.
    let force = if graphismes.mobilier_m() > 0 { force(nuit.0) } else { 0 };
    let communes = communes.as_ref().and_then(|c| c.lues()).filter(|_| force > 0);
    let allumee = |t: TileId| communes.is_some_and(|c| alimentee(&etat.0, c, &terrain, t));
    let crateres = |t: TileId| etat.0.coupures.get(&t).map_or(&[][..], |c| &c.crateres[..]);
    let origine = |t: TileId| Vec2::from(v.monde(Pos { tile: t, local: [0.0, 0.0] })).extend(0.0);

    let Lumieres { tiles, materiau } = &mut *l;
    tiles.retain(|&t, h| {
        let garde = h.crateres == crateres(t).len() && terrain.mobilier(t).is_some() && allumee(t);
        if let Some((e, m)) = h.pose.take_if(|_| !garde) {
            commands.entity(e).despawn();
            meshes.remove(&m);
        }
        garde
    });
    for (&t, h) in tiles.iter() {
        let Some((mut place, mut vis)) = h.pose.as_ref().and_then(|(e, _)| places.get_mut(*e).ok()) else { continue };
        place.set_if_neq(Transform::from_translation(origine(t)));
        vis.set_if_neq(if visible { Visibility::Inherited } else { Visibility::Hidden });
    }
    if !visible || communes.is_none() {
        return;
    }
    let (debut, fin) = brume(brouillard);
    let reglage = Vec4::new(force as f32 / FORCE_MAX as f32, RAYON, debut, fin);
    let materiau = materiau.get_or_insert_with(|| mats.add(MatHalo { reglage })).clone();
    if mats.get(&materiau).is_some_and(|m| m.reglage != reglage)
        && let Some(mut m) = mats.get_mut(&materiau)
    {
        m.reglage = reglage;
    }
    let distance = |t: &TileId| origine(*t).xy().distance_squared(camera.translation.xy());
    let absentes = terrain.meublees().filter(|t| !tiles.contains_key(t) && allumee(*t));
    let Some(t) = absentes.min_by(|a, b| distance(a).total_cmp(&distance(b))) else { return };
    let mesh = terrain.mobilier(t).and_then(|p| maillage(p, affichage.mobilier(), crateres(t)));
    let pose = mesh.map(|m| {
        let h = meshes.add(m);
        let place = Transform::from_translation(origine(t));
        let e =
            commands.spawn((Mesh3d(h.clone()), MeshMaterial3d(materiau), place, NotShadowCaster, NotShadowReceiver));
        (e.id(), h)
    });
    tiles.insert(t, Halos { pose, crateres: crateres(t).len() });
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::affichage::mobilier::{Lumiere, Place};

    use super::*;

    /// Tiles dont les lampadaires ont leurs halos.
    pub(crate) fn halos(m: &World) -> usize {
        m.resource::<Lumieres>().tiles.values().filter(|h| h.pose.is_some()).count()
    }

    #[test]
    fn les_lumieres_suivent_le_crepuscule() {
        assert_eq!((force(0.0), force(0.35), force(0.8), force(1.0)), (0, 0, FORCE_MAX, FORCE_MAX));
        assert!((1..FORCE_MAX).contains(&force(0.5)), "au coucher du soleil, elles montent");
    }

    #[test]
    fn un_halo_par_lampe_debout() {
        let element = |lumiere| Element {
            id: "objet".into(),
            modele: "objet".into(),
            face: 0,
            recul: 600,
            part: 100,
            place: Place::Rue { ecart: 30_000, largeur_min: 0, deux_cotes: 9_000, importance: 5 },
            lumiere,
        };
        let lumiere = Lumiere { hauteur: 8_000, avance: 1_600, rayon: 16_000, couleur: [255, 219, 168] };
        let mobilier = [element(None), element(Some(lumiere))];
        let pose = |element, x| Pose { element, pied: [x, 0.0, 0.0], cap: 0.0 };
        let poses = [pose(0, 0.0), pose(1, 50.0), pose(1, 100.0)];
        let sommets = |crateres: &[CratereVue]| maillage(&poses, &mobilier, crateres).map(|m| m.count_vertices());
        assert_eq!(sommets(&[]), Some(8), "un banc n'éclaire pas");
        let cratere = |x| CratereVue { local: [x, 0.0], rayon: 4.0, coupe: false };
        assert_eq!(sommets(&[cratere(50.0)]), Some(4));
        assert_eq!(sommets(&[cratere(50.0), cratere(100.0)]), None);
    }
}
