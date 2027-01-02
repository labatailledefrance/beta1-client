//! L'application entière, sans fenêtre ni carte graphique : ce que rustc ne voit pas (deux systèmes
//! qui se disputent une donnée, une ressource jamais posée, un shader refusé, un pipeline dont les liaisons ne
//! correspondent pas) arrête un essai au lieu d'arrêter le jeu du joueur.
//!
//! wgpu a un périphérique qui ne dessine rien (`NOOP`) mais vérifie tout ce qu'on lui demande, shaders compris. Les
//! caméras visent la fenêtre, qui n'a ici pas de surface : Bevy ne les dessine alors pas. [`Banc::dessiner`] leur donne
//! une image à la place, le temps de quelques images.
//!
//! La partie se joue deux fois : sans aucun serveur de données, sur un monde vide, et dans Brest ([`brest`]). Une vraie
//! partie, enregistrée au serveur, s'y rejoue ([`partie`]).

pub(crate) mod brest;
mod chargement;
mod chrono;
mod effets;
mod nuit;
pub(crate) mod ordre;
pub(crate) mod partie;
mod recu;
mod rupture;
mod scene;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use bevy::camera::RenderTarget;
use bevy::ecs::system::RunSystemOnce;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::input::touch::TouchPhase;
use bevy::log::LogPlugin;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_resource::{CachedPipelineState, PipelineCache, TextureFormat};
use bevy::render::renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue};
use bevy::render::settings::RenderCreation;
use bevy::render::{RenderApp, RenderPlugin};
use bevy::time::TimeUpdateStrategy;
use bevy::window::{PrimaryWindow, WindowEvent, WindowResized};
use bevy::winit::WinitPlugin;

use beta1_common::affichage::{Affichage, Contenu as Presentation, GenreModele, Modele as ModeleDeType};
use beta1_common::catalogue::{Catalogue, Contenu, Dotation, IdArme, TypeArme, TypeUnite};
use beta1_common::messages::{SERVEUR, rang};
use beta1_common::protocol::{
    AeronefVue, BATIE, BATIMENT_EFFONDRE, BATIMENT_EN_FEU, ClientMessage, ConstructionVue, ConstructionsTile,
    Correction, DegatsTile, Depart, Ecarts, FeuTile, INTACTE, MeteoLocale, PhaseVol, Plages, PlateformeVue, Pose,
    ServerMessage, SousVoile, UniteVue, vitesse_etat,
};

use super::*;
use crate::batiments::Bati;
use crate::calques::{Calques, Couche};
use crate::chargement::ChargementRes;
use crate::cinema::Cinema;
use crate::cinema::realisateur::Realisateur;
use crate::commandement::tests::{BREST, avec_navires, n, u};
use crate::donnees::DonneesRes;
use crate::interface::menu::essai::voile;
use crate::lancement::{Etat, Mode, ServeurRes};
use crate::options::{Action, Touches};
use crate::ouverture::ecran::{Ouverture, OuvertureRes};
use crate::pavillons::Pavillons;
use crate::polices::{Police, Polices};
use crate::reseau::NetEvent;
use crate::selection::tests::{EN_ETAT, nh90};
use crate::state::{StateRes, TempsDuJeu, sans_feu};
use crate::vehicules::VehiculesRes;
use bevy::tasks::block_on;

/// Images attendues au plus, de 10 ms chacune, pour qu'un pipeline soit fait.
const PATIENCE: u32 = 1000;
/// Attente au plus des données que le client demande et prépare en tâches de fond.
const PATIENCE_DONNEES: Duration = Duration::from_secs(300);
/// Pile du fil d'un essai (octets) : celle d'un essai ordinaire, de 2 Mio, est le quart de celle du jeu.
const PILE: usize = 32 << 20;
/// Temps d'une image.
const IMAGE: Duration = Duration::from_millis(50);
/// Traits d'une image au plus : au-delà, un tracé n'a pas de limite, et le jeu se fige chez qui le regarde de trop près.
const TRAITS: usize = 200_000;
/// Modèle de chaque type qui en a un, par genre puis par identifiant : le char a une tourelle ([`brest`]).
const MODELES: [(GenreModele, &str, &str); 6] = [
    (GenreModele::Unite, "leclerc", "leclerc"),
    (GenreModele::Unite, "vbci", "vbci"),
    (GenreModele::Unite, "vtl", "gbc-180"),
    (GenreModele::Aeronef, "nh90-caiman-tth", "nh90-caiman"),
    (GenreModele::Navire, "eda-r", "eda-r"),
    (GenreModele::Navire, "ferry", "ferry"),
];
/// La fenêtre pour laquelle l'interface est faite.
pub(crate) const ECRAN: Vec2 = Vec2::new(1920.0, 1080.0);

/// Les données d'essai sont là, dit la CI (`LBDF_DONNEES_D_ESSAI`) : sans elles, un essai échoue au lieu de se sauter.
fn donnees_promises() -> bool {
    std::env::var("LBDF_DONNEES_D_ESSAI").is_ok_and(|x| !x.is_empty())
}

/// Un périphérique qui vérifie tout et ne dessine rien, avec les moyens de la machine de référence (F-02).
fn peripherique() -> RenderCreation {
    let mut features = wgpu::Features::all();
    // Hors du jeu : ce qui est expérimental ; ce qui ferait demander ses formats à l'adaptateur, qui n'en a aucun ; et
    // ce que Bevy retire lui-même à une carte dédiée.
    features.remove(wgpu::Features::all_experimental_mask());
    features.remove(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
    features.remove(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS);
    let limits = wgpu::Limits {
        max_texture_dimension_1d: 16_384,
        max_texture_dimension_2d: 16_384,
        max_texture_array_layers: 2048,
        max_bind_groups: 8,
        max_bindings_per_bind_group: 4096,
        max_dynamic_uniform_buffers_per_pipeline_layout: 16,
        max_dynamic_storage_buffers_per_pipeline_layout: 16,
        max_sampled_textures_per_shader_stage: 1024,
        max_samplers_per_shader_stage: 1024,
        max_storage_buffers_per_shader_stage: 1024,
        max_storage_textures_per_shader_stage: 1024,
        max_uniform_buffers_per_shader_stage: 1024,
        max_buffers_and_acceleration_structures_per_shader_stage: 4096,
        max_binding_array_elements_per_shader_stage: 500_000,
        max_binding_array_sampler_elements_per_shader_stage: 4000,
        max_storage_buffer_binding_size: 1 << 30,
        max_buffer_size: 1 << 30,
        max_vertex_buffers: 16,
        max_vertex_attributes: 32,
        max_bind_groups_plus_vertex_buffers: 24,
        max_inter_stage_shader_variables: 31,
        max_color_attachment_bytes_per_sample: 128,
        max_compute_workgroup_storage_size: 49_152,
        max_compute_invocations_per_workgroup: 1536,
        max_compute_workgroup_size_x: 1536,
        max_compute_workgroup_size_y: 1024,
        max_compute_workgroup_size_z: 64,
        max_immediate_size: 256,
        ..wgpu::Limits::default()
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::NOOP,
        flags: wgpu::InstanceFlags::default(),
        memory_budget_thresholds: Default::default(),
        display: None,
        backend_options: wgpu::BackendOptions {
            noop: wgpu::NoopBackendOptions {
                enable: true,
                limits: Some(limits.clone()),
                features: Some(features),
                device_type: Some(wgpu::DeviceType::DiscreteGpu),
                ..default()
            },
            ..default()
        },
    });
    let adaptateur = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).unwrap();
    let demande = wgpu::DeviceDescriptor { required_features: features, required_limits: limits, ..default() };
    let (device, queue) = block_on(adaptateur.request_device(&demande)).unwrap();
    RenderCreation::manual(
        RenderDevice::from(device),
        RenderQueue::new(queue),
        RenderAdapterInfo::new(adaptateur.get_info()),
        RenderAdapter::new(adaptateur),
        RenderInstance::new(instance),
    )
}

