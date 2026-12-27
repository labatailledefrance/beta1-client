//! Maillage de ce qui entoure la caméra : niveau de détail du relief, tiles oubliées, puis les
//! maillages à refaire (relief, bâtiments, arbres) dans le budget de sommets de l'image.

use beta1_common::geo::{Pos, TileId};
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use super::bati::{batir, faire_bati};
use super::crateres::{creuser, percer};
use super::routes::{RoutesMaillees, poser_ponts};
use super::{Terrain, Tuile, boisement, distance};
use crate::app::{CameraPrincipale, GlobeRes, StateRes, VueRes};
use crate::arbres::Palier;
use crate::rendu::{MatArbre, MatBatiment, MatRoute, MatSol, SolExt};
use crate::vue::Vue;
use crate::{grain, relief, sol};

/// Sommets maillés par image au plus, relief, bâtiments et arbres ensemble (au
/// moins un travail par image) : une dizaine de millisecondes de copie vers le GPU.
const SOMMETS_PAR_IMAGE: usize = 150_000;
/// Hauteur des jupes sous les bords des tiles (m).
const JUPE: f32 = 30.0;
/// Tiles oubliées au-delà de cette distance du point visé (m), au moins : plus loin
/// si le relief des réglages va plus loin ([`oubli`]).
const OUBLI: f32 = 16_000.0;

/// Distance d'oubli des tiles en cours (m) : au-delà des tiles demandées.
fn oubli() -> f32 {
    OUBLI.max(relief::niveaux()[3] * 1.12 + 2000.0)
}

/// Ce que voit la caméra pendant un maillage.
#[derive(Clone, Copy)]
pub(super) struct Cadre<'a> {
    pub v: &'a Vue,
    /// Le relief se voit : ni la carte, ni le globe.
    pub visible: bool,
    /// Position de la caméra (repère du rendu).
    pub camera: Vec3,
}

/// Pose une entité au centre `c` de sa tile, dans le repère du rendu. Sans rien écrire si elle y est déjà : elles sont des
/// milliers, et ce qui change de place est renvoyé au rendu.
pub(super) fn placer(pose: &mut Mut<Transform>, c: [f32; 2]) {
    let place = Vec3::new(c[0], c[1], 0.0);
    if pose.translation != place {
        pose.translation = place;
    }
}

/// Un maillage à refaire, pris dans le budget de sommets de l'image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Travail {
    /// Relief d'une tile au niveau voulu.
    Relief(TileId, u8),
    /// Maillages de bâtiments d'une tile, finis en tâche de fond, à poser.
    Bati(TileId),
    /// Morceau d'arbres d'une tile au palier voulu.
    Arbres(TileId, usize, Palier),
}

/// Travaux d'une image : (rang, distance à la caméra en mètres, travail) ; rang 0
/// pour le relief, fait avant le reste.
pub(super) type Travaux = Vec<(u8, f32, Travail)>;

/// Ordre des travaux d'une image : le relief d'abord (le sol avant ce qui pose dessus), puis
/// le plus proche de la caméra.
fn ordonner(travaux: &mut Travaux) {
    travaux.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
}

