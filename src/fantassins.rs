//! Fantassins en 3D (E-01) : chaque soldat à pied est le personnage animé (`.vat`,
//! comme les zombies de [`crate::foule`]) que nomme son type au catalogue (champ
//! `modele` de l'affichage, genre unité), à défaut `soldat`. Le personnage n'est
//! téléchargé que s'il est affiché ; tant qu'il n'est pas prêt (ou s'il manque à la
//! publication), le soldat reste un cercle au sol.
//!
//! Animations des personnages humains (beta1-assets, `blender/personnages.py`) :
//! 0 attente, 1 course, 2 tir, 3 mort, 4 marche (absente : la course, ralentie), 5 à 8 à bord d'un véhicule ouvert, une
//! par posture, puis les gestes : 9 à la pelle, 10 à genoux à l'ouvrage, 11 tir un genou à terre, 12 sous voile, 13 blessé
//! étendu, 14 à la lance à incendie, 15 recharger, 16 tir couché, 17 et 18 un corps sur l'épaule (en marche, à l'arrêt),
//! 19 tir à l'épaule, 20 à la masse, 21 passer la bande, 22 observer aux jumelles. Un personnage d'une ancienne
//! publication, sans ces gestes, attend ou tire à la place. Le geste se choisit dans `app::gestes` ; un tireur reste en
//! joue quelques secondes après son dernier coup ([`GARDE`]).
//!
//! Analogie : comme un cache de contenu derrière un proxy, chaque personnage est
//! demandé une fois, à la première unité qui en a besoin, puis servi à toutes.

use std::sync::Mutex;

use bevy::mesh::MeshTag;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;

use beta1_common::asset::{IdAsset, Place};
use beta1_common::geo::cap_radians;

use crate::app::CameraPrincipale;
use crate::donnees::DonneesRes;
use crate::foule::{LOIN, Vat};
use crate::rendu::{MatFoule, mat_foule};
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
    TirAGenou,
    /// À plat ventre, l'arme sur son bipied.
    TirCouche,
    /// À plat ventre, il passe sa bande à la mitrailleuse, dans cette direction (cap, en 1/256 de tour).
    Bande(u8),
    /// À plat ventre à côté d'un tireur, les jumelles aux yeux.
    Jumelles,
    /// Un genou à terre, le lance-roquettes sur l'épaule.
    TirALEpaule,
    /// Au jet de sa lance à incendie.
    Lance,
    /// Un genou à terre, il change de chargeur : où il en est, en 1/256.
    Recharge(u8),
    Pelle,
    /// Il plante un piquet à la masse.
    Masse,
    /// Un genou à terre, les mains à l'ouvrage.
    AGenoux,
    SousVoile,
    /// Blessé grave.
    Etendu,
    /// Un corps sur l'épaule, à l'arrêt.
    Porte,
    /// Un corps sur l'épaule, en route.
    PorteEnMarche,
    /// À bord d'un véhicule ouvert, dans une [posture](beta1_common::affichage::sieges::POSTURES) (son rang).
    ABord(u8),
}

/// Temps qu'un tireur reste en joue après son dernier coup (s) : l'état ne garde un tir qu'un instant.
const GARDE: f32 = 3.0;
/// Le même, à plat ventre (s) : il ne se relève ni entre deux rafales, ni pour recharger.
const GARDE_COUCHE: f32 = 12.0;

/// Rang de l'animation de la première posture à bord.
const A_BORD: usize = 5;

impl Geste {
    /// Il marche ou il court, à `vitesse` (m/s) ; `None` : à l'arrêt.
    pub fn en_route(vitesse: f32) -> Option<Geste> {
        if vitesse > COURSE { Some(Geste::Course) } else { (vitesse > MARCHE).then_some(Geste::Marche) }
    }

    /// L'arme ou la lance en joue, ou à côté de qui l'a.
    fn en_joue(self) -> bool {
        use Geste::*;
        matches!(self, Tir | TirAGenou | TirCouche | TirALEpaule | Lance | Bande(_) | Jumelles)
    }

    /// Temps qu'il reste dans ce geste en joue après son dernier coup (s).
    fn garde(self) -> f32 {
        if self.allonge() { GARDE_COUCHE } else { GARDE }
    }

    /// Hauteur du canon au-dessus du sol (m) s'il tire baissé ; `None` : debout.
    pub fn canon(self) -> Option<f32> {
        match self {
            Geste::TirAGenou => Some(0.95),
            Geste::TirALEpaule => Some(1.15),
            Geste::TirCouche => Some(0.4),
            _ => None,
        }
    }

