//! Fantassins en 3D (E-01) : chaque soldat à pied est le personnage animé (`.vat`,
//! comme les zombies de [`crate::foule`]) que nomme son type au catalogue (champ
//! `modele` de l'affichage, genre unité), à défaut `soldat`. Le personnage n'est
//! téléchargé que s'il est affiché ; tant qu'il n'est pas prêt (ou s'il manque à la
//! publication), le soldat reste un cercle au sol.
//!
//! Animations des personnages humains (beta1-assets, `blender/personnages.py`) :
//! 0 attente, 1 course, 2 tir, 3 mort, 4 marche (absente de `soldat.vat` : la course,
//! ralentie) ; à bord d'un véhicule ouvert, une par posture. Le soldat tire quand un tir part d'où il est ; il marche ou court selon
//! sa vitesse.
//!
//! Analogie : comme un cache de contenu derrière un proxy, chaque personnage est
//! demandé une fois, à la première unité qui en a besoin, puis servi à toutes.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use bevy::mesh::MeshTag;
use bevy::prelude::*;

use crate::app::{CameraPrincipale, DonneesRes};
use crate::foule::Vat;
use crate::rendu::{FouleExt, MatFoule};
use crate::reseau::Requetes;

/// Personnage d'un soldat dont le type n'en nomme pas.
pub const DEFAUT: &str = "soldat";
/// Vitesses (m/s) au-delà desquelles un soldat marche, puis court.
const MARCHE: f32 = 0.3;
const COURSE: f32 = 2.2;

/// Ce que fait un soldat, d'où son animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Geste {
    Attente,
    Marche,
    Course,
    Tir,
    /// À bord d'un véhicule ouvert, dans une [posture](beta1_common::affichage::sieges::POSTURES) (son rang).
    ABord(u8),
}

/// Rang de l'animation de la première posture à bord.
const A_BORD: usize = 5;

impl Geste {
    /// Geste d'après la vitesse (m/s) et un tir récent.
    pub fn de(vitesse: f32, tire: bool) -> Geste {
        if vitesse > COURSE {
            Geste::Course
        } else if vitesse > MARCHE {
            Geste::Marche
        } else if tire {
            Geste::Tir
        } else {
            Geste::Attente
        }
    }

    /// Rang de l'animation dans un fichier de `n` animations, et vitesse de lecture.
    pub fn rang(self, n: usize) -> (usize, f32) {
        match self {
            Geste::Attente => (0, 1.0),
            Geste::Course => (1, 1.0),
            Geste::Tir => (2, 1.0),
            Geste::Marche if n > 4 => (4, 1.0),
            Geste::Marche => (1, 0.55),
            Geste::ABord(posture) => (A_BORD + usize::from(posture), 1.0),
        }
    }
}

/// Un soldat à poser à cette image (rempli par `app::dessiner_unites`, et `app::occupants` à bord).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PoseFantassin {
    /// Numéro de l'unité, ou du véhicule où il est.
    pub numero: u32,
    /// Sa place à bord, de 1 ; 0 : à pied.
    pub place: u8,
    pub modele: String,
    /// Ses pieds, ou l'assise de son siège.
    pub pieds: Vec3,
    pub cap: f32,
    pub geste: Geste,
}

#[derive(Resource, Default)]
pub(crate) struct PosesFantassins(pub Vec<PoseFantassin>);

/// Un personnage prêt : maillage, matériau, animation.
struct Pret {
    mesh: Handle<Mesh>,
    mat: Handle<MatFoule>,
    vat: Vat,
}

#[derive(Resource, Default)]
pub(crate) struct FantassinsRes {
    /// Personnages : prêts, ou absents (`None`) ; demandés ; à demander (rempli au dessin).
    prets: HashMap<String, Option<Pret>>,
    demandes: HashSet<String>,
    noms: Vec<String>,
    manquants: Mutex<HashSet<String>>,
    /// Entités posées, par numéro et place à bord ; entités cachées, prêtes à resservir.
    vus: HashMap<(u32, u8), Entity>,
    libres: Vec<Entity>,
}

