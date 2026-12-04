//! Zombies en 3D (E-01) : personnages animés de P-26, à l'animation précalculée
//! dans une texture (VAT, « vertex animation texture »).
//!
//! Chaque fichier `modeles/zombie_<variante>[_loin].vat` de la publication
//! d'assets (beta1-assets, `blender/personnages.py`) contient un maillage, la
//! couleur de chaque sommet et, pour chaque image de chaque animation, la
//! position et la normale de chaque sommet. Le GPU lit la bonne ligne de la
//! texture (`foule.wesl`) : le CPU ne fait qu'écrire, par zombie, sa place et
//! le numéro de l'image (`MeshTag`). Analogie : au lieu de rejouer un squelette
//! pour chaque zombie (un calcul par instance), on lit un résultat déjà rendu
//! dans une table, comme une réponse en cache.
//!
//! Quatre variantes (tenues civiles), une teinte propre à chaque zombie, un
//! maillage réduit au-delà de [`LOIN`] ; animations : attente, marche, course,
//! coup, mort. Sur le relief seulement : sur la carte, les zombies restent des
//! points (`dessiner`). Fichier absent ou illisible : des points aussi.
//!
//! **Corps** : un tir qui abat (`TirVue::abat`) fait tomber un corps là où le
//! zombie a été touché, dos au tireur ; il reste au sol (affichage seulement, comme
//! le veut ASSETS.md), [`MAX_CORPS`] au plus, les plus anciens retirés.

use std::collections::VecDeque;

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, MeshTag, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use beta1_common::geo::Pos;

use crate::app::{CameraPrincipale, DonneesRes, StateRes};
use crate::rendu::{FouleExt, MatFoule, MatSilhouetteFoule, SilhouetteFouleExt};
use crate::reseau::Requetes;

/// Variantes de zombie (tenues), dans l'ordre des fichiers.
pub const VARIANTES: [&str; 4] = ["casual", "worker", "farmer", "adv"];
/// Au-delà de cette distance de la caméra (m), le maillage réduit.
pub const LOIN: f32 = 110.0;
/// Corps au sol au plus.
pub const MAX_CORPS: usize = 400;
/// Vitesses (m/s) au-delà desquelles un zombie marche, puis court.
const MARCHE: f32 = 0.2;
/// Silhouette (C-06) : un obstacle compte s'il est à plus de cette distance (m)
/// devant le pixel du zombie (plus que son épaisseur).
const MARGE_SILHOUETTE: f32 = 0.8;
/// Silhouette (C-06) : seulement pour un zombie qui fait au moins ce nombre de pixels de
/// haut à l'écran (plus petit, sa silhouette ne se distingue pas)…
const PIXELS_SILHOUETTE: f32 = 8.0;
/// … et pour les plus proches de la caméra, ce nombre au plus : chaque silhouette est un
/// objet transparent, trié et dessiné seul (11 400 à Brest : 18 ms de GPU par image).
const SILHOUETTES: usize = 1000;
/// Hauteur d'un zombie (m), pour sa taille à l'écran.
const HAUTEUR_ZOMBIE: f32 = 1.8;
const COURSE: f32 = 1.6;

/// Animations des zombies, dans l'ordre des fichiers (`ZA` de `personnages.py`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Animation {
    Attente = 0,
    Marche = 1,
    Course = 2,
    Coup = 3,
    Mort = 4,
}

/// Distance de la caméra (m) jusqu'à laquelle un zombie a sa silhouette : il y fait au moins
/// [`PIXELS_SILHOUETTE`] de haut dans une fenêtre de `hauteur` pixels, et il est parmi les
/// [`SILHOUETTES`] plus proches (`distances` : celles des zombies posés, dans le désordre ;
/// réordonnées).
pub fn portee_silhouettes(distances: &mut [f32], hauteur: f32) -> f32 {
    let taille = HAUTEUR_ZOMBIE * hauteur / (2.0 * (crate::vue::FOV / 2.0).tan() * PIXELS_SILHOUETTE);
    if distances.len() <= SILHOUETTES {
        return taille;
    }
    let (_, n, _) = distances.select_nth_unstable_by(SILHOUETTES - 1, f32::total_cmp);
    taille.min(*n)
}

