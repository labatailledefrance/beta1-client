//! Constructions (CONSTRUCTIONS.md) : chantiers et constructions bâties reçus du
//! serveur, posés sur le relief avec leur modèle (`modeles/constructions.p24v`, et
//! `modeles/constructions-projet.p24v` pour ceux du projet) ; une
//! construction qui porte un dépôt (plateforme de largage) prend le modèle
//! `<modèle>-vide` quand son dépôt est vidé ; un dépôt au sol montre ses stocks en piles ([`piles`]) ;
//! un chantier est un fantôme couleur papier. Un élément posé sur une pente
//! repose sur un remblai de terre : un prisme entre le sol, aux quatre coins, et
//! sa base, à l'altitude du plus haut des coins (B-05). Un fossé ou un talus bâti n'a pas
//! de modèle : il est dans le relief ([`crate::terrassements`]).
//!
//! Et l'affichage Construction (F2) : l'élément choisi suit la souris en
//! fantôme, accroché aux constructions voisines (sur le côté, ou dessus avec Maj
//! s'il s'empile), bleu s'il tient, vermillon si son emprise est prise ; R le fait
//! pivoter d'un seizième de tour, d'un quart de tour quand il est accroché sur
//! le côté d'un voisin (coins de mur), Alt le pose librement, un clic pose le
//! chantier (`Construire`) et y envoie les bâtisseurs choisis. Un **glisser** trace
//! une ligne d'éléments accrochés bout à bout (ou flanc contre flanc, selon le sens
//! du glisser), Maj au niveau du dessus, posée d'un seul ordre ; le serveur répond
//! par les éléments refusés (`AccusePose`). Un **plan** ([`plan`]) se pose d'un clic. La géométrie
//! est celle du serveur ([`beta1_common::emprise`]) : ce qui paraît accroché l'est. La souris et
//! l'envoi sont dans [`pose`], les fantômes dans [`fantomes`].
//!
//! Au-dessus de chaque chantier bloqué proche (matériaux, emprise occupée, ou sans
//! avancer depuis 2 min), un pictogramme de la cause (`icones/chantiers/`).

use std::collections::{HashMap, HashSet};

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::VisibilityRange;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};

use beta1_common::catalogue::{Catalogue, Categorie, Remise, Traitement, TypeConstruction, TypeZombie};
pub(crate) use beta1_common::emprise::EMPILE;
use beta1_common::emprise::{Emprise, genent};
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{BATIE, ConstructionVue, RefusChantier};

use crate::app::{CameraPrincipale, DonneesRes, GlobeRes, Mode, StateRes, VueRes};
use crate::charte::{AMI, PAPIER, ZOMBIE};
use crate::interface::Affichage;
use crate::modeles_vehicules::{self, Modeles};
use crate::reseau::Requetes;
use crate::terrain::Terrain;

pub(crate) mod demontage;
mod etat;
pub(crate) mod fantomes;
mod largage;
mod piles;
pub(crate) mod pistes;
pub(crate) mod plan;
pub(crate) mod ponts;
pub(crate) mod pose;
pub(crate) mod sommets;

pub use etat::Ouvrage;
pub(crate) use etat::{EN_TRAVAUX, barre, cause_blocage, etat_ouvrage};
pub(crate) use largage::{PlateformesPosees, afficher_plateformes, voiles_en_vol};
pub(crate) use piles::{CoursPosees, afficher_depots};

/// Constructions dessinées à moins de cette distance du centre de la vue (m).
const RAYON_DESSIN: f32 = 2500.0;
/// Un quart de tour : le pas de R quand l'élément est accroché sur le côté d'un voisin.
const QUART: u8 = 64;
/// Remblai dessiné au-delà de cet écart entre la base et le sol (m).
const REMBLAI_MIN: f32 = 0.05;
/// Marge autour de l'emprise où un zombie la prend (m).
const MARGE_ZOMBIE: f32 = 0.3;
/// Déplacement du curseur au-delà duquel un appui est un glisser, pas un clic (px).
const GLISSER: f32 = 4.0;
/// Pictogrammes de chantiers bloqués au plus, les plus proches du centre de la vue.
const PICTOGRAMMES: usize = 32;
/// Côté d'un pictogramme (px).
const COTE_PICTOGRAMME: f32 = 32.0;
/// Distance de la caméra au-delà de laquelle les pictogrammes disparaissent (m).
const PICTOGRAMMES_JUSQU_A: f32 = 1800.0;

pub struct ConstructionsPlugin;

impl Plugin for ConstructionsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ModelesConstructions>()
            .init_resource::<PlateformesPosees>()
            .init_resource::<CoursPosees>()
            .init_resource::<Pose>()
            .init_resource::<PosesConstructions>()
            .init_resource::<sommets::Sommets>()
            .insert_non_send(Requetes::<ReqConstructions>::new());
    }
}

/// Requête d'un fichier de modèles : indice dans [`FICHIERS`].
#[derive(Clone, Copy)]
pub(crate) struct ReqConstructions(usize);

/// Fichiers des modèles de constructions, le premier prioritaire sur un même nom : tiers, puis du
/// projet (une construction sans modèle est un pavé) ; puis ce qu'on pose dans les dépôts
/// ([`piles`]), et les épaves des routes ([`crate::epaves`]), dont on fait des barricades.
const FICHIERS: [&str; 4] = [
    modeles_vehicules::CHEMIN_CONSTRUCTIONS,
    modeles_vehicules::CHEMIN_CONSTRUCTIONS_PROJET,
    modeles_vehicules::CHEMIN_OBJETS_PROJET,
    modeles_vehicules::CHEMIN_EPAVES_PROJET,
];

/// Distances de la caméra (m) où un modèle prend son niveau lointain, puis disparaît.
#[derive(Clone, Copy)]
struct Distances {
    loin: f32,
    fin: f32,
}

/// Où une épave cesse de se voir (m) : elle ne fait plus qu'un point.
pub(crate) const FIN_EPAVES: f32 = 1500.0;

/// Une construction se voit de partout ; une caisse ou une palette, de près ; une épave, entre les deux.
const D_CONSTRUCTION: Distances = Distances { loin: 150.0, fin: f32::INFINITY };
const D_OBJET: Distances = Distances { loin: 40.0, fin: 1200.0 };
const D_EPAVE: Distances = Distances { loin: 60.0, fin: FIN_EPAVES };

/// Distances des modèles d'un de ces fichiers.
fn distances(fichier: &str) -> Distances {
    match fichier {
        modeles_vehicules::CHEMIN_OBJETS_PROJET => D_OBJET,
        modeles_vehicules::CHEMIN_EPAVES_PROJET => D_EPAVE,
        _ => D_CONSTRUCTION,
    }
}

/// Suffixe du modèle d'une construction dont le dépôt est vidé.
const VIDE: &str = "-vide";
/// Distance (m) au plus entre une construction et le dépôt qu'elle porte.
const DEPOT_PORTE: f32 = 3.0;

/// Constructions que l'éditeur de scénario ([`crate::editeur`]) fait dessiner en
/// [`Mode::Editeur`], à la place de celles du serveur ; vidé et rempli par l'éditeur à chaque image.
#[derive(Resource, Default, Debug)]
pub struct PosesConstructions(pub Vec<PoseConstruction>);

/// Une construction à dessiner pour l'éditeur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PoseConstruction {
    /// Numéro stable tant qu'elle ne change pas (l'éditeur le choisit).
    pub numero: u32,
    /// Type (indice dans le catalogue).
    pub genre: u16,
    pub pos: Pos,
    /// Cap de son axe (1/256 de tour depuis l'est).
    pub cap: u8,
    pub niveau: u8,
    pub teinte: Teinte,
}

/// Teinte d'une construction dessinée pour l'éditeur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Teinte {
    /// Bâtie, avec les couleurs de son modèle.
    Batie,
    /// Fantôme bleu : elle tient.
    Fantome,
    /// Fantôme vermillon : le serveur la refuserait.
    Refusee,
}

/// Refus d'un élément, en mots ([`Placement::refus`]).
const OCCUPEE: &str = "Emprise occupée par une construction";
const ZOMBIES: &str = "Emprise occupée par des zombies";
const RIEN_DESSOUS: &str = "Rien dessous";
const TERRAIN: &str = "Sur l'eau, un bâtiment ou hors de la zone";
const EPAVE: &str = "Épave à dégager d'abord";

/// Où s'accroche le fantôme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accroche {
    /// Pose libre, au curseur.
    Libre,
    /// Sur le côté d'un élément voisin (son type).
    Cote(u16),
    /// Sur un élément du même type.
    Dessus,
}

/// L'élément tel qu'il serait posé sous la souris.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub genre: u16,
    pub pos: Pos,
    pub cap: u8,
    pub niveau: u8,
    pub accroche: Accroche,
    /// Base de l'élément (m), ce qu'elle monte par mètre vers l'avant de son axe, sol aux quatre coins (m).
    pub base: f32,
    pub pente: f32,
    pub sols: [f32; 4],
    /// Terre de remblai (m³), prise sur place.
    pub remblai: f32,
    /// Pourquoi le serveur le refuserait, si on le voit d'ici.
    pub refus: Option<&'static str>,
}

/// Ce que l'affichage Construction a en main.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Outil {
    #[default]
    Aucun,
    /// Un type de construction (indice dans le catalogue).
    Element(u16),
    /// Un plan, posé d'un coup (indice dans le catalogue ; [`plan`]).
    Plan(u16),
    /// Démonter ([`demontage`]).
    Demonter,
}

