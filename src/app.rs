//! Application Bevy du navigateur : vue de dessus des zombies proches (grille
//! des tiles de 1 km), ligne d'état du serveur et ligne d'état des données,
//! dans la police de l'interface chargée depuis la publication d'assets.
//!
//! Commandes : flèches ou ZQSD pour se déplacer, glisser à la souris, molette
//! pour l'échelle, liste ou touches 1 à 6 pour changer de territoire. Unités :
//! clic pour en choisir une, Maj + clic pour ajouter, Maj + glisser pour un
//! rectangle ; clic droit pour y envoyer la sélection, T pour qu'elle tienne.

use std::collections::BTreeMap;

use bevy::asset::{AssetMetaCheck, RenderAssetUsages};
use bevy::image::ImageSampler;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{CASES_DENSITE, TICKS_PER_SECOND};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use bevy::text::{FontSize, FontSmoothing};
use bevy::ui::RelativeCursorPosition;
use bevy::window::WindowPlugin;

use crate::carte;
use crate::densite;
use crate::donnees::{self, EtatDonnees, Publications};
use crate::population::Population;
use crate::selection::{Selection, Textes};
use crate::state::{ClientState, ConnectionStatus, DUREE_TIRS, hello, ordre};
use crate::territoires::{self, Territoire};
use crate::vue::Vue;
use crate::web::{Connection, NetEvent, Reponse, Requetes, server_url};

#[derive(Resource, Default)]
struct StateRes(ClientState);

#[derive(Resource, Default)]
struct DonneesRes(EtatDonnees);

/// Caméra, une fois la position de départ reçue du serveur.
#[derive(Resource, Default)]
struct VueRes(Option<Vue>);

/// Couche de densité : image et sprite de chaque tile reçue.
#[derive(Resource, Default)]
struct Couches {
    tiles: BTreeMap<TileId, (Entity, Handle<Image>)>,
    /// (version des densités, centre, rayon masqué) de la dernière peinture.
    peinte: Option<(u64, Pos, f32)>,
}

/// Population de toutes les tiles : une image par zone de projection.
#[derive(Resource, Default)]
struct CouchesPopulation {
    population: Option<Population>,
    zones: BTreeMap<u8, (Entity, Handle<Image>)>,
    /// (version des comptes, version des densités) de la dernière peinture.
    peinte: Option<(u64, u64)>,
}

/// Densités gardées jusqu'à cette distance de la caméra (m).
const OUBLI_DENSITES: f32 = 12_000.0;

/// Vitesse de déplacement au clavier (pixels par seconde).
const VITESSE_CLAVIER: f32 = 600.0;
/// Rayon affiché d'un zombie : au moins 0,4 m, au moins 1 pixel.
const RAYON_ZOMBIE: f32 = 0.4;
const PIXELS_ZOMBIE: f32 = 1.0;
/// Au-delà de cette échelle (m par pixel), plus de zombies individuels : la densité partout.
const ECHELLE_FOULE: f32 = 5.0;

/// Police de l'interface, une fois sa publication connue.
#[derive(Resource)]
struct Police(Handle<Font>);

/// Requêtes HTTP en cours.
#[derive(Clone, Copy)]
enum Requete {
    Publications,
    ManifesteTiles,
    ManifesteAssets,
    Index,
    /// Index d'un paquet de la carte (niveau, bx, by).
    PaquetCarte(u32, i32, i32),
    /// Tuile de la carte (niveau, x, y).
    TuileCarte(u32, i32, i32),
}

/// Index d'un paquet de la carte : demandé, absent, ou (x, y) → (décalage, taille).
enum IndexPaquet {
    Demande,
    Absent,
    Pret(BTreeMap<(i32, i32), (u64, u64)>),
}

/// Carte de fond : paquets connus, tuiles en cache (une image et un sprite chacune).
#[derive(Resource, Default)]
struct CarteRes {
    /// Paquets qui existent (depuis l'index national) ; `None` tant qu'il n'est pas lu.
    existants: Option<std::collections::BTreeSet<(u32, i32, i32)>>,
    paquets: BTreeMap<(u32, i32, i32), IndexPaquet>,
    tuiles: carte::Cache<(Entity, Handle<Image>)>,
    en_cours: std::collections::BTreeSet<carte::Cle>,
    absentes: std::collections::BTreeSet<carte::Cle>,
    /// Réponses reçues, traitées par `carte_recevoir`.
    recues: Vec<(Requete, Reponse)>,
}

