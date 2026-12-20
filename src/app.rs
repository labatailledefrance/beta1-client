//! Application Bevy du client : caméra 3D en orbite au-dessus du
//! territoire, carte d'état-major, population et densités en couches plates,
//! globe au dézoom (C-02, C-03) ; zombies et unités en traits ; ligne d'état du
//! serveur et des données, dans la police de l'interface chargée depuis la
//! publication d'assets.
//!
//! Commandes : flèches ou ZQSD pour se déplacer, glisser à la souris, molette
//! ou pavé tactile pour l'échelle (vers le curseur), bouton du milieu ou Alt +
//! glisser pour tourner autour du point visé (de près) ; liste ou touches 1 à 6 pour voler vers un
//! territoire, par le globe. Unités : clic pour en choisir une, Maj + clic
//! pour ajouter, Maj + glisser pour un rectangle ; clic droit pour y envoyer la
//! sélection, T pour qu'elle tienne.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use bevy::asset::{AssetMetaCheck, RenderAssetUsages};
use bevy::image::ImageSampler;
use bevy::math::DVec3;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use beta1_common::geo::{Pos, TileId};
use beta1_common::geodesie;
use beta1_common::protocol::{CASES_DENSITE, TICKS_PER_SECOND};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};
use bevy::ui::RelativeCursorPosition;
use bevy::window::WindowPlugin;

use crate::carte;
use crate::chargement::{Chargement, Etape};
use crate::densite;
use crate::designation::{self, Contexte, Designation, Eclats, Geste, Objet, Prevision};
use crate::donnees::{self, EtatDonnees, Publications};
use crate::globe::{self, G0, Globe, Passage, Vol};
use crate::lancement::{Etat, Lancement, Relance};
use crate::maillage::{self, Brut};
use crate::plages;
use crate::population::Population;
use crate::rendu::{self, MatGlobe, MatPlat, RenduPlugin};
use crate::reseau::{Connection, Echec, NetEvent, Reponse, Requetes, server_url};
use crate::selection::{self, Selection, Textes};
use crate::state::{ClientState, ConnectionStatus, hello};
use crate::terrain::Terrain;
use crate::territoires::{self, Territoire};
use crate::vue::{Vue, lisse};

/// Ce que lance l'application : le jeu, ou l'éditeur de scénario ([`crate::editeur`]).
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Le jeu : interface, ordres, unités et zombies du serveur.
    #[default]
    Jeu,
    /// L'éditeur de scénario : le monde (relief, bâtiments, arbres, carte, globe) et la
    /// caméra, sans l'interface du jeu ni ce que le serveur simule (zombies, unités,
    /// sons) ; ni écran d'ouverture ni introduction. L'éditeur pose ses propres modèles
    /// entre [`EtapeImage::Dessin`] et [`EtapeImage::Modeles`].
    Editeur,
}

/// Condition des systèmes du jeu seul (ordres, sélection, vue envoyée au serveur).
pub(crate) fn en_jeu(m: Res<Mode>) -> bool {
    *m == Mode::Jeu
}

/// Étapes de l'image où l'éditeur de scénario s'insère.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum EtapeImage {
    /// Traits au sol et poses des modèles d'après l'état du serveur : [`crate::vehicules::PosesVehicules`]
    /// est rempli à la fin de cette étape ; l'éditeur y ajoute les siennes juste après.
    Dessin,
    /// Modèles posés d'après les poses.
    Modeles,
}

#[derive(Resource, Default)]
pub struct StateRes(pub ClientState);

#[derive(Resource, Default)]
pub(crate) struct DonneesRes(pub(crate) EtatDonnees);

/// Le serveur de ce processus (F-04, H-01, H-06) : un seul pour toute sa vie ; en changer
/// relance le client.
#[derive(Resource)]
pub(crate) struct ServeurRes {
    /// Menu principal ou partie rejointe directement.
    pub(crate) lancement: Lancement,
    /// Adresse du serveur de données (`hôte[:port]`).
    pub(crate) adresse: String,
    /// État lu par `GET /etat`, et latence (ms) ; `None` tant qu'il n'est pas revenu.
    pub(crate) etat: Option<Result<(Etat, u32), String>>,
    /// Partie ouverte (WebSocket) : dès le lancement direct, ou sur Jouer au menu.
    pub(crate) partie: bool,
    /// `publications.json` reçue, et quand : elle attend l'état (le scénario) pour choisir
    /// le dossier du cache.
    publications: Option<(Publications, f32)>,
    sonde: Mutex<Receiver<ReponseSonde>>,
}

/// Réponse de la sonde de `GET /etat` : l'état et la latence (ms).
type ReponseSonde = ((), Result<(Etat, u32), String>);

/// Racine de l'écran de chargement, hors sa barre.
type FiltreEcran = (With<Ecran>, Without<EcranBarre>);

impl ServeurRes {
    /// Le menu principal est affiché : aucune partie ouverte.
    pub(crate) fn au_menu(&self) -> bool {
        self.lancement.menu() && !self.partie
    }

    /// Scénario du serveur, d'après son état (vide s'il n'est pas connu).
    pub(crate) fn scenario(&self) -> &str {
        self.etat.as_ref().and_then(|e| e.as_ref().ok()).map_or("", |(e, _)| e.scenario.as_str())
    }
}

/// Condition : le menu principal est affiché.
pub(crate) fn au_menu(s: Res<ServeurRes>) -> bool {
    s.au_menu()
}

/// Condition : une partie est ouverte (ou en ouverture), pas le menu.
pub(crate) fn hors_menu(s: Res<ServeurRes>) -> bool {
    !s.au_menu()
}

/// Ouvre la partie sur le serveur de ce processus (Jouer, au menu) : WebSocket, poignée de
/// main ; l'écran de chargement, puis l'introduction, prennent la suite.
pub(crate) fn ouvrir_partie(world: &mut World) {
    crate::interface::menu::effacer_la_scene(world);
    match Connection::open(&server_url(), hello()) {
        Ok(c) => world.insert_non_send(c),
        Err(e) => error!("WebSocket : {e:?}"),
    }
    world.resource_mut::<ServeurRes>().partie = true;
    // La caméra de départ vient du serveur.
    world.resource_mut::<VueRes>().0 = None;
}

/// Relance le client (autre serveur, retour au menu), puis ferme celui-ci.
pub(crate) fn relancer(r: &Relance, sortie: &mut MessageWriter<AppExit>) {
    match crate::lancement::relancer(r) {
        Ok(()) => {
            sortie.write(AppExit::Success);
        }
        Err(e) => error!("relance du client : {e}"),
    }
}

/// Écran de chargement du démarrage ; chaque module y note son étape.
#[derive(Resource, Default)]
pub struct ChargementRes(pub(crate) Chargement);

/// Condition des commandes du joueur : l'écran de chargement est fermé.
pub fn jeu_ouvert(c: Res<ChargementRes>) -> bool {
    c.0.ferme
}

/// Écran d'ouverture (module `ouverture`) : polices reçues, fondu.
#[derive(Resource, Default)]
pub(crate) struct OuvertureRes {
    /// Publication lue, rendue au reste du client (`DonneesRes`) une fois les polices reçues :
    /// tout le reste du chargement l'attend.
    attente: Option<Publications>,
    /// Réponses des polices reçues, chargées ou non (trois en tout).
    polices: u8,
    /// Poignées des polices, réservées à la demande, remplies à la réception.
    poignees: Option<[Handle<Font>; POLICES as usize]>,
    /// Instant de l'ouverture, recalé quand le joueur passe l'écran.
    debut: Option<f32>,
    /// Écran fermé, une fois pour toutes : l'écran de chargement prend la suite.
    pub(crate) fini: bool,
}

/// Polices de l'interface demandées.
const POLICES: u8 = 4;

impl OuvertureRes {
    /// Polices reçues (chargées ou non) : l'écran peut s'ouvrir.
    fn pret(&self) -> bool {
        self.polices >= POLICES
    }
}

/// Écran d'ouverture : racine opaque, posée dès la première image.
#[derive(Component)]
struct Ouverture;

/// Texte de l'écran d'ouverture, et sa couleur pleine : son opacité suit le fondu.
#[derive(Component)]
struct Fondu(Color);

/// Introduction (module `introduction`), après l'écran de chargement, qu'elle ferme.
#[derive(Resource, Default)]
struct IntroductionRes {
    /// Début (recalé quand le joueur passe un texte) ; `None` tant que le chargement n'est pas fini.
    debut: Option<f32>,
    /// Textes du catalogue, pris au début.
    textes: Vec<String>,
    /// Voile noir posé sur l'écran de chargement.
    voile: Option<Entity>,
    /// Texte affiché : son entité, et son rang.
    texte: Option<(Entity, usize)>,
}

/// Voile du fondu au noir de l'introduction.
#[derive(Component)]
struct Voile;

/// Texte de l'introduction.
#[derive(Component)]
struct TexteIntroduction;

/// Consigne de l'introduction (Entrée pour la passer), en fondu avec le voile.
#[derive(Component)]
struct AideIntroduction;

/// Écran de chargement : racine, lignes des étapes, barre d'avancement.
#[derive(Component)]
struct Ecran;

#[derive(Component)]
struct EcranLignes;

#[derive(Component)]
struct EcranBarre;

/// Caméra, une fois la position de départ reçue du serveur.
#[derive(Resource, Default)]
pub struct VueRes(pub Option<Vue>);

/// Globe : repère, vol en cours, morceaux posés.
#[derive(Resource, Default)]
pub struct GlobeRes {
    pub(crate) globe: Option<Globe>,
    vol: Option<Vol>,
    /// Morceaux du globe et leur centre ECEF, une fois le masque des terres reçu.
    morceaux: Vec<(Entity, DVec3)>,
}

impl GlobeRes {
    /// Le globe est affiché (vue de loin) : pas de sol sous le curseur.
    pub fn actif(&self) -> bool {
        self.globe.as_ref().is_some_and(|g| g.actif)
    }
}

/// Une couche plate : entité, image, matériau, et maillage drapé (s'il a été fait).
struct Couche {
    entite: Entity,
    image: Handle<Image>,
    materiau: Handle<MatPlat>,
    drape: Option<(Handle<Mesh>, DVec3)>,
}

/// Couche de densité : une couche par tile reçue.
#[derive(Resource, Default)]
struct Couches {
    tiles: BTreeMap<TileId, Couche>,
    /// (version des densités, centre, rayon masqué) de la dernière peinture.
    peinte: Option<(u64, Pos, f32)>,
}

/// Pixels de la population de chaque zone : (zone, pixels RGBA).
type PixelsZones = Vec<(u8, Vec<u8>)>;

/// Population de toutes les tiles : une couche par zone de projection.
#[derive(Resource, Default)]
pub(crate) struct CouchesPopulation {
    /// Partagée avec les peintures en tâche de fond (index national compris).
    pub(crate) population: Option<Arc<Population>>,
    zones: BTreeMap<u8, Couche>,
    /// (version des comptes, version des densités) de la dernière peinture posée.
    peinte: Option<(u64, u64)>,
    /// Peinture en cours, en tâche de fond, et les versions qu'elle peint.
    peinture: Option<((u64, u64), Task<PixelsZones>)>,
}

/// Carré unité (1 × 1 m dans le plan XY, tourné vers +Z), partagé par les couches à plat.
#[derive(Resource)]
struct Quad(Handle<Mesh>);

/// Densités gardées jusqu'à cette distance de la caméra (m).
const OUBLI_DENSITES: f32 = 12_000.0;

/// Vitesse de déplacement au clavier (pixels par seconde).
const VITESSE_CLAVIER: f32 = 600.0;
/// Défilement fin (pavé tactile, souris de macOS) : pixels qui valent un cran de molette.
const PIXELS_PAR_CRAN: f32 = 100.0;
/// Crans de zoom au plus par image : l'inertie d'un pavé tactile ne fait pas tout sauter.
const CRANS_MAX: f32 = 3.0;
/// Vitesse de la caméra bornée (accessibilité, C-08) : crans de zoom par seconde à 100 %,
/// réduits avec le réglage ; sans borne, les crans s'appliquent d'un coup.
const CRANS_PAR_SECONDE: f32 = 16.0;
/// Rayon de l'anneau aux pieds d'un zombie qui chasse, et d'un soldat qui n'est pas choisi (m).
const ANNEAU_PIEDS: f32 = 0.6;
/// Rayon affiché d'un zombie : au moins 0,4 m, au moins 1 pixel.
const RAYON_ZOMBIE: f32 = 0.4;
const PIXELS_ZOMBIE: f32 = 1.0;
/// Au-delà de cette échelle (m par pixel), plus de zombies individuels : la densité partout.
const ECHELLE_FOULE: f32 = 5.0;
/// Premier niveau de la carte drapé sur le globe (32 km) : en dessous, il serait trop fin pour la vue.
const N_DRAPE: u32 = 5;
/// Tuiles de la carte au plus par territoire sur le globe.
const TUILES_GLOBE: usize = 96;
/// Sous cette distance (m), le globe n'est pas dessiné (la carte le couvre).
const GLOBE_MIN: f32 = 30_000.0;

/// Police de l'interface, une fois sa publication connue.
#[derive(Resource)]
pub(crate) struct Police(pub(crate) Handle<Font>);

/// Requêtes HTTP en cours.
#[derive(Clone, Copy)]
enum Requete {
    Publications,
    ManifesteTiles,
    ManifesteAssets,
    Index,
    Monde,
    /// Index d'un paquet de la carte (niveau, bx, by).
    PaquetCarte(u32, i32, i32),
    /// Tuile de la carte (niveau, x, y).
    TuileCarte(u32, i32, i32),
    /// Paquet entier de la carte (niveau, bx, by), préchargé au démarrage.
    PaquetComplet(u32, i32, i32),
    /// Plage regroupant plusieurs tuiles d'un paquet (numéro dans `CarteRes::plages`).
    PlageCarte(u32),
    /// Police de l'interface : 0 DotGothic16 (repli), 1 texte, 2 titres. Par nos requêtes,
    /// comme le reste : bornées, réessayées après un 429, gardées dans le cache disque.
    Police(u8),
}

/// Index d'un paquet de la carte : demandé, absent, ou (x, y) → (décalage, taille).
enum IndexPaquet {
    Demande,
    Absent,
    Pret(BTreeMap<(i32, i32), (u64, u64)>),
}

/// Carte de fond : paquets connus, tuiles en cache (une couche chacune).
#[derive(Resource, Default)]
pub(crate) struct CarteRes {
    /// Paquets qui existent (depuis l'index national) ; `None` tant qu'il n'est pas lu.
    existants: Option<std::collections::BTreeSet<(u32, i32, i32)>>,
    paquets: BTreeMap<(u32, i32, i32), IndexPaquet>,
    tuiles: carte::Cache<TuileCarte>,
    en_cours: std::collections::BTreeSet<carte::Cle>,
    absentes: std::collections::BTreeSet<carte::Cle>,
    /// Réponses reçues, traitées par `carte_recevoir`.
    recues: Vec<(Requete, Reponse)>,
    /// Paquets entiers des niveaux de 32 km et plus (15 Mo pour la France),
    /// préchargés au démarrage : leurs tuiles se lisent ici, sans requête.
    complets: BTreeMap<(u32, i32, i32), Vec<u8>>,
    /// Paquets entiers demandés, et reçus (ou absents) ; `None` avant le lancement.
    nationaux: Option<(u32, u32)>,
    /// Paquets entiers encore à demander (les plus grossiers à la fin, pris d'abord), et demandés.
    a_precharger: Vec<(u32, i32, i32)>,
    lances: u32,
    /// Tuiles prêtes sur les tuiles voulues, tant que l'écran de chargement est ouvert.
    depart: Option<(u32, u32)>,
    /// Requêtes HTTP en vol (index de paquets et plages).
    en_vol: usize,
    /// Plages en vol : numéro → (tuile, décalage, taille) de chaque tuile couverte.
    plages: BTreeMap<u32, Morceaux>,
    prochaine: u32,
}

/// Une tuile de la carte posée : sa couche, la commune de chaque pixel (vue contrôle) et la
/// couche de la vue contrôle, avec la version des communes à laquelle elle a été peinte.
struct TuileCarte {
    base: Couche,
    communes: Arc<crate::controle::CommunesTuile>,
    controle: Option<(Couche, u64)>,
}

/// Tuiles de la vue contrôle repeintes par image au plus.
const CONTROLE_PAR_IMAGE: usize = 6;

/// Tuiles lues dans les paquets entiers par image au plus (décodage et image chacune).
const LOCALES_PAR_IMAGE: usize = 8;

/// Tuiles d'une plage : (tuile, décalage, taille).
type Morceaux = Vec<(carte::Cle, u64, u64)>;

/// Tuiles de la carte gardées (≈ 250 ko de mémoire graphique chacune).
const TUILES_MAX: usize = 300;
/// Requêtes de la carte en vol au plus (index de paquets et plages).
const EN_VOL_MAX: usize = 6;
/// Paquets entiers en vol au plus : avec la carte, le relief et les fichiers
/// nationaux, 16 requêtes au plus, la limite du serveur de données par adresse IP.
const COMPLETS_EN_VOL: u32 = 3;
/// Tuiles manquantes examinées par image au plus, avant d'être regroupées en plages.
const TUILES_PAR_PASSE: usize = 64;

/// Unités sélectionnées, textes du catalogue, rectangle de sélection en cours.
#[derive(Resource, Default)]
pub(crate) struct SelectionRes {
    pub(crate) selection: Selection,
    pub(crate) textes: Option<Textes>,
    /// Dernier état connu des unités choisies, vues ou non.
    pub(crate) connues: crate::selection::Connues,
    /// Coins (pixels de l'écran) du rectangle de sélection en cours.
    pub(crate) rectangle: Option<(Vec2, Vec2)>,
    /// Un bouton Rejoindre, Embarquer ou Approvisionner attend un clic dans le monde.
    pub(crate) viser: Option<crate::commandement::Ordre>,
    /// Ordre Décontaminer : un clic sur le sol donne le centre de la zone.
    pub(crate) decontaminer: bool,
    /// Ordre Charger : la liste des lots des dépôts est ouverte.
    pub(crate) choisir_lot: bool,
    /// Ordre Charger : lot choisi (dépôt, ressource), qui attend un clic sur la destination.
    pub(crate) lot: Option<(u32, u16)>,
    /// Ordre Ravitailler : la liste des dépôts est ouverte (celle des lots, sinon).
    pub(crate) choisir_depot: bool,
    /// Ordre Charger en navette : recommencer sans fin.
    pub(crate) navette: bool,
    /// Ordre Ravitailler : dépôt choisi, qui attend un clic sur l'unité à tenir ravitaillée.
    pub(crate) ravitailler: Option<u32>,
    /// Navette de débarquement en cours de saisie.
    pub(crate) transborder: Transbordement,
    /// Engins qui la feront, retenus au choix du navire : il n'est plus en vue quand on clique
    /// la grève.
    pub(crate) engins: Vec<u32>,
    /// Navette de largage : la liste des lots est ouverte pour elle.
    pub(crate) largage: bool,
    /// Navette de largage : ressources cochées, du dépôt ouvert dans la liste.
    pub(crate) a_larguer: std::collections::BTreeSet<u16>,
    /// Dépôt ouvert dans la liste des lots (`None` : le plus proche).
    pub(crate) depot_ouvert: Option<u32>,
    /// Bâtiment dont la fiche est ouverte (sa tile, son identifiant) : un clic dessus, sans
    /// unité dessous ; la fiche se montre tant que rien n'est choisi.
    pub(crate) batiment: Option<(beta1_common::geo::TileId, u64)>,
}

impl SelectionRes {
    /// Un ordre attend sa cible dans le monde.
    pub(crate) fn en_saisie(&self) -> bool {
        self.lot.is_some()
            || self.ravitailler.is_some()
            || self.transborder != Transbordement::Non
            || self.decontaminer
            || self.viser.is_some()
    }

    /// Abandonne l'ordre en cours de saisie : un seul à la fois attend sa cible.
    pub(crate) fn abandonner(&mut self) {
        (self.viser, self.decontaminer, self.transborder) = (None, false, Transbordement::Non);
        (self.choisir_lot, self.choisir_depot, self.largage) = (false, false, false);
        (self.lot, self.ravitailler) = (None, None);
    }
}

/// Saisie d'une navette de débarquement (G-06) : un navire, puis une grève.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Transbordement {
    /// Aucune.
    #[default]
    Non,
    /// Un clic désigne le navire à vider.
    Navire,
    /// Navire choisi (son numéro) : un clic désigne la grève.
    Plage(u32),
}

/// Rayon de clic sur une unité (pixels).
const PIXELS_CLIC: f32 = 10.0;
/// Rayon affiché d'une unité : au moins 0,5 m, au moins 3 pixels.
const RAYON_UNITE: f32 = 0.5;
const PIXELS_UNITE: f32 = 3.0;
/// Rayon du rotor d'un aéronef à l'écran, au moins (pixels).
const PIXELS_AERONEF: f32 = 6.0;
/// Taille minimale d'un véhicule à l'écran (pixels de rayon).
const PIXELS_VEHICULE: f32 = 5.0;
/// Mitrailleuse de sabord d'un hélicoptère : à cette distance de son axe et à cette hauteur
/// au-dessus de ses roues (m), celles du NH90.
const PORTE: Vec2 = Vec2::new(2.2, 1.9);
/// Rotation du rotor (rad/s) : assez lente pour se voir.
const VITESSE_ROTOR: f32 = 9.0;

/// Bouton d'un territoire de la liste.
#[derive(Component)]
struct BoutonTerritoire(Territoire);

/// Fond des boutons de territoire : courant, autre.
const FOND_COURANT: Color = crate::interface::charte::AMI_FOND;
const FOND_AUTRE: Color = crate::interface::charte::PANNEAU;

/// Lance le jeu dans sa fenêtre.
pub fn run() {
    application(Mode::Jeu).run();
}