/// Onglet du catalogue de l'affichage Construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Onglet {
    Categorie(Categorie),
    Plans,
}

/// Affichage Construction : onglet, ce qui est en main, cap libre, et ce qui se poserait sous la
/// souris : un élément, une ligne en cours, un plan.
#[derive(Resource, Debug, Clone, PartialEq)]
pub(crate) struct Pose {
    pub onglet: Onglet,
    pub outil: Outil,
    pub cap: u8,
    pub placement: Option<Placement>,
    /// Ligne tracée d'un glisser, tant que le bouton est tenu.
    pub ligne: Option<Ligne>,
    /// Plan en main, au point du sol sous la souris.
    pub plan: Option<plan::PlanPose>,
}

impl Default for Pose {
    fn default() -> Pose {
        Pose {
            onglet: Onglet::Categorie(Categorie::Defenses),
            outil: Outil::Aucun,
            cap: 0,
            placement: None,
            ligne: None,
            plan: None,
        }
    }
}

impl Pose {
    /// Un élément est en main en affichage Construction : le glisser du bouton gauche trace une
    /// ligne, il ne déplace pas la caméra.
    pub fn en_main(&self, affichage: Affichage) -> bool {
        affichage == Affichage::Construction && matches!(self.outil, Outil::Element(_))
    }

    /// Un clic poserait-il quelque chose de ce qui est en main ? `None` sans rien à poser en main.
    pub fn posable(&self, affichage: Affichage) -> Option<bool> {
        let a_poser = matches!(self.outil, Outil::Element(_) | Outil::Plan(_));
        (affichage == Affichage::Construction && a_poser).then(|| self.montres().iter().any(|x| x.refus.is_none()))
    }

    /// Prend un outil en main, à la place de celui qui y est.
    pub fn prendre(&mut self, outil: Outil) {
        self.outil = outil;
        (self.placement, self.ligne, self.plan) = (None, None, None);
    }

    /// Prend l'outil Démonter, ou le range.
    pub fn basculer_demontage(&mut self) {
        self.prendre(if self.outil == Outil::Demonter { Outil::Aucun } else { Outil::Demonter });
    }

    /// Ce qui se montre en fantômes : le plan, la ligne en cours, ou l'élément sous la souris.
    pub fn montres(&self) -> &[Placement] {
        match (&self.plan, &self.ligne, &self.placement) {
            (Some(p), ..) => &p.elements,
            (_, Some(l), _) => &l.elements,
            (.., Some(x)) => std::slice::from_ref(x),
            _ => &[],
        }
    }
}

/// Une ligne en cours de pose (glisser) : le premier élément, accroché comme au clic, puis
/// ceux qui s'alignent derrière lui jusqu'au curseur, chacun avec le refus que le serveur
/// lui opposerait.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Ligne {
    pub premier: Placement,
    /// Centres alignés, le premier en tête ([`chaine`]).
    pub centres: Vec<Pos>,
    pub elements: Vec<Placement>,
}

/// Une construction vue : position, type, cap, niveau, bâtie ou non (avancement [`BATIE`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vue {
    pub numero: u32,
    pub pos: Pos,
    pub genre: u16,
    pub cap: u8,
    pub niveau: u8,
    pub avancement: u8,
    /// Ce que des bâtisseurs ont à y faire, s'il y a quelque chose.
    pub ouvrage: Option<Ouvrage>,
}

impl Vue {
    fn de(tile: beta1_common::geo::TileId, c: &ConstructionVue) -> Vue {
        Vue {
            numero: c.numero,
            pos: Pos { tile, local: c.local },
            genre: c.genre,
            cap: c.cap,
            niveau: c.niveau,
            avancement: c.avancement,
            ouvrage: Ouvrage::de(c),
        }
    }
    /// Bâtie (pas un chantier).
    pub fn batie(&self) -> bool {
        self.avancement == BATIE
    }
}

/// Toutes les constructions reçues, à moins de `rayon` de `centre`.
pub(crate) fn vues(state: &crate::state::ClientState, centre: Pos, rayon: f32) -> Vec<Vue> {
    let mut v: Vec<Vue> = state
        .constructions
        .iter()
        .filter(|(t, _)| centre.distance(Pos { tile: **t, local: [0.0; 2] }) < rayon + 710.0)
        .flat_map(|(t, l)| l.iter().map(|c| Vue::de(*t, c)))
        .filter(|c| c.pos.distance(centre) < rayon)
        .collect();
    v.sort_unstable_by_key(|c| c.numero);
    v
}

/// Première construction sous `p` (son emprise, à `marge` m près) dont `lire` tire quelque chose, et ce qu'il en tire.
pub(crate) fn sous<T>(
    state: &crate::state::ClientState,
    p: Pos,
    marge: f32,
    lire: impl Fn(&Vue, &TypeConstruction) -> Option<T>,
) -> Option<(Vue, T)> {
    let c = state.catalogue.as_ref()?;
    vues(state, p, 30.0).into_iter().find_map(|v| {
        let t = c.constructions().get(usize::from(v.genre))?;
        let x = lire(&v, t)?;
        Emprise::de(t, v.pos, v.cap).contient(p, marge).then_some((v, x))
    })
}

/// Construction sous `p` (son emprise, à un mètre près) où des bâtisseurs ont à faire : chantier,
/// réparation ou démontage.
pub(crate) fn chantier_sous(state: &crate::state::ClientState, p: Pos) -> Option<Vue> {
    sous(state, p, 1.0, |v, _| v.ouvrage).map(|x| x.0)
}

/// Incinérateur ou fosse commune, bâti sous `p` (son emprise, à deux mètres près), s'il y en a un (A-16).
pub(crate) fn site_sous(state: &crate::state::ClientState, p: Pos) -> Option<(Vue, Traitement)> {
    sous(state, p, 2.0, |v, t| t.traitement.filter(|_| v.batie()))
}

/// `v` est une fosse commune pleine : son dépôt, à son centre, le dit.
pub(crate) fn fosse_pleine(state: &crate::state::ClientState, v: &Vue) -> bool {
    let sien = state.depots.iter().filter(|d| d.pos.distance(v.pos) < 1.0);
    sien.filter_map(|d| d.fosse).any(|f| f.corps >= f.capacite)
}

/// Contour au sol d'une construction vue : les coins de son emprise.
pub(crate) fn contour(c: Option<&Catalogue>, v: &Vue) -> Vec<Pos> {
    let t = c.and_then(|c| c.constructions().get(usize::from(v.genre)));
    t.map_or_else(|| vec![v.pos], |t| coins(&Emprise::de(t, v.pos, v.cap)).to_vec())
}

/// Coins de l'emprise, dans l'ordre (avant droit, avant gauche, arrière gauche, arrière droit).
fn coins(e: &Emprise) -> [Pos; 4] {
    let [ax, ay] = e.axe;
    let [l, w] = e.demi;
    [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0)].map(|(s, t)| {
        let (x, y) = (s * l, t * w);
        e.centre.offset([x * ax - y * ay, x * ay + y * ax])
    })
}

/// Base d'un élément au sol (le plus haut des coins) et sol aux quatre coins ; `None` tant
/// que le relief d'un coin n'est pas chargé.
pub(crate) fn base_au_sol(e: &Emprise, altitude: impl Fn(Pos) -> Option<f32>) -> Option<(f32, [f32; 4])> {
    let c = coins(e);
    let sols = [altitude(c[0])?, altitude(c[1])?, altitude(c[2])?, altitude(c[3])?];
    Some((sols.iter().copied().fold(f32::MIN, f32::max), sols))
}

/// Volume de terre sous l'élément (m³) : écart moyen entre sa base et le sol, fois l'emprise.
pub(crate) fn volume_remblai(e: &Emprise, base: f32, sols: [f32; 4]) -> f32 {
    let ecart: f32 = sols.iter().map(|s| (base - s).max(0.0)).sum::<f32>() / 4.0;
    4.0 * e.demi[0] * e.demi[1] * ecart
}

/// Ce qu'une construction bâtie fait aux zombies (A-05), en mots ; `None` : elle les laisse passer.
pub(crate) fn face_aux_zombies(t: &TypeConstruction, z: &TypeZombie) -> Option<String> {
    if !t.ferme_le_passage() {
        return None;
    }
    if let Some(a) = t.obstacle.traversee {
        return Some(format!("ralentis à {:.0} % de leur vitesse", a * 100.0));
    }
    let tas = |niveau: u8| z.tas_pour(t.hauteur * f32::from(niveau)).ceil();
    let empilee =
        if t.niveaux > 1 { format!(" ({} sur {} niveaux)", tas(t.niveaux), t.niveaux) } else { String::new() };
    let ou = if t.terrassement.is_some_and(|x| x.creuse) { "au bord" } else { "à son pied" };
    Some(format!("arrêtés à moins de {} entassés {ou}{empilee}", tas(1)))
}

/// Cases de 2 m sous des voisins bâtis au sol : un élément accolé y déborde, elles comptent comme
/// libres.
fn sous_voisins(catalogue: &Catalogue, voisins: &[Vue]) -> HashSet<(TileId, usize)> {
    voisins
        .iter()
        .filter(|v| v.niveau == 0 && v.batie())
        .filter_map(|v| catalogue.constructions().get(usize::from(v.genre)).map(|tv| Emprise::de(tv, v.pos, v.cap)))
        .flat_map(|e| e.cases())
        .collect()
}