/// Le client en marche, et l'autre bout de sa connexion.
pub(crate) struct Banc {
    pub(crate) app: App,
    /// Durée de chaque image passée.
    durees: Vec<Duration>,
    serveur: Sender<NetEvent>,
    recus: Receiver<Vec<u8>>,
}

impl Banc {
    /// Le client tel que le jeu l'assemble, à ceci près : ni fenêtre du système, ni fil de rendu à part (son monde se lit
    /// entre deux images), pipelines faits dans l'image qui les demande, et une connexion que tient l'essai.
    pub(crate) fn new(mode: Mode, lancement: Lancement, ajouter: impl FnOnce(&mut App)) -> Banc {
        let moteur = moteur(mode)
            .set(RenderPlugin { render_creation: peripherique(), synchronous_pipeline_compilation: true, ..default() })
            .set(LogPlugin { custom_layer: chrono::couche, ..default() })
            .disable::<WinitPlugin>()
            .disable::<PipelinedRenderingPlugin>();
        let mut app = assembler(mode, lancement, moteur);
        ajouter(&mut app);
        let (connexion, serveur, recus) = Connection::d_essai();
        app.insert_non_send(connexion);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(IMAGE));
        app.finish();
        app.cleanup();
        let mut banc = Banc { app, durees: Vec::new(), serveur, recus };
        banc.fenetre().resolution.set(ECRAN.x, ECRAN.y);
        banc
    }

    /// Une connexion neuve, que tient l'essai, à la place de celle que le client vient d'ouvrir.
    fn reconnecter(&mut self) {
        let (connexion, serveur, recus) = Connection::d_essai();
        self.app.insert_non_send(connexion);
        (self.serveur, self.recus) = (serveur, recus);
    }

    pub(crate) fn fenetre(&mut self) -> Mut<'_, Window> {
        let mut q = self.app.world_mut().query_filtered::<&mut Window, With<PrimaryWindow>>();
        q.single_mut(self.app.world_mut()).unwrap()
    }

    /// Le joueur donne `taille` (pixels) à la fenêtre.
    pub(crate) fn redimensionner(&mut self, taille: Vec2, quand: &str) {
        self.fenetre().resolution.set(taille.x, taille.y);
        let geste = WindowResized { window: self.entite_fenetre(), width: taille.x, height: taille.y };
        self.app.world_mut().write_message(geste.clone());
        self.app.world_mut().write_message(WindowEvent::from(geste));
        self.images(3, quand);
    }

    fn entite_fenetre(&mut self) -> Entity {
        let mut q = self.app.world_mut().query_filtered::<Entity, With<PrimaryWindow>>();
        q.single(self.app.world()).unwrap()
    }

    /// Fait passer `n` images ; `quand` dit où on en est, si le client s'arrête.
    pub(crate) fn images(&mut self, n: u32, quand: &str) {
        for k in 0..n {
            let debut = Instant::now();
            self.app.update();
            self.durees.push(debut.elapsed());
            assert!(self.app.should_exit().is_none(), "{quand} : le client s'est arrêté à l'image {k}");
            let traits = self.traits(quand);
            assert!(traits <= TRAITS, "{quand} : {traits} traits à l'image {k}");
        }
    }

    /// Bouts des traits de la dernière image (cercles, itinéraires, tirs, cordages) ; chacun est quelque part.
    pub(crate) fn traits(&self, quand: &str) -> usize {
        let de = |g: &GizmoAsset| {
            let t = g.buffer();
            assert!(t.list_positions.iter().all(|p| p.is_finite()), "{quand} : un trait ne mène nulle part");
            t.list_positions.len() + t.strip_positions.len()
        };
        self.monde().resource::<Assets<GizmoAsset>>().iter().map(|(_, g)| de(g)).sum()
    }

    pub(crate) fn monde(&self) -> &World {
        self.app.world()
    }

    /// Fait passer des images, au rythme du réseau et des tâches de fond, jusqu'à ce que `si`.
    pub(crate) fn attendre(&mut self, quand: &str, si: impl Fn(&World) -> bool) {
        let debut = Instant::now();
        while !si(self.monde()) {
            if debut.elapsed() > PATIENCE_DONNEES {
                let etapes = self.monde().resource::<ChargementRes>().0.lignes().join("\n");
                let erreur = &self.monde().resource::<DonneesRes>().0.erreur;
                panic!("{quand} : toujours pas après {} s\n{etapes}\n{erreur:?}", PATIENCE_DONNEES.as_secs());
            }
            std::thread::sleep(Duration::from_millis(5));
            self.images(1, quand);
        }
    }

    /// Mène la caméra au-dessus de `centre`, à `echelle` mètres par pixel, laisse le monde s'y charger, et dessine.
    pub(crate) fn regarder(&mut self, centre: Pos, echelle: f32, quand: &str) {
        self.app.world_mut().resource_mut::<VueRes>().0.as_mut().unwrap().aller(centre, echelle);
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(20));
            self.images(1, quand);
        }
        self.dessiner(3, quand);
    }

    /// Fait dessiner `n` images par toutes les caméras de la fenêtre, puis lit ce que les pipelines ont donné.
    pub(crate) fn dessiner(&mut self, n: u32, quand: &str) {
        let toile = self.toile();
        for k in 0..n {
            // À chaque image : une caméra posée entre-temps vise la fenêtre.
            self.peindre(&toile);
            self.images(1, &format!("{quand}, image dessinée {k}"));
        }
        // Les shaders se lisent en tâche de fond : l'image qui demande un pipeline ne l'a pas toujours.
        for _ in 0..PATIENCE {
            if self.en_attente() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            self.images(1, &format!("{quand}, pipelines attendus"));
        }
        let ici = toile.id();
        self.viser(|c| matches!(c, RenderTarget::Image(i) if i.handle.id() == ici), &RenderTarget::default());
        self.pipelines(quand);
    }

    /// Une image de la taille de la fenêtre, au format auquel Bevy ramène celui de toute fenêtre, et qu'egui attend.
    fn toile(&mut self) -> Handle<Image> {
        let toile = Image::new_target_texture(ECRAN.x as u32, ECRAN.y as u32, TextureFormat::Rgba8UnormSrgb, None);
        self.app.world_mut().resource_mut::<Assets<Image>>().add(toile)
    }

    /// Les caméras de la fenêtre dessinent dans `toile`.
    fn peindre(&mut self, toile: &Handle<Image>) {
        self.viser(|c| matches!(c, RenderTarget::Window(_)), &RenderTarget::Image(toile.clone().into()));
    }

    /// Fait viser `cible` aux caméras dont la cible répond à `si`.
    fn viser(&mut self, si: impl Fn(&RenderTarget) -> bool, cible: &RenderTarget) {
        let mut q = self.app.world_mut().query::<&mut RenderTarget>();
        for mut c in q.iter_mut(self.app.world_mut()) {
            if si(&c) {
                *c = cible.clone();
            }
        }
    }

    fn cache(&self) -> &PipelineCache {
        self.app.sub_app(RenderApp).world().resource::<PipelineCache>()
    }

    /// Pipelines demandés et pas encore faits.
    fn en_attente(&self) -> usize {
        self.cache().waiting_pipelines().count()
    }

    /// Aucun pipeline refusé, ni qui attend un shader introuvable ; rend le nombre de ceux qui sont prêts.
    fn pipelines(&self, quand: &str) -> usize {
        let cache = self.cache();
        let mut refus = Vec::new();
        let mut prets = 0;
        for p in cache.pipelines() {
            match &p.state {
                CachedPipelineState::Ok(_) => prets += 1,
                CachedPipelineState::Err(e) => refus.push(e.to_string()),
                CachedPipelineState::Queued | CachedPipelineState::Creating(_) => refus.push("jamais fait".into()),
            }
        }
        assert!(refus.is_empty(), "{quand} : {} pipelines refusés\n{}", refus.len(), refus.join("\n"));
        prets
    }

    /// Le serveur envoie `m`, qui respecte le protocole : le client laisserait passer les autres sans rien en faire.
    pub(crate) fn envoyer(&self, m: &ServerMessage) {
        let octets = m.encode();
        assert!(ServerMessage::decode(&octets).is_ok(), "aucun serveur n'enverrait {m:?}");
        self.serveur.send(NetEvent::Message(octets)).unwrap();
    }

    /// Presse la touche `k`, puis la relâche.
    pub(crate) fn touche(&mut self, k: KeyCode, quand: &str) {
        let logique = || Key::Unidentified(bevy::input::keyboard::NativeKey::Unidentified);
        self.frappe((k, logique()), ButtonState::Pressed, quand);
        self.frappe((k, logique()), ButtonState::Released, quand);
    }

    /// Fait `geste` la touche `k` enfoncée ; `logique` : ce qu'elle dit, par quoi egui reconnaît Ctrl et Maj.
    pub(crate) fn tenir(&mut self, (k, logique): (KeyCode, Key), quand: &str, geste: impl FnOnce(&mut Banc)) {
        self.frappe((k, logique.clone()), ButtonState::Pressed, quand);
        geste(self);
        self.frappe((k, logique), ButtonState::Released, quand);
    }

    /// La touche `key_code`, enfoncée ou relâchée, le temps d'une image.
    fn frappe(&mut self, (key_code, logical_key): (KeyCode, Key), state: ButtonState, quand: &str) {
        let window = self.entite_fenetre();
        let frappe = KeyboardInput { key_code, logical_key, state, text: None, repeat: false, window };
        self.app.world_mut().write_message(frappe);
        self.images(1, &format!("{quand}, touche {key_code:?}"));
    }

    /// Tape `texte` dans le champ qui a le clavier.
    pub(crate) fn taper(&mut self, texte: &str, quand: &str) {
        for c in texte.chars() {
            let k = KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified);
            self.tenir((k, Key::Character(c.to_string().into())), quand, |_| {});
        }
    }

    /// Échap jusqu'à ce que le menu du jeu s'ouvre (il annule d'abord ce qui est en cours), puis le referme.
    fn menu(&mut self, quand: &str) {
        self.ouvrir_le_menu(quand);
        self.dessiner(2, &format!("{quand}, menu ouvert"));
        self.fermer_le_menu(quand);
    }

    /// Le même, sans rien dessiner : plus rien n'est en cours.
    pub(crate) fn annuler_tout(&mut self, quand: &str) {
        self.ouvrir_le_menu(quand);
        self.fermer_le_menu(quand);
    }

    /// Le menu du jeu est ouvert : les touches ne vont plus au monde.
    pub(crate) fn menu_ouvert(&self) -> bool {
        self.monde().resource::<Touches>().bloque
    }

    fn ouvrir_le_menu(&mut self, quand: &str) {
        for _ in 0..8 {
            if self.menu_ouvert() {
                return;
            }
            self.touche(KeyCode::Escape, quand);
        }
        assert!(self.menu_ouvert(), "{quand} : Échap n'ouvre pas le menu");
    }

    fn fermer_le_menu(&mut self, quand: &str) {
        self.touche(KeyCode::Escape, quand);
        assert!(!self.menu_ouvert(), "{quand} : Échap ne ferme pas le menu");
    }

    /// Où est `p` à l'écran.
    pub(crate) fn a_l_ecran(&mut self, p: Pos) -> Vec2 {
        let projeter = move |vue: Res<VueRes>, terrain: Res<Terrain>, cameras: Query<(&Camera, &GlobalTransform)>| {
            let v = vue.0.as_ref()?;
            let relief = (v.distance(ECRAN.y) <= crate::relief::VISIBLE).then_some(&*terrain);
            let (cam, gt) = cameras.iter().find(|(c, _)| c.order == 0)?;
            cam.world_to_viewport(gt, sol(v, relief, p)).ok()
        };
        self.app.world_mut().run_system_once(projeter).unwrap().expect("un point visible")
    }

    /// Mène le curseur en `ou` (pixels), puis clique.
    pub(crate) fn clic(&mut self, bouton: MouseButton, ou: Vec2, quand: &str) {
        self.glisser(bouton, [ou, ou], quand);
    }

    /// Appuie le curseur en `de`, le mène en `a` par le milieu, et relâche.
    pub(crate) fn glisser(&mut self, button: MouseButton, [de, a]: [Vec2; 2], quand: &str) {
        self.pointer(de, quand);
        self.bouton(button, ButtonState::Pressed, quand);
        if de != a {
            self.pointer(de.midpoint(a), quand);
            self.pointer(a, quand);
        }
        self.bouton(button, ButtonState::Released, quand);
    }

    /// Un bouton de la souris, enfoncé ou relâché, le temps d'une image. Comme winit, l'essai dit chaque geste de la
    /// souris deux fois : au jeu par son message, à egui par celui de la fenêtre.
    fn bouton(&mut self, button: MouseButton, state: ButtonState, quand: &str) {
        let geste = MouseButtonInput { button, state, window: self.entite_fenetre() };
        self.app.world_mut().write_message(geste);
        self.app.world_mut().write_message(WindowEvent::from(geste));
        self.images(1, &format!("{quand}, {button:?} {state:?}"));
    }

    /// Mène le curseur en `position` (pixels).
    pub(crate) fn pointer(&mut self, position: Vec2, quand: &str) {
        self.fenetre().set_cursor_position(Some(position));
        let geste = CursorMoved { window: self.entite_fenetre(), position, delta: None };
        self.app.world_mut().write_message(geste.clone());
        self.app.world_mut().write_message(WindowEvent::from(geste));
        self.images(2, &format!("{quand}, curseur en {position}"));
    }

    /// Clique au milieu du premier élément visible de l'interface du jeu dont le composant `C` répond à `si`.
    pub(crate) fn presser<C: Component>(&mut self, si: impl Fn(&C) -> bool, quand: &str) {
        let mut q = self.app.world_mut().query::<(&C, &UiGlobalTransform, &ComputedNode, &InheritedVisibility)>();
        let mut vus = q.iter(self.app.world()).filter(|(c, _, n, v)| v.get() && !n.is_empty() && si(c));
        let ou = vus.next().map(|(_, t, ..)| t.translation);
        let ou = ou.unwrap_or_else(|| panic!("{quand} : rien de tel à l'écran"));
        assert!(Rect::from_corners(Vec2::ZERO, ECRAN).contains(ou), "{quand} : hors de l'écran, en {ou}");
        self.clic(MouseButton::Left, ou, quand);
        // Ce qui se refait sur ce clic est de nouveau en place.
        self.images(2, quand);
    }

    /// Tourne la molette de `crans`, vers soi s'ils sont négatifs.
    pub(crate) fn molette(&mut self, crans: f32, quand: &str) {
        let (window, phase) = (self.entite_fenetre(), TouchPhase::Moved);
        let geste = MouseWheel { unit: MouseScrollUnit::Line, x: 0.0, y: crans, window, phase };
        self.app.world_mut().write_message(geste);
        self.app.world_mut().write_message(WindowEvent::from(geste));
        self.images(2, quand);
    }

    /// Ce que le client a envoyé depuis le dernier appel.
    pub(crate) fn ordres(&self) -> Vec<ClientMessage> {
        self.recus.try_iter().map(|o| ClientMessage::decode(&o).unwrap()).collect()
    }

    /// Le serveur accepte le client et lui décrit la partie : son contenu, et sa publication de tiles.
    pub(crate) fn accueillir(&mut self, publication: &str, contenu: &Catalogue) {
        self.accueillir_avec(publication, contenu, &crate::batiments::tests::affichage());
    }

    /// Le même, qui dit aussi comment montrer ce contenu.
    fn accueillir_avec(&mut self, publication: &str, contenu: &Catalogue, affichage: &Affichage) {
        self.envoyer(&ServerMessage::Welcome {
            tick: 1000,
            heure: 1_796_040_000_000,
            vitesse: 1,
            camera: BREST,
            depart: Depart { publication: publication.into(), densite: 0.5, zones: 1, sans_zombie: Vec::new() },
            catalogue: contenu.octets().to_vec(),
            affichage: affichage.octets().to_vec(),
        });
        self.accueilli();
    }

    /// Le client a lu l'accueil du serveur.
    fn accueilli(&mut self) {
        self.images(3, "accueil du serveur");
        assert_eq!(self.app.world().resource::<StateRes>().0.status, ConnectionStatus::Connected);
        assert!(self.app.world().resource::<StateRes>().0.catalogue.is_some(), "catalogue refusé");
    }

    /// Le jeu s'ouvre sur un monde sans relief ni carte : les données nationales, qu'aucun serveur ne donne, passent pour
    /// chargées.
    pub(crate) fn ouvrir(&mut self, contenu: &Catalogue) {
        self.accueillir("abcd", contenu);
        self.commencer();
    }

    /// Le client rejoint la partie dont voici les messages, sur le même monde sans relief ni carte, et en reçoit tout ;
    /// le serveur y joue `scenario`.
    pub(crate) fn rejouer(&mut self, messages: Vec<Vec<u8>>, scenario: &str) {
        let mut messages = messages.into_iter();
        self.serveur.send(NetEvent::Message(messages.next().unwrap())).unwrap();
        self.accueilli();
        self.commencer();
        let empreinte = crate::lancement::empreinte_locale();
        let etat = format!(r#"{{"format": 1, "empreinte": "{empreinte}", "scenario": "{scenario}"}}"#);
        let etat = Etat::lire(etat.as_bytes()).unwrap();
        self.app.world_mut().resource_mut::<ServeurRes>().etat = Some(Ok((etat, 1)));
        self.derouler(messages, "une vraie partie");
        self.images(5, "une vraie partie");
    }

    /// Reçoit `messages` à la vitesse du serveur : deux images par état.
    fn derouler(&mut self, messages: impl Iterator<Item = Vec<u8>>, quand: &str) {
        self.derouler_a(2, messages, quand);
    }

    /// Reçoit `messages`, à raison de `par_etat` images par état du serveur.
    fn derouler_a(&mut self, par_etat: u32, messages: impl Iterator<Item = Vec<u8>>, quand: &str) {
        for m in messages {
            let etat = SERVEUR[rang(&m, &SERVEUR)] == "unites";
            self.serveur.send(NetEvent::Message(m)).unwrap();
            if etat {
                self.images(par_etat, quand);
            }
        }
        self.images(1, quand);
        assert_eq!(self.monde().resource::<StateRes>().0.invalid, 0, "{quand} : messages du serveur refusés");
    }

    /// Le jeu s'ouvre sans rien attendre des données.
    fn commencer(&mut self) {
        let monde = self.app.world_mut();
        monde.resource_mut::<ChargementRes>().0.ferme = true;
        // L'écran du chargement a coupé les traits ; la fin de l'introduction, passée ici, les rend.
        monde.resource_mut::<GizmoConfigStore>().config_mut::<DefaultGizmoConfigGroup>().0.enabled = true;
        self.passer_les_ecrans();
    }

    /// Passe l'écran des sources et celui du chargement, sans rien en attendre.
    pub(crate) fn passer_les_ecrans(&mut self) {
        // Les polices de la publication n'arrivent pas : celle de Bevy les remplace toutes.
        self.app.insert_resource(Police(Handle::default())).insert_resource(Polices {
            texte: Handle::default(),
            titre: Handle::default(),
            dyslexie: Handle::default(),
            dyslexie_absente: true,
        });
        self.app.world_mut().resource_mut::<OuvertureRes>().fini = true;
        let monde = self.app.world_mut();
        let mut q = monde.query_filtered::<Entity, Or<(With<Ecran>, With<Ouverture>)>>();
        for e in q.iter(monde).collect::<Vec<_>>() {
            monde.entity_mut(e).despawn();
        }
        self.images(3, "après les écrans du démarrage");
    }

    /// Un état du serveur : `unites` à terre, un hélicoptère, deux navires, une centaine de zombies.
    pub(crate) fn etat(&self, tick: u64, unites: &[UniteVue]) {
        self.envoyer(&ServerMessage::State { tick, joueurs: 3, cadence: 100 });
        self.envoyer(&self.unites(tick, unites, helicoptere(), vec![]));
    }

    /// Les unités de cet état : `unites` à terre, l'hélicoptère, deux navires, et ce qui descend sous voile.
    fn unites(
        &self,
        tick: u64,
        unites: &[UniteVue],
        helicoptere: AeronefVue,
        plateformes: Vec<PlateformeVue>,
    ) -> ServerMessage {
        ServerMessage::Unites {
            tick,
            unites: Ecarts::entiers(unites),
            aeronefs: Ecarts::entiers(&[helicoptere]),
            navires: Ecarts::entiers(&[n(30, 0, 900.0), n(31, 1, 1200.0)]),
            trains: Ecarts::default(),
            tirs: vec![],
            explosions: vec![],
            munitions: vec![],
            plateformes,
            batiments: None,
        }
    }
}