/// Application du client, connectée au serveur (`LBDF_SERVEUR`, `LBDF_WS`), prête à
/// lancer : le jeu, ou la base de l'éditeur de scénario, qui y ajoute ses plugins.
pub fn application(mode: Mode) -> App {
    let titre = match mode {
        Mode::Jeu => "La Bataille de France",
        Mode::Editeur => "La Bataille de France — éditeur de scénario",
    };
    let jeu = mode == Mode::Jeu;
    // Fenêtre agrandie à l'ouverture : l'interface est faite pour 1920 × 1080 (en
    // 1280 × 720, taille par défaut, ses panneaux se recouvrent).
    let mut fenetre = Window { title: titre.into(), ..default() };
    fenetre.set_maximized(true);
    crate::mesure::regler(&mut fenetre);
    let mut app = App::new();
    app.insert_resource(mode);
    // Menu principal, ou partie directe (variables d'essai, relance vers un serveur, éditeur).
    let lancement =
        if jeu { Lancement::de(|k| std::env::var(k).ok().filter(|v| !v.is_empty())) } else { Lancement::Direct };
    let (sortie_sonde, sonde) = std::sync::mpsc::channel();
    if let Some(u) = crate::lancement::url_etat(&server_url()) {
        crate::reseau::sonder((), u, sortie_sonde);
    }
    let partie = !lancement.menu();
    app.insert_resource(ServeurRes {
        lancement,
        adresse: crate::lancement::adresse_de(crate::reseau::base()).unwrap_or_default(),
        etat: None,
        partie,
        publications: None,
        sonde: Mutex::new(sonde),
    });
    app.add_plugins((
        DefaultPlugins
            .set(WindowPlugin { primary_window: Some(fenetre), ..default() })
            // Aucun fichier lu par l'AssetServer de Bevy sur le réseau : tout passe par nos
            // requêtes (bornées, réessayées après un 429, cache disque). Pas de fichiers .meta.
            .set(AssetPlugin { meta_check: AssetMetaCheck::Never, ..default() }),
        RenduPlugin,
        crate::terrain::TerrainPlugin,
        (crate::feux::FeuxPlugin, crate::explosions::ExplosionsPlugin),
        crate::vehicules::VehiculesPlugin,
        crate::constructions::ConstructionsPlugin,
        (crate::foule::FoulePlugin, crate::fantassins::FantassinsPlugin, crate::icones::IconesPlugin),
        crate::carte_lieux::CarteLieuxPlugin,
        crate::calques::CalquesPlugin { jeu },
        crate::mer::MerPlugin,
        crate::ciel_rendu::CielPlugin,
        (crate::pixel::PixelPlugin, crate::volumes::VolumesPlugin, crate::nucleaire::NucleairePlugin),
        crate::daltonisme::DaltonismePlugin,
        crate::interface::InterfacePlugin { jeu },
        crate::mesure::MesurePlugin,
    ))
    // Outils de tournage (mode cinéma, captures, trajectoires de caméra) : au jeu seulement.
    .add_plugins(crate::cinema::CinemaPlugin)
    // Réglages du joueur (graphismes, touches) ; menu d'options au jeu seulement.
    .add_plugins(crate::interface::options::OptionsPlugin { jeu })
    .init_resource::<StateRes>()
    .init_resource::<DonneesRes>()
    .init_resource::<VueRes>()
    .init_resource::<Oeil>()
    .init_resource::<GlobeRes>()
    .init_resource::<Couches>()
    .init_resource::<CouchesPopulation>()
    .init_resource::<CarteRes>()
    .init_resource::<SelectionRes>()
    .init_resource::<ChargementRes>()
    .init_resource::<OuvertureRes>()
    .init_resource::<IntroductionRes>()
    .init_resource::<Extrapolees>()
    .init_resource::<TempsDuJeu>()
    .init_resource::<Designation>()
    .init_resource::<Eclats>()
    .init_gizmo_group::<designation::TraitsDesignes>()
    .init_gizmo_group::<designation::TraitsPossibles>()
    .add_systems(
        Startup,
        (designation::poser_noeuds, crate::curseurs::preparer, crate::avancement::preparer).run_if(en_jeu),
    )
    .insert_resource(ClearColor(crate::interface::charte::ENCRE))
    .add_systems(Startup, setup)
    // Polices posées avant la mise en page : un texte créé dans l'image n'apparaît
    // jamais avec la police par défaut.
    .add_systems(PostUpdate, apply_font.before(bevy::ui::UiSystems::Prepare))
    .add_systems(
        Update,
        (
            poll_network,
            poll_requetes,
            (
                camera_de_depart,
                // Pas de commandes du joueur derrière l'écran de chargement :
                // la caméra reste au départ, là où tout est préchargé.
                commandes.run_if(jeu_ouvert),
                (avancer_temps_du_jeu, extrapoler).chain(),
                crate::interface::suivre,
                voler.run_if(hors_menu),
                passer_globe.run_if(hors_menu),
                (designer, souris_unites).chain().run_if(jeu_ouvert).run_if(en_jeu),
                cadre_selection.run_if(en_jeu),
                (textes_selection, nommer_navires).chain(),
                // L'éditeur n'envoie pas de vue : le serveur ne lui envoie ni zombies ni unités.
                envoyer_vue.run_if(en_jeu),
                envoyer_suivies.run_if(en_jeu),
                placer_camera,
                peindre_densites,
                peindre_population,
                carte_demander,
                (carte_recevoir, peindre_controle).chain(),
                // Boutons des territoires : au jeu seulement (l'éditeur a ses panneaux).
                liste_territoires.run_if(en_jeu),
                choisir_territoire.run_if(jeu_ouvert).run_if(crate::interface::options::menu_ferme),
                placer_couches,
                (dessiner, designer_dessin.run_if(jeu_ouvert).run_if(en_jeu)).chain().in_set(EtapeImage::Dessin),
            )
                .chain()
                .after(poll_network)
                .after(poll_requetes),
            choisir_cache.after(poll_requetes),
            ouverture.after(choisir_cache),
            deconnexion,
            chargement.after(dessiner).after(ouverture),
            introduction.after(chargement),
            crate::vehicules::poser.in_set(EtapeImage::Modeles),
            (
                crate::constructions::charger,
                crate::constructions::afficher,
                crate::constructions::afficher_plateformes,
                crate::constructions::poser_fantome.run_if(jeu_ouvert).run_if(en_jeu),
                crate::constructions::pictogrammes,
            )
                .chain()
                // Après l'éditeur, qui remplit ses poses avant les modèles.
                .in_set(EtapeImage::Modeles),
            (
                designation::suivre_curseur,
                designation::cerner_icone,
                crate::curseurs::appliquer,
                crate::avancement::afficher,
            )
                .after(designer_dessin)
                .run_if(en_jeu),
            crate::foule::poser.after(dessiner),
            crate::fantassins::poser.after(dessiner),
            capture_essai,
            mesurer_unites.after(extrapoler),
        ),
    );
    app.configure_sets(Update, EtapeImage::Dessin.before(EtapeImage::Modeles));
    if jeu {
        app.add_plugins((
            crate::sons::SonsPlugin,
            crate::positions::PositionsPlugin,
            crate::sillage::SillagePlugin,
            crate::controle::ControlePlugin,
        ));
        if app.world().resource::<ServeurRes>().lancement.menu() {
            app.add_plugins(crate::interface::menu::MenuPlugin);
        }
    }
    // Au menu, la partie ne s'ouvre que sur Jouer ([`ouvrir_partie`]).
    if partie {
        match Connection::open(&server_url(), hello()) {
            Ok(c) => {
                app.insert_non_send(c);
            }
            Err(e) => error!("WebSocket : {e:?}"),
        }
    }
    let requetes = Requetes::<Requete>::new();
    requetes.get_essentiel(Requete::Publications, donnees::URL_PUBLICATIONS);
    app.insert_non_send(requetes);
    app
}

/// Calque des traits (zombies, unités), dessinés par la caméra des traits.
const CALQUE_TRAITS: usize = 1;

/// Caméra du monde (relief, modèles, couches plates, passe pixel art) ; l'interface est
/// dessinée par la caméra des traits, qui passe après elle.
#[derive(Component)]
pub struct CameraPrincipale;

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut gizmos: ResMut<GizmoConfigStore>) {
    let projection =
        Projection::Perspective(PerspectiveProjection { fov: crate::vue::FOV, near: 0.5, far: 60_000.0, ..default() });
    let t = Transform::from_xyz(0.0, 0.0, 1000.0).looking_at(Vec3::ZERO, Vec3::Y);
    crate::pixel::poser(&mut commands.spawn((Camera3d::default(), projection.clone(), t, CameraPrincipale)));
    // Traits par-dessus le monde : une seconde caméra, même vue, dessinée après la
    // première sans effacer l'image (les couches plates ignorent la profondeur).
    // L'interface est la sienne : dessinée après les traits, elle reste au-dessus
    // (sur la caméra du monde, la grille des tiles la barrait).
    commands.spawn((
        Camera3d::default(),
        Camera { order: 1, clear_color: ClearColorConfig::None, ..default() },
        // Même MSAA que la caméra principale (coupé par la passe pixel art) : même cible.
        Msaa::Off,
        projection,
        t,
        bevy::camera::visibility::RenderLayers::layer(CALQUE_TRAITS),
        IsDefaultUiCamera,
        // Dessinée en dernier : le filtre pour daltoniens y reprend toute l'image.
        crate::daltonisme::CameraFiltree,
    ));
    commands.insert_resource(Quad(meshes.add(Rectangle::new(1.0, 1.0))));
    // Soleil (ou lune) : posé à chaque image par `ciel_rendu` selon l'heure, le lieu et la météo.
    commands.spawn((
        DirectionalLight { illuminance: 9000.0, color: Color::srgb(1.0, 0.95, 0.85), ..default() },
        Transform::from_xyz(-1.0, -1.0, 1.2).looking_at(Vec3::ZERO, Vec3::Z),
    ));
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.75, 0.8, 0.95),
        brightness: 900.0,
        ..default()
    });
    gizmos.config_mut::<DefaultGizmoConfigGroup>().0.render_layers =
        bevy::camera::visibility::RenderLayers::layer(CALQUE_TRAITS);
    designation::regler_traits(&mut gizmos, CALQUE_TRAITS);
    // Écran d'ouverture, opaque, par-dessus l'écran de chargement : noir tant que les
    // polices ne sont pas là, puis les organismes en fondu.
    commands.spawn((
        Ouverture,
        crate::interface::menu::AuMenu,
        GlobalZIndex(1001),
        BackgroundColor(crate::interface::charte::ENCRE),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            row_gap: px(40),
            ..default()
        },
    ));
    // Écran de chargement, opaque, par-dessus tout le reste de l'interface.
    commands
        .spawn((
            Ecran,
            crate::interface::menu::AuMenu,
            GlobalZIndex(1000),
            BackgroundColor(crate::interface::charte::ENCRE),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: px(16),
                ..default()
            },
        ))
        .with_children(|c| {
            c.spawn(crate::interface::charte::titre("La Bataille de France", 40.0));
            c.spawn((
                Node { width: px(320), height: px(8), border: UiRect::all(px(1)), ..default() },
                BorderColor::all(crate::interface::charte::TRAIT_CLAIR),
            ))
            .with_child((
                EcranBarre,
                Node { width: percent(0), height: percent(100), ..default() },
                BackgroundColor(crate::interface::charte::AMI),
            ));
            c.spawn((
                EcranLignes,
                crate::interface::charte::texte("", 20.0, crate::interface::charte::PAPIER),
                Node { width: px(420), ..default() },
            ));
        });
}

/// Écran de chargement : note les étapes de ce module, affiche l'avancement ; une
/// fois tout prêt, passe la main à l'introduction, qui le fermera ; une erreur y reste affichée.
#[allow(clippy::too_many_arguments)]
fn chargement(
    state: Res<StateRes>,
    donnees: Res<DonneesRes>,
    globe: Res<GlobeRes>,
    carte_res: Res<CarteRes>,
    police: Option<Res<Police>>,
    fonts: Res<Assets<Font>>,
    mut c: ResMut<ChargementRes>,
    (ouv, mut intro, temps, mode): (Res<OuvertureRes>, ResMut<IntroductionRes>, Res<Time>, Res<Mode>),
    mut lignes: Query<&mut Text, With<EcranLignes>>,
    (mut barre, mut ecran): (Query<&mut Node, With<EcranBarre>>, Query<&mut Node, FiltreEcran>),
    mut gizmos: ResMut<GizmoConfigStore>,
    serveur: Res<ServeurRes>,
) {
    if c.0.ferme {
        return;
    }
    // Au menu, l'écran de chargement attend le choix d'un serveur (C-04, 2026-12-12).
    let voulu = if serveur.au_menu() { Display::None } else { Display::Flex };
    for mut n in &mut ecran {
        if n.display != voulu {
            n.display = voulu;
        }
    }
    // Les traits sont dessinés par la seconde caméra, après l'interface : cachés derrière l'écran.
    let traits = &mut gizmos.config_mut::<DefaultGizmoConfigGroup>().0.enabled;
    *traits = false;

    let (d, ch) = (&donnees.0, &mut c.0);
    ch.noter(Etape::Serveur, u32::from(state.0.camera.is_some()), 1);
    let police_prete = police.is_some_and(|p| fonts.contains(&p.0));
    let faits =
        [d.publications.is_some(), d.departements.is_some(), d.fichiers.is_some(), d.index.is_some(), police_prete];
    ch.noter(Etape::Donnees, faits.iter().filter(|f| **f).count() as u32, faits.len() as u32);
    // Manifeste des tiles lu : on sait ce que la publication contient.
    if d.departements.is_some() {
        match d.empreinte_monde {
            Some(_) => ch.noter(Etape::Globe, u32::from(!globe.morceaux.is_empty()), 1),
            None => ch.noter(Etape::Globe, 0, 0),
        }
        if !d.carte {
            ch.noter(Etape::CarteNationale, 0, 0);
            ch.noter(Etape::CarteDepart, 0, 0);
        }
    }
    if let Some((demandes, recus)) = carte_res.nationaux {
        ch.noter(Etape::CarteNationale, recus, demandes);
    }
    if let Some((f, t)) = carte_res.depart {
        ch.noter(Etape::CarteDepart, f, t);
    }
    ch.erreur = d.erreur.clone().or_else(|| {
        matches!(state.0.status, ConnectionStatus::Rejected(_) | ConnectionStatus::Closed)
            .then(|| state.0.status_line())
    });
    let mut texte = ch.lignes().join("\n");
    if let Some(e) = &ch.erreur {
        texte.push_str(&format!("\n\n{e}"));
    }
    // Police de repli de Bevy (ASCII seul) tant que celle de la publication n'est pas là.
    if !police_prete {
        texte = crate::chargement::ascii(&texte);
    }
    for mut t in &mut lignes {
        if t.0 != texte {
            t.0.clone_from(&texte);
        }
    }
    for mut n in &mut barre {
        n.width = percent(100.0 * ch.part());
    }
    // Tout chargé, après l'écran d'ouverture : l'introduction prend la suite et fermera
    // l'écran (le jeu ne s'ouvre ni sous l'un ni sous l'autre).
    if ouv.fini && serveur.partie && ch.fini() && intro.debut.is_none() {
        info!("chargement terminé");
        intro.debut = Some(temps.elapsed_secs());
        let sans = std::env::var("LBDF_INTRO").is_ok_and(|v| v == "0") || *mode == Mode::Editeur;
        let textes = state.0.catalogue.as_ref().map(crate::selection::Textes::new);
        // Les textes du scénario du serveur, sinon ceux du mod (G-06).
        intro.textes = match textes {
            Some(t) if !sans => crate::lancement::textes_introduction(serveur.scenario(), |k| t.get(k)),
            _ => Vec::new(),
        };
    }
}

/// Introduction : fondu au noir de l'écran de chargement, textes du scénario en fondu ;
/// le dernier mène au jeu sans fondu. Une touche ou un clic passe au texte suivant, Entrée
/// ou Échap au jeu (la consigne est en bas à droite). À la fin, l'écran de chargement est
/// fermé, une fois pour toutes.
#[allow(clippy::too_many_arguments)]
fn introduction(
    mut commands: Commands,
    mut intro: ResMut<IntroductionRes>,
    mut c: ResMut<ChargementRes>,
    temps: Res<Time>,
    (clavier, souris): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    ecran: Query<Entity, With<Ecran>>,
    mut voiles: Query<&mut BackgroundColor, With<Voile>>,
    mut textes: Query<(&mut Text, &mut TextColor), With<TexteIntroduction>>,
    mut aides: Query<&mut TextColor, (With<AideIntroduction>, Without<TexteIntroduction>)>,
    mut gizmos: ResMut<GizmoConfigStore>,
) {
    use crate::interface::charte::{DOUX, ENCRE, PAPIER, Style, texte as libelle};
    use crate::introduction::{Moment, duree, moment, passer};
    let Some(debut) = intro.debut else { return };
    if c.0.ferme {
        return;
    }
    let longueurs: Vec<usize> = intro.textes.iter().map(|t| t.chars().count()).collect();
    let maintenant = temps.elapsed_secs();
    let mut t = maintenant - debut;
    if clavier.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Escape]) {
        t = duree(&longueurs);
    } else if passer_demande(&clavier, &souris) {
        t = passer(t, &longueurs);
    }
    intro.debut = Some(maintenant - t);
    let Ok(racine) = ecran.single() else { return };
    let (voile, texte) = match moment(t, &longueurs) {
        Moment::Fin => {
            c.0.fermer();
            gizmos.config_mut::<DefaultGizmoConfigGroup>().0.enabled = true;
            commands.entity(racine).despawn();
            return;
        }
        Moment::Noir(o) => (o, None),
        Moment::Texte(k, o) => (1.0, Some((k, o))),
    };
    let noir = ENCRE.with_alpha(voile);
    let aide = DOUX.with_alpha(voile);
    for mut c in &mut aides {
        c.0 = aide;
    }
    match intro.voile.and_then(|e| voiles.get_mut(e).ok()) {
        Some(mut b) => b.0 = noir,
        None if intro.voile.is_none() => {
            let e = commands
                .spawn((
                    Voile,
                    ZIndex(10),
                    BackgroundColor(noir),
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100),
                        height: percent(100),
                        ..default()
                    },
                    ChildOf(racine),
                    children![(
                        AideIntroduction,
                        libelle("Entrée : passer l'introduction", 22.0, aide),
                        Node { position_type: PositionType::Absolute, right: px(24), bottom: px(20), ..default() },
                    )],
                ))
                .id();
            intro.voile = Some(e);
        }
        None => {}
    }
    let Some((k, o)) = texte else { return };
    let couleur = PAPIER.with_alpha(o);
    match intro.texte {
        Some((e, rang)) => {
            if let Ok((mut x, mut c)) = textes.get_mut(e) {
                if rang != k {
                    x.0.clone_from(&intro.textes[k]);
                    intro.texte = Some((e, k));
                }
                c.0 = couleur;
            }
        }
        None => {
            // Centré à l'écran, au-dessus du voile, sur 900 pixels de large au plus.
            let mut e = None;
            commands
                .spawn((
                    ZIndex(20),
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100),
                        height: percent(100),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    ChildOf(racine),
                ))
                .with_children(|cadre| {
                    e = Some(
                        cadre
                            .spawn((
                                TexteIntroduction,
                                Text::new(intro.textes[k].clone()),
                                Style::Texte(36.0),
                                TextColor(couleur),
                                TextLayout::justify(bevy::text::Justify::Center),
                                Node { max_width: px(900), ..default() },
                            ))
                            .id(),
                    );
                });
            intro.texte = e.map(|e| (e, k));
        }
    }
}

/// Écran d'ouverture : s'ouvre une fois les polices là (rien ne s'affiche
/// avant dans une autre police), fond, se passe d'une touche ou d'un clic ; une erreur
/// (données, connexion) l'abrège, pour que l'écran de chargement la montre.
#[allow(clippy::too_many_arguments)]
fn ouverture(
    mut commands: Commands,
    mut ouv: ResMut<OuvertureRes>,
    donnees: Res<DonneesRes>,
    state: Res<StateRes>,
    temps: Res<Time>,
    clavier: Res<ButtonInput<KeyCode>>,
    souris: Res<ButtonInput<MouseButton>>,
    racine: Query<Entity, With<Ouverture>>,
    mut fondus: Query<(&Fondu, &mut TextColor)>,
    (mode, serveur): (Res<Mode>, Res<ServeurRes>),
) {
    use crate::ouverture::{ATTENTE_MAX, opacite, passer};
    if ouv.fini {
        return;
    }
    let maintenant = temps.elapsed_secs();
    let erreur = donnees.0.erreur.is_some()
        || matches!(state.0.status, ConnectionStatus::Rejected(_) | ConnectionStatus::Closed);
    let fermer = |commands: &mut Commands, ouv: &mut OuvertureRes| {
        ouv.fini = true;
        for e in &racine {
            commands.entity(e).despawn();
        }
    };
    let Some(debut) = ouv.debut else {
        // L'éditeur, et le retour au menu d'une partie, passent l'écran dès les polices reçues.
        let sans = *mode == Mode::Editeur || matches!(serveur.lancement, Lancement::Menu { ouverture: false, .. });
        if erreur || maintenant > ATTENTE_MAX || (sans && ouv.pret()) {
            fermer(&mut commands, &mut ouv);
        } else if ouv.pret()
            && let Ok(r) = racine.single()
        {
            poser_ouverture(&mut commands, r);
            ouv.debut = Some(maintenant);
        }
        return;
    };
    let mut t = maintenant - debut;
    if passer_demande(&clavier, &souris) || erreur {
        t = passer(t);
        ouv.debut = Some(maintenant - t);
    }
    let Some(o) = opacite(t) else {
        fermer(&mut commands, &mut ouv);
        return;
    };
    for (Fondu(c), mut texte) in &mut fondus {
        texte.0 = c.with_alpha(c.alpha() * o);
    }
}

/// Le joueur passe un écran (ouverture, texte de l'introduction) : un clic, ou une touche
/// autre qu'une touche de modification. Alt, Ctrl, Maj et Super n'y comptent pas : le
/// système en rejoue la pression quand la fenêtre prend le focus (Alt gauche, 0,3 s après
/// l'ouverture), et Alt-Tab ne doit rien passer.
fn passer_demande(clavier: &ButtonInput<KeyCode>, souris: &ButtonInput<MouseButton>) -> bool {
    use KeyCode::*;
    let modification = |k: &&KeyCode| {
        matches!(
            k,
            AltLeft
                | AltRight
                | ControlLeft
                | ControlRight
                | ShiftLeft
                | ShiftRight
                | SuperLeft
                | SuperRight
                | Meta
                | Hyper
                | Fn
                | FnLock
                | CapsLock
                | NumLock
                | ScrollLock
        )
    };
    clavier.get_just_pressed().any(|k| !modification(&k)) || souris.get_just_pressed().next().is_some()
}

