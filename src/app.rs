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
//!
//! Ici, l'assemblage de l'application et l'état qu'elle partage (état reçu du serveur, vue,
//! sélection, chargement) ; le reste par fonction : `ecrans` (ouverture, chargement,
//! introduction), `liaison` (serveur et serveur de données), `camera` (commandes, vols,
//! globe), `souris` (désignation et ordres au clic), `dessin` (unités, navires, aéronefs,
//! munitions), `couches` (carte de fond, contrôle, densités, population, territoires).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use bevy::app::PluginGroupBuilder;
use bevy::asset::{AssetMetaCheck, RenderAssetUsages};
use bevy::image::ImageSampler;
use bevy::log::LogPlugin;
use bevy::math::DVec3;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use beta1_common::geo::{Pos, TileId};
use beta1_common::geodesie;
use beta1_common::protocol::{CASES_DENSITE, TICKS_PER_SECOND};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};
use bevy::ui::RelativeCursorPosition;
use bevy::window::WindowPlugin;

use crate::carte;
use crate::chargement::{Chargement, Etape};
use crate::constructions::{demontage, deplacement, fantomes, pose};
use crate::densite;
use crate::designation::{self, Contexte, Designation, Eclats, Geste, Objet, Prevision};
use crate::donnees::{self, EtatDonnees, Publications};
use crate::epaves::EpavesPlugin;
use crate::globe::{Globe, Vol};
use crate::grands_ouvrages::GrandsOuvragesPlugin;
use crate::lancement::{Etat, Lancement, Relance};
use crate::maillage;
use crate::mobilier::MobilierPlugin;
use crate::monuments::MonumentsPlugin;
use crate::pavillons::PavillonsPlugin;
use crate::plages;
use crate::population::Population;
use crate::rendu::{self, MatPlat, RenduPlugin};
use crate::reseau::{Connection, Echec, NetEvent, Reponse, Requetes, server_url};
use crate::selection::{self, Selection};
use crate::state::{ClientState, ConnectionStatus, hello};
use crate::terrain::{Terrain, TerrainPlugin};
use crate::territoires::{self, Territoire};
use crate::textes::Textes;
use crate::vue::Vue;

mod camera;
mod couches;
mod dessin;
mod ecrans;
mod epaves;
#[cfg(test)]
pub(crate) mod essai;
mod fondu;
mod gestes;
mod jets;
mod liaison;
mod occupants;
mod reconnexion;
mod roulages;
mod secousse;
mod souris;
mod suspendu;
mod trains;
mod unites;
mod voiles;
mod zombies;

pub(crate) use camera::*;
pub(crate) use couches::*;
pub use dessin::*;
pub(crate) use ecrans::*;
use liaison::*;
pub(crate) use liaison::{ModifierEtat, OrdrePerdu, Polices, ReponseDemande, VolsRefuses};
pub(crate) use roulages::pose_au_sol;
pub(crate) use souris::*;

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
    /// Barres des actions en cours placées : ce qui s'en écarte se dessine après.
    Barres,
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

/// Écran de chargement du démarrage ; chaque module signale l'avancement de son étape
/// ([`Signaler`]).
#[derive(Resource, Default)]
pub struct ChargementRes(pub(crate) Chargement);

/// Condition des commandes du joueur : l'écran de chargement est fermé.
pub fn jeu_ouvert(c: Res<ChargementRes>) -> bool {
    c.0.ferme
}

/// Commandes du joueur au clavier et à la souris, dans le jeu : l'interface ne les laisse
/// passer que menu des options fermé. Un module y range ses systèmes sans connaître le menu.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandesDuJeu;

/// Police de l'interface, une fois sa publication connue.
#[derive(Resource)]
pub(crate) struct Police(pub(crate) Handle<Font>);

/// Unités sélectionnées, textes du catalogue, rectangle de sélection en cours, bâtiment dont la
/// fiche est ouverte. La saisie des ordres est à part ([`crate::interface::saisie::SaisieOrdre`]).
#[derive(Resource, Default)]
pub(crate) struct SelectionRes {
    pub(crate) selection: Selection,
    pub(crate) textes: Option<Textes>,
    /// Dernier état connu des unités choisies, vues ou non.
    pub(crate) connues: crate::selection::Connues,
    /// Coins (pixels de l'écran) du rectangle de sélection en cours.
    pub(crate) rectangle: Option<(Vec2, Vec2)>,
    /// Bâtiment ou construction dont la fiche est ouverte : un clic dessus, sans unité dessous ; la
    /// fiche se montre tant que rien n'est choisi.
    pub(crate) edifice: Option<crate::edifice::Edifice>,
}

