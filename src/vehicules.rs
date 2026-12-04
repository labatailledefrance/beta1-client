//! Véhicules terrestres et aéronefs affichés avec leurs modèles
//! (`modeles/vehicules.p24v`, [`crate::modeles_vehicules`]) : sur le relief,
//! chacun est un petit arbre d'entités, une par pièce (caisse, tourelle,
//! rotors…), posé là où `dessiner` l'a placé ; les rotors tournent en vol. Le
//! modèle d'un type vient de l'affichage envoyé par le serveur
//! (`Affichage::modele`). Sans modèle (fichier absent, type sans modèle) ou
//! sur la carte, les traits de `dessiner` restent.
//!
//! Aéronefs animés d'après leur mouvement récent ([`Mouvement`]) : roulis en
//! virage (inclinaison d'un virage coordonné, tan φ = v ω / g), tangage (piqué
//! d'un hélicoptère qui avance, assiette d'un avion qui monte ou descend),
//! lissés comme un filtre passe-bas ; rotors qui accélèrent au décollage et
//! ralentissent posés ; postcombustion d'un avion au décollage. Un avion a
//! son origine au centre du modèle : il est relevé sur ses roues.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use beta1_common::protocol::PhaseVol;

use crate::app::{CameraPrincipale, DonneesRes};
use crate::extrapolation::Mouvement;
use crate::modeles_arbres::Niveau;
use crate::modeles_vehicules::{self, Genre, Modeles, Role};
use crate::rendu::{MatSilhouette, SilhouetteExt};
use crate::reseau::Requetes;

/// Niveau lointain au-delà de cette distance de la caméra (m, à l'échelle du modèle).
const LOIN: f32 = 350.0;
/// Vitesse du rotor principal (rad/s) ; rotor de queue et hélices, plus vite.
const VITESSE_ROTOR: f32 = 9.0;
const VITESSE_QUEUE: f32 = 27.0;
/// Montée en régime des rotors (s, de l'arrêt au plein régime) et ralenti (s).
const MISE_EN_REGIME: f32 = 4.0;
const RALENTI: f32 = 12.0;
/// Constante de temps du lissage du roulis et du tangage (s).
const LISSAGE: f32 = 0.6;
/// Roulis au plus (rad) : avion, hélicoptère.
const ROULIS_AVION: f32 = 1.05;
const ROULIS_HELICO: f32 = 0.45;
/// Piqué d'un hélicoptère par m/s de vitesse (rad), et au plus.
const PIQUE_PAR_MS: f32 = 0.0025;
const PIQUE_MAX: f32 = 0.2;
/// Assiette d'un avion au plus (rad).
const ASSIETTE_MAX: f32 = 0.45;
/// Postcombustion : pendant le roulage au décollage et le début de la montée (s).
const POSTCOMBUSTION: f32 = 20.0;
/// Silhouette (C-06) : un obstacle compte s'il est à plus de cette distance (m, à
/// l'échelle du modèle) devant l'origine du véhicule ; en deçà, ce sont ses propres faces.
const MARGE_SILHOUETTE: f32 = 5.5;
/// Pesanteur (m/s²).
const G: f32 = 9.81;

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
/// (au sol pour un véhicule), cap (rad), échelle (taille minimale à l'écran) ;
/// pour un aéronef, sa phase de vol et son mouvement récent.
pub struct PoseVehicule {
    pub numero: u32,
    pub modele: String,
    pub centre: Vec3,
    pub cap: f32,
    pub echelle: f32,
    pub vol: Option<(PhaseVol, Mouvement)>,
    /// Cap de la tourelle (rad, repère de la carte), si le véhicule en a une.
    pub tourelle: Option<f32>,
}

/// Animation d'un aéronef, d'une image à l'autre.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Anim {
    /// Angle des rotors (rad) et régime (0 à l'arrêt, 1 en vol).
    pub rotor: f32,
    pub regime: f32,
    /// Roulis (rad, positif aile gauche basse) et tangage (rad, positif nez haut), lissés.
    pub roulis: f32,
    pub tangage: f32,
    /// Parti du sol (posé, puis roulage ou montée) : décollage en cours.
    pub decollage: bool,
    /// Durée (s) depuis le début de la montée.
    pub montee: f32,
}

