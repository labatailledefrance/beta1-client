//! Véhicules terrestres et aéronefs affichés avec leurs modèles
//! (`modeles/vehicules.p24v`, [`crate::modeles_vehicules`]) : sur le relief,
//! chacun est un petit arbre d'entités, une par pièce (caisse, tourelle,
//! rotors…), posé là où `dessiner` l'a placé ; les rotors tournent en vol. Le
//! modèle d'un type vient de l'affichage envoyé par le serveur
//! (`Affichage::modele`). Sans modèle (fichier absent, type sans modèle) ou
//! sur la carte, les traits de `dessiner` restent.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use crate::app::DonneesRes;
use crate::modeles_arbres::Niveau;
use crate::modeles_vehicules::{self, Modeles, Role};
use crate::reseau::Requetes;

/// Niveau lointain au-delà de cette distance de la caméra (m, à l'échelle du modèle).
const LOIN: f32 = 350.0;
/// Vitesse du rotor principal (rad/s) ; rotor de queue et hélices, plus vite.
const VITESSE_ROTOR: f32 = 9.0;
const VITESSE_QUEUE: f32 = 27.0;

pub struct VehiculesPlugin;

impl Plugin for VehiculesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VehiculesRes>()
            .init_resource::<PosesVehicules>()
            .insert_non_send(Requetes::<ReqVehicules>::new())
            .add_systems(Update, charger);
    }
}

#[derive(Clone, Copy)]
struct ReqVehicules;

/// Un véhicule ou un aéronef à poser, d'après `dessiner` : centre du rendu
/// (au sol pour un véhicule), cap (rad), échelle (taille minimale à l'écran),
/// rotors en marche.
pub(crate) struct PoseVehicule {
    pub numero: u32,
    pub modele: String,
    pub centre: Vec3,
    pub cap: f32,
    pub echelle: f32,
    pub en_vol: bool,
}

/// Véhicules et aéronefs à poser à cette image ; vidé et rempli par `dessiner`.
#[derive(Resource, Default)]
pub(crate) struct PosesVehicules(pub Vec<PoseVehicule>);

/// Modèles prêts : maillages des deux niveaux de chaque pièce (aucun pour
/// une pièce vide, qui ne sert que de pivot à ses enfants).
struct Prets {
    modeles: Modeles,
    meshes: HashMap<String, Vec<[Option<Handle<Mesh>>; 2]>>,
    materiau: Handle<StandardMaterial>,
}

#[derive(Resource, Default)]
pub(crate) struct VehiculesRes {
    demande: bool,
    recu: Option<Modeles>,
    prets: Option<Prets>,
    /// Entités posées : numéro → (racine, pièces, niveau affiché).
    poses: HashMap<u32, (Entity, Vec<Entity>, usize)>,
}

impl VehiculesRes {
    /// Le modèle `nom` est-il prêt à être affiché ?
    pub(crate) fn a_modele(&self, nom: &str) -> bool {
        self.prets.as_ref().is_some_and(|p| p.meshes.contains_key(nom))
    }
}

fn charger(
    donnees: Res<DonneesRes>,
    requetes: NonSend<Requetes<ReqVehicules>>,
    mut v: ResMut<VehiculesRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    if !v.demande
        && let Some(p) = &donnees.0.publications
    {
        requetes.get_essentiel(ReqVehicules, &p.url_assets(modeles_vehicules::CHEMIN));
        v.demande = true;
    }
    for (_, r) in requetes.drain() {
        match r.map_err(|e| format!("{e:?}")).and_then(|rep| Modeles::lire(&rep.octets)) {
            Ok(m) => v.recu = Some(m),
            Err(e) => warn!("{} absent ou illisible ({e}) : véhicules en traits", modeles_vehicules::CHEMIN),
        }
    }
    if let Some(modeles) = v.recu.take() {
        let meshes = modeles
            .modeles
            .iter()
            .map(|m| {
                let pieces = m
                    .pieces
                    .iter()
                    .map(|p| {
                        [0, 1].map(|n| (p.niveaux[n].triangles() > 0).then(|| meshes.add(maillage(&p.niveaux[n]))))
                    })
                    .collect();
                (m.nom.clone(), pieces)
            })
            .collect();
        let materiau = mats.add(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.85,
            reflectance: 0.2,
            // Quelques faces des modèles d'origine sont à l'envers.
            double_sided: true,
            cull_mode: None,
            ..default()
        });
        info!("véhicules : {} modèles", modeles.modeles.len());
        v.prets = Some(Prets { modeles, meshes, materiau });
    }
}