/// Le point le plus proche de `centre` autour duquel, à `rayon` cases près, tout se bâtit (`libre`) ou rien.
pub(crate) fn un_endroit(t: &Terrain, centre: Pos, libre: bool, rayon: i32) -> Pos {
    let case = |p: Pos| {
        let [i, j] = p.local.map(|x| ((x + 500.0) / 2.0) as usize);
        t.constructible(p.tile, j * 500 + i) == Some(libre)
    };
    let carre = |n: i32, pas: f32| (-n..=n).flat_map(move |i| (-n..=n).map(move |j| [i as f32 * pas, j as f32 * pas]));
    let convient = |p: &Pos| carre(rayon, 2.0).all(|d| case(p.offset(d).normalized()));
    let points = carre(30, 4.0).map(|d| centre.offset(d).normalized()).filter(convient);
    points.min_by(|a, b| a.distance(centre).total_cmp(&b.distance(centre))).expect("un tel endroit")
}

/// Le catalogue du serveur : des unités, un hélicoptère, des navires et des constructions.
pub(crate) fn catalogue() -> Catalogue {
    let constructions = crate::constructions::tests::types();
    let mut c = Contenu { constructions, ..avec_navires().contenu().clone() };
    // Ceux à pied ont un fusil, de 300 m, qui ne va pas chercher les zombies qui errent.
    let mut fusil = crate::pompiers::tests::lance_incendie();
    fusil.munitions[0].extinction = None;
    c.armes = vec![TypeArme { id: "fusil".into(), portee: 300.0, ..fusil }];
    for u in c.unites.iter_mut().filter(|u| u.vehicule.is_none()) {
        u.armes = vec![Dotation { arme: IdArme(0), coups: [120, 0, 0, 0], a_passer: false }];
    }
    Catalogue::new(c).unwrap()
}

