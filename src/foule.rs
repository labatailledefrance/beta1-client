//! Zombies en 3D (C-05, E-01) : personnages animés de P-26, à l'animation précalculée
//! dans une texture (VAT, « vertex animation texture »).
//!
//! Chaque fichier `modeles/zombie_<variante>[_loin].vat` de la publication
//! d'assets (beta1-assets, `blender/personnages.py`) contient un maillage, la
//! couleur de chaque sommet et, pour chaque image de chaque animation, la
//! position et la normale de chaque sommet. Le GPU lit la bonne ligne de la
//! texture (`foule.wesl`) : le CPU ne fait qu'écrire, par zombie, sa place et
//! le numéro de l'image (`MeshTag`). Analogie : au lieu de rejouer un squelette
//! pour chaque zombie (un calcul par instance), on lit un résultat déjà rendu
//! dans une table, comme une réponse en cache. Une entité par zombie, au maillage et au
//! matériau partagés par variante : Bevy les regroupe en dessins instanciés (C-05).
//!
//! Six variantes (tenues civiles, d'homme et de femme), une teinte propre à chaque
//! zombie, un maillage réduit au-delà de [`LOIN`] ; animations : attente, marche,
//! course, coup, mort, agripper, griffer un mur. Un zombie dans une case en feu prend la variante [`EN_FEU`].
//! Variante absente de la publication (publication d'avant) : ignorée. Sur le relief
//! seulement : sur la carte, les zombies restent des points (`dessiner`). Fichier absent ou
//! illisible : des points aussi.
//!
//! **Corps** : un tir qui abat (`TirVue::abat`) fait tomber le zombie touché, là où il
//! était et dans son élan ; un souffle le jette ([`chutes`]). Il reste au sol (affichage
//! seulement, comme le veut ASSETS.md), [`MAX_CORPS`] au plus, les plus anciens retirés.

use std::collections::VecDeque;

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::mesh::{Indices, MeshTag, PrimitiveTopology};
use bevy::platform::collections::{HashMap, HashSet, hash_map::Entry};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use beta1_common::geo::{Pos, TileId};

use crate::app::{CameraPrincipale, VueRes};
use crate::etapes::EtapeImage;
use crate::rendu::{MatFoule, mat_foule};
use crate::reseau::Requetes;

mod chutes;

use crate::donnees::DonneesRes;
use crate::state::StateRes;
use chutes::{Chute, Pris};

/// Variantes de zombie (tenues), dans l'ordre des fichiers.
pub const VARIANTES: [&str; 6] = ["casual", "worker", "farmer", "adv", "femme_1", "femme_2"];
/// Variante des zombies qui brûlent.
pub const EN_FEU: &str = "en_feu";
/// Au-delà de cette distance de la caméra (m), le maillage réduit.
pub const LOIN: f32 = 110.0;
/// Corps au sol au plus.
pub const MAX_CORPS: usize = 400;
/// Les tas de corps se refont au plus tard toutes les tant de secondes.
const PERIODE_TAS: f32 = 0.25;
/// Entités cachées gardées au moins, prêtes à resservir ; au-delà de ce nombre et de celui des zombies montrés, elles
/// partent, [`RENDUES`] par image : une horde passée ne pèse pas sur toute la suite de la partie.
const RESERVE: usize = 1_000;
const RENDUES: usize = 16;
/// Vitesses (m/s) au-delà desquelles un zombie marche, puis court.
const MARCHE: f32 = 0.2;
const COURSE: f32 = 1.6;

/// Animations des zombies, dans l'ordre des fichiers (`demarche` de `zombies.py`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Animation {
    Attente = 0,
    Marche = 1,
    Course = 2,
    Coup = 3,
    Mort = 4,
    /// Il tire sa proie à lui et mord.
    Agrippe = 5,
    /// Contre un mur, il griffe et cherche à monter.
    Griffe = 6,
}

/// Bornes du format : un fichier qui les dépasse est refusé (il vient du réseau).
const MAX_SOMMETS: u32 = 8192;
const MAX_INDICES: u32 = 3 * 65_536;
const MAX_IMAGES: u32 = 4096;
const MAX_ANIMATIONS: u32 = 32;

/// Personnage animé lu d'un fichier `.vat` (`P24V`, petit-boutien).
#[derive(Debug, Clone, PartialEq)]
pub struct Vat {
    /// Couleur linéaire de chaque sommet.
    pub couleurs: Vec<[f32; 4]>,
    /// Triangles.
    pub indices: Vec<u32>,
    /// Positions de la première image (boîte englobante du maillage).
    pub positions: Vec<[f32; 3]>,
    /// Images : `images` lignes de `sommets` texels RGBA32F (position, normale codée).
    pub texels: Vec<u8>,
    pub sommets: u32,
    pub images: u32,
    /// Animations : (première image, nombre d'images, images par seconde).
    pub animations: Vec<(u32, u32, f32)>,
}