impl Anim {
    /// Avance l'animation de `dt` s pour un aéronef de genre `genre`.
    pub fn avancer(&mut self, genre: Genre, phase: PhaseVol, m: Mouvement, dt: f32) {
        let en_vol = phase != PhaseVol::Pose;
        let voulu = if en_vol { 1.0 } else { 0.0 };
        let pas = if en_vol { dt / MISE_EN_REGIME } else { dt / RALENTI };
        self.regime += (voulu - self.regime).clamp(-pas, pas);
        self.rotor = (self.rotor + VITESSE_ROTOR * self.regime * dt) % std::f32::consts::TAU;
        match phase {
            PhaseVol::Pose => {
                self.decollage = true;
                self.montee = 0.0;
            }
            PhaseVol::Montee => self.montee += dt,
            PhaseVol::Croisiere | PhaseVol::Descente | PhaseVol::Panne => self.decollage = false,
            // Au sol, il garde ce qu'il était : décollage depuis l'emplacement, ou atterrissage.
            PhaseVol::Roulage | PhaseVol::Taxi => {}
        }
        let au_sol = matches!(phase, PhaseVol::Pose | PhaseVol::Roulage | PhaseVol::Taxi);
        let (roulis, tangage) = if au_sol {
            (0.0, 0.0)
        } else {
            // Virage coordonné : tan φ = v ω / g.
            let incline = (m.vitesse * m.virage / G).atan();
            match genre {
                Genre::Avion => (
                    incline.clamp(-ROULIS_AVION, ROULIS_AVION),
                    m.vz.atan2(m.vitesse.max(1.0)).clamp(-ASSIETTE_MAX, ASSIETTE_MAX),
                ),
                _ => (incline.clamp(-ROULIS_HELICO, ROULIS_HELICO), -(m.vitesse * PIQUE_PAR_MS).min(PIQUE_MAX)),
            }
        };
        let k = 1.0 - (-dt / LISSAGE).exp();
        self.roulis += (roulis - self.roulis) * k;
        self.tangage += (tangage - self.tangage) * k;
    }

    /// Postcombustion allumée ?
    pub fn postcombustion(&self, phase: PhaseVol) -> bool {
        self.decollage && (phase == PhaseVol::Roulage || (phase == PhaseVol::Montee && self.montee < POSTCOMBUSTION))
    }

    /// Rotation du modèle : cap, puis tangage, puis roulis (+X avant, +Y gauche).
    pub fn rotation(&self, cap: f32) -> Quat {
        Quat::from_rotation_z(cap) * Quat::from_rotation_y(-self.tangage) * Quat::from_rotation_x(-self.roulis)
    }
}

/// Véhicules et aéronefs à poser à cette image ; vidé et rempli par `dessiner`.
#[derive(Resource, Default)]
pub struct PosesVehicules(pub Vec<PoseVehicule>);

/// Modèles prêts : maillages des deux niveaux de chaque pièce (aucun pour
/// une pièce vide, qui ne sert que de pivot à ses enfants), bas du modèle et
/// tuyères d'un avion.
struct Prets {
    modeles: Modeles,
    meshes: HashMap<String, Vec<[Option<Handle<Mesh>>; 2]>>,
    geometrie: HashMap<String, Geometrie>,
    materiau: Handle<StandardMaterial>,
    /// Silhouette à travers les murs (C-06).
    silhouette: Handle<MatSilhouette>,
    flamme: (Handle<Mesh>, Handle<StandardMaterial>),
}

/// Ce que l'animation tire de la forme d'un modèle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Geometrie {
    /// Point le plus bas (m, repère du modèle).
    bas: f32,
    /// Tuyères : centre de l'arrière du modèle (m) et écart entre les deux (m).
    tuyeres: [f32; 3],
    ecart: f32,
}