/// Contenu de l'écran d'ouverture : une ligne d'en-tête, puis chaque source, ses
/// organismes et ses données ; tout transparent, le fondu l'éclaire.
fn poser_ouverture(commands: &mut Commands, racine: Entity) {
    use crate::interface::charte::{DOUX, PAPIER, Style, texte};
    use crate::ouverture::SOURCES;
    let invisible = |c: Color| c.with_alpha(0.0);
    commands.entity(racine).with_children(|r| {
        r.spawn((texte("Avec les données de", 24.0, invisible(DOUX)), Fondu(DOUX)));
        r.spawn(Node {
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Wrap,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::FlexStart,
            column_gap: px(56),
            row_gap: px(36),
            max_width: px(1100),
            ..default()
        })
        .with_children(|ligne| {
            for s in &SOURCES {
                ligne
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(10),
                        ..default()
                    })
                    .with_children(|source| {
                        source
                            .spawn(Node {
                                flex_direction: FlexDirection::Row,
                                align_items: AlignItems::Center,
                                column_gap: px(20),
                                ..default()
                            })
                            .with_children(|noms| {
                                for nom in s.organismes {
                                    noms.spawn((
                                        Text::new(nom.to_uppercase()),
                                        Style::Titre(36.0),
                                        TextColor(invisible(PAPIER)),
                                        Fondu(PAPIER),
                                    ));
                                }
                            });
                        source.spawn((texte(s.donnees, 20.0, invisible(DOUX)), Fondu(DOUX)));
                    });
            }
        });
    });
}

fn poll_network(connection: Option<NonSend<Connection>>, mut state: ResMut<StateRes>) {
    let Some(connection) = connection else { return };
    for e in connection.drain() {
        match e {
            NetEvent::Message(b) => state.0.receive(&b),
            NetEvent::Closed => state.0.close(),
        }
    }
}

/// Attente au plus de l'état du serveur avant de choisir le dossier du cache (s).
const ATTENTE_ETAT: f32 = 6.0;

/// L'état du serveur (`GET /etat`) revient ; `publications.json` reçue et l'état connu (ou
/// [`ATTENTE_ETAT`] passée) : choisit le dossier du cache de ce serveur (H-06), fait le
/// ménage, puis demande les polices ; le reste du chargement les attend (`OuvertureRes`).
fn choisir_cache(
    mut commands: Commands,
    requetes: NonSend<Requetes<Requete>>,
    mut serveur: ResMut<ServeurRes>,
    fonts: Res<Assets<Font>>,
    mut ouv: ResMut<OuvertureRes>,
    temps: Res<Time>,
) {
    let recu = serveur.sonde.lock().ok().and_then(|r| r.try_recv().ok());
    if let Some((_, r)) = recu {
        match &r {
            Ok((e, ms)) => {
                info!("serveur {} : scénario « {} », {} joueurs, {ms} ms", serveur.adresse, e.scenario, e.joueurs)
            }
            Err(e) => warn!("serveur {} : état illisible ({e})", serveur.adresse),
        }
        serveur.etat = Some(r);
    }
    let Some((_, recue)) = &serveur.publications else { return };
    if serveur.etat.is_none() && temps.elapsed_secs() - recue < ATTENTE_ETAT {
        return;
    }
    let Some((p, _)) = serveur.publications.take() else { return };
    let scenario = serveur.scenario().to_owned();
    match crate::lancement::dossier_cache(&serveur.adresse, &scenario, p.id_tiles()) {
        Some(nom) => {
            crate::disque::choisir(&nom, &serveur.adresse, &scenario);
            crate::disque::nettoyer(crate::cache::a_garder(p.id_tiles(), p.id_assets()), &serveur.adresse, &scenario);
        }
        None => warn!("cache : pas de dossier pour « {} » : sans cache", serveur.adresse),
    }
    // D'abord les polices seules ; le reste attend qu'elles soient là (`ouv.attente`).
    // Polices : poignées réservées tout de suite, remplies à la réception.
    let h = [(); POLICES as usize].map(|_| fonts.reserve_handle());
    let chemins = [donnees::POLICE, donnees::POLICE_TEXTE, donnees::POLICE_TITRE, donnees::POLICE_DYSLEXIE];
    for (k, f) in chemins.iter().enumerate() {
        requetes.get_essentiel(Requete::Police(k as u8), &p.url_assets(f));
    }
    commands.insert_resource(Police(h[0].clone()));
    commands.insert_resource(crate::interface::charte::Polices {
        texte: h[1].clone(),
        titre: h[2].clone(),
        dyslexie: h[3].clone(),
        dyslexie_absente: false,
    });
    ouv.poignees = Some(h);
    info!("publications : {} et {}", p.tiles, p.assets);
    ouv.attente = Some(p);
}

/// En partie, le serveur coupe la connexion ou la refuse (mise à jour, arrêt, panne, autre
/// version) : retour au menu, avec la raison (H-01). Pas pour l'éditeur, ni pour un essai
/// qui capture puis quitte.
fn deconnexion(
    state: Res<StateRes>,
    serveur: Res<ServeurRes>,
    mode: Res<Mode>,
    mut sortie: MessageWriter<AppExit>,
    mut fait: Local<bool>,
) {
    if *fait || *mode != Mode::Jeu || !serveur.partie || std::env::var_os("LBDF_CAPTURE").is_some() {
        return;
    }
    if !matches!(state.0.status, ConnectionStatus::Closed | ConnectionStatus::Rejected(_)) {
        return;
    }
    *fait = true;
    let raison = match state.0.status {
        ConnectionStatus::Closed => "Le serveur a fermé la connexion (mise à jour, arrêt ou panne).".to_owned(),
        _ => state.0.status_line(),
    };
    info!("retour au menu : {raison}");
    relancer(&Relance::vers_menu(Some(&raison)), &mut sortie);
}

/// Maillage Bevy d'un maillage brut.
fn mesh(b: Brut) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, b.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, b.normales)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, b.uv)
        .with_inserted_indices(Indices::U32(b.indices))
}

/// Pose les morceaux du globe, avec le masque des terres en texture.
fn poser_globe(
    commands: &mut Commands,
    monde: &beta1_common::monde::Monde,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<MatGlobe>,
    globe: &mut GlobeRes,
) {
    let mut img = Image::new(
        Extent3d { width: monde.largeur() as u32, height: monde.hauteur() as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        monde.octets(),
        TextureFormat::R8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::linear();
    let m = mats.add(MatGlobe { reglage: Vec4::new(1.0, 0.0, 0.0, 0.0), terres: images.add(img) });
    for (lat, lon) in maillage::morceaux() {
        let b = maillage::morceau_globe(lat, lon);
        let c = b.centre;
        let e = commands
            .spawn((Mesh3d(meshes.add(mesh(b))), MeshMaterial3d(m.clone()), Transform::default(), Visibility::Hidden))
            .id();
        globe.morceaux.push((e, c));
    }
    info!("globe : {} morceaux", globe.morceaux.len());
}

#[allow(clippy::too_many_arguments)]
fn poll_requetes(
    mut commands: Commands,
    requetes: NonSend<Requetes<Requete>>,
    mut etat: ResMut<DonneesRes>,
    mut carte_res: ResMut<CarteRes>,
    mut globe: ResMut<GlobeRes>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatGlobe>>,
    mut fonts: ResMut<Assets<Font>>,
    mut ouv: ResMut<OuvertureRes>,
    (mut serveur, temps): (ResMut<ServeurRes>, Res<Time>),
    mut polices: Option<ResMut<crate::interface::charte::Polices>>,
) {
    for (cle, r) in requetes.drain() {
        // Police : remplit la poignée réservée ; sans la police de repli, l'erreur reste affichée.
        // Toutes les polices reçues : la publication est rendue au client, le reste se charge.
        if let Requete::Police(k) = cle {
            ouv.polices += 1;
            if ouv.polices >= POLICES
                && let Some(p) = ouv.attente.take()
            {
                requetes.get_essentiel(Requete::ManifesteTiles, &p.url_tiles("MANIFESTE"));
                requetes.get_essentiel(Requete::ManifesteAssets, &p.url_assets("MANIFESTE"));
                etat.0.publications = Some(p);
            }
            let Some(h) = ouv.poignees.as_ref().and_then(|p| p.get(usize::from(k))).cloned() else { continue };
            match r {
                Ok(rep) => {
                    if fonts.insert(h.id(), Font::from_bytes(rep.octets)).is_err() {
                        warn!("police {k} : poignée invalide");
                    }
                }
                Err(e) if k == 0 => {
                    warn!("police : {e}");
                    etat.0.erreur = Some(format!("police de l'interface : {e}"));
                }
                // Publication d'avant OpenDyslexic : l'option d'accessibilité reste sans effet.
                Err(e) if usize::from(k) == POLICES as usize - 1 => {
                    warn!("police OpenDyslexic absente ({e}) : option sans effet");
                    if let Some(p) = polices.as_mut() {
                        p.dyslexie_absente = true;
                    }
                }
                // Publication d'avant les polices de la charte : DotGothic16 reste.
                Err(e) => warn!("police {k} absente ({e}) : police de repli"),
            }
            continue;
        }
        // Carte : traitée à part (une tuile absente n'est pas une erreur des données).
        // Plage de la carte : redécoupée en tuiles, chacune traitée comme avant.
        if let Requete::PlageCarte(id) = cle {
            carte_res.en_vol = carte_res.en_vol.saturating_sub(1);
            let morceaux = carte_res.plages.remove(&id).unwrap_or_default();
            if let Err(e) = &r {
                debug!("carte : plage de {} tuiles : {e}", morceaux.len());
            }
            for (k, o, l) in morceaux {
                // Refusée par la limite de débit : la tuile redevient à demander (le niveau grossier reste affiché).
                if let Err(Echec::Sature) = r {
                    carte_res.en_cours.remove(&k);
                    continue;
                }
                match r.as_ref().ok().and_then(|rep| rep.plage(o, o + l)) {
                    Some(b) => carte_res
                        .recues
                        .push((Requete::TuileCarte(k.0, k.1, k.2), Reponse { debut: o, octets: b.to_vec() })),
                    None => {
                        carte_res.en_cours.remove(&k);
                        carte_res.absentes.insert(k);
                    }
                }
            }
            continue;
        }
        if let Requete::PaquetCarte(..) = cle {
            carte_res.en_vol = carte_res.en_vol.saturating_sub(1);
        }
        if let Requete::PaquetCarte(n, x, y) | Requete::TuileCarte(n, x, y) | Requete::PaquetComplet(n, x, y) = cle {
            match r {
                Ok(rep) => carte_res.recues.push((cle, rep)),
                // Index refusé par la limite de débit : redemandé après la pause.
                Err(Echec::Sature) if matches!(cle, Requete::PaquetCarte(..)) => {
                    carte_res.paquets.remove(&(n, x, y));
                }
                Err(e) => {
                    debug!("carte ({n}, {x}, {y}) : {e}");
                    match cle {
                        Requete::TuileCarte(..) => {
                            carte_res.en_cours.remove(&(n, x, y));
                            carte_res.absentes.insert((n, x, y));
                        }
                        _ => {
                            carte_res.paquets.insert((n, x, y), IndexPaquet::Absent);
                        }
                    }
                    if let (Requete::PaquetComplet(..), Some((_, recus))) = (cle, &mut carte_res.nationaux) {
                        *recus += 1;
                    }
                }
            }
            continue;
        }
        let octets = match r {
            Ok(t) => t.octets,
            Err(e) => {
                warn!("données : {e}");
                etat.0.erreur = Some(e.to_string());
                continue;
            }
        };
        match cle {
            Requete::Index => {
                let empreinte = etat.0.empreinte_index.clone().unwrap_or_default();
                match donnees::lire_index(&octets, &empreinte) {
                    Ok(x) => {
                        info!("index national : {} tiles", x.len());
                        carte_res.existants = Some(carte::paquets_existants(&x));
                        etat.0.index = Some(x);
                    }
                    Err(e) => etat.0.erreur = Some(e),
                }
                continue;
            }
            Requete::Monde => {
                let empreinte = etat.0.empreinte_monde.clone().unwrap_or_default();
                match donnees::lire_monde(&octets, &empreinte) {
                    Ok(m) => poser_globe(&mut commands, &m, &mut images, &mut meshes, &mut mats, &mut globe),
                    Err(e) => etat.0.erreur = Some(e),
                }
                continue;
            }
            _ => {}
        }
        let texte = String::from_utf8_lossy(&octets);
        match cle {
            // Elle attend l'état du serveur, pour le dossier du cache ([`choisir_cache`]).
            Requete::Publications => match Publications::lire(&texte) {
                Ok(p) => serveur.publications = Some((p, temps.elapsed_secs())),
                Err(e) => etat.0.erreur = Some(e),
            },
            Requete::ManifesteTiles => {
                etat.0.departements = Some(donnees::departements(&texte));
                etat.0.carte = donnees::a_une_carte(&texte);
                match (donnees::empreinte_index(&texte), &etat.0.publications) {
                    (Some(e), Some(p)) => {
                        requetes.get_essentiel(Requete::Index, &p.url_tiles("index.bin"));
                        etat.0.empreinte_index = Some(e.to_owned());
                    }
                    _ => etat.0.erreur = Some("publication sans index national".to_owned()),
                }
                // Le globe est un plus : une publication sans masque des terres reste jouable.
                etat.0.empreinte_paquets = donnees::empreinte(&texte, "paquets").map(str::to_owned);
                etat.0.empreinte_lieux = donnees::empreinte(&texte, "lieux").map(str::to_owned);
                etat.0.empreinte_marees = donnees::empreinte(&texte, "marees").map(str::to_owned);
                etat.0.empreinte_communes = donnees::empreinte(&texte, "communes").map(str::to_owned);
                if let (Some(e), Some(p)) = (donnees::empreinte(&texte, "monde"), &etat.0.publications) {
                    requetes.get_essentiel(Requete::Monde, &p.url_tiles("monde.bin"));
                    etat.0.empreinte_monde = Some(e.to_owned());
                }
            }
            Requete::ManifesteAssets => etat.0.fichiers = Some(donnees::fichiers(&texte)),
            Requete::Index
            | Requete::Monde
            | Requete::PaquetCarte(..)
            | Requete::TuileCarte(..)
            | Requete::PaquetComplet(..)
            | Requete::PlageCarte(..)
            | Requete::Police(..) => {}
        }
    }
}

/// Polices de l'interface, sans lissage : celles de la charte (VT323, Jersey 10)
/// dès qu'elles sont chargées, DotGothic16 en attendant ou si la publication
/// d'assets ne les a pas. Un texte sans style de la charte prend le texte courant.
pub(crate) fn apply_font(
    police: Option<Res<Police>>,
    polices: Option<Res<crate::interface::charte::Polices>>,
    fonts: Res<Assets<Font>>,
    acces: Res<crate::accessibilite::Accessibilite>,
    mut textes: Query<(&mut TextFont, Option<&crate::interface::charte::Style>)>,
    mut pretes: Local<(bool, bool, bool, bool, bool)>,
) {
    use crate::interface::charte::{Style, police as choisir};
    let Some(police) = police else { return };
    let charge = |h: &Handle<Font>| fonts.contains(h);
    let etat = (
        charge(&police.0),
        polices.as_ref().is_some_and(|p| charge(&p.texte)),
        polices.as_ref().is_some_and(|p| charge(&p.titre)),
        polices.as_ref().is_some_and(|p| charge(&p.dyslexie)),
        acces.dyslexie,
    );
    if !etat.0 {
        return;
    }
    // Une police de plus est prête, ou l'option a changé : tous les textes ; sinon, ceux
    // apparus depuis.
    let tous = etat != *pretes;
    *pretes = etat;
    for (mut f, style) in &mut textes {
        if !tous && !f.is_added() {
            continue;
        }
        *f = choisir(*style.unwrap_or(&Style::Texte(20.0)), polices.as_deref(), charge, &police.0, acces.dyslexie);
    }
}

/// Crée la caméra et le globe à la position donnée par le serveur au handshake.
/// Caméra du fond du menu (F-04) : la batterie de CAESAR à la pointe est d'Ouessant, comme
/// `LBDF_DEPART` (x, y en km, échelle, inclinaison, cap).
const VUE_MENU: &str = "106.980,6848.290,0.02,18,90";

fn camera_de_depart(
    state: Res<StateRes>,
    serveur: Res<ServeurRes>,
    mut vue: ResMut<VueRes>,
    mut globe: ResMut<GlobeRes>,
) {
    if vue.0.is_some() {
        return;
    }
    let v = match state.0.camera {
        Some(c) => {
            let mut v = Vue::new(c);
            depart_essai(&mut v);
            v
        }
        None if serveur.au_menu() => {
            let mut v = Vue::new(Pos { tile: TileId { ix: 106, iy: 6848 }, local: [0.0, 0.0] });
            // `LBDF_DEPART` (essais) la remplace, pour régler le cadrage.
            appliquer_depart(&mut v, &std::env::var("LBDF_DEPART").unwrap_or_else(|_| VUE_MENU.to_owned()));
            v
        }
        None => return,
    };
    let c = v.centre;
    vue.0 = Some(v);
    globe.globe = Some(Globe::new(c));
}

/// Essais : `LBDF_VOL=secondes` fait avancer la caméra comme la touche Z tenue,
/// passé ce délai depuis le lancement : chargement des tiles en mouvement, à
/// mesurer avec `LBDF_DEPART` et `LBDF_MESURE`.
fn vol_essai() -> Option<f32> {
    static S: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("LBDF_VOL").ok().and_then(|s| s.trim().parse().ok()))
}

/// Essais : `LBDF_DEPART=x,y[,échelle m/px[,inclinaison °[,cap °]]]` remplace
/// la caméra de départ donnée par le serveur : `x`, `y` en km dans la projection
/// de la zone ; entiers, le centre de la tile ; décimaux, le point exact.
fn depart_essai(v: &mut Vue) {
    if let Ok(d) = std::env::var("LBDF_DEPART") {
        appliquer_depart(v, &d);
    }
}

/// Place la vue d'après `x,y[,échelle m/px[,inclinaison °[,cap °]]]` (voir [`depart_essai`]).
fn appliquer_depart(v: &mut Vue, d: &str) {
    let n: Vec<f64> = d.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if n.len() < 2 {
        return;
    }
    let local = |k: f64| if k.fract() == 0.0 { 0.0 } else { ((k - k.floor()) * 1000.0 - 500.0) as f32 };
    let tile = TileId { ix: n[0].floor() as i32, iy: n[1].floor() as i32 };
    *v = Vue::new(Pos { tile, local: [local(n[0]), local(n[1])] });
    let n: Vec<f32> = n.iter().map(|&x| x as f32).collect();
    if let Some(e) = n.get(2) {
        v.echelle = *e;
    }
    if let Some(i) = n.get(3) {
        v.inclinaison = i.to_radians();
    }
    if let Some(c) = n.get(4) {
        v.cap = c.to_radians();
    }
}

/// Essais : `LBDF_CAPTURE=fichier.png[,secondes[,nombre[,intervalle]]]` enregistre une capture
/// de la fenêtre après le chargement (20 s par défaut), puis quitte ; avec `nombre` > 1, une
/// rafale de captures espacées de `intervalle` secondes (1 par défaut), `fichier-01.png`,
/// `fichier-02.png`… : pour ne pas manquer un effet bref (départ du coup, impact).
fn capture_essai(
    mut commands: Commands,
    temps: Res<Time>,
    c: Res<ChargementRes>,
    mut debut: Local<Option<f32>>,
    mut faites: Local<u32>,
    mut sortie: MessageWriter<AppExit>,
) {
    let Ok(v) = std::env::var("LBDF_CAPTURE") else { return };
    let mut champs = v.split(',');
    let fichier = champs.next().unwrap_or_default();
    let attente = champs.next().unwrap_or("20");
    let nombre: u32 = champs.next().and_then(|n| n.parse().ok()).unwrap_or(1).max(1);
    let intervalle: f32 = champs.next().and_then(|n| n.parse().ok()).unwrap_or(1.0);
    // `@secondes` : depuis le lancement (écran d'ouverture, chargement) ; sinon, après le chargement.
    let (depuis_lancement, attente) = match attente.strip_prefix('@') {
        Some(a) => (true, a.parse().unwrap_or(3.0)),
        None => (false, attente.parse().unwrap_or(20.0)),
    };
    if !depuis_lancement && !c.0.ferme {
        return;
    }
    let t0 = *debut.get_or_insert(if depuis_lancement { 0.0 } else { temps.elapsed_secs() });
    let ecoule = temps.elapsed_secs() - t0;
    if *faites < nombre && ecoule > attente + *faites as f32 * intervalle {
        *faites += 1;
        let nom = if nombre == 1 {
            fichier.to_owned()
        } else {
            let (base, ext) = fichier.rsplit_once('.').unwrap_or((fichier, "png"));
            format!("{base}-{:02}.{ext}", *faites)
        };
        commands
            .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
            .observe(bevy::render::view::screenshot::save_to_disk(std::path::PathBuf::from(nom)));
    } else if *faites == nombre && ecoule > attente + (nombre - 1) as f32 * intervalle + 3.0 {
        sortie.write(AppExit::Success);
    }
}

/// Essais : avec `LBDF_MESURE=1`, toutes les 5 s, la part des unités interpolées,
/// prolongées et figées (états en retard), et la régularité du mouvement des
/// unités en marche : écart de la vitesse affichée d'une image à la vitesse des
/// états reçus (moyen, et part des images à plus de 50 % : les à-coups).
#[derive(Default)]
struct MesureUnites {
    duree: f32,
    bilan: crate::extrapolation::Bilan,
    ecarts: f32,
    marches: u32,
    acoups: u32,
    avant: BTreeMap<u32, Pos>,
}

fn mesurer_unites(temps: Res<Time>, ex: Res<Extrapolees>, mut m: Local<MesureUnites>) {
    if std::env::var_os("LBDF_MESURE").is_none() {
        return;
    }
    let dt = temps.delta_secs();
    let e = &ex.unites.extrapolation;
    let b = e.bilan();
    m.duree += dt;
    m.bilan.interpolees += b.interpolees;
    m.bilan.prolongees += b.prolongees;
    m.bilan.figees += b.figees;
    let mut avant = BTreeMap::new();
    for (n, p) in e.affichees() {
        if let (Some(q), Some(mv)) = (m.avant.get(&n), e.mouvement(n))
            && mv.vitesse > 0.5
            && dt > 0.0
        {
            let v = q.vector_to(p);
            let ecart = (v[0].hypot(v[1]) / dt - mv.vitesse).abs() / mv.vitesse;
            m.ecarts += ecart;
            m.marches += 1;
            m.acoups += u32::from(ecart > 0.5);
        }
        avant.insert(n, p);
    }
    m.avant = avant;
    if m.duree >= 5.0 {
        let b = m.bilan;
        let total = (b.interpolees + b.prolongees + b.figees).max(1) as f32 / 100.0;
        let marches = m.marches.max(1) as f32;
        info!(
            "mesure des unités : {:.0} % interpolées, {:.1} % prolongées, {:.1} % figées ; en marche : \
             {} images-unités, écart moyen {:.0} %, à-coups {:.1} %",
            b.interpolees as f32 / total,
            b.prolongees as f32 / total,
            b.figees as f32 / total,
            m.marches,
            m.ecarts / marches * 100.0,
            m.acoups as f32 / marches * 100.0
        );
        let avant = std::mem::take(&mut m.avant);
        *m = MesureUnites { avant, ..Default::default() };
    }
}

/// Hauteur de la fenêtre (pixels logiques).
fn hauteur(fenetres: &Query<&Window>) -> f32 {
    fenetres.single().map_or(720.0, |f| f.height())
}

/// Point visé par la caméra sous le curseur : au sol (carte du territoire) ou sur le globe.
pub enum Sous {
    /// Point du sol, sur la carte ou le relief du territoire.
    Sol(Pos),
    /// Point du globe.
    Globe(geodesie::Geo),
}

/// Ce qui est sous un point de l'écran.
pub fn sous(
    curseur: Vec2,
    vue: &Vue,
    globe: &GlobeRes,
    terrain: &Terrain,
    cameras: &Query<(&Camera, &GlobalTransform)>,
) -> Option<Sous> {
    let (cam, gt) = cameras.iter().find(|(c, _)| c.order == 0)?;
    let r = cam.viewport_to_world(gt, curseur).ok()?;
    match &globe.globe {
        Some(g) if g.actif => g.sous(r.origin.as_dvec3(), r.direction.as_dvec3()).map(Sous::Globe),
        _ => {
            // Plan à l'altitude du sol trouvé, quatre fois : assez pour un relief doux.
            let (o, d) = (r.origin.to_array(), r.direction.to_array());
            let mut p = vue.sol(o, d)?;
            for _ in 0..4 {
                let h = terrain.altitude(p).unwrap_or(0.0);
                p = vue.sol([o[0], o[1], o[2] - h], d)?;
            }
            Some(Sous::Sol(p))
        }
    }
}

/// Clavier, glisser à la souris, molette ou pavé tactile (vers le curseur), orbite au bouton du
/// milieu ou par Alt + glisser (pavé tactile, souris sans bouton du milieu). Un élément de
/// construction en main, le glisser trace une ligne ([`crate::constructions`]) : ni
/// déplacement ni orbite au bouton gauche. Vitesse de la caméra bornée (accessibilité) : le
/// clavier et la molette vont moins vite ; le glisser et l'orbite suivent la main.
#[allow(clippy::too_many_arguments)]
fn commandes(
    mut vue: ResMut<VueRes>,
    mut globe: ResMut<GlobeRes>,
    clavier: Res<ButtonInput<KeyCode>>,
    boutons: Res<ButtonInput<MouseButton>>,
    mouvement: Res<AccumulatedMouseMotion>,
    molette: Res<AccumulatedMouseScroll>,
    temps: Res<Time>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    terrain: Res<Terrain>,
    interface: Res<crate::interface::SourisSurInterface>,
    mut suivi: ResMut<crate::interface::Suivi>,
    mut etat: Local<EtatCommandes>,
    (patrouillage, cinema): (Res<crate::interface::patrouille::Patrouillage>, Option<Res<crate::cinema::Cinema>>),
    externe: Res<crate::interface::InterfaceExterne>,
    (touches, pose, affichage, acces): (
        Res<crate::options::Touches>,
        Res<crate::constructions::Pose>,
        Res<crate::interface::Affichage>,
        Res<crate::accessibilite::Accessibilite>,
    ),
) {
    let EtatCommandes { glisse_ui, elan, zoom } = &mut *etat;
    let cinema = cinema.is_some_and(|c| c.actif);
    let Some(v) = &mut vue.0 else { return };
    // Menu d'options ouvert : ni clavier, ni glisser, ni molette.
    if touches.bloque {
        return;
    }
    let h = hauteur(&fenetres);
    // Un glisser commencé sur un panneau ne déplace pas la caméra.
    // … ni un glisser qui pose un circuit de patrouille.
    // … ni un glisser qui trace une ligne de construction.
    if boutons.just_pressed(MouseButton::Left) {
        *glisse_ui = interface.0 || patrouillage.actif || pose.en_main(*affichage);
    }
    let curseur = fenetres.single().ok().and_then(|f| f.cursor_position());
    let mut d = Vec2::ZERO;
    use crate::options::Action;
    for (action, dir) in [
        (Action::CameraGauche, Vec2::NEG_X),
        (Action::CameraDroite, Vec2::X),
        (Action::CameraAvant, Vec2::Y),
        (Action::CameraArriere, Vec2::NEG_Y),
    ] {
        // Positions physiques : W, A, S, D (par défaut) sont Z, Q, S, D sur un clavier AZERTY.
        if touches.tenue(action, &clavier) && !externe.clavier {
            d += dir;
        }
    }
    if vol_essai().is_some_and(|s| temps.elapsed_secs() > s) {
        d += Vec2::Y;
    }
    // Mode cinéma : la caméra prend de l'élan et s'arrête en glissant.
    let dt = temps.delta_secs();
    *elan = if cinema { crate::cinema::lisser(*elan, d, dt, crate::cinema::INERTIE) } else { d };
    if elan.length() < 1e-3 {
        *elan = Vec2::ZERO;
    }
    let mut d = *elan * VITESSE_CLAVIER * acces.facteur_camera() * dt;
    // Maj + glisser : rectangle de sélection ; Alt + glisser : orbite ; pas de déplacement.
    let maj = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let alt = clavier.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    if boutons.pressed(MouseButton::Left) && !maj && !alt && !*glisse_ui {
        // Écran : y vers le bas ; monde : y vers le nord.
        d += Vec2::new(-mouvement.delta.x, mouvement.delta.y);
    }
    let dist = v.distance(h);
    let actif = globe.actif();
    if d != Vec2::ZERO {
        // Un geste du joueur interrompt un vol, et le suivi d'unités.
        globe.vol = None;
        suivi.0 = None;
        match &mut globe.globe {
            Some(g) if g.actif => g.pousser(f64::from(d.x * v.echelle), f64::from(d.y * v.echelle)),
            _ => v.deplacer([d.x, d.y], dist),
        }
    }
    let orbite = boutons.pressed(MouseButton::Middle) || (alt && boutons.pressed(MouseButton::Left) && !*glisse_ui);
    if orbite && !actif && dist < 6000.0 {
        v.orbiter(-mouvement.delta.x * 0.005, mouvement.delta.y * 0.005);
    }
    // Un cran de molette par ligne ; un pavé tactile envoie des pixels, par dizaines d'événements.
    let crans = match molette.unit {
        MouseScrollUnit::Line => molette.delta.y,
        MouseScrollUnit::Pixel => molette.delta.y / PIXELS_PAR_CRAN,
    }
    .clamp(-CRANS_MAX, CRANS_MAX);
    // Pose d'une mission de feu : la molette règle les coups, pas le zoom.
    let crans =
        if patrouillage.actif && patrouillage.pose == crate::interface::patrouille::Pose::Feu { 0.0 } else { crans };
    // Mode cinéma : les crans s'accumulent et s'appliquent en douceur, vers le centre.
    let (crans, curseur) = if cinema {
        *zoom += crans;
        let pas = crate::cinema::lisser(Vec2::ZERO, Vec2::new(*zoom, 0.0), dt, crate::cinema::INERTIE).x;
        let pas = if zoom.abs() < 0.002 { *zoom } else { pas };
        *zoom -= pas;
        (pas, None)
    } else if acces.camera < 100 {
        // Vitesse bornée : les crans s'accumulent et s'appliquent au plus vite permis.
        *zoom += crans;
        let max = CRANS_PAR_SECONDE * acces.facteur_camera() * dt;
        let pas = zoom.clamp(-max, max);
        *zoom -= pas;
        if zoom.abs() < 1e-3 {
            *zoom = 0.0;
        }
        (pas, curseur)
    } else {
        *zoom = 0.0;
        (crans, curseur)
    };
    if crans != 0.0 {
        globe.vol = None;
        let f = 1.19f32.powf(-crans);
        let avant = curseur.and_then(|c| sous(c, v, &globe, &terrain, &cameras));
        v.zoomer(f);
        v.echelle = v.echelle.min(Vue::echelle_de(globe::DIST_MAX, h));
        // Vers le curseur : le point sous la souris s'éloigne du centre comme l'échelle.
        match (avant, &mut globe.globe) {
            (Some(Sous::Sol(p)), Some(g)) if !g.actif => {
                let e = v.centre.vector_to(p);
                v.centre = v.centre.offset([e[0] * (1.0 - f), e[1] * (1.0 - f)]);
            }
            (Some(Sous::Globe(p)), Some(g)) if g.actif => {
                g.g = geodesie::entre(g.g, p, f64::from(1.0 - f));
            }
            _ => {}
        }
    }
    v.recaler();
}

/// État gardé d'une image à l'autre par [`commandes`].
#[derive(Default)]
struct EtatCommandes {
    /// Le glisser en cours a commencé sur un panneau.
    glisse_ui: bool,
    /// Élan de la caméra libre au clavier (mode cinéma), en fraction de la vitesse.
    elan: Vec2,
    /// Crans de molette encore à appliquer (mode cinéma).
    zoom: f32,
}

/// Vol en cours vers un territoire : par le globe, puis descente sur la carte.
fn voler(
    mut vue: ResMut<VueRes>,
    mut globe: ResMut<GlobeRes>,
    temps: Res<Time>,
    fenetres: Query<&Window>,
    acces: Res<crate::accessibilite::Accessibilite>,
) {
    let GlobeRes { globe: Some(g), vol, .. } = &mut *globe else { return };
    let (Some(v), Some(w)) = (&mut vue.0, vol.as_mut()) else { return };
    let h = hauteur(&fenetres);
    // Vitesse de la caméra bornée (accessibilité) : le vol dure d'autant plus.
    let (p, d, fin) = w.avancer(temps.delta_secs() * acces.facteur_camera());
    let arrivee = w.arrivee;
    if d > G0 {
        g.actif = true;
        g.g = p;
    } else if w.passe() {
        // Descente : à plat sur le territoire d'arrivée.
        g.actif = false;
        if v.zone() != arrivee.tile.zone() || v.centre.distance(arrivee) > 1.0 {
            v.aller(arrivee, v.echelle);
        }
    }
    v.echelle = Vue::echelle_de(d, h);
    if fin {
        *vol = None;
    }
}

/// Entre et sort du mode globe selon la distance de la caméra.
fn passer_globe(
    mut vue: ResMut<VueRes>,
    mut globe: ResMut<GlobeRes>,
    population: Res<CouchesPopulation>,
    fenetres: Query<&Window>,
) {
    if globe.vol.is_some() {
        return;
    }
    let (Some(v), Some(g), Some(pop)) = (&mut vue.0, &mut globe.globe, &population.population) else { return };
    let h = hauteur(&fenetres);
    match g.passer(v.centre, v.distance(h), &pop.etendues) {
        Passage::Descend(p) => {
            let e = v.echelle;
            v.aller(p, e);
        }
        Passage::Reste => {}
        // Pleine mer ou étranger : on ne descend pas plus bas.
        Passage::Bloque => v.echelle = Vue::echelle_de(G0 * 1.001, h),
    }
}

/// Prévoit le prochain clic (surbrillance, curseur), et illumine ce qu'un clic vient de viser.
/// Avant [`souris_unites`], qui exécute le clic avec les mêmes règles.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn designer(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    terrain: Res<Terrain>,
    boutons: Res<ButtonInput<MouseButton>>,
    sel: Res<SelectionRes>,
    (interface, affichage): (Res<crate::interface::SourisSurInterface>, Res<crate::interface::Affichage>),
    (patrouillage, pose): (Res<crate::interface::patrouille::Patrouillage>, Res<crate::constructions::Pose>),
    (ex, icones): (Res<Extrapolees>, Res<crate::positions::IconesCarte>),
    (temps, cinema, oeil): (Res<Time>, Res<crate::cinema::Cinema>, Res<Oeil>),
    mut appui: Local<Option<Vec2>>,
    mut d: ResMut<Designation>,
    mut eclats: ResMut<Eclats>,
) {
    let d = &mut *d;
    *d = Designation::default();
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    let Some(curseur) = f.cursor_position().filter(|_| !interface.0 && !cinema.actif) else {
        *appui = None;
        return;
    };
    if patrouillage.actif {
        d.prevision = Prevision::seul(Geste::Tracer);
        return;
    }
    if pose.en_main(*affichage) {
        let libre = pose.placement.as_ref().is_some_and(|p| p.refus.is_none());
        d.prevision = Prevision::seul(if libre { Geste::Construire } else { Geste::Bloque });
        return;
    }
    if *affichage != crate::interface::Affichage::Commandement {
        return;
    }
    let maintenant = temps.elapsed_secs();
    // Un clic : bouton gauche relâché là où il a été pressé (sinon, la caméra glisse).
    if boutons.just_pressed(MouseButton::Left) {
        *appui = Some(curseur);
    }
    let glisse = boutons.pressed(MouseButton::Left) && appui.is_some_and(|a| a.distance(curseur) > 4.0);
    let clic = boutons.just_released(MouseButton::Left) && appui.take().is_some_and(|a| a.distance(curseur) <= 4.0);
    if glisse {
        return;
    }
    let mut ctx = Contexte::new(&state.0, &sel, &ex, &terrain, (PIXELS_CLIC * v.echelle).max(1.5));
    ctx.oeil = oeil.0;
    let sol = point_sous(curseur, v, &globe, &terrain, &cameras);
    // Une icône de la carte ou du globe passe avant le sol, sauf quand un ordre attend sa cible.
    let amas = crate::positions::sous(&icones.amas, curseur).filter(|_| icones.actives && !sel.en_saisie());
    d.prevision = match (amas, sol) {
        (Some(a), _) => Prevision::gauche(Geste::Choisir, Objet::Icone(a.centre)),
        (None, Some(p)) => ctx.prevoir(p),
        (None, None) => return,
    };
    if let Some(p) = sol {
        d.possibles = ctx.possibles(p);
    }
    let p = &d.prevision;
    let vise = if matches!(p.geste, Geste::Refus(_)) {
        None
    } else if clic {
        // Le bouton gauche choisit, même là où le droit donnerait un ordre.
        let choisi = || selection::plus_proche(&ctx.cibles(), sol?, ctx.rayon).map(Objet::Numero);
        if p.droit { choisi() } else { p.objet.clone() }
    } else if boutons.just_pressed(MouseButton::Right) {
        let aller = || sol.filter(|p| !ctx.droit(*p).is_empty()).map(Objet::Sol);
        if p.droit { p.objet.clone() } else { aller() }
    } else {
        None
    };
    if let Some(o) = vise {
        eclats.eclairer(o, maintenant);
    }
}