impl FantassinsRes {
    /// Le personnage `nom` est-il prêt ? S'il ne l'est pas, il est demandé (une fois).
    pub fn a_modele(&self, nom: &str) -> bool {
        match self.prets.get(nom) {
            Some(p) => p.is_some(),
            None => {
                if !self.demandes.contains(nom)
                    && let Ok(mut m) = self.manquants.lock()
                {
                    m.insert(nom.to_owned());
                }
                false
            }
        }
    }

    /// Le personnage `nom` est-il prêt, avec ses postures à bord ? Demandé comme par [`FantassinsRes::a_modele`].
    pub fn monte(&self, nom: &str) -> bool {
        let postures = beta1_common::affichage::sieges::POSTURES.len();
        let animations = |p: &Pret| p.vat.animations.len() >= A_BORD + postures;
        self.a_modele(nom) && self.prets.get(nom).and_then(Option::as_ref).is_some_and(animations)
    }

    /// Modèles à demander au prochain passage de [`charger`].
    #[cfg(test)]
    pub(crate) fn a_demander(&self) -> Vec<String> {
        self.manquants.lock().map(|m| m.iter().cloned().collect()).unwrap_or_default()
    }

    /// Le personnage `nom`, s'il est prêt : maillage, matériau, et ses sommets à sa première image.
    #[allow(clippy::type_complexity)]
    pub fn au_repos(&self, nom: &str) -> Option<(Handle<Mesh>, Handle<MatFoule>, &[[f32; 3]])> {
        let p = self.prets.get(nom)?.as_ref()?;
        Some((p.mesh.clone(), p.mat.clone(), &p.vat.positions))
    }

    /// Étiquette (`MeshTag`) du personnage `nom` qui attend, à l'instant `t` (s).
    pub fn attente(&self, nom: &str, t: f32) -> u32 {
        let vat = self.prets.get(nom).and_then(Option::as_ref).map(|p| &p.vat);
        vat.map_or(0, |v| v.image_rang(Geste::Attente.rang(v.animations.len()).0, t, false)) & 0xffff
    }
}

#[derive(Clone, Copy)]
struct ReqFantassin(usize);

/// Marque des entités des fantassins.
#[derive(Component)]
pub(crate) struct Fantassin3d;

pub struct FantassinsPlugin;

impl Plugin for FantassinsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FantassinsRes>()
            .init_resource::<PosesFantassins>()
            .insert_non_send(Requetes::<ReqFantassin>::new())
            .add_systems(Update, charger);
    }
}

/// Nom de personnage sûr dans une URL : `[a-z0-9_-]`.
fn nom_sur(nom: &str) -> bool {
    !nom.is_empty()
        && nom.len() <= 64
        && nom.bytes().all(|o| o.is_ascii_lowercase() || o.is_ascii_digit() || o == b'-' || o == b'_')
}

fn charger(
    donnees: Res<DonneesRes>,
    requetes: NonSend<Requetes<ReqFantassin>>,
    mut f: ResMut<FantassinsRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatFoule>>,
) {
    let f = &mut *f;
    if let Some(p) = &donnees.0.publications {
        let manquants = f.manquants.get_mut().map(std::mem::take).unwrap_or_default();
        for nom in manquants {
            if !f.demandes.insert(nom.clone()) {
                continue;
            }
            if nom_sur(&nom) {
                requetes.get_essentiel(ReqFantassin(f.noms.len()), &p.url_assets(&format!("modeles/{nom}.vat")));
                f.noms.push(nom);
            } else {
                warn!("personnage « {nom} » : nom refusé, en cercle");
                f.prets.insert(nom, None);
            }
        }
    }
    for (ReqFantassin(k), r) in requetes.drain() {
        let Some(nom) = f.noms.get(k).cloned() else { continue };
        let pret = match r.map_err(|e| format!("{e:?}")).and_then(|rep| Vat::lire(&rep.octets)) {
            Ok(vat) => {
                let texture = images.add(vat.texture());
                let mat = mats.add(MatFoule {
                    base: StandardMaterial {
                        perceptual_roughness: 0.95,
                        reflectance: 0.15,
                        cull_mode: None,
                        ..default()
                    },
                    extension: FouleExt { vat: texture },
                });
                info!("personnage « {nom} » : {} animations", vat.animations.len());
                Some(Pret { mesh: meshes.add(vat.maillage()), mat, vat })
            }
            Err(e) => {
                warn!("modeles/{nom}.vat absent ou illisible ({e}) : en cercle");
                None
            }
        };
        f.prets.insert(nom, pret);
    }
}

