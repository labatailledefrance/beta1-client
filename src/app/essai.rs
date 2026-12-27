//! L'application entière, sans fenêtre ni carte graphique : ce que rustc ne voit pas (deux systèmes
//! qui se disputent une donnée, une ressource jamais posée, un shader refusé, un pipeline dont les liaisons ne
//! correspondent pas) arrête un essai au lieu d'arrêter le jeu du joueur.
//!
//! wgpu a un périphérique qui ne dessine rien (`NOOP`) mais vérifie tout ce qu'on lui demande, shaders compris. Les
//! caméras visent la fenêtre, qui n'a ici pas de surface : Bevy ne les dessine alors pas. [`Banc::dessiner`] leur donne
//! une image à la place, le temps de quelques images.
//!
//! La partie se joue deux fois : sans aucun serveur de données, sur un monde vide, et dans Brest ([`brest`]).

mod brest;

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use bevy::camera::RenderTarget;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::MouseButtonInput;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_resource::{CachedPipelineState, PipelineCache};
use bevy::render::renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue};
use bevy::render::settings::RenderCreation;
use bevy::render::{RenderApp, RenderPlugin};
use bevy::time::TimeUpdateStrategy;
use bevy::window::PrimaryWindow;
use bevy::winit::WinitPlugin;

use beta1_common::catalogue::{Catalogue, Contenu};
use beta1_common::protocol::{
    BATIE, BATIMENT_EFFONDRE, BATIMENT_EN_FEU, ClientMessage, ConstructionVue, ConstructionsTile, Correction,
    DegatsTile, Depart, Ecarts, FeuTile, INTACTE, MeteoLocale, Plages, Pose, ServerMessage, UniteVue, vitesse_etat,
};

use super::*;
use crate::commandement::tests::{BREST, avec_navires, n, u};
use crate::editeur::document::{Document, SCENARIO_VIDE};
use crate::options::{Action, Touches};
use crate::selection::tests::nh90;
use crate::state::sans_feu;

/// Images attendues au plus, de 10 ms chacune, pour qu'un pipeline soit fait.
const PATIENCE: u32 = 1000;
/// Attente au plus des données que le client demande et prépare en tâches de fond.
const PATIENCE_DONNEES: Duration = Duration::from_secs(300);
/// Pile du fil d'un essai (octets) : celle d'un essai ordinaire, de 2 Mio, est le quart de celle du jeu.
const PILE: usize = 32 << 20;
/// Temps d'une image.
const IMAGE: Duration = Duration::from_millis(50);
/// La fenêtre pour laquelle l'interface est faite.
const ECRAN: Vec2 = Vec2::new(1920.0, 1080.0);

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
struct Banc {
    app: App,
    serveur: Sender<NetEvent>,
    recus: Receiver<Vec<u8>>,
}

impl Banc {
    /// Le client tel que le jeu l'assemble, à ceci près : ni fenêtre du système, ni fil de rendu à part (son monde se lit
    /// entre deux images), pipelines faits dans l'image qui les demande, et une connexion que tient l'essai.
    fn new(mode: Mode, lancement: Lancement, ajouter: impl FnOnce(&mut App)) -> Banc {
        let moteur = moteur(mode)
            .set(RenderPlugin { render_creation: peripherique(), synchronous_pipeline_compilation: true, ..default() })
            .disable::<WinitPlugin>()
            .disable::<PipelinedRenderingPlugin>();
        let mut app = assembler(mode, lancement, moteur);
        ajouter(&mut app);
        let (connexion, serveur, recus) = Connection::d_essai();
        app.insert_non_send(connexion);
        app.insert_resource(TimeUpdateStrategy::ManualDuration(IMAGE));
        app.finish();
        app.cleanup();
        let mut banc = Banc { app, serveur, recus };
        banc.fenetre().resolution.set(ECRAN.x, ECRAN.y);
        banc
    }