/// Dessine la surbrillance et les choix possibles, sur le relief ou la carte.
#[allow(clippy::too_many_arguments)]
fn designer_dessin(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    fenetres: Query<&Window>,
    terrain: Res<Terrain>,
    ex: Res<Extrapolees>,
    temps: Res<Time>,
    d: Res<Designation>,
    mut eclats: ResMut<Eclats>,
    mut designes: Gizmos<designation::TraitsDesignes>,
    mut possibles: Gizmos<designation::TraitsPossibles>,
    sel: Res<SelectionRes>,
) {
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    if globe.actif() {
        return;
    }
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let scene = designation::Scene { vue: v, relief, state: &state.0, ex: &ex };
    designation::dessiner(&scene, &d, &mut eclats, temps.elapsed_secs(), &mut designes, &mut possibles);
    // Le bâtiment dont la fiche est ouverte, tant que rien n'est choisi.
    if let Some(contour) = sel.batiment.filter(|_| sel.selection.0.is_empty()).and_then(|(t, b)| terrain.contour(t, b))
    {
        designation::cerner_fiche(&scene, &mut designes, contour);
    }
}

/// Œil de la caméra : sa position au sol et son altitude (m), posé avec la caméra.
#[derive(Resource, Default)]
pub(crate) struct Oeil(pub Option<(Pos, f32)>);

/// Point du monde sous le curseur ; sur le globe, dans le territoire de la vue, ou dans la
/// première zone qui le porte.
pub(crate) fn point_sous(
    c: Vec2,
    v: &Vue,
    globe: &GlobeRes,
    terrain: &Terrain,
    cameras: &Query<(&Camera, &GlobalTransform)>,
) -> Option<Pos> {
    match sous(c, v, globe, terrain, cameras)? {
        Sous::Sol(p) => Some(p),
        Sous::Globe(g) => geodesie::dans_zone(v.zone(), g)
            .or_else(|| (0..beta1_common::geo::ZONES.len() as u8).find_map(|z| geodesie::dans_zone(z, g))),
    }
}