/// Pose les fantassins de [`PosesFantassins`] (après `dessiner`) : un pool d'entités,
/// cachées quand leur soldat n'est plus à poser.
#[allow(clippy::type_complexity)]
pub(crate) fn poser(
    mut commands: Commands,
    poses: Res<PosesFantassins>,
    temps: Res<Time>,
    mut f: ResMut<FantassinsRes>,
    mut q: Query<
        (&mut Transform, &mut Visibility, &mut MeshTag, &mut Mesh3d, &mut MeshMaterial3d<MatFoule>),
        (With<Fantassin3d>, Without<CameraPrincipale>),
    >,
) {
    let FantassinsRes { prets, vus, libres, .. } = &mut *f;
    let t = temps.elapsed_secs();
    let presents: HashSet<(u32, u8)> = poses.0.iter().map(|p| (p.numero, p.place)).collect();
    vus.retain(|n, e| {
        let garde = presents.contains(n);
        if !garde {
            if let Ok((_, mut vis, ..)) = q.get_mut(*e) {
                *vis = Visibility::Hidden;
            }
            libres.push(*e);
        }
        garde
    });
    for p in &poses.0 {
        let Some(Some(pret)) = prets.get(&p.modele) else { continue };
        let (rang, rythme) = p.geste.rang(pret.vat.animations.len());
        // Phase propre au soldat : un groupe ne marche pas au pas.
        let phase = (p.numero % 97) as f32 * 0.137;
        let image = pret.vat.image_rang(rang, t * rythme + phase, false);
        // Pas de teinte (bit 24 nul) : la tenue est celle du personnage.
        let tag = image & 0xffff;
        let transform = Transform::from_translation(p.pieds).with_rotation(Quat::from_rotation_z(p.cap));
        let e = *vus.entry((p.numero, p.place)).or_insert_with(|| match libres.pop() {
            Some(e) => e,
            None => commands
                .spawn((
                    Mesh3d(pret.mesh.clone()),
                    MeshMaterial3d(pret.mat.clone()),
                    MeshTag::new(tag),
                    transform,
                    Visibility::Inherited,
                    Fantassin3d,
                ))
                .id(),
        });
        let Ok((mut tr, mut vis, mut mt, mut m3, mut mm)) = q.get_mut(e) else { continue };
        *tr = transform;
        mt.value = tag;
        if *vis != Visibility::Inherited {
            *vis = Visibility::Inherited;
        }
        if m3.0 != pret.mesh {
            m3.0 = pret.mesh.clone();
            mm.0 = pret.mat.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geste_selon_la_vitesse_et_le_tir() {
        assert_eq!(Geste::de(0.0, false), Geste::Attente);
        assert_eq!(Geste::de(0.0, true), Geste::Tir);
        assert_eq!(Geste::de(1.4, true), Geste::Marche);
        assert_eq!(Geste::de(3.5, false), Geste::Course);
    }

    #[test]
    fn marche_ou_course_ralentie() {
        assert_eq!(Geste::Marche.rang(9), (4, 1.0));
        assert_eq!(Geste::Marche.rang(4), (1, 0.55));
        assert_eq!(Geste::Tir.rang(4), (2, 1.0));
        assert_eq!(Geste::ABord(2).rang(9), (7, 1.0));
    }

    #[test]
    fn noms_surs() {
        assert!(nom_sur("soldat-radio") && nom_sur("zombie_en_feu"));
        assert!(!nom_sur("../soldat") && !nom_sur("Soldat"));
    }
}