/// Fait `essai` dans un fil à la pile du jeu, et rend son échec tel quel.
pub(crate) fn dans_un_fil(essai: impl FnOnce() + Send + 'static) {
    let fil = std::thread::Builder::new().stack_size(PILE).spawn(essai).unwrap();
    if let Err(echec) = fil.join() {
        std::panic::resume_unwind(echec);
    }
}

/// Un groupe devant Brest, de 12 en 12 m vers l'est : une unité de chaque type du catalogue, dans l'ordre. À pied : 1, 2 et
/// 4 ; un char : 3 ; un véhicule de combat : 5 ; un camion : 6.
pub(crate) fn groupe() -> Vec<UniteVue> {
    let types = catalogue();
    let une = |(k, t): (u16, &TypeUnite)| UniteVue {
        vehicule: t.vehicule.as_ref().map(|_| EN_ETAT),
        tourelle: (t.id == "leclerc").then_some(64),
        ..u(u32::from(k) + 1, k, [f32::from(k) * 12.0, 0.0])
    };
    (0..).zip(types.unites()).map(une).collect()
}

/// L'hélicoptère, posé à côté du groupe.
fn helicoptere() -> AeronefVue {
    nh90(20, [60.0, 40.0], PhaseVol::Pose)
}

/// L'affichage du serveur : un modèle pour chaque véhicule, l'hélicoptère et chaque navire du catalogue.
fn avec_modeles() -> Affichage {
    let modele = |(genre, id, modele): (GenreModele, &str, &str)| ModeleDeType {
        genre,
        id: id.to_owned(),
        modele: modele.to_owned(),
    };
    let modeles = MODELES.map(modele).to_vec();
    Affichage::new(Presentation { modeles, ..crate::batiments::tests::contenu(Vec::new()) }).unwrap()
}

