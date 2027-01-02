//! Aperçus 3D de l'interface (D-04) : un nœud [`Apercu`] montre le modèle d'un élément du jeu dans
//! une petite image, sur les cartes des panneaux ([`vignette`]) et dans l'encyclopédie
//! ([`grande_vue`]). Une vignette est immobile et tourne quand le curseur est sur elle ou sur la
//! carte qui la porte ; la grande vue tourne toujours, et chaque ligne d'une liste à choisir ([`tournante`]) aussi.
//!
//! Chaque image est rendue par un **studio** : une caméra, sa lumière et un modèle, sur un calque
//! que la caméra du monde ne voit pas. Trois studios suffisent, quel que soit le nombre
//! d'aperçus : la grande vue, la vignette survolée, et l'atelier, qui fait les autres une à une.
//! Un studio sans rien à montrer est éteint : il ne coûte rien. Analogie : les vignettes sont un
//! cache de rendus, qu'un seul travailleur remplit ; seul ce qu'on regarde est recalculé.
//!
//! La caméra tourne autour du modèle, pas l'inverse : le shader des bâtiments place leurs
//! salissures d'après la position dans l'entité et le monde.
//!
//! Le [`manege`] rend les listes : tous leurs modèles côte à côte dans une seule image, dont chaque ligne montre une case.
//! Une caméra et un rendu, quel qu'en soit le nombre.

use std::collections::HashMap;
use std::f32::consts::TAU;