impl Vat {
    /// Lit un fichier `.vat`, strictement : tailles exactes, indices et images dans
    /// les bornes, réels finis.
    pub fn lire(b: &[u8]) -> Result<Vat, String> {
        if b.len() < 20 || &b[..4] != b"P24V" {
            return Err("pas un fichier P24V".into());
        }
        let u = |p: usize| u32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]);
        let f = |p: usize| f32::from_le_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]);
        let (nv, ni, nf, na) = (u(4), u(8), u(12), u(16));
        if nv == 0 || nv > MAX_SOMMETS || ni == 0 || ni > MAX_INDICES || !ni.is_multiple_of(3) {
            return Err(format!("{nv} sommets, {ni} indices : hors bornes"));
        }
        if nf == 0 || nf > MAX_IMAGES || na == 0 || na > MAX_ANIMATIONS {
            return Err(format!("{nf} images, {na} animations : hors bornes"));
        }
        let (nv, ni, nf, na) = (nv as usize, ni as usize, nf as usize, na as usize);
        let attendu = 20 + 12 * na + 16 * nv + 4 * ni + 16 * nv * nf;
        if b.len() != attendu {
            return Err(format!("{} octets, {attendu} attendus", b.len()));
        }
        let mut p = 20;
        let mut animations = Vec::with_capacity(na);
        for k in 0..na {
            let (d, n, ips) = (u(p + 12 * k), u(p + 12 * k + 4), f(p + 12 * k + 8));
            if n == 0 || d as usize + n as usize > nf || !(ips.is_finite() && ips > 0.0 && ips <= 240.0) {
                return Err(format!("animation {k} hors bornes"));
            }
            animations.push((d, n, ips));
        }
        p += 12 * na;
        let couleurs: Vec<[f32; 4]> =
            (0..nv).map(|k| [f(p + 16 * k), f(p + 16 * k + 4), f(p + 16 * k + 8), 1.0]).collect();
        p += 16 * nv;
        let indices: Vec<u32> = (0..ni).map(|k| u(p + 4 * k)).collect();
        if indices.iter().any(|&i| i as usize >= nv) {
            return Err("indice hors des sommets".into());
        }
        p += 4 * ni;
        let texels = b[p..].to_vec();
        if texels.as_chunks::<4>().0.iter().any(|x| !f32::from_le_bytes(*x).is_finite())
            || couleurs.iter().flatten().any(|c| !c.is_finite())
        {
            return Err("réel non fini".into());
        }
        let positions = (0..nv).map(|k| [f(p + 16 * k), f(p + 16 * k + 4), f(p + 16 * k + 8)]).collect();
        Ok(Vat { couleurs, indices, positions, texels, sommets: nv as u32, images: nf as u32, animations })
    }

    /// Ligne de la texture de l'animation `a` à l'instant `t` (s) ; `fige` : la dernière
    /// image reste (mort). Animation absente (publication d'avant) : le coup, ou la première image.
    pub fn image(&self, a: Animation, t: f32, fige: bool) -> u32 {
        let a = if (a as usize) < self.animations.len() { a } else { Animation::Coup };
        self.image_rang(a as usize, t, fige)
    }

    /// Comme [`Vat::image`], pour l'animation de rang `rang` dans le fichier.
    pub fn image_rang(&self, rang: usize, t: f32, fige: bool) -> u32 {
        let Some(&(d, n, ips)) = self.animations.get(rang) else { return 0 };
        let k = (t.max(0.0) * ips) as u32;
        d + if fige { k.min(n - 1) } else { k % n }
    }

    /// Image de l'animation de rang `rang` jouée une fois, à `part` / 256 de son cours.
    pub fn image_part(&self, rang: usize, part: u8) -> u32 {
        self.animations.get(rang).map_or(0, |&(d, n, _)| d + u32::from(part) * n / 256)
    }

    /// Maillage : positions de la première image (pour la boîte englobante), numéro du
    /// sommet dans l'uv (colonne de la texture), couleurs.
    pub(crate) fn maillage(&self) -> Mesh {
        let n = self.positions.len();
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0f32]; n])
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, (0..n).map(|k| [k as f32, 0.0]).collect::<Vec<_>>())
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.couleurs.clone())
            .with_inserted_indices(Indices::U32(self.indices.clone()))
    }

    /// Le même vu de loin : les sommets d'un même cube de `cote` m se confondent en un seul, et les triangles qui s'y
    /// aplatissent s'en vont. La texture d'animation reste la même : chaque sommet gardé y a toujours son rang (uv).
    pub(crate) fn maillage_reduit(&self, cote: f32) -> Mesh {
        let cube = |p: &[f32; 3]| p.map(|x| (x / cote).floor() as i32);
        let mut rangs: HashMap<[i32; 3], u32> = HashMap::default();
        let mut gardes: Vec<usize> = Vec::new();
        let nouveaux: Vec<u32> = self
            .positions
            .iter()
            .enumerate()
            .map(|(k, p)| {
                *rangs.entry(cube(p)).or_insert_with(|| {
                    gardes.push(k);
                    gardes.len() as u32 - 1
                })
            })
            .collect();
        let mut vus: HashSet<[u32; 3]> = HashSet::default();
        let triangles = self.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| nouveaux[i as usize]));
        let indices: Vec<u32> = triangles
            .filter(|&[a, b, c]| {
                let mut trie = [a, b, c];
                trie.sort_unstable();
                a != b && b != c && c != a && vus.insert(trie)
            })
            .flatten()
            .collect();
        if indices.is_empty() {
            return self.maillage();
        }
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(
                Mesh::ATTRIBUTE_POSITION,
                gardes.iter().map(|&k| self.positions[k]).collect::<Vec<_>>(),
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 0.0, 1.0]; gardes.len()])
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, gardes.iter().map(|&k| [k as f32, 0.0]).collect::<Vec<_>>())
            .with_inserted_attribute(
                Mesh::ATTRIBUTE_COLOR,
                gardes.iter().map(|&k| self.couleurs[k]).collect::<Vec<_>>(),
            )
            .with_inserted_indices(Indices::U32(indices))
    }

    /// Texture d'animation : une ligne par image, un texel par sommet.
    pub(crate) fn texture(&self) -> Image {
        Image::new(
            Extent3d { width: self.sommets, height: self.images, depth_or_array_layers: 1 },
            TextureDimension::D2,
            self.texels.clone(),
            TextureFormat::Rgba32Float,
            RenderAssetUsages::RENDER_WORLD,
        )
    }
}