/// Niveau de détail de chaque tile prête ; tiles posées, cachées de loin ou sur
/// le globe, oubliées au-delà de 16 km. Les maillages à refaire sont faits
/// ensuite, dans le budget de sommets de l'image.
#[allow(clippy::too_many_arguments)]
pub(super) fn mailler(
    mut commands: Commands,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut terrain: ResMut<Terrain>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats_sol: ResMut<Assets<MatSol>>,
    mut mats_bati: ResMut<Assets<MatBatiment>>,
    mut mats_arbres: ResMut<Assets<MatArbre>>,
    mut images: ResMut<Assets<Image>>,
    mut mats_routes: ResMut<Assets<MatRoute>>,
    mut poses: Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    etat: Res<StateRes>,
) {
    let Some(v) = &vue.0 else { return };
    habiller_routes(&mut terrain, &mut mats_routes);
    let Ok(cam) = cameras.single() else { return };
    let visible = !globe.actif() && distance(v, &fenetres) <= relief::VISIBLE;
    let cadre = Cadre { v, visible, camera: cam.translation };
    let t = &mut *terrain;
    if let Some(recu) = t.grain_sol_recu.take() {
        t.grain_sol = Some(recu.map(|g| images.add(image_grain(g))));
    }
    if let Some(recu) = t.grain_recu.take() {
        t.grain = Some(recu.map(|g| images.add(image_grain(g))));
    }
    oublier(&mut commands, t, v.centre, &mut meshes, &mut mats_sol, &mut images);
    habiller(t, &mut mats_sol, &mut images);
    creuser(t, &etat.0);
    let mut travaux: Travaux = Vec::new();
    poser_relief(&mut commands, cadre, t, &mut meshes, &mut poses, &mut travaux);
    let affichage = etat.0.affichage.as_ref();
    batir(&mut commands, cadre, t, affichage, &mut meshes, &mut mats_bati, &mut poses, &mut travaux);
    let materiau = boisement::materiau(t, &mut mats_arbres);
    boisement::preparer(t, &materiau, &mut mats_arbres, &mut meshes, &mut images);
    boisement::bruler(t, &etat.0.feux);
    boisement::boiser(&mut commands, cadre, t, &mut meshes, &mut poses, &mut travaux);
    ordonner(&mut travaux);
    let mut budget = SOMMETS_PAR_IMAGE;
    for (_, _, travail) in travaux {
        if budget == 0 {
            break;
        }
        let sommets = match travail {
            Travail::Relief(id, n) => faire_relief(&mut commands, v, t, id, n, &mut meshes),
            Travail::Bati(id) => faire_bati(&mut commands, v, t, id, &mut meshes, budget),
            Travail::Arbres(id, k, p) => boisement::faire_arbres(&mut commands, v, t, id, k, p, &materiau, &mut meshes),
        };
        budget = budget.saturating_sub(sommets);
    }
    poser_ponts(&mut commands, t);
    percer(v, t, &etat.0, &mut mats_routes);
}

/// Matériaux des routes, aux réglages de l'affichage reçu.
fn habiller_routes(t: &mut Terrain, mats_routes: &mut Assets<MatRoute>) {
    let marquage = &t.reglages_routes.marquage;
    if t.mat_routes.is_none() {
        t.mat_routes = Some(mats_routes.add(crate::rendu::mat_route(marquage)));
    } else if t.affichage_montre != t.affichage_appris {
        for h in t.mats_routes() {
            if let Some(mut m) = mats_routes.get_mut(h) {
                m.extension.regler(marquage);
            }
        }
    }
    t.affichage_montre = t.affichage_appris;
}

/// Oublie les tiles loin du point visé, et celles qu'une nouvelle version vient de remplacer : données, entités et
/// maillages.
fn oublier(
    commands: &mut Commands,
    t: &mut Terrain,
    centre: Pos,
    meshes: &mut Assets<Mesh>,
    mats_sol: &mut Assets<MatSol>,
    images: &mut Assets<Image>,
) {
    let au_dela = oubli();
    let loin: Vec<TileId> =
        t.tiles.keys().filter(|id| centre.distance(Pos { tile: **id, local: [0.0, 0.0] }) > au_dela).copied().collect();
    let mut parties = std::mem::take(&mut t.retouches.remplacees);
    for id in loin {
        t.retouches.relues.remove(&id);
        t.emprises.oublier(id);
        parties.extend(t.tiles.remove(&id));
    }
    for tuile in parties {
        let Tuile::Prete { entite, mesh, mut pose, mat_sol, arbres_faits, routes_maillees, mut tarmac, fin, .. } =
            tuile
        else {
            continue;
        };
        tarmac.rendre(commands, entite, meshes);
        if let Some(r) = routes_maillees {
            r.rendre(meshes);
        }
        for (e, h, _) in arbres_faits.into_iter().flatten() {
            commands.entity(e).despawn();
            if let Some(h) = h {
                meshes.remove(&h);
            }
        }
        fin.rendre(images);
        if let Some((m, i)) = mat_sol {
            mats_sol.remove(&m);
            images.remove(&i);
        }
        if let Some(e) = entite {
            commands.entity(e).despawn();
        }
        if let Some(m) = mesh {
            meshes.remove(&m);
        }
        pose.rendre(commands, meshes);
    }
}

/// Matériau du sol des tiles qui viennent d'arriver, une fois le grain connu (reçu ou absent) ;
/// une tile côtière y prend sa marée.
fn habiller(t: &mut Terrain, mats_sol: &mut Assets<MatSol>, images: &mut Assets<Image>) {
    let Some(grain_sol) = &t.grain_sol else { return };
    for tuile in t.tiles.values_mut() {
        let Tuile::Prete { classes, mat_sol: mat_sol @ None, estran, maree, .. } = tuile else { continue };
        let Some(cl) = classes.take() else { continue };
        if !estran.is_empty() {
            *maree = Some((cl.clone().into_boxed_slice(), usize::MAX));
        }
        let i = images.add(image_classes(cl));
        let base =
            StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 1.0, reflectance: 0.1, ..default() };
        *mat_sol = Some((mats_sol.add(MatSol { base, extension: SolExt::new(i.clone(), grain_sol.clone()) }), i));
    }
}