    /// Ce que le départ d'un coup lui fait : de combien il bascule en arrière (rad) et recule (m), au plus fort.
    pub fn recul(self) -> (f32, f32) {
        match self {
            Geste::Tir => (0.055, 0.03),
            Geste::TirAGenou => (0.045, 0.02),
            Geste::TirALEpaule => (0.10, 0.05),
            Geste::TirCouche => (0.0, 0.03),
            _ => (0.0, 0.0),
        }
    }

    /// Le corps à terre de tout son long : il suit la pente du sol.
    pub fn allonge(self) -> bool {
        matches!(self, Geste::TirCouche | Geste::Bande(_) | Geste::Jumelles | Geste::Etendu)
    }

    /// Vers où il est tourné (rad), si ce n'est pas vers là où va son unité.
    pub fn cap(self) -> Option<f32> {
        match self {
            Geste::Bande(cap) => Some(cap_radians(cap)),
            _ => None,
        }
    }

    /// Rang de l'animation dans un fichier de `n` animations, et vitesse de lecture.
    pub fn rang(self, n: usize) -> (usize, f32) {
        let ou = |rang: usize, sinon: usize| (if rang < n { rang } else { sinon }, 1.0);
        match self {
            Geste::Attente => (0, 1.0),
            Geste::Course => (1, 1.0),
            Geste::Tir => (2, 1.0),
            Geste::Marche if n > 4 => (4, 1.0),
            Geste::Marche => (1, 0.55),
            Geste::ABord(posture) => (A_BORD + usize::from(posture), 1.0),
            Geste::Pelle => ou(9, 0),
            Geste::AGenoux => ou(10, 0),
            Geste::TirAGenou => ou(11, 2),
            Geste::SousVoile => ou(12, 0),
            Geste::Etendu => ou(13, 0),
            Geste::Lance => ou(14, 2),
            Geste::Recharge(_) => ou(15, 0),
            Geste::TirCouche => ou(16, Geste::TirAGenou.rang(n).0),
            Geste::PorteEnMarche if n > 17 => (17, 1.0),
            Geste::PorteEnMarche => Geste::Marche.rang(n),
            Geste::Porte => ou(18, 0),
            Geste::TirALEpaule => ou(19, Geste::TirAGenou.rang(n).0),
            Geste::Masse => ou(20, Geste::Pelle.rang(n).0),
            Geste::Bande(_) => ou(21, Geste::TirCouche.rang(n).0),
            Geste::Jumelles => ou(22, Geste::TirCouche.rang(n).0),
        }
    }
}

/// Geste montré à l'instant `t` (s) à la place de `geste`, et s'il est tenu sans bouger ; `coup` : le dernier geste en joue
/// et son instant. Un tireur qui attend reste en joue [un moment](Geste::garde).
fn montrer(geste: Geste, coup: Option<&(Geste, f32)>, t: f32) -> (Geste, bool) {
    match coup {
        Some(&(joue, depuis)) if geste == Geste::Attente && t - depuis < joue.garde() => (joue, true),
        _ => (geste, false),
    }
}

/// De combien se tourne (rad) le tireur `numero`, resté en joue depuis `depuis` s : il cherche devant lui, chacun à son
/// rythme ; pas à plat ventre.
fn balayage(geste: Geste, numero: u32, depuis: f32) -> f32 {
    if geste.allonge() {
        return 0.0;
    }
    let phase = (numero % 97) as f32;
    let cherche = 0.10 * (0.45 * depuis + phase).sin() + 0.04 * (1.3 * depuis + 2.0 * phase).sin();
    cherche * (depuis / 0.6).clamp(0.0, 1.0)
}

/// Tourné vers `cap` (rad), penché en arrière de `pente` (rad) : +X devant, +Z au-dessus.
fn orientation(cap: f32, pente: f32) -> Quat {
    Quat::from_rotation_z(cap) * Quat::from_rotation_y(-pente)
}

/// Un soldat à poser à cette image (rempli par `app::unites`, et `app::occupants` à bord).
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
    /// Pente sous lui, dans le sens de son cap (rad, positive s'il monte) : celle que suit un corps à terre.
    pub pente: f32,
    /// Inclinaison de ce qui le porte (véhicule sur une pente, canot sur la houle), dans le repère du rendu.
    pub penche: Quat,
    pub geste: Geste,
}

