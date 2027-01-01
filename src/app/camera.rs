//! Caméra : commandes du joueur, vols entre territoires, bascule carte et globe, départ et captures d'essai.

use beta1_common::geo::{Pos, TileId};
use beta1_common::geodesie;
use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::math::DVec3;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

#[allow(unused_imports)]
use super::*;
use crate::globe::{self, G0, Globe, Passage, Vol};
use crate::maillage::{self, Brut};
use crate::rendu::MatGlobe;
use crate::terrain::Terrain;
use crate::vue::{Vue, lisse};

/// Caméra, une fois la position de départ reçue du serveur.
#[derive(Resource, Default)]
pub struct VueRes(pub Option<Vue>);

/// Globe : repère, vol en cours, morceaux posés.
#[derive(Resource, Default)]
pub struct GlobeRes {
    pub(crate) globe: Option<Globe>,
    vol: Option<Vol>,
    /// Morceaux du globe et leur centre ECEF, une fois le masque des terres reçu.
    pub(crate) morceaux: Vec<(Entity, DVec3)>,
}

impl GlobeRes {
    /// Le globe est affiché (vue de loin) : pas de sol sous le curseur.
    pub fn actif(&self) -> bool {
        self.globe.as_ref().is_some_and(|g| g.actif)
    }
}

/// Œil de la caméra : sa position au sol et son altitude (m), posé avec la caméra.
#[derive(Resource, Default)]
pub(crate) struct Oeil(pub Option<(Pos, f32)>);

/// La vue vient de sauter ailleurs ([`Viser::coupe`]) : la caméra prend d'un coup l'altitude du nouveau point visé, au lieu
/// d'y glisser.
#[derive(Resource, Default)]
pub(crate) struct Coupe(pub bool);

/// Hauteur de la fenêtre (pixels logiques).
pub(crate) fn hauteur(fenetres: &Query<&Window>) -> f32 {
    fenetres.single().map_or(720.0, |f| f.height())
}

/// Demande de viser un point (minicarte, alerte, dépôt, suivi d'unités, trajectoire du mode
/// cinéma, éditeur) : seule la caméra écrit la vue. L'échelle, le cap et l'inclinaison qui
/// manquent restent ceux de la vue.
#[derive(Message, Debug, Clone, Copy)]
pub struct Viser {
    /// Point visé au sol.
    pub centre: Pos,
    /// Mètres par pixel au centre de l'écran.
    pub echelle: Option<f32>,
    /// Cap (radians).
    pub cap: Option<f32>,
    /// Inclinaison (radians).
    pub inclinaison: Option<f32>,
    /// D'un plan à un autre, comme au montage : rien ne glisse.
    pub coupe: bool,
}

impl Viser {
    /// Viser `centre`, le reste de la vue gardé.
    pub fn centre(centre: Pos) -> Viser {
        Viser { centre, echelle: None, cap: None, inclinaison: None, coupe: false }
    }

    /// La même visée, à l'échelle `echelle` (m/px).
    pub fn avec_echelle(self, echelle: f32) -> Viser {
        Viser { echelle: Some(echelle), ..self }
    }
}

/// Demande de vol d'un territoire à un autre, par le globe (`None` : plus de vol).
#[derive(Message, Debug, Clone)]
pub struct Voler(pub Option<Vol>);

/// Masque des terres reçu du serveur de données : la caméra en pose le globe.
#[derive(Message, Debug, Clone)]
pub struct MondeRecu(pub beta1_common::monde::Monde);

/// Applique les visées demandées, dans l'ordre : la dernière l'emporte.
pub(crate) fn viser(mut lus: MessageReader<Viser>, mut vue: ResMut<VueRes>, mut coupe: ResMut<Coupe>) {
    if lus.is_empty() {
        return;
    }
    let Some(v) = vue.0.as_mut() else {
        lus.clear();
        return;
    };
    for m in lus.read() {
        v.centre = m.centre;
        if let Some(e) = m.echelle {
            v.echelle = e;
        }
        if let Some(c) = m.cap {
            v.cap = c;
        }
        if let Some(i) = m.inclinaison {
            v.inclinaison = i;
        }
        coupe.0 |= m.coupe;
        v.recaler();
    }
}

/// Applique les vols demandés.
pub(crate) fn demander_vol(mut lus: MessageReader<Voler>, mut globe: ResMut<GlobeRes>) {
    for m in lus.read() {
        globe.vol = m.0.clone();
    }
}

/// Pose le globe du masque des terres reçu.
pub(crate) fn poser_monde(
    mut lus: MessageReader<MondeRecu>,
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatGlobe>>,
    mut globe: ResMut<GlobeRes>,
) {
    for m in lus.read() {
        poser_globe(&mut commands, &m.0, &mut images, &mut meshes, &mut mats, &mut globe);
    }
}

/// Vitesse de déplacement au clavier (pixels par seconde).
pub(crate) const VITESSE_CLAVIER: f32 = 600.0;