/// Relief : niveau voulu de chaque tile habillée selon sa distance à la caméra (les maillages à
/// refaire vont dans `travaux`), et sa place dans le repère du rendu.
fn poser_relief(
    commands: &mut Commands,
    cadre: Cadre,
    t: &mut Terrain,
    meshes: &mut Assets<Mesh>,
    poses: &mut Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    travaux: &mut Travaux,
) {
    let Cadre { v, visible, camera } = cadre;
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { sol, niveau, entite, mesh: m, mat_sol: Some(_), creuse, .. } = tuile else { continue };
        let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
        let centre = Vec3::new(c[0], c[1], sol.altitude([0.0, 0.0]));
        let d = camera.distance(centre);
        let voulu = if visible { relief::niveau(d, *niveau) } else { *niveau };
        // Au même niveau, des cratères nouveaux ou comblés, une plaque posée ou retirée.
        if voulu != *niveau || creuse.a_refaire(voulu) {
            match voulu {
                // L'ancien maillage reste affiché jusqu'au nouveau.
                Some(n) => travaux.push((0, d, Travail::Relief(*id, n))),
                // Trop loin : maillage et entité rendus tout de suite, sans coût.
                None => {
                    if let Some(old) = m.take() {
                        meshes.remove(&old);
                    }
                    if let Some(e) = entite.take() {
                        commands.entity(e).despawn();
                    }
                    *niveau = None;
                }
            }
        }
        if let Some(e) = entite
            && let Ok((mut tr, mut vis)) = poses.get_mut(*e)
        {
            placer(&mut tr, c);
            let voulue = if visible { Visibility::Inherited } else { Visibility::Hidden };
            vis.set_if_neq(voulue);
        }
    }
}

/// Maille le relief de la tile `id` au niveau `n` ; rend le nombre de sommets.
fn faire_relief(
    commands: &mut Commands,
    v: &crate::vue::Vue,
    t: &mut Terrain,
    id: TileId,
    n: u8,
    meshes: &mut Assets<Mesh>,
) -> usize {
    let mat_routes = t.mat_routes.clone();
    let Some(Tuile::Prete {
        sol,
        niveau,
        entite,
        mesh: m,
        mat_sol: Some((materiau, _)),
        routes,
        routes_maillees,
        creuse,
        roussi,
        ..
    }) = t.tiles.get_mut(&id)
    else {
        return 0;
    };
    let abaisse = crate::crateres::abaisser(id, sol, n, &creuse.plaques);
    let maillage = crate::crateres::mailler(abaisse.as_ref().unwrap_or(sol), n, JUPE, creuse.trous.as_deref());
    creuse.refait(n);
    let sommets = maillage.positions.len();
    let h = meshes.add(mesh(maillage));
    if let Some(old) = m.replace(h.clone()) {
        meshes.remove(&old);
    }
    match entite {
        Some(e) => {
            commands.entity(*e).insert(Mesh3d(h));
        }
        None => {
            let c = v.monde(Pos { tile: id, local: [0.0, 0.0] });
            *entite = Some(
                commands
                    // Le relief reçoit les ombres sans en projeter : sous un soleil
                    // rasant, son ombre en cascade lointaine fait des escaliers.
                    .spawn((
                        Mesh3d(h),
                        MeshMaterial3d(materiau.clone()),
                        Transform::from_xyz(c[0], c[1], 0.0),
                        bevy::light::NotShadowCaster,
                    ))
                    .id(),
            );
            // Routes (C-09) : enfants du relief, à la même place, rendues avec lui.
            if let (Some(e), Some(mat)) = (*entite, roussi.routes.as_ref().or(mat_routes.as_ref())) {
                if let Some(r) = routes.take() {
                    *routes_maillees = Some(RoutesMaillees::new(*r, meshes));
                }
                if let Some(r) = routes_maillees {
                    r.poser(commands, (id, e), mat);
                }
            }
        }
    }
    *niveau = Some(n);
    sommets
}

/// Maillage Bevy d'un maillage du relief.
pub(crate) fn mesh(m: relief::Maillage) -> Mesh {
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, m.normales)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, m.couleurs)
        .with_inserted_indices(Indices::U32(m.indices));
    // Repère en mètres (sol, toits) ou de façade (murs) ; code de façade (bâtiments).
    if !m.uv.is_empty() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, m.uv);
    }
    if !m.uv_b.is_empty() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, m.uv_b);
    }
    mesh
}

