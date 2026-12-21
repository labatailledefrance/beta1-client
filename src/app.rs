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
use crate::selection::{self, Selection};
use crate::state::{ClientState, ConnectionStatus, hello};
use crate::terrain::Terrain;
use crate::territoires::{self, Territoire};
use crate::textes::Textes;
use crate::vue::{Vue, lisse};

mod camera;
mod couches;
mod dessin;
mod ecrans;
mod liaison;
mod souris;

pub(crate) use camera::*;
pub(crate) use couches::*;
pub use dessin::*;
pub(crate) use ecrans::*;
pub(crate) use liaison::Polices;
use liaison::*;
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

/// Écran de chargement du démarrage ; chaque module y note son étape.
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

/// Police de l'interface, une fois sa publication connue.
#[derive(Resource)]
pub(crate) struct Police(pub(crate) Handle<Font>);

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
                choisir_territoire.run_if(jeu_ouvert).in_set(CommandesDuJeu),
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
