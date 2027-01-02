//! Véhicules terrestres et aéronefs affichés avec leurs modèles
//! (`modeles/vehicules/<nom>.p24v`, [`crate::modeles_vehicules`], téléchargé à
//! la première apparition du modèle et lu en tâche de fond) : sur le relief,
//! chacun est un petit arbre d'entités, une par pièce (caisse, tourelle,
//! rotors…), posé là où `dessiner` l'a placé ; les rotors tournent en vol. Le
//! modèle d'un type vient de l'affichage envoyé par le serveur
//! (`Affichage::modele`). Sans modèle (fichier absent, type sans modèle) ou
//! sur la carte, les traits de `dessiner` restent.
//!
//! Un véhicule épouse le sol, et ses roues et ses chenilles tournent de ce qu'il avance ([`crate::roulage`],
//! [`crate::roues`]).
//!
//! Aéronefs animés d'après leur mouvement récent ([`Mouvement`]) : roulis en
//! virage (inclinaison d'un virage coordonné, tan φ = v ω / g), tangage (piqué
//! d'un hélicoptère qui avance, assiette d'un avion qui monte ou descend),
//! lissés comme un filtre passe-bas ; rotors qui accélèrent au décollage et
//! ralentissent posés ; postcombustion d'un avion au décollage ; train sorti au
//! sol et près du sol, replié ailleurs. Un avion a son origine au centre du
//! modèle : il est relevé sur ses roues.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};

use beta1_common::protocol::PhaseVol;

use crate::app::CameraPrincipale;
use crate::donnees::DonneesRes;
use crate::extrapolation::{Mouvement, PESANTEUR};
use crate::modeles_vehicules::{self, Genre, Modele, Modeles, Piece, Role, SousMaillage, Texture};
use crate::rendu::{MATIERE_PEINTE, MatModele, mat_modele};
use crate::reseau::Requetes;
use crate::roues::{Essieux, derouler, forme, phase};
use crate::roulage::Roulage;

/// Niveau lointain au-delà de cette distance de la caméra (m, à l'échelle du modèle)…
pub(crate) const LOIN: f32 = 350.0;
/// … ou de ce nombre de fois sa longueur : à 350 m, un porte-avions remplit encore l'écran.
const LONGUEURS: f32 = 8.0;
/// Vitesse du rotor principal (rad/s), assez lente pour se voir ; rotor de queue et hélices, plus vite.
pub(crate) const VITESSE_ROTOR: f32 = 9.0;
const VITESSE_QUEUE: f32 = 27.0;
/// Montée en régime des rotors (s, de l'arrêt au plein régime) et ralenti (s).
const MISE_EN_REGIME: f32 = 4.0;
const RALENTI: f32 = 12.0;
/// Constante de temps du lissage du roulis et du tangage (s).
const LISSAGE: f32 = 0.35;
/// Roulis au plus (rad) : avion, hélicoptère.
const ROULIS_AVION: f32 = 1.05;
const ROULIS_HELICO: f32 = 0.45;
/// Piqué d'un hélicoptère par m/s de vitesse (rad), et au plus.
const PIQUE_PAR_MS: f32 = 0.0025;
const PIQUE_MAX: f32 = 0.2;
/// Assiette d'un avion au plus (rad).
const ASSIETTE_MAX: f32 = 0.45;
/// Un hélicoptère pique du nez pour prendre de la vitesse, et se cabre pour freiner, au plus (rad).
const CABRE_MAX: f32 = 0.3;
/// Postcombustion : pendant le roulage au décollage et le début de la montée (s).
const POSTCOMBUSTION: f32 = 20.0;
/// Train : sorti sous cette hauteur au-dessus du sol ou de la mer (m), et durée de la manœuvre (s).
const HAUTEUR_TRAIN: f32 = 250.0;
const MANOEUVRE_TRAIN: f32 = 3.0;

pub struct VehiculesPlugin;

impl Plugin for VehiculesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VehiculesRes>()
            .init_resource::<PosesVehicules>()
            .insert_non_send(Requetes::<ReqVehicules>::new())
            .add_systems(Update, charger);
    }
}

/// Requête d'un fichier de modèle : indice de son nom dans `VehiculesRes::noms`.
#[derive(Clone, Copy)]
struct ReqVehicules(u16);

/// Vol d'un aéronef : sa phase, son mouvement récent, sa hauteur au-dessus du relief (m).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vol {
    pub phase: PhaseVol,
    pub mouvement: Mouvement,
    pub hauteur: f32,
}

impl Vol {
    /// Un aéronef posé, immobile.
    pub const POSE: Vol = Vol {
        phase: PhaseVol::Pose,
        mouvement: Mouvement { vitesse: 0.0, vz: 0.0, virage: 0.0, pousse: 0.0 },
        hauteur: 0.0,
    };

    /// Posé, ou sur la piste.
    fn au_sol(&self) -> bool {
        matches!(self.phase, PhaseVol::Pose | PhaseVol::Roulage | PhaseVol::Taxi)
    }

    /// Repli voulu du train : 0 sorti, 1 rentré.
    fn repli(&self) -> f32 {
        if self.au_sol() || self.hauteur < HAUTEUR_TRAIN { 0.0 } else { 1.0 }
    }
}

/// Un véhicule ou un aéronef à poser, d'après `dessiner` : centre du rendu
/// (au sol pour un véhicule), cap (rad), échelle (taille minimale à l'écran) ;
/// pour un aéronef, son vol.
#[derive(Debug, Clone)]
pub struct PoseVehicule {
    pub numero: u32,
    /// Rang de la voiture dans un train ; 0 pour ce qui est d'un seul tenant ; [`EPAVE`] : ce qui en reste.
    pub voiture: u8,
    pub modele: String,
    pub centre: Vec3,
    pub cap: f32,
    pub echelle: f32,
    pub vol: Option<Vol>,
    /// Cap de la tourelle (rad, repère de la carte), si le véhicule en a une.
    pub tourelle: Option<f32>,
    /// Site du canon (rad, au-dessus de l'horizontale de la caisse) : [`SITE_TIR`] pour une pièce d'artillerie qui tire ;
    /// `None` : la pose du modèle.
    pub site: Option<f32>,
    /// Orientation imposée (munition en vol, sur sa trajectoire), au lieu du cap ; le modèle est alors posé par son centre,
    /// sans être relevé sur des roues.
    pub orientation: Option<Quat>,
    /// Inclinaison de ce qui le porte, dans le repère du rendu : la pente du sol, le pont d'un navire, la houle.
    pub penche: Quat,
    /// Véhicule qui roule : ce qu'ont fait ses roues et ses chenilles.
    pub roulage: Option<Roulage>,
}

impl PoseVehicule {
    /// D'un seul tenant, au repos, à sa taille et à plat.
    pub fn new(numero: u32, modele: String, centre: Vec3, cap: f32) -> PoseVehicule {
        PoseVehicule {
            numero,
            voiture: 0,
            modele,
            centre,
            cap,
            echelle: 1.0,
            vol: None,
            tourelle: None,
            site: None,
            orientation: None,
            penche: Quat::IDENTITY,
            roulage: None,
        }
    }