/// Clic gauche bref : choisir ; Maj + glisser : rectangle ; clic droit : y aller (sur un
/// hélicoptère posé ou un véhicule : embarquer ; sur un bâtiment : entrer) ; T : tenir ;
/// B : débarquer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn souris_unites(
    connection: Option<NonSend<Connection>>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    terrain: Res<Terrain>,
    (clavier, touches): (Res<ButtonInput<KeyCode>>, Res<crate::options::Touches>),
    boutons: Res<ButtonInput<MouseButton>>,
    mut sel: ResMut<SelectionRes>,
    mut appui: Local<Option<(Vec2, bool)>>,
    interface: Res<crate::interface::SourisSurInterface>,
    affichage: Res<crate::interface::Affichage>,
    mut toast: ResMut<crate::interface::Toast>,
    patrouillage: Res<crate::interface::patrouille::Patrouillage>,
    (ex, icones, oeil, ciblage): (
        Res<Extrapolees>,
        Res<crate::positions::IconesCarte>,
        Res<Oeil>,
        Res<crate::interface::dissuasion::Ciblage>,
    ),
) {
    let Some(v) = &vue.0 else { return };
    // Construction et logistique ont leurs propres clics, le ciblage nucléaire aussi.
    if patrouillage.actif || ciblage.actif() {
        *appui = None;
        return;
    }
    if *affichage != crate::interface::Affichage::Commandement {
        *appui = None;
        sel.viser = None;
        sel.decontaminer = false;
        sel.transborder = Transbordement::Non;
        return;
    }
    let Ok(f) = fenetres.single() else { return };
    let curseur = f.cursor_position();
    let monde = |c: Vec2| point_sous(c, v, &globe, &terrain, &cameras);
    let maj = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if state.is_changed() || sel.is_changed() {
        let SelectionRes { selection, connues, .. } = &mut *sel;
        connues.retenir_avec(
            selection,
            &state.0.unites,
            &state.0.aeronefs,
            &state.0.munitions,
            &state.0.navires,
            &state.0.positions,
            v.centre,
        );
    }
    // Choisies vues ou non (la sélection survit au dézoom).
    let (unites_sel, aeronefs_sel) = (sel.connues.unites(&state.0.unites), sel.connues.aeronefs(&state.0.aeronefs));
    // Un clic sur un panneau ne va pas au monde.
    if boutons.just_pressed(MouseButton::Left)
        && let Some(c) = curseur
        && !interface.0
    {
        *appui = Some((c, false));
    }
    if clavier.just_pressed(KeyCode::Escape) {
        sel.abandonner();
        sel.batiment = None;
    }
    if touches.juste(crate::options::Action::Decontaminer, &clavier) {
        let c = state.0.catalogue.as_ref();
        match crate::commandement::possible(
            crate::commandement::Ordre::Decontaminer,
            &sel.selection,
            &unites_sel,
            &aeronefs_sel,
            c,
        ) {
            Ok(()) => crate::interface::decontaminer(&mut sel, &mut toast),
            Err(pourquoi) => toast.montrer(pourquoi.to_owned()),
        }
    }
    // Échelon supérieur (D-01) : la sélection devient toute la formation au-dessus d'elle.
    if touches.juste(crate::options::Action::EchelonSuperieur, &clavier) {
        let o = &state.0.organigramme;
        match o.superieure(&sel.selection.0) {
            Some(f) => {
                sel.selection.0 = o.unites(f);
                let textes = sel.textes.clone().unwrap_or_default();
                toast.montrer(format!("Choisie : {}", o.nom(f, state.0.catalogue.as_ref(), &textes)));
            }
            None if !sel.selection.0.is_empty() => toast.montrer("Aucun échelon au-dessus".to_owned()),
            None => {}
        }
    }
    // Un ordre attend sa cible : le clic la lui donne.
    let saisie = sel.en_saisie();
    let mut cible = None;
    if let (Some((debut, bouge)), Some(c)) = (appui.as_mut(), curseur)
        && boutons.pressed(MouseButton::Left)
    {
        *bouge |= debut.distance(c) > 4.0;
        if *bouge && maj {
            sel.rectangle = Some((*debut, c));
        }
    }
    if boutons.just_released(MouseButton::Left)
        && let Some((debut, bouge)) = appui.take()
    {
        let rayon = (PIXELS_CLIC * v.echelle).max(1.5);
        let (unites, depot) = {
            let mut ctx = Contexte::new(&state.0, &sel, &ex, &terrain, rayon);
            ctx.oeil = oeil.0;
            let sur_depot = |c: Vec2| monde(c).and_then(|p| ctx.depot_sous(p));
            (ctx.cibles(), curseur.filter(|_| sel.choisir_lot && !bouge).and_then(sur_depot))
        };
        match (bouge, maj, curseur) {
            (false, _, Some(c)) if saisie => cible = monde(c),
            // Liste des lots ouverte : un clic sur un dépôt l'y ouvre, ou le choisit.
            (false, _, Some(_)) if depot.is_some() => {
                designation::choix_fait();
                crate::interface::chargement::designer(&mut sel, depot.unwrap_or_default(), &mut toast);
            }
            (false, _, Some(c)) => match crate::positions::sous(&icones.amas, c).filter(|_| icones.actives) {
                // Une icône de la carte ou du globe : toutes les unités qu'elle réunit.
                Some(a) => {
                    sel.selection.choisir(&a.numeros, maj);
                    designation::choix_fait();
                }
                None => match monde(c) {
                    Some(p) => {
                        sel.selection.cliquer(&unites, p, rayon, maj);
                        let unite = crate::selection::plus_proche(&unites, p, rayon);
                        // Sans unité dessous : la fiche du bâtiment, qui est dedans.
                        let batiment = if unite.is_none() && !maj { terrain.batiment_sous(p) } else { None };
                        if sel.batiment != batiment {
                            sel.batiment = batiment;
                        }
                        if unite.is_some() || batiment.is_some() {
                            designation::choix_fait();
                        }
                    }
                    None if !maj => sel.selection.0.clear(),
                    None => {}
                },
            },
            (true, true, Some(c)) => {
                // Rectangle de l'écran : chaque cible y est prise à l'endroit où elle est dessinée.
                let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
                let camera = cameras.iter().find(|(c, _)| c.order == 0);
                let points = unites.iter().filter_map(|u| {
                    let (cam, gt) = camera.filter(|_| !globe.actif())?;
                    let p = ex.position(u.numero).unwrap_or(u.pos);
                    let h = relief.and(ex.hauteur(u.numero)).unwrap_or(0.0);
                    let e = cam.world_to_viewport(gt, sol(v, relief, p) + Vec3::Z * h).ok()?;
                    Some((u.numero, e.to_array()))
                });
                // Et les icônes de la carte ou du globe, à leur place à l'écran.
                let amas = icones
                    .amas
                    .iter()
                    .filter(|_| icones.actives)
                    .flat_map(|a| a.numeros.iter().map(move |&n| (n, a.centre.to_array())));
                sel.selection.rectangle(points.chain(amas), debut.to_array(), c.to_array(), false);
            }
            _ => {}
        }
        sel.rectangle = None;
    }
    let Some(connection) = connection else { return };
    if state.0.status != ConnectionStatus::Connected {
        return;
    }
    use beta1_common::protocol::Consigne;
    let rayon = (PIXELS_CLIC * v.echelle).max(1.5);
    let droit = (boutons.just_pressed(MouseButton::Right) && !interface.0).then(|| curseur.and_then(monde)).flatten();
    let mut navette = None;
    let mut message = None;
    // Les mêmes règles que la prévision ([`crate::designation`]) : le clic fait ce que le curseur annonce.
    let ordres = {
        let mut ctx = Contexte::new(&state.0, &sel, &ex, &terrain, rayon);
        ctx.oeil = oeil.0;
        let c = state.0.catalogue.as_ref();
        let refus = |p: Pos| match ctx.prevoir(p).geste {
            Geste::Refus(pourquoi) => Some(format!("{pourquoi} (Échap : annuler)")),
            _ => None,
        };
        if let Some(p) = cible {
            message = refus(p);
            if message.is_some() {
                Vec::new()
            } else if let Some((depot, ressource)) = sel.lot {
                let fret = crate::commandement::porteurs_fret(&sel.selection, &ctx.unites, &ctx.aeronefs, c);
                let vers = crate::commandement::destination(p, &state.0.depots, &ctx.ravitaillables(&fret), rayon);
                vec![(fret, Consigne::Charger { depot, ressource, quantite: 0.0, vers, navette: sel.navette })]
            } else if let Some(depot) = sel.ravitailler {
                let fret = crate::commandement::vehicules_fret(&sel.selection, &ctx.unites, c);
                match crate::commandement::destination(p, &[], &ctx.ravitaillables(&fret), rayon) {
                    beta1_common::protocol::Destination::Unite(unite) => {
                        vec![(fret, Consigne::Ravitailler { unite, depot })]
                    }
                    _ => Vec::new(),
                }
            } else if let Transbordement::Plage(navire) = sel.transborder {
                vec![(sel.engins.clone(), Consigne::Transborder { navire, plage: p })]
            } else if sel.transborder == Transbordement::Navire {
                navette = ctx.a_vider(p);
                Vec::new()
            } else if sel.decontaminer {
                let a_pied = ctx.unites.iter().filter(|u| u.vehicule.is_none()).map(|u| u.numero);
                let mut fantassins: Vec<u32> = a_pied.filter(|n| sel.selection.0.contains(n)).collect();
                fantassins.sort_unstable();
                vec![(fantassins, Consigne::Decontaminer { zone: p })]
            } else {
                // Rejoindre, Embarquer, Approvisionner : comme un clic droit.
                ctx.droit(p)
            }
        } else if let Some(p) = droit {
            navette = ctx.navette_sous(p).map(|(navire, _)| navire);
            if navette.is_some() { Vec::new() } else { ctx.droit(p) }
        } else if touches.juste(crate::options::Action::Tenir, &clavier) {
            // Les munitions en vol choisies ne reçoivent pas d'ordre.
            let commandables = ctx.unites.iter().map(|u| u.numero).chain(ctx.aeronefs.iter().map(|a| a.numero));
            let mut n: Vec<u32> = commandables
                .filter(|n| sel.selection.0.contains(n))
                .chain(ctx.navires_choisis())
                .chain(ctx.lointaines())
                .collect();
            n.sort_unstable();
            vec![(n, Consigne::Tenir)]
        } else if touches.juste(crate::options::Action::Debarquer, &clavier) {
            let mut n = sel.selection.contenants(&ctx.unites, &ctx.aeronefs);
            n.extend(ctx.navires_choisis());
            n.sort_unstable();
            vec![(n, Consigne::Debarquer)]
        } else {
            Vec::new()
        }
    };
    // La cible est donnée : la saisie est finie, sauf si elle ne convenait pas.
    if cible.is_some() && message.is_none() {
        sel.abandonner();
    }
    if let Some(m) = message {
        toast.montrer(m);
    }
    if let Some(n) = navette {
        designation::choix_fait();
        crate::interface::transborder(&mut sel, &state.0, n, &mut toast);
    }
    if ordres.iter().any(|(_, o)| *o == Consigne::Debarquer)
        && crate::interface::debarquer_navire(&mut sel, &state.0, &mut toast)
    {
        return;
    }
    let mut ordres = ordres;
    // Avions : pas d'ordre de se poser vers une piste sans emplacement libre.
    if let Some(c) = &state.0.catalogue
        && let Some(raison) = crate::emplacements::filtrer(&mut ordres, c, &state.0.aeronefs, |roulage, gabarit, p| {
            let pistes = terrain.pistes_autour(p)?;
            let vues = crate::constructions::vues(&state.0, p, beta1_common::piste::RAYON_DESIGNATION + 2_000.0);
            let e = crate::emplacements::emplacements(c, &vues, |q| terrain.pistes_autour(q));
            let pris = crate::emplacements::pris(&state.0.aeronefs);
            crate::emplacements::refus_poser(roulage, gabarit, p, &pistes, &e, &pris)
        })
    {
        toast.montrer(format!("Se poser : {raison}"));
    }
    let ordres: Vec<_> = ordres.into_iter().filter(|(n, _)| !n.is_empty()).collect();
    if !ordres.is_empty() {
        let formation = crate::interface::formation_choisie(&state.0, &sel);
        crate::interface::envoyer(&connection, ordres, formation, &mut toast);
    }
}

/// Textes du catalogue, une fois reçu (noms des unités de la sélection).
fn textes_selection(state: Res<StateRes>, mut sel: ResMut<SelectionRes>) {
    if sel.textes.is_none()
        && let Some(c) = &state.0.catalogue
    {
        sel.textes = Some(Textes::new(c));
    }
}

/// Noms des navires du scénario (« Tonnerre »), une fois connus le catalogue et le scénario
/// que joue le serveur.
fn nommer_navires(serveur: Res<ServeurRes>, mut state: ResMut<StateRes>) {
    if !state.0.noms_navires.is_empty() {
        return;
    }
    let noms: Vec<String> = state
        .0
        .catalogue
        .as_ref()
        .and_then(|c| c.contenu().scenarios.iter().find(|s| s.id == serveur.scenario()))
        .map(|s| s.navires.iter().map(|n| n.nom.clone()).collect())
        .unwrap_or_default();
    if !noms.is_empty() {
        state.0.noms_navires = noms;
    }
}

/// Envoie la vue au serveur quand la caméra a bougé.
fn envoyer_vue(connection: Option<NonSend<Connection>>, state: Res<StateRes>, mut vue: ResMut<VueRes>) {
    let (Some(connection), Some(v)) = (connection, &mut vue.0) else { return };
    if state.0.status != ConnectionStatus::Connected {
        return;
    }
    if let Some(m) = v.message()
        && !connection.send(&m.encode())
    {
        warn!("vue non envoyée");
    }
}

/// Demande au serveur les itinéraires des unités au sol choisies quand la sélection
/// change ; oublie ceux des unités qui ne sont plus suivies.
fn envoyer_suivies(
    connection: Option<NonSend<Connection>>,
    mut state: ResMut<StateRes>,
    sel: Res<SelectionRes>,
    mut abonnement: Local<crate::itineraires::Abonnement>,
) {
    let Some(connection) = connection else { return };
    if state.0.status != ConnectionStatus::Connected {
        abonnement.oublier();
        return;
    }
    if !sel.is_changed() && !state.is_changed() {
        return;
    }
    let (unites, navires) = (sel.connues.unites(&state.0.unites), sel.connues.navires(&state.0.navires));
    let aeronefs = sel.connues.aeronefs(&state.0.aeronefs);
    let voulue = crate::itineraires::a_suivre(&sel.selection, &unites, &aeronefs, &navires);
    let Some(m) = abonnement.message(voulue) else { return };
    if !connection.send(&m.encode()) {
        warn!("unités suivies non envoyées");
        abonnement.oublier();
        return;
    }
    let suivies = abonnement.suivies();
    if state.0.itineraires.keys().any(|n| !suivies.contains(n)) {
        state.0.itineraires.retain(|n, _| suivies.contains(n));
    }
}

/// Place la caméra (orbite autour du point visé), le repère du globe et le fond.
#[allow(clippy::too_many_arguments)]
pub(crate) fn placer_camera(
    vue: Res<VueRes>,
    mut globe: ResMut<GlobeRes>,
    fenetres: Query<&Window>,
    terrain: Res<Terrain>,
    temps: Res<Time>,
    mut z: Local<f32>,
    mut fond: ResMut<ClearColor>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<Camera3d>>,
    visee: Res<crate::interface::HauteurVisee>,
    mut oeil: ResMut<Oeil>,
) {
    let Some(v) = &vue.0 else { return };
    let dist = v.distance(hauteur(&fenetres));
    // Point visé à l'altitude du sol, plus la hauteur des modèles suivis (lissée : pas de
    // saut quand une tile arrive ou qu'un aéronef décolle).
    let voulu = if dist <= crate::relief::VISIBLE {
        terrain.altitude(v.centre).map(|h| h + visee.0).unwrap_or(*z)
    } else {
        0.0
    };
    *z += (voulu - *z) * (1.0 - (-temps.delta_secs() * 8.0).exp());
    let c = v.monde(v.centre);
    let actif = globe.actif();
    if let Some(g) = &mut globe.globe {
        g.poser(dist, c);
    }
    for (mut t, mut p) in &mut cameras {
        let mut o = v.oeil(dist, *z);
        // De près, l'œil reste au-dessus du relief qu'il survole (une pente derrière lui).
        if dist <= crate::relief::VISIBLE
            && let Some(h) = terrain.altitude(v.position([o[0], o[1]]))
        {
            o[2] = o[2].max(h + crate::vue::OEIL_SOL);
        }
        *t = Transform::from_xyz(o[0], o[1], o[2]).looking_at(Vec3::new(c[0], c[1], *z), Vec3::Z);
        oeil.0 = Some((v.position([o[0], o[1]]), o[2]));
        // Sous l'orbite la plus basse : on lève la tête vers le ciel.
        t.rotate_local_x(v.regard(dist));
        if let Projection::Perspective(p) = &mut *p {
            p.near = (dist * 0.01).clamp(0.1, 50_000.0);
            // Au sol, au moins jusqu'à l'horizon (relief lointain) ; au-dessus, selon la distance.
            let horizon = if dist <= crate::relief::VISIBLE { crate::relief::horizon() } else { 0.0 };
            p.far = (dist * 1.6).max(horizon) + if actif { 2.0e7 } else { 0.0 };
        }
    }
    // Du fond sombre de la carte à l'espace.
    let n = lisse(G0 * 2.0, 6.0e6, dist);
    let m = |a: f32, b: f32| a + (b - a) * n;
    let voulu = Color::srgb(m(0.07, 0.01), m(0.08, 0.012), m(0.07, 0.02));
    if fond.0 != voulu {
        fond.0 = voulu;
    }
}

/// Tick du dernier message de zombies, et instant (s) de sa réception.
#[derive(Default)]
struct HorlogeZombies {
    tick: u64,
    /// Temps du jeu (s) à la réception.
    recu: f32,
}

/// Unités extrapolées, instant (s) de réception de leur dernier état et de l'image précédente.
#[derive(Default)]
struct HorlogeUnites {
    extrapolation: crate::extrapolation::Extrapolation,
    tick: u64,
}

/// Point du rendu au sol (au-dessus du relief, s'il est chargé).
pub fn sol(v: &Vue, terrain: Option<&Terrain>, p: Pos) -> Vec3 {
    let m = v.monde(p);
    let z = terrain.and_then(|t| t.altitude(p)).map_or(0.0, |h| h + 0.3);
    Vec3::new(m[0], m[1], z)
}

/// Temps du jeu (s) depuis le lancement : le temps réel, à la vitesse du serveur (accéléré en
/// essai local, ralenti quand le serveur ne suit plus, A-02). Cumulé image par image : un
/// changement de cadence infléchit l'horloge sans la faire sauter.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct TempsDuJeu(pub f32);

/// Avance le temps du jeu de l'image, à la vitesse du temps en vigueur.
pub(crate) fn avancer_temps_du_jeu(state: Res<StateRes>, temps: Res<Time>, mut jeu: ResMut<TempsDuJeu>) {
    jeu.0 += temps.delta_secs() * state.0.vitesse_du_temps();
}

/// Unités et aéronefs estimés entre deux états, à chaque image ; avant le suivi
/// de la caméra et le dessin, qui lisent les mêmes positions.
pub(crate) fn extrapoler(
    state: Res<StateRes>,
    jeu: Res<TempsDuJeu>,
    temps: Res<Time>,
    terrain: Res<Terrain>,
    mut ex: ResMut<Extrapolees>,
) {
    let maintenant = jeu.0;
    let Extrapolees { unites, aeronefs, horloge, ecarts, plafonds } = &mut *ex;
    let tick = state.0.tick_unites;
    if tick != unites.tick {
        unites.tick = tick;
        unites.extrapolation.recevoir_avec_navires(tick, &state.0.unites, &state.0.navires);
        aeronefs.0.tick = tick;
        aeronefs.0.extrapolation.recevoir_vols(tick, &state.0.aeronefs, &state.0.munitions);
        horloge.recevoir(maintenant, tick);
    }
    // Heure du serveur, sans la gigue du réseau ; avant tout état, celle du dernier tick.
    let serveur = horloge.maintenant(maintenant).unwrap_or(tick as f32 / TICKS_PER_SECOND as f32);
    unites.extrapolation.avancer(serveur);
    aeronefs.0.extrapolation.avancer(serveur);
    // Le serveur tient la hauteur au-dessus du sol : dessiné ainsi, un aéronef recopierait
    // chaque bosse du relief. Il vole au-dessus d'une altitude de référence (son plafond),
    // le relief le plus haut de sa route des secondes qui viennent, lissée : il monte avant
    // une crête et redescend doucement après ; en patrouille, le point le plus haut du
    // circuit (altitude fixe). Près du sol, la référence rejoint le sol sous lui : il se pose
    // sur la piste. Munitions et plateformes partent du plafond de qui les lâche.
    let dt = temps.delta_secs();
    let ex = &aeronefs.0.extrapolation;
    let mut vus = std::collections::BTreeSet::new();
    let aeronefs_vus = state.0.aeronefs.iter().map(|a| {
        let voie = match (a.patrouille, a.phase) {
            (Some(c), beta1_common::protocol::PhaseVol::Croisiere) => Voie::Circuit(c),
            _ => Voie::Devant,
        };
        (a.numero, a.pos, voie, None)
    });
    let munitions = state.0.munitions.iter().map(|m| (m.numero, m.pos, Voie::Devant, Some(m.tireur)));
    for (numero, pos, voie, tireur) in aeronefs_vus.chain(munitions).collect::<Vec<_>>() {
        vus.insert(numero);
        let e = ex.position(numero).unwrap_or(pos);
        let Some(ici) = terrain.altitude(e) else {
            ecarts.insert(numero, 0.0);
            continue;
        };
        let voulu = match voie {
            Voie::Circuit(c) => (0..48).filter_map(|i| terrain.altitude(c.point(i as f32 / 48.0))).fold(ici, f32::max),
            Voie::Devant => {
                let cap = ex.cap(numero).unwrap_or(0.0);
                let vitesse = ex.mouvement(numero).map_or(0.0, |m| m.vitesse);
                crate::vol::devant(e, cap, vitesse, |p| terrain.altitude(p)).max(ici)
            }
        };
        let depart = tireur.and_then(|t| plafonds.get(&t).copied()).unwrap_or(voulu);
        let plafond = plafonds.entry(numero).or_insert(depart);
        *plafond = crate::vol::lisser(*plafond, voulu, dt);
        let h = ex.hauteur(numero).unwrap_or(0.0);
        ecarts.insert(numero, crate::vol::ecart(*plafond, ici, h));
    }
    // Plateformes sous voile : du plafond de l'avion le plus proche au sol.
    for p in &state.0.plateformes {
        vus.insert(p.numero);
        let Some(ici) = terrain.altitude(p.pos) else { continue };
        let depart = state
            .0
            .aeronefs
            .iter()
            .filter(|a| a.pos.distance(p.pos) < 500.0)
            .min_by(|a, b| a.pos.distance(p.pos).total_cmp(&b.pos.distance(p.pos)))
            .and_then(|a| plafonds.get(&a.numero).copied())
            .unwrap_or(ici);
        let plafond = plafonds.entry(p.numero).or_insert(depart);
        *plafond = crate::vol::lisser(*plafond, ici, dt);
        ecarts.insert(p.numero, crate::vol::ecart(*plafond, ici, f32::from(p.hauteur) / 10.0));
    }
    ecarts.retain(|n, _| vus.contains(n));
    plafonds.retain(|n, _| vus.contains(n));
}

/// Route dont on prend le relief le plus haut.
#[derive(Clone, Copy)]
enum Voie {
    /// Le circuit d'une patrouille, en entier.
    Circuit(beta1_common::protocol::Patrouille),
    /// Devant lui, sur sa route des secondes qui viennent.
    Devant,
}