/// Le serveur refuserait-il l'élément au sol pour son terrain (eau, bâtiment, hors de la
/// zone) ? `constructible` dit si l'on bâtit sur une case de 2 m (`None` : inconnu, tile
/// pas chargée). Une case sous un voisin bâti compte comme libre ([`sous_voisins`]).
/// Une réparation de pont se pose sur le tablier, au-dessus de l'eau, un déblaiement sur des
/// gravats, la reconstruction d'une mairie contre ses murs, la réparation d'une voie ferrée sur son ballast : jamais
/// refusés ici (B-05, B-02). Un pont du génie a ses règles ([`ponts::refus`]).
pub fn terrain_refuse(
    catalogue: &Catalogue,
    p: &Placement,
    voisins: &[Vue],
    constructible: impl Fn(TileId, usize) -> Option<bool>,
) -> bool {
    p.niveau == 0 && emprise_refusee(catalogue, p, &sous_voisins(catalogue, voisins), constructible)
}

/// [`terrain_refuse`], les cases sous les voisins déjà connues.
fn emprise_refusee(
    catalogue: &Catalogue,
    p: &Placement,
    sous: &HashSet<(TileId, usize)>,
    constructible: impl Fn(TileId, usize) -> Option<bool>,
) -> bool {
    let t = catalogue.constructions().get(usize::from(p.genre));
    let sur_place = |t: &TypeConstruction| t.pont.is_some() || t.remise.is_some_and(|r| r != Remise::Cratere);
    t.filter(|t| p.niveau == 0 && !sur_place(t)).is_some_and(|t| {
        let cases = Emprise::de(t, p.pos, p.cap).cases();
        cases.iter().any(|c| constructible(c.0, c.1) == Some(false) && !sous.contains(c))
    })
}

/// Place l'élément `genre` sous le curseur `p`, accroché aux voisins sauf en pose libre ;
/// dessus un élément du même type sous le curseur, s'il reste un niveau.
#[allow(clippy::too_many_arguments)]
pub fn placer(
    catalogue: &Catalogue,
    genre: u16,
    p: Pos,
    cap_libre: u8,
    libre: bool,
    voisins: &[Vue],
    zombies: &[Pos],
    altitude: impl Fn(Pos) -> Option<f32>,
) -> Option<Placement> {
    placer_avec(catalogue, genre, p, cap_libre, libre, true, voisins, zombies, altitude)
}

/// Comme [`placer`] ; `dessus` faux, l'élément ne s'empile pas (en jeu, Maj l'empile).
#[allow(clippy::too_many_arguments)]
pub fn placer_avec(
    catalogue: &Catalogue,
    genre: u16,
    p: Pos,
    cap_libre: u8,
    libre: bool,
    dessus: bool,
    voisins: &[Vue],
    zombies: &[Pos],
    altitude: impl Fn(Pos) -> Option<f32>,
) -> Option<Placement> {
    let t = catalogue.constructions().get(usize::from(genre))?;
    let type_de = |g: u16| catalogue.constructions().get(usize::from(g));
    let emprise_de = |v: &Vue| type_de(v.genre).map(|tv| Emprise::de(tv, v.pos, v.cap));
    // L'emprise `e` au niveau `n` serait-elle prise par une construction ?
    let prise = |e: &Emprise, n: u8| {
        let gene = |w: &Vue| type_de(w.genre).is_some_and(|tw| genent((t, e), (tw, &Emprise::de(tw, w.pos, w.cap))));
        voisins.iter().filter(|w| w.niveau == n).any(gene)
    };
    let occupe = |c: Pos, cap: u8| prise(&Emprise::de(t, c, cap), 0);
    let (mut pos, mut cap, mut niveau, mut accroche) = (p, cap_libre, 0u8, Accroche::Libre);
    if !libre {
        // Dessus : l'élément du même type le plus haut sous le curseur, s'il reste un niveau.
        let dessus = voisins
            .iter()
            .filter(|_| dessus)
            .filter(|v| v.genre == genre && v.niveau + 1 < t.niveaux)
            .filter(|v| emprise_de(v).is_some_and(|e| e.contient(p, 0.0)))
            .filter(|v| {
                !voisins.iter().any(|w| w.genre == genre && w.niveau == v.niveau + 1 && w.pos.distance(v.pos) < EMPILE)
            })
            .max_by_key(|v| (v.niveau, v.numero));
        if let Some(v) = dessus {
            (pos, cap, niveau, accroche) = (v.pos, v.cap, v.niveau + 1, Accroche::Dessus);
        } else {
            // Côtés : contre un bout ou un flanc du voisin, centré ou aligné sur l'un de
            // ses bords (coins de mur), à l'orientation du voisin tournée du quart de tour
            // le plus proche du cap choisi (R). Un filet ne s'aligne que sur un filet : il passe
            // par-dessus le reste.
            let seuil = t.longueur.max(t.largeur) * 0.8 + 0.6;
            let mut meilleur: Option<(f32, Pos, u8, u16)> = None;
            for v in voisins.iter().filter(|v| v.niveau == 0) {
                let Some(tv) = type_de(v.genre).filter(|tv| tv.par_dessus() == t.par_dessus()) else { continue };
                let quarts = quarts_depuis(v.cap, cap_libre);
                let cap_ici = v.cap.wrapping_add(QUART.wrapping_mul(quarts));
                // Demi-dimensions de l'élément le long de l'axe du voisin, puis en travers.
                let (long, travers) = if quarts.is_multiple_of(2) {
                    (t.longueur / 2.0, t.largeur / 2.0)
                } else {
                    (t.largeur / 2.0, t.longueur / 2.0)
                };
                let (vl, vw) = (tv.longueur / 2.0, tv.largeur / 2.0);
                let [ax, ay] = Emprise::de(tv, v.pos, v.cap).axe;
                // Point à `a` le long de l'axe du voisin et `b` en travers, depuis son centre.
                let point = |a: f32, b: f32| v.pos.offset([a * ax - b * ay, a * ay + b * ax]);
                let (decale_bout, decale_flanc) = ((travers - vw).abs(), (vl - long).abs());
                for s in [-1.0f32, 1.0] {
                    for u in [0.0, decale_bout, -decale_bout] {
                        let c = point(s * (vl + long), u);
                        let d = c.distance(p);
                        if d < seuil && meilleur.is_none_or(|m| d < m.0) && !occupe(c, cap_ici) {
                            meilleur = Some((d, c, cap_ici, v.genre));
                        }
                    }
                    for u in [0.0, decale_flanc, -decale_flanc] {
                        let c = point(u, s * (vw + travers));
                        let d = c.distance(p);
                        if d < seuil && meilleur.is_none_or(|m| d < m.0) && !occupe(c, cap_ici) {
                            meilleur = Some((d, c, cap_ici, v.genre));
                        }
                    }
                }
            }
            if let Some((_, c, cv, g)) = meilleur {
                (pos, cap, accroche) = (c, cv, Accroche::Cote(g));
            }
        }
    }
    let e = Emprise::de(t, pos, cap);
    // Base : celle de l'élément du bas de la pile, plus un étage par niveau.
    let ponts::Assise { base, pente, sols } = ponts::assise(t, &e, &altitude).unwrap_or_else(|| {
        let h = altitude(pos).unwrap_or(0.0);
        ponts::Assise { base: h, pente: 0.0, sols: [h; 4] }
    });
    let base = base + t.hauteur * f32::from(niveau);
    // Un terrassement suit le sol.
    let remblai = if niveau == 0 && t.terrassement.is_none() { volume_remblai(&e, base, sols) } else { 0.0 };
    let refus = if prise(&e, niveau) {
        Some(OCCUPEE)
    } else if niveau == 0 && t.pont.is_none() && zombies.iter().any(|z| e.contient(*z, MARGE_ZOMBIE)) {
        Some(ZOMBIES)
    } else {
        None
    };
    Some(Placement { genre, pos, cap, niveau, accroche, base, pente, sols, remblai, refus })
}

/// Éléments d'une ligne : le `premier`, puis un par centre (pose libre au même cap, ou, au-dessus
/// du sol, sur l'élément du même type qui est dessous), chacun avec le refus que le serveur lui
/// opposerait, en tenant compte des éléments de la ligne posés avant lui. `zombies` : les
/// positions des zombies proches (une emprise au sol qui en a un est refusée) ; `altitude` et
/// `constructible` : le relief et les cases de 2 m où l'on bâtit, comme pour [`placer`] et
/// [`terrain_refuse`].
pub(crate) fn valider_ligne(
    catalogue: &Catalogue,
    premier: &Placement,
    centres: &[Pos],
    voisins: &[Vue],
    zombies: &[Pos],
    altitude: impl Fn(Pos) -> Option<f32>,
    constructible: impl Fn(TileId, usize) -> Option<bool>,
) -> Vec<Placement> {
    let mut faits: Vec<Vue> = voisins.to_vec();
    let mut r = Vec::with_capacity(centres.len());
    for (k, &c) in centres.iter().enumerate() {
        let x = if k == 0 {
            premier.clone()
        } else if premier.niveau == 0 {
            let Some(mut x) = placer(catalogue, premier.genre, c, premier.cap, true, &faits, zombies, &altitude) else {
                continue;
            };
            if x.refus.is_none() && terrain_refuse(catalogue, &x, &faits, &constructible) {
                x.refus = Some(TERRAIN);
            }
            x
        } else {
            let dessous = faits
                .iter()
                .filter(|w| w.genre == premier.genre && w.cap == premier.cap && w.niveau + 1 == premier.niveau)
                .filter(|w| w.pos.distance(c) < 0.5)
                .min_by(|a, b| a.pos.distance(c).total_cmp(&b.pos.distance(c)));
            let pos = dessous.map_or(c, |w| w.pos);
            let pris = faits
                .iter()
                .any(|w| w.genre == premier.genre && w.niveau == premier.niveau && w.pos.distance(pos) < EMPILE);
            let refus = match (dessous, pris) {
                (None, _) => Some(RIEN_DESSOUS),
                (_, true) => Some("Déjà un élément à ce niveau"),
                _ => None,
            };
            // Base : celle de l'élément du bas de la pile ici, plus un étage par niveau.
            let base = catalogue
                .constructions()
                .get(usize::from(premier.genre))
                .and_then(|t| {
                    let (b, _) = base_au_sol(&Emprise::de(t, pos, premier.cap), &altitude)?;
                    Some(b + t.hauteur * f32::from(premier.niveau))
                })
                .unwrap_or(premier.base);
            Placement { pos, accroche: Accroche::Dessus, remblai: 0.0, refus, base, ..premier.clone() }
        };
        if x.refus.is_none() {
            faits.push(Vue {
                numero: u32::MAX - k as u32,
                pos: x.pos,
                genre: x.genre,
                cap: x.cap,
                niveau: x.niveau,
                avancement: BATIE,
                ouvrage: None,
            });
        }
        r.push(x);
    }
    r
}