    /// Orientation de sa caisse (+X avant, +Y gauche).
    pub(crate) fn rotation(&self) -> Quat {
        self.orientation.unwrap_or_else(|| self.penche * Quat::from_rotation_z(self.cap))
    }
}

/// Rang de l'épave d'un aéronef : noircie, affaissée sur le flanc (G-05).
pub const EPAVE: u8 = u8::MAX;
/// Gîte et piqué (rad) d'une épave.
const COUCHEE: [f32; 2] = [0.2, 0.06];
/// Part de la hauteur de ses roues qu'elle garde sous elle.
const AFFAISSEE: f32 = 0.7;
/// Couleur de la suie, sur les matériaux d'une épave.
const SUIE: [f32; 3] = [0.13, 0.12, 0.11];

/// Site du canon d'une pièce d'artillerie qui tire.
pub const SITE_TIR: f32 = 45.0 * std::f32::consts::PI / 180.0;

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
    /// Repli du train : 0 sorti, 1 rentré.
    pub repli: f32,
}

impl Anim {
    /// Avance l'animation de `dt` s pour un aéronef de genre `genre`.
    pub fn avancer(&mut self, genre: Genre, vol: Vol, dt: f32) {
        let Vol { phase, mouvement: m, .. } = vol;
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
            PhaseVol::Croisiere | PhaseVol::Descente | PhaseVol::Treuil | PhaseVol::Panne => self.decollage = false,
            // Au sol, il garde ce qu'il était : décollage depuis l'emplacement, ou atterrissage.
            PhaseVol::Roulage | PhaseVol::Taxi => {}
        }
        let pas = dt / MANOEUVRE_TRAIN;
        self.repli += (vol.repli() - self.repli).clamp(-pas, pas);
        let (roulis, tangage) = if vol.au_sol() {
            (0.0, 0.0)
        } else {
            // Virage coordonné : tan φ = v ω / g.
            let incline = (m.vitesse * m.virage / PESANTEUR).atan();
            match genre {
                Genre::Avion => (
                    incline.clamp(-ROULIS_AVION, ROULIS_AVION),
                    m.vz.atan2(m.vitesse.max(1.0)).clamp(-ASSIETTE_MAX, ASSIETTE_MAX),
                ),
                _ => {
                    // En palier, le rotor pousse de g : l'accélération est la pente de son disque.
                    let elan = (m.pousse / PESANTEUR).atan().clamp(-CABRE_MAX, CABRE_MAX);
                    let pique = (m.vitesse * PIQUE_PAR_MS).min(PIQUE_MAX) + elan;
                    (incline.clamp(-ROULIS_HELICO, ROULIS_HELICO), -pique)
                }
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

/// Un modèle prêt à poser : pièces (rôles, pivots), et pour chaque pièce et
/// chaque niveau, ses maillages et l'indice de leur matériau (aucun pour une
/// pièce vide, qui ne sert que de pivot à ses enfants).
pub(crate) struct ModelePret {
    pub modele: Modele,
    pub meshes: Vec<[Vec<MaillagePret>; 2]>,
    pub materiaux: Vec<Handle<MatModele>>,
    /// Les mêmes, couverts de suie, pour l'épave d'un aéronef ; vide : il n'en laisse pas.
    noircis: Vec<Handle<MatModele>>,
    /// Pour chaque chenille, son rang parmi les pièces, et ses maillages de près à chaque phase.
    chenilles: Vec<(usize, Vec<Vec<MaillagePret>>)>,
}

impl ModelePret {
    /// Matériau `k` de la voiture `voiture`.
    fn materiau(&self, voiture: u8, k: usize) -> Handle<MatModele> {
        let noirci = self.noircis.get(k).filter(|_| voiture == EPAVE);
        noirci.or_else(|| self.materiaux.get(k)).cloned().unwrap_or_default()
    }
}

/// Un sous-maillage envoyé au GPU et l'indice de son matériau.
pub(crate) type MaillagePret = (Handle<Mesh>, usize);

/// Un modèle au repos, pour l'aperçu de l'interface ou un monument : maillages, matériaux et places, et les coins de sa
/// boîte (m, repère du modèle).
pub(crate) type AuRepos = (Vec<(Handle<Mesh>, Handle<MatModele>, Transform)>, [Vec3; 2]);

/// Chenilles d'un modèle : rang parmi ses pièces, et maillages de près à chaque phase ([`derouler`]).
type Deroulees = Vec<(usize, Vec<Vec<SousMaillage>>)>;

fn deroulees(m: &Modele) -> Deroulees {
    let chenilles = m.pieces.iter().enumerate().filter_map(|(k, p)| Some((k, p, p.courroie.as_ref()?)));
    chenilles.map(|(k, p, c)| (k, derouler(c, &p.niveaux[0]))).collect()
}

/// Envoie au GPU les maillages d'un niveau.
fn envoyer(niveau: &[SousMaillage], meshes: &mut Assets<Mesh>) -> Vec<MaillagePret> {
    niveau.iter().map(|s| (meshes.add(maillage(s)), s.materiau)).collect()
}

/// Envoie au GPU les maillages et les textures d'un modèle lu, sans le défilement de ses chenilles.
pub(crate) fn preparer(
    mut modele: Modele,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
    mats: &mut Assets<MatModele>,
) -> ModelePret {
    let vole = matches!(modele.genre, Genre::Avion | Genre::Helicoptere);
    let mut noircis = Vec::new();
    let materiaux = modele
        .materiaux
        .iter_mut()
        .map(|m| {
            let [r, g, b, a] = m.couleur;
            let materiau = StandardMaterial {
                base_color: Color::linear_rgba(r, g, b, a),
                base_color_texture: m.texture.take().map(|t| images.add(image(t))),
                perceptual_roughness: 0.85,
                reflectance: 0.2,
                // Quelques faces des modèles d'origine sont à l'envers.
                double_sided: true,
                cull_mode: None,
                ..default()
            };
            if vole {
                let [sr, sg, sb] = SUIE;
                let base_color = Color::linear_rgba(r * sr, g * sg, b * sb, a);
                let suie = StandardMaterial { base_color, reflectance: 0.05, ..materiau.clone() };
                noircis.push(mats.add(mat_modele(suie, Vec4::ZERO)));
            }
            mats.add(mat_modele(materiau, MATIERE_PEINTE))
        })
        .collect();
    let mut maillages: Vec<[Vec<MaillagePret>; 2]> = Vec::with_capacity(modele.pieces.len());
    for (k, p) in modele.pieces.iter().enumerate() {
        // Des roues d'une même forme se partagent un maillage : elles se dessinent ensemble.
        let deja = maillages.get(forme(p, k)).cloned();
        maillages.push(deja.unwrap_or_else(|| [0, 1].map(|n| envoyer(&p.niveaux[n], meshes))));
    }
    ModelePret { modele, meshes: maillages, materiaux, noircis, chenilles: Vec::new() }
}

/// Texture d'un modèle : répétée (chenilles, grilles), mipmaps et filtrage anisotrope.
fn image(t: Texture) -> Image {
    use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let mut image = Image::new_uninit(
        Extent3d { width: t.largeur, height: t.hauteur, depth_or_array_layers: 1 },
        TextureDimension::D2,
        if t.bc1 { TextureFormat::Bc1RgbaUnormSrgb } else { TextureFormat::Rgba8UnormSrgb },
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(t.octets);
    image.texture_descriptor.mip_level_count = t.niveaux;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..Default::default()
    });
    image
}

/// Maillage indexé d'un sous-maillage : normales lissées, coordonnées de texture.
fn maillage(s: &SousMaillage) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, s.positions.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, s.normales.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, s.uv.clone())
        .with_inserted_indices(Indices::U16(s.indices.clone()))
}