    fn fenetre(&mut self) -> Mut<'_, Window> {
        let mut q = self.app.world_mut().query_filtered::<&mut Window, With<PrimaryWindow>>();
        q.single_mut(self.app.world_mut()).unwrap()
    }

    fn entite_fenetre(&mut self) -> Entity {
        let mut q = self.app.world_mut().query_filtered::<Entity, With<PrimaryWindow>>();
        q.single(self.app.world()).unwrap()
    }

    /// Fait passer `n` images ; `quand` dit où on en est, si le client s'arrête.
    fn images(&mut self, n: u32, quand: &str) {
        for k in 0..n {
            self.app.update();
            assert!(self.app.should_exit().is_none(), "{quand} : le client s'est arrêté à l'image {k}");
        }
    }

    fn monde(&self) -> &World {
        self.app.world()
    }

    /// Fait passer des images, au rythme du réseau et des tâches de fond, jusqu'à ce que `si`.
    fn attendre(&mut self, quand: &str, si: impl Fn(&World) -> bool) {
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
    fn regarder(&mut self, centre: Pos, echelle: f32, quand: &str) {
        self.app.world_mut().resource_mut::<VueRes>().0.as_mut().unwrap().aller(centre, echelle);
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(20));
            self.images(1, quand);
        }
        self.dessiner(3, quand);
    }

    /// Fait dessiner `n` images par toutes les caméras de la fenêtre, puis lit ce que les pipelines ont donné.
    fn dessiner(&mut self, n: u32, quand: &str) {
        // Le format auquel Bevy ramène celui de toute fenêtre, et qu'egui attend.
        let toile = Image::new_target_texture(ECRAN.x as u32, ECRAN.y as u32, TextureFormat::Rgba8UnormSrgb, None);
        let toile = self.app.world_mut().resource_mut::<Assets<Image>>().add(toile);
        for k in 0..n {
            // À chaque image : une caméra posée entre-temps vise la fenêtre.
            self.viser(|c| matches!(c, RenderTarget::Window(_)), &RenderTarget::Image(toile.clone().into()));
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

    /// Le serveur envoie `m`.
    fn envoyer(&self, m: &ServerMessage) {
        self.serveur.send(NetEvent::Message(m.encode())).unwrap();
    }

    /// Presse la touche `k`, puis la relâche.
    fn touche(&mut self, k: KeyCode, quand: &str) {
        let window = self.entite_fenetre();
        for state in [ButtonState::Pressed, ButtonState::Released] {
            self.app.world_mut().write_message(KeyboardInput {
                key_code: k,
                logical_key: Key::Unidentified(bevy::input::keyboard::NativeKey::Unidentified),
                state,
                text: None,
                repeat: false,
                window,
            });
            self.images(1, &format!("{quand}, touche {k:?}"));
        }
    }

    /// Échap jusqu'à ce que le menu du jeu s'ouvre (il annule d'abord ce qui est en cours), puis le referme.
    fn menu(&mut self, quand: &str) {
        let ouvert = |b: &Banc| b.app.world().resource::<Touches>().bloque;
        for _ in 0..8 {
            if ouvert(self) {
                break;
            }
            self.touche(KeyCode::Escape, quand);
        }
        assert!(ouvert(self), "{quand} : Échap n'ouvre pas le menu");
        self.dessiner(2, &format!("{quand}, menu ouvert"));
        self.touche(KeyCode::Escape, quand);
        assert!(!ouvert(self), "{quand} : Échap ne ferme pas le menu");
    }

    /// Mène le curseur en `ou` (pixels), puis clique.
    fn clic(&mut self, bouton: MouseButton, ou: Vec2, quand: &str) {
        self.fenetre().set_cursor_position(Some(ou));
        self.images(2, &format!("{quand}, curseur en {ou}"));
        let window = self.entite_fenetre();
        for state in [ButtonState::Pressed, ButtonState::Released] {
            self.app.world_mut().write_message(MouseButtonInput { button: bouton, state, window });
            self.images(1, &format!("{quand}, clic {bouton:?} en {ou}"));
        }
    }

    /// Ce que le client a envoyé depuis le dernier appel.
    fn ordres(&self) -> Vec<ClientMessage> {
        self.recus.try_iter().map(|o| ClientMessage::decode(&o).unwrap()).collect()
    }

    /// Le serveur accepte le client et lui décrit la partie, sur la publication de tiles `publication`.
    fn accueillir(&mut self, publication: &str) {
        self.envoyer(&ServerMessage::Welcome {
            tick: 1000,
            heure: 1_796_040_000_000,
            vitesse: 1,
            camera: BREST,
            depart: Depart { publication: publication.into(), densite: 0.5, zones: 1, sans_zombie: Vec::new() },
            catalogue: catalogue().octets().to_vec(),
            affichage: crate::batiments::tests::affichage().octets().to_vec(),
        });
        self.images(3, "accueil du serveur");
        assert_eq!(self.app.world().resource::<StateRes>().0.status, ConnectionStatus::Connected);
        assert!(self.app.world().resource::<StateRes>().0.catalogue.is_some(), "catalogue refusé");
    }

    /// Le jeu s'ouvre sur un monde sans relief ni carte : les données nationales, qu'aucun serveur ne donne, passent pour
    /// chargées.
    fn ouvrir(&mut self) {
        self.accueillir("abcd");
        // Les polices de la publication n'arrivent pas : celle de Bevy les remplace toutes.
        self.app.insert_resource(Police(Handle::default())).insert_resource(Polices {
            texte: Handle::default(),
            titre: Handle::default(),
            dyslexie: Handle::default(),
            dyslexie_absente: true,
        });
        self.app.world_mut().resource_mut::<OuvertureRes>().fini = true;
        self.app.world_mut().resource_mut::<ChargementRes>().0.ferme = true;
        let monde = self.app.world_mut();
        let mut q = monde.query_filtered::<Entity, Or<(With<Ecran>, With<Ouverture>)>>();
        for e in q.iter(monde).collect::<Vec<_>>() {
            monde.entity_mut(e).despawn();
        }
        self.images(3, "ouverture du jeu");
    }

    /// Un état du serveur : `unites` à terre, un hélicoptère, deux navires, une centaine de zombies.
    fn etat(&self, tick: u64, unites: &[UniteVue]) {
        self.envoyer(&ServerMessage::State { tick, joueurs: 3, cadence: 100 });
        self.envoyer(&ServerMessage::Unites {
            tick,
            unites: Ecarts::entiers(unites),
            aeronefs: Ecarts::entiers(&[nh90(20, [60.0, 40.0], beta1_common::protocol::PhaseVol::Pose)]),
            navires: Ecarts::entiers(&[n(30, 0, 900.0), n(31, 1, 1200.0)]),
            trains: Ecarts::default(),
            tirs: vec![],
            explosions: vec![],
            munitions: vec![],
            plateformes: vec![],
            batiments: None,
        });
    }
}

/// Le catalogue du serveur : des unités, un hélicoptère, des navires et des constructions.
fn catalogue() -> Catalogue {
    let constructions = crate::constructions::tests::types();
    Catalogue::new(Contenu { constructions, ..avec_navires().contenu().clone() }).unwrap()
}

/// Fait `essai` dans un fil à la pile du jeu, et rend son échec tel quel.
fn dans_un_fil(essai: impl FnOnce() + Send + 'static) {
    let fil = std::thread::Builder::new().stack_size(PILE).spawn(essai).unwrap();
    if let Err(echec) = fil.join() {
        std::panic::resume_unwind(echec);
    }
}

/// Les unités d'un groupe et ses véhicules, devant Brest.
fn groupe() -> Vec<UniteVue> {
    (0..6u16).map(|k| u(u32::from(k) + 1, k, [f32::from(k) * 12.0, 0.0])).collect()
}

/// Une centaine de zombies en grille, qui marchent vers l'est.
fn zombies(tick: u64) -> ServerMessage {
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
    });
}