/// Grille des tiles, zombies et unités, en traits posés au sol.
#[allow(clippy::too_many_arguments)]
fn dessiner(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    fenetres: Query<&Window>,
    (temps, jeu): (Res<Time>, Res<TempsDuJeu>),
    terrain: Res<Terrain>,
    mut horloge: Local<HorlogeZombies>,
    ex: Res<Extrapolees>,
    vehicules: Res<crate::vehicules::VehiculesRes>,
    mut poses: ResMut<crate::vehicules::PosesVehicules>,
    (foule, mut zombies3d): (Res<crate::foule::FouleRes>, ResMut<crate::foule::PosesZombies>),
    mut gizmos: Gizmos,
    (mode, calques, plateformes): (
        Res<Mode>,
        Res<crate::calques::Calques>,
        Option<Res<crate::constructions::PlateformesPosees>>,
    ),
    (fantassins, mut poses_fantassins): (
        Res<crate::fantassins::FantassinsRes>,
        ResMut<crate::fantassins::PosesFantassins>,
    ),
) {
    // Véhicules, aéronefs, fantassins et zombies à poser avec leurs modèles : aucun si on ne
    // dessine pas.
    poses.0.clear();
    poses_fantassins.0.clear();
    zombies3d.zombies.clear();
    zombies3d.corps.clear();
    zombies3d.tas.clear();
    let maintenant = temps.elapsed_secs();
    let Extrapolees { unites, aeronefs, .. } = &*ex;
    if state.0.zombies.tick != horloge.tick {
        *horloge = HorlogeZombies { tick: state.0.zombies.tick, recu: jeu.0 };
    }
    // Ticks écoulés depuis le dernier message, en temps du jeu : les zombies avancent à
    // l'estime entre deux états.
    let dt = (jeu.0 - horloge.recu) * TICKS_PER_SECOND as f32;
    let Some(v) = &vue.0 else { return };
    if globe.actif() {
        return;
    }
    let Ok(f) = fenetres.single() else { return };
    // De près, sur le relief ; de loin, sur la carte.
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    // Grille des tiles : un carré autour du point visé, assez grand pour l'écran.
    let demi = Vec2::new(f.width(), f.height()).max_element() * v.echelle;
    let c = v.monde(v.centre);
    let (bas, haut) = (Vec2::new(c[0], c[1]) - demi, Vec2::new(c[0], c[1]) + demi);
    // Bords des tiles : l'origine est au centre de sa tile, les bords tombent sur ±500 + k × 1 000.
    if v.echelle < 15.0 && relief.is_none() {
        let grille = Color::srgb(0.2, 0.24, 0.2);
        let premier = |x: f32| ((x + 500.0) / 1000.0).floor() * 1000.0 - 500.0;
        let mut x = premier(bas.x);
        while x <= haut.x {
            gizmos.line(Vec3::new(x, bas.y, 0.0), Vec3::new(x, haut.y, 0.0), grille);
            x += 1000.0;
        }
        let mut y = premier(bas.y);
        while y <= haut.y {
            gizmos.line(Vec3::new(bas.x, y, 0.0), Vec3::new(haut.x, y, 0.0), grille);
            y += 1000.0;
        }
    }
    // L'éditeur dessine ce qu'il édite, pas ce que simule le serveur.
    if *mode == Mode::Editeur {
        return;
    }
    let mut modeles = Modeles {
        vehicules: &vehicules,
        poses: &mut poses.0,
        fantassins: &fantassins,
        poses_fantassins: &mut poses_fantassins.0,
    };
    // Heure du serveur (s), sans la gigue du réseau : les projectiles avancent image par image.
    let serveur = ex.horloge.maintenant(jeu.0).unwrap_or(state.0.tick_unites as f32 / TICKS_PER_SECOND as f32);
    dessiner_unites(
        v,
        relief,
        &state.0,
        serveur,
        &unites.extrapolation,
        &sel,
        calques.cercles,
        &mut modeles,
        &mut gizmos,
    );
    dessiner_navires(v, relief, &state.0, &unites.extrapolation, &sel, &mut modeles, &mut gizmos);
    let hauteurs = |n: u32| ex.hauteur(n);
    dessiner_munitions(v, relief, &state.0, &aeronefs.0.extrapolation, &hauteurs, &sel, &mut modeles, &mut gizmos);
    dessiner_aeronefs(
        v,
        relief,
        &state.0,
        &aeronefs.0.extrapolation,
        &hauteurs,
        &sel,
        maintenant,
        modeles,
        &mut gizmos,
    );

    let modeles_plateformes = relief.is_some() && plateformes.is_some_and(|p| p.modeles);
    dessiner_plateformes(v, relief, &state.0, &ex, modeles_plateformes, &mut gizmos);
    if v.echelle > ECHELLE_FOULE {
        return;
    }
    // Disque de 1 km : au-delà, pas de zombies individuels ; sur la carte seulement (au sol,
    // tracé au niveau de la mer, il ne se voyait que sur l'eau, comme un trait parasite).
    if relief.is_none() {
        gizmos.circle(Isometry3d::from_translation(Vec3::new(c[0], c[1], 0.0)), 1000.0, Color::srgb(0.3, 0.3, 0.25));
    }
    let rayon = RAYON_ZOMBIE.max(PIXELS_ZOMBIE * v.echelle);
    let rouge = crate::interface::charte::ZOMBIE;
    // En chasse : plus vif.
    let orange = crate::interface::charte::CHASSE;
    // Sur le relief, avec les modèles : des zombies en 3D (`foule`), un anneau orange
    // aux pieds de ceux qui chassent ; sinon, des points.
    let en_3d = relief.is_some() && foule.prete();
    if en_3d {
        for (id, p) in foule.corps() {
            zombies3d.corps.push(crate::foule::PoseCorps { id, pieds: sol(v, relief, p) - Vec3::Z * 0.3 });
        }
        poser_tas(v, relief, &state.0, &foule, &mut zombies3d.tas);
    }
    for (n, p, e) in state.0.zombies.suivis(dt) {
        let chasse = e.etat() == beta1_common::protocol::ETAT_CHASSE;
        let pieds = sol(v, relief, p);
        if en_3d {
            zombies3d.zombies.push(crate::foule::PoseZombie {
                n,
                pieds: pieds - Vec3::Z * 0.3,
                cap: f32::from(e.cap) / 256.0 * std::f32::consts::TAU,
                vitesse: e.vitesse(),
                chasse,
                feu: state.0.feux.get(&p.tile).is_some_and(|f| f.en_feu.contient(crate::feux::case(p.local))),
            });
            if chasse && calques.cercles {
                gizmos.circle(Isometry3d::from_translation(pieds), ANNEAU_PIEDS, orange).resolution(12);
            }
            continue;
        }
        let couleur = if chasse { orange } else { rouge };
        gizmos.circle(Isometry3d::from_translation(pieds), rayon, couleur).resolution(8);
    }
}

/// Tas de corps tenus par le serveur (A-16, module `tas`) : les cases à moins de
/// [`crate::tas::PORTEE`] du point visé, les plus proches d'abord. Les corps tombés
/// sous nos yeux (`foule`) restent où ils sont tombés et sont décomptés de leur case.
fn poser_tas(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    foule: &crate::foule::FouleRes,
    poses: &mut Vec<crate::foule::PoseTas>,
) {
    use crate::tas;
    let mut locaux: BTreeMap<(TileId, u16), u16> = BTreeMap::new();
    for (_, p) in foule.corps() {
        if let Some(c) = tas::case_de(p) {
            *locaux.entry((p.tile, c)).or_default() += 1;
        }
    }
    let mut cases: Vec<(f32, TileId, u16, u16)> = Vec::new();
    for (tile, liste) in &state.corps {
        // Tile entière trop loin : rien à voir (demi-diagonale d'une tile, 710 m).
        if (Pos { tile: *tile, local: [0.0, 0.0] }).distance(v.centre) > tas::PORTEE + 710.0 {
            continue;
        }
        for &(case, n) in liste {
            let d = tas::centre(*tile, case).distance(v.centre);
            let n = n.saturating_sub(locaux.get(&(*tile, case)).copied().unwrap_or(0));
            if d <= tas::PORTEE && n > 0 {
                cases.push((d, *tile, case, n));
            }
        }
    }
    cases.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, tile, case, n) in cases {
        for c in tas::generer(tile, case, n) {
            if poses.len() >= tas::MAX_CORPS {
                return;
            }
            let pieds = sol(v, relief, c.pos) + Vec3::Z * (c.hauteur - 0.3);
            poses.push(crate::foule::PoseTas { pieds, cap: c.cap, graine: c.graine });
        }
    }
}

/// Unités (sélection, but, mordues), tirs récents, rectangle de sélection. Un
/// véhicule : sur le relief, son modèle s'il est prêt (posé par `vehicules`) ;
/// sinon un rectangle de 7 × 3 m et un trait vers l'avant. Sur le relief, un anneau
/// bleu au sol sous chaque soldat et véhicule qui n'est pas choisi, comme l'anneau des
/// zombies qui chassent : nos unités se repèrent dans une scène chargée ou par mauvais
/// temps ; choisies, elles ont l'anneau de la sélection, mordues, celui des mordus. Sans
/// `cercles` (calque), il ne reste que celui de la sélection.
#[allow(clippy::too_many_arguments)]
fn dessiner_unites(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    serveur: f32,
    extrapolation: &crate::extrapolation::Extrapolation,
    sel: &SelectionRes,
    cercles: bool,
    modeles: &mut Modeles,
    gizmos: &mut Gizmos,
) {
    let pt = |p: Pos| sol(v, relief, p);
    // Trait léger d'une unité choisie (dessinée en `c`) vers son but : son itinéraire réel
    // s'il est connu, sinon tout droit.
    let trait_vers = |gizmos: &mut Gizmos, c: Vec3, u: &beta1_common::protocol::UniteVue, but: Pos| {
        let couleur = Color::srgba(0.93, 0.89, 0.82, 0.3);
        match state.itineraires.get(&u.numero).and_then(|i| i.restant(u.pos)) {
            Some(r) => gizmos.linestrip(std::iter::once(c).chain(r.trace.iter().skip(1).map(|p| pt(*p))), couleur),
            None => gizmos.line(c, pt(but), couleur),
        }
    };
    let rayon = RAYON_UNITE.max(PIXELS_UNITE * v.echelle);
    // Charte : amis en bleu horizon, mordus en cuivre, sélection en papier.
    let vert = crate::interface::charte::AMI;
    let violet = crate::interface::charte::CUIVRE;
    let jaune = crate::interface::charte::PAPIER;
    // De loin, une taille minimale à l'écran pour les véhicules.
    let k = (PIXELS_VEHICULE * v.echelle / crate::selection::RAYON_VEHICULE).max(1.0);
    // Tireurs de la dernière seconde : un fantassin là tire.
    let tirs_recents: Vec<Pos> = state
        .tirs
        .iter()
        .filter(|(_, recu)| state.tick_unites.saturating_sub(*recu) < u64::from(TICKS_PER_SECOND))
        .map(|(t, _)| t.de)
        .collect();
    for u in &state.unites {
        let c = pt(extrapolation.position(u.numero).unwrap_or(u.pos));
        // Sur la carte, le symbole (taille fixe à l'écran) vient de `positions` : ici, le
        // seul trait vers le but d'une unité choisie.
        if relief.is_none() {
            if sel.selection.0.contains(&u.numero)
                && let Some(b) = u.but
            {
                trait_vers(gizmos, c, u, b);
            }
            continue;
        }
        if u.vehicule.is_some() {
            let cap = extrapolation.cap(u.numero).unwrap_or(f32::from(u.cap) / 256.0 * std::f32::consts::TAU);
            let id =
                state.catalogue.as_ref().and_then(|cat| cat.unites().get(usize::from(u.genre))).map(|t| t.id.as_str());
            let modele = modele_de(state, beta1_common::affichage::GenreModele::Unite, id)
                .filter(|m| relief.is_some() && modeles.vehicules.a_modele(m));
            match modele {
                Some(modele) => {
                    let tourelle = u.tourelle.map(|t| f32::from(t) / 256.0 * std::f32::consts::TAU);
                    // Artillerie : canon au-dessus de la cabine en route ; pointé vers le coup, haut,
                    // tant qu'elle tire.
                    let artillerie = state.catalogue.as_ref().is_some_and(|cat| crate::state::artillerie(cat, u.genre));
                    let (tourelle, site) = match (artillerie, state.pointages.get(&u.numero)) {
                        (true, Some(&(cap_tir, _))) => (Some(cap_tir), Some(crate::vehicules::SITE_TIR)),
                        (true, None) => (tourelle, Some(crate::vehicules::SITE_ROUTE)),
                        (false, _) => (tourelle, None),
                    };
                    modeles.poses.push(crate::vehicules::PoseVehicule {
                        numero: u.numero,
                        modele,
                        centre: c,
                        cap,
                        echelle: k,
                        vol: None,
                        tourelle,
                        site,
                        orientation: None,
                    })
                }
                None => {
                    let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
                    let (l, w) = (avant * 3.5 * k, cote * 1.5 * k);
                    gizmos.linestrip([c + l + w, c - l + w, c - l - w, c + l - w, c + l + w], vert);
                    gizmos.line(c, c + l * 1.4, vert);
                }
            }
            let r = crate::selection::RAYON_VEHICULE * k;
            if cercles && !sel.selection.0.contains(&u.numero) {
                gizmos.circle(Isometry3d::from_translation(c), r * 1.15, vert).resolution(20);
            }
            if sel.selection.0.contains(&u.numero) {
                gizmos.circle(Isometry3d::from_translation(c), r * 1.3, jaune).resolution(20);
                if let Some(b) = u.but {
                    trait_vers(gizmos, c, u, b);
                    let b = pt(b);
                    gizmos.rect(Isometry3d::from_translation(b), Vec2::splat(r), jaune);
                }
            }
            continue;
        }
        let mordue = u.drapeaux & beta1_common::protocol::U_MORDUE != 0;
        let couleur = if mordue { violet } else { vert };
        let a = extrapolation.cap(u.numero).unwrap_or(f32::from(u.cap) / 256.0 * std::f32::consts::TAU);
        // Fantassin : son personnage (`fantassins`) s'il est prêt, sinon un cercle et son cap.
        let id = state.catalogue.as_ref().and_then(|cat| cat.unites().get(usize::from(u.genre))).map(|t| t.id.as_str());
        let personnage = modele_de(state, beta1_common::affichage::GenreModele::Unite, id)
            .unwrap_or_else(|| crate::fantassins::DEFAUT.to_owned());
        if modeles.fantassins.a_modele(&personnage) {
            let vitesse = extrapolation.mouvement(u.numero).map_or(0.0, |m| m.vitesse);
            let tire = tirs_recents.iter().any(|p| p.distance(u.pos) < 2.0);
            modeles.poses_fantassins.push(crate::fantassins::PoseFantassin {
                numero: u.numero,
                modele: personnage,
                pieds: c,
                cap: a,
                geste: crate::fantassins::Geste::de(vitesse, tire),
            });
            if !cercles {
                // Le personnage seul.
            } else if mordue {
                gizmos.circle(Isometry3d::from_translation(c), 0.7, couleur).resolution(12);
            } else if !sel.selection.0.contains(&u.numero) {
                // Comme l'anneau d'un zombie qui chasse, en bleu.
                gizmos.circle(Isometry3d::from_translation(c), ANNEAU_PIEDS, vert).resolution(12);
            }
        } else {
            gizmos.circle(Isometry3d::from_translation(c), rayon, couleur).resolution(12);
            gizmos.line(c, c + Vec3::new(a.cos(), a.sin(), 0.0) * rayon * 2.0, couleur);
        }
        if sel.selection.0.contains(&u.numero) {
            gizmos.circle(Isometry3d::from_translation(c), rayon * 1.8, jaune).resolution(16);
            if let Some(b) = u.but {
                trait_vers(gizmos, c, u, b);
                let b = pt(b);
                let x = rayon;
                gizmos.line(b - Vec3::new(x, x, 0.0), b + Vec3::new(x, x, 0.0), jaune);
                gizmos.line(b - Vec3::new(x, -x, 0.0), b + Vec3::new(x, -x, 0.0), jaune);
            }
        }
    }
    // Tirs : le projectile file à la vitesse de sa munition, de la bouche de l'arme au point
    // visé, en un trait lumineux de la longueur qu'il parcourt en [`TRAINEE`] s, comme un traceur
    // vu à l'œil ; roquettes et missiles laissent une traînée de fumée, le lance-flammes un jet.
    // Le tir indirect n'en a pas : ses obus en vol sont dessinés (`dessiner_munitions`).
    let doux = if crate::accessibilite::epilepsie() { 0.4 } else { 1.0 };
    for (t, recu) in &state.tirs {
        let Some(c) = state.catalogue.as_ref() else { break };
        let (Some(arme), Some(m)) = (c.armes().get(usize::from(t.arme)), crate::state::munition_tir(c, t)) else {
            continue;
        };
        if arme.indirect.is_some() || m.vitesse <= 0.0 {
            continue;
        }
        let obus = m.rayon_effet > 0.0;
        let vers = pt(t.vers()) + Vec3::Z * if obus { 0.3 } else { HAUTEUR_CIBLE };
        let de = pt(t.de);
        let depart = if t.hauteur > 0 {
            // Arme de bord d'un aéronef : de la porte, du bord où il tire.
            let bord = (vers - de).truncate().normalize_or_zero() * PORTE.x;
            de + bord.extend(f32::from(t.hauteur) + PORTE.y)
        } else if obus || arme.tourelle {
            de + Vec3::Z * 2.2
        } else {
            de + Vec3::Z * HAUTEUR_EPAULE
        };
        let longueur = depart.distance(vers);
        if longueur < 0.5 {
            continue;
        }
        let dir = (vers - depart) / longueur;
        // Chemin parcouru depuis le départ du coup, à l'heure du serveur.
        let age = (serveur - *recu as f32 / TICKS_PER_SECOND as f32).max(0.0);
        let tete = age * m.vitesse;
        let trainee = (m.vitesse * TRAINEE).clamp(1.5, 40.0);
        if tete - trainee > longueur {
            continue;
        }
        let (queue, tete) = ((tete - trainee).clamp(0.0, longueur), tete.min(longueur));
        if m.incendiaire {
            // Un jet, de l'arme à sa tête qui avance.
            gizmos.line(depart, depart + dir * tete, Color::srgba(1.0, 0.45, 0.15, 0.85 * doux));
            continue;
        }
        let couleur = if obus { Color::srgba(1.0, 0.62, 0.25, doux) } else { Color::srgba(1.0, 0.86, 0.55, doux) };
        gizmos.line(depart + dir * queue, depart + dir * tete, couleur);
        if m.vitesse < FUMEE_SOUS {
            gizmos.line(depart, depart + dir * queue, Color::srgba(0.75, 0.75, 0.72, 0.3 * doux));
        }
    }
}

/// Durée dont un traceur montre le chemin derrière lui (s) : la trace d'un projectile à l'œil.
const TRAINEE: f32 = 0.025;
/// Hauteur d'où tire un fantassin (m) : l'épaule.
const HAUTEUR_EPAULE: f32 = 1.4;
/// Hauteur visée sur un zombie (m) : le torse.
const HAUTEUR_CIBLE: f32 = 1.1;
/// Sous cette vitesse (m/s), le projectile est une roquette ou un missile : traînée de fumée.
const FUMEE_SOUS: f32 = 400.0;

/// Cadre du rectangle de sélection, à l'écran.
#[derive(Component)]
struct CadreSelection;

/// Cadre du rectangle de sélection : un nœud d'interface, dans le plan de l'écran.
fn cadre_selection(mut commands: Commands, sel: Res<SelectionRes>, mut cadre: Query<&mut Node, With<CadreSelection>>) {
    let Ok(mut n) = cadre.single_mut() else {
        commands.spawn((
            CadreSelection,
            Node {
                position_type: PositionType::Absolute,
                border: UiRect::all(px(1)),
                display: Display::None,
                ..default()
            },
            BorderColor::all(crate::interface::charte::PAPIER),
            BackgroundColor(Color::srgba(0.93, 0.89, 0.82, 0.08)),
            GlobalZIndex(10),
            // Le monde se voit au travers, même en contraste élevé.
            crate::interface::acces::SansContraste,
        ));
        return;
    };
    match sel.rectangle {
        Some((a, b)) => {
            let (min, max) = (a.min(b), a.max(b));
            n.display = Display::Flex;
            let k = crate::accessibilite::echelle_ui();
            n.left = px(min.x / k);
            n.top = px(min.y / k);
            n.width = px((max.x - min.x) / k);
            n.height = px((max.y - min.y) / k);
        }
        None => n.display = Display::None,
    }
}

/// Horloge des aéronefs : comme celle des unités, avec l'extrapolation des aéronefs.
struct HorlogeAeronefs(HorlogeUnites);

/// Positions extrapolées des unités et des aéronefs, à chaque image : celles du
/// dessin, que suit aussi la caméra (sans à-coups entre deux états).
#[derive(Resource, Default)]
pub(crate) struct Extrapolees {
    unites: HorlogeUnites,
    aeronefs: HorlogeAeronefs,
    /// Horloge du serveur : l'âge des états sans la gigue du réseau.
    horloge: crate::extrapolation::HorlogeServeur,
    /// Écart dessiné des aéronefs, des munitions et des plateformes à leur hauteur au-dessus du
    /// sol (m) : ils volent au-dessus de leur plafond, pas du sol sous eux ([`crate::vol`]).
    ecarts: BTreeMap<u32, f32>,
    /// Plafond lissé de chacun (altitude de référence, m).
    plafonds: BTreeMap<u32, f32>,
}

impl Extrapolees {
    /// Heure du serveur (s depuis le tick 0), sans la gigue du réseau, au temps du jeu `jeu`.
    pub(crate) fn heure_serveur(&self, jeu: f32) -> Option<f32> {
        self.horloge.maintenant(jeu)
    }

    /// Position dessinée d'une unité ou d'un aéronef.
    pub(crate) fn position(&self, numero: u32) -> Option<Pos> {
        self.unites.extrapolation.position(numero).or_else(|| self.aeronefs.0.extrapolation.position(numero))
    }

    /// Cap dessiné d'une unité ou d'un navire (radians depuis l'est).
    pub(crate) fn cap(&self, numero: u32) -> Option<f32> {
        self.unites.extrapolation.cap(numero)
    }

    /// Mouvement d'une unité ou d'un navire : vitesse (m/s), virage.
    pub(crate) fn mouvement(&self, numero: u32) -> Option<crate::extrapolation::Mouvement> {
        self.unites.extrapolation.mouvement(numero)
    }

    /// Hauteur dessinée d'un aéronef ou d'une munition au-dessus du sol sous lui (m).
    pub(crate) fn hauteur(&self, numero: u32) -> Option<f32> {
        let h = self.aeronefs.0.extrapolation.hauteur(numero)?;
        Some(h + self.ecart(numero))
    }

    /// Écart dessiné au-dessus de la hauteur au sol reçue du serveur (m) : celui d'une
    /// plateforme de largage, qui n'est pas extrapolée.
    pub(crate) fn ecart(&self, numero: u32) -> f32 {
        self.ecarts.get(&numero).copied().unwrap_or(0.0)
    }
}

impl Default for HorlogeAeronefs {
    fn default() -> Self {
        HorlogeAeronefs(HorlogeUnites { extrapolation: crate::extrapolation::Extrapolation::aeronefs(), tick: 0 })
    }
}

/// Modèles des véhicules, des aéronefs et des fantassins : prêts ou non, et poses à remplir
/// pour `vehicules` et `fantassins`.
struct Modeles<'a> {
    vehicules: &'a crate::vehicules::VehiculesRes,
    poses: &'a mut Vec<crate::vehicules::PoseVehicule>,
    fantassins: &'a crate::fantassins::FantassinsRes,
    poses_fantassins: &'a mut Vec<crate::fantassins::PoseFantassin>,
}

/// Modèle 3D d'un type du catalogue, d'après l'affichage du serveur.
/// Modèle d'un type (unité, aéronef, construction) d'après l'affichage reçu du serveur.
pub fn modele_de(state: &ClientState, genre: beta1_common::affichage::GenreModele, id: Option<&str>) -> Option<String> {
    state.affichage.as_ref()?.modele(genre, id?).map(str::to_owned)
}