/// Ce qui sert à tous les modèles : flamme de postcombustion.
struct Communs {
    flamme: (Handle<Mesh>, Handle<StandardMaterial>),
}

/// Ce que l'animation tire de la forme d'un modèle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Geometrie {
    /// Point le plus bas (m, repère du modèle).
    bas: f32,
    /// Coins de sa boîte (m).
    boite: [Vec3; 2],
    /// Moitié de sa longueur (m).
    demi: f32,
    /// Tuyères : centre de l'arrière du modèle (m), et de combien chacune s'en écarte (m) ; 0 : une seule, dans l'axe.
    tuyeres: [f32; 3],
    ecart: f32,
    /// Bouche du canon : la première pièce de rôle canon, et le bout de son tube (repère du modèle).
    bouche: Option<(usize, [f32; 3])>,
    /// Site de ce tube dans la pose du modèle (rad).
    repos: f32,
    /// Ses essieux, s'il a des roues mobiles.
    essieux: Option<Essieux>,
}

impl Geometrie {
    /// Distance au-delà de laquelle il se montre à son niveau lointain (m).
    fn loin(&self) -> f32 {
        crate::options::part_des_modeles() * LOIN.max(2.0 * self.demi * LONGUEURS)
    }

    fn de(m: &Modele) -> Geometrie {
        let points = || m.points(0);
        let bas = points().map(|p| p[2]).fold(f32::MAX, f32::min);
        let boite = points().map(Vec3::from).fold([Vec3::MAX, Vec3::MIN], |[a, b], p| [a.min(p), b.max(p)]);
        let (derriere, devant) = points().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
        // Fuselage : les points proches de l'axe (ni ailes ni empennages latéraux) et
        // dans la moitié basse de cette tranche (pas la dérive, qui recule plus loin
        // que les tuyères sur un Rafale).
        let axe: Vec<[f32; 3]> = points().filter(|p| p[1].abs() < AXE).collect();
        let zb = axe.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
        let zh = axe.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        let fuselage: Vec<[f32; 3]> = axe.into_iter().filter(|p| p[2] <= zb + (zh - zb) * 0.5).collect();
        let arriere = fuselage.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        // Tuyères : centre des points du fuselage à moins de 50 cm de son extrémité arrière.
        let fond: Vec<&[f32; 3]> = fuselage.iter().filter(|p| p[0] < arriere + 0.5).collect();
        let n = fond.len().max(1) as f32;
        let y = fond.iter().map(|p| p[1]).sum::<f32>() / n;
        let z = fond.iter().map(|p| p[2]).sum::<f32>() / n;
        let large = fond.iter().map(|p| (p[1] - y).abs()).fold(0.0, f32::max);
        let fini = |x: f32| if x.is_finite() { x } else { 0.0 };
        let canon = m.pieces.iter().enumerate().find(|(_, p)| p.role == Role::Canon && !p.niveaux[0].is_empty());
        let bouche = canon.map(|(k, p)| (k, bout(p)));
        let repos = canon.zip(bouche).map_or(0.0, |((_, p), (_, b))| (b[2] - p.pivot[2]).atan2(b[0] - p.pivot[0]));
        Geometrie {
            bas: fini(bas),
            boite,
            demi: fini((devant - derriere) * 0.5),
            tuyeres: [fini(arriere), fini(y), fini(z)],
            ecart: if large < UNE_TUYERE { 0.0 } else { (large * 0.5).min(0.8) },
            bouche,
            repos,
            essieux: Essieux::de(m),
        }
    }
}

/// Demi-largeur de la tranche du fuselage autour de l'axe (m).
const AXE: f32 = 1.2;
/// Un arrière de fuselage de moins de cette demi-largeur (m) n'a qu'une tuyère.
const UNE_TUYERE: f32 = 0.75;
/// Longueur du tube (m), au bout, dont le milieu est la bouche.
const BOUCHE: f32 = 0.15;

/// Bout du tube du canon `p` : le milieu de ses points les plus en avant.
fn bout(p: &Piece) -> [f32; 3] {
    let points = || p.niveaux[0].iter().flat_map(|s| &s.positions).map(|q| Vec3::from(*q));
    let avant = points().map(|q| q.x).fold(f32::MIN, f32::max);
    let (somme, n) = points().filter(|q| q.x > avant - BOUCHE).fold((Vec3::ZERO, 0.0), |(s, n), q| (s + q, n + 1.0));
    (somme / f32::max(n, 1.0)).into()
}

/// Une pièce posée : son entité (qui tourne autour du pivot), et les entités de
/// ses sous-maillages du niveau affiché.
type PiecePosee = (Entity, Vec<Entity>);
/// Un véhicule posé : racine, pièces, niveau affiché.
type Pose = (Entity, Vec<PiecePosee>, usize);

/// Lecture d'un fichier de modèle, en tâche de fond : nom demandé, le modèle de ce nom s'il y est.
type Lecture = Task<(String, Result<Option<(Modele, Deroulees)>, String>)>;

#[derive(Resource, Default)]
pub struct VehiculesRes {
    communs: Option<Communs>,
    /// Modèles demandés au serveur de données : le numéro de la requête est leur indice.
    noms: Vec<String>,
    demandes: HashSet<String>,
    /// Modèles voulus à l'affichage et pas encore demandés (rempli par [`VehiculesRes::a_modele`]).
    manquants: Mutex<HashSet<String>>,
    lectures: Vec<Lecture>,
    prets: HashMap<String, (ModelePret, Geometrie)>,
    /// Entités posées : numéro et voiture → (racine, pièces et leurs sous-maillages, niveau affiché).
    poses: HashMap<(u32, u8), Pose>,
    /// Animation des aéronefs, et flammes de postcombustion posées.
    anims: HashMap<u32, Anim>,
    /// Angle dessiné de la tourelle par rapport à la caisse (rad), lissé.
    tourelles: HashMap<u32, f32>,
    /// De combien le canon est dessiné levé au-dessus de la pose du modèle (rad), lissé.
    sites: HashMap<u32, f32>,
    /// Bouche du canon des véhicules posés (repère du rendu), à cette image.
    bouches: HashMap<u32, Vec3>,
    flammes: HashMap<u32, Entity>,
}