#[derive(Resource, Default)]
pub(crate) struct PosesFantassins(pub Vec<PoseFantassin>);

/// Côté (m) des cubes où se confondent les sommets d'un personnage vu de loin : quelques centaines de triangles au lieu de
/// milliers, pour une silhouette haute de quelques pixels.
const CUBE: f32 = 0.09;

/// Un personnage prêt : maillage, matériau, animation.
struct Pret {
    mesh: Handle<Mesh>,
    /// Le même, vu de loin ([`LOIN`]).
    loin: Handle<Mesh>,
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
    /// Dernier geste en joue de chacun, et son instant (s).
    coups: HashMap<(u32, u8), (Geste, f32)>,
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
            if let Some(id) = IdAsset::lire(&nom) {
                requetes.get_en_file(ReqFantassin(f.noms.len()), &p.url_assets(&id.chemin(Place::Personnage)));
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
                let mat = mats.add(mat_foule(texture));
                info!("personnage « {nom} » : {} animations", vat.animations.len());
                let [mesh, loin] = [vat.maillage(), vat.maillage_reduit(CUBE)].map(|m| meshes.add(m));
                Some(Pret { mesh, loin, mat, vat })
            }
            Err(e) => {
                warn!("personnage « {nom} » absent ou illisible ({e}) : en cercle");
                None
            }
        };
        f.prets.insert(nom, pret);
    }
}