/// Bornes du format : un fichier qui les dépasse est refusé (il vient du réseau).
const MAX_SOMMETS: u32 = 8192;
const MAX_INDICES: u32 = 3 * 65_536;
const MAX_IMAGES: u32 = 4096;
const MAX_ANIMATIONS: u32 = 16;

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
    /// image reste (mort). Animation absente : la première image.
    pub fn image(&self, a: Animation, t: f32, fige: bool) -> u32 {
        let Some(&(d, n, ips)) = self.animations.get(a as usize) else { return 0 };
        let k = (t.max(0.0) * ips) as u32;
        d + if fige { k.min(n - 1) } else { k % n }
    }

    /// Maillage : positions de la première image (pour la boîte englobante), numéro du
    /// sommet dans l'uv (colonne de la texture), couleurs.
    fn maillage(&self) -> Mesh {
        let n = self.positions.len();
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0f32]; n])
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, (0..n).map(|k| [k as f32, 0.0]).collect::<Vec<_>>())
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.couleurs.clone())
            .with_inserted_indices(Indices::U32(self.indices.clone()))
    }

    /// Texture d'animation : une ligne par image, un texel par sommet.
    fn texture(&self) -> Image {
        Image::new(
            Extent3d { width: self.sommets, height: self.images, depth_or_array_layers: 1 },
            TextureDimension::D2,
            self.texels.clone(),
            TextureFormat::Rgba32Float,
            RenderAssetUsages::RENDER_WORLD,
        )
    }
}

/// Animation d'un zombie d'après sa vitesse et son état.
pub fn animation(vitesse: f32, chasse: bool) -> Animation {
    if vitesse > COURSE {
        Animation::Course
    } else if vitesse > MARCHE {
        Animation::Marche
    } else if chasse {
        // Arrêté en chasse : il frappe sa proie.
        Animation::Coup
    } else {
        Animation::Attente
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
    /// Corps des tas tenus par le serveur, générés par `tas`.
    pub tas: Vec<PoseTas>,
    pub corps: Vec<PoseCorps>,
}

/// Un corps au sol : où, cap de sa chute (rad), heure locale de sa chute (s),
/// graine ; son entité, une fois posé.
struct Corps {
    id: u64,
    pos: Pos,
    cap: f32,
    depuis: f32,
    graine: u32,
    e: Option<Entity>,
}

/// Un niveau d'une variante : maillage, matériau, animation, matériau de la silhouette (C-06).
type Niveau = (Handle<Mesh>, Handle<MatFoule>, Vat, Handle<MatSilhouetteFoule>);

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
    /// Entités posées, par numéro court ; entités cachées, prêtes à resservir.
    vus: HashMap<u16, Entity>,
    libres: Vec<Entity>,
    /// Entités des corps des tas : la k-ième pose prend la k-ième entité.
    tas: Vec<Entity>,
    /// Silhouette (fille) de chaque entité du pool.
    silhouettes: HashMap<Entity, Entity>,
    /// Corps, du plus ancien au plus récent (identifiants consécutifs) ; entités à retirer.
    corps: VecDeque<Corps>,
    prochain_corps: u64,
    retires: Vec<Entity>,
    /// Tick du dernier état d'unités dont les tirs ont été lus.
    tick_tirs: u64,
}

impl FouleRes {
    /// Les modèles sont-ils prêts ?
    pub(crate) fn prete(&self) -> bool {
        !self.variantes.is_empty()
    }

    /// Corps au sol : identifiant et position.
    pub(crate) fn corps(&self) -> impl Iterator<Item = (u64, Pos)> + '_ {
        self.corps.iter().map(|c| (c.id, c.pos))
    }

    /// Ajoute un corps ; au-delà de [`MAX_CORPS`], le plus ancien part.
    fn tomber(&mut self, pos: Pos, cap: f32, depuis: f32) {
        let id = self.prochain_corps;
        self.prochain_corps += 1;
        let graine = (id as u32).wrapping_mul(2_654_435_761) >> 12;
        self.corps.push_back(Corps { id, pos, cap, depuis, graine, e: None });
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

/// Marque des silhouettes des zombies (C-06), filles de leur zombie.
#[derive(Component)]
pub(crate) struct SilhouetteZombie;

pub struct FoulePlugin;

impl Plugin for FoulePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FouleRes>()
            .init_resource::<PosesZombies>()
            .insert_non_send(Requetes::<ReqFoule>::new())
            .add_systems(Update, (charger, abattus));
    }
}