use beta1_common::affichage::{Affichage, GenreModele};
use beta1_common::catalogue::{Catalogue, IdBombe, IdRessource};
use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::camera::visibility::RenderLayers;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::ecs::system::SystemParam;
use bevy::mesh::{Indices, MeshTag, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::ui::RelativeCursorPosition;

use crate::charte::TRAIT;
use crate::constructions::ModelesConstructions;
use crate::exemples;
use crate::fantassins::{self, FantassinsRes};
use crate::rendu::{MatDetail, MatFoule, MatModele, mat_modele};
use crate::terrain::Terrain;
use crate::vehicules::VehiculesRes;

mod manege;
use crate::state::StateRes;
pub(crate) use manege::tournante;

/// Largeur d'un aperçu, rapportée à sa hauteur.
const ASPECT: f32 = 1.6;
/// Hauteurs des images (px) : deux fois celles des nœuds, l'interface s'agrandit jusqu'à 150 %.
const HAUTEUR_VIGNETTE: u32 = 180;
const HAUTEUR_GRANDE: u32 = 600;

/// Champ vertical des caméras (rad).
const CHAMP: f32 = 0.42;
/// Azimut de la caméra au repos (rad, depuis l'avant du modèle) : de trois quarts, le nez à droite.
const REPOS: f32 = -0.62;
/// Vitesse de rotation (rad/s) : un tour en neuf secondes.
const VITESSE: f32 = 0.7;
/// Hauteur de la caméra au-dessus de l'horizon (rad) ; un objet plat (plateforme, filet) se voit
/// de plus haut.
const SITE: f32 = 0.36;
const SITE_PLAT: f32 = 0.75;
/// Un objet est plat si sa hauteur ne dépasse pas cette part de son plus grand côté.
const PLAT: f32 = 0.15;
/// Vide autour du modèle, en part de la distance de la caméra.
const MARGE: f32 = 1.06;

/// Images rendues à chaque passage d'une vignette à l'atelier.
const IMAGES: u32 = 4;
/// Passages d'une vignette, et le délai avant chacun (s) : au premier, la carte graphique peut
/// encore compiler un shader ou recevoir une texture, et le modèle manquer à l'image.
const PASSAGES: [f32; 4] = [0.0, 0.5, 2.0, 8.0];
/// Une carte refaite sous le curseur le perd le temps d'une image : la rotation continue (s).
const GRACE: f32 = 0.15;

/// Ce que montre un aperçu.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Sujet {
    /// Véhicule, aéronef, navire, arme ou munition : `modeles/vehicules/<nom>.p24v`.
    Vehicule(String),
    /// Personnage animé : `modeles/<nom>.vat`.
    Personnage(String),
    /// Construction, ou ce qu'on pose dans un dépôt.
    Construction(String),
    /// Fossé ou talus : une motte de terrain ([`crate::terrassements::motte`]).
    Terrassement(String),
    /// Pile d'une famille de ressources : sur palette, en tas, ou l'objet seul.
    Pile(String),
    /// Bâtiment type ([`exemples`]).
    Batiment(&'static str),
}

/// Personnage de l'encyclopédie pour les zombies.
const ZOMBIE: &str = "zombie_casual";

impl Sujet {
    /// Type d'unité : un véhicule, ou un soldat à pied.
    pub fn unite(c: &Catalogue, a: Option<&Affichage>, genre: u16) -> Option<Sujet> {
        let t = c.unites().get(usize::from(genre))?;
        let nom = a?.modele(GenreModele::Unite, &t.id);
        match t.vehicule {
            Some(_) => nom.map(|n| Sujet::Vehicule(n.to_owned())),
            None => Some(Sujet::Personnage(nom.unwrap_or(fantassins::DEFAUT).to_owned())),
        }
    }

    pub fn aeronef(c: &Catalogue, a: Option<&Affichage>, genre: u16) -> Option<Sujet> {
        let t = c.aeronefs().get(usize::from(genre))?;
        Some(Sujet::Vehicule(a?.modele(GenreModele::Aeronef, &t.id)?.to_owned()))
    }

    pub fn navire(c: &Catalogue, a: Option<&Affichage>, genre: u16) -> Option<Sujet> {
        let t = c.navires().get(usize::from(genre))?;
        Some(Sujet::Vehicule(a?.modele(GenreModele::Navire, &t.id)?.to_owned()))
    }

    /// Train : sa voiture de tête.
    pub fn train(c: &Catalogue, genre: u16) -> Option<Sujet> {
        let tete = c.trains().get(usize::from(genre))?.voitures.first()?;
        Some(Sujet::Vehicule(tete.modele.clone()))
    }

    /// Arme seule, si le mod lui donne un modèle.
    pub fn arme(c: &Catalogue, a: Option<&Affichage>, genre: u16) -> Option<Sujet> {
        let t = c.armes().get(usize::from(genre))?;
        Some(Sujet::Vehicule(a?.modele(GenreModele::Arme, &t.id)?.to_owned()))
    }

    pub fn construction(c: &Catalogue, a: Option<&Affichage>, genre: u16) -> Option<Sujet> {
        let t = c.constructions().get(usize::from(genre))?;
        if t.terrassement.is_some() {
            return Some(Sujet::Terrassement(t.id.clone()));
        }
        Some(Sujet::Construction(a?.modele(GenreModele::Construction, &t.id)?.to_owned()))
    }

    /// Bombe, obus, missile : le modèle de la munition en vol, à son identifiant.
    pub fn bombe(c: &Catalogue, b: IdBombe) -> Option<Sujet> {
        c.bombe(b).map(|t| Sujet::Vehicule(t.id.clone()))
    }

    /// Ressource : la munition elle-même si elle en est une qu'on voit voler, sinon sa pile.
    pub fn ressource(c: &Catalogue, a: Option<&Affichage>, r: IdRessource) -> Option<Sujet> {
        if let Some(b) = c.bombes().iter().find(|b| b.munition == r) {
            return Some(Sujet::Vehicule(b.id.clone()));
        }
        Some(Sujet::Pile(a?.modele(GenreModele::Ressource, &c.ressource(r)?.id)?.to_owned()))
    }

    pub fn zombie() -> Sujet {
        Sujet::Personnage(ZOMBIE.to_owned())
    }
}

/// Un aperçu : son image est posée dès qu'il apparaît.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
#[require(RelativeCursorPosition)]
pub(crate) struct Apercu {
    sujet: Sujet,
    genre: Genre,
}

/// Qui rend un aperçu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Genre {
    /// L'atelier, ou le studio du survol.
    Vignette,
    /// Le studio de la grande vue.
    Grande,
    /// Le [`manege`].
    Tournante,
}

/// Nœud de `largeur` pixels, aux proportions d'un aperçu.
fn cadre(largeur: f32) -> Node {
    Node { width: px(largeur), height: px((largeur / ASPECT).round()), flex_shrink: 0.0, ..default() }
}

/// Vignette d'une carte, sur `largeur` pixels : elle tourne quand le curseur est sur elle ou sur
/// son parent, s'il suit le curseur.
pub(crate) fn vignette(sujet: Sujet, largeur: f32) -> impl Bundle {
    (Apercu { sujet, genre: Genre::Vignette }, cadre(largeur))
}

/// Grande vue de l'encyclopédie, sur `largeur` pixels : elle tourne toujours. Une seule à la fois.
pub(crate) fn grande_vue(sujet: Sujet, largeur: f32) -> impl Bundle {
    (Apercu { sujet, genre: Genre::Grande }, cadre(largeur))
}