/// [`valider_ligne`] sur le terrain chargé.
pub(crate) fn valider_ligne_sur(
    terrain: &Terrain,
    catalogue: &Catalogue,
    premier: &Placement,
    centres: &[Pos],
    voisins: &[Vue],
    zombies: &[Pos],
) -> Vec<Placement> {
    let (altitude, constructible) = (|q| terrain.altitude_d_avant(q), |t, k| terrain.constructible(t, k));
    valider_ligne(catalogue, premier, centres, voisins, zombies, altitude, constructible)
}

/// Quarts de tour (0 à 3) du cap `voisin` au cap `choisi`, au plus proche.
fn quarts_depuis(voisin: u8, choisi: u8) -> u8 {
    ((u16::from(choisi.wrapping_sub(voisin)) + u16::from(QUART / 2)) / u16::from(QUART) % 4) as u8
}

/// Maillages d'un modèle, leurs matériaux (textures peintes) et les distances où ils se
/// voient ; fantômes et chantiers prennent les mêmes maillages, d'une teinte unie.
struct ModeleConstruction {
    maillages: Vec<(Handle<Mesh>, Handle<StandardMaterial>, VisibilityRange)>,
    /// Longueur, largeur et hauteur (m), de part et d'autre de l'origine.
    taille: Vec3,
}

impl ModeleConstruction {
    /// Pose les maillages à leur `place` sous `racine`, à leurs matériaux ou tous à `uni`.
    fn poser(&self, commands: &mut Commands, racine: Entity, place: Transform, uni: Option<&Handle<StandardMaterial>>) {
        for (maillage, propre, portee) in &self.maillages {
            commands.spawn((
                Mesh3d(maillage.clone()),
                MeshMaterial3d(uni.unwrap_or(propre).clone()),
                portee.clone(),
                place,
                ChildOf(racine),
            ));
        }
    }
}

/// Distances de la caméra où se voit un niveau de détail ; un modèle sans niveau lointain
/// garde celui de près.
fn portee(niveau: usize, lointain: bool, d: Distances) -> VisibilityRange {
    match niveau {
        0 if lointain => VisibilityRange::abrupt(0.0, d.loin),
        0 => VisibilityRange::abrupt(0.0, d.fin),
        _ => VisibilityRange::abrupt(d.loin, d.fin),
    }
}

/// Longueur, largeur et hauteur d'un modèle posé sur son origine, d'après ses sommets.
fn taille(x: &modeles_vehicules::Modele) -> Vec3 {
    let demi = x.points(0).fold(Vec3::ZERO, |m, p| m.max(Vec3::from_array(*p).abs()));
    demi * Vec3::new(2.0, 2.0, 1.0)
}

/// Modèles et matériaux des constructions ; entités posées.
#[derive(Resource, Default)]
pub(crate) struct ModelesConstructions {
    demande: bool,
    /// Lectures des fichiers, en tâche de fond.
    lectures: Vec<(usize, Task<Result<Modeles, String>>)>,
    /// Fichiers lus (ou absents : vides), par indice dans [`FICHIERS`].
    lus: [Option<Vec<modeles_vehicules::Modele>>; FICHIERS.len()],
    prets: Option<Prets>,
    /// Constructions posées : numéro → (racine, ce qui les a fait poser).
    posees: HashMap<u32, (Entity, Cle)>,
    /// Fantômes de ce qui est en main ([`fantomes`]).
    fantomes: Vec<fantomes::Fantome>,
}

impl ModelesConstructions {
    /// Le modèle `nom` est-il prêt ? (Tous sont demandés au démarrage.)
    pub(crate) fn a_modele(&self, nom: &str) -> bool {
        self.prets.as_ref().is_some_and(|p| p.modeles.contains_key(nom))
    }

    /// Tous les modèles sont lus : ce qui manque manquera.
    pub(crate) fn prets(&self) -> bool {
        self.prets.is_some()
    }

    /// Pose le modèle `nom` à sa `place` sous `racine` ; rien s'il est inconnu.
    pub(crate) fn poser_modele(&self, commands: &mut Commands, racine: Entity, nom: &str, place: Transform) {
        if let Some(m) = self.prets.as_ref().and_then(|p| p.modeles.get(nom)) {
            m.poser(commands, racine, place, None);
        }
    }

    /// Modèle d'une pile de la famille de ressources `famille`, s'il est prêt.
    pub(crate) fn pile(&self, famille: &str) -> Option<String> {
        piles::SUR_PALETTES.iter().map(|p| format!("{p}{famille}")).find(|n| self.a_modele(n))
    }

    /// Le modèle `nom` vu de près, s'il est prêt.
    pub(crate) fn au_repos(&self, nom: &str) -> Option<crate::vehicules::AuRepos> {
        let m = self.prets.as_ref()?.modeles.get(nom)?;
        let pres = m.maillages.iter().filter(|(_, _, portee)| portee.is_visible_at_all(0.0));
        let demi = (m.taille * 0.5).with_z(0.0);
        Some((pres.map(|(h, mat, _)| (h.clone(), mat.clone())).collect(), [-demi, demi.with_z(m.taille.z)]))
    }
}

struct Prets {
    modeles: HashMap<String, ModeleConstruction>,
    bati: Handle<StandardMaterial>,
    chantier: Handle<StandardMaterial>,
    bleu: Handle<StandardMaterial>,
    rouge: Handle<StandardMaterial>,
    terre: Handle<StandardMaterial>,
    terre_chantier: Handle<StandardMaterial>,
}

/// Ce qui fait (re)poser une construction : type, état, place.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cle {
    genre: u16,
    teinte: u8,
    pos: Pos,
    cap: u8,
    niveau: u8,
    base: f32,
    pente: f32,
    /// Dépôt porté vidé : le modèle `<modèle>-vide`.
    vide: bool,
}

/// Teintes d'un élément.
const BATI: u8 = 0;
const CHANTIER: u8 = 1;
const FANTOME_BLEU: u8 = 2;
const FANTOME_ROUGE: u8 = 3;

/// Demande les fichiers de modèles ([`FICHIERS`]), les lit en tâche de fond, puis prépare
/// leurs maillages et les matériaux.
pub(crate) fn charger(
    donnees: Res<DonneesRes>,
    requetes: NonSend<Requetes<ReqConstructions>>,
    mut m: ResMut<ModelesConstructions>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    if !m.demande
        && let Some(p) = &donnees.0.publications
    {
        for (k, chemin) in FICHIERS.iter().enumerate() {
            requetes.get_essentiel(ReqConstructions(k), &p.url_assets(chemin));
        }
        m.demande = true;
    }
    for (ReqConstructions(k), r) in requetes.drain() {
        match r {
            Ok(rep) => {
                let t = AsyncComputeTaskPool::get().spawn(async move { Modeles::lire(&rep.octets) });
                m.lectures.push((k, t));
            }
            Err(e) => {
                warn!("{} absent ({e:?}) : ses constructions sans modèle", FICHIERS[k]);
                m.lus[k] = Some(Vec::new());
            }
        }
    }
    let mut finies = Vec::new();
    m.lectures.retain_mut(|(k, t)| match block_on(future::poll_once(t)) {
        Some(lu) => {
            finies.push((*k, lu));
            false
        }
        None => true,
    });
    for (k, lu) in finies {
        m.lus[k] = Some(
            lu.unwrap_or_else(|e| {
                warn!("{} illisible ({e}) : ses constructions sans modèle", FICHIERS[k]);
                Modeles::default()
            })
            .modeles,
        );
    }
    if m.prets.is_some() || m.lus.iter().any(Option::is_none) {
        return;
    }
    {
        let mut prets = HashMap::new();
        let lus = m.lus.iter_mut().zip(FICHIERS);
        for (fichier, x) in lus.flat_map(|(l, f)| l.take().unwrap_or_default().into_iter().map(move |x| (f, x))) {
            if prets.contains_key(&x.nom) {
                continue;
            }
            // Le parachute d'une personne se voit de loin, comme les voiles d'une plateforme.
            let distances = if x.nom == largage::PARACHUTE { D_CONSTRUCTION } else { distances(fichier) };
            let (nom, taille) = (x.nom.clone(), taille(&x));
            let p = crate::vehicules::preparer(x, &mut meshes, &mut images, &mut mats);
            // La toile d'une voile laisse passer le jour.
            if [largage::VOILE, largage::PARACHUTE].contains(&nom.as_str()) {
                for h in &p.materiaux {
                    if let Some(mut mat) = mats.get_mut(h) {
                        mat.diffuse_transmission = largage::TOILE_TRAVERSEE;
                    }
                }
            }
            let lointain = p.meshes.iter().any(|niveaux| !niveaux[1].is_empty());
            let maillages = p
                .meshes
                .iter()
                .flat_map(|niveaux| niveaux.iter().enumerate())
                .flat_map(|(n, sous)| sous.iter().map(move |(h, k)| (n, h, k)))
                .map(|(n, h, k)| {
                    (h.clone(), p.materiaux.get(*k).cloned().unwrap_or_default(), portee(n, lointain, distances))
                })
                .collect();
            prets.insert(nom, ModeleConstruction { maillages, taille });
        }
        let translucide = |c: Color| StandardMaterial {
            base_color: c,
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.9,
            double_sided: true,
            cull_mode: None,
            ..default()
        };
        let rgba = |c: Color, a: f32| c.with_alpha(a);
        let terre = Color::srgb(0.54, 0.42, 0.31);
        info!("constructions : {} modèles", prets.len());
        m.prets = Some(Prets {
            modeles: prets,
            bati: mats.add(StandardMaterial {
                base_color: Color::srgb(0.6, 0.6, 0.58),
                perceptual_roughness: 0.85,
                reflectance: 0.2,
                double_sided: true,
                cull_mode: None,
                ..default()
            }),
            chantier: mats.add(translucide(rgba(PAPIER, 0.45))),
            bleu: mats.add(translucide(rgba(AMI, 0.5))),
            rouge: mats.add(translucide(rgba(ZOMBIE, 0.55))),
            terre: mats.add(StandardMaterial { base_color: terre, perceptual_roughness: 1.0, ..default() }),
            terre_chantier: mats.add(translucide(rgba(terre, 0.7))),
        });
    }
}