/// L'interface change les unités choisies (carte, fiche, alerte, essai) : la souris seule écrit
/// la sélection.
#[derive(Message, Debug, Clone, PartialEq)]
pub(crate) struct Choisir {
    /// Unités choisies.
    pub unites: std::collections::BTreeSet<u32>,
    /// La fiche ouverte d'un bâtiment ou d'une construction se ferme aussi.
    pub oublier_edifice: bool,
}

/// Applique les choix de l'interface, dans l'ordre.
pub(crate) fn choisir(mut lus: MessageReader<Choisir>, mut sel: ResMut<SelectionRes>) {
    if lus.is_empty() {
        return;
    }
    for c in lus.read() {
        sel.selection.0.clone_from(&c.unites);
        if c.oublier_edifice {
            sel.edifice = None;
        }
    }
}

/// Lance le jeu dans sa fenêtre.
pub fn run() {
    application(Mode::Jeu).run();
}

/// Ressources et messages du client que les plugins se partagent : état reçu du serveur,
/// données, vue et globe, sélection, chargement, désignation.
fn ressources(app: &mut App) {
    app.add_message::<Viser>()
        .add_message::<Voler>()
        .add_message::<MondeRecu>()
        .add_message::<ModifierEtat>()
        .add_message::<ReponseDemande>()
        .add_message::<OrdrePerdu>()
        .add_message::<VolsRefuses>()
        .add_message::<Choisir>()
        .add_message::<Signaler>()
        .add_message::<PaquetVoulu>()
        .add_message::<crate::actions::BarresPlacees>()
        .init_resource::<StateRes>()
        .init_resource::<reconnexion::Reconnexion>()
        .init_resource::<DonneesRes>()
        .init_resource::<VueRes>()
        .init_resource::<Oeil>()
        .init_resource::<Coupe>()
        .init_resource::<secousse::Secousse>()
        .init_resource::<GlobeRes>()
        .init_resource::<Couches>()
        .init_resource::<CouchesPopulation>()
        .init_resource::<CarteRes>()
        .init_resource::<SelectionRes>()
        .init_resource::<ChargementRes>()
        .init_resource::<OuvertureRes>()
        .init_resource::<IntroductionRes>()
        .init_resource::<Extrapolees>()
        .init_resource::<roulages::Roulages>()
        .init_resource::<TempsDuJeu>()
        .init_resource::<Designation>()
        .init_resource::<Eclats>()
        .init_gizmo_group::<designation::TraitsDesignes>()
        .init_gizmo_group::<designation::TraitsPossibles>();
}

/// Application du client, connectée au serveur (`LBDF_SERVEUR`, `LBDF_WS`), prête à
/// lancer : le jeu, ou la base de l'éditeur de scénario, qui y ajoute ses plugins.
pub fn application(mode: Mode) -> App {
    // Menu principal, ou partie directe (variables d'essai, relance vers un serveur, éditeur).
    let lancement = match mode {
        Mode::Jeu => Lancement::de(|k| std::env::var(k).ok().filter(|v| !v.is_empty())),
        Mode::Editeur => Lancement::Direct,
    };
    assembler(mode, lancement, moteur(mode))
}

/// Les plugins de Bevy, réglés pour le client, et sa fenêtre.
fn moteur(mode: Mode) -> PluginGroupBuilder {
    let titre = match mode {
        Mode::Jeu => "La Bataille de France",
        Mode::Editeur => "La Bataille de France : éditeur de scénario",
    };
    // Fenêtre agrandie à l'ouverture : l'interface est faite pour 1920 × 1080 (en
    // 1280 × 720, taille par défaut, ses panneaux se recouvrent).
    let mut fenetre = Window { title: titre.into(), ..default() };
    fenetre.set_maximized(true);
    crate::mesure::regler(&mut fenetre);
    DefaultPlugins
        .set(WindowPlugin { primary_window: Some(fenetre), ..default() })
        // Aucun fichier lu par l'AssetServer de Bevy sur le réseau : tout passe par nos
        // requêtes (bornées, réessayées après un 429, cache disque). Pas de fichiers .meta.
        .set(AssetPlugin { meta_check: AssetMetaCheck::Never, ..default() })
        .set(LogPlugin { custom_layer: crate::journal::couche, ..default() })
        .set(crate::memoire_graphique::moteur())
}