/// Une vignette : son image, ses passages à l'atelier et l'heure du prochain (s).
struct Vignette {
    image: Handle<Image>,
    passages: usize,
    prochain: f32,
}

/// Images des aperçus : une par vignette déjà montrée, une seule pour la grande vue.
#[derive(Resource, Default)]
struct Images {
    vignettes: HashMap<Sujet, Vignette>,
    grande: Option<Handle<Image>>,
}

/// Pose ces maillages sous `racine`, sur ce calque ; rend celui d'un personnage.
fn monter(
    commands: &mut Commands,
    racine: Entity,
    calque: &RenderLayers,
    maillages: Vec<(Handle<Mesh>, Matiere, Transform)>,
) -> Option<Entity> {
    let mut personnage = None;
    for (maillage, matiere, place) in maillages {
        let mut e = commands.spawn((Mesh3d(maillage), place, calque.clone(), ChildOf(racine)));
        match matiere {
            Matiere::Peinte(m) => e.insert(MeshMaterial3d(m)),
            Matiere::Batie(m) => e.insert(MeshMaterial3d(m)),
            Matiere::Animee(m) => {
                personnage = Some(e.id());
                e.insert((MeshMaterial3d(m), MeshTag::new(0)))
            }
        };
    }
    personnage
}

/// Image vide où un studio dessine.
fn toile(hauteur: u32) -> Image {
    let largeur = (hauteur as f32 * ASPECT).round() as u32;
    Image::new_target_texture(largeur, hauteur, TextureFormat::Rgba8UnormSrgb, None)
}

/// Donne son image à un aperçu qui apparaît, dans l'image même où il est créé : une carte refaite
/// ne clignote pas.
fn habiller(
    ajout: On<Add<Apercu>>,
    apercus: Query<&Apercu>,
    manege: Option<Res<manege::Manege>>,
    mut images: ResMut<Images>,
    mut toiles: ResMut<Assets<Image>>,
    mut commands: Commands,
) {
    let Ok(a) = apercus.get(ajout.entity) else { return };
    let image = match a.genre {
        // Le manège pose la sienne quand le modèle est en place ; il l'est déjà si la liste est refaite.
        Genre::Tournante => {
            if let Some(image) = manege.as_ref().and_then(|m| m.image(&a.sujet)) {
                commands.entity(ajout.entity).try_insert(image);
            }
            return;
        }
        Genre::Grande => images.grande.get_or_insert_with(|| toiles.add(toile(HAUTEUR_GRANDE))).clone(),
        Genre::Vignette => {
            let neuve = || Vignette { image: toiles.add(toile(HAUTEUR_VIGNETTE)), passages: 0, prochain: 0.0 };
            images.vignettes.entry(a.sujet.clone()).or_insert_with(neuve).image.clone()
        }
    };
    commands.entity(ajout.entity).try_insert(ImageNode::new(image));
}

/// Matériau d'un maillage montré.
enum Matiere {
    Peinte(Handle<MatModele>),
    Animee(Handle<MatFoule>),
    Batie(Handle<MatDetail>),
}

/// Un modèle au repos : ses maillages, et sa boîte (coins, m ; +X avant, +Z haut).
struct Montre {
    maillages: Vec<(Handle<Mesh>, Matiere, Transform)>,
    boite: [Vec3; 2],
}

/// Boîte de points, vide si aucun n'est fini.
fn boite<'a>(points: impl Iterator<Item = &'a [f32; 3]>) -> [Vec3; 2] {
    points.fold([Vec3::MAX, Vec3::MIN], |[a, b], p| [a.min(Vec3::from(*p)), b.max(Vec3::from(*p))])
}

/// Pièces pleines et ajourées d'un bâtiment, et sa boîte.
type Batie = ([Option<Handle<Mesh>>; 2], [Vec3; 2]);