/// Graine du zombie de numéro court `n` : sa variante, sa teinte, sa taille, sa phase ; la même debout et à terre.
fn graine(n: u16) -> u32 {
    u32::from(n).wrapping_mul(2_654_435_761) >> 12
}

fn taille(graine: u32) -> Vec3 {
    Vec3::splat(0.92 + (graine % 17) as f32 * 0.011)
}

/// Un zombie qui va à `vitesse` (m/s) est à l'arrêt.
pub fn a_l_arret(vitesse: f32) -> bool {
    vitesse <= MARCHE
}

/// Animation d'un zombie.
fn animation(p: &PoseZombie) -> Animation {
    if p.mur {
        Animation::Griffe
    } else if p.vitesse > COURSE {
        Animation::Course
    } else if !a_l_arret(p.vitesse) {
        Animation::Marche
    } else if !p.chasse {
        Animation::Attente
    } else if p.n.is_multiple_of(2) {
        // Arrêté en chasse : il est sur sa proie. Les uns frappent, les autres agrippent.
        Animation::Coup
    } else {
        Animation::Agrippe
    }
}

/// Valeur du `MeshTag` : image (16 bits bas), teinte (8 bits), teinte active (bit 24).
pub fn etiquette(image: u32, graine: u32) -> u32 {
    (image & 0xffff) | (graine.wrapping_mul(97) % 256) << 16 | 1 << 24
}

/// Un zombie à poser, d'après `dessiner` : numéro court, pieds dans le repère du
/// rendu, cap (rad), vitesse (m/s), en chasse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PoseZombie {
    pub n: u16,
    pub pieds: Vec3,
    pub cap: f32,
    pub vitesse: f32,
    pub chasse: bool,
    /// Contre un mur, ou en train d'y monter.
    pub mur: bool,
    /// Dans une case en feu.
    pub feu: bool,
}

/// Un corps à poser : son identifiant, ses pieds dans le repère du rendu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PoseCorps {
    pub id: u64,
    pub pieds: Vec3,
}

/// Un corps d'un tas (A-16, module `tas`) : ses pieds dans le repère du rendu, cap, graine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PoseTas {
    pub pieds: Vec3,
    pub cap: f32,
    pub graine: u32,
}

/// Zombies et corps à poser à cette image (vides sur la carte ou sans modèles).
#[derive(Resource, Default)]
pub(crate) struct PosesZombies {
    pub zombies: Vec<PoseZombie>,
    pub tas: Tas,
    pub corps: Vec<PoseCorps>,
}

impl PosesZombies {
    /// Rien à poser, au début d'une image.
    pub(crate) fn vider(&mut self) {
        self.zombies.clear();
        self.corps.clear();
        let Tas { faits, montres, neufs, .. } = &mut self.tas;
        // Cachés à l'image d'avant : à reposer s'ils se montrent.
        *faits = faits.filter(|_| *montres);
        (*montres, *neufs) = (false, false);
    }
}

/// Corps des tas tenus par le serveur, générés par `tas` : ils ne bougent pas, on ne les refait que de temps en temps.
#[derive(Default)]
pub(crate) struct Tas {
    poses: Vec<PoseTas>,
    /// Quand (s) et pour quelle origine du rendu.
    faits: Option<(f32, TileId)>,
    /// Ils se montrent à cette image ; ils viennent d'être refaits.
    montres: bool,
    neufs: bool,
}

impl Tas {
    /// Les montre à cette image : refaits par `faire` s'ils ont plus de [`PERIODE_TAS`] s, ou si l'origine du rendu a changé.
    pub(crate) fn montrer(&mut self, maintenant: f32, origine: TileId, faire: impl FnOnce() -> Vec<PoseTas>) {
        self.montres = true;
        let recents = |(quand, pour)| pour == origine && (0.0..PERIODE_TAS).contains(&(maintenant - quand));
        if !self.faits.is_some_and(recents) {
            (self.poses, self.faits, self.neufs) = (faire(), Some((maintenant, origine)), true);
        }
    }
}

/// Un corps au sol : où il est mort, comment il est tombé, heure locale de sa chute (s),
/// graine ; son entité, une fois posé.
struct Corps {
    id: u64,
    pos: Pos,
    chute: Chute,
    depuis: f32,
    graine: u32,
    e: Option<Entity>,
}