/// Assemble le client : les plugins de Bevy (`moteur`), les nôtres, et la connexion au serveur.
fn assembler(mode: Mode, lancement: Lancement, moteur: PluginGroupBuilder) -> App {
    let jeu = mode == Mode::Jeu;
    let mut app = App::new();
    app.insert_resource(mode);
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
        moteur,
        (crate::effets::EffetsPlugin, crate::bloom::BloomPlugin, crate::reflets::RefletsPlugin, RenduPlugin),
        (TerrainPlugin, GrandsOuvragesPlugin, MonumentsPlugin, MobilierPlugin, EpavesPlugin, PavillonsPlugin),
        (crate::feux::FeuxPlugin, crate::explosions::ExplosionsPlugin, crate::lumieres::LumieresPlugin),
        (crate::vehicules::VehiculesPlugin, trains::TrainsPlugin, jets::JetsPlugin),
        crate::constructions::ConstructionsPlugin,
        (crate::foule::FoulePlugin, crate::fantassins::FantassinsPlugin, crate::icones::IconesPlugin),
        (crate::carte_lieux::CarteLieuxPlugin, crate::accostages::AccostagesPlugin, crate::ports::PortsPlugin),
        crate::calques::CalquesPlugin { jeu },
        (
            crate::houle::HoulePlugin,
            crate::mer::MerPlugin,
            crate::lointain::LointainPlugin,
            crate::brouillard::BrouillardPlugin,
            crate::coupures::CoupuresPlugin,
        ),
        (
            crate::ciel_rendu::CielPlugin,
            crate::ombres::OmbresPlugin,
            crate::nuages::NuagesPlugin,
            crate::orages::OragesPlugin,
        ),
        (crate::pixel::PixelPlugin, crate::volumes::VolumesPlugin, crate::nucleaire::NucleairePlugin),
        (crate::daltonisme::DaltonismePlugin, crate::allegement::AllegementPlugin),
        crate::interface::InterfacePlugin { jeu },
        (
            crate::memoire_graphique::MemoireGraphiquePlugin,
            crate::mesure::MesurePlugin,
            crate::essayage::EssayagePlugin,
        ),
    ))
    // Outils de tournage (mode cinéma, captures, trajectoires de caméra) : au jeu seulement.
    .add_plugins(crate::cinema::CinemaPlugin)
    // Réglages du joueur (graphismes, touches) ; menu d'options au jeu seulement.
    .add_plugins(crate::interface::options::OptionsPlugin { jeu });
    ressources(&mut app);
    app.add_systems(
        Startup,
        // Ce qui suit le curseur : l'éditeur a le sien.
        (designation::poser_noeuds, crate::curseurs::preparer).run_if(en_jeu),
    )
    .insert_resource(ClearColor(crate::charte::ENCRE))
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
                (camera_de_depart, poser_monde).chain(),
                // Pas de commandes du joueur derrière l'écran de chargement :
                // la caméra reste au départ, là où tout est préchargé.
                commandes.run_if(jeu_ouvert),
                (avancer_temps_du_jeu, extrapoler, roulages::suivre).chain(),
                // Les visées et les vols demandés par les autres modules : la caméra seule écrit la vue.
                (crate::interface::suivre, viser, demander_vol).chain(),
                voler.run_if(hors_menu),
                passer_globe.run_if(hors_menu),
                // Les choix de l'interface, puis la souris ; la saisie des ordres suit ce qu'elle y a changé.
                (
                    choisir,
                    (designer, crate::interface::parcours::poser, souris_unites, crate::interface::saisie::appliquer)
                        .chain()
                        .run_if(jeu_ouvert)
                        .run_if(en_jeu),
                )
                    .chain(),
                cadre_selection.run_if(en_jeu),
                (textes_selection, trouver_scenario).chain(),
                // L'éditeur n'envoie pas de vue : le serveur ne lui envoie ni zombies ni unités.
                envoyer_vue.run_if(en_jeu),
                envoyer_suivies.run_if(en_jeu),
                (secousse::ressentir, placer_camera, crate::houle::agiter).chain(),
                peindre_densites,
                peindre_population,
                carte_demander,
                (demander_paquets, carte_recevoir, peindre_controle).chain(),
                // Boutons des territoires : au jeu seulement (l'éditeur a ses panneaux).
                liste_territoires.run_if(en_jeu),
                choisir_territoire.run_if(jeu_ouvert).in_set(CommandesDuJeu),
                (placer_couches, fondu::fondre).chain(),
                (dessiner, designer_dessin.run_if(jeu_ouvert).run_if(en_jeu)).chain().in_set(EtapeImage::Dessin),
            )
                .chain()
                .after(poll_network)
                .after(poll_requetes),
            // L'état reçu, changé par la scène du menu et les réglages, puis ses réponses transmises.
            (modifier_etat, transmettre_reponses).chain().after(poll_network).before(camera_de_depart),
            choisir_cache.after(poll_requetes),
            ouverture.after(choisir_cache),
            reconnexion::deconnexion.after(poll_network),
            (noter_chargement, chargement).chain().after(dessiner).after(ouverture),
            introduction.after(chargement),
            crate::vehicules::poser.in_set(EtapeImage::Modeles),
            (
                crate::constructions::charger,
                crate::constructions::afficher,
                crate::constructions::afficher_plateformes,
                crate::constructions::afficher_depots,
                (crate::constructions::sommets::relever, crate::constructions::ponts::relever),
                (pose::accuses, pose::poser, fantomes::montrer, demontage::demonter, deplacement::prendre)
                    .chain()
                    .run_if(jeu_ouvert)
                    .run_if(en_jeu),
                crate::constructions::pictogrammes,
            )
                .chain()
                // Après l'éditeur, qui remplit ses poses avant les modèles.
                .in_set(EtapeImage::Modeles),
            (
                designation::suivre_curseur,
                designation::cerner_icone,
                crate::curseurs::appliquer,
                crate::avancement::afficher.in_set(EtapeImage::Barres),
            )
                .after(designer_dessin)
                .run_if(en_jeu),
            crate::foule::poser.after(dessiner),
            (occupants::asseoir, crate::fantassins::poser).chain().after(dessiner),
            capture_essai,
            mesurer_unites.after(extrapoler),
        ),
    );
    app.configure_sets(Update, EtapeImage::Dessin.before(EtapeImage::Modeles));
    connecter(&mut app, jeu, partie);
    app
}