/// Bâtiments types déjà maillés ; `None` : sans modèle.
#[derive(Resource, Default)]
struct Batis(HashMap<&'static str, Option<Batie>>);

/// Une motte de terrain, et sa boîte.
type Motte = (Handle<Mesh>, Handle<MatModele>, [Vec3; 2]);

/// Mottes déjà taillées, par type de terrassement.
#[derive(Resource, Default)]
struct Mottes(HashMap<String, Motte>);

/// Taille la motte d'un terrassement à sa première apparition.
fn tailler(
    apercus: Query<&Apercu, With<ImageNode>>,
    state: Res<StateRes>,
    mut mottes: ResMut<Mottes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materiaux: ResMut<Assets<MatModele>>,
) {
    let Some(c) = &state.0.catalogue else { return };
    for a in &apercus {
        let Sujet::Terrassement(id) = &a.sujet else { continue };
        if mottes.0.contains_key(id) {
            continue;
        }
        let Some(m) = c.constructions().iter().find(|t| t.id == *id).and_then(crate::terrassements::motte) else {
            continue;
        };
        let boite = boite(m.positions.iter());
        let maillage = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, m.normales)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, m.teintes)
            .with_inserted_indices(Indices::U32(m.triangles));
        let terre = StandardMaterial { perceptual_roughness: 1.0, reflectance: 0.1, ..default() };
        mottes.0.insert(id.clone(), (meshes.add(maillage), materiaux.add(mat_modele(terre, Vec4::ZERO)), boite));
    }
}

/// Maille un bâtiment type à sa première apparition, quand les matières des façades sont là.
fn batir(
    apercus: Query<&Apercu, With<ImageNode>>,
    state: Res<StateRes>,
    terrain: Res<Terrain>,
    mut batis: ResMut<Batis>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let (Some(affichage), Some(_)) = (&state.0.affichage, terrain.mats_detail()) else { return };
    for a in &apercus {
        let Sujet::Batiment(id) = a.sujet else { continue };
        if batis.0.contains_key(id) {
            continue;
        }
        let pieces = exemples::batiment(id)
            .and_then(|(b, vocation, departement)| crate::terrain::modele(b, vocation, affichage.style(departement)))
            .map(|pieces| {
                let boites = pieces.iter().flatten().map(|m| match m.attribute(Mesh::ATTRIBUTE_POSITION) {
                    Some(VertexAttributeValues::Float32x3(p)) => boite(p.iter()),
                    _ => boite(std::iter::empty()),
                });
                let toute = boites.fold([Vec3::MAX, Vec3::MIN], |x, y| [x[0].min(y[0]), x[1].max(y[1])]);
                (pieces.map(|m| m.map(|m| meshes.add(m))), toute)
            });
        batis.0.insert(id, pieces);
    }
}

/// Où sont les modèles que d'autres modules chargent : chacun n'est demandé que s'il est montré.
#[derive(SystemParam)]
struct Sources<'w> {
    vehicules: Res<'w, VehiculesRes>,
    constructions: Res<'w, ModelesConstructions>,
    fantassins: Res<'w, FantassinsRes>,
    terrain: Res<'w, Terrain>,
    batis: Res<'w, Batis>,
    mottes: Res<'w, Mottes>,
}

impl Sources<'_> {
    /// Le modèle est-il prêt ? S'il ne l'est pas, il est demandé.
    fn pret(&self, s: &Sujet) -> bool {
        match s {
            Sujet::Vehicule(n) => self.vehicules.a_modele(n),
            Sujet::Personnage(n) => self.fantassins.a_modele(n),
            Sujet::Construction(n) => self.constructions.a_modele(n),
            Sujet::Terrassement(id) => self.mottes.0.contains_key(id),
            Sujet::Pile(f) => self.constructions.pile(f).is_some(),
            Sujet::Batiment(id) => self.batis.0.get(id).is_some_and(Option::is_some),
        }
    }

    /// Le modèle à montrer, s'il est prêt et qu'il a une forme. S'il n'est pas prêt, il est
    /// demandé : rien d'autre ne charge une arme, ni une unité absente de la vue.
    fn montre(&self, s: &Sujet) -> Option<Montre> {
        if !self.pret(s) {
            return None;
        }
        let peints = |(maillages, boite): crate::vehicules::AuRepos| Montre {
            maillages: maillages.into_iter().map(|(h, m, place)| (h, Matiere::Peinte(m), place)).collect(),
            boite,
        };
        let m = match s {
            Sujet::Vehicule(n) => peints(self.vehicules.au_repos(n)?),
            Sujet::Construction(n) => peints(self.constructions.au_repos(n)?),
            Sujet::Terrassement(id) => {
                let (maillage, terre, boite) = self.mottes.0.get(id)?.clone();
                Montre { maillages: vec![(maillage, Matiere::Peinte(terre), Transform::IDENTITY)], boite }
            }
            Sujet::Pile(f) => peints(self.constructions.au_repos(&self.constructions.pile(f)?)?),
            Sujet::Personnage(n) => {
                let (maillage, mat, points) = self.fantassins.au_repos(n)?;
                let maillages = vec![(maillage, Matiere::Animee(mat), Transform::IDENTITY)];
                Montre { maillages, boite: boite(points.iter()) }
            }
            Sujet::Batiment(id) => {
                let (pieces, boite) = self.batis.0.get(id)?.as_ref()?;
                let pieces = pieces.iter().zip(self.terrain.mats_detail()?);
                let maillages =
                    pieces.filter_map(|(h, m)| Some((h.clone()?, Matiere::Batie(m.clone()), Transform::IDENTITY)));
                Montre { maillages: maillages.collect(), boite: *boite }
            }
        };
        (m.boite[0].is_finite() && m.boite[1].is_finite() && m.boite[0].cmple(m.boite[1]).all()).then_some(m)
    }
}