/// Navires : leur modèle sur l'eau s'il est prêt (posé par `vehicules`), sinon une coque en
/// traits à leurs dimensions ; sur la carte, la coque à plat. Choisis : un cercle, le trait
/// vers leur but ; échoués, une coque cuivre.
fn dessiner_navires(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    extrapolation: &crate::extrapolation::Extrapolation,
    sel: &SelectionRes,
    modeles: &mut Modeles,
    gizmos: &mut Gizmos,
) {
    let jaune = crate::interface::charte::PAPIER;
    for n in &state.navires {
        let p = extrapolation.position(n.numero).unwrap_or(n.pos);
        let cap = extrapolation.cap(n.numero).unwrap_or(f32::from(n.cap) / 256.0 * std::f32::consts::TAU);
        // À flot : au niveau de la mer dessinée, ou sur l'estran couvert où il est.
        let c = sol(v, relief, p);
        let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
        let type_ = state.catalogue.as_ref().and_then(|cat| cat.navires().get(usize::from(n.genre)));
        let (longueur, largeur) = type_.map_or((20.0, 6.0), |t| (t.longueur, t.largeur));
        let modele = modele_de(state, beta1_common::affichage::GenreModele::Navire, type_.map(|t| t.id.as_str()))
            .filter(|m| relief.is_some() && modeles.vehicules.a_modele(m));
        if let Some(modele) = modele {
            modeles.poses.push(crate::vehicules::PoseVehicule {
                numero: n.numero,
                modele,
                centre: c,
                cap,
                echelle: 1.0,
                vol: None,
                tourelle: None,
                site: None,
                orientation: None,
            });
        } else {
            // Coque : étrave en pointe, poupe carrée.
            let (l, b) = (longueur / 2.0, largeur / 2.0);
            let q = |x: f32, y: f32| c + avant * x + cote * y;
            let coque = [q(l, 0.0), q(l * 0.7, b), q(-l, b), q(-l, -b), q(l * 0.7, -b), q(l, 0.0)];
            let trait_ = if n.echoue { crate::interface::charte::CUIVRE } else { crate::interface::charte::AMI };
            gizmos.linestrip(coque, trait_);
        }
        if sel.selection.0.contains(&n.numero) {
            let r = crate::selection::rayon_navire(state.catalogue.as_ref(), n.genre);
            gizmos.circle(Isometry3d::from_translation(c), r * 1.1, jaune).resolution(32);
            // Sa route si elle est connue, sinon tout droit vers son but.
            let route = state.itineraires.get(&n.numero).and_then(|i| i.restant(n.pos));
            let trace: Vec<Vec3> = match (&route, n.but) {
                (Some(r), _) => r.trace.iter().skip(1).map(|&p| sol(v, relief, p)).collect(),
                (None, Some(b)) => vec![sol(v, relief, b)],
                (None, None) => Vec::new(),
            };
            if let Some(&b) = trace.last() {
                let trait_ = Color::srgba(0.93, 0.89, 0.82, 0.5);
                gizmos.linestrip(std::iter::once(c).chain(trace.iter().copied()), trait_);
                gizmos.circle(Isometry3d::from_translation(b), 6.0_f32.max(5.0 * v.echelle), jaune).resolution(16);
            }
        }
    }
}

/// Demi-contour d'un avion en traits (m : vers l'avant, vers la gauche), du nez
/// à l'axe de la tuyère ; l'autre moitié en miroir.
const AVION: [(f32, f32); 7] =
    [(7.5, 0.0), (1.5, 0.9), (-4.8, 5.4), (-6.2, 5.4), (-6.2, 0.8), (-7.3, 0.6), (-7.3, 0.0)];

/// Aéronefs : sur le relief, leur modèle s'il est prêt (posé par `vehicules`) ;
/// sinon en traits : un avion à voilure fixe en aile delta ; un hélicoptère en
/// fuselage, poutre de queue et rotor qui tourne en vol. En vol,
/// leur ombre au sol et un trait jusqu'à elle ; choisis, leur point de poser.
#[allow(clippy::too_many_arguments)]
fn dessiner_aeronefs(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    extrapolation: &crate::extrapolation::Extrapolation,
    hauteurs: &dyn Fn(u32) -> Option<f32>,
    sel: &SelectionRes,
    temps: f32,
    modeles: Modeles,
    gizmos: &mut Gizmos,
) {
    use beta1_common::protocol::PhaseVol;
    use std::f32::consts::{FRAC_PI_2, TAU};
    let couleur = crate::interface::charte::AMI;
    let pales = crate::interface::charte::PAPIER;
    let ombre = Color::srgba(0.0, 0.0, 0.0, 0.4);
    let jaune = crate::interface::charte::PAPIER;
    let panne = crate::interface::charte::CUIVRE;
    // De loin, une taille minimale à l'écran (le rotor fait 8 m de rayon).
    let k = (PIXELS_AERONEF * v.echelle / crate::selection::RAYON_AERONEF).max(1.0);
    for a in &state.aeronefs {
        let p = extrapolation.position(a.numero).unwrap_or(a.pos);
        let bas = sol(v, relief, p);
        // Sur la carte, à plat ; sur le relief, à sa hauteur.
        let h = if relief.is_some() { hauteurs(a.numero).unwrap_or(f32::from(a.hauteur) / 10.0) } else { 0.0 };
        let c = bas + Vec3::Z * h;
        let cap = extrapolation.cap(a.numero).unwrap_or(f32::from(a.cap) / 256.0 * TAU);
        let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
        let r = crate::selection::RAYON_AERONEF * k;
        let type_ = state.catalogue.as_ref().and_then(|cat| cat.aeronefs().get(usize::from(a.genre)));
        let (id, fixe) = (type_.map(|t| t.id.as_str()), type_.is_some_and(|t| t.voilure_fixe.is_some()));
        // Sur la carte, le symbole vient de `positions` : ici, le seul trait vers le but.
        if relief.is_none() {
            if sel.selection.0.contains(&a.numero)
                && let Some(b) = a.but
            {
                gizmos.line(c, sol(v, relief, b), Color::srgba(0.93, 0.89, 0.82, 0.3));
            }
            continue;
        }
        let modele = modele_de(state, beta1_common::affichage::GenreModele::Aeronef, id)
            .filter(|m| modeles.vehicules.a_modele(m));
        if let Some(modele) = modele {
            modeles.poses.push(crate::vehicules::PoseVehicule {
                numero: a.numero,
                modele,
                centre: c,
                cap,
                echelle: k,
                vol: Some((a.phase, extrapolation.mouvement(a.numero).unwrap_or_default())),
                tourelle: None,
                site: None,
                orientation: None,
            });
        } else if fixe {
            // Avion : aile delta et plans canard (silhouette du Rafale, 15 m × 11 m), dérive.
            let trait_ = if a.phase == PhaseVol::Panne { panne } else { couleur };
            let q = |x: f32, y: f32| c + (avant * x + cote * y) * k;
            gizmos.linestrip(
                AVION.iter().map(|&(x, y)| q(x, y)).chain(AVION.iter().rev().map(|&(x, y)| q(x, -y))),
                trait_,
            );
            for s in [1.0, -1.0] {
                gizmos.line(q(2.8, 0.8 * s), q(1.6, 2.6 * s), trait_);
            }
            gizmos.line(q(-5.0, 0.0), q(-7.2, 0.0) + Vec3::Z * 2.6 * k, trait_);
        } else {
            let trait_ = if a.phase == PhaseVol::Panne { panne } else { couleur };
            // Fuselage : de 7 m devant à 6 m derrière le mât, 3,2 m de large ; poutre jusqu'à 15 m.
            let f =
                [c + avant * 7.0 * k, c + cote * 1.6 * k, c - avant * 6.0 * k, c - cote * 1.6 * k, c + avant * 7.0 * k];
            gizmos.linestrip(f, trait_);
            let queue = c - avant * 15.0 * k;
            gizmos.line(c - avant * 6.0 * k, queue, trait_);
            gizmos.line(queue - Vec3::Z * 1.2 * k, queue + Vec3::Z * 1.8 * k, trait_);
            // Rotor : disque et quatre pales, qui tournent sauf posé.
            let rotor = c + Vec3::Z * 0.5 * k;
            gizmos.circle(Isometry3d::from_translation(rotor), r, Color::srgba(0.93, 0.89, 0.82, 0.25)).resolution(24);
            let angle = if a.phase == PhaseVol::Pose { cap + FRAC_PI_2 / 2.0 } else { temps * VITESSE_ROTOR };
            for q in 0..2 {
                let t = angle + q as f32 * FRAC_PI_2;
                let d = Vec3::new(t.cos(), t.sin(), 0.0) * r;
                gizmos.line(rotor - d, rotor + d, pales);
            }
        }
        // Son ombre, sauf posé sur le pont d'un navire : elle serait sur la mer, sous la coque.
        if h > 0.5 && !(a.pont.is_some() && a.phase == PhaseVol::Pose) {
            gizmos.circle(Isometry3d::from_translation(bas), r, ombre).resolution(16);
            gizmos.line(bas, c, ombre);
        }
        if sel.selection.0.contains(&a.numero) {
            gizmos.circle(Isometry3d::from_translation(c), r * 1.4, jaune).resolution(24);
            // En route vers le pont d'un navire : un trait jusqu'à lui.
            let navire = a.pont.filter(|_| a.phase != PhaseVol::Pose);
            if let Some(n) = navire.and_then(|n| state.navires.iter().find(|x| x.numero == n)) {
                let q = sol(v, relief, extrapolation.position(n.numero).unwrap_or(n.pos));
                gizmos.line(c, q, Color::srgba(0.93, 0.89, 0.82, 0.3));
            }
            if let Some(b) = a.but {
                let b = sol(v, relief, b);
                gizmos.line(c, b, Color::srgba(0.93, 0.89, 0.82, 0.3));
                gizmos.circle(Isometry3d::from_translation(b), r, jaune).resolution(16);
                gizmos.line(b - cote * r * 0.5, b + cote * r * 0.5, jaune);
            }
        }
    }
}

/// Munitions en vol (bombes) : corps fuselé pointé vers le point d'impact (il pique
/// de plus en plus), ailettes, ombre au sol ; choisie ou tirée par un aéronef choisi :
/// un cercle et la ligne jusqu'au point d'impact, où le souffle est tracé.
#[allow(clippy::too_many_arguments)]
fn dessiner_munitions(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    extrapolation: &crate::extrapolation::Extrapolation,
    hauteurs: &dyn Fn(u32) -> Option<f32>,
    sel: &SelectionRes,
    modeles: &mut Modeles,
    gizmos: &mut Gizmos,
) {
    use std::f32::consts::TAU;
    let couleur = crate::interface::charte::CUIVRE;
    let jaune = crate::interface::charte::PAPIER;
    let ombre = Color::srgba(0.0, 0.0, 0.0, 0.4);
    // De loin, une taille minimale à l'écran (la bombe fait 3 m).
    let k = (PIXELS_AERONEF * v.echelle / crate::selection::RAYON_AERONEF).max(1.0);
    for m in &state.munitions {
        let p = extrapolation.position(m.numero).unwrap_or(m.pos);
        let bas = sol(v, relief, p);
        let h = if relief.is_some() { hauteurs(m.numero).unwrap_or(f32::from(m.hauteur) / 10.0) } else { 0.0 };
        let c = bas + Vec3::Z * h;
        let impact = sol(v, relief, m.but);
        // Axe : vers le point d'impact ; à plat sur la carte, ou à défaut selon son cap.
        let cap = extrapolation.cap(m.numero).unwrap_or(f32::from(m.cap) / 256.0 * TAU);
        let vers = if relief.is_some() { impact - c } else { Vec3::new(impact.x - c.x, impact.y - c.y, 0.0) };
        let avant = vers.try_normalize().unwrap_or(Vec3::new(cap.cos(), cap.sin(), 0.0));
        let cote = Vec3::new(-avant.y, avant.x, 0.0).try_normalize().unwrap_or(Vec3::X);
        let dessus = avant.cross(cote).normalize_or_zero();
        // Sur le relief : le modèle de la munition (nommée comme elle au catalogue des
        // bombes), orienté sur sa trajectoire ; sinon, ou en attendant, en traits.
        let bombe = state.catalogue.as_ref().and_then(|cat| cat.bombes().get(usize::from(m.bombe)));
        let modele = bombe.map(|b| b.id.clone()).filter(|id| relief.is_some() && modeles.vehicules.a_modele(id));
        match modele {
            Some(modele) => modeles.poses.push(crate::vehicules::PoseVehicule {
                numero: m.numero,
                modele,
                centre: c,
                cap,
                echelle: k,
                vol: None,
                tourelle: None,
                site: None,
                orientation: Some(Quat::from_mat3(&Mat3::from_cols(avant, cote, dessus))),
            }),
            None => {
                let (nez, queue) = (c + avant * 1.8 * k, c - avant * 1.5 * k);
                gizmos.line(queue, nez, couleur);
                for d in [cote, -cote, dessus, -dessus] {
                    gizmos.line(queue, queue - avant * 0.5 * k + d * 0.6 * k, couleur);
                }
                gizmos.circle(Isometry3d::from_translation(c), 0.5 * k, couleur).resolution(8);
            }
        }
        if h > 0.5 {
            gizmos.circle(Isometry3d::from_translation(bas), 1.5 * k, ombre).resolution(12);
            gizmos.line(bas, c, ombre);
        }
        if sel.selection.0.contains(&m.numero) || sel.selection.0.contains(&m.tireur) {
            gizmos.circle(Isometry3d::from_translation(c), 4.0 * k, jaune).resolution(16);
            gizmos.line(c, impact, Color::srgba(0.93, 0.89, 0.82, 0.3));
            // Sa distance de sécurité : éclats, souffle qui blesse (G-05).
            let souffle = state.catalogue.as_ref().map_or(20.0, |cat| {
                let leger = cat.sante().map_or(1.5, |r| r.souffle_leger);
                cat.bombes().get(usize::from(m.bombe)).map_or(20.0, |b| b.charge.securite(leger))
            });
            gizmos.circle(Isometry3d::from_translation(impact), souffle, couleur).resolution(32);
        }
    }
}

/// Plateformes de largage sous voile : la plateforme (6 × 2,7 m), ses suspentes et trois
/// voiles rondes au-dessus ; au sol, la voile affalée à côté (le temps de l'état suivant).
/// Avec `modeles`, plateforme et voiles sont des modèles (`constructions::afficher_plateformes`) :
/// seules les suspentes, l'ombre et la voile affalée restent en traits.
fn dessiner_plateformes(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    ex: &Extrapolees,
    modeles: bool,
    gizmos: &mut Gizmos,
) {
    let caisse = crate::interface::charte::CUIVRE;
    let voile = Color::srgb(0.55, 0.6, 0.45);
    let ombre = Color::srgba(0.0, 0.0, 0.0, 0.4);
    // De loin, une taille minimale à l'écran.
    let k = if modeles { 1.0 } else { (PIXELS_AERONEF * v.echelle / crate::selection::RAYON_AERONEF).max(1.0) };
    for p in &state.plateformes {
        let bas = sol(v, relief, p.pos);
        let h = if relief.is_some() { f32::from(p.hauteur) / 10.0 + ex.ecart(p.numero) } else { 0.0 };
        let c = bas + Vec3::Z * h;
        let (l, w) = (3.05 * k, 1.35 * k);
        let coins = [
            c + Vec3::new(-l, -w, 0.0),
            c + Vec3::new(l, -w, 0.0),
            c + Vec3::new(l, w, 0.0),
            c + Vec3::new(-l, w, 0.0),
        ];
        if !modeles {
            for i in 0..4 {
                gizmos.line(coins[i], coins[(i + 1) % 4], caisse);
                gizmos.line(coins[i], coins[i] + Vec3::Z * 1.2 * k, caisse);
            }
        }
        if h > 1.0 {
            // Trois voiles de 15 m, à 25 m au-dessus, reliées aux coins.
            for d in crate::constructions::centres_voiles() {
                let centre = c + d * k;
                if !modeles {
                    gizmos.circle(Isometry3d::from_translation(centre), 7.5 * k, voile).resolution(16);
                }
                for coin in &coins {
                    gizmos.line(*coin, centre, voile.with_alpha(0.4));
                }
            }
            gizmos.circle(Isometry3d::from_translation(bas), 4.0 * k, ombre).resolution(12);
        } else {
            // Au sol : la voile affalée, une tache allongée sous le vent.
            gizmos.ellipse(
                Isometry3d::from_translation(bas + Vec3::new(10.0 * k, 0.0, 0.0)),
                Vec2::new(8.0 * k, 3.0 * k),
                voile,
            );
        }
    }
}

/// Image RGBA (sRGB) d'une couche.
fn image(largeur: u32, hauteur: u32, px: Vec<u8>, garder: bool) -> Image {
    let usage = if garder {
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD
    } else {
        // Envoyée au GPU puis oubliée côté CPU.
        RenderAssetUsages::RENDER_WORLD
    };
    let mut img = Image::new(
        Extent3d { width: largeur, height: hauteur, depth_or_array_layers: 1 },
        TextureDimension::D2,
        px,
        TextureFormat::Rgba8UnormSrgb,
        usage,
    );
    img.sampler = ImageSampler::nearest();
    img
}

/// Crée une couche plate (cachée jusqu'à ce que `placer_couches` la pose).
fn couche(
    commands: &mut Commands,
    quad: &Quad,
    mats: &mut Assets<MatPlat>,
    image: Handle<Image>,
    ordre: f32,
) -> Couche {
    let materiau = mats.add(MatPlat::new(image.clone(), ordre));
    let entite = commands
        .spawn((Mesh3d(quad.0.clone()), MeshMaterial3d(materiau.clone()), Transform::default(), Visibility::Hidden))
        .id();
    Couche { entite, image, materiau, drape: None }
}

/// Oublie une couche : entité et image.
fn oublier(commands: &mut Commands, images: &mut Assets<Image>, meshes: &mut Assets<Mesh>, c: Couche) {
    commands.entity(c.entite).despawn();
    images.remove(&c.image);
    if let Some((m, _)) = c.drape {
        meshes.remove(&m);
    }
}

/// Vue contrôle (C-02) : peint, au-dessus de chaque tuile de la carte, ses communes à la
/// couleur de leur statut ; repeint quand l'état des communes change, quelques tuiles par
/// image. Interrupteur éteint : rien (les couches déjà peintes sont cachées au placement).
#[allow(clippy::too_many_arguments)]
fn peindre_controle(
    mut commands: Commands,
    quad: Res<Quad>,
    state: Res<StateRes>,
    calques: Res<crate::calques::Calques>,
    mut carte_res: ResMut<CarteRes>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    if !calques.controle {
        return;
    }
    let version = state.0.version_communes;
    let daltonisme = crate::accessibilite::daltonisme();
    let couleur = |code: u32| {
        crate::controle::statut(code, state.0.communes.get(&code)).map(|s| crate::controle::teinte(s, daltonisme))
    };
    let cote = beta1_common::carte::N as u32;
    let mut faites = 0;
    for (&k, t) in carte_res.tuiles.iter_mut() {
        if faites >= CONTROLE_PAR_IMAGE {
            break;
        }
        if t.controle.as_ref().is_some_and(|(_, v)| *v == version) {
            continue;
        }
        let px = crate::controle::pixels(&t.communes, couleur);
        match &mut t.controle {
            Some((c, v)) => {
                let _ = images.insert(c.image.id(), image(cote, cote, px, false));
                // Le matériau est repréparé avec la nouvelle image.
                let _ = mats.get_mut(&c.materiau);
                *v = version;
            }
            None => {
                let h = images.add(image(cote, cote, px, false));
                let c = couche(&mut commands, &quad, &mut mats, h, rendu::ordre_controle(k.0));
                t.controle = Some((c, version));
            }
        }
        faites += 1;
    }
}

/// Repeint la couche de densité quand des densités arrivent, ou quand la vue
/// ou la zone des zombies individuels a bougé.
#[allow(clippy::too_many_arguments)]
fn peindre_densites(
    mut commands: Commands,
    mut state: ResMut<StateRes>,
    vue: Res<VueRes>,
    quad: Res<Quad>,
    mut couches: ResMut<Couches>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    let Some(v) = &vue.0 else { return };
    let masque = if v.echelle > ECHELLE_FOULE { 0.0 } else { state.0.rayon_individuel(v.centre) };
    let version = state.0.version_densites;
    if let Some((ver, centre, m)) = couches.peinte
        && ver == version
        && centre.distance(v.centre) < 25.0
        && (m - masque).abs() < 10.0
    {
        return;
    }
    // `bypass_change_detection` : oublier les tiles lointaines ne doit pas repeindre la ligne d'état.
    state.bypass_change_detection().0.oublier_densites(v.centre, OUBLI_DENSITES);
    let parties: Vec<TileId> = couches.tiles.keys().filter(|t| !state.0.densites.contains_key(t)).copied().collect();
    for t in parties {
        if let Some(c) = couches.tiles.remove(&t) {
            oublier(&mut commands, &mut images, &mut meshes, c);
        }
    }
    let cote = CASES_DENSITE as u32;
    for (t, niveaux) in &state.0.densites {
        let px = densite::pixels(*t, niveaux, v.centre, masque);
        match couches.tiles.get(t) {
            Some(c) => {
                if let Some(mut img) = images.get_mut(&c.image) {
                    img.data = Some(px);
                }
            }
            None => {
                let h = images.add(image(cote, cote, px, true));
                let c = couche(&mut commands, &quad, &mut mats, h, rendu::ORDRE_DENSITES);
                couches.tiles.insert(*t, c);
            }
        }
    }
    couches.peinte = Some((version, v.centre, masque));
}

/// Repeint la population de toutes les tiles quand des comptes arrivent, ou
/// quand les tiles à densité de 50 m (qui la masquent) changent. Les pixels se
/// calculent en tâche de fond (tout l'index national : quelques dizaines de
/// millisecondes), puis sont posés ; une peinture à la fois, la suivante part
/// avec les dernières versions.
#[allow(clippy::too_many_arguments)]
fn peindre_population(
    mut commands: Commands,
    state: Res<StateRes>,
    quad: Res<Quad>,
    mut donnees: ResMut<DonneesRes>,
    mut couches: ResMut<CouchesPopulation>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    if couches.population.is_none() {
        let (Some(depart), Some(index), Some(p)) = (&state.0.depart, &donnees.0.index, &donnees.0.publications) else {
            return;
        };
        if depart.publication != p.id_tiles() {
            // Pendant une mise à jour, le serveur peut jouer une autre publication que celle des données.
            donnees.0.erreur = Some(format!(
                "le serveur joue la publication {}, les données sont {} : redémarrez le jeu",
                depart.publication,
                p.id_tiles()
            ));
            return;
        }
        let pop = Population::new(index.clone(), depart.clone());
        info!("population : {} zombies au départ, {} zones", pop.total_depart(), pop.etendues.len());
        couches.population = Some(Arc::new(pop));
    }
    let CouchesPopulation { population: Some(pop), zones, peinte, peinture } = &mut *couches else { return };
    // Peinture finie : posée.
    if let Some((versions, tache)) = peinture.as_mut()
        && let Some(pixels) = block_on(future::poll_once(tache))
    {
        *peinte = Some(*versions);
        *peinture = None;
        for (zone, px) in pixels {
            let Some(e) = pop.etendues.get(&zone) else { continue };
            match zones.get(&zone) {
                Some(c) => {
                    if let Some(mut img) = images.get_mut(&c.image) {
                        img.data = Some(px);
                    }
                }
                None => {
                    let h = images.add(image(e.taille[0], e.taille[1], px, true));
                    let c = couche(&mut commands, &quad, &mut mats, h, rendu::ORDRE_POPULATION);
                    zones.insert(zone, c);
                }
            }
        }
    }
    let versions = (state.0.version_comptes, state.0.version_densites);
    if peinture.is_some() || *peinte == Some(versions) {
        return;
    }
    let (pop, comptes) = (Arc::clone(pop), Arc::clone(&state.0.comptes));
    let masque: BTreeSet<TileId> = state.0.densites.keys().copied().collect();
    let tache = AsyncComputeTaskPool::get().spawn(async move {
        pop.etendues.keys().map(|&zone| (zone, pop.pixels(zone, &comptes, |t| masque.contains(&t)))).collect()
    });
    *peinture = Some((versions, tache));
}