/// Plugins du jeu seul (sons, positions, sillages, contrôle, menu), connexion au serveur de
/// jeu si la partie s'ouvre tout de suite, première requête au serveur de données.
fn connecter(app: &mut App, jeu: bool, partie: bool) {
    if jeu {
        app.add_plugins((
            crate::sons::SonsPlugin,
            crate::positions::PositionsPlugin,
            crate::sillage::SillagePlugin,
            crate::communes::CommunesPlugin,
            crate::controle::ControlePlugin,
            (crate::colons::ColonsPlugin, crate::passants::PassantsPlugin),
            (crate::occupes::OccupesPlugin, crate::soutien::SoutienPlugin, crate::places::PlacesPlugin),
            crate::lueurs::LueursPlugin,
            (crate::meteo_carte::MeteoCartePlugin, crate::installations::InstallationsPlugin),
            crate::apercus::ApercusPlugin,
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
}

/// Calque des traits (zombies, unités), dessinés par la caméra des traits.
const CALQUE_TRAITS: usize = 1;
/// Calque du monde, celui de tout ce qui n'en demande pas d'autre.
pub(crate) const CALQUE_MONDE: usize = 0;
/// Calque de ce que la caméra du monde montre et que la mer ne reflète pas ([`crate::reflets`]).
pub(crate) const CALQUE_SANS_REFLET: usize = 8;

/// Caméra du monde (relief, modèles, couches plates, passe pixel art) ; l'interface est
/// dessinée par la caméra des traits, qui passe après elle.
#[derive(Component)]
pub struct CameraPrincipale;

/// Lumière du monde, soleil ou lune (les aperçus de l'interface ont la leur).
#[derive(Component)]
pub struct Soleil;

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut gizmos: ResMut<GizmoConfigStore>) {
    let projection =
        Projection::Perspective(PerspectiveProjection { fov: crate::vue::FOV, near: 0.5, far: 60_000.0, ..default() });
    let t = Transform::from_xyz(0.0, 0.0, 1000.0).looking_at(Vec3::ZERO, Vec3::Y);
    let calques = bevy::camera::visibility::RenderLayers::from_layers(&[CALQUE_MONDE, CALQUE_SANS_REFLET]);
    // Ce qu'elle dessine reste dans l'image de travail, que la caméra des traits complète puis porte à l'écran : le faire
    // deux fois ne se verrait pas.
    let camera = Camera { output_mode: bevy::camera::CameraOutputMode::Skip, ..default() };
    let monde = (Camera3d::default(), camera, projection.clone(), t, CameraPrincipale, calques);
    crate::pixel::poser(&mut commands.spawn(monde));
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
        Soleil,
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
        BackgroundColor(crate::charte::ENCRE),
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
            BackgroundColor(crate::charte::ENCRE),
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
            c.spawn(crate::charte::titre("La Bataille de France", 40.0));
            c.spawn((
                Node { width: px(320), height: px(8), border: UiRect::all(px(1)), ..default() },
                BorderColor::all(crate::charte::TRAIT_CLAIR),
            ))
            .with_child((
                EcranBarre,
                Node { width: percent(0), height: percent(100), ..default() },
                BackgroundColor(crate::charte::AMI),
            ));
            c.spawn((
                EcranLignes,
                crate::charte::texte("", 20.0, crate::charte::PAPIER),
                Node { width: px(420), ..default() },
            ));
        });
}