/// Direction de la caméra depuis le modèle, à l'azimut `a` et à la hauteur `site` (rad).
fn orbite(a: f32, site: f32) -> Vec3 {
    Vec3::new(site.cos() * a.cos(), site.cos() * a.sin(), site.sin())
}

/// Hauteur de la caméra pour une boîte.
fn site(boite: [Vec3; 2]) -> f32 {
    let t = boite[1] - boite[0];
    if t.z < PLAT * t.x.max(t.y) { SITE_PLAT } else { SITE }
}

/// Distance de la caméra au centre de la boîte : elle tient dans l'image à tout azimut, et la
/// caméra tourne sans avancer ni reculer.
fn recul(boite: [Vec3; 2], site: f32) -> f32 {
    let demi = (boite[1] - boite[0]) * 0.5;
    let vertical = (CHAMP * 0.5).tan();
    let mut d = 0.1f32;
    for k in 0..32 {
        let oeil = orbite(TAU * k as f32 / 32.0, site);
        let droite = Vec3::Z.cross(oeil).normalize();
        let haut = oeil.cross(droite);
        for c in 0..8 {
            let signe = |bit: u32| if c >> bit & 1 == 1 { 1.0 } else { -1.0 };
            let p = demi * Vec3::new(signe(0), signe(1), signe(2));
            let large = (p.dot(droite).abs() / (vertical * ASPECT)).max(p.dot(haut).abs() / vertical);
            d = d.max(p.dot(oeil) + large);
        }
    }
    d * MARGE
}

/// Ce que fait un studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// La grande vue de l'encyclopédie.
    Grande,
    /// La vignette sous le curseur.
    Survol,
    /// Les autres vignettes, une à une, immobiles.
    Atelier,
}

/// Un modèle en place dans un studio.
struct Pose {
    sujet: Sujet,
    racine: Entity,
    /// Maillage d'un personnage : son étiquette porte l'image de l'animation.
    personnage: Option<Entity>,
    centre: Vec3,
    recul: f32,
    site: f32,
    /// Images déjà rendues.
    images: u32,
}

struct Studio {
    role: Role,
    calque: RenderLayers,
    camera: Entity,
    lumiere: Entity,
    pose: Option<Pose>,
    azimut: f32,
    /// Dernière fois que la vignette était sous le curseur (s).
    vue: f32,
}

#[derive(Resource)]
struct Studios([Studio; 3]);

/// Caméra d'un studio.
#[derive(Component)]
struct CameraStudio;
/// Lumière d'un studio.
#[derive(Component)]
struct LumiereStudio;

/// Pose les trois studios, éteints : la lumière du jour du jeu, sans ombre portée.
fn poser(mut commands: Commands) {
    let studios = [Role::Grande, Role::Survol, Role::Atelier].map(|role| {
        let k = role as usize;
        // Calques 0 (monde) et 1 (traits) : pris.
        let calque = RenderLayers::layer(2 + k);
        let camera = commands
            .spawn((
                CameraStudio,
                Camera3d::default(),
                // Avant la caméra du monde (0) : l'interface de la même image montre leur rendu.
                Camera {
                    order: k as isize - 3,
                    is_active: false,
                    clear_color: ClearColorConfig::Custom(TRAIT),
                    ..default()
                },
                RenderTarget::None { size: UVec2::ONE },
                Tonemapping::AcesFitted,
                Msaa::Sample4,
                AmbientLight { color: Color::srgb(0.75, 0.8, 0.95), brightness: 900.0, ..default() },
                calque.clone(),
            ))
            .id();
        let soleil = DirectionalLight { illuminance: 9000.0, color: Color::srgb(1.0, 0.95, 0.85), ..default() };
        let lumiere =
            commands.spawn((LumiereStudio, soleil, Transform::default(), Visibility::Hidden, calque.clone())).id();
        Studio { role, calque, camera, lumiere, pose: None, azimut: REPOS, vue: f32::MIN }
    });
    commands.insert_resource(Studios(studios));
}