/// Image du grain : tableau de textures sRGB, mipmaps compris, répété.
pub(super) fn image_grain(g: grain::Tableau) -> Image {
    crate::rendu::image_tableau(g, crate::rendu::repete())
}

/// Image de la carte des classes du sol : `R8Uint`, lue texel par texel.
pub(super) fn image_classes(classes: Vec<u8>) -> Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let c = sol::COTE as u32;
    Image::new(
        Extent3d { width: c, height: c, depth_or_array_layers: 1 },
        TextureDimension::D2,
        classes,
        TextureFormat::R8Uint,
        RenderAssetUsages::RENDER_WORLD,
    )
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::tasks::{AsyncComputeTaskPool, TaskPool};

    use super::super::decodage::tests::decodee;
    use super::super::essais::{centre, tile_en};
    use super::*;

    #[test]
    fn relief_d_abord_puis_le_plus_proche() {
        let id = tile_en(146);
        let mut t = vec![
            (1, 50.0, Travail::Bati(id)),
            (0, 900.0, Travail::Relief(id, 1)),
            (1, 20.0, Travail::Arbres(id, 3, Palier::Pres)),
            (0, 100.0, Travail::Relief(id, 0)),
        ];
        ordonner(&mut t);
        assert_eq!(t.iter().map(|x| x.1).collect::<Vec<_>>(), [100.0, 900.0, 20.0, 50.0]);
    }

    /// Monde d'une seule tile, décodée, sous la caméra.
    fn monde() -> World {
        let id = tile_en(146);
        let mut w = World::new();
        let mut t = Terrain::default();
        t.tiles.insert(id, Tuile::prete(decodee(id), 0));
        w.insert_resource(t);
        let mut v = Vue::new(centre(id));
        v.echelle = 1.0;
        w.insert_resource(VueRes(Some(v)));
        let mut etat = StateRes::default();
        etat.0.affichage = Some(crate::batiments::tests::affichage());
        w.insert_resource(etat);
        w.init_resource::<GlobeRes>();
        w.init_resource::<Assets<Mesh>>();
        w.init_resource::<Assets<Image>>();
        w.init_resource::<Assets<MatSol>>();
        w.init_resource::<Assets<MatBatiment>>();
        w.init_resource::<Assets<MatArbre>>();
        w.init_resource::<Assets<MatRoute>>();
        w.spawn((CameraPrincipale, Transform::from_xyz(0.0, 0.0, 300.0)));
        w
    }

    /// Entités maillées, maillages et images gardés.
    fn poses(w: &mut World) -> (usize, usize, usize) {
        let n = w.query::<&Mesh3d>().iter(w).count();
        (n, w.resource::<Assets<Mesh>>().len(), w.resource::<Assets<Image>>().len())
    }

    /// Maille jusqu'à ce que les tâches de fond aient rendu `n` entités.
    fn attendre(w: &mut World, n: usize) {
        for _ in 0..500 {
            w.run_system_once(mailler).unwrap();
            if poses(w).0 == n {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{:?} au lieu de {n} entités", poses(w));
    }

    #[test]
    fn tile_maillee_une_fois_le_grain_connu_puis_oubliee_au_loin() {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let mut w = monde();
        w.run_system_once(mailler).unwrap();
        assert_eq!(poses(&mut w), (0, 0, 0), "le sol attend son grain");
        // Grains absents de la publication : teintes unies. Le relief, puis le bâtiment.
        let mut t = w.resource_mut::<Terrain>();
        (t.grain_sol_recu, t.grain_recu) = (Some(None), Some(None));
        w.run_system_once(mailler).unwrap();
        assert_eq!(poses(&mut w), (1, 1, 1));
        attendre(&mut w, 2);
        assert_eq!(poses(&mut w), (2, 2, 1));
        w.run_system_once(mailler).unwrap();
        assert_eq!(poses(&mut w), (2, 2, 1), "rien à refaire");
        // Une tile côtière attend sa marée.
        let t = w.resource::<Terrain>();
        assert!(matches!(t.tiles.get(&tile_en(146)), Some(Tuile::Prete { maree: Some((_, usize::MAX)), .. })));
        // Le point visé part au loin : données, entités, maillages et images rendus.
        w.resource_mut::<VueRes>().0 = Some(Vue::new(centre(tile_en(400))));
        w.run_system_once(mailler).unwrap();
        assert!(w.resource::<Terrain>().tiles.is_empty());
        assert_eq!(poses(&mut w), (0, 0, 0));
        assert!(w.resource::<Assets<MatSol>>().is_empty());
    }
}