/// Un niveau d'une variante : maillage, matériau, animation.
type Niveau = (Handle<Mesh>, Handle<MatFoule>, Vat);

/// Une variante prête : [près, loin].
struct Variante {
    niveaux: [Niveau; 2],
}

#[derive(Resource, Default)]
pub(crate) struct FouleRes {
    demande: bool,
    /// Fichiers reçus, par nom.
    recus: HashMap<String, Option<Vat>>,
    variantes: Vec<Variante>,
    en_feu: Option<Variante>,
    /// Entités posées, par numéro court ; entités cachées, prêtes à resservir.
    vus: HashMap<u16, Entity>,
    libres: Vec<Entity>,
    /// Entités des corps des tas : la k-ième pose prend la k-ième entité.
    tas: Vec<Entity>,
    /// Corps, du plus ancien au plus récent (identifiants consécutifs) ; entités à retirer.
    corps: VecDeque<Corps>,
    prochain_corps: u64,
    /// Zombies qu'un souffle vient de prendre.
    pris: Vec<Pris>,
    retires: Vec<Entity>,
    /// Tick du dernier état d'unités dont les tirs ont été lus.
    tick_tirs: u64,
}

impl FouleRes {
    /// Les modèles sont-ils prêts ?
    pub(crate) fn prete(&self) -> bool {
        !self.variantes.is_empty()
    }

    /// Corps au sol : identifiant, et où il est mort, comme le serveur le compte.
    pub(crate) fn corps(&self) -> impl Iterator<Item = (u64, Pos)> + '_ {
        self.corps.iter().map(|c| (c.id, c.pos))
    }

    /// Les mêmes, là où leur chute les a portés à l'instant `t` (s) : identifiant, position, hauteur au-dessus du sol (m).
    pub(crate) fn tombes(&self, t: f32) -> impl Iterator<Item = (u64, Pos, f32)> + '_ {
        self.corps.iter().map(move |c| {
            let e = c.chute.ecart(t - c.depuis);
            (c.id, c.pos.offset([e.x, e.y]), e.z)
        })
    }

    /// Graine d'un corps dont on n'a pas vu le zombie.
    fn graine_suivante(&self) -> u32 {
        graine(self.prochain_corps as u16)
    }

    /// Ajoute un corps ; au-delà de [`MAX_CORPS`], le plus ancien part.
    fn tomber(&mut self, pos: Pos, graine: u32, chute: Chute, depuis: f32) {
        let id = self.prochain_corps;
        self.prochain_corps += 1;
        self.corps.push_back(Corps { id, pos, chute, depuis, graine, e: None });
        while self.corps.len() > MAX_CORPS {
            if let Some(Corps { e: Some(e), .. }) = self.corps.pop_front() {
                self.retires.push(e);
            }
        }
    }
}

/// Requête d'un fichier : son rang dans [`noms`].
#[derive(Clone, Copy)]
struct ReqFoule(usize);

/// Marque des entités de la foule.
#[derive(Component)]
pub(crate) struct Zombie3d;

pub struct FoulePlugin;

impl Plugin for FoulePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FouleRes>()
            .init_resource::<PosesZombies>()
            .insert_non_send(Requetes::<ReqFoule>::new())
            // Avant la caméra : la vue et les poses de l'image d'avant ont encore la même origine.
            .add_systems(Update, (charger, abattus.before(EtapeImage::Camera)));
    }
}

fn noms() -> impl Iterator<Item = String> {
    VARIANTES.iter().chain([&EN_FEU]).flat_map(|v| [format!("zombie_{v}"), format!("zombie_{v}_loin")])
}

fn charger(
    donnees: Res<DonneesRes>,
    requetes: NonSend<Requetes<ReqFoule>>,
    mut f: ResMut<FouleRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatFoule>>,
) {
    if !f.demande
        && let Some(p) = &donnees.0.publications
    {
        for (k, nom) in noms().enumerate() {
            requetes.get_en_file(ReqFoule(k), &p.url_assets(&format!("modeles/{nom}.vat")));
        }
        f.demande = true;
    }
    let mut nouveaux = false;
    for (ReqFoule(k), r) in requetes.drain() {
        let Some(nom) = noms().nth(k) else { continue };
        let vat = r.map_err(|e| format!("{e:?}")).and_then(|rep| Vat::lire(&rep.octets));
        if let Err(e) = &vat {
            warn!("modeles/{nom}.vat absent ou illisible ({e}) : variante ignorée");
        }
        f.recus.insert(nom, vat.ok());
        nouveaux = true;
    }
    // Tout reçu : les variantes complètes (près et loin) deviennent des maillages.
    if !nouveaux || f.recus.len() < 2 * (VARIANTES.len() + 1) {
        return;
    }
    let mut recus = std::mem::take(&mut f.recus);
    for v in VARIANTES.iter().chain([&EN_FEU]) {
        let (Some(Some(pres)), Some(Some(loin))) =
            (recus.remove(&format!("zombie_{v}")), recus.remove(&format!("zombie_{v}_loin")))
        else {
            continue;
        };
        let niveaux = [pres, loin].map(|vat| {
            let texture = images.add(vat.texture());
            let mat = mats.add(mat_foule(texture));
            (meshes.add(vat.maillage()), mat, vat)
        });
        if *v == EN_FEU {
            f.en_feu = Some(Variante { niveaux });
        } else {
            f.variantes.push(Variante { niveaux });
        }
    }
    info!("zombies : {} variantes en 3D{}", f.variantes.len(), if f.en_feu.is_some() { ", et en feu" } else { "" });
}