impl Geometrie {
    fn de(m: &modeles_vehicules::Modele) -> Geometrie {
        let points = || m.pieces.iter().flat_map(|p| p.niveaux[0].positions.iter());
        let bas = points().map(|p| p[2]).fold(f32::MAX, f32::min);
        // Fuselage : les points proches de l'axe (ni ailes ni empennages latéraux) et
        // dans la moitié basse de cette tranche (pas la dérive, qui recule plus loin
        // que les tuyères sur un Rafale).
        let axe: Vec<&[f32; 3]> = points().filter(|p| p[1].abs() < AXE).collect();
        let zb = axe.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
        let zh = axe.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        let fuselage: Vec<&[f32; 3]> = axe.into_iter().filter(|p| p[2] <= zb + (zh - zb) * 0.5).collect();
        let arriere = fuselage.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        // Tuyères : centre des points du fuselage à moins de 50 cm de son extrémité arrière.
        let fond: Vec<&&[f32; 3]> = fuselage.iter().filter(|p| p[0] < arriere + 0.5).collect();
        let n = fond.len().max(1) as f32;
        let y = fond.iter().map(|p| p[1]).sum::<f32>() / n;
        let z = fond.iter().map(|p| p[2]).sum::<f32>() / n;
        let large = fond.iter().map(|p| (p[1] - y).abs()).fold(0.0, f32::max);
        let fini = |x: f32| if x.is_finite() { x } else { 0.0 };
        Geometrie { bas: fini(bas), tuyeres: [fini(arriere), fini(y), fini(z)], ecart: (large * 0.5).clamp(0.3, 0.8) }
    }
}

/// Demi-largeur de la tranche du fuselage autour de l'axe (m).
const AXE: f32 = 1.2;

/// Un véhicule posé : racine, pièces et leurs silhouettes, niveau affiché.
type Pose = (Entity, Vec<(Entity, Entity)>, usize);

#[derive(Resource, Default)]
pub struct VehiculesRes {
    demande: bool,
    recu: Option<Modeles>,
    prets: Option<Prets>,
    /// Entités posées : numéro → (racine, pièces et leurs silhouettes, niveau affiché).
    poses: HashMap<u32, Pose>,
    /// Animation des aéronefs, et flammes de postcombustion posées.
    anims: HashMap<u32, Anim>,
    /// Angle dessiné de la tourelle par rapport à la caisse (rad), lissé.
    tourelles: HashMap<u32, f32>,
    flammes: HashMap<u32, Entity>,
}

impl VehiculesRes {
    /// Régime des rotors d'un aéronef posé avec son modèle (0 à l'arrêt, 1 en vol).
    pub(crate) fn regime(&self, numero: u32) -> Option<f32> {
        self.anims.get(&numero).map(|a| a.regime)
    }

    /// Le modèle `nom` est-il prêt à être affiché ?
    pub fn a_modele(&self, nom: &str) -> bool {
        self.prets.as_ref().is_some_and(|p| p.meshes.contains_key(nom))
    }
}

fn charger(
    donnees: Res<DonneesRes>,
    requetes: NonSend<Requetes<ReqVehicules>>,
    mut v: ResMut<VehiculesRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut silhouettes: ResMut<Assets<MatSilhouette>>,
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
        // Flamme : cône de 3 m pointé vers l'arrière (-X), base à l'origine.
        let cone = meshes.add(
            Mesh::from(Cone::new(0.42, 3.0)).transformed_by(
                Transform::from_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2))
                    .with_translation(Vec3::new(-1.5, 0.0, 0.0)),
            ),
        );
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
        let feu = mats.add(StandardMaterial {
            base_color: Color::srgba(1.0, 0.62, 0.25, 0.85),
            emissive: LinearRgba::rgb(6.0, 2.6, 0.8),
            unlit: true,
            alpha_mode: AlphaMode::Add,
            cull_mode: None,
            ..default()
        });
        let geometrie = modeles.modeles.iter().map(|m| (m.nom.clone(), Geometrie::de(m))).collect();
        info!("véhicules : {} modèles", modeles.modeles.len());
        let silhouette = silhouettes.add(MatSilhouette {
            base: crate::rendu::base_silhouette(),
            extension: SilhouetteExt {
                couleur: crate::rendu::couleur_silhouette(crate::interface::charte::AMI),
                reglage: Vec4::new(MARGE_SILHOUETTE, 1.0, 0.0, 0.0),
            },
        });
        v.prets = Some(Prets { modeles, meshes, geometrie, materiau, silhouette, flamme: (cone, feu) });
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