/// Soupe de triangles à faces plates : normale de chaque face.
fn maillage(n: &Niveau) -> Mesh {
    let mut normales = Vec::with_capacity(n.positions.len());
    for t in n.positions.as_chunks::<3>().0 {
        let [a, b, c] = t.map(Vec3::from);
        let nf = (b - a).cross(c - a).normalize_or(Vec3::Z).to_array();
        normales.extend([nf; 3]);
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, n.positions.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normales)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, n.couleurs.clone())
        .with_inserted_indices(Indices::U32(n.indices.clone()))
}

/// Rotation de la pièce autour de son pivot, dans le repère du modèle.
fn autour(pivot: [f32; 3], axe: u8, angle: f32) -> Transform {
    let p = Vec3::from(pivot);
    let a = [Vec3::X, Vec3::Y, Vec3::Z][usize::from(axe.min(2))];
    Transform::from_matrix(Mat4::from_translation(p) * Mat4::from_axis_angle(a, angle) * Mat4::from_translation(-p))
}

/// Pose les véhicules et les aéronefs de [`PosesVehicules`] (après `dessiner`, dans `app`).
pub(crate) fn poser(
    mut commands: Commands,
    poses: Res<PosesVehicules>,
    temps: Res<Time>,
    cameras: Query<&Transform, (With<Camera3d>, With<IsDefaultUiCamera>)>,
    mut v: ResMut<VehiculesRes>,
    mut transforms: Query<&mut Transform, Without<Camera3d>>,
    mut mesh3d: Query<&mut Mesh3d>,
) {
    let v = &mut *v;
    let Some(prets) = &v.prets else { return };
    let camera = cameras.single().map_or(Vec3::ZERO, |t| t.translation);
    // Disparus (ou passés sur la carte) : retirés.
    v.poses.retain(|numero, (racine, _, _)| {
        let garde = poses.0.iter().any(|p| p.numero == *numero);
        if !garde {
            commands.entity(*racine).despawn();
        }
        garde
    });
    let t = temps.elapsed_secs();
    for p in &poses.0 {
        let (Some(modele), Some(handles)) = (prets.modeles.modele(&p.modele), prets.meshes.get(&p.modele)) else {
            continue;
        };
        let niveau = usize::from(p.centre.distance(camera) / p.echelle > LOIN);
        let racine_t = Transform::from_translation(p.centre)
            .with_rotation(Quat::from_rotation_z(p.cap))
            .with_scale(Vec3::splat(p.echelle));
        let (racine, pieces, affiche) = v.poses.entry(p.numero).or_insert_with(|| {
            let racine = commands.spawn((racine_t, Visibility::Visible)).id();
            let mut pieces: Vec<Entity> = Vec::with_capacity(modele.pieces.len());
            for (k, piece) in modele.pieces.iter().enumerate() {
                let parent = piece.parent.map_or(racine, |i| pieces[i]);
                let mut e = commands.spawn((Transform::IDENTITY, Visibility::Inherited, ChildOf(parent)));
                if let Some(h) = &handles[k][niveau] {
                    e.insert((Mesh3d(h.clone()), MeshMaterial3d(prets.materiau.clone())));
                }
                pieces.push(e.id());
            }
            (racine, pieces, niveau)
        });
        if let Ok(mut tr) = transforms.get_mut(*racine) {
            *tr = racine_t;
        }
        if *affiche != niveau {
            for (k, e) in pieces.iter().enumerate() {
                match (&handles[k][niveau], mesh3d.get_mut(*e)) {
                    (Some(h), Ok(mut m)) => m.0 = h.clone(),
                    (Some(h), Err(_)) => {
                        commands.entity(*e).insert((Mesh3d(h.clone()), MeshMaterial3d(prets.materiau.clone())));
                    }
                    (None, Ok(_)) => {
                        commands.entity(*e).remove::<Mesh3d>();
                    }
                    (None, Err(_)) => {}
                }
            }
            *affiche = niveau;
        }
        // Rotors : en vol seulement ; le premier rotor d'axe Z est le principal.
        for (k, piece) in modele.pieces.iter().enumerate() {
            if piece.role != Role::Rotor {
                continue;
            }
            let vitesse = if piece.axe == 2 { VITESSE_ROTOR } else { VITESSE_QUEUE };
            let angle = if p.en_vol { (t * vitesse) % std::f32::consts::TAU } else { 0.3 * k as f32 };
            if let Ok(mut tr) = transforms.get_mut(pieces[k]) {
                *tr = autour(piece.pivot, piece.axe, angle);
            }
        }
    }
}