#[test]
fn une_partie_tourne_et_toutes_ses_touches_repondent() {
    dans_un_fil(|| {
        let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
        b.images(5, "avant l'accueil");
        b.dessiner(2, "écran de chargement");
        b.ouvrir();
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
                    b.app.world_mut().write_message(Choisir { unites, oublier_batiment: true });
                    b.touche(k, quand);
                    b.images(2, quand);
                    // Le mode cinéma cache l'interface : une autre pression la rend.
                    if a == Action::Cinema {
                        b.touche(k, quand);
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
fn quartier(b: &Banc, centre: Pos) {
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

#[test]
fn une_partie_dans_brest() {
    let Some(tiles) = brest::publication() else { return };
    dans_un_fil(move || {
        let donnees = brest::Donnees::servir(tiles);
        crate::reseau::tests::servir_depuis(&donnees.url);
        let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
        b.accueillir(brest::PUBLICATION);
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
        b.regarder(BREST, 0.03, "au ras du sol");
        let voisine = Pos { tile: TileId { ix: 147, iy: 6836 }, local: [0.0; 2] };
        b.regarder(voisine, 0.03, "au ras du sol, à côté");

        // Un groupe choisi, un clic droit sur le sol : il y va.
        b.regarder(BREST, 0.5, "avant l'ordre");
        b.ordres();
        b.app.world_mut().write_message(Choisir { unites: BTreeSet::from([1, 2, 3]), oublier_batiment: true });
        b.clic(MouseButton::Right, ECRAN / 2.0 + Vec2::new(0.0, 80.0), "ordre");
        let ordres = b.ordres();
        let donne = |m: &ClientMessage| matches!(m, ClientMessage::Ordre { unites, .. } if unites == &[1, 2, 3]);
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

#[test]
fn l_editeur_tourne() {
    dans_un_fil(|| {
        let chemin = std::env::temp_dir().join(format!("lbdf-essai-{}", std::process::id())).join("scenario.toml");
        let doc = Document::lire(SCENARIO_VIDE).unwrap();
        let mut b = Banc::new(Mode::Editeur, Lancement::Direct, |app| {
            crate::editeur::ajouter(app, chemin, String::new(), doc);
        });
        b.images(5, "éditeur, avant l'accueil");
        b.ouvrir();
        b.images(10, "éditeur");
        b.dessiner(5, "éditeur");
        b.clic(MouseButton::Left, ECRAN / 2.0, "éditeur");
        b.clic(MouseButton::Right, ECRAN / 2.0, "éditeur");
    });
}