fn noms() -> impl Iterator<Item = String> {
    VARIANTES.iter().flat_map(|v| [format!("zombie_{v}"), format!("zombie_{v}_loin")])
}

fn charger(
    donnees: Res<DonneesRes>,
    requetes: NonSend<Requetes<ReqFoule>>,
    mut f: ResMut<FouleRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatFoule>>,
    mut silhouettes: ResMut<Assets<MatSilhouetteFoule>>,
) {
    if !f.demande
        && let Some(p) = &donnees.0.publications
    {
        for (k, nom) in noms().enumerate() {
            requetes.get_essentiel(ReqFoule(k), &p.url_assets(&format!("modeles/{nom}.vat")));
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
    if !nouveaux || f.recus.len() < 2 * VARIANTES.len() {
        return;
    }
    let mut recus = std::mem::take(&mut f.recus);
    for v in VARIANTES {
        let (Some(Some(pres)), Some(Some(loin))) =
            (recus.remove(&format!("zombie_{v}")), recus.remove(&format!("zombie_{v}_loin")))
        else {
            continue;
        };
        let niveaux = [pres, loin].map(|vat| {
            let texture = images.add(vat.texture());
            let mat = mats.add(MatFoule {
                base: StandardMaterial { perceptual_roughness: 0.95, reflectance: 0.15, cull_mode: None, ..default() },
                extension: FouleExt { vat: texture.clone() },
            });
            let silhouette = silhouettes.add(MatSilhouetteFoule {
                base: crate::rendu::base_silhouette(),
                extension: SilhouetteFouleExt {
                    vat: texture,
                    couleur: crate::rendu::couleur_silhouette(crate::interface::charte::ZOMBIE),
                    reglage: Vec4::new(MARGE_SILHOUETTE, 0.0, 0.0, 0.0),
                },
            });
            (meshes.add(vat.maillage()), mat, vat, silhouette)
        });
        f.variantes.push(Variante { niveaux });
    }
    info!("zombies : {} variantes en 3D", f.variantes.len());
}

/// Tirs qui abattent, à chaque nouvel état d'unités : un corps chacun.
fn abattus(state: Res<StateRes>, temps: Res<Time>, mut f: ResMut<FouleRes>) {
    let tick = state.0.tick_unites;
    if tick == f.tick_tirs || !f.prete() {
        return;
    }
    f.tick_tirs = tick;
    let t = temps.elapsed_secs();
    for (tir, recu) in &state.0.tirs {
        if *recu == tick && tir.abat {
            let vers = tir.vers();
            let d = tir.de.vector_to(vers);
            f.tomber(vers, d[1].atan2(d[0]), t);
        }
    }
}

/// Pose les zombies de [`PosesZombies`] (après `dessiner`, dans `app`) : un pool
/// d'entités, rendues invisibles quand leur zombie quitte la vue.
#[allow(clippy::type_complexity)]
pub(crate) fn poser(
    mut commands: Commands,
    poses: Res<PosesZombies>,
    temps: Res<Time>,
    (cameras, fenetres): (Query<&Transform, (With<Camera3d>, With<CameraPrincipale>)>, Query<&Window>),
    mut f: ResMut<FouleRes>,
    mut q: Query<
        (&mut Transform, &mut Visibility, &mut MeshTag, &mut Mesh3d, &mut MeshMaterial3d<MatFoule>),
        (With<Zombie3d>, Without<Camera3d>),
    >,
    mut qs: Query<
        (&mut MeshTag, &mut Mesh3d, &mut MeshMaterial3d<MatSilhouetteFoule>, &mut Visibility),
        (With<SilhouetteZombie>, Without<Zombie3d>),
    >,
) {
    let f = &mut *f;
    if f.variantes.is_empty() {
        return;
    }
    let camera = cameras.single().map_or(Vec3::ZERO, |t| t.translation);
    let t = temps.elapsed_secs();
    let mut distances: Vec<f32> = poses.zombies.iter().map(|p| p.pieds.distance(camera)).collect();
    let portee = portee_silhouettes(&mut distances, fenetres.single().map_or(720.0, |f| f.height()));
    // Sortis de la vue : cachés, rendus au pool.
    let presents: std::collections::HashSet<u16> = poses.zombies.iter().map(|p| p.n).collect();
    for e in f.retires.drain(..) {
        commands.entity(e).despawn();
    }
    let FouleRes { vus, libres, variantes, corps, silhouettes, tas, .. } = f;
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
    for p in &poses.zombies {
        // Graine du zombie : sa variante, sa teinte, sa taille, sa phase.
        let graine = u32::from(p.n).wrapping_mul(2_654_435_761) >> 12;
        let variante = &variantes[graine as usize % variantes.len()];
        let loin = usize::from(p.pieds.distance(camera) > LOIN);
        let (mesh, mat, vat, mat_silhouette) = &variante.niveaux[loin];
        let rythme = 0.85 + (graine % 7) as f32 * 0.05;
        let image = vat.image(animation(p.vitesse, p.chasse), t * rythme + f32::from(p.n) * 0.377, false);
        let transform = Transform::from_translation(p.pieds)
            .with_rotation(Quat::from_rotation_z(p.cap))
            .with_scale(Vec3::splat(0.92 + (graine % 17) as f32 * 0.011));
        let tag = etiquette(image, graine);
        let visible = if p.pieds.distance(camera) <= portee { Visibility::Inherited } else { Visibility::Hidden };
        let e = *vus.entry(p.n).or_insert_with(|| match libres.pop() {
            Some(e) => e,
            None => {
                let e = commands
                    .spawn((
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(mat.clone()),
                        MeshTag::new(tag),
                        transform,
                        Visibility::Inherited,
                        Zombie3d,
                    ))
                    .id();
                let s = commands
                    .spawn((
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(mat_silhouette.clone()),
                        MeshTag::new(tag),
                        Transform::IDENTITY,
                        visible,
                        SilhouetteZombie,
                        ChildOf(e),
                    ))
                    .id();
                silhouettes.insert(e, s);
                e
            }
        });
        if let Some(Ok((mut mt, mut m3, mut mm, mut vis))) = silhouettes.get(&e).map(|s| qs.get_mut(*s)) {
            if *vis != visible {
                *vis = visible;
            }
            mt.value = tag;
            if m3.0 != *mesh {
                m3.0 = mesh.clone();
                mm.0 = mat_silhouette.clone();
            }
        }
        // Entité créée à cette image : déjà à jour.
        let Ok((mut tr, mut vis, mut mt, mut m3, mut mm)) = q.get_mut(e) else { continue };
        *tr = transform;
        mt.value = tag;
        if *vis != Visibility::Inherited {
            *vis = Visibility::Inherited;
        }
        if m3.0 != *mesh {
            m3.0 = mesh.clone();
            mm.0 = mat.clone();
        }
    }
    // Corps : la chute (animation de mort), puis la dernière image ; cachés sur la carte.
    let premier = corps.front().map_or(0, |c| c.id);
    let mut poses_corps = vec![false; corps.len()];
    for p in &poses.corps {
        let Some(k) = p.id.checked_sub(premier).map(|k| k as usize).filter(|&k| k < corps.len()) else { continue };
        poses_corps[k] = true;
        let c = &mut corps[k];
        let variante = &variantes[c.graine as usize % variantes.len()];
        let (mesh, mat, vat, _) = &variante.niveaux[usize::from(p.pieds.distance(camera) > LOIN)];
        let tag = etiquette(vat.image(Animation::Mort, t - c.depuis, true), c.graine);
        let transform = Transform::from_translation(p.pieds).with_rotation(Quat::from_rotation_z(c.cap));
        match c.e.and_then(|e| q.get_mut(e).ok()) {
            Some((mut tr, mut vis, mut mt, mut m3, mut mm)) => {
                *tr = transform;
                mt.value = tag;
                if *vis != Visibility::Inherited {
                    *vis = Visibility::Inherited;
                }
                if m3.0 != *mesh {
                    m3.0 = mesh.clone();
                    mm.0 = mat.clone();
                }
            }
            None => {
                let e = commands.spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(mat.clone()),
                    MeshTag::new(tag),
                    transform,
                    Visibility::Inherited,
                    Zombie3d,
                ));
                c.e = Some(e.id());
            }
        }
    }
    // Tas : la dernière image de la mort, sans animation ; entités en trop cachées.
    for (k, p) in poses.tas.iter().enumerate() {
        let variante = &variantes[p.graine as usize % variantes.len()];
        let (mesh, mat, vat, _) = &variante.niveaux[usize::from(p.pieds.distance(camera) > LOIN)];
        let tag = etiquette(vat.image(Animation::Mort, 60.0, true), p.graine);
        let transform = Transform::from_translation(p.pieds).with_rotation(Quat::from_rotation_z(p.cap));
        match tas.get(k).and_then(|e| q.get_mut(*e).ok()) {
            Some((mut tr, mut vis, mut mt, mut m3, mut mm)) => {
                *tr = transform;
                mt.value = tag;
                if *vis != Visibility::Inherited {
                    *vis = Visibility::Inherited;
                }
                if m3.0 != *mesh {
                    m3.0 = mesh.clone();
                    mm.0 = mat.clone();
                }
            }
            None => {
                let e = commands
                    .spawn((
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(mat.clone()),
                        MeshTag::new(tag),
                        transform,
                        Visibility::Inherited,
                        Zombie3d,
                    ))
                    .id();
                tas.push(e);
            }
        }
    }
    for e in tas.iter().skip(poses.tas.len()) {
        if let Ok((_, mut vis, ..)) = q.get_mut(*e)
            && *vis != Visibility::Hidden
        {
            *vis = Visibility::Hidden;
        }
    }
    for (c, pose) in corps.iter().zip(poses_corps) {
        if !pose
            && let Some(Ok((_, mut vis, ..))) = c.e.map(|e| q.get_mut(e))
            && *vis != Visibility::Hidden
        {
            *vis = Visibility::Hidden;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fichier `.vat` minimal : un triangle, `nf` images, deux animations.
    fn fichier(nf: u32) -> Vec<u8> {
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
    fn silhouettes_des_zombies_assez_grands_et_proches() {
        // 1280 × 720 : un zombie de 1,8 m fait 8 pixels à 222 m de la caméra.
        let mut peu: Vec<f32> = vec![50.0, 300.0, 100.0];
        let p = portee_silhouettes(&mut peu, 720.0);
        assert!((p - 222.5).abs() < 0.5, "{p}");
        // Une foule : les 1000 plus proches seulement.
        let mut foule: Vec<f32> = (0..5000).rev().map(|k| k as f32 * 0.1).collect();
        assert_eq!(portee_silhouettes(&mut foule, 720.0), 99.9);
    }

    #[test]
    fn animation_selon_la_vitesse() {
        assert_eq!(animation(0.0, false), Animation::Attente);
        assert_eq!(animation(0.0, true), Animation::Coup);
        assert_eq!(animation(0.8, true), Animation::Marche);
        assert_eq!(animation(3.0, false), Animation::Course);
        assert_eq!(etiquette(70_000, 1) & 0xffff, 70_000 & 0xffff);
        assert_ne!(etiquette(3, 1) >> 24, 0);
    }

    #[test]
    fn corps_bornes_les_plus_anciens_partent() {
        let mut f = FouleRes::default();
        let p = Pos { tile: beta1_common::geo::TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };
        for k in 0..MAX_CORPS + 5 {
            f.tomber(p.offset([k as f32, 0.0]), 0.0, 0.0);
        }
        f.corps[0].e = Some(Entity::PLACEHOLDER);
        f.tomber(p, 0.0, 1.0);
        assert_eq!(f.corps.len(), MAX_CORPS);
        let ids: Vec<u64> = f.corps().map(|(id, _)| id).collect();
        assert_eq!((ids[0], *ids.last().unwrap()), (6, MAX_CORPS as u64 + 5));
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
        for nom in noms() {
            let v = Vat::lire(&std::fs::read(d.join(format!("{nom}.vat"))).unwrap()).unwrap();
            assert_eq!(v.animations.len(), 5, "{nom}");
        }
    }
}