/// Remblai, dans le repère de l'élément (base en z = 0) : prisme du sol aux coins jusqu'à la base.
fn maillage_remblai(e: &Emprise, base: f32, sols: [f32; 4]) -> Mesh {
    let [l, w] = e.demi;
    let xy = [(l, -w), (l, w), (-l, w), (-l, -w)];
    let mut positions: Vec<[f32; 3]> = Vec::with_capacity(8);
    for (k, &(x, y)) in xy.iter().enumerate() {
        positions.push([x, y, (sols[k] - base).min(0.0)]);
    }
    for &(x, y) in &xy {
        positions.push([x, y, 0.0]);
    }
    // Quatre flancs et le dessus (le dessous ne se voit pas).
    let idx: Vec<u32> = vec![0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7, 4, 5, 6, 4, 6, 7];
    let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_indices(Indices::U32(idx));
    m.compute_smooth_normals();
    m.duplicate_vertices();
    m.compute_flat_normals();
    m
}

/// Forme d'un terrassement à faire ([`crate::terrassements::forme`]) ; `None` : ce n'en est pas un.
fn maillage_terrassement(t: &TypeConstruction, base: f32, sols: [f32; 4]) -> Option<Mesh> {
    let (sommets, triangles) = crate::terrassements::forme(t, base, sols)?;
    let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, sommets)
        .with_inserted_indices(Indices::U32(triangles));
    m.duplicate_vertices();
    m.compute_flat_normals();
    Some(m)
}

/// Un élément posé sur ces `sols` a-t-il un remblai à dessiner ?
fn remblaye(cle: &Cle, sols: &[f32; 4]) -> bool {
    cle.niveau == 0 && sols.iter().any(|s| cle.base - s > REMBLAI_MIN)
}

/// Pose un élément : racine au centre de sa base, pièces du modèle, remblai dessous.
#[allow(clippy::too_many_arguments)]
fn poser_element(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    prets: &Prets,
    modele: Option<&ModeleConstruction>,
    t: &TypeConstruction,
    cle: Cle,
    sols: [f32; 4],
    racine_t: Transform,
) -> Entity {
    let e = Emprise::de(t, cle.pos, cle.cap);
    let racine = commands.spawn((racine_t, Visibility::Visible)).id();
    let (materiau, unis) = match cle.teinte {
        BATI => (prets.bati.clone(), false),
        CHANTIER => (prets.chantier.clone(), true),
        FANTOME_BLEU => (prets.bleu.clone(), true),
        _ => (prets.rouge.clone(), true),
    };
    match modele {
        Some(m) => {
            // Bâti : ses textures ; chantier et fantômes : la teinte, unie.
            m.poser(commands, racine, Transform::IDENTITY, unis.then_some(&materiau));
        }
        // Sans modèle : la forme d'un terrassement, qui suit le sol, sinon un pavé à ses dimensions.
        None if t.terrassement.is_some() => {
            if let Some(forme) = maillage_terrassement(t, cle.base, sols) {
                let terre = if cle.teinte == BATI { prets.terre.clone() } else { materiau };
                commands.spawn((
                    Mesh3d(meshes.add(forme)),
                    MeshMaterial3d(terre),
                    Transform::IDENTITY,
                    ChildOf(racine),
                ));
            }
            return racine;
        }
        None => {
            let pave = meshes.add(Cuboid::new(t.longueur, t.largeur, t.hauteur));
            commands.spawn((
                Mesh3d(pave),
                MeshMaterial3d(materiau.clone()),
                Transform::from_xyz(0.0, 0.0, t.hauteur / 2.0),
                ChildOf(racine),
            ));
        }
    }
    if remblaye(&cle, &sols) {
        let terre = if cle.teinte == BATI { prets.terre.clone() } else { prets.terre_chantier.clone() };
        commands.spawn((
            Mesh3d(meshes.add(maillage_remblai(&e, cle.base, sols))),
            MeshMaterial3d(terre),
            Transform::IDENTITY,
            ChildOf(racine),
        ));
    }
    racine
}

/// Nom du modèle d'un type de construction, d'après l'affichage.
fn nom_modele<'a>(affichage: Option<&'a beta1_common::affichage::Affichage>, t: &TypeConstruction) -> Option<&'a str> {
    affichage.and_then(|a| a.modele(beta1_common::affichage::GenreModele::Construction, &t.id))
}

/// Le modèle de ce type montre lui-même le stock de son dépôt : il en a un autre, vidé ([`VIDE`]).
fn montre_son_stock(
    prets: &Prets,
    affichage: Option<&beta1_common::affichage::Affichage>,
    t: &TypeConstruction,
) -> bool {
    nom_modele(affichage, t).is_some_and(|n| prets.modeles.contains_key(&format!("{n}{VIDE}")))
}

/// Transform de la racine d'un élément dans le rendu ; `pente` : ce qu'il monte par mètre vers l'avant.
fn transform(v: &crate::vue::Vue, pos: Pos, cap: u8, (base, pente): (f32, f32)) -> Transform {
    let m = v.monde(pos);
    Transform::from_xyz(m[0], m[1], base).with_rotation(
        Quat::from_rotation_z(f32::from(cap) / 256.0 * std::f32::consts::TAU) * Quat::from_rotation_y(-pente.atan()),
    )
}

/// Pose les constructions reçues proches de la vue, sur le relief ; retire les autres.
#[allow(clippy::too_many_arguments)]
pub(crate) fn afficher(
    mut commands: Commands,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    mut m: ResMut<ModelesConstructions>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut transforms: Query<&mut Transform>,
    (mode, poses): (Res<Mode>, Res<PosesConstructions>),
) {
    let m = &mut *m;
    let Some(prets) = &m.prets else { return };
    let (Some(v), Some(catalogue)) = (&vue.0, &state.0.catalogue) else { return };
    let h = fenetres.single().map_or(720.0, |f| f.height());
    // (construction, teinte) : celles du serveur au jeu, les siennes dans l'éditeur.
    let visibles: Vec<(Vue, u8)> = if globe.actif() || v.distance(h) > crate::relief::VISIBLE {
        Vec::new()
    } else if *mode == Mode::Editeur {
        poses
            .0
            .iter()
            .filter(|c| c.pos.distance(v.centre) < RAYON_DESSIN)
            .map(|c| {
                let vue = Vue {
                    numero: c.numero,
                    pos: c.pos,
                    genre: c.genre,
                    cap: c.cap,
                    niveau: c.niveau,
                    avancement: BATIE,
                    ouvrage: None,
                };
                let teinte = match c.teinte {
                    Teinte::Batie => BATI,
                    Teinte::Fantome => FANTOME_BLEU,
                    Teinte::Refusee => FANTOME_ROUGE,
                };
                (vue, teinte)
            })
            .collect()
    } else {
        // Bâti, un terrassement est dans le relief ([`crate::crateres`]).
        let dans_le_sol = |c: &Vue| {
            let t = catalogue.constructions().get(usize::from(c.genre));
            c.batie() && t.is_some_and(|t| t.terrassement.is_some())
        };
        vues(&state.0, v.centre, RAYON_DESSIN)
            .into_iter()
            .filter(|c| !dans_le_sol(c))
            .map(|c| (c, if c.batie() { BATI } else { CHANTIER }))
            .collect()
    };
    m.posees.retain(|numero, (racine, _)| {
        let garde = visibles.iter().any(|(c, _)| c.numero == *numero);
        if !garde {
            commands.entity(*racine).despawn();
        }
        garde
    });
    let affichage = state.0.affichage.as_ref();
    for (c, teinte) in &visibles {
        let Some(t) = catalogue.constructions().get(usize::from(c.genre)) else { continue };
        let e = Emprise::de(t, c.pos, c.cap);
        let Some(ponts::Assise { base, pente, sols }) = ponts::assise(t, &e, |p| terrain.altitude_d_avant(p)) else {
            continue;
        };
        let cle = Cle {
            genre: c.genre,
            teinte: *teinte,
            pos: c.pos,
            cap: c.cap,
            niveau: c.niveau,
            base: base + t.hauteur * f32::from(c.niveau),
            pente,
            vide: *mode != Mode::Editeur
                && *teinte == BATI
                && montre_son_stock(prets, affichage, t)
                && !state.0.depots.iter().any(|d| !d.stocks.is_empty() && d.pos.distance(c.pos) <= DEPOT_PORTE),
        };
        let racine_t = transform(v, c.pos, c.cap, (cle.base, cle.pente));
        match m.posees.get(&c.numero) {
            Some((racine, ancienne)) if *ancienne == cle => {
                if let Ok(mut tr) = transforms.get_mut(*racine)
                    && *tr != racine_t
                {
                    *tr = racine_t;
                }
            }
            ancienne => {
                if let Some((racine, _)) = ancienne {
                    commands.entity(*racine).despawn();
                }
                let modele = nom_modele(affichage, t).and_then(|n| {
                    let vide = cle.vide.then(|| prets.modeles.get(&format!("{n}{VIDE}"))).flatten();
                    vide.or_else(|| prets.modeles.get(n))
                });
                let racine = poser_element(&mut commands, &mut meshes, prets, modele, t, cle, sols, racine_t);
                if *teinte == BATI && nom_modele(affichage, t) == Some(largage::PLATEFORME) {
                    largage::poser_voiles_au_sol(&mut commands, prets, &terrain, racine, &e, c.numero, cle.base);
                }
                m.posees.insert(c.numero, (racine, cle));
            }
        }
    }
}