/// Tuiles de la carte gardées (≈ 250 ko de mémoire graphique chacune).
const TUILES_MAX: usize = 300;
/// Requêtes de la carte en vol au plus.
const EN_VOL_MAX: usize = 24;

/// Unités sélectionnées, textes du catalogue, rectangle de sélection en cours.
#[derive(Resource, Default)]
struct SelectionRes {
    selection: Selection,
    textes: Option<Textes>,
    rectangle: Option<(Pos, Pos)>,
}

/// Rayon de clic sur une unité (pixels).
const PIXELS_CLIC: f32 = 10.0;
/// Rayon affiché d'une unité : au moins 0,5 m, au moins 3 pixels.
const RAYON_UNITE: f32 = 0.5;
const PIXELS_UNITE: f32 = 3.0;

#[derive(Component)]
struct StatusLine;

#[derive(Component)]
struct SelectionLine;

#[derive(Component)]
struct DataLine;

/// Bouton d'un territoire de la liste.
#[derive(Component)]
struct BoutonTerritoire(Territoire);

/// Fond des boutons de territoire : courant, autre.
const FOND_COURANT: Color = Color::srgba(0.35, 0.16, 0.1, 0.9);
const FOND_AUTRE: Color = Color::srgba(0.1, 0.11, 0.1, 0.75);

/// Lance l'application dans le canvas `#jeu` de la page.
pub fn run() {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title: "La Bataille de France".into(),
                    canvas: Some("#jeu".into()),
                    fit_canvas_to_parent: true,
                    ..default()
                }),
                ..default()
            })
            // Racine web « assets/ » (défaut) : /assets/<id>/… est la
            // publication d'assets du serveur de données. Pas de fichiers .meta.
            .set(AssetPlugin { meta_check: AssetMetaCheck::Never, ..default() }),
    )
    .init_resource::<StateRes>()
    .init_resource::<DonneesRes>()
    .init_resource::<VueRes>()
    .init_resource::<Couches>()
    .init_resource::<CouchesPopulation>()
    .init_resource::<CarteRes>()
    .init_resource::<SelectionRes>()
    .insert_resource(ClearColor(Color::srgb(0.07, 0.08, 0.07)))
    .add_systems(Startup, setup)
    .add_systems(
        Update,
        (
            (poll_network, update_status_line).chain(),
            (poll_requetes, update_data_line).chain(),
            apply_font,
            (
                camera_de_depart,
                commandes,
                souris_unites,
                ligne_selection,
                envoyer_vue,
                placer_camera,
                peindre_densites,
                peindre_population,
                carte_demander,
                carte_recevoir,
                liste_territoires,
                choisir_territoire,
                placer_densites,
                dessiner,
            )
                .chain()
                .after(poll_network)
                .after(poll_requetes),
        ),
    );
    match Connection::open(&server_url(), hello()) {
        Ok(c) => {
            app.insert_non_send(c);
        }
        Err(e) => error!("WebSocket : {e:?}"),
    }
    let requetes = Requetes::<Requete>::new();
    requetes.get(Requete::Publications, donnees::URL_PUBLICATIONS);
    app.insert_non_send(requetes);
    app.run();
}