/// Une centaine de zombies en grille, qui marchent vers l'est.
pub(crate) fn zombies(tick: u64) -> ServerMessage {
    let pose =
        |k: u16| Pose { n: k, d: [(k % 10) as i16 * 40, (k / 10) as i16 * 40 + 200], cap: 0, ve: vitesse_etat(1.0, 0) };
    ServerMessage::Zombies {
        tick,
        ancre: BREST.tile,
        total: 100,
        retraits: vec![],
        poses: (0..100).map(pose).collect(),
        corrections: Vec::<Correction>::new(),
    }
}

#[test]
fn le_menu_principal_tourne() {
    dans_un_fil(|| {
        let mut b = Banc::new(Mode::Jeu, Lancement::Menu { ouverture: true, message: None }, |_| {});
        b.images(20, "menu");
        b.dessiner(5, "menu");
        assert_eq!(voile(b.monde()), 1.0, "sans données, rien à montrer derrière le menu");
    });
}

/// Derrière le menu, la batterie d'Ouessant tire et la lande brûle, avec les types du serveur choisi ; rien n'en reste
/// quand on le rejoint.
#[test]
fn le_menu_joue_sa_scene() {
    let (Some(tiles), Some(messages)) = (brest::publication(), partie::messages("combat")) else { return };
    dans_un_fil(move || {
        let ServerMessage::Welcome { catalogue, affichage, .. } = ServerMessage::decode(&messages[0]).unwrap() else {
            panic!("pas d'accueil")
        };
        let donnees = brest::Donnees::servir_au_menu(tiles, Some([catalogue, affichage]));
        crate::reseau::tests::servir_depuis(&donnees.url);
        let mut b = Banc::new(Mode::Jeu, Lancement::Menu { ouverture: false, message: None }, |_| {});
        let etat = |m: &World| (m.resource::<StateRes>().0.unites.len(), m.resource::<StateRes>().0.tirs.len());
        b.attendre("la batterie tire", |m| matches!(etat(m), (4, 1..)));
        let (x, y) = crate::fond::PIECES[0];
        b.attendre("le relief sous elle", |m| m.resource::<Terrain>().altitude(crate::fond::pos(x, y)).is_some());
        b.attendre("le voile se lève", |m| voile(m) < 0.5);
        b.images(40, "la scène du menu");
        b.dessiner(5, "la scène du menu");
        assert_eq!(b.monde().resource::<StateRes>().0.invalid, 0, "messages de la scène refusés");
        assert_eq!(donnees.absents(), Vec::<String>::new(), "fichiers demandés que la publication n'a pas");
        crate::interface::menu::effacer_la_scene(b.app.world_mut());
        assert_eq!(etat(b.monde()), (0, 0));
        b.images(5, "la scène effacée");
    });
}