/// Raison d'un refus du serveur, en mots.
pub(crate) fn nom_refus(r: RefusChantier) -> &'static str {
    match r {
        RefusChantier::Inconnu => "élément inconnu",
        RefusChantier::Terrain => "eau, bâtiment ou hors de la zone",
        RefusChantier::Occupee => "emprise prise",
        RefusChantier::Dessous => "rien dessous",
        RefusChantier::Piste => "aucune piste à portée",
        RefusChantier::Incinerateur => "un incinérateur déjà dans la commune",
        RefusChantier::Rien => "rien à remettre en état dessous",
        RefusChantier::Cratere => "cratère à combler d'abord",
        RefusChantier::Appui => "ni berge ni module avant lui",
        RefusChantier::Pente => "terrain trop en pente",
    }
}

/// Accusé d'une pose en mots : `None` si tout est posé.
pub(crate) fn accuse(elements: u16, refus: &[(u16, RefusChantier)]) -> Option<String> {
    if refus.is_empty() {
        return None;
    }
    let mut parts: Vec<(RefusChantier, usize)> = Vec::new();
    for (_, r) in refus {
        match parts.iter_mut().find(|(x, _)| x == r) {
            Some(p) => p.1 += 1,
            None => parts.push((*r, 1)),
        }
    }
    let raisons: Vec<String> = parts.iter().map(|(r, n)| format!("{} ({n})", nom_refus(*r))).collect();
    Some(if usize::from(elements) == refus.len() {
        format!("Chantier refusé : {}", raisons.join(", "))
    } else {
        format!(
            "{} chantiers posés, {} refusés : {}",
            usize::from(elements) - refus.len(),
            refus.len(),
            raisons.join(", ")
        )
    })
}

/// Pictogramme au-dessus d'un chantier bloqué.
#[derive(Component)]
pub(crate) struct Pictogramme(usize);