fn setup(mut commands: Commands) {
    commands.spawn(Camera2d);
    commands.spawn((
        StatusLine,
        Text::new(""),
        Node { position_type: PositionType::Absolute, top: px(12), left: px(12), ..default() },
    ));
    commands.spawn((
        DataLine,
        Text::new(""),
        Node { position_type: PositionType::Absolute, top: px(36), left: px(12), ..default() },
    ));
    commands.spawn((
        SelectionLine,
        Text::new(""),
        Node { position_type: PositionType::Absolute, bottom: px(12), left: px(12), ..default() },
    ));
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

fn update_status_line(state: Res<StateRes>, mut lines: Query<&mut Text, With<StatusLine>>) {
    if state.is_changed() {
        for mut t in &mut lines {
            t.0 = state.0.status_line();
        }
    }
}

fn poll_requetes(
    mut commands: Commands,
    requetes: NonSend<Requetes<Requete>>,
    assets: Res<AssetServer>,
    mut etat: ResMut<DonneesRes>,
    mut carte_res: ResMut<CarteRes>,
) {
    for (cle, r) in requetes.drain() {
        // Carte : traitée à part (une tuile absente n'est pas une erreur des données).
        if let Requete::PaquetCarte(n, x, y) | Requete::TuileCarte(n, x, y) = cle {
            match r {
                Ok(rep) => carte_res.recues.push((cle, rep)),
                Err(e) => {
                    debug!("carte ({n}, {x}, {y}) : {e}");
                    if let Requete::PaquetCarte(..) = cle {
                        carte_res.paquets.insert((n, x, y), IndexPaquet::Absent);
                    } else {
                        carte_res.en_cours.remove(&(n, x, y));
                        carte_res.absentes.insert((n, x, y));
                    }
                }
            }
            continue;
        }
        let octets = match r {
            Ok(t) => t.octets,
            Err(e) => {
                warn!("données : {e}");
                etat.0.erreur = Some(e);
                continue;
            }
        };
        if let Requete::Index = cle {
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
        let texte = String::from_utf8_lossy(&octets);
        match cle {
            Requete::Publications => match Publications::lire(&texte) {
                Ok(p) => {
                    requetes.get(Requete::ManifesteTiles, &p.url_tiles("MANIFESTE"));
                    requetes.get(Requete::ManifesteAssets, &p.url_assets("MANIFESTE"));
                    commands.insert_resource(Police(assets.load(p.chemin_asset(donnees::POLICE))));
                    info!("publications : {} et {}", p.tiles, p.assets);
                    etat.0.publications = Some(p);
                }
                Err(e) => etat.0.erreur = Some(e),
            },
            Requete::ManifesteTiles => {
                etat.0.departements = Some(donnees::departements(&texte));
                etat.0.carte = donnees::a_une_carte(&texte);
                match (donnees::empreinte_index(&texte), &etat.0.publications) {
                    (Some(e), Some(p)) => {
                        requetes.get(Requete::Index, &p.url_tiles("index.bin"));
                        etat.0.empreinte_index = Some(e.to_owned());
                    }
                    _ => etat.0.erreur = Some("publication sans index national".to_owned()),
                }
            }
            Requete::ManifesteAssets => etat.0.fichiers = Some(donnees::fichiers(&texte)),
            Requete::Index | Requete::PaquetCarte(..) | Requete::TuileCarte(..) => {}
        }
    }
}

fn update_data_line(etat: Res<DonneesRes>, mut lines: Query<&mut Text, With<DataLine>>) {
    if etat.is_changed() {
        for mut t in &mut lines {
            t.0 = etat.0.ligne();
        }
    }
}

/// Police matricielle chargée : appliquée à tout le texte, sans lissage (un
/// pixel de la police = un pixel de l'écran à 16 px).
fn apply_font(
    police: Option<Res<Police>>,
    assets: Res<AssetServer>,
    mut textes: Query<&mut TextFont>,
    mut faite: Local<bool>,
) {
    let Some(police) = police else { return };
    if !assets.is_loaded(&police.0) {
        return;
    }
    // Une fois la police posée, seulement les textes apparus depuis (liste des territoires).
    for mut f in &mut textes {
        if *faite && !f.is_added() {
            continue;
        }
        *f = TextFont::from_font_size(FontSize::Px(16.0)).with_font(police.0.clone());
        f.font_smoothing = FontSmoothing::None;
    }
    *faite = true;
}

/// Crée la caméra à la position donnée par le serveur au handshake.
fn camera_de_depart(state: Res<StateRes>, mut vue: ResMut<VueRes>) {
    if vue.0.is_none()
        && let Some(c) = state.0.camera
    {
        vue.0 = Some(Vue::new(c));
    }
}

/// Clavier, glisser à la souris, molette.
fn commandes(
    mut vue: ResMut<VueRes>,
    clavier: Res<ButtonInput<KeyCode>>,
    boutons: Res<ButtonInput<MouseButton>>,
    mouvement: Res<AccumulatedMouseMotion>,
    molette: Res<AccumulatedMouseScroll>,
    temps: Res<Time>,
) {
    let Some(v) = &mut vue.0 else { return };
    let mut d = Vec2::ZERO;
    for (touches, dir) in [
        ([KeyCode::ArrowLeft, KeyCode::KeyA], Vec2::NEG_X),
        ([KeyCode::ArrowRight, KeyCode::KeyD], Vec2::X),
        ([KeyCode::ArrowUp, KeyCode::KeyW], Vec2::Y),
        ([KeyCode::ArrowDown, KeyCode::KeyS], Vec2::NEG_Y),
    ] {
        // KeyCode suit la position physique : W, A, S, D sont Z, Q, S, D sur un clavier AZERTY.
        if clavier.any_pressed(touches) {
            d += dir;
        }
    }
    d *= VITESSE_CLAVIER * temps.delta_secs();
    // Maj + glisser : rectangle de sélection, pas de déplacement.
    let maj = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if boutons.pressed(MouseButton::Left) && !maj {
        // Écran : y vers le bas ; monde : y vers le nord.
        d += Vec2::new(-mouvement.delta.x, mouvement.delta.y);
    }
    if d != Vec2::ZERO {
        v.deplacer([d.x, d.y]);
    }
    if molette.delta.y != 0.0 {
        v.zoomer(1.15f32.powf(-molette.delta.y.signum()));
    }
    v.recaler();
}

/// Clic gauche bref : choisir ; Maj + glisser : rectangle ; clic droit : y aller ; T : tenir.
#[allow(clippy::too_many_arguments)]
fn souris_unites(
    connection: Option<NonSend<Connection>>,
    vue: Res<VueRes>,
    state: Res<StateRes>,
    fenetres: Query<&Window>,
    clavier: Res<ButtonInput<KeyCode>>,
    boutons: Res<ButtonInput<MouseButton>>,
    mut sel: ResMut<SelectionRes>,
    mut appui: Local<Option<(Vec2, bool)>>,
) {
    let Some(v) = &vue.0 else { return };
    let Ok(f) = fenetres.single() else { return };
    let taille = [f.width(), f.height()];
    let curseur = f.cursor_position();
    let monde = |c: Vec2| v.depuis_ecran([c.x, c.y], taille);
    let maj = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if state.is_changed() && !sel.selection.0.is_empty() {
        let unites = &state.0.unites;
        sel.selection.garder_vues(unites);
    }
    if boutons.just_pressed(MouseButton::Left)
        && let Some(c) = curseur
    {
        *appui = Some((c, false));
    }
    if let (Some((debut, bouge)), Some(c)) = (appui.as_mut(), curseur)
        && boutons.pressed(MouseButton::Left)
    {
        *bouge |= debut.distance(c) > 4.0;
        if *bouge && maj {
            let r = (monde(*debut), monde(c));
            sel.rectangle = Some(r);
        }
    }
    if boutons.just_released(MouseButton::Left)
        && let Some((debut, bouge)) = appui.take()
    {
        let unites = &state.0.unites;
        match (bouge, maj, curseur) {
            (false, _, Some(c)) => {
                let rayon = (PIXELS_CLIC * v.echelle).max(1.5);
                sel.selection.cliquer(unites, monde(c), rayon, maj);
            }
            (true, true, Some(c)) => sel.selection.rectangle(unites, monde(debut), monde(c), false),
            _ => {}
        }
        sel.rectangle = None;
    }
    let Some(connection) = connection else { return };
    if state.0.status != ConnectionStatus::Connected {
        return;
    }
    let consigne = if boutons.just_pressed(MouseButton::Right) {
        curseur.map(|c| beta1_common::protocol::Consigne::Rejoindre { but: monde(c) })
    } else if clavier.just_pressed(KeyCode::KeyT) {
        Some(beta1_common::protocol::Consigne::Tenir)
    } else {
        None
    };
    if let Some(consigne) = consigne
        && let Some(m) = ordre(sel.selection.numeros(), consigne)
        && !connection.send(&m)
    {
        warn!("ordre non envoyé");
    }
}

/// Ligne de la sélection, en bas de l'écran.
fn ligne_selection(
    state: Res<StateRes>,
    mut sel: ResMut<SelectionRes>,
    mut lignes: Query<&mut Text, With<SelectionLine>>,
) {
    if sel.textes.is_none()
        && let Some(c) = &state.0.catalogue
    {
        sel.textes = Some(Textes::new(c));
    }
    if !state.is_changed() && !sel.is_changed() {
        return;
    }
    let textes = sel.textes.clone().unwrap_or_default();
    let texte = if state.0.unites.is_empty() && sel.selection.0.is_empty() {
        String::new()
    } else {
        sel.selection.resume(&state.0.unites, state.0.catalogue.as_ref(), &textes)
    };
    for mut t in &mut lignes {
        if t.0 != texte {
            t.0 = texte.clone();
        }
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

/// Place la caméra de Bevy : translation en mètres depuis l'origine, échelle en m par pixel.
fn placer_camera(vue: Res<VueRes>, mut cameras: Query<(&mut Transform, &mut Projection), With<Camera2d>>) {
    let Some(v) = &vue.0 else { return };
    let c = v.monde(v.centre);
    for (mut t, mut p) in &mut cameras {
        t.translation = Vec3::new(c[0], c[1], 0.0);
        if let Projection::Orthographic(o) = &mut *p {
            o.scale = v.echelle;
        }
    }
}

/// Grille des tiles et zombies, en gizmos.
/// Tick du dernier message de zombies, et instant (s) de sa réception.
#[derive(Default)]
struct HorlogeZombies {
    tick: u64,
    recu: f32,
}

#[allow(clippy::too_many_arguments)]
fn dessiner(
    vue: Res<VueRes>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    fenetres: Query<&Window>,
    temps: Res<Time>,
    mut horloge: Local<HorlogeZombies>,
    mut gizmos: Gizmos,
) {
    let maintenant = temps.elapsed_secs();
    if state.0.zombies.tick != horloge.tick {
        *horloge = HorlogeZombies { tick: state.0.zombies.tick, recu: maintenant };
    }
    // Ticks écoulés depuis le dernier message : les zombies avancent à l'estime entre deux états.
    let dt = (maintenant - horloge.recu) * TICKS_PER_SECOND as f32;
    let Some(v) = &vue.0 else { return };
    let Ok(f) = fenetres.single() else { return };
    let demi = Vec2::new(f.width(), f.height()) * 0.5 * v.echelle;
    let c = v.monde(v.centre);
    let (bas, haut) = (Vec2::new(c[0], c[1]) - demi, Vec2::new(c[0], c[1]) + demi);
    // Bords des tiles : l'origine est au centre de sa tile, les bords tombent sur ±500 + k × 1 000.
    if v.echelle < 15.0 {
        let grille = Color::srgb(0.2, 0.24, 0.2);
        let premier = |x: f32| ((x + 500.0) / 1000.0).floor() * 1000.0 - 500.0;
        let mut x = premier(bas.x);
        while x <= haut.x {
            gizmos.line_2d(Vec2::new(x, bas.y), Vec2::new(x, haut.y), grille);
            x += 1000.0;
        }
        let mut y = premier(bas.y);
        while y <= haut.y {
            gizmos.line_2d(Vec2::new(bas.x, y), Vec2::new(haut.x, y), grille);
            y += 1000.0;
        }
    }
    dessiner_unites(v, &state.0, &sel, &mut gizmos);
    if v.echelle > ECHELLE_FOULE {
        return;
    }
    // Disque de 1 km : au-delà, pas de zombies individuels.
    gizmos.circle_2d(Isometry2d::from_translation(Vec2::new(c[0], c[1])), 1000.0, Color::srgb(0.3, 0.3, 0.25));
    let rayon = RAYON_ZOMBIE.max(PIXELS_ZOMBIE * v.echelle);
    let rouge = Color::srgb(0.85, 0.2, 0.15);
    // En chasse : plus vif.
    let orange = Color::srgb(1.0, 0.55, 0.1);
    for (p, etat) in state.0.zombies.positions_etats(dt) {
        let m = v.monde(p);
        let couleur = if etat == beta1_common::protocol::ETAT_CHASSE { orange } else { rouge };
        gizmos.circle_2d(Isometry2d::from_translation(Vec2::new(m[0], m[1])), rayon, couleur).resolution(8);
    }
}

/// Unités (sélection, but, mordues), tirs récents, rectangle de sélection.
fn dessiner_unites(v: &Vue, state: &ClientState, sel: &SelectionRes, gizmos: &mut Gizmos) {
    let pt = |p: Pos| {
        let m = v.monde(p);
        Vec2::new(m[0], m[1])
    };
    let rayon = RAYON_UNITE.max(PIXELS_UNITE * v.echelle);
    let vert = Color::srgb(0.35, 0.9, 0.45);
    let violet = Color::srgb(0.75, 0.35, 0.95);
    let jaune = Color::srgb(1.0, 0.9, 0.3);
    for u in &state.unites {
        let c = pt(u.pos);
        let mordue = u.drapeaux & beta1_common::protocol::U_MORDUE != 0;
        let couleur = if mordue { violet } else { vert };
        gizmos.circle_2d(Isometry2d::from_translation(c), rayon, couleur).resolution(12);
        let a = f32::from(u.cap) / 256.0 * std::f32::consts::TAU;
        gizmos.line_2d(c, c + Vec2::new(a.cos(), a.sin()) * rayon * 2.0, couleur);
        if sel.selection.0.contains(&u.numero) {
            gizmos.circle_2d(Isometry2d::from_translation(c), rayon * 1.8, jaune).resolution(16);
            if let Some(b) = u.but {
                let b = pt(b);
                gizmos.line_2d(c, b, Color::srgba(1.0, 0.9, 0.3, 0.35));
                let x = rayon;
                gizmos.line_2d(b - Vec2::new(x, x), b + Vec2::new(x, x), jaune);
                gizmos.line_2d(b - Vec2::new(x, -x), b + Vec2::new(x, -x), jaune);
            }
        }
    }
    for (t, recu) in &state.tirs {
        // Les tirs s'estompent en DUREE_TIRS ticks.
        let age = state.tick_unites.saturating_sub(*recu) as f32 / DUREE_TIRS as f32;
        let alpha = (1.0 - age).clamp(0.2, 1.0);
        let couleur =
            if t.abat { Color::srgba(1.0, 0.95, 0.5, alpha) } else { Color::srgba(1.0, 0.8, 0.4, alpha * 0.5) };
        gizmos.line_2d(pt(t.de), pt(t.vers()), couleur);
    }
    if let Some((a, b)) = sel.rectangle {
        let (a, b) = (pt(a), pt(b));
        gizmos.rect_2d(Isometry2d::from_translation((a + b) / 2.0), (b - a).abs(), jaune);
    }
}

/// Repeint la couche de densité quand des densités arrivent, ou quand la vue
/// ou la zone des zombies individuels a bougé.
fn peindre_densites(
    mut commands: Commands,
    mut state: ResMut<StateRes>,
    vue: Res<VueRes>,
    mut couches: ResMut<Couches>,
    mut images: ResMut<Assets<Image>>,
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
        if let Some((e, h)) = couches.tiles.remove(&t) {
            commands.entity(e).despawn();
            images.remove(&h);
        }
    }
    let cote = CASES_DENSITE as u32;
    for (t, niveaux) in &state.0.densites {
        let px = densite::pixels(*t, niveaux, v.centre, masque);
        match couches.tiles.get(t) {
            Some((_, h)) => {
                if let Some(mut img) = images.get_mut(h) {
                    img.data = Some(px);
                }
            }
            None => {
                let mut img = Image::new(
                    Extent3d { width: cote, height: cote, depth_or_array_layers: 1 },
                    TextureDimension::D2,
                    px,
                    TextureFormat::Rgba8UnormSrgb,
                    RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
                );
                img.sampler = ImageSampler::nearest();
                let h = images.add(img);
                let e = commands
                    .spawn((
                        Sprite { image: h.clone(), custom_size: Some(Vec2::splat(1000.0)), ..default() },
                        Transform::default(),
                    ))
                    .id();
                couches.tiles.insert(*t, (e, h));
            }
        }
    }
    couches.peinte = Some((version, v.centre, masque));
}

/// Repeint la population de toutes les tiles quand des comptes arrivent, ou
/// quand les tiles à densité de 50 m (qui la masquent) changent.
fn peindre_population(
    mut commands: Commands,
    state: Res<StateRes>,
    mut donnees: ResMut<DonneesRes>,
    mut couches: ResMut<CouchesPopulation>,
    mut images: ResMut<Assets<Image>>,
) {
    if couches.population.is_none() {
        let (Some(depart), Some(index), Some(p)) = (&state.0.depart, &donnees.0.index, &donnees.0.publications) else {
            return;
        };
        if depart.publication != p.id_tiles() {
            // Pendant une mise à jour, le serveur peut jouer une autre publication que celle des données.
            donnees.0.erreur = Some(format!(
                "le serveur joue la publication {}, les données sont {} : rechargez la page",
                depart.publication,
                p.id_tiles()
            ));
            return;
        }
        let pop = Population::new(index.clone(), depart.clone());
        info!("population : {} zombies au départ, {} zones", pop.total_depart(), pop.etendues.len());
        couches.population = Some(pop);
    }
    let versions = (state.0.version_comptes, state.0.version_densites);
    if couches.peinte == Some(versions) {
        return;
    }
    let CouchesPopulation { population: Some(pop), zones, peinte } = &mut *couches else { return };
    for (&zone, e) in &pop.etendues {
        let px = pop.pixels(zone, &state.0.comptes, |t| state.0.densites.contains_key(&t));
        match zones.get(&zone) {
            Some((_, h)) => {
                if let Some(mut img) = images.get_mut(h) {
                    img.data = Some(px);
                }
            }
            None => {
                let mut img = Image::new(
                    Extent3d { width: e.taille[0], height: e.taille[1], depth_or_array_layers: 1 },
                    TextureDimension::D2,
                    px,
                    TextureFormat::Rgba8UnormSrgb,
                    RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
                );
                img.sampler = ImageSampler::nearest();
                let h = images.add(img);
                let taille = Vec2::new(e.taille[0] as f32, e.taille[1] as f32) * 1000.0;
                let s = commands
                    .spawn((Sprite { image: h.clone(), custom_size: Some(taille), ..default() }, Transform::default()));
                zones.insert(zone, (s.id(), h));
            }
        }
    }
    *peinte = Some(versions);
}

/// Demande les tuiles de la carte qui manquent à l'écran (niveau selon
/// l'échelle), les plus proches du centre d'abord.
fn carte_demander(
    vue: Res<VueRes>,
    donnees: Res<DonneesRes>,
    fenetres: Query<&Window>,
    requetes: NonSend<Requetes<Requete>>,
    mut carte_res: ResMut<CarteRes>,
) {
    let (Some(v), Some(p)) = (&vue.0, &donnees.0.publications) else { return };
    if !donnees.0.carte || carte_res.existants.is_none() {
        return;
    }
    let Ok(f) = fenetres.single() else { return };
    let demi = [f.width() * 0.5 * v.echelle, f.height() * 0.5 * v.echelle];
    let n = carte::niveau(v.echelle);
    let CarteRes { existants: Some(existants), paquets, tuiles, en_cours, absentes, .. } = &mut *carte_res else {
        return;
    };
    for k in carte::visibles(v.centre, demi, n) {
        if tuiles.toucher(&k) || en_cours.contains(&k) || absentes.contains(&k) {
            continue;
        }
        if en_cours.len() >= EN_VOL_MAX {
            break;
        }
        let pq = carte::paquet(k);
        if !existants.contains(&pq) {
            continue;
        }
        match paquets.get(&pq) {
            None => {
                let fin = beta1_common::tile::pack_index_len((carte::BLOC * carte::BLOC) as usize) as u64;
                requetes.get_plage(Requete::PaquetCarte(pq.0, pq.1, pq.2), &p.url_tiles(&carte::chemin(pq)), 0, fin);
                paquets.insert(pq, IndexPaquet::Demande);
            }
            Some(IndexPaquet::Pret(m)) => match m.get(&(k.1, k.2)) {
                Some(&(o, l)) => {
                    requetes.get_plage(Requete::TuileCarte(k.0, k.1, k.2), &p.url_tiles(&carte::chemin(pq)), o, o + l);
                    en_cours.insert(k);
                }
                None => {
                    absentes.insert(k);
                }
            },
            Some(_) => {}
        }
    }
}

/// Index de paquets et tuiles reçus : décodés, peints, mis en cache.
fn carte_recevoir(mut commands: Commands, mut carte_res: ResMut<CarteRes>, mut images: ResMut<Assets<Image>>) {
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
                let mut img = Image::new(
                    Extent3d { width: cote, height: cote, depth_or_array_layers: 1 },
                    TextureDimension::D2,
                    carte::pixels(&tuile, n),
                    TextureFormat::Rgba8UnormSrgb,
                    // Envoyée au GPU puis oubliée côté CPU.
                    RenderAssetUsages::RENDER_WORLD,
                );
                img.sampler = ImageSampler::nearest();
                let h = images.add(img);
                let taille = Vec2::splat(1000.0 * (1u32 << n) as f32);
                let e = commands
                    .spawn((Sprite { image: h.clone(), custom_size: Some(taille), ..default() }, Transform::default()))
                    .id();
                for (e, h) in carte_res.tuiles.garder(k, (e, h), TUILES_MAX) {
                    commands.entity(e).despawn();
                    images.remove(&h);
                }
            }
            _ => {}
        }
    }
}