#[test]
fn une_partie_tourne_et_toutes_ses_touches_repondent() {
    dans_un_fil(|| {
        let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
        b.images(5, "avant l'accueil");
        b.dessiner(2, "écran de chargement");
        b.ouvrir(&catalogue());
        let troupe = groupe();
        b.etat(1002, &troupe);
        b.envoyer(&zombies(1002));
        let meteo = MeteoLocale { pluie: 40, nuages: 90, ..MeteoLocale::CALME };
        b.envoyer(&ServerMessage::Meteo { tick: 1002, meteo });
        b.images(10, "partie");
        let etat = &b.app.world().resource::<StateRes>().0;
        assert_eq!((etat.unites.len(), etat.navires.len(), etat.invalid), (troupe.len(), 2, 0));
        assert!(b.ordres().iter().any(|m| matches!(m, ClientMessage::Vue { .. })), "le client dit ce qu'il regarde");
        b.dessiner(10, "partie");
        assert!(b.pipelines("partie") > 10, "le monde et l'interface se dessinent");

        // Toutes les touches du jeu, sans rien de choisi, puis avec un groupe, un hélicoptère et un navire.
        let choix = [
            ("rien de choisi", vec![]),
            ("un groupe", vec![1, 2, 3]),
            ("un hélicoptère", vec![20]),
            ("un navire", vec![31]),
        ];
        for (quand, choix) in choix {
            for a in Action::TOUTES {
                let touches = b.app.world().resource::<Touches>().de(a);
                for k in touches.into_iter().flatten() {
                    let unites = choix.iter().copied().collect();
                    b.app.world_mut().write_message(Choisir { unites, oublier_edifice: true });
                    b.touche(k, quand);
                    b.images(2, quand);
                    // Le mode cinéma cache l'interface, la caméra de combat aussi : une autre pression la rend.
                    if b.monde().resource::<Cinema>().actif {
                        b.touche(k, quand);
                    }
                    // Le champ ou l'écran qu'elle ouvre garderait les suivantes.
                    if matches!(a, Action::Signaler | Action::Tutoriels) {
                        b.touche(KeyCode::Escape, quand);
                    }
                }
            }
            b.dessiner(3, quand);
            b.menu(quand);
        }
    });
}

/// Ce que le serveur dit du quartier de `centre` : des herbes en feu, un bâtiment effondré sur trois et un en flammes sur
/// sept, et un petit camp.
pub(crate) fn quartier(b: &Banc, centre: Pos) {
    let (tick, tile) = (1002, centre.tile);
    let case = |k: u32| (240 + k / 20) * 500 + 240 + k % 20;
    let feu = FeuTile { en_feu: Plages::depuis((0..200).map(case)), ..sans_feu(tile) };
    let feu = FeuTile { brulees: Plages::depuis((200..400).map(case)), ..feu };
    b.envoyer(&ServerMessage::Feux { tick, tiles: vec![feu] });
    let n = b.monde().resource::<Terrain>().bati(tile).map_or(0, |b| b.bats.len());
    let un_sur = |k: usize, etat: u8| (0..n).map(|i| if i.is_multiple_of(k) { etat } else { 0 }).collect();
    let (etats, feux) = (un_sur(3, BATIMENT_EFFONDRE), un_sur(7, BATIMENT_EN_FEU));
    let degats = DegatsTile { tile, etats, feux, deblayees: Plages::default(), souffles: vec![] };
    b.envoyer(&ServerMessage::Degats { tick, tiles: vec![degats] });
    let element = |(numero, genre, x, avancement)| ConstructionVue {
        numero,
        genre,
        local: [x, -40.0],
        cap: 0,
        niveau: 0,
        avancement,
        drapeaux: 0,
        vie: INTACTE,
    };
    let liste = [(1, 0, 0.0, BATIE), (2, 1, 20.0, BATIE), (3, 2, 30.0, 100)].map(element).to_vec();
    b.envoyer(&ServerMessage::Constructions { tick, tiles: vec![ConstructionsTile { tile, liste, manques: vec![] }] });
}

/// Le tick où le client croit le serveur : l'image qui suit dure alors le temps qu'elle montre.
fn tick_du_serveur(b: &Banc) -> u64 {
    let jeu = b.monde().resource::<TempsDuJeu>().0;
    let heure = b.monde().resource::<Extrapolees>().heure_serveur(jeu).unwrap();
    (heure * TICKS_PER_SECOND as f64) as u64
}

/// Chaque véhicule, l'hélicoptère et les navires ont leur modèle, téléchargé quand on les voit (E-01) ; l'hélicoptère
/// décolle, ses pales tournent ; ceux que le serveur ne montre plus disparaissent.
fn sous_leurs_modeles(b: &mut Banc) {
    let quand = "sous leurs modèles";
    b.attendre(quand, |m| MODELES.iter().all(|x| m.resource::<VehiculesRes>().demi_longueur(x.2).is_some()));
    b.images(3, quand);
    let poses = |b: &Banc| b.monde().resource::<VehiculesRes>().numeros();
    assert_eq!(poses(b), [3, 5, 6, 20, 30, 31]);
    assert_eq!(b.monde().resource::<VehiculesRes>().regime(20), Some(0.0), "posé, ses pales sont arrêtées");
    b.dessiner(2, quand);

    let mut tick = tick_du_serveur(b);
    for hauteur in 0..20 {
        tick += 2;
        b.envoyer(&ServerMessage::State { tick, joueurs: 3, cadence: 100 });
        let decolle = AeronefVue { phase: PhaseVol::Montee, hauteur: hauteur * 10, ..helicoptere() };
        b.envoyer(&b.unites(tick, &groupe(), decolle, vec![]));
        b.images(2, quand);
    }
    let regime = b.monde().resource::<VehiculesRes>().regime(20).unwrap();
    assert!((0.2..1.0).contains(&regime), "ses pales se lancent : {regime}");
    b.dessiner(2, quand);
    let mut partis = b.unites(tick + 2, &[], helicoptere(), vec![]);
    if let ServerMessage::Unites { unites, .. } = &mut partis {
        unites.partis = groupe().iter().map(|u| u.numero).collect();
    }
    b.envoyer(&partis);
    b.images(2, quand);
    assert_eq!(poses(b), [20, 30, 31]);
}