/// Tirs qui abattent et explosions, à chaque nouvel état d'unités : ceux qu'ils tuent tombent quand la balle ou le souffle
/// arrive (le serveur retire alors le zombie). `poses` : les zombies de l'image d'avant, où les morts sont encore debout.
fn abattus(
    state: Res<StateRes>,
    temps: Res<Time>,
    vue: Res<VueRes>,
    poses: Res<PosesZombies>,
    mut f: ResMut<FouleRes>,
) {
    let (s, tick, t) = (&state.0, state.0.tick_unites, temps.elapsed_secs());
    let Some(v) = vue.0.as_ref().filter(|_| f.prete()) else { return };
    if tick != f.tick_tirs {
        let avant = std::mem::replace(&mut f.tick_tirs, tick);
        let debout = (v, &*poses.zombies);
        for (x, _) in s.explosions.iter().filter(|(_, recu)| *recu > avant) {
            f.souffler((x.pos, f32::from(x.rayon)), debout, t);
        }
        for (tir, recu) in &s.tirs {
            let Some(c) = &s.catalogue else { break };
            let arrivee = recu + crate::state::ticks_de_vol(c, tir);
            if arrivee <= avant || arrivee > tick {
                continue;
            }
            let (arme, rayon) = (c.armes().get(usize::from(tir.arme)), crate::state::rayon_tir(c, tir));
            // Les obus d'artillerie, eux, sont des explosions.
            if rayon > 0.0 && arme.is_some_and(|a| a.indirect.is_none()) {
                f.souffler((tir.vers(), rayon), debout, t);
            } else if tir.abat {
                f.abattre(arme, (tir.de, tir.vers()), debout, t);
            }
        }
    }
    f.jeter(s, t);
}

/// Une entité de la foule : place, visibilité, image de l'animation, modèle.
type Piece = (
    &'static mut Transform,
    &'static mut Visibility,
    &'static mut MeshTag,
    &'static mut Mesh3d,
    &'static mut MeshMaterial3d<MatFoule>,
);

/// Les entités de la foule : celles qui existent prennent leur place de cette image, les autres naissent.
#[derive(SystemParam)]
pub(crate) struct Figurants<'w, 's> {
    commands: Commands<'w, 's>,
    pieces: Query<'w, 's, Piece, (With<Zombie3d>, Without<Camera3d>)>,
}

/// Un zombie, debout ou à terre, à cette image : son modèle, son étiquette ([`etiquette`]), sa place.
struct Vu<'a> {
    niveau: &'a Niveau,
    etiquette: u32,
    place: Transform,
}

impl Figurants<'_, '_> {
    /// Montre `v` sur l'entité `e`, ou sur une neuve ; rend celle qui le montre.
    fn montrer(&mut self, e: Option<Entity>, v: Vu) -> Entity {
        let (mesh, mat, _) = v.niveau;
        let Some(e) = e else {
            let modele = (Mesh3d(mesh.clone()), MeshMaterial3d(mat.clone()), MeshTag::new(v.etiquette));
            return self.commands.spawn((modele, v.place, Visibility::Inherited, Zombie3d)).id();
        };
        if let Ok((mut place, mut vis, mut tag, mut m3, mut mm)) = self.pieces.get_mut(e) {
            // Rien n'est écrit pour rien : ce qui n'a pas changé n'est pas renvoyé au rendu.
            place.set_if_neq(v.place);
            tag.set_if_neq(MeshTag::new(v.etiquette));
            vis.set_if_neq(Visibility::Inherited);
            if m3.0 != *mesh {
                m3.0 = mesh.clone();
                mm.0 = mat.clone();
            }
        }
        e
    }