/// Liste des territoires, en haut à droite, dès que la population est connue.
fn liste_territoires(mut commands: Commands, couches: Res<CouchesPopulation>, mut faite: Local<bool>) {
    let (false, Some(pop)) = (*faite, &couches.population) else { return };
    let liste = territoires::territoires(&pop.etendues);
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: px(12),
            right: px(12),
            flex_direction: FlexDirection::Column,
            row_gap: px(4),
            ..default()
        })
        .with_children(|c| {
            for (k, t) in liste.into_iter().enumerate() {
                c.spawn((
                    RelativeCursorPosition::default(),
                    BoutonTerritoire(t),
                    BackgroundColor(FOND_AUTRE),
                    Node { padding: UiRect::axes(px(8), px(2)), ..default() },
                ))
                .with_child(Text::new(format!("{} {}", k + 1, t.nom)));
            }
        });
    *faite = true;
}

/// Clic sur un territoire, ou touches 1 à 6 : la caméra saute et le cadre.
fn choisir_territoire(
    mut vue: ResMut<VueRes>,
    clavier: Res<ButtonInput<KeyCode>>,
    souris: Res<ButtonInput<MouseButton>>,
    fenetres: Query<&Window>,
    mut boutons: Query<(&BoutonTerritoire, &RelativeCursorPosition, &mut BackgroundColor)>,
) {
    let Some(v) = &mut vue.0 else { return };
    let touches =
        [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6];
    let mut choisi = None;
    let clic = souris.just_pressed(MouseButton::Left);
    for (k, (b, curseur, _)) in boutons.iter().enumerate() {
        if (clic && curseur.cursor_over()) || touches.get(k).is_some_and(|t| clavier.just_pressed(*t)) {
            choisi = Some(b.0);
        }
    }
    if let Some(t) = choisi {
        let fenetre = fenetres.single().map_or([1280.0, 720.0], |f| [f.width(), f.height()]);
        v.aller(t.centre, t.echelle(fenetre));
    }
    for (b, _, mut fond) in &mut boutons {
        let f = if b.0.zone == v.zone() { FOND_COURANT } else { FOND_AUTRE };
        if fond.0 != f {
            fond.0 = f;
        }
    }
}