/// Vignette que l'atelier doit refaire : la moins avancée parmi celles qu'on voit et dont le
/// modèle est prêt.
fn a_refaire<'a>(
    vues: impl Iterator<Item = &'a Sujet>,
    vignettes: &HashMap<Sujet, Vignette>,
    t: f32,
    pret: impl Fn(&Sujet) -> bool,
) -> Option<&'a Sujet> {
    vues.filter_map(|s| Some((s, vignettes.get(s)?)))
        .filter(|(s, v)| v.passages < PASSAGES.len() && v.prochain <= t && pret(s))
        .min_by_key(|(_, v)| v.passages)
        .map(|(s, _)| s)
}

/// Ce que l'interface montre à cette image.
struct Demande {
    grande: Option<Sujet>,
    survol: Option<Sujet>,
    vignettes: Vec<Sujet>,
}

impl Studio {
    /// Ce que ce studio doit montrer. `prise` : la vignette que le studio du survol dessine.
    fn voulu(&self, d: &Demande, images: &Images, t: f32, prise: Option<&Sujet>, sources: &Sources) -> Option<Sujet> {
        let en_place = self.pose.as_ref();
        match self.role {
            Role::Grande => d.grande.clone(),
            Role::Survol => {
                d.survol.clone().or_else(|| en_place.filter(|_| t - self.vue < GRACE).map(|p| p.sujet.clone()))
            }
            Role::Atelier => {
                let libre = |s: &&Sujet| Some(*s) != prise;
                let vues = || d.vignettes.iter().filter(libre);
                en_place
                    .filter(|p| p.images < IMAGES && vues().any(|s| *s == p.sujet))
                    .map(|p| p.sujet.clone())
                    .or_else(|| a_refaire(vues(), &images.vignettes, t, |s| sources.pret(s)).cloned())
            }
        }
    }

    /// Retire le modèle en place. Une vignette qui tournait est refaite de face.
    fn vider(&mut self, commands: &mut Commands, images: &mut Images, t: f32) {
        let Some(p) = self.pose.take() else { return };
        commands.entity(p.racine).despawn();
        if self.role == Role::Survol
            && let Some(v) = images.vignettes.get_mut(&p.sujet)
        {
            v.passages = v.passages.min(PASSAGES.len() - 1);
            v.prochain = t;
        }
    }

    /// Met `sujet` en place, s'il est prêt.
    fn placer(&mut self, commands: &mut Commands, sujet: Sujet, sources: &Sources) {
        let Some(m) = sources.montre(&sujet) else { return };
        let racine = commands.spawn((Transform::default(), Visibility::Inherited)).id();
        let personnage = monter(commands, racine, &self.calque, m.maillages);
        let site = site(m.boite);
        self.azimut = REPOS;
        self.pose = Some(Pose {
            sujet,
            racine,
            personnage,
            centre: (m.boite[0] + m.boite[1]) * 0.5,
            recul: recul(m.boite, site),
            site,
            images: 0,
        });
    }

    /// Image où ce studio dessine.
    fn toile(&self, images: &Images) -> Option<Handle<Image>> {
        match self.role {
            Role::Grande => images.grande.clone(),
            _ => images.vignettes.get(&self.pose.as_ref()?.sujet).map(|v| v.image.clone()),
        }
    }
}

/// Lumières des studios.
type Lumieres<'w, 's> =
    Query<'w, 's, (&'static mut Transform, &'static mut Visibility), (With<LumiereStudio>, Without<CameraStudio>)>;

/// Caméras, lumières et étiquettes des studios.
#[derive(SystemParam)]
struct Materiel<'w, 's> {
    cameras: Query<
        'w,
        's,
        (&'static mut Camera, &'static mut RenderTarget, &'static mut Projection, &'static mut Transform),
        With<CameraStudio>,
    >,
    lumieres: Lumieres<'w, 's>,
    etiquettes: Query<'w, 's, &'static mut MeshTag>,
}