/// Change le maillage d'une entité (pièce ou silhouette) au changement de niveau.
fn changer_maillage<M: Material>(
    commands: &mut Commands,
    mesh3d: &mut Query<&mut Mesh3d>,
    e: Entity,
    h: Option<&Handle<Mesh>>,
    materiau: &Handle<M>,
) {
    match (h, mesh3d.get_mut(e)) {
        (Some(h), Ok(mut m)) => m.0 = h.clone(),
        (Some(h), Err(_)) => {
            commands.entity(e).insert((Mesh3d(h.clone()), MeshMaterial3d(materiau.clone())));
        }
        (None, Ok(_)) => {
            commands.entity(e).remove::<Mesh3d>();
        }
        (None, Err(_)) => {}
    }
}

/// Écart d'angle de `a` à `b`, dans ]-π, π].
fn ecart_angle(a: f32, b: f32) -> f32 {
    let d = (b - a).rem_euclid(std::f32::consts::TAU);
    if d > std::f32::consts::PI { d - std::f32::consts::TAU } else { d }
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
    cameras: Query<&Transform, (With<Camera3d>, With<CameraPrincipale>)>,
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
    v.anims.retain(|numero, _| poses.0.iter().any(|p| p.numero == *numero));
    v.tourelles.retain(|numero, _| poses.0.iter().any(|p| p.numero == *numero));
    // Les flammes sont filles de la racine : parties avec elle.
    v.flammes.retain(|numero, _| v.poses.contains_key(numero));
    let (t, dt) = (temps.elapsed_secs(), temps.delta_secs());
    for p in &poses.0 {
        let (Some(modele), Some(handles)) = (prets.modeles.modele(&p.modele), prets.meshes.get(&p.modele)) else {
            continue;
        };
        let geo = prets.geometrie.get(&p.modele).copied();
        let anim = p.vol.map(|(phase, m)| {
            let a = v.anims.entry(p.numero).or_insert_with(|| Anim {
                // Vu pour la première fois en vol : rotors déjà en régime.
                regime: if phase == PhaseVol::Pose { 0.0 } else { 1.0 },
                ..Anim::default()
            });
            a.avancer(modele.genre, phase, m, dt);
            (*a, phase)
        });
        let niveau = usize::from(p.centre.distance(camera) / p.echelle > LOIN);
        let rotation = anim.map_or(Quat::from_rotation_z(p.cap), |(a, _)| a.rotation(p.cap));
        // Un avion a son origine au centre : relevé sur ses roues.
        let releve = match (modele.genre, geo) {
            (Genre::Avion, Some(g)) => -g.bas * p.echelle,
            _ => 0.0,
        };
        let racine_t = Transform::from_translation(p.centre + Vec3::Z * releve)
            .with_rotation(rotation)
            .with_scale(Vec3::splat(p.echelle));
        let (racine, pieces, affiche) = v.poses.entry(p.numero).or_insert_with(|| {
            let racine = commands.spawn((racine_t, Visibility::Visible)).id();
            let mut pieces: Vec<(Entity, Entity)> = Vec::with_capacity(modele.pieces.len());
            for (k, piece) in modele.pieces.iter().enumerate() {
                let parent = piece.parent.map_or(racine, |i| pieces[i].0);
                let mut e = commands.spawn((Transform::IDENTITY, Visibility::Inherited, ChildOf(parent)));
                if let Some(h) = &handles[k][niveau] {
                    e.insert((Mesh3d(h.clone()), MeshMaterial3d(prets.materiau.clone())));
                }
                let e = e.id();
                let mut s = commands.spawn((Transform::IDENTITY, Visibility::Inherited, ChildOf(e)));
                if let Some(h) = &handles[k][niveau] {
                    s.insert((Mesh3d(h.clone()), MeshMaterial3d(prets.silhouette.clone())));
                }
                pieces.push((e, s.id()));
            }
            (racine, pieces, niveau)
        });
        if let Ok(mut tr) = transforms.get_mut(*racine) {
            *tr = racine_t;
        }
        if *affiche != niveau {
            for (k, (e, s)) in pieces.iter().enumerate() {
                let h = handles[k][niveau].as_ref();
                changer_maillage(&mut commands, &mut mesh3d, *e, h, &prets.materiau);
                changer_maillage(&mut commands, &mut mesh3d, *s, h, &prets.silhouette);
            }
            *affiche = niveau;
        }
        // Tourelle : tournée vers son cap reçu, par rapport à la caisse, lissée (les états
        // arrivent à 10 Hz) ; le canon, son enfant, la suit.
        if let Some(cap_tourelle) = p.tourelle {
            let voulu = ecart_angle(p.cap, cap_tourelle);
            let a = v.tourelles.entry(p.numero).or_insert(voulu);
            *a += ecart_angle(*a, voulu) * (1.0 - (-dt * 8.0).exp());
            for (k, piece) in modele.pieces.iter().enumerate() {
                if piece.role == Role::Tourelle
                    && let Ok(mut tr) = transforms.get_mut(pieces[k].0)
                {
                    *tr = autour(piece.pivot, piece.axe, *a);
                }
            }
        }
        // Rotors : le premier d'axe Z est le principal ; les autres tournent plus vite.
        let (angle, regime) = anim.map_or((0.0, 0.0), |(a, _)| (a.rotor, a.regime));
        for (k, piece) in modele.pieces.iter().enumerate() {
            if piece.role != Role::Rotor {
                continue;
            }
            let a = if regime > 0.0 {
                if piece.axe == 2 { angle } else { angle * VITESSE_QUEUE / VITESSE_ROTOR }
            } else {
                0.3 * k as f32
            };
            if let Ok(mut tr) = transforms.get_mut(pieces[k].0) {
                *tr = autour(piece.pivot, piece.axe, a);
            }
        }
        // Postcombustion : deux flammes qui vacillent, à l'arrière d'un avion qui décolle.
        let allumee = modele.genre == Genre::Avion && anim.is_some_and(|(a, phase)| a.postcombustion(phase));
        match (allumee, v.flammes.get(&p.numero), geo) {
            (true, None, Some(g)) => {
                let racine = *racine;
                let f = commands
                    .spawn((Transform::from_translation(Vec3::from(g.tuyeres)), Visibility::Inherited, ChildOf(racine)))
                    .with_children(|c| {
                        for y in [-g.ecart, g.ecart] {
                            c.spawn((
                                Mesh3d(prets.flamme.0.clone()),
                                MeshMaterial3d(prets.flamme.1.clone()),
                                Transform::from_xyz(0.0, y, 0.0),
                                bevy::light::NotShadowCaster,
                            ));
                        }
                    })
                    .id();
                v.flammes.insert(p.numero, f);
            }
            (true, Some(f), Some(g)) => {
                let vacille = 1.0 + 0.12 * (t * 41.0).sin() + 0.08 * (t * 67.0 + p.numero as f32).sin();
                if let Ok(mut tr) = transforms.get_mut(*f) {
                    *tr = Transform::from_translation(Vec3::from(g.tuyeres)).with_scale(Vec3::new(vacille, 1.0, 1.0));
                }
            }
            (false, Some(_), _) => {
                if let Some(f) = v.flammes.remove(&p.numero) {
                    commands.entity(f).despawn();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn croisiere(vitesse: f32, virage: f32, vz: f32) -> Mouvement {
        Mouvement { vitesse, vz, virage }
    }

    /// Avance l'animation `n` secondes, par pas de 1/60 s.
    fn pendant(a: &mut Anim, genre: Genre, phase: PhaseVol, m: Mouvement, n: f32) {
        for _ in 0..(n * 60.0) as usize {
            a.avancer(genre, phase, m, 1.0 / 60.0);
        }
    }

    #[test]
    fn avion_incline_en_virage_et_cabre_en_montee() {
        let mut a = Anim::default();
        // 250 m/s, 8 °/s à gauche : tan φ = 250 × 0,14 / 9,81 ≈ 74°, borné à 60°.
        pendant(&mut a, Genre::Avion, PhaseVol::Croisiere, croisiere(250.0, 8f32.to_radians(), 0.0), 5.0);
        assert!((a.roulis - ROULIS_AVION).abs() < 1e-2, "{a:?}");
        assert!(a.tangage.abs() < 1e-3);
        // Aile gauche (+Y) vers le bas.
        assert!((a.rotation(0.0) * Vec3::Y).z < -0.5);
        // Montée à 60 m/s pour 250 m/s : nez haut, environ 13,5°.
        pendant(&mut a, Genre::Avion, PhaseVol::Montee, croisiere(250.0, 0.0, 60.0), 5.0);
        assert!((a.tangage - (60f32 / 250.0).atan()).abs() < 1e-2, "{a:?}");
        assert!((a.rotation(0.0) * Vec3::X).z > 0.2);
        // Virage à droite : roulis négatif.
        pendant(&mut a, Genre::Avion, PhaseVol::Croisiere, croisiere(200.0, -0.05, 0.0), 5.0);
        assert!(a.roulis < -0.5, "{a:?}");
    }

    #[test]
    fn helicoptere_pique_en_avancant_et_rotor_en_regime() {
        let mut a = Anim::default();
        pendant(&mut a, Genre::Helicoptere, PhaseVol::Pose, Mouvement::default(), 1.0);
        assert_eq!(a.regime, 0.0);
        // Décollage : plein régime en MISE_EN_REGIME.
        pendant(&mut a, Genre::Helicoptere, PhaseVol::Montee, Mouvement::default(), MISE_EN_REGIME / 2.0);
        assert!((a.regime - 0.5).abs() < 0.02, "{a:?}");
        pendant(&mut a, Genre::Helicoptere, PhaseVol::Croisiere, croisiere(70.0, 0.0, 0.0), 5.0);
        assert_eq!(a.regime, 1.0);
        // Nez bas d'environ 10°.
        assert!((a.tangage + 70.0 * PIQUE_PAR_MS).abs() < 1e-2, "{a:?}");
        assert!((a.rotation(0.0) * Vec3::X).z < -0.1);
        // Posé : à plat, le rotor ralentit en RALENTI.
        pendant(&mut a, Genre::Helicoptere, PhaseVol::Pose, Mouvement::default(), RALENTI / 2.0);
        assert!(a.tangage.abs() < 1e-3 && (a.regime - 0.5).abs() < 0.02, "{a:?}");
    }

    #[test]
    fn postcombustion_au_decollage_seulement() {
        let mut a = Anim::default();
        let m = Mouvement::default();
        pendant(&mut a, Genre::Avion, PhaseVol::Pose, m, 1.0);
        assert!(!a.postcombustion(PhaseVol::Pose));
        pendant(&mut a, Genre::Avion, PhaseVol::Roulage, m, 1.0);
        assert!(a.postcombustion(PhaseVol::Roulage));
        pendant(&mut a, Genre::Avion, PhaseVol::Montee, m, POSTCOMBUSTION - 1.0);
        assert!(a.postcombustion(PhaseVol::Montee));
        pendant(&mut a, Genre::Avion, PhaseVol::Montee, m, 2.0);
        assert!(!a.postcombustion(PhaseVol::Montee));
        // Atterrissage : croisière, descente, roulage, sans flamme.
        pendant(&mut a, Genre::Avion, PhaseVol::Croisiere, m, 1.0);
        pendant(&mut a, Genre::Avion, PhaseVol::Descente, m, 1.0);
        pendant(&mut a, Genre::Avion, PhaseVol::Roulage, m, 1.0);
        assert!(!a.postcombustion(PhaseVol::Roulage));
    }
}