/// Polices de l'interface, sans lissage : celles de la charte (VT323, Jersey 10)
/// dès qu'elles sont chargées, DotGothic16 en attendant ou si la publication
/// d'assets ne les a pas. Un texte sans style de la charte prend le texte courant.
pub(crate) fn apply_font(
    police: Option<Res<Police>>,
    polices: Option<Res<crate::app::Polices>>,
    fonts: Res<Assets<Font>>,
    acces: Res<crate::accessibilite::Accessibilite>,
    mut textes: Query<(&mut TextFont, Option<&crate::charte::Style>)>,
    mut pretes: Local<(bool, bool, bool, bool, bool)>,
) {
    use crate::charte::{Style, police as choisir};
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
        _ => vue.contact(r.origin.to_array(), r.direction.to_array(), |p| terrain.altitude(p)).map(Sous::Sol),
    }
}

/// Hauteur des tracés au-dessus du sol (m) : au ras, pour qu'un cercle entoure les pieds et non les genoux. Leur caméra les
/// dessine par-dessus le monde (`setup`) : le relief ne les coupe pas.
pub const TRACES: f32 = 0.05;

/// Point du rendu au niveau du sol, où se pose un modèle ; à 0 m tant que le relief n'est pas chargé.
pub fn pied(v: &Vue, terrain: Option<&Terrain>, p: Pos) -> Vec3 {
    let m = v.monde(p);
    Vec3::new(m[0], m[1], terrain.and_then(|t| t.altitude(p)).unwrap_or(0.0))
}

/// Comme [`pied`], pour qui se tient en `p`, tourné vers `cap` : sur le pont, s'il y en a un.
pub fn pied_porte(v: &Vue, terrain: Option<&Terrain>, p: Pos, cap: Option<f32>) -> Vec3 {
    pied(v, terrain, p) + Vec3::Z * terrain.map_or(0.0, |t| t.tablier(p, cap))
}

/// Point du rendu d'un tracé au sol : à [`TRACES`] du relief, s'il est chargé.
pub fn sol(v: &Vue, terrain: Option<&Terrain>, p: Pos) -> Vec3 {
    let m = v.monde(p);
    let z = terrain.and_then(|t| t.altitude(p)).map_or(0.0, |h| h + TRACES);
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