impl Materiel<'_, '_> {
    /// Allume ou éteint un studio, et place sa caméra et sa lumière autour du modèle.
    fn regler(&mut self, s: &Studio, toile: Option<Handle<Image>>) {
        let (Ok((mut camera, mut cible, mut projection, mut place)), Ok((mut soleil, mut visible))) =
            (self.cameras.get_mut(s.camera), self.lumieres.get_mut(s.lumiere))
        else {
            return;
        };
        let actif = toile.is_some();
        if camera.is_active != actif {
            camera.is_active = actif;
            *visible = if actif { Visibility::Inherited } else { Visibility::Hidden };
        }
        let Some(toile) = toile else { return };
        let autre = !matches!(&*cible, RenderTarget::Image(i) if i.handle == toile);
        if autre {
            *cible = RenderTarget::Image(toile.into());
        }
        // Sans modèle (en téléchargement), la grande vue montre le fond seul.
        let (centre, recul, site) = s.pose.as_ref().map_or((Vec3::ZERO, 10.0, SITE), |p| (p.centre, p.recul, p.site));
        if autre || s.pose.as_ref().is_some_and(|p| p.images == 0) {
            // Changer la projection fait aussi relire à Bevy la taille de l'image.
            *projection = Projection::Perspective(PerspectiveProjection {
                fov: CHAMP,
                aspect_ratio: ASPECT,
                near: recul * 0.02,
                far: recul * 3.0,
                ..default()
            });
        }
        *place = Transform::from_translation(centre + orbite(s.azimut, site) * recul).looking_at(centre, Vec3::Z);
        *soleil = Transform::default().looking_to(-orbite(s.azimut + 0.7, 0.85), Vec3::Z);
    }
}

/// Fait tourner ce qu'on regarde, et rend les vignettes qui ne l'ont pas encore été.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn tourner(
    mut commands: Commands,
    temps: Res<Time>,
    sources: Sources,
    mut images: ResMut<Images>,
    mut studios: ResMut<Studios>,
    apercus: Query<(&Apercu, &ComputedNode, &InheritedVisibility, &RelativeCursorPosition, Option<&ChildOf>)>,
    curseurs: Query<&RelativeCursorPosition>,
    mut materiel: Materiel,
) {
    let t = temps.elapsed_secs();
    let mut demande = Demande { grande: None, survol: None, vignettes: Vec::new() };
    for (a, noeud, visible, curseur, parent) in &apercus {
        if !visible.get() || noeud.size().x <= 0.0 {
            continue;
        }
        match a.genre {
            Genre::Grande => {
                demande.grande = Some(a.sujet.clone());
                continue;
            }
            Genre::Tournante => continue,
            Genre::Vignette => {}
        }
        let carte = parent.and_then(|p| curseurs.get(p.parent()).ok());
        if curseur.cursor_over || carte.is_some_and(|c| c.cursor_over) {
            demande.survol = Some(a.sujet.clone());
        }
        demande.vignettes.push(a.sujet.clone());
    }
    let mut prise = None;
    for s in &mut studios.0 {
        if s.role == Role::Survol && demande.survol.is_some() {
            s.vue = t;
        }
        let voulu = s.voulu(&demande, &images, t, prise.as_ref(), &sources);
        if s.pose.as_ref().map(|p| &p.sujet) != voulu.as_ref() {
            s.vider(&mut commands, &mut images, t);
        }
        if s.pose.is_none()
            && let Some(sujet) = voulu.clone()
        {
            s.placer(&mut commands, sujet, &sources);
        }
        if s.role == Role::Survol {
            prise = s.pose.as_ref().map(|p| p.sujet.clone());
        }
        let toile = s.toile(&images).filter(|_| voulu.is_some());
        materiel.regler(s, toile);
        let Some(p) = &mut s.pose else { continue };
        if let (Some(e), Sujet::Personnage(nom)) = (p.personnage, &p.sujet)
            && let Ok(mut e) = materiel.etiquettes.get_mut(e)
        {
            e.value = sources.fantassins.attente(nom, if s.role == Role::Atelier { 0.0 } else { t });
        }
        p.images += 1;
        match s.role {
            Role::Grande | Role::Survol => s.azimut = (s.azimut + VITESSE * temps.delta_secs()) % TAU,
            Role::Atelier if p.images == IMAGES => {
                if let Some(v) = images.vignettes.get_mut(&p.sujet) {
                    v.passages += 1;
                    v.prochain = t + PASSAGES.get(v.passages).copied().unwrap_or_default();
                }
            }
            Role::Atelier => {}
        }
    }
}