/// Une caisse, un soldat et le pilote d'un avion perdu descendent sous voile devant la caméra (D-05), jusqu'au sol.
fn sous_voile(b: &mut Banc) {
    let quand = "sous voile";
    let mut tick = tick_du_serveur(b);
    let mut montrer = |b: &mut Banc, plateformes: Vec<PlateformeVue>| {
        tick += 2;
        b.envoyer(&ServerMessage::State { tick, joueurs: 3, cadence: 100 });
        b.envoyer(&b.unites(tick, &groupe(), helicoptere(), plateformes));
        b.images(2, quand);
        b.traits(quand)
    };
    let personne = montrer(b, vec![]);
    let charges = [SousVoile::Fret(0), SousVoile::Parachutiste(2), SousVoile::Ejecte(0)];
    let (mut hauteurs, mut avec) = (Vec::new(), 0);
    for hauteur in (0..=30u16).rev() {
        let un = |(k, charge): (u32, SousVoile)| {
            let pos = BREST.offset([k as f32 * 8.0, 6.0]);
            PlateformeVue { numero: 40 + k, pos, hauteur: hauteur * 7, charge, cap: 0 }
        };
        avec = montrer(b, (0..).zip(charges).map(un).collect());
        assert!(avec > personne, "à {} m : {avec} traits, {personne} sans eux", f32::from(hauteur) * 0.7);
        hauteurs.push(b.monde().resource::<Extrapolees>().hauteur(41).unwrap());
    }
    assert!(hauteurs[0] >= 21.0 && hauteurs.is_sorted_by(|x, y| x >= y), "la descente est continue : {hauteurs:?}");
    b.dessiner(2, quand);
    assert!(montrer(b, vec![]) < avec, "au sol, le serveur les dit autrement");
}

#[test]
fn une_partie_dans_brest() {
    let Some(tiles) = brest::publication() else { return };
    dans_un_fil(move || {
        let donnees = brest::Donnees::servir(tiles);
        crate::reseau::tests::servir_depuis(&donnees.url);
        let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
        b.accueillir_avec(brest::PUBLICATION, &catalogue(), &avec_modeles());
        b.dessiner(2, "écran de chargement");
        // Comme pour un joueur : l'écran de chargement attend tout ce qu'il annonce, puis le jeu s'ouvre.
        b.attendre("chargement", |m| m.resource::<ChargementRes>().0.ferme);
        assert_eq!(b.monde().resource::<DonneesRes>().0.erreur, None);
        let terrain = b.monde().resource::<Terrain>();
        assert!(terrain.bati(BREST.tile).is_some_and(|b| b.bats.len() > 1000), "les bâtiments du centre de Brest");
        assert!(terrain.altitude(BREST).is_some_and(|z| (1.0..100.0).contains(&z)), "{:?}", terrain.altitude(BREST));

        b.etat(1002, &groupe());
        b.envoyer(&zombies(1002));
        quartier(&b, BREST);
        b.envoyer(&ServerMessage::Meteo { tick: 1002, meteo: MeteoLocale { nuages: 60, ..MeteoLocale::CALME } });
        b.regarder(BREST, 0.5, "au départ");
        b.attendre("matières des bâtiments", |m| m.resource::<Terrain>().mats_detail().is_some());
        b.attendre("lieux à occuper", |m| {
            let sert = |b: &Bati, i| b.lieu(i).is_some() && !b.est_mairie(i);
            let bati = m.resource::<Terrain>().bati(BREST.tile);
            bati.is_some_and(|b| (0..b.bats.len() as u32).any(|i| sert(b, i))) && m.resource::<Pavillons>().nombre() > 1
        });
        b.regarder(BREST, 0.03, "au ras du sol");
        sous_leurs_modeles(&mut b);
        sous_voile(&mut b);
        let voisine = Pos { tile: TileId { ix: 147, iy: 6836 }, local: [0.0; 2] };
        b.regarder(voisine, 0.03, "au ras du sol, à côté");

        // Un groupe choisi, un clic droit sur le sol : il y va.
        b.regarder(BREST, 0.5, "avant l'ordre");
        b.ordres();
        b.app.world_mut().write_message(Choisir { unites: BTreeSet::from([1, 2, 4]), oublier_edifice: true });
        b.clic(MouseButton::Right, ECRAN / 2.0 + Vec2::new(0.0, 80.0), "ordre");
        let ordres = b.ordres();
        let donne = |m: &ClientMessage| matches!(m, ClientMessage::Ordre { unites, .. } if unites == &[1, 2, 4]);
        assert!(ordres.iter().any(donne), "{ordres:?}");

        for (echelle, quand) in [(4.0, "de haut"), (60.0, "sur la carte"), (1500.0, "le pays"), (12_000.0, "le globe")]
        {
            b.regarder(BREST, echelle, quand);
        }
        b.regarder(BREST, 0.5, "de retour");
        assert_eq!(b.monde().resource::<StateRes>().0.invalid, 0, "messages du serveur refusés");
        assert_eq!(donnees.absents(), Vec::<String>::new(), "fichiers demandés que la publication n'a pas");
    });
}

/// Le combat du banc du serveur dans Brest, tel qu'un joueur l'a reçu, sur ses vraies tiles : le client qui l'a rejoint, le
/// serveur de ses données, et la suite des messages.
fn combat(tiles: PathBuf, mut messages: Vec<Vec<u8>>) -> (Banc, brest::Donnees, Vec<Vec<u8>>) {
    let donnees = brest::Donnees::servir(tiles);
    crate::reseau::tests::servir_depuis(&donnees.url);
    let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
    let suite = messages.split_off(1);
    let mut accueil = ServerMessage::decode(&messages[0]).unwrap();
    let ServerMessage::Welcome { depart, .. } = &mut accueil else { panic!("{accueil:?}") };
    depart.publication = brest::PUBLICATION.into();
    b.envoyer(&accueil);
    b.accueilli();
    b.attendre("chargement", |m| m.resource::<ChargementRes>().0.ferme);
    (b, donnees, suite)
}

/// Où sont les troupes.
fn troupes(b: &Banc) -> Pos {
    b.monde().resource::<StateRes>().0.unites.first().map_or(BREST, |u| u.pos)
}