/// Pictogrammes des chantiers bloqués les plus proches du centre de la vue, au-dessus d'eux.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pictogrammes(
    mut commands: Commands,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    m: Res<ModelesConstructions>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<CameraPrincipale>>,
    mut noeuds: Query<(&Pictogramme, &mut Node, &Children)>,
    mut icones: Query<&mut crate::icones::Icone>,
    transforms: Query<&GlobalTransform>,
    mut fait: Local<bool>,
) {
    if !*fait {
        *fait = true;
        for k in 0..PICTOGRAMMES {
            commands.spawn((
                Pictogramme(k),
                Node { position_type: PositionType::Absolute, display: Display::None, ..default() },
                GlobalZIndex(-2),
                children![crate::icones::noeud("chantiers", "materiaux", COTE_PICTOGRAMME)],
            ));
        }
        return;
    }
    let (Some(v), Ok((cam, gt)), Ok(f)) = (&vue.0, cameras.single(), fenetres.single()) else { return };
    let loin = globe.actif() || v.distance(f.height()) > PICTOGRAMMES_JUSQU_A;
    let mut bloques: Vec<(f32, Entity, &'static str)> = Vec::new();
    if !loin {
        for (t, l) in &state.0.constructions {
            for c in l {
                let Some(cause) = cause_blocage(c) else { continue };
                let Some((racine, _)) = m.posees.get(&c.numero) else { continue };
                bloques.push((Pos { tile: *t, local: c.local }.distance(v.centre), *racine, cause));
            }
        }
    }
    bloques.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (p, mut n, enfants) in &mut noeuds {
        let place = bloques.get(p.0).and_then(|(_, racine, cause)| {
            let pos = transforms.get(*racine).ok()?.translation() + Vec3::Z * 4.5;
            Some((cam.world_to_viewport(gt, pos).ok()?, *cause))
        });
        match place {
            Some((ecran, cause)) => {
                n.display = Display::Flex;
                let k = crate::accessibilite::echelle_ui();
                n.left = px(ecran.x / k - COTE_PICTOGRAMME / 2.0);
                n.top = px(ecran.y / k - COTE_PICTOGRAMME);
                let voulue = crate::icones::Icone::de("chantiers", cause);
                if let Some(mut i) = enfants.first().and_then(|e| icones.get_mut(*e).ok())
                    && *i != voulue
                {
                    *i = voulue;
                }
            }
            None => {
                if n.display != Display::None {
                    n.display = Display::None;
                }
            }
        }
    }
}

/// Éléments d'une chaîne au plus, le premier compris : un glisser trop long ne pose pas
/// des milliers d'éléments par mégarde.
pub const CHAINE_MAX: usize = 200;

/// Centres d'une chaîne d'éléments de `longueur` × `largeur` (m) au cap `cap` (1/256 de
/// tour depuis l'est), du `premier` vers `vers` : bout à bout le long de l'axe de
/// l'élément, ou flanc contre flanc en travers, selon l'axe le plus proche du glisser.
/// Le premier en tête ; [`CHAINE_MAX`] éléments au plus.
pub fn chaine(premier: Pos, cap: u8, longueur: f32, largeur: f32, vers: Pos) -> Vec<Pos> {
    let [ax, ay] = Emprise::new(premier, cap, longueur, largeur).axe;
    let d = premier.vector_to(vers);
    let (le_long, en_travers) = (d[0] * ax + d[1] * ay, -d[0] * ay + d[1] * ax);
    let (dir, pas, distance) = if le_long.abs() >= en_travers.abs() {
        ([ax, ay], longueur, le_long)
    } else {
        ([-ay, ax], largeur, en_travers)
    };
    if pas <= 0.0 {
        return vec![premier];
    }
    let n = ((distance.abs() / pas).round() as usize).min(CHAINE_MAX - 1);
    let s = distance.signum();
    (0..=n).map(|k| premier.offset([dir[0] * pas * s * k as f32, dir[1] * pas * s * k as f32])).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::catalogue::{ClasseItineraire, Contenu, IdItineraire, IdUnite, Obstacle, Solidite, TypeUnite};
    use beta1_common::geo::TileId;

    pub(crate) const ICI: Pos = Pos { tile: TileId { ix: 396, iy: 6931 }, local: [0.0, 0.0] };

    #[test]
    fn chaine_bout_a_bout_et_en_travers() {
        // Cap 0 : l'axe de l'élément va vers l'est. Glisser de 5 m vers l'est : 1,8 m par élément.
        let bout = chaine(ICI, 0, 1.8, 0.86, ICI.offset([5.0, 0.3]));
        assert_eq!(bout.len(), 4);
        assert!((ICI.distance(bout[3]) - 5.4).abs() < 1e-3);
        // Vers le sud : flanc contre flanc, 0,86 m par élément.
        let travers = chaine(ICI, 0, 1.8, 0.86, ICI.offset([0.2, -2.0]));
        assert_eq!(travers.len(), 3);
        assert!((travers[2].local[1] - -1.72).abs() < 1e-3 && travers[2].local[0].abs() < 1e-3);
        // En diagonale (cap 32 : nord-est), les éléments se touchent sans se recouvrir.
        let diag = chaine(ICI, 32, 1.18, 1.18, ICI.offset([10.0, 10.0]));
        assert!((diag[0].distance(diag[1]) - 1.18).abs() < 1e-3);
        // Sur place : le premier seul ; trop loin : borné.
        assert_eq!(chaine(ICI, 0, 1.8, 0.86, ICI).len(), 1);
        assert_eq!(chaine(ICI, 0, 1.0, 1.0, ICI.offset([400.0, 0.0])).len(), CHAINE_MAX);
    }

    /// Conteneurs (0) et HESCO (1) sur deux niveaux, murs (2), réparation de pont (3), fosse commune
    /// de cent places (4).
    pub(crate) fn catalogue() -> Catalogue {
        catalogue_de(types())
    }

    pub(crate) fn types() -> Vec<TypeConstruction> {
        let c = |id: &str, l, w, h, niveaux| TypeConstruction {
            id: id.into(),
            categorie: Categorie::Defenses,
            longueur: l,
            largeur: w,
            hauteur: h,
            niveaux,
            cout: vec![],
            batisseurs: vec![IdUnite(0)],
            regiments: vec![],
            batisseurs_min: 1,
            duree: 60.0,
            portee_materiaux: 300.0,
            franchissable: false,
            terrassement: None,
            pont: None,
            piste: None,
            emplacement: None,
            hopital: None,
            logement: None,
            atelier: None,
            poste: None,
            electrique: None,
            traitement: None,
            remise: None,
            solidite: Solidite { points: 3600.0, seuils: [5.0, 15.0], demontage: 0.5, recuperation: 0.25 },
            obstacle: Obstacle { cout: 40, traversee: None, porte: false },
            depot: None,
        };
        vec![
            c("conteneur", 6.0, 2.4, 2.9, 2),
            c("hesco", 1.2, 1.2, 1.1, 2),
            c("mur", 3.0, 0.5, 2.0, 1),
            TypeConstruction { remise: Some(Remise::Pont), ..c("reparation-pont", 10.0, 10.0, 0.5, 1) },
            TypeConstruction {
                traitement: Some(Traitement {
                    debit: 240.0,
                    portee: 5000.0,
                    combustible: None,
                    capacite: Some(100),
                    fumee: 0.0,
                    moral: 1.5,
                }),
                ..c("tombes", 12.0, 5.0, 0.8, 1)
            },
        ]
    }

    /// Le même, avec ces constructions-là.
    pub(crate) fn catalogue_de(constructions: Vec<TypeConstruction>) -> Catalogue {
        Catalogue::new(Contenu {
            mods: vec![("base".into(), "0".into())],
            itineraires: vec![ClasseItineraire {
                id: "pieton".into(),
                masse_t: 0,
                largeur_dm: 1,
                hauteur_dm: 1,
                chenille: false,
                vmax: [5; 7],
                pluie: 1.0,
                neige: 1.0,
            }],
            unites: vec![TypeUnite {
                id: "sapeur".into(),
                itineraire: IdItineraire(0),
                vitesse_marche: 1.4,
                vitesse_course: 3.5,
                armes: vec![],
                vehicule: None,
                seuil_alerte: 0.25,
                sanitaire: false,
                reaffectation: None,
                infirmier: false,
                civil: false,
                guidage: 0.0,
                reconnaissance: 0.0,
                experience: 0.0,
                inventaire: None,
                vue_de_nuit: None,
                optique: false,
                abri: beta1_common::catalogue::Abri { menace: 1.0, rayon_menace: 60.0, pertes: 0.5, portee: 150.0 },
            }],
            constructions,
            ..Default::default()
        })
        .unwrap()
    }

    pub(crate) fn vue(numero: u32, pos: Pos, genre: u16, cap: u8, niveau: u8) -> Vue {
        Vue { numero, pos, genre, cap, niveau, avancement: BATIE, ouvrage: None }
    }

    #[test]
    fn la_fosse_sous_le_curseur_et_son_remplissage() {
        use beta1_common::protocol::{DepotVue, FosseVue};
        let fosse = ConstructionVue {
            numero: 7,
            genre: 4,
            local: ICI.local,
            cap: 0,
            niveau: 0,
            avancement: BATIE,
            drapeaux: 0,
            vie: beta1_common::protocol::INTACTE,
        };
        let depot = |pos, corps| DepotVue {
            numero: 1,
            pos,
            rayon: 15.0,
            stocks: vec![],
            emballes: vec![],
            conteneurs: vec![],
            mairie: false,
            ferme: false,
            ruine: None,
            navire: None,
            fosse: Some(FosseVue { corps, capacite: 100 }),
        };
        let mut s = crate::state::ClientState {
            catalogue: Some(catalogue()),
            constructions: [(ICI.tile, vec![fosse])].into(),
            depots: vec![depot(ICI, 99), depot(ICI.offset([80.0, 0.0]), 100)],
            ..Default::default()
        };
        let (v, t) = site_sous(&s, ICI.offset([3.0, 1.0])).unwrap();
        assert_eq!((v.numero, t.fosse()), (7, true));
        assert!(site_sous(&s, ICI.offset([20.0, 0.0])).is_none());
        assert!(!fosse_pleine(&s, &v), "la fosse pleine est une autre");
        s.depots[0] = depot(ICI, 100);
        assert!(fosse_pleine(&s, &v));
    }

    #[test]
    fn accroche_bout_a_bout_et_dessus() {
        let cat = catalogue();
        let plat = |_: Pos| Some(10.0);
        let voisins = [vue(1, ICI, 1, 0, 0)];
        // Près du bout est d'un HESCO : accroché bout à bout, au même cap.
        let p = placer(&cat, 1, ICI.offset([1.5, 0.2]), 10, false, &voisins, &[], plat).unwrap();
        assert_eq!(p.accroche, Accroche::Cote(1));
        assert!((ICI.vector_to(p.pos)[0] - 1.2).abs() < 1e-4);
        assert_eq!(p.cap, 0);
        assert!(p.refus.is_none());
        // Alt : pose libre, au curseur, au cap libre ; elle recouvre le voisin, refusée.
        let p = placer(&cat, 1, ICI.offset([0.5, 0.0]), 40, true, &voisins, &[], plat).unwrap();
        assert_eq!((p.accroche, p.cap), (Accroche::Libre, 40));
        assert!(p.refus.is_some());
        // Sur le HESCO : empilé au niveau 1, sa base un étage plus haut.
        let p = placer(&cat, 1, ICI.offset([0.1, 0.1]), 0, false, &voisins, &[], plat).unwrap();
        assert_eq!((p.accroche, p.niveau, p.pos), (Accroche::Dessus, 1, ICI));
        assert!((p.base - 11.1).abs() < 1e-4);
        // Deux niveaux au plus : sur une pile complète, plus de dessus.
        let pile = [vue(1, ICI, 1, 0, 0), vue(2, ICI, 1, 0, 1)];
        let p = placer(&cat, 1, ICI.offset([0.1, 0.1]), 0, false, &pile, &[], plat).unwrap();
        assert_ne!(p.accroche, Accroche::Dessus);
        // Un zombie dans l'emprise : refusé.
        let p = placer(&cat, 0, ICI.offset([20.0, 0.0]), 0, false, &[], &[ICI.offset([20.5, 0.5])], plat).unwrap();
        assert_eq!(p.refus, Some("Emprise occupée par des zombies"));
    }

    /// Un filet se pose par-dessus une autre construction, au curseur, et s'aligne sur un filet.
    #[test]
    fn un_filet_passe_par_dessus() {
        let mut contenu = catalogue().contenu().clone();
        let filet = TypeConstruction {
            id: "filet".into(),
            franchissable: true,
            longueur: 12.0,
            largeur: 8.0,
            hauteur: 3.0,
            ..contenu.constructions[2].clone()
        };
        contenu.constructions.insert(1, filet);
        let cat = Catalogue::new(contenu).unwrap();
        let plat = |_: Pos| Some(10.0);
        let conteneur = vue(1, ICI, 0, 0, 0);
        let p = placer(&cat, 1, ICI.offset([1.0, 0.5]), 0, false, &[conteneur], &[], plat).unwrap();
        assert_eq!((p.accroche, p.refus), (Accroche::Libre, None));
        let filet = vue(2, ICI, 1, 0, 0);
        let p = placer(&cat, 1, ICI.offset([11.0, 0.5]), 0, false, &[conteneur, filet], &[], plat).unwrap();
        assert_eq!((p.accroche, p.refus), (Accroche::Cote(1), None));
        // Sous le filet, un mur se pose aussi.
        let p = placer(&cat, 3, ICI.offset([4.5, 3.0]), 0, false, &[filet], &[], plat).unwrap();
        assert_eq!((p.accroche, p.refus), (Accroche::Libre, None));
    }

    #[test]
    fn refus_du_terrain() {
        let cat = catalogue();
        let plat = |_: Pos| Some(10.0);
        // Un HESCO libre en ICI : sa case centrale est dans l'eau.
        let eau = beta1_common::emprise::Emprise::de(&cat.constructions()[1], ICI, 0).cases()[0];
        let terrain = |t: TileId, k: usize| Some((t, k) != eau);
        let p = placer(&cat, 1, ICI, 0, true, &[], &[], plat).unwrap();
        assert!(terrain_refuse(&cat, &p, &[], terrain));
        // Tile pas chargée : on ne sait pas, on laisse le serveur juger.
        assert!(!terrain_refuse(&cat, &p, &[], |_, _| None));
        // Sur un voisin bâti qui couvre la case : elle compte comme libre.
        let voisin = [vue(1, ICI.offset([0.5, 0.0]), 1, 0, 0)];
        let q = Placement { pos: ICI, ..p.clone() };
        assert!(!terrain_refuse(&cat, &q, &voisin, terrain));
        // Empilé : le terrain n'y est pour rien.
        let haut = Placement { niveau: 1, ..p.clone() };
        assert!(!terrain_refuse(&cat, &haut, &[], terrain));
        // Une réparation de pont se pose sur le tablier, au-dessus de l'eau (B-05).
        let reparation = Placement { genre: 3, ..p };
        assert!(!terrain_refuse(&cat, &reparation, &[], |_, _| Some(false)));
    }

    #[test]
    fn coin_de_mur() {
        let cat = catalogue();
        let plat = |_: Pos| Some(10.0);
        // Un mur de 3 × 0,5 m, axe vers l'est : de -1,5 à 1,5 m en x, de -0,25 à 0,25 m en y.
        let voisins = [vue(1, ICI, 2, 0, 0)];
        let curseur = ICI.offset([1.9, 1.2]);
        // Cap choisi au même quart que le mur : dans son prolongement, au même cap.
        let p = placer(&cat, 2, curseur, 0, false, &voisins, &[], plat).unwrap();
        assert_eq!((p.accroche, p.cap), (Accroche::Cote(2), 0));
        let d = ICI.vector_to(p.pos);
        assert!((d[0] - 3.0).abs() < 1e-4 && d[1].abs() < 1e-4, "{d:?}");
        // Un quart de tour : contre le bout du mur, à angle droit, aligné sur son flanc sud
        // (de -0,25 à 2,75 m en y) : un coin en L, sans recouvrement.
        let p = placer(&cat, 2, curseur, QUART, false, &voisins, &[], plat).unwrap();
        assert_eq!((p.accroche, p.cap), (Accroche::Cote(2), QUART));
        let d = ICI.vector_to(p.pos);
        assert!((d[0] - 1.75).abs() < 1e-4 && (d[1] - 1.25).abs() < 1e-4, "{d:?}");
        assert!(p.refus.is_none());
        // Le cap choisi n'a pas à tomber juste : arrondi au quart de tour le plus proche du voisin.
        let p = placer(&cat, 2, curseur, 80, false, &voisins, &[], plat).unwrap();
        assert_eq!(p.cap, QUART);
        // Mur voisin tourné de 45° : l'élément suit son orientation, au quart près.
        let biais = [vue(1, ICI, 2, 32, 0)];
        let p = placer(&cat, 2, ICI.offset([1.0, 1.2]), 32 + QUART, false, &biais, &[], plat).unwrap();
        assert_eq!((p.accroche, p.cap), (Accroche::Cote(2), 32 + QUART));
    }

    #[test]
    fn ligne_jugee_element_par_element() {
        let cat = catalogue();
        let plat = |_: Pos| Some(10.0);
        let partout = |_: TileId, _: usize| Some(true);
        let premier = placer(&cat, 1, ICI, 0, true, &[], &[], plat).unwrap();
        let centres = |pas: f32, n: usize| (0..n).map(|k| ICI.offset([pas * k as f32, 0.0])).collect::<Vec<_>>();
        let refus = |v: &[Placement]| v.iter().map(|p| p.refus).collect::<Vec<_>>();
        // HESCO bout à bout : toute la ligne passe.
        let v = valider_ligne(&cat, &premier, &centres(1.2, 4), &[], &[], plat, partout);
        assert_eq!(refus(&v), [None; 4]);
        // Trop serrés : chacun est jugé avec ceux posés avant lui ; un refusé ne gêne pas le suivant.
        let v = valider_ligne(&cat, &premier, &centres(0.6, 3), &[], &[], plat, partout);
        assert_eq!(refus(&v), [None, Some("Emprise occupée par une construction"), None]);
        // Une construction déjà là.
        let voisins = [vue(1, ICI.offset([4.0, 0.0]), 1, 0, 0)];
        let v = valider_ligne(&cat, &premier, &centres(4.0, 3), &voisins, &[], plat, partout);
        assert_eq!(refus(&v), [None, Some("Emprise occupée par une construction"), None]);
        // Un zombie sous le troisième (des cases de 2 m à part : 4 m d'écart).
        let v = valider_ligne(&cat, &premier, &centres(4.0, 3), &[], &[ICI.offset([8.1, 0.1])], plat, partout);
        assert_eq!(refus(&v), [None, None, Some("Emprise occupée par des zombies")]);
        // L'eau sous le deuxième.
        let eau = beta1_common::emprise::Emprise::de(&cat.constructions()[1], ICI.offset([4.0, 0.0]), 0).cases();
        let terre = |t: TileId, k: usize| Some(!eau.contains(&(t, k)));
        let v = valider_ligne(&cat, &premier, &centres(4.0, 3), &[], &[], plat, terre);
        assert_eq!(refus(&v), [None, Some("Sur l'eau, un bâtiment ou hors de la zone"), None]);
    }

    #[test]
    fn ligne_au_niveau_du_dessus() {
        let cat = catalogue();
        let plat = |_: Pos| Some(10.0);
        let partout = |_: TileId, _: usize| Some(true);
        // Trois HESCO au sol tous les 4 m, le dernier déjà surmonté.
        let x = |m: f32| ICI.offset([m, 0.0]);
        let voisins =
            [vue(1, x(0.0), 1, 0, 0), vue(2, x(4.0), 1, 0, 0), vue(3, x(8.0), 1, 0, 0), vue(4, x(8.0), 1, 0, 1)];
        let premier = placer(&cat, 1, ICI.offset([0.1, 0.1]), 0, false, &voisins, &[], plat).unwrap();
        assert_eq!((premier.accroche, premier.niveau), (Accroche::Dessus, 1));
        // Le curseur à 20 cm du centre du dessous : l'élément se pose sur lui.
        let centres = [x(0.0), ICI.offset([4.2, 0.1]), x(8.0), x(12.0), x(0.0)];
        let v = valider_ligne(&cat, &premier, &centres, &voisins, &[], plat, partout);
        let refus: Vec<_> = v.iter().map(|p| p.refus).collect();
        assert_eq!(
            refus,
            [
                None,
                None,
                Some("Déjà un élément à ce niveau"),
                Some("Rien dessous"),
                Some("Déjà un élément à ce niveau")
            ]
        );
        assert_eq!((v[1].pos, v[1].accroche), (x(4.0), Accroche::Dessus));
        assert!((v[1].base - 11.1).abs() < 1e-4, "un étage au-dessus du sol : {}", v[1].base);
    }

    /// Un seul niveau de détail se voit à la fois, et toujours un jusqu'à la distance de fin.
    #[test]
    fn un_niveau_a_chaque_distance() {
        for x in FICHIERS.map(distances) {
            for d in [0.0, 20.0, x.loin - 0.1, x.loin, x.loin + 0.1, 1100.0, 2500.0] {
                let vus: Vec<usize> = (0..2).filter(|&n| portee(n, true, x).is_visible_at_all(d)).collect();
                let attendu = if d < x.fin { vec![usize::from(d >= x.loin)] } else { vec![] };
                assert_eq!(vus, attendu, "{d} m");
                assert_eq!(portee(0, false, x).is_visible_at_all(d), d < x.fin, "{d} m, sans niveau lointain");
            }
        }
    }

    #[test]
    fn quarts_de_tour() {
        for v in [0u8, 45, 200] {
            for q in 0..4u8 {
                assert_eq!(quarts_depuis(v, v.wrapping_add(QUART * q)), q);
                // R accroché : un quart de plus depuis l'orientation montrée.
                assert_eq!(quarts_depuis(v, v.wrapping_add(QUART * q).wrapping_add(QUART)), (q + 1) % 4);
            }
        }
        assert_eq!(quarts_depuis(0, 31), 0);
        assert_eq!(quarts_depuis(0, 33), 1);
        assert_eq!(quarts_depuis(10, 0), 0);
    }

    #[test]
    fn remblai_sur_une_pente() {
        let cat = catalogue();
        // Pente de 50 % vers l'est : la base est au coin le plus haut, à l'ouest.
        let pente = |p: Pos| Some(-0.5 * ICI.vector_to(p)[0]);
        let p = placer(&cat, 0, ICI, 0, true, &[], &[], pente).unwrap();
        assert!((p.base - 1.5).abs() < 1e-4, "{}", p.base);
        // Coin bas 3 m sous la base, coin haut à niveau : 1,5 m de moyenne sur 6 × 2,4 m.
        assert!((p.remblai - 21.6).abs() < 1e-3, "{}", p.remblai);
        // Sans relief chargé, la base est au sol du curseur (0 ici), sans remblai.
        let p = placer(&cat, 0, ICI, 0, true, &[], &[], |_| None).unwrap();
        assert_eq!((p.base, p.remblai), (0.0, 0.0));
    }

    #[test]
    fn maj_pour_empiler() {
        let cat = catalogue();
        let plat = |_: Pos| Some(10.0);
        let voisins = [vue(1, ICI, 1, 0, 0)];
        // Sur le HESCO sans Maj : à côté de lui, au sol ; avec Maj : dessus.
        let p = placer_avec(&cat, 1, ICI.offset([0.1, 0.1]), 0, false, false, &voisins, &[], plat).unwrap();
        assert_eq!(p.niveau, 0);
        assert!(matches!(p.accroche, Accroche::Cote(1)));
        let p = placer_avec(&cat, 1, ICI.offset([0.1, 0.1]), 0, false, true, &voisins, &[], plat).unwrap();
        assert_eq!((p.accroche, p.niveau), (Accroche::Dessus, 1));
    }

    #[test]
    fn accuses_en_mots() {
        assert_eq!(accuse(20, &[]), None);
        let refus = [(3, RefusChantier::Occupee), (4, RefusChantier::Occupee), (9, RefusChantier::Terrain)];
        assert_eq!(
            accuse(20, &refus).unwrap(),
            "17 chantiers posés, 3 refusés : emprise prise (2), eau, bâtiment ou hors de la zone (1)"
        );
        assert_eq!(accuse(1, &[(0, RefusChantier::Piste)]).unwrap(), "Chantier refusé : aucune piste à portée (1)");
    }
}