    fn cacher(&mut self, e: Entity) {
        if let Ok((_, mut vis, ..)) = self.pieces.get_mut(e) {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
}

impl Variante {
    /// Son modèle vu de la `camera`.
    fn niveau(&self, pieds: Vec3, camera: Vec3) -> &Niveau {
        &self.niveaux[usize::from(pieds.distance(camera) > LOIN * crate::options::part_des_modeles())]
    }
}

/// Pose les zombies de [`PosesZombies`] (après `dessiner`, dans `app`) : un pool
/// d'entités, rendues invisibles quand leur zombie quitte la vue.
pub(crate) fn poser(
    poses: Res<PosesZombies>,
    temps: Res<Time>,
    cameras: Query<&Transform, (With<Camera3d>, With<CameraPrincipale>)>,
    mut f: ResMut<FouleRes>,
    mut figurants: Figurants,
) {
    if !f.prete() {
        return;
    }
    let f = &mut *f;
    let camera = cameras.single().map_or(Vec3::ZERO, |t| t.translation);
    let t = temps.elapsed_secs();
    for e in f.retires.drain(..) {
        figurants.commands.entity(e).despawn();
    }
    f.debout(&poses.zombies, camera, t, &mut figurants);
    f.a_terre(&poses.corps, camera, t, &mut figurants);
    f.en_tas(&poses.tas, camera, &mut figurants);
}

impl FouleRes {
    /// Les zombies en vie. Ceux qui sortent de la vue sont cachés et rendus au pool.
    fn debout(&mut self, zombies: &[PoseZombie], camera: Vec3, t: f32, figurants: &mut Figurants) {
        let mut presents = vec![false; usize::from(u16::MAX) + 1];
        zombies.iter().for_each(|p| presents[usize::from(p.n)] = true);
        let FouleRes { vus, libres, variantes, en_feu, .. } = self;
        vus.retain(|n, e| {
            let garde = presents[usize::from(*n)];
            if !garde {
                figurants.cacher(*e);
                libres.push(*e);
            }
            garde
        });
        for p in zombies {
            let graine = graine(p.n);
            let variante = match en_feu {
                Some(v) if p.feu => v,
                _ => &variantes[graine as usize % variantes.len()],
            };
            let niveau = variante.niveau(p.pieds, camera);
            let rythme = 0.85 + (graine % 7) as f32 * 0.05;
            let image = niveau.2.image(animation(p), t * rythme + f32::from(p.n) * 0.377, false);
            let place = Transform::from_translation(p.pieds)
                .with_rotation(Quat::from_rotation_z(p.cap))
                .with_scale(taille(graine));
            let vu = Vu { niveau, etiquette: etiquette(image, graine), place };
            match vus.entry(p.n) {
                Entry::Occupied(e) => {
                    figurants.montrer(Some(*e.get()), vu);
                }
                Entry::Vacant(e) => {
                    e.insert(figurants.montrer(libres.pop(), vu));
                }
            }
        }
        let trop = libres.len().saturating_sub(RESERVE.max(vus.len())).min(RENDUES);
        for e in libres.drain(libres.len() - trop..) {
            figurants.commands.entity(e).despawn();
        }
    }

    /// Les corps : la chute (animation de mort), puis la dernière image ; cachés sur la carte.
    fn a_terre(&mut self, poses: &[PoseCorps], camera: Vec3, t: f32, figurants: &mut Figurants) {
        let premier = self.corps.front().map_or(0, |c| c.id);
        let mut montres = vec![false; self.corps.len()];
        for p in poses {
            let rang = p.id.checked_sub(premier).map(|k| k as usize);
            let Some(k) = rang.filter(|&k| k < montres.len()) else { continue };
            montres[k] = true;
            let c = &mut self.corps[k];
            let niveau = self.variantes[c.graine as usize % self.variantes.len()].niveau(p.pieds, camera);
            let age = t - c.depuis;
            let image = niveau.2.image(Animation::Mort, age * c.chute.rythme, true);
            let (rotation, pieds) = c.chute.pose(age);
            let place =
                Transform::from_translation(p.pieds + pieds).with_rotation(rotation).with_scale(taille(c.graine));
            c.e = Some(figurants.montrer(c.e, Vu { niveau, etiquette: etiquette(image, c.graine), place }));
        }
        let caches = self.corps.iter().zip(montres).filter(|(_, montre)| !montre).filter_map(|(c, _)| c.e);
        caches.for_each(|e| figurants.cacher(e));
    }

    /// Les tas : la dernière image de la mort, sans animation ; les entités en trop sont cachées.
    fn en_tas(&mut self, tas: &Tas, camera: Vec3, figurants: &mut Figurants) {
        if tas.montres && !tas.neufs {
            return;
        }
        let poses = if tas.montres { &tas.poses[..] } else { &[] };
        for (k, p) in poses.iter().enumerate() {
            let niveau = self.variantes[p.graine as usize % self.variantes.len()].niveau(p.pieds, camera);
            let image = niveau.2.image(Animation::Mort, 60.0, true);
            let place = Transform::from_translation(p.pieds).with_rotation(Quat::from_rotation_z(p.cap));
            let vu = Vu { niveau, etiquette: etiquette(image, p.graine), place };
            let e = figurants.montrer(self.tas.get(k).copied(), vu);
            if k == self.tas.len() {
                self.tas.push(e);
            }
        }
        for &e in self.tas.iter().skip(poses.len()) {
            figurants.cacher(e);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use beta1_common::protocol::{Ecarts, ExplosionVue, ServerMessage};

    use super::*;
    use crate::app::Viser;
    use crate::app::essai::{Banc, catalogue, dans_un_fil};
    use crate::commandement::tests::BREST;
    use crate::lancement::{Lancement, Mode};

    /// Fichier `.vat` minimal : un triangle, `nf` images, deux animations.
    pub(crate) fn fichier(nf: u32) -> Vec<u8> {
        let mut b = b"P24V".to_vec();
        for x in [3u32, 3, nf, 2] {
            b.extend(x.to_le_bytes());
        }
        for (d, n, ips) in [(0u32, 2u32, 10.0f32), (2, nf - 2, 15.0)] {
            b.extend(d.to_le_bytes());
            b.extend(n.to_le_bytes());
            b.extend(ips.to_le_bytes());
        }
        for _ in 0..3 {
            for c in [0.5f32, 0.4, 0.3, 1.0] {
                b.extend(c.to_le_bytes());
            }
        }
        for i in [0u32, 1, 2] {
            b.extend(i.to_le_bytes());
        }
        for k in 0..nf * 3 {
            for c in [k as f32, 0.0, 1.0, 0.0] {
                b.extend(c.to_le_bytes());
            }
        }
        b
    }

    #[test]
    fn de_loin_les_sommets_voisins_se_confondent() {
        // Deux triangles qui se touchent, dont l'un tient dans un seul cube.
        let mut v = Vat::lire(&fichier(6)).unwrap();
        v.positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.01, 0.01, 0.0], [0.02, 0.0, 0.01]];
        v.couleurs = vec![[1.0; 4]; 5];
        v.indices = vec![0, 1, 2, 0, 3, 4, 3, 1, 2];
        let m = v.maillage_reduit(0.1);
        assert_eq!((m.count_vertices(), m.indices().map(Indices::len)), (3, Some(3)));
        // Un sommet gardé lit toujours sa colonne de la texture d'animation.
        let Some(bevy::mesh::VertexAttributeValues::Float32x2(uv)) = m.attribute(Mesh::ATTRIBUTE_UV_0) else {
            panic!()
        };
        assert_eq!(uv, &[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]);
        // Tout dans un cube : il resterait un point, on garde le maillage entier.
        assert_eq!(v.maillage_reduit(10.0).count_vertices(), 5);
    }

    #[test]
    fn lit_un_fichier_et_choisit_les_images() {
        let v = Vat::lire(&fichier(6)).unwrap();
        assert_eq!((v.sommets, v.images, v.indices.len()), (3, 6, 3));
        assert_eq!(v.positions[1], [1.0, 0.0, 1.0]);
        // Attente : 2 images à 10 par seconde, en boucle ; marche : à partir de l'image 2.
        assert_eq!(v.image(Animation::Attente, 0.25, false), 0);
        assert_eq!(v.image(Animation::Attente, 0.15, false), 1);
        assert_eq!(v.image(Animation::Marche, 0.0, false), 2);
        assert_eq!(v.image(Animation::Marche, 100.0, true), 5);
        // Animation absente du fichier : première image.
        assert_eq!(v.image(Animation::Mort, 1.0, true), 0);
    }

    #[test]
    fn refuse_les_fichiers_invalides() {
        let bon = fichier(6);
        assert!(Vat::lire(&bon[..bon.len() - 1]).is_err(), "tronqué");
        let mut x = bon.clone();
        x[0] = b'Q';
        assert!(Vat::lire(&x).is_err(), "signature");
        let mut x = bon.clone();
        // Indice 2 → 7 : hors des sommets.
        let p = 20 + 24 + 48 + 8;
        x[p..p + 4].copy_from_slice(&7u32.to_le_bytes());
        assert!(Vat::lire(&x).is_err(), "indice");
        let mut x = bon.clone();
        // Marche : 4 images à partir de 2 → 5 à partir de 2 dépasse les 6.
        x[20 + 16..20 + 20].copy_from_slice(&5u32.to_le_bytes());
        assert!(Vat::lire(&x).is_err(), "animation");
        let mut x = bon;
        let fin = x.len();
        x[fin - 4..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Vat::lire(&x).is_err(), "réel");
        assert!(Vat::lire(&[]).is_err());
    }

    #[test]
    fn animation_selon_la_vitesse() {
        let p = |n, vitesse, chasse, mur| {
            animation(&PoseZombie { n, pieds: Vec3::ZERO, cap: 0.0, vitesse, chasse, mur, feu: false })
        };
        assert_eq!(p(1, 0.0, false, false), Animation::Attente);
        assert_eq!([1, 2].map(|n| p(n, 0.0, true, false)), [Animation::Agrippe, Animation::Coup]);
        assert_eq!(p(1, 0.8, true, false), Animation::Marche);
        assert_eq!(p(1, 3.0, false, false), Animation::Course);
        assert_eq!([0.0, 3.0].map(|v| p(1, v, true, true)), [Animation::Griffe; 2]);
        assert_eq!(etiquette(70_000, 1) & 0xffff, 70_000 & 0xffff);
        assert_ne!(etiquette(3, 1) >> 24, 0);
    }

    fn variante() -> Variante {
        let niveau = || (Handle::default(), Handle::default(), Vat::lire(&fichier(6)).unwrap());
        Variante { niveaux: [niveau(), niveau()] }
    }

    /// La caméra saute au loin à l'image même où arrive l'explosion : l'origine du rendu se recale, et celui qu'elle tue
    /// tombe pourtant où il était.
    #[test]
    fn un_saut_de_camera_ne_perd_pas_les_morts() {
        dans_un_fil(|| {
            let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
            b.ouvrir(&catalogue());
            let (ou, tick) = (BREST.offset([30.0, 0.0]), 1002);
            let w = b.app.world_mut();
            w.resource_mut::<FouleRes>().variantes = vec![variante()];
            let pieds = Vec2::from(w.resource::<VueRes>().0.as_ref().unwrap().monde(ou)).extend(0.0);
            let debout = PoseZombie { n: 3, pieds, cap: 0.0, vitesse: 0.0, chasse: false, mur: false, feu: false };
            w.resource_mut::<PosesZombies>().zombies = vec![debout];
            w.write_message(Viser::centre(BREST.offset([12_000.0, 0.0])));
            b.envoyer(&ServerMessage::Unites {
                tick,
                unites: Ecarts::default(),
                aeronefs: Ecarts::default(),
                navires: Ecarts::default(),
                trains: Ecarts::default(),
                tirs: vec![],
                explosions: vec![ExplosionVue { pos: ou, rayon: 10, incendiaire: false }],
                munitions: vec![],
                plateformes: vec![],
                batiments: None,
            });
            b.images(1, "une explosion, et la caméra saute");
            let origine = b.monde().resource::<VueRes>().0.as_ref().unwrap().origine;
            assert_ne!(origine, BREST.tile, "l'origine s'est recalée");
            let morts: Vec<Pos> = b.monde().resource::<FouleRes>().corps().map(|(_, p)| p).collect();
            assert!(matches!(morts[..], [p] if p.distance(ou) < 0.1), "{morts:?}");
        });
    }

    #[test]
    fn une_horde_passee_rend_ses_entites() {
        let mut w = World::new();
        w.init_resource::<Time>();
        w.init_resource::<PosesZombies>();
        w.insert_resource(FouleRes { variantes: vec![variante()], ..default() });
        // Entités posées, une image après en avoir montré `n`.
        let mut montrer = |n: usize| {
            let zombie =
                |n| PoseZombie { n, pieds: Vec3::ZERO, cap: 0.0, vitesse: 0.0, chasse: false, mur: false, feu: false };
            w.resource_mut::<PosesZombies>().zombies = (0..n as u16).map(zombie).collect();
            w.run_system_once(poser).unwrap();
            w.query_filtered::<(), With<Zombie3d>>().iter(&w).count()
        };
        let horde = RESERVE + 10 * RENDUES;
        assert_eq!(montrer(horde), horde);
        assert_eq!(montrer(0), horde - RENDUES, "peu à la fois");
        for _ in 0..20 {
            montrer(0);
        }
        assert_eq!(montrer(0), RESERVE);
        assert_eq!(montrer(200), RESERVE, "ceux qui reviennent reprennent la réserve");
    }

    #[test]
    fn les_tas_se_refont_de_temps_en_temps() {
        let (ici, ailleurs) = (TileId { ix: 146, iy: 6837 }, TileId { ix: 150, iy: 6837 });
        let mut p = PosesZombies::default();
        // Refaits à une image de l'heure `t` ?
        let mut image = |t: f32, origine: Option<TileId>| {
            p.vider();
            if let Some(o) = origine {
                p.tas.montrer(t, o, || vec![PoseTas { pieds: Vec3::ZERO, cap: 0.0, graine: 0 }]);
            }
            (p.tas.montres, p.tas.neufs)
        };
        assert_eq!(image(1.0, Some(ici)), (true, true));
        assert_eq!(image(1.1, Some(ici)), (true, false), "ils n'ont pas bougé");
        assert_eq!(image(1.15, Some(ailleurs)), (true, true), "leurs places changent avec l'origine");
        assert_eq!(image(1.2, Some(ailleurs)), (true, false));
        assert_eq!(image(1.5, Some(ailleurs)), (true, true));
        assert_eq!(image(1.55, None), (false, false), "sur la carte");
        assert_eq!(image(1.6, Some(ailleurs)), (true, true), "cachés, ils sont à reposer");
    }

    #[test]
    fn corps_bornes_les_plus_anciens_partent() {
        let mut f = FouleRes::default();
        let p = Pos { tile: beta1_common::geo::TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };
        let chute = Chute { cap: 0.0, rythme: 1.0, elan: Vec2::X, vol: 0.0, tours: 0.0 };
        for k in 0..MAX_CORPS + 5 {
            f.tomber(p.offset([k as f32, 0.0]), 0, chute, 0.0);
        }
        f.corps[0].e = Some(Entity::PLACEHOLDER);
        f.tomber(p, 0, chute, 1.0);
        assert_eq!(f.corps.len(), MAX_CORPS);
        let ids: Vec<u64> = f.corps().map(|(id, _)| id).collect();
        assert_eq!((ids[0], *ids.last().unwrap()), (6, MAX_CORPS as u64 + 5));
        // Sa chute l'écarte d'où il est mort, ce que le serveur ne sait pas.
        let ((_, mort), (_, tombe, h)) = (f.corps().last().unwrap(), f.tombes(9.0).last().unwrap());
        assert!((mort.distance(tombe) - 1.0).abs() < 1e-3 && h == 0.0);
        // Le corps posé qui part laisse son entité à retirer.
        assert_eq!(f.retires, [Entity::PLACEHOLDER]);
    }

    /// Les vrais fichiers de la publication locale, s'ils sont là.
    #[test]
    fn lit_les_fichiers_de_la_publication_locale() {
        let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../data/generated/beta1-local-tiles/essai-utah/assets-local/modeles");
        if !d.exists() {
            return;
        }
        // Variantes d'une publication plus ancienne : absentes, ignorées comme en jeu.
        for nom in noms() {
            let Ok(o) = std::fs::read(d.join(format!("{nom}.vat"))) else { continue };
            let v = Vat::lire(&o).unwrap();
            assert!(v.animations.len() >= 5, "{nom}");
        }
    }
}