/// Zombies en chasse, tirs, incendies, chantiers. La caméra suit les troupes, du ras du sol à la carte.
#[test]
fn un_combat_dans_brest_se_rejoue() {
    let (Some(tiles), Some(messages)) = (brest::publication(), partie::messages("combat")) else { return };
    dans_un_fil(move || {
        let (mut b, donnees, messages) = combat(tiles, messages);
        let (mut zombies, mut tirs) = (0, 0);
        for (k, lot) in messages.chunks(messages.len().div_ceil(12)).enumerate() {
            let quand = format!("combat, {k} sur 12");
            b.derouler(lot.iter().cloned(), &quand);
            let etat = &b.monde().resource::<StateRes>().0;
            (zombies, tirs) = (zombies.max(etat.zombies.estimes.len()), tirs + etat.tirs.len());
            println!("{quand} : {} unités, {} zombies", etat.unites.len(), etat.zombies.estimes.len());
            let ou = troupes(&b);
            b.regarder(ou, [0.03, 0.2, 1.0, 8.0][k % 4], &quand);
        }
        assert!(zombies > 100 && tirs > 0, "{zombies} zombies, {tirs} tirs");
        b.images(10, "le combat fini");
        let refaits = scene::refaits(&b);
        assert!(refaits.is_empty(), "préparés de nouveau à chaque image : {refaits:?}");
        assert_eq!(donnees.absents(), Vec::<String>::new(), "fichiers demandés que la publication n'a pas");
    });
}

/// La caméra de combat : une touche, et le combat de Brest se filme plan après plan, sans l'interface ; Échap rend la main.
#[test]
fn le_combat_de_brest_se_filme() {
    let (Some(tiles), Some(messages)) = (brest::publication(), partie::messages("combat")) else { return };
    dans_un_fil(move || {
        let (mut b, _donnees, messages) = combat(tiles, messages);
        let plan = |b: &Banc| b.monde().resource::<Realisateur>().plan();
        let touche = b.monde().resource::<Touches>().de(Action::CameraDeCombat)[0].unwrap();
        let mut plans = Vec::new();
        for (k, lot) in messages.chunks(messages.len().div_ceil(24)).enumerate() {
            let quand = format!("combat filmé, {k} sur 24");
            b.derouler(lot.iter().cloned(), &quand);
            if plan(&b).is_none() {
                b.touche(touche, &quand);
            }
            let Some(filme) = plan(&b) else { continue };
            assert!(b.monde().resource::<Cinema>().actif, "{quand} : l'interface reste");
            let v = b.monde().resource::<VueRes>().0.as_ref().unwrap();
            assert!(v.distance(ECRAN.y) < 400.0, "{quand} : la caméra est restée au loin");
            b.dessiner(1, &quand);
            assert!(!b.monde().resource::<Calques>().montre(Couche::Cercles), "{quand} : les anneaux restent");
            if plans.last() != Some(&filme) {
                println!("{quand} : {}", filme.2);
                plans.push(filme);
            }
        }
        // De près et sur quelqu'un, le plus souvent.
        let pres = plans.iter().filter(|p| p.1).count();
        assert!(plans.len() >= 4 && 2 * pres >= plans.len(), "le combat ne se filme pas : {plans:?}");
        if plan(&b).is_some() {
            b.touche(KeyCode::Escape, "la main rendue");
            b.images(2, "la main rendue");
        }
        assert!(plan(&b).is_none() && !b.monde().resource::<Cinema>().actif && !b.menu_ouvert());
    });
}

/// Le banc du client : le même combat, vu de quatre hauteurs, à 60 images par seconde, chacune dessinée. Le bilan va au
/// bout du fichier `LBDF_BANC`.
#[test]
#[ignore = "à la demande : workflow banc"]
fn le_combat_dans_brest_se_mesure() {
    const PAR_ETAT: u32 = 6;
    let (Some(tiles), Some(messages)) = (brest::publication(), partie::messages("combat")) else { return };
    dans_un_fil(move || {
        chrono::allumer();
        let (mut b, _donnees, messages) = combat(tiles, messages);
        b.app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(1) / 60));
        let toile = b.toile();
        let vues = [("Au ras du sol", 0.03), ("Dans la rue", 0.2), ("Le quartier", 1.0), ("La carte", 8.0)];
        for ((nom, echelle), lot) in vues.into_iter().zip(messages.chunks(messages.len().div_ceil(vues.len()))) {
            // Le début du lot mène les troupes où il les montre ; le reste se mesure.
            let (debut, reste) = lot.split_at(lot.len() / 4);
            b.derouler(debut.iter().cloned(), nom);
            let ou = troupes(&b);
            b.regarder(ou, echelle, nom);
            b.peindre(&toile);
            b.images(10, nom);
            chrono::vider();
            b.durees.clear();
            b.derouler_a(PAR_ETAT, reste.iter().cloned(), nom);
            let etat = &b.monde().resource::<StateRes>().0;
            let titre = format!("{nom} ({} unités, {} zombies)", etat.unites.len(), etat.zombies.estimes.len());
            let bilan = format!("{}\n{}", chrono::bilan(&titre, &b.durees), scene::bilan(&b));
            println!("{bilan}");
            if let Some(f) = std::env::var_os("LBDF_BANC") {
                let mut f = std::fs::OpenOptions::new().create(true).append(true).open(f).unwrap();
                std::io::Write::write_all(&mut f, format!("{bilan}\n").as_bytes()).unwrap();
            }
        }
    });
}

/// Fait `quoi` du menu, puis de la partie, une fois leurs planifications montées.
fn mondes_montes(quoi: impl Fn(&str, &World)) {
    let mondes = [("Menu", Lancement::Menu { ouverture: true, message: None }), ("Partie", Lancement::Direct)];
    for (titre, lancement) in mondes {
        let mut b = Banc::new(Mode::Jeu, lancement, |_| {});
        b.images(5, titre);
        quoi(titre, b.monde());
    }
}

/// Ce qui se lit de l'état reçu et de la vue ne dépend pas du hasard des threads. L'éditeur le vérifie dans le sien.
#[test]
fn rien_ne_se_dispute_l_etat_recu_ni_la_vue() {
    dans_un_fil(|| mondes_montes(ordre::verifier));
}

/// Les systèmes que rien n'ordonne, au menu et en partie. Le relevé va au bout du fichier `LBDF_ORDRE`.
#[test]
#[ignore = "à la demande : workflow banc"]
fn les_systemes_sans_ordre_se_relevent() {
    dans_un_fil(|| {
        mondes_montes(|titre, monde| {
            let bilan = ordre::bilan(titre, monde);
            println!("{bilan}");
            if let Some(f) = std::env::var_os("LBDF_ORDRE") {
                let mut f = std::fs::OpenOptions::new().create(true).append(true).open(f).unwrap();
                std::io::Write::write_all(&mut f, format!("{bilan}\n").as_bytes()).unwrap();
            }
        });
    });
}