/// Image du fichier `vat` que montre à l'instant `t` (s) le soldat `numero` qui fait `geste` ; `tenu` : il en garde la
/// première.
fn image(vat: &Vat, geste: Geste, tenu: bool, numero: u32, t: f32) -> u32 {
    let (rang, rythme) = geste.rang(vat.animations.len());
    // Phase propre au soldat : un groupe ne marche pas au pas.
    let phase = (numero % 97) as f32 * 0.137;
    match geste {
        Geste::Recharge(part) => vat.image_part(rang, part),
        _ if tenu => vat.image_rang(rang, 0.0, false),
        _ => vat.image_rang(rang, t * rythme + phase, false),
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
    cameras: Query<&Transform, (With<CameraPrincipale>, Without<Fantassin3d>)>,
    mut q: Query<
        (&mut Transform, &mut Visibility, &mut MeshTag, &mut Mesh3d, &mut MeshMaterial3d<MatFoule>),
        (With<Fantassin3d>, Without<CameraPrincipale>),
    >,
) {
    let FantassinsRes { prets, vus, libres, coups, .. } = &mut *f;
    let t = temps.elapsed_secs();
    let oeil = cameras.single().ok().map(|c| c.translation);
    let loin = LOIN * crate::options::part_des_modeles();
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
    coups.retain(|n, (joue, depuis)| presents.contains(n) && t - *depuis < joue.garde());
    for p in &poses.0 {
        let Some(Some(pret)) = prets.get(&p.modele) else { continue };
        let cle = (p.numero, p.place);
        if p.geste.en_joue() {
            coups.insert(cle, (p.geste, t));
        }
        let (geste, tenu) = montrer(p.geste, coups.get(&cle), t);
        // Pas de teinte (bit 24 nul) : la tenue est celle du personnage.
        let tag = image(&pret.vat, geste, tenu, p.numero, t) & 0xffff;
        let depuis = coups.get(&cle).map_or(0.0, |(_, quand)| t - quand);
        let cherche = if tenu { balayage(geste, p.numero, depuis) } else { 0.0 };
        let cap = geste.cap().unwrap_or(p.cap) + cherche;
        let transform = Transform::from_translation(p.pieds).with_rotation(p.penche * orientation(cap, p.pente));
        let mesh = if oeil.is_some_and(|o| o.distance(p.pieds) > loin) { &pret.loin } else { &pret.mesh };
        let e = *vus.entry(cle).or_insert_with(|| match libres.pop() {
            Some(e) => e,
            None => commands
                .spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(pret.mat.clone()),
                    MeshTag::new(tag),
                    transform,
                    Visibility::Inherited,
                    Fantassin3d,
                ))
                .id(),
        });
        let Ok((mut tr, mut vis, mut mt, mut m3, mut mm)) = q.get_mut(e) else { continue };
        tr.set_if_neq(transform);
        mt.set_if_neq(MeshTag::new(tag));
        vis.set_if_neq(Visibility::Inherited);
        if m3.0 != *mesh {
            m3.0 = mesh.clone();
            mm.0 = pret.mat.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geste_selon_la_vitesse() {
        assert_eq!(Geste::en_route(0.0), None);
        assert_eq!(Geste::en_route(1.4), Some(Geste::Marche));
        assert_eq!(Geste::en_route(3.5), Some(Geste::Course));
    }

    #[test]
    fn un_tireur_reste_en_joue_un_moment() {
        let coup = (Geste::TirAGenou, 10.0);
        assert_eq!(montrer(Geste::Attente, Some(&coup), 11.0), (Geste::TirAGenou, true));
        assert_eq!(montrer(Geste::Attente, Some(&coup), 10.0 + GARDE), (Geste::Attente, false));
        assert_eq!(montrer(Geste::Attente, None, 11.0), (Geste::Attente, false));
        // Il part, ou il tire encore : rien ne le retient.
        assert_eq!(montrer(Geste::Marche, Some(&coup), 11.0), (Geste::Marche, false));
        assert_eq!(montrer(Geste::TirAGenou, Some(&coup), 11.0), (Geste::TirAGenou, false));
        // À plat ventre, il ne se relève pas pour recharger ; un genou à terre, il recharge aussitôt.
        let couche = (Geste::TirCouche, 10.0);
        assert_eq!(montrer(Geste::Attente, Some(&couche), 18.0), (Geste::TirCouche, true));
        assert_eq!(montrer(Geste::Recharge(8), Some(&coup), 10.5), (Geste::Recharge(8), false));
        // Son second non plus, tourné comme il l'était.
        let bande = (Geste::Bande(64), 10.0);
        let (geste, tenu) = montrer(Geste::Attente, Some(&bande), 18.0);
        assert!(tenu && geste.cap().is_some_and(|c| (c - std::f32::consts::FRAC_PI_2).abs() < 1e-3), "{geste:?}");
        assert_eq!(Geste::TirCouche.cap(), None);
    }

    #[test]
    fn en_joue_il_cherche_devant_lui() {
        let a = |g, n: u32, t| balayage(g, n, t);
        assert_eq!([a(Geste::Tir, 3, 0.0), a(Geste::TirCouche, 3, 2.0)], [0.0; 2], "il part de là où il visait");
        let vus: Vec<f32> = (0..300).map(|k| a(Geste::Tir, 3, k as f32 * 0.01)).collect();
        assert!(vus.iter().all(|x| x.abs() < 0.141) && vus.windows(2).all(|w| (w[1] - w[0]).abs() < 0.01));
        assert_ne!(a(Geste::Tir, 3, 2.0), a(Geste::Tir, 4, 2.0), "chacun à son rythme");
    }

    #[test]
    fn un_corps_a_terre_suit_la_pente() {
        let devant = orientation(std::f32::consts::FRAC_PI_2, 0.2) * Vec3::X;
        assert!(devant.x.abs() < 1e-6 && devant.y > 0.9 && (devant.z - 0.2f32.sin()).abs() < 1e-6, "{devant}");
        assert!(Geste::TirCouche.allonge() && Geste::Etendu.allonge() && !Geste::TirAGenou.allonge());
    }

    #[test]
    fn sans_gestes_dans_le_fichier_il_attend_ou_il_tire() {
        let gestes = [Geste::Pelle, Geste::AGenoux, Geste::TirAGenou, Geste::SousVoile, Geste::Etendu, Geste::Lance];
        assert_eq!(gestes.map(|g| g.rang(15).0), [9, 10, 11, 12, 13, 14]);
        let suite = [Geste::Recharge(0), Geste::TirCouche];
        assert_eq!([17, 15, 9].map(|n| suite.map(|g| g.rang(n).0)), [[15, 16], [0, 11], [0, 2]]);
        assert_eq!(gestes.map(|g| g.rang(9).0), [0, 0, 2, 0, 0, 2]);
        let derniers = [Geste::TirALEpaule, Geste::Masse, Geste::Bande(0), Geste::Jumelles];
        assert_eq!(
            [23, 20, 9].map(|n| derniers.map(|g| g.rang(n).0)),
            [[19, 20, 21, 22], [19, 9, 16, 16], [2, 0, 2, 2]]
        );
    }

    #[test]
    fn marche_ou_course_ralentie() {
        assert_eq!(Geste::Marche.rang(9), (4, 1.0));
        assert_eq!(Geste::Marche.rang(4), (1, 0.55));
        assert_eq!(Geste::Tir.rang(4), (2, 1.0));
        assert_eq!(Geste::ABord(2).rang(9), (7, 1.0));
    }
}