/// Place les couches au centre de leur tile ou de leur zone, la population
/// sous les densités, sous les zombies (l'origine peut avoir été recalée).
fn placer_densites(
    vue: Res<VueRes>,
    couches: Res<Couches>,
    population: Res<CouchesPopulation>,
    carte_res: Res<CarteRes>,
    mut sprites: Query<(&mut Transform, &mut Visibility, &mut Sprite)>,
) {
    let Some(v) = &vue.0 else { return };
    for (t, (e, _)) in &couches.tiles {
        if let Ok((mut tr, _, _)) = sprites.get_mut(*e) {
            let m = v.monde(Pos { tile: *t, local: [0.0, 0.0] });
            tr.translation = Vec3::new(m[0], m[1], -1.0);
        }
    }
    // Carte de fond : sous tout, les niveaux fins au-dessus des grossiers ; seule la zone de la caméra.
    for (&(n, x, y), (e, _)) in carte_res.tuiles.iter() {
        let Ok((mut tr, mut vis, _)) = sprites.get_mut(*e) else { continue };
        let m = v.monde(carte::centre((n, x, y)));
        tr.translation = Vec3::new(m[0], m[1], -3.0 - n as f32 * 0.01);
        let zone = (x * (1 << n)).div_euclid(beta1_common::geo::ZONE_STRIDE);
        let voulue = if zone == i32::from(v.zone()) { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != voulue {
            *vis = voulue;
        }
    }
    // Population : pleine de loin, estompée de près pour laisser voir la carte.
    let alpha = ((v.echelle.max(1.0).log2() - 3.0) / 5.0).clamp(0.0, 1.0) * 0.65 + 0.35;
    let Some(pop) = &population.population else { return };
    for (zone, (e, _)) in &population.zones {
        let (Some(et), Ok((mut tr, mut vis, mut sprite))) = (pop.etendues.get(zone), sprites.get_mut(*e)) else {
            continue;
        };
        if (sprite.color.alpha() - alpha).abs() > 0.01 {
            sprite.color = Color::srgba(1.0, 1.0, 1.0, alpha);
        }
        let m = v.monde(et.centre());
        tr.translation = Vec3::new(m[0], m[1], -2.0);
        // Une projection à la fois : les autres zones n'ont pas de position dans celle-ci.
        let voulue = if *zone == v.zone() { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != voulue {
            *vis = voulue;
        }
    }
}