pub struct ApercusPlugin;

impl Plugin for ApercusPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Images>()
            .init_resource::<Batis>()
            .init_resource::<Mottes>()
            .add_observer(habiller)
            .add_systems(Startup, (poser, manege::poser))
            .add_systems(Update, (batir, tailler, tourner, manege::tourner).chain());
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    /// La grande vue n'a pas d'atelier pour demander à sa place ce qui n'est pas chargé.
    #[test]
    fn montrer_un_modele_absent_le_demande() {
        fn montrer(s: Sources) {
            assert!(s.montre(&Sujet::Vehicule("hk416f".into())).is_none());
            assert!(s.montre(&Sujet::Personnage("soldat-chef".into())).is_none());
        }
        let mut w = World::new();
        w.init_resource::<VehiculesRes>();
        w.init_resource::<ModelesConstructions>();
        w.init_resource::<FantassinsRes>();
        w.init_resource::<Terrain>();
        w.init_resource::<Batis>();
        w.init_resource::<Mottes>();
        w.run_system_once(montrer).unwrap();
        assert_eq!(w.resource::<VehiculesRes>().a_demander(), ["hk416f"]);
        assert_eq!(w.resource::<FantassinsRes>().a_demander(), ["soldat-chef"]);
    }

    /// À tout azimut, les huit coins de la boîte sont dans l'image, et l'un d'eux près du bord.
    #[test]
    fn le_modele_tient_dans_l_image_a_tout_azimut() {
        // Un A400M, un soldat, une plateforme, le Charles de Gaulle.
        for [l, w, h] in [[45.0, 42.0, 14.7], [0.6, 0.6, 1.8], [5.0, 2.7, 0.2], [261.0, 64.0, 75.0]] {
            let b = [Vec3::new(-l / 2.0, -w / 2.0, 0.0), Vec3::new(l / 2.0, w / 2.0, h)];
            let (site, centre) = (site(b), (b[0] + b[1]) * 0.5);
            let d = recul(b, site);
            let vertical = (CHAMP * 0.5).tan();
            let mut pire = 0.0f32;
            for k in 0..360 {
                let oeil = orbite((k as f32).to_radians(), site);
                let vue = Transform::from_translation(oeil * d).looking_at(Vec3::ZERO, Vec3::Z).to_matrix().inverse();
                for c in 0..8 {
                    let coin = Vec3::new(b[c & 1].x, b[c >> 1 & 1].y, b[c >> 2 & 1].z) - centre;
                    let p = vue.transform_point3(coin);
                    assert!(p.z < 0.0, "derrière la caméra");
                    pire = pire.max((p.x / (-p.z * vertical * ASPECT)).abs()).max((p.y / (-p.z * vertical)).abs());
                }
            }
            assert!((0.85..=1.0).contains(&pire), "{l} × {w} × {h} : {pire}");
        }
        // Une plateforme se voit de plus haut qu'un avion.
        assert!(site([Vec3::ZERO, Vec3::new(5.0, 2.7, 0.2)]) > site([Vec3::ZERO, Vec3::new(45.0, 42.0, 14.7)]));
    }

    #[test]
    fn l_atelier_fait_d_abord_les_vignettes_jamais_rendues() {
        let sujet = |n: &str| Sujet::Construction(n.to_owned());
        let v = |passages, prochain| Vignette { image: Handle::default(), passages, prochain };
        let vignettes = HashMap::from([
            (sujet("hesco"), v(1, 0.0)),
            (sujet("tente"), v(0, 0.0)),
            (sujet("bremer"), v(PASSAGES.len(), 0.0)),
            (sujet("cachee"), v(0, 0.0)),
        ]);
        let vues = [sujet("bremer"), sujet("hesco"), sujet("tente")];
        assert_eq!(a_refaire(vues.iter(), &vignettes, 1.0, |_| true), Some(&vues[2]));
        // Un modèle en téléchargement ne retient pas les autres.
        assert_eq!(a_refaire(vues.iter(), &vignettes, 1.0, |s| *s != vues[2]), Some(&vues[1]));
        // Un passage n'arrive pas avant son heure ; une vignette finie n'est plus refaite.
        assert_eq!(a_refaire(vues[..2].iter(), &vignettes, -1.0, |_| true), None);
        assert_eq!(a_refaire(vues[..1].iter(), &vignettes, 1.0, |_| true), None);
    }
}