impl VehiculesRes {
    /// Bouche du canon d'un véhicule posé (repère du rendu) : là où part le coup.
    pub(crate) fn bouche(&self, numero: u32) -> Option<Vec3> {
        self.bouches.get(&numero).copied()
    }

    /// Régime des rotors d'un aéronef posé avec son modèle (0 à l'arrêt, 1 en vol).
    pub(crate) fn regime(&self, numero: u32) -> Option<f32> {
        self.anims.get(&numero).map(|a| a.regime)
    }

    /// Moitié de la longueur du modèle `nom` (m), s'il est prêt.
    pub fn demi_longueur(&self, nom: &str) -> Option<f32> {
        self.prets.get(nom).map(|(_, g)| g.demi)
    }

    /// Le modèle `nom` au repos, vu de près, s'il est prêt.
    pub(crate) fn au_repos(&self, nom: &str) -> Option<AuRepos> {
        self.niveau(nom, 0)
    }

    /// Le modèle `nom` au repos, au niveau de détail `niveau`, s'il est prêt.
    pub(crate) fn niveau(&self, nom: &str, niveau: usize) -> Option<AuRepos> {
        let (pret, g) = self.prets.get(nom)?;
        let materiau = |k: usize| pret.materiaux.get(k).cloned().unwrap_or_default();
        let place = |p: &Piece| p.roue.zip(g.essieux).map(|(r, e)| e.poser(p.pivot, r, &Roulage::default()));
        let mut maillages = Vec::new();
        for (p, niveaux) in pret.modele.pieces.iter().zip(&pret.meshes) {
            let place = place(p).unwrap_or_default();
            maillages.extend(niveaux.get(niveau)?.iter().map(|(h, k)| (h.clone(), materiau(*k), place)));
        }
        Some((maillages, g.boite))
    }

    /// Le modèle `nom` est-il prêt à être affiché ? S'il ne l'est pas, il est
    /// demandé : chaque modèle n'est téléchargé que s'il est affiché.
    pub fn a_modele(&self, nom: &str) -> bool {
        if self.prets.contains_key(nom) {
            return true;
        }
        if !self.demandes.contains(nom)
            && let Ok(mut m) = self.manquants.lock()
            && !m.contains(nom)
        {
            m.insert(nom.to_owned());
        }
        false
    }

    /// Un modèle prêt sans fichier : un segment de `hauteur` m.
    #[cfg(test)]
    pub(crate) fn preter(&mut self, nom: &str, hauteur: f32) {
        let s = SousMaillage { positions: vec![[0.0; 3], [0.0, 0.0, hauteur]], ..SousMaillage::default() };
        let niveaux = [vec![s.clone()], vec![s]];
        let piece = Piece {
            role: Role::Caisse,
            axe: 2,
            parent: None,
            pivot: [0.0; 3],
            sens: 1.0,
            roue: None,
            courroie: None,
            niveaux,
        };
        let modele =
            Modele { nom: nom.to_owned(), genre: Genre::Terrestre, materiaux: Vec::new(), pieces: vec![piece] };
        let geometrie = Geometrie::de(&modele);
        let meshes = vec![[0, 1].map(|_| vec![(Handle::default(), 0)])];
        let pret = ModelePret { modele, meshes, materiaux: Vec::new(), noircis: Vec::new(), chenilles: Vec::new() };
        self.prets.insert(nom.to_owned(), (pret, geometrie));
    }

    /// Ceux qui sont posés, croissants.
    #[cfg(test)]
    pub(crate) fn numeros(&self) -> Vec<u32> {
        let poses: std::collections::BTreeSet<u32> = self.poses.keys().map(|cle| cle.0).collect();
        poses.into_iter().collect()
    }

    /// Modèles à demander au prochain passage de [`charger`].
    #[cfg(test)]
    pub(crate) fn a_demander(&self) -> Vec<String> {
        self.manquants.lock().map(|m| m.iter().cloned().collect()).unwrap_or_default()
    }
}

fn charger(
    donnees: Res<DonneesRes>,
    requetes: NonSend<Requetes<ReqVehicules>>,
    mut v: ResMut<VehiculesRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    (mut mats, mut flammes): (ResMut<Assets<MatModele>>, ResMut<Assets<StandardMaterial>>),
) {
    let v = &mut *v;
    if v.communs.is_none() {
        // Flamme : cône de 3 m pointé vers l'arrière (-X), base à l'origine.
        let cone = meshes.add(
            Mesh::from(Cone::new(0.42, 3.0)).transformed_by(
                Transform::from_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2))
                    .with_translation(Vec3::new(-1.5, 0.0, 0.0)),
            ),
        );
        let feu = flammes.add(StandardMaterial {
            base_color: Color::srgba(1.0, 0.62, 0.25, 0.85),
            emissive: LinearRgba::rgb(6.0, 2.6, 0.8),
            unlit: true,
            alpha_mode: AlphaMode::Add,
            cull_mode: None,
            ..default()
        });
        v.communs = Some(Communs { flamme: (cone, feu) });
    }
    if let Some(p) = &donnees.0.publications {
        let manquants = v.manquants.get_mut().map(std::mem::take).unwrap_or_default();
        for nom in manquants {
            if !v.demandes.insert(nom.clone()) {
                continue;
            }
            match (modeles_vehicules::chemin(&nom), u16::try_from(v.noms.len())) {
                (Some(c), Ok(k)) => {
                    requetes.get_en_file(ReqVehicules(k), &p.url_assets(&c));
                    v.noms.push(nom);
                }
                _ => warn!("modèle « {nom} » : nom refusé, en traits"),
            }
        }
    }
    for (ReqVehicules(k), r) in requetes.drain() {
        let nom = v.noms.get(usize::from(k)).cloned().unwrap_or_default();
        match r {
            Ok(rep) => {
                let octets = rep.octets;
                let tache = AsyncComputeTaskPool::get().spawn(async move {
                    let lu = Modeles::lire(&octets);
                    let lu = lu.map(|m| m.modeles.into_iter().find(|m| m.nom == nom));
                    (nom, lu.map(|m| m.map(|m| (deroulees(&m), m)).map(|(d, m)| (m, d))))
                });
                v.lectures.push(tache);
            }
            Err(e) => warn!("modèle « {nom} » absent ({e:?}) : en traits"),
        }
    }
    let mut i = 0;
    while i < v.lectures.len() {
        let Some((nom, lu)) = block_on(future::poll_once(&mut v.lectures[i])) else {
            i += 1;
            continue;
        };
        drop(v.lectures.swap_remove(i));
        match lu {
            Ok(Some((m, chenilles))) => {
                let geometrie = Geometrie::de(&m);
                info!("modèle « {nom} » : {} pièces, {} matériaux", m.pieces.len(), m.materiaux.len());
                let mut pret = preparer(m, &mut meshes, &mut images, &mut mats);
                let mut phases = |x: Vec<Vec<SousMaillage>>| x.iter().map(|n| envoyer(n, &mut meshes)).collect();
                pret.chenilles = chenilles.into_iter().map(|(k, x)| (k, phases(x))).collect();
                v.prets.insert(nom, (pret, geometrie));
            }
            Ok(None) => warn!("modèle « {nom} » absent de son fichier : en traits"),
            Err(e) => warn!("modèle « {nom} » illisible ({e}) : en traits"),
        }
    }
}