/// Tuiles de la carte voulues sur le globe : par territoire tourné vers la
/// caméra, le niveau le plus fin qui tient en `TUILES_GLOBE` tuiles.
fn voulues_globe(v: &Vue, g: &Globe, pop: &Population, oeil: DVec3) -> Vec<carte::Cle> {
    let mut out = Vec::new();
    for e in pop.etendues.values() {
        let Some(centre) = geodesie::geo_de(e.centre()) else { continue };
        let demi = f64::from(e.taille[0]).hypot(f64::from(e.taille[1])) * 500.0;
        // Face cachée (au-delà d'un quart de tour) : rien.
        if !g.face(centre, oeil) && geodesie::distance(centre, g.g) > demi {
            continue;
        }
        let mut n = carte::niveau(v.echelle).max(N_DRAPE);
        let mut k = carte::couvrant(e.sud_ouest, e.taille, n);
        while k.len() > TUILES_GLOBE && n + 1 < beta1_common::carte::NIVEAUX {
            n += 1;
            k = carte::couvrant(e.sud_ouest, e.taille, n);
        }
        out.extend(k);
    }
    out
}

/// Demande les tuiles de la carte qui manquent à l'écran (niveau selon
/// l'échelle), les plus proches du centre d'abord ; sur le globe, celles des
/// territoires visibles.
#[allow(clippy::too_many_arguments)]
fn carte_demander(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    population: Res<CouchesPopulation>,
    donnees: Res<DonneesRes>,
    fenetres: Query<&Window>,
    cameras: Query<&GlobalTransform, With<CameraPrincipale>>,
    requetes: NonSend<Requetes<Requete>>,
    chargement: Res<ChargementRes>,
    mut carte_res: ResMut<CarteRes>,
) {
    let Some(p) = &donnees.0.publications else { return };
    if !donnees.0.carte {
        return;
    }
    // Dès l'index connu : les paquets de 32 km et plus, entiers (une requête
    // chacun, sans plages), pour le pays et le globe.
    if carte_res.nationaux.is_none()
        && let Some(existants) = &carte_res.existants
    {
        let complets: Vec<_> = existants.iter().filter(|pq| pq.0 >= N_DRAPE).copied().collect();
        for &pq in &complets {
            carte_res.paquets.insert(pq, IndexPaquet::Demande);
        }
        info!("carte : {} paquets de 32 km et plus à demander", complets.len());
        carte_res.nationaux = Some((complets.len() as u32, 0));
        carte_res.a_precharger = complets;
    }
    // Trois à la fois, les plus grossiers d'abord (le globe et le pays entier).
    if let Some((_, recus)) = carte_res.nationaux {
        while carte_res.lances.saturating_sub(recus) < COMPLETS_EN_VOL
            && let Some(pq) = carte_res.a_precharger.pop()
        {
            requetes.get_essentiel(Requete::PaquetComplet(pq.0, pq.1, pq.2), &p.url_tiles(&carte::chemin(pq)));
            carte_res.lances += 1;
        }
    }
    let Some(v) = &vue.0 else { return };
    if carte_res.existants.is_none() {
        return;
    }
    let Ok(f) = fenetres.single() else { return };
    let voulues = match (&globe.globe, &population.population, cameras.single()) {
        (Some(g), Some(pop), Ok(cam)) if g.actif => voulues_globe(v, g, pop, cam.translation().as_dvec3()),
        (Some(g), _, _) if g.actif => return,
        _ => {
            // La vue inclinée voit plus loin que le rectangle de l'écran : marge selon l'inclinaison.
            let (_, p) = v.angles(v.distance(f.height()));
            let k = 1.0 / p.sin().max(0.35);
            let demi = [f.width() * 0.5 * v.echelle * k, f.height() * 0.5 * v.echelle * k];
            carte::visibles(v.centre, demi, carte::niveau(v.echelle))
        }
    };
    let CarteRes {
        existants: Some(existants),
        paquets,
        tuiles,
        en_cours,
        absentes,
        recues,
        complets,
        depart,
        en_vol,
        plages,
        prochaine,
        ..
    } = &mut *carte_res
    else {
        return;
    };
    // Écran de chargement : tuiles voulues déjà là, ou qui n'existent pas.
    if !chargement.0.ferme {
        let pretes = voulues
            .iter()
            .filter(|&&k| {
                let pq = carte::paquet(k);
                tuiles.toucher(&k)
                    || absentes.contains(&k)
                    || !existants.contains(&pq)
                    || match paquets.get(&pq) {
                        Some(IndexPaquet::Absent) => true,
                        Some(IndexPaquet::Pret(m)) => !m.contains_key(&(k.1, k.2)),
                        _ => false,
                    }
            })
            .count();
        *depart = Some((pretes as u32, voulues.len() as u32));
    }
    let mut locales = 0;
    // Pause du repli (429) : rien de nouveau sur le réseau ; les tuiles
    // préchargées restent servies, et le niveau grossier reste affiché.
    let pause = crate::reseau::en_pause();
    // Tuiles à lire sur le réseau, par paquet, dans l'ordre de priorité.
    let mut a_lire: Vec<((u32, i32, i32), Morceaux)> = Vec::new();
    let mut examinees = 0;
    for k in voulues {
        if tuiles.toucher(&k) || en_cours.contains(&k) || absentes.contains(&k) {
            continue;
        }
        if examinees >= TUILES_PAR_PASSE {
            break;
        }
        examinees += 1;
        let pq = carte::paquet(k);
        if !existants.contains(&pq) {
            continue;
        }
        match paquets.get(&pq) {
            None => {
                if pause || *en_vol >= EN_VOL_MAX {
                    continue;
                }
                let fin = beta1_common::tile::pack_index_len((carte::BLOC * carte::BLOC) as usize) as u64;
                requetes.get_plage(Requete::PaquetCarte(pq.0, pq.1, pq.2), &p.url_tiles(&carte::chemin(pq)), 0, fin);
                paquets.insert(pq, IndexPaquet::Demande);
                *en_vol += 1;
            }
            Some(IndexPaquet::Pret(m)) => match m.get(&(k.1, k.2)) {
                Some(&(o, l)) => {
                    let cle = Requete::TuileCarte(k.0, k.1, k.2);
                    match complets.get(&pq) {
                        // Paquet préchargé : la tuile est déjà là, décodée par `carte_recevoir`.
                        Some(b) => {
                            if locales >= LOCALES_PAR_IMAGE {
                                continue;
                            }
                            locales += 1;
                            let octets = b.get(o as usize..(o + l) as usize).map(<[u8]>::to_vec).unwrap_or_default();
                            recues.push((cle, Reponse { debut: o, octets }));
                            en_cours.insert(k);
                        }
                        None => match a_lire.iter_mut().find(|(q, _)| *q == pq) {
                            Some((_, v)) => v.push((k, o, l)),
                            None => a_lire.push((pq, vec![(k, o, l)])),
                        },
                    }
                }
                None => {
                    absentes.insert(k);
                }
            },
            Some(_) => {}
        }
    }
    // Une requête par plage de tuiles voisines dans le fichier du paquet.
    'paquets: for (pq, morceaux) in a_lire {
        for plage in plages::regrouper(morceaux, plages::ECART, plages::MAX) {
            if pause || *en_vol >= EN_VOL_MAX {
                break 'paquets;
            }
            let id = *prochaine;
            *prochaine = prochaine.wrapping_add(1);
            let m = plage.morceaux.iter().map(|&(_, o, l)| (o, l)).collect();
            requetes.get_morceaux(Requete::PlageCarte(id), &p.url_tiles(&carte::chemin(pq)), plage.debut, plage.fin, m);
            en_cours.extend(plage.morceaux.iter().map(|m| m.0));
            plages.insert(id, plage.morceaux);
            *en_vol += 1;
        }
    }
}

/// Tuile de la carte du niveau `n` (32 km et plus : préchargée) qui contient la tile `t`, décodée.
pub(crate) fn tuile_prechargee(carte_res: &CarteRes, n: u32, t: TileId) -> Option<beta1_common::carte::Tuile> {
    let (x, y) = beta1_common::carte::repere(t.ix, t.iy, n);
    let pq = carte::paquet((n, x, y));
    let b = carte_res.complets.get(&pq)?;
    let Some(IndexPaquet::Pret(m)) = carte_res.paquets.get(&pq) else { return None };
    let &(o, l) = m.get(&(x, y))?;
    beta1_common::carte::Tuile::decode(b.get(o as usize..(o + l) as usize)?).ok()
}

/// Index de paquets et tuiles reçus : décodés, peints, mis en cache.
#[allow(clippy::too_many_arguments)]
fn carte_recevoir(
    mut commands: Commands,
    quad: Res<Quad>,
    mut carte_res: ResMut<CarteRes>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    for (cle, rep) in std::mem::take(&mut carte_res.recues) {
        match cle {
            Requete::PaquetCarte(n, bx, by) => {
                let e = beta1_common::tile::decode_pack_index(
                    rep.plage(0, rep.debut + rep.octets.len() as u64).unwrap_or(&[]),
                );
                let etat = match e {
                    Ok(e) => {
                        IndexPaquet::Pret(e.into_iter().map(|p| ((p.ix, p.iy), (p.offset, u64::from(p.len)))).collect())
                    }
                    Err(_) => IndexPaquet::Absent,
                };
                carte_res.paquets.insert((n, bx, by), etat);
            }
            Requete::PaquetComplet(n, bx, by) => {
                // Fichier entier (requête sans plage) : index en tête, décalages absolus.
                let pq = (n, bx, by);
                let etat = match (rep.debut, beta1_common::tile::decode_pack_index(&rep.octets)) {
                    (0, Ok(e)) => {
                        let m = e.into_iter().map(|p| ((p.ix, p.iy), (p.offset, u64::from(p.len)))).collect();
                        carte_res.complets.insert(pq, rep.octets);
                        IndexPaquet::Pret(m)
                    }
                    _ => {
                        warn!("carte : paquet ({n}, {bx}, {by}) illisible");
                        IndexPaquet::Absent
                    }
                };
                carte_res.paquets.insert(pq, etat);
                if let Some((_, recus)) = &mut carte_res.nationaux {
                    *recus += 1;
                }
            }
            Requete::TuileCarte(n, x, y) => {
                let k = (n, x, y);
                carte_res.en_cours.remove(&k);
                let pq = carte::paquet(k);
                let Some(IndexPaquet::Pret(m)) = carte_res.paquets.get(&pq) else { continue };
                let Some(&(o, l)) = m.get(&(x, y)) else { continue };
                let tuile = rep.plage(o, o + l).and_then(|b| beta1_common::carte::Tuile::decode(b).ok());
                let Some(tuile) = tuile else {
                    warn!("carte : tuile ({n}, {x}, {y}) illisible");
                    carte_res.absentes.insert(k);
                    continue;
                };
                let cote = beta1_common::carte::N as u32;
                let h = images.add(image(cote, cote, carte::pixels(&tuile, n), false));
                let base = couche(&mut commands, &quad, &mut mats, h, rendu::ordre_carte(n));
                let communes = Arc::new(crate::controle::CommunesTuile::de(&tuile));
                for t in carte_res.tuiles.garder(k, TuileCarte { base, communes, controle: None }, TUILES_MAX) {
                    oublier(&mut commands, &mut images, &mut meshes, t.base);
                    if let Some((c, _)) = t.controle {
                        oublier(&mut commands, &mut images, &mut meshes, c);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Liste des territoires, en haut à droite, dès que la population est connue : en tête de
/// la colonne de droite, au-dessus des alertes.
fn liste_territoires(
    mut commands: Commands,
    couches: Res<CouchesPopulation>,
    colonne: Query<Entity, With<crate::interface::alertes::ColonneDroite>>,
    mut faite: Local<bool>,
) {
    let (false, Some(pop)) = (*faite, &couches.population) else { return };
    let liste = territoires::territoires(&pop.etendues);
    let Ok(colonne) = colonne.single() else { return };
    let e = commands
        .spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() })
        .with_children(|c| {
            for (k, t) in liste.into_iter().enumerate() {
                c.spawn((
                    RelativeCursorPosition::default(),
                    crate::interface::Bloque,
                    BoutonTerritoire(t),
                    BackgroundColor(FOND_AUTRE),
                    BorderColor::all(crate::interface::charte::TRAIT),
                    Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..default() },
                ))
                .with_child(Text::new(format!("{} {}", k + 1, t.nom)));
            }
        })
        .id();
    commands.entity(colonne).insert_children(0, &[e]);
    *faite = true;
}

/// Clic sur un territoire, ou touches 1 à 6 : la caméra y vole, par le globe, et le cadre.
#[allow(clippy::too_many_arguments)]
fn choisir_territoire(
    vue: Res<VueRes>,
    mut globe: ResMut<GlobeRes>,
    clavier: Res<ButtonInput<KeyCode>>,
    souris: Res<ButtonInput<MouseButton>>,
    fenetres: Query<&Window>,
    mut boutons: Query<(&BoutonTerritoire, &RelativeCursorPosition, &mut BackgroundColor)>,
    externe: Res<crate::interface::InterfaceExterne>,
    reglees: Res<crate::options::Touches>,
) {
    let Some(v) = &vue.0 else { return };
    use crate::options::Action;
    let touches = [
        Action::Territoire1,
        Action::Territoire2,
        Action::Territoire3,
        Action::Territoire4,
        Action::Territoire5,
        Action::Territoire6,
    ];
    let mut choisi = None;
    let clic = souris.just_pressed(MouseButton::Left);
    for (k, (b, curseur, _)) in boutons.iter().enumerate() {
        let touche = !externe.clavier && touches.get(k).is_some_and(|t| reglees.juste(*t, &clavier));
        if (clic && curseur.cursor_over()) || touche {
            choisi = Some(b.0);
        }
    }
    if let Some(t) = choisi {
        let fenetre = fenetres.single().map_or([1280.0, 720.0], |f| [f.width(), f.height()]);
        let h = fenetre[1];
        let de = match &globe.globe {
            Some(g) if g.actif => Some(g.g),
            _ => geodesie::geo_de(v.centre),
        };
        let mut arrivee = v.clone();
        arrivee.echelle = t.echelle(fenetre);
        let d1 = arrivee.distance(h);
        if let Some(de) = de {
            globe.vol = Vol::new(de, v.distance(h), t.centre, d1);
        }
    }
    for (b, _, mut fond) in &mut boutons {
        let f = if b.0.zone == v.zone() { FOND_COURANT } else { FOND_AUTRE };
        if fond.0 != f {
            fond.0 = f;
        }
    }
}

/// Pose une couche : à plat dans le territoire de la caméra, ou drapée sur le
/// globe en `subdiv × subdiv` cases (maillage fait la première fois ; 0 : pas
/// sur le globe) ; cachée sinon.
#[allow(clippy::too_many_arguments)]
fn poser_couche(
    c: &mut Couche,
    rect: (u8, f64, f64, f64, f64),
    subdiv: u32,
    v: &Vue,
    g: Option<&Globe>,
    quad: &Quad,
    meshes: &mut Assets<Mesh>,
    q: &mut Query<(&mut Transform, &mut Visibility, &mut Mesh3d)>,
) {
    let Ok((mut tr, mut vis, mut mesh3d)) = q.get_mut(c.entite) else { return };
    let (zone, x0, y0, l, h) = rect;
    let voulue = match g {
        Some(g) if g.actif => {
            if subdiv == 0 {
                Visibility::Hidden
            } else {
                if c.drape.is_none()
                    && let Some(b) = maillage::draper(zone, x0, y0, l, h, subdiv)
                {
                    let ce = b.centre;
                    c.drape = Some((meshes.add(mesh(b)), ce));
                }
                match &c.drape {
                    Some((m, ce)) => {
                        let (t, r, k) = g.pose(*ce);
                        *tr = Transform { translation: t, rotation: r, scale: Vec3::splat(k) };
                        if mesh3d.0 != *m {
                            mesh3d.0 = m.clone();
                        }
                        Visibility::Inherited
                    }
                    None => Visibility::Hidden,
                }
            }
        }
        _ if zone != v.zone() => Visibility::Hidden,
        _ => {
            // Centre du rectangle, en position de jeu de la zone.
            let t = TileId::from_zone(zone, 0, 0).unwrap_or(v.origine);
            let centre =
                Pos { tile: t, local: [-500.0, -500.0] }.offset([(x0 + l / 2.0) as f32, (y0 + h / 2.0) as f32]);
            let m = v.monde(centre);
            *tr = Transform::from_xyz(m[0], m[1], 0.0).with_scale(Vec3::new(l as f32, h as f32, 1.0));
            if mesh3d.0 != quad.0 {
                mesh3d.0 = quad.0.clone();
            }
            Visibility::Inherited
        }
    };
    if *vis != voulue {
        *vis = voulue;
    }
}

/// Place les couches (l'origine peut avoir été recalée, le globe tourne) et le globe.
#[allow(clippy::too_many_arguments)]
fn placer_couches(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    quad: Res<Quad>,
    fenetres: Query<&Window>,
    mut couches: ResMut<Couches>,
    mut population: ResMut<CouchesPopulation>,
    mut carte_res: ResMut<CarteRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatPlat>>,
    mut q: Query<(&mut Transform, &mut Visibility, &mut Mesh3d)>,
    lumiere: Res<crate::ciel_rendu::LumiereCarte>,
    calques: Res<crate::calques::Calques>,
) {
    let Some(v) = &vue.0 else { return };
    let g = globe.globe.as_ref();
    let dist = v.distance(hauteur(&fenetres));
    let actif = g.is_some_and(|g| g.actif);
    // Densités et population : sur la carte et le globe seulement, pour voir d'un coup d'œil le
    // territoire repris ; cachées au sol (posées à z = 0, elles ne se voyaient que sur l'eau)
    // et quand la couche « Densité » est éteinte (C-02).
    // La vue contrôle, opaque, remplace la densité tant qu'elle est allumée (on ne verrait que
    // ses carrés au bord de la mer, là où la carte n'a pas de commune).
    let montrer = calques.zombies && !calques.controle && (actif || dist > crate::relief::VISIBLE);
    let cacher = |q: &mut Query<(&mut Transform, &mut Visibility, &mut Mesh3d)>, e: Entity| {
        if !montrer
            && let Ok((_, mut vis, _)) = q.get_mut(e)
            && *vis != Visibility::Hidden
        {
            *vis = Visibility::Hidden;
        }
    };
    // Globe : derrière tout, à partir de quelques dizaines de kilomètres.
    for &(e, ce) in &globe.morceaux {
        let Ok((mut tr, mut vis, _)) = q.get_mut(e) else { continue };
        let voulue = match g {
            Some(g) if dist > GLOBE_MIN => {
                let (t, r, k) = g.pose(ce);
                *tr = Transform { translation: t, rotation: r, scale: Vec3::splat(k) };
                Visibility::Inherited
            }
            _ => Visibility::Hidden,
        };
        if *vis != voulue {
            *vis = voulue;
        }
    }
    // Densités : à plat seulement (5 km autour de la vue).
    for (t, c) in &mut couches.tiles {
        let rect = (t.zone(), f64::from(t.zone_ix()) * 1000.0, f64::from(t.iy) * 1000.0, 1000.0, 1000.0);
        poser_couche(c, rect, 0, v, g, &quad, &mut meshes, &mut q);
        cacher(&mut q, c.entite);
    }
    // Carte de fond : les niveaux fins sur le territoire, à partir de 32 km sur le globe.
    for (&k, t) in carte_res.tuiles.iter_mut() {
        let (zone, x0, y0, l) = carte::emprise(k);
        let subdiv = if k.0 >= N_DRAPE { 16 } else { 0 };
        // Vue contrôle : au-dessus de sa tuile, quand l'interrupteur est allumé.
        if let Some((c, _)) = &mut t.controle {
            poser_couche(c, (zone, x0, y0, l, l), subdiv, v, g, &quad, &mut meshes, &mut q);
            if !calques.controle
                && let Ok((_, mut vis, _)) = q.get_mut(c.entite)
                && *vis != Visibility::Hidden
            {
                *vis = Visibility::Hidden;
            }
        }
        let c = &mut t.base;
        poser_couche(c, (zone, x0, y0, l, l), subdiv, v, g, &quad, &mut meshes, &mut q);
        // Hors du globe, la mer de la carte s'efface devant la mer au large (module `mer`).
        let mer = if actif { 0.0 } else { 1.0 };
        if mats.get(&c.materiau).is_some_and(|m| m.reglage.y != mer)
            && let Some(mut m) = mats.get_mut(&c.materiau)
        {
            m.reglage.y = mer;
        }
        // Éclairage et brouillard du relief, en vue au sol (neutres ailleurs).
        if mats.get(&c.materiau).is_some_and(|m| m.teinte != lumiere.teinte || m.brume != lumiere.brume)
            && let Some(mut m) = mats.get_mut(&c.materiau)
        {
            m.teinte = lumiere.teinte;
            m.brume = lumiere.brume;
        }
    }
    // Population : opaque là où sont les zombies (`population::couleur`).
    let CouchesPopulation { population: Some(pop), zones, .. } = &mut *population else { return };
    for (zone, c) in zones.iter_mut() {
        let Some(e) = pop.etendues.get(zone) else { continue };
        let rect = (
            *zone,
            f64::from(e.sud_ouest.zone_ix()) * 1000.0,
            f64::from(e.sud_ouest.iy) * 1000.0,
            f64::from(e.taille[0]) * 1000.0,
            f64::from(e.taille[1]) * 1000.0,
        );
        poser_couche(c, rect, 48, v, g, &quad, &mut meshes, &mut q);
        cacher(&mut q, c.entite);
    }
}