/// Défilement fin (pavé tactile) : pixels qui valent un cran de molette.
pub(crate) const PIXELS_PAR_CRAN: f32 = 100.0;

/// Crans de zoom au plus par image : l'inertie d'un pavé tactile ne fait pas tout sauter.
pub(crate) const CRANS_MAX: f32 = 3.0;

/// Vitesse de la caméra bornée (accessibilité, C-08) : crans de zoom par seconde à 100 %,
/// réduits avec le réglage ; sans borne, les crans s'appliquent d'un coup.
pub(crate) const CRANS_PAR_SECONDE: f32 = 16.0;

/// Tuiles de la carte au plus par territoire sur le globe.
pub(crate) const TUILES_GLOBE: usize = 96;

/// Sous cette distance (m), le globe n'est pas dessiné (la carte le couvre).
pub(crate) const GLOBE_MIN: f32 = 30_000.0;

/// Maillage Bevy d'un maillage brut.
pub(crate) fn mesh(b: Brut) -> Mesh {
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

/// Crée la caméra et le globe à la position donnée par le serveur au handshake.
/// Caméra du fond du menu (F-04) : la batterie de CAESAR à la pointe est d'Ouessant, comme
/// `LBDF_DEPART` (x, y en km, échelle, inclinaison, cap).
pub(crate) const VUE_MENU: &str = "106.980,6848.290,0.02,18,90";

pub(crate) fn camera_de_depart(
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
            if let Lancement::Reprise(ou) = &serveur.lancement {
                appliquer_depart(&mut v, ou);
            }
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
pub(crate) fn vol_essai() -> Option<f32> {
    static S: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("LBDF_VOL").ok().and_then(|s| s.trim().parse().ok()))
}

/// Essais : `LBDF_DEPART=x,y[,échelle m/px[,inclinaison °[,cap °]]]` remplace
/// la caméra de départ donnée par le serveur : `x`, `y` en km dans la projection
/// de la zone ; entiers, le centre de la tile ; décimaux, le point exact.
pub(crate) fn depart_essai(v: &mut Vue) {
    if let Ok(d) = std::env::var("LBDF_DEPART") {
        appliquer_depart(v, &d);
    }
}

/// Place la vue d'après `x,y[,échelle m/px[,inclinaison °[,cap °]]]` (voir [`depart_essai`]).
pub(crate) fn appliquer_depart(v: &mut Vue, d: &str) {
    let n: Vec<f64> = d.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if n.len() < 2 {
        return;
    }
    let local = |k: f64| ((k - k.floor()) * 1000.0 - 500.0) as f32;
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

/// La vue `v`, telle que la lit [`appliquer_depart`].
pub(crate) fn depart_de(v: &Vue) -> String {
    let km = |i: i32, m: f32| f64::from(i) + (f64::from(m) + 500.0) / 1000.0;
    let (c, l) = (v.centre.tile, v.centre.local);
    let (x, y) = (km(c.ix, l[0]), km(c.iy, l[1]));
    format!("{x:.4},{y:.4},{},{},{}", v.echelle, v.inclinaison.to_degrees(), v.cap.to_degrees())
}

/// Essais : `LBDF_CAPTURE=fichier.png[,secondes[,nombre[,intervalle]]]` enregistre une capture
/// de la fenêtre après le chargement (20 s par défaut), puis quitte ; avec `nombre` > 1, une
/// rafale de captures espacées de `intervalle` secondes (1 par défaut), `fichier-01.png`,
/// `fichier-02.png`… : pour ne pas manquer un effet bref (départ du coup, impact).
pub(crate) fn capture_essai(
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

/// Clavier, glisser à la souris, molette ou pavé tactile (vers le curseur), orbite au bouton du
/// milieu ou par Alt + glisser (pavé tactile, souris sans bouton du milieu). Un élément de
/// construction en main, le glisser trace une ligne ([`crate::constructions`]) : ni
/// déplacement ni orbite au bouton gauche. Vitesse de la caméra bornée (accessibilité) : le
/// clavier et la molette vont moins vite ; le glisser et l'orbite suivent la main.
#[allow(clippy::too_many_arguments)]
pub(crate) fn commandes(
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
    mut suivi: MessageWriter<crate::interface::ChangerSuivi>,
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
        suivi.write(crate::interface::ChangerSuivi(None));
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
    // Curseur sur un panneau : la molette est à lui, qu'il défile ou non. Pose d'une mission de feu : elle règle les coups.
    let mission = patrouillage.actif && patrouillage.pose == crate::interface::patrouille::Pose::Feu;
    let crans = if interface.0 || mission { 0.0 } else { crans };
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
pub(crate) struct EtatCommandes {
    /// Le glisser en cours a commencé sur un panneau.
    pub(crate) glisse_ui: bool,
    /// Élan de la caméra libre au clavier (mode cinéma), en fraction de la vitesse.
    pub(crate) elan: Vec2,
    /// Crans de molette encore à appliquer (mode cinéma).
    pub(crate) zoom: f32,
}

/// Vol en cours vers un territoire : par le globe, puis descente sur la carte.
pub(crate) fn voler(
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
pub(crate) fn passer_globe(
    mut vue: ResMut<VueRes>,
    mut globe: ResMut<GlobeRes>,
    population: Res<CouchesPopulation>,
    fenetres: Query<&Window>,
) {
    if globe.vol.is_some() {
        return;
    }
    let (Some(v), Some(g), Some(pop)) = (&mut vue.0, &mut globe.globe, &population.population) else { return };
    if g.territoires.is_empty() {
        g.territoires.clone_from(&pop.etendues);
    }
    let h = hauteur(&fenetres);
    match g.passer(v.centre, v.distance(h)) {
        Passage::Descend(p) => {
            let e = v.echelle;
            v.aller(p, e);
        }
        Passage::Reste => {}
        // Pleine mer ou étranger : on ne descend pas plus bas.
        Passage::Bloque => v.echelle = Vue::echelle_de(G0 * 1.001, h),
    }
}

/// La caméra du monde et celle des traits, qui le voient du même œil.
type CamerasDuMonde = Or<(With<CameraPrincipale>, With<crate::daltonisme::CameraFiltree>)>;

/// Place la caméra (orbite autour du point visé), le repère du globe et le fond.
#[allow(clippy::too_many_arguments)]
pub(crate) fn placer_camera(
    vue: Res<VueRes>,
    mut globe: ResMut<GlobeRes>,
    fenetres: Query<&Window>,
    (terrain, houle): (Res<Terrain>, Res<crate::houle::Houle>),
    (temps, secousse): (Res<Time>, Res<super::secousse::Secousse>),
    (mut z, mut coupe): (Local<f32>, ResMut<Coupe>),
    mut fond: ResMut<ClearColor>,
    mut cameras: Query<(&mut Transform, &mut Projection), CamerasDuMonde>,
    visee: Res<crate::interface::HauteurVisee>,
    mut oeil: ResMut<Oeil>,
) {
    let Some(v) = &vue.0 else { return };
    let dist = v.distance(hauteur(&fenetres));
    // Point visé à l'altitude du sol, plus la hauteur des modèles suivis (lissée : pas de
    // saut quand une tile arrive ou qu'un aéronef décolle). À la bascule vers la carte, posée à
    // z = 0, d'un coup : elle vient là où le fondu la montrait ([`super::fondu`]).
    let voulu = if dist <= crate::relief::VISIBLE {
        terrain.altitude(v.centre).map(|h| h + visee.0).unwrap_or(*z)
    } else {
        *z = 0.0;
        0.0
    };
    let part = if std::mem::take(&mut coupe.0) { 1.0 } else { 1.0 - (-temps.delta_secs() * 8.0).exp() };
    *z += (voulu - *z) * part;
    let c = v.monde(v.centre);
    let actif = globe.actif();
    if let Some(g) = &mut globe.globe {
        g.poser(dist, c);
    }
    for (mut t, mut p) in &mut cameras {
        let mut o = v.oeil(dist, *z);
        // De près, l'œil reste au-dessus du relief qu'il survole (une pente derrière lui), et des vagues.
        if dist <= crate::relief::VISIBLE
            && let Some(h) = terrain.altitude(v.position([o[0], o[1]]))
        {
            o[2] = o[2].max(h + houle.hauteur(Vec2::new(o[0], o[1])) + crate::vue::OEIL_SOL);
        }
        *t = Transform::from_xyz(o[0], o[1], o[2]).looking_at(Vec3::new(c[0], c[1], *z), Vec3::Z);
        oeil.0 = Some((v.position([o[0], o[1]]), o[2]));
        // Sous l'orbite la plus basse : on lève la tête vers le ciel.
        t.rotate_local_x(v.regard(dist));
        t.rotation *= secousse.tourne;
        if let Projection::Perspective(p) = &mut *p {
            p.near = (dist * 0.01).clamp(0.1, 50_000.0);
            // Au sol, au moins jusqu'à l'horizon (relief lointain) ; au-dessus, selon la distance.
            let horizon = if dist <= crate::relief::VISIBLE { crate::lointain::fin() } else { 0.0 };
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

/// Envoie la vue au serveur quand la caméra a bougé.
pub(crate) fn envoyer_vue(
    connection: Option<NonSend<crate::reseau::Connection>>,
    state: Res<StateRes>,
    mut vue: ResMut<VueRes>,
) {
    let (Some(connection), Some(v)) = (connection, &mut vue.0) else { return };
    if state.0.status != crate::state::ConnectionStatus::Connected {
        return;
    }
    if let Some(m) = v.message()
        && !connection.send(&m.encode())
    {
        warn!("vue non envoyée");
    }
}