/// Pose les sous-maillages du niveau `niveau` de la pièce `k` d'une voiture.
fn poser_niveau(
    commands: &mut Commands,
    pret: &ModelePret,
    (voiture, k, niveau): (u8, usize, usize),
    piece: Entity,
) -> Vec<Entity> {
    pret.meshes[k][niveau]
        .iter()
        .map(|(h, m)| {
            commands.spawn((Mesh3d(h.clone()), MeshMaterial3d(pret.materiau(voiture, *m)), ChildOf(piece))).id()
        })
        .collect()
}

/// Change de niveau de détail : les sous-maillages de chaque pièce sont reposés.
fn changer_niveau(
    commands: &mut Commands,
    pret: &ModelePret,
    (voiture, niveau): (u8, usize),
    pieces: &mut [PiecePosee],
) {
    for (k, (e, sous)) in pieces.iter_mut().enumerate() {
        for x in sous.drain(..) {
            commands.entity(x).despawn();
        }
        *sous = poser_niveau(commands, pret, (voiture, k, niveau), *e);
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

/// Jambe de train repliée de `repli` (0 sortie, 1 rentrée) : un quart de tour vers l'arrière
/// (axe Y) ou vers l'axe de l'avion (axe X) ; rentrée, elle est réduite à rien.
fn jambe(pivot: [f32; 3], axe: u8, repli: f32) -> Transform {
    let sens = if axe == 0 { -pivot[1].signum() } else { 1.0 };
    let t = autour(pivot, axe, sens * repli * std::f32::consts::FRAC_PI_2);
    if repli < 1.0 { t } else { Transform::from_translation(Vec3::from(pivot)).with_scale(Vec3::splat(1e-3)) }
}

/// Pièces mobiles d'un véhicule ou d'un aéronef, à cet instant.
struct Mobiles {
    /// Cap de la tourelle par rapport à la caisse (rad).
    tourelle: Option<f32>,
    /// De combien le canon se lève au-dessus de la pose du modèle (rad).
    site: Option<f32>,
    anim: Anim,
    roulage: Roulage,
    essieux: Option<Essieux>,
}

impl Mobiles {
    /// Pose de la pièce `k` dans le repère de sa parente ; `None` : elle garde la sienne.
    fn pose(&self, k: usize, piece: &Piece) -> Option<Transform> {
        let angle = match piece.role {
            Role::Caisse | Role::Chenille => return None,
            Role::Roue => return Some(self.essieux?.poser(piece.pivot, piece.roue?, &self.roulage)),
            Role::Tourelle => self.tourelle?,
            // Axe Y, vers la gauche : un angle négatif lève la bouche.
            Role::Canon => -self.site?,
            Role::Rotor if self.anim.regime <= 0.0 => 0.3 * k as f32,
            // Celui d'axe Z est le principal ; les autres tournent plus vite.
            Role::Rotor if piece.axe == 2 => self.anim.rotor,
            Role::Rotor => piece.sens * self.anim.rotor * VITESSE_QUEUE / VITESSE_ROTOR,
            Role::Train => return Some(jambe(piece.pivot, piece.axe, self.anim.repli)),
        };
        Some(autour(piece.pivot, piece.axe, angle))
    }

    /// Met les pièces du `modele`, affiché à ce `niveau`, à leur pose ; de loin, ses roues sont fondues dans sa caisse.
    fn mouvoir(&self, (modele, niveau): (&Modele, usize), pieces: &[PiecePosee], places: &mut Places) {
        let montrees = modele.pieces.iter().enumerate().filter(|(_, p)| niveau == 0 || p.role != Role::Roue);
        for (k, piece) in montrees {
            if let Some(pose) = self.pose(k, piece)
                && let Ok(mut tr) = places.get_mut(pieces[k].0)
            {
                *tr = pose;
            }
        }
    }
}

/// Où est la racine d'un modèle dont le point le plus bas est à `bas` : son centre, relevé sur ses roues si c'est un avion,
/// qui a son origine au centre (pas une munition en vol), et son orientation ; une épave est affaissée sur le flanc.
fn pose_racine(p: &PoseVehicule, genre: Genre, bas: f32, anim: Option<Anim>) -> Transform {
    let epave = p.voiture == EPAVE;
    let rotation = match anim {
        Some(a) if p.orientation.is_none() => p.penche * a.rotation(p.cap),
        _ if epave => {
            // D'un côté ou de l'autre, toujours le même.
            let cote = if p.numero.is_multiple_of(2) { 1.0 } else { -1.0 };
            let [gite, pique] = COUCHEE;
            p.rotation() * Quat::from_rotation_y(pique) * Quat::from_rotation_x(cote * gite)
        }
        _ => p.rotation(),
    };
    let releve = if genre == Genre::Avion && p.orientation.is_none() { -bas * p.echelle } else { 0.0 };
    let releve = if epave { releve * AFFAISSEE } else { releve };
    Transform::from_translation(p.centre + Vec3::Z * releve).with_rotation(rotation).with_scale(Vec3::splat(p.echelle))
}

impl VehiculesRes {
    /// Oublie ce qui n'est plus montré : disparu, ou passé sur la carte.
    fn oublier(&mut self, montres: &[PoseVehicule], commands: &mut Commands) {
        let voitures: HashSet<(u32, u8)> = montres.iter().map(|p| (p.numero, p.voiture)).collect();
        let numeros: HashSet<u32> = montres.iter().map(|p| p.numero).collect();
        self.poses.retain(|cle, (racine, ..)| {
            let garde = voitures.contains(cle);
            if !garde {
                commands.entity(*racine).despawn();
            }
            garde
        });
        self.anims.retain(|n, _| numeros.contains(n));
        self.tourelles.retain(|n, _| numeros.contains(n));
        self.sites.retain(|n, _| numeros.contains(n));
        self.bouches.retain(|n, _| numeros.contains(n));
        // Les flammes sont filles de la racine : parties avec elle.
        self.flammes.retain(|n, _| self.poses.contains_key(&(*n, 0)));
    }
}

/// Fait suivre à `angle` (rad) sa valeur voulue, à la vitesse `k` (1/s) : les états arrivent à 10 Hz.
fn suivre(angle: &mut f32, voulu: f32, k: f32, dt: f32) -> f32 {
    *angle += ecart_angle(*angle, voulu) * (1.0 - (-dt * k).exp());
    *angle
}

/// Entités posées, à déplacer.
type Places<'w, 's> = Query<'w, 's, &'static mut Transform, Without<Camera3d>>;

/// Bout du tube du canon, pièce `k` : à travers ses parents (la tourelle) et la racine.
fn bout_du_tube(
    (k, bout): (usize, [f32; 3]),
    racine: Transform,
    (modele, pieces): (&Modele, &[PiecePosee]),
    places: &Places,
) -> Vec3 {
    let mut m = Mat4::IDENTITY;
    let mut i = Some(k);
    while let Some(j) = i {
        m = places.get(pieces[j].0).map_or(Mat4::IDENTITY, Transform::to_matrix) * m;
        i = modele.pieces[j].parent;
    }
    (racine.to_matrix() * m).transform_point3(Vec3::from(bout))
}

/// Fait défiler les chenilles d'un véhicule dessiné de près : leurs maillages à cette phase.
fn defiler(pret: &ModelePret, pieces: &[PiecePosee], roulage: &Roulage, maillages: &mut Query<&mut Mesh3d>) {
    for (k, phases) in &pret.chenilles {
        let Some(c) = pret.modele.pieces[*k].courroie.as_ref() else { continue };
        for (e, (h, _)) in pieces[*k].1.iter().zip(&phases[phase(c.maillon, roulage.defile)]) {
            if let Ok(mut m) = maillages.get_mut(*e)
                && m.0 != *h
            {
                m.0 = h.clone();
            }
        }
    }
}

/// Postcombustion : une flamme par tuyère, à l'arrière d'un avion à réaction, filles de sa `racine`.
fn allumer(commands: &mut Commands, communs: &Communs, racine: Entity, g: &Geometrie) -> Entity {
    let place = Transform::from_translation(Vec3::from(g.tuyeres));
    let flammes = commands.spawn((place, Visibility::Inherited, ChildOf(racine))).id();
    let tuyeres: &[f32] = if g.ecart > 0.0 { &[-1.0, 1.0] } else { &[0.0] };
    for y in tuyeres.iter().map(|cote| cote * g.ecart) {
        commands.spawn((
            Mesh3d(communs.flamme.0.clone()),
            MeshMaterial3d(communs.flamme.1.clone()),
            Transform::from_xyz(0.0, y, 0.0),
            bevy::light::NotShadowCaster,
            ChildOf(flammes),
        ));
    }
    flammes
}

/// Pose les véhicules et les aéronefs de [`PosesVehicules`] (après `dessiner`, dans `app`).
pub(crate) fn poser(
    mut commands: Commands,
    poses: Res<PosesVehicules>,
    temps: Res<Time>,
    cameras: Query<&Transform, (With<Camera3d>, With<CameraPrincipale>)>,
    mut v: ResMut<VehiculesRes>,
    mut places: Places,
    mut maillages: Query<&mut Mesh3d>,
) {
    let v = &mut *v;
    v.oublier(&poses.0, &mut commands);
    let Some(communs) = &v.communs else { return };
    let camera = cameras.single().map_or(Vec3::ZERO, |t| t.translation);
    let (t, dt) = (temps.elapsed_secs(), temps.delta_secs());
    for p in &poses.0 {
        let Some((pret, geo)) = v.prets.get(&p.modele) else {
            continue;
        };
        let modele = &pret.modele;
        let anim = p.vol.map(|vol| {
            let a = v.anims.entry(p.numero).or_insert_with(|| Anim {
                // Vu pour la première fois en vol : rotors déjà en régime, train déjà rentré.
                regime: if vol.phase == PhaseVol::Pose { 0.0 } else { 1.0 },
                repli: vol.repli(),
                ..Anim::default()
            });
            a.avancer(modele.genre, vol, dt);
            (*a, vol.phase)
        });
        let niveau = usize::from(p.centre.distance(camera) / p.echelle > geo.loin());
        let racine_t = pose_racine(p, modele.genre, geo.bas, anim.map(|x| x.0));
        let (racine, pieces, affiche) = v.poses.entry((p.numero, p.voiture)).or_insert_with(|| {
            let racine = commands.spawn((racine_t, Visibility::Visible)).id();
            let mut pieces: Vec<PiecePosee> = Vec::with_capacity(modele.pieces.len());
            for (k, piece) in modele.pieces.iter().enumerate() {
                let parent = piece.parent.map_or(racine, |i| pieces[i].0);
                let e = commands.spawn((Transform::IDENTITY, Visibility::Inherited, ChildOf(parent))).id();
                pieces.push((e, poser_niveau(&mut commands, pret, (p.voiture, k, niveau), e)));
            }
            (racine, pieces, niveau)
        });
        if let Ok(mut tr) = places.get_mut(*racine) {
            *tr = racine_t;
        }
        if *affiche != niveau {
            changer_niveau(&mut commands, pret, (p.voiture, niveau), pieces);
            *affiche = niveau;
        }
        // Tourelle : son cap reçu, par rapport à la caisse ; canon : son site, par rapport à la pose du modèle.
        let mobiles = Mobiles {
            tourelle: p.tourelle.map(|cap| {
                let voulu = ecart_angle(p.cap, cap);
                suivre(v.tourelles.entry(p.numero).or_insert(voulu), voulu, 8.0, dt)
            }),
            site: geo.bouche.map(|_| {
                let voulu = p.site.map_or(0.0, |site| site - geo.repos);
                suivre(v.sites.entry(p.numero).or_insert(voulu), voulu, 3.0, dt)
            }),
            anim: anim.map_or_else(Anim::default, |(a, _)| a),
            roulage: p.roulage.unwrap_or_default(),
            essieux: geo.essieux,
        };
        if niveau == 0 {
            defiler(pret, pieces, &mobiles.roulage, &mut maillages);
        }
        mobiles.mouvoir((modele, niveau), pieces, &mut places);
        if let Some(bouche) = geo.bouche {
            v.bouches.insert(p.numero, bout_du_tube(bouche, racine_t, (modele, pieces), &places));
        }
        // Les flammes d'un avion à réaction qui décolle vacillent.
        let reacteurs = modele.genre == Genre::Avion && !modele.a_helices();
        if reacteurs && anim.is_some_and(|(a, phase)| a.postcombustion(phase)) {
            let flammes = *v.flammes.entry(p.numero).or_insert_with(|| allumer(&mut commands, communs, *racine, geo));
            let vacille = 1.0 + 0.12 * (t * 41.0).sin() + 0.08 * (t * 67.0 + p.numero as f32).sin();
            if let Ok(mut tr) = places.get_mut(flammes) {
                tr.scale.x = vacille;
            }
        } else if let Some(flammes) = v.flammes.remove(&p.numero) {
            commands.entity(flammes).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn croisiere(vitesse: f32, virage: f32, vz: f32) -> Mouvement {
        Mouvement { vitesse, vz, virage, pousse: 0.0 }
    }

    /// Avance l'animation `n` secondes, par pas de 1/60 s.
    fn pendant(a: &mut Anim, genre: Genre, phase: PhaseVol, m: Mouvement, n: f32) {
        for _ in 0..(n * 60.0) as usize {
            a.avancer(genre, Vol { phase, mouvement: m, hauteur: 0.0 }, 1.0 / 60.0);
        }
    }

    fn sans_maillage(role: Role, axe: u8, parent: Option<usize>, pivot: [f32; 3]) -> Piece {
        Piece { role, axe, parent, pivot, sens: 1.0, roue: None, courroie: None, niveaux: Default::default() }
    }

    /// Un modèle prêt, de ces pièces (rôle, parent, pivot, bout d'un segment sur l'axe X) ; de loin, la première seule.
    fn preter(v: &mut VehiculesRes, nom: &str, genre: Genre, pieces: &[(Role, Option<usize>, [f32; 3], f32)]) {
        let piece = |&(role, parent, pivot, bout): &(Role, Option<usize>, [f32; 3], f32)| {
            let positions = vec![pivot, [bout, pivot[1], pivot[2]]];
            let s = SousMaillage { positions, ..SousMaillage::default() };
            let axe = if role == Role::Canon { 1 } else { 2 };
            Piece { niveaux: [vec![s.clone()], vec![s]], ..sans_maillage(role, axe, parent, pivot) }
        };
        let pieces: Vec<Piece> = pieces.iter().map(piece).collect();
        let meshes = (0..pieces.len())
            .map(|k| [vec![(Handle::default(), 0)], vec![(Handle::default(), 0); usize::from(k == 0)]]);
        let meshes = meshes.collect();
        let modele = Modele { nom: nom.to_owned(), genre, materiaux: Vec::new(), pieces };
        let geometrie = Geometrie::de(&modele);
        let pret = ModelePret { modele, meshes, materiaux: Vec::new(), noircis: Vec::new(), chenilles: Vec::new() };
        v.prets.insert(nom.to_owned(), (pret, geometrie));
    }

    #[test]
    fn un_modele_se_pose_vise_s_eloigne_et_s_en_va() {
        use bevy::ecs::system::RunSystemOnce;
        let mut v = VehiculesRes {
            communs: Some(Communs { flamme: (Handle::default(), Handle::default()) }),
            ..VehiculesRes::default()
        };
        let blinde = [
            (Role::Caisse, None, [0.0; 3], 3.0),
            (Role::Tourelle, Some(0), [0.0, 0.0, 2.0], 1.0),
            (Role::Canon, Some(1), [1.0, 0.0, 2.0], 5.0),
        ];
        preter(&mut v, "char", Genre::Terrestre, &blinde);
        preter(&mut v, "chasseur", Genre::Avion, &[(Role::Caisse, None, [-5.0, 0.0, 0.0], 5.0)]);
        let coque = [(Role::Caisse, None, [-100.0, 0.0, 0.0], 100.0), (Role::Caisse, Some(0), [0.0; 3], 1.0)];
        preter(&mut v, "navire", Genre::Navire, &coque);
        let mut w = World::new();
        let mut temps = Time::<()>::default();
        temps.advance_by(std::time::Duration::from_millis(100));
        w.insert_resource(temps);
        w.insert_resource(v);
        // Ce qu'on montre, deux images de suite : une entité n'est déplacée qu'à la suivante.
        let montrer = |w: &mut World, poses: &[PoseVehicule]| {
            w.insert_resource(PosesVehicules(poses.to_vec()));
            w.run_system_once(poser).unwrap();
            w.run_system_once(poser).unwrap();
            w.query::<&Mesh3d>().iter(w).count()
        };
        let base = PoseVehicule {
            tourelle: Some(std::f32::consts::FRAC_PI_2),
            site: Some(0.0),
            ..PoseVehicule::new(1, "char".to_owned(), Vec3::ZERO, 0.0)
        };
        // La tourelle vers la gauche : la bouche est à gauche, à la hauteur du tube.
        assert_eq!(montrer(&mut w, std::slice::from_ref(&base)), 3);
        let bouche = w.resource::<VehiculesRes>().bouche(1).unwrap();
        assert!(bouche.distance(Vec3::new(0.0, 5.0, 2.0)) < 1e-3, "{bouche}");
        // Le nez levé de 30° par la pente : la bouche, à gauche, recule avec le haut de la caisse.
        let monte = PoseVehicule { penche: Quat::from_rotation_y(-std::f32::consts::FRAC_PI_6), ..base.clone() };
        montrer(&mut w, &[monte]);
        let bouche = w.resource::<VehiculesRes>().bouche(1).unwrap();
        assert!(bouche.distance(Vec3::new(-1.0, 5.0, 3f32.sqrt())) < 1e-3, "{bouche}");
        // De loin, le niveau grossier ; un navire de 200 m garde le sien bien au-delà.
        let a = |modele: &str, x: f32| PoseVehicule { modele: modele.to_owned(), centre: Vec3::X * x, ..base.clone() };
        assert_eq!(montrer(&mut w, &[a("char", LOIN + 50.0)]), 1);
        assert_eq!(montrer(&mut w, &[]), 0);
        assert_eq!(montrer(&mut w, &[a("navire", LOIN + 50.0)]), 2);
        assert_eq!(montrer(&mut w, &[a("navire", 200.0 * LONGUEURS + 50.0)]), 1);
        // Un avion à un réacteur : une flamme quand il décolle, plus aucune en croisière.
        let avion = |phase| {
            let vol = Some(Vol { phase, ..Vol::POSE });
            PoseVehicule { numero: 2, modele: "chasseur".to_owned(), vol, tourelle: None, site: None, ..base.clone() }
        };
        assert_eq!(montrer(&mut w, &[avion(PhaseVol::Pose)]), 1, "le char est parti");
        assert!(w.resource::<VehiculesRes>().bouche(1).is_none());
        assert_eq!(montrer(&mut w, &[avion(PhaseVol::Roulage)]), 2);
        assert_eq!(montrer(&mut w, &[avion(PhaseVol::Croisiere)]), 1);
        assert_eq!(montrer(&mut w, &[]), 0);
        assert_eq!(w.query::<&Transform>().iter(&w).count(), 0, "rien ne reste");
    }

    #[test]
    fn la_forme_dit_les_tuyeres_et_le_tube() {
        // Un disque de tuyère de rayon `r`, à `y` de l'axe, au bout d'un fuselage de 14 m.
        let avion = |tuyeres: &[(f32, f32)]| {
            let anneau = |&(y, r): &(f32, f32)| {
                (0..12).map(move |k| {
                    let (s, c) = (k as f32 / 12.0 * std::f32::consts::TAU).sin_cos();
                    [-7.0, y + r * c, r * s]
                })
            };
            let positions = tuyeres.iter().flat_map(anneau).chain([[7.0, 0.0, 0.0], [0.0, 0.0, 3.0]]).collect();
            let s = SousMaillage { positions, ..SousMaillage::default() };
            let caisse = Piece { niveaux: [vec![s], Vec::new()], ..sans_maillage(Role::Caisse, 2, None, [0.0; 3]) };
            let m = Modele { nom: String::new(), genre: Genre::Avion, materiaux: Vec::new(), pieces: vec![caisse] };
            Geometrie::de(&m)
        };
        let (un, deux) = (avion(&[(0.0, 0.55)]), avion(&[(-0.5, 0.45), (0.5, 0.45)]));
        assert_eq!((un.ecart, un.tuyeres[0]), (0.0, -7.0));
        assert!((deux.ecart - 0.475).abs() < 1e-3, "{deux:?}");
        // Un tube levé de 45° dans la pose du modèle : à 45°, il ne bouge pas.
        let s = SousMaillage { positions: vec![[0.0, 0.0, 2.0], [4.0, 0.1, 6.0], [4.0, -0.1, 6.0]], ..default() };
        let tube = Piece { niveaux: [vec![s], Vec::new()], ..sans_maillage(Role::Canon, 1, None, [0.0, 0.0, 2.0]) };
        let m = Modele { nom: String::new(), genre: Genre::Terrestre, materiaux: Vec::new(), pieces: vec![tube] };
        let g = Geometrie::de(&m);
        assert_eq!(g.bouche, Some((0, [4.0, 0.0, 6.0])));
        assert!((g.repos - SITE_TIR).abs() < 1e-5, "{}", g.repos);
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
        // Il freine : il se cabre.
        pendant(
            &mut a,
            Genre::Helicoptere,
            PhaseVol::Croisiere,
            Mouvement { pousse: -3.0, ..croisiere(20.0, 0.0, 0.0) },
            5.0,
        );
        assert!((0.2..CABRE_MAX).contains(&a.tangage), "{a:?}");
        // Posé : à plat, le rotor ralentit en RALENTI.
        pendant(&mut a, Genre::Helicoptere, PhaseVol::Pose, Mouvement::default(), RALENTI / 2.0);
        assert!(a.tangage.abs() < 1e-3 && (a.regime - 0.5).abs() < 0.02, "{a:?}");
    }

    #[test]
    fn train_rentre_loin_du_sol() {
        let mut a = Anim::default();
        let mut voler = |phase, hauteur, s: f32| {
            for _ in 0..(s * 60.0) as usize {
                a.avancer(Genre::Avion, Vol { phase, mouvement: Mouvement::default(), hauteur }, 1.0 / 60.0);
            }
            a.repli
        };
        // Sorti au parking, et sur un pont haut au-dessus de la mer.
        assert_eq!(voler(PhaseVol::Pose, HAUTEUR_TRAIN * 2.0, 1.0), 0.0);
        assert_eq!(voler(PhaseVol::Montee, HAUTEUR_TRAIN / 2.0, 1.0), 0.0);
        // Rentré en montée, en MANOEUVRE_TRAIN ; ressorti avant de se poser.
        assert!((voler(PhaseVol::Montee, HAUTEUR_TRAIN * 2.0, MANOEUVRE_TRAIN / 2.0) - 0.5).abs() < 0.02);
        assert_eq!(voler(PhaseVol::Croisiere, HAUTEUR_TRAIN * 2.0, MANOEUVRE_TRAIN), 1.0);
        assert_eq!(voler(PhaseVol::Descente, HAUTEUR_TRAIN / 2.0, MANOEUVRE_TRAIN + 0.1), 0.0);
    }

    #[test]
    fn jambes_repliees_vers_l_arriere_et_vers_l_axe() {
        // Roue à 1 m sous le pivot, à mi-course puis au bout.
        let roue = |pivot: [f32; 3], axe, repli| {
            jambe(pivot, axe, repli).transform_point(Vec3::from(pivot) - Vec3::Z) - Vec3::from(pivot)
        };
        let d = std::f32::consts::FRAC_1_SQRT_2;
        assert!(roue([4.0, 0.0, 1.0], 1, 0.0).distance(Vec3::NEG_Z) < 1e-4);
        assert!(roue([4.0, 0.0, 1.0], 1, 0.5).distance(Vec3::new(-d, 0.0, -d)) < 1e-4);
        assert!(roue([0.0, 1.3, 1.0], 0, 0.5).distance(Vec3::new(0.0, -d, -d)) < 1e-4);
        assert!(roue([0.0, -1.3, 1.0], 0, 0.5).distance(Vec3::new(0.0, d, -d)) < 1e-4);
        // Rentrée : plus rien à voir.
        assert!(roue([4.0, 0.0, 1.0], 1, 1.0).length() < 0.01);
    }

    #[test]
    fn pieces_mobiles_selon_leur_role() {
        let pivot = [1.0, 0.0, 2.0];
        let piece = |role, axe| sans_maillage(role, axe, Some(0), pivot);
        let tourne = |m: &Mobiles, k, role, axe, v: Vec3| m.pose(k, &piece(role, axe)).map(|t| t.rotation * v);
        let proche = |a: Option<Vec3>, b: Vec3| a.is_some_and(|a| a.distance(b) < 1e-4);
        let quart = std::f32::consts::FRAC_PI_2;
        let immobile =
            Mobiles { tourelle: None, site: None, anim: Anim::default(), roulage: Roulage::default(), essieux: None };
        assert!(immobile.pose(0, &piece(Role::Caisse, 2)).is_none());
        assert!(immobile.pose(1, &piece(Role::Tourelle, 2)).is_none());
        assert!(immobile.pose(2, &piece(Role::Canon, 1)).is_none());
        // Arrêtés, les rotors ne sont pas tous au même angle ; le train est sorti.
        assert!(proche(tourne(&immobile, 0, Role::Rotor, 2, Vec3::X), Vec3::X));
        assert!(!proche(tourne(&immobile, 1, Role::Rotor, 2, Vec3::X), Vec3::X));
        assert!(proche(tourne(&immobile, 1, Role::Train, 1, Vec3::X), Vec3::X));
        // Tourelle vers la gauche, bouche levée, rotor principal d'un quart de tour.
        let anim = Anim { regime: 1.0, rotor: quart, ..Anim::default() };
        let m = Mobiles { tourelle: Some(quart), site: Some(quart), anim, ..immobile };
        assert!(proche(tourne(&m, 1, Role::Tourelle, 2, Vec3::X), Vec3::Y));
        assert!(proche(tourne(&m, 2, Role::Canon, 1, Vec3::X), Vec3::Z));
        assert!(proche(tourne(&m, 1, Role::Rotor, 2, Vec3::X), Vec3::Y));
        // Deux hélices en miroir : en sens contraires.
        let helice = |sens| m.pose(1, &Piece { sens, ..piece(Role::Rotor, 0) }).map(|t| t.rotation * Vec3::Y);
        let (a, b) = (helice(1.0).unwrap(), helice(-1.0).unwrap());
        assert!((a.y - b.y).abs() < 1e-4 && (a.z + b.z).abs() < 1e-4 && a.z.abs() > 0.1, "{a} {b}");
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
