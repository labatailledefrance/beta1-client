//! Ce que le client sait du serveur : statut de la connexion, dernier tick,
//! caméra de départ, catalogue, zombies proches de sa vue.

pub(crate) mod liaison;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use beta1_common::affichage::Affichage;
use beta1_common::catalogue::{Catalogue, Echelon, IdUnite, Scenario, TypeConstruction};
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{
    ActivesVues, AeronefVue, AlerteVue, BATIMENT_EFFONDRE, BATIMENT_SANS_FEU, BatimentVue, CaleVue, CargaisonVue,
    CarteMeteo, ClientMessage, ConsigneTir, ConsigneTirVue, ConstructionVue, Correction, DegatsTile, Depart, DepotVue,
    ElementPose, EpaveVue, Estime, EtatItineraire, ExplosionVue, FINGERPRINT, FeuTile, FormationVue, InstallationVue,
    ItineraireVue, MeteoLocale, MunitionVue, NiveauLiaison, Parcours, Passant, PisteVue, Plages, PocheVue,
    PointItineraire, Pose, PositionVue, PrevisionVue, ProductionVue, RefusVol, RejectReason, ServerMessage, Sorte,
    SouffleArbres, TICKS_PER_SECOND, TirVue, TrainVue, TransportsVus, Trouvailles, UniteVue,
};
use bevy::prelude::{Res, ResMut, Resource, Time};

use crate::horloge::secondes;
use crate::organigramme::arbre::Choix;
use crate::organigramme::majuscule;
use crate::reseau::Rupture;
use crate::textes::Textes;

/// Colons présents dans les logements d'une tile : (bâtiment, colons), bâtiments croissants.
pub type Logements = Vec<(u64, u32)>;

/// Cales et liaisons des navires, wagons et liaisons des trains, par numéro, d'après le serveur ; un absent n'a ni fret
/// à bord, ni liaison.
pub type Cales = BTreeMap<u32, CaleVue>;

/// Ce que fait chaque site, d'après le serveur.
pub type Productions = BTreeMap<Cle, ProductionVue>;

/// Un site : sa catégorie de lieux, son rang dans celle-ci.
pub type Cle = (u8, u32);

/// Itinéraire reçu d'une unité suivie.
#[derive(Debug, Clone, PartialEq)]
pub struct ItineraireRecu {
    /// État.
    pub etat: EtatItineraire,
    /// Position de l'unité à la réception : départ du premier segment.
    pub depart: Pos,
    /// Points restants à la réception, l'arrivée en dernier.
    pub points: Vec<PointItineraire>,
    /// Suite de son parcours : les points de passage après celui-ci (D-02).
    pub suite: Parcours,
}

impl ItineraireRecu {
    /// Itinéraire `i` reçu quand l'unité était en `depart` (le premier point s'il n'est pas connu).
    pub fn new(i: ItineraireVue, depart: Option<Pos>) -> ItineraireRecu {
        // Sans point ni position (aucun itinéraire, unité hors de vue), le départ ne sert pas.
        let nulle = Pos { tile: beta1_common::geo::TileId { ix: 0, iy: 0 }, local: [0.0, 0.0] };
        let depart = depart.or_else(|| i.points.first().map(|p| p.pos)).unwrap_or(nulle);
        ItineraireRecu { etat: i.etat, depart, points: i.points, suite: i.suite }
    }

    /// Ce qui reste depuis `pos` ; `None` sans itinéraire prêt.
    pub fn restant(&self, pos: Pos) -> Option<Restant> {
        (self.etat == EtatItineraire::Pret).then(|| restant(self.depart, &self.points, pos)).flatten()
    }
}

/// Reste d'un itinéraire depuis la position courante de l'unité.
#[derive(Debug, Clone, PartialEq)]
pub struct Restant {
    /// Polyligne de la position de l'unité à l'arrivée.
    pub trace: Vec<Pos>,
    /// Longueur (m).
    pub distance: f32,
    /// Durée (s) aux vitesses des segments ; `None` si l'un d'eux est à vitesse nulle.
    pub secondes: Option<f32>,
}

/// Reste de l'itinéraire `depart` → `points` pour une unité en `pos` : elle est sur le
/// segment le plus proche (le premier en cas d'égalité), le reste commence au bout de
/// celui-ci. `None` sans point.
pub fn restant(depart: Pos, points: &[PointItineraire], pos: Pos) -> Option<Restant> {
    let fin = points.last()?.pos;
    let sommet = |i: usize| if i == 0 { depart } else { points[i - 1].pos };
    // Segment i : du sommet i au point i, parcouru à la vitesse du point i.
    let (mut meilleur, mut d_min) = (0, f32::INFINITY);
    for (i, p) in points.iter().enumerate() {
        let (d, _) = au_segment(sommet(i), p.pos, pos);
        if d < d_min {
            (meilleur, d_min) = (i, d);
        }
    }
    let mut trace = Vec::with_capacity(points.len() - meilleur + 1);
    trace.push(pos);
    let (mut distance, mut secondes, mut de) = (0.0, Some(0.0), pos);
    for p in &points[meilleur..] {
        let l = de.distance(p.pos);
        distance += l;
        let v = p.vitesse_ms();
        secondes = secondes.and_then(|s| (v > 0.0).then(|| s + l / v));
        trace.push(p.pos);
        de = p.pos;
    }
    debug_assert_eq!(trace.last().copied(), Some(fin));
    Some(Restant { trace, distance, secondes })
}

/// Distance de `p` au segment `a`–`b`, et la fraction de `a` à `b` du point le plus proche.
pub(crate) fn au_segment(a: Pos, b: Pos, p: Pos) -> (f32, f32) {
    let (ab, ap) = (a.vector_to(b), a.vector_to(p));
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 0.0 { ((ap[0] * ab[0] + ap[1] * ab[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (ap[0] - ab[0] * t, ap[1] - ab[1] * t);
    ((dx * dx + dy * dy).sqrt(), t)
}

/// Gardes par lieu : (catégorie, rang dans sa catégorie) → personnes, d'après le serveur.
pub type Presents = BTreeMap<(u8, u32), u16>;

/// L'état reçu du serveur, partagé : [`liaison`] seule l'écrit.
#[derive(Resource, Default)]
pub struct StateRes(pub ClientState);

/// Temps du jeu (s) depuis le lancement : le temps réel, à la vitesse du serveur (accéléré en
/// essai local, ralenti quand le serveur ne suit plus, A-02). Cumulé image par image : un
/// changement de cadence infléchit l'horloge sans la faire sauter.
#[derive(Resource, Default, Debug, Clone, Copy)]
pub struct TempsDuJeu(pub f32);

/// Statut de la connexion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionStatus {
    /// En attente de la réponse au handshake.
    Connecting,
    /// Handshake accepté.
    Connected,
    /// Rejeté par le serveur.
    Rejected(RejectReason),
    /// Connexion fermée.
    Closed(Rupture),
}

/// Pourquoi le serveur refuse ce client, en clair, pour le joueur.
pub fn refus(r: RejectReason) -> &'static str {
    match r {
        RejectReason::Version => "Nouvelle version du jeu : téléchargez-la sur labatailledefrance.fr.",
        RejectReason::Full => "Serveur plein.",
        RejectReason::Invalid => "Refusé par le serveur.",
        RejectReason::Exclu => "Exclusion décidée par l'administrateur. Réessayez plus tard.",
    }
}

/// Zombies suivis, à l'estime : le serveur n'envoie que les retraits, les
/// poses et les corrections ; entre deux messages, chaque zombie avance selon
/// son cap et sa vitesse.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ZombiesSuivis {
    /// Tick du dernier message.
    pub tick: u64,
    /// Estime de chaque zombie suivi, par numéro court.
    pub estimes: BTreeMap<u16, Estime>,
    /// Zombies dans le rayon de la vue, suivis ou non.
    pub total: u32,
}

impl ZombiesSuivis {
    /// Suit les zombies au tick `tick`, sur `total` dans le rayon : ceux qu'on ne suit plus, les nouveaux
    /// (posés d'après la tile `ancre`), puis les estimes corrigées.
    fn recevoir(
        &mut self,
        (tick, total): (u64, u32),
        ancre: TileId,
        retraits: &[u16],
        poses: &[Pose],
        corrections: &[Correction],
    ) {
        (self.tick, self.total) = (tick, total);
        for n in retraits {
            self.estimes.remove(n);
        }
        for p in poses {
            self.estimes.insert(p.n, Estime { pos: p.pos(ancre), tick, cap: p.cap, ve: p.ve });
        }
        for c in corrections {
            // Correction d'un numéro inconnu : message perdu en route ; ignorée.
            if let Some(e) = self.estimes.get_mut(&c.n) {
                *e = Estime { pos: c.pos(e.a(tick)), tick, cap: c.cap, ve: c.ve };
            }
        }
    }

    /// Positions estimées `dt` ticks après le dernier message (fraction comprise).
    pub fn positions(&self, dt: f32) -> impl Iterator<Item = Pos> + '_ {
        self.positions_etats(dt).map(|(p, _)| p)
    }
    /// Zombies suivis : numéro court, position estimée `dt` ticks après le dernier
    /// message, estime (cap, vitesse, état).
    pub fn suivis(&self, dt: f32) -> impl Iterator<Item = (u16, Pos, &Estime)> + '_ {
        self.estimes.iter().map(move |(n, e)| (*n, e.apres(self.tick.saturating_sub(e.tick) as f32 + dt), e))
    }
    /// Positions estimées et états (`ETAT_*`).
    pub fn positions_etats(&self, dt: f32) -> impl Iterator<Item = (Pos, u8)> + '_ {
        self.estimes.values().map(move |e| (e.apres(self.tick.saturating_sub(e.tick) as f32 + dt), e.etat()))
    }
}

/// État connu du client.
#[derive(Debug, Clone, PartialEq)]
pub struct ClientState {
    /// Statut de la connexion.
    pub status: ConnectionStatus,
    /// Textes du catalogue (noms des unités, des lieux…), une fois reçu ([`liaison::lire_textes`]).
    pub textes: Option<Textes>,
    /// Connexion fermée, et le client cherche à rejoindre la partie.
    pub reconnexion: bool,
    /// Dernier tick reçu.
    pub tick: Option<u64>,
    /// Caméra de départ donnée par le serveur.
    pub camera: Option<Pos>,
    /// Population de départ des tiles, donnée par le serveur.
    pub depart: Option<Depart>,
    /// Catalogue du serveur (types, textes), reçu au `Welcome` ; `None` s'il ne se décode pas.
    pub catalogue: Option<Catalogue>,
    /// Affichage du serveur (styles régionaux), reçu au `Welcome` ; `None` s'il ne se décode pas.
    pub affichage: Option<Affichage>,
    /// Niveau de population des tiles qui ne sont plus au départ (derniers comptes reçus) ;
    /// partagé avec les peintures en tâche de fond (copie à l'écriture).
    pub comptes: Arc<BTreeMap<TileId, u8>>,
    /// Incrémenté à chaque message de comptes (la carte de population se repeint).
    pub version_comptes: u64,
    /// Zombies proches de la vue.
    pub zombies: ZombiesSuivis,
    /// Densité par tile : niveaux des 400 cases de 50 m (dernière reçue pour chaque tile).
    pub densites: BTreeMap<TileId, Vec<u8>>,
    /// Incrémenté à chaque message de densités (la couche se repeint).
    pub version_densites: u64,
    /// Tiles actives autour de la vue (A-01) ; `None` avant le premier message.
    pub actives: Option<ActivesVues>,
    /// Unités proches de la vue (dernier message), numéros croissants.
    pub unites: Vec<UniteVue>,
    /// Aéronefs proches de la vue (dernier message), numéros croissants.
    pub aeronefs: Vec<AeronefVue>,
    /// Navires à flot proches de la vue (dernier message), numéros croissants.
    pub navires: Vec<beta1_common::protocol::NavireVue>,
    /// Trains proches de la vue (dernier message), numéros croissants.
    pub trains: Vec<TrainVue>,
    /// Rang, dans le catalogue, du scénario que joue le serveur ([`ClientState::scenario`]).
    pub rang_scenario: Option<usize>,
    /// Poches de survivants, au rang de celles du scénario (A-10).
    pub poches: Vec<PocheVue>,
    /// Gardes des lieux qui en ont (LOCATIONS).
    pub garnisons: Presents,
    /// Centrales et groupes électrogènes (G-04).
    pub energie: crate::energie::Energie,
    /// Ce que fait chaque usine, chaque raffinerie (A-09).
    pub productions: Productions,
    /// Navires qui passent d'un territoire à un autre (G-01).
    pub haute_mer: crate::haute_mer::HauteMer,
    /// Ce que les navires ont dans leurs cales, et leurs liaisons (D-03).
    pub cales: Cales,
    /// Munitions en vol proches de la vue (dernier message), numéros croissants.
    pub munitions: Vec<MunitionVue>,
    /// Plateformes de largage sous voile proches de la vue (dernier message), numéros croissants.
    pub plateformes: Vec<beta1_common::protocol::PlateformeVue>,
    /// Vitesse du temps donnée au `Welcome` : 1 en partie, plus en essai local (tournage).
    pub vitesse: f32,
    /// Cadence du temps du dernier `State`, en pour cent : sous 100, le serveur ne suit plus et
    /// le temps ralentit pour tous (A-02).
    pub cadence: u8,
    /// Bâtiments occupés proches de la vue (dernier message) : occupants et zombies entrés (B-02).
    pub batiments: Vec<BatimentVue>,
    /// Tick du dernier message d'unités.
    pub tick_unites: u64,
    /// Tirs récents : (tir, tick de réception), gardés jusqu'à l'arrivée du projectile, puis
    /// [`DUREE_TIRS`] ticks.
    pub tirs: Vec<(TirVue, u64)>,
    /// Chargeurs des soldats à pied, comptés sur leurs tirs : qui recharge (E-01).
    pub chargeurs: crate::chargeurs::Chargeurs,
    /// Éclatements des obus en vol : (explosion, tick de leur arrivée), versés dans
    /// [`ClientState::explosions`] à ce tick.
    pub impacts: Vec<(ExplosionVue, u64)>,
    /// Explosions récentes : (explosion, tick de réception), gardées [`DUREE_EXPLOSIONS`] ticks.
    pub explosions: Vec<(ExplosionVue, u64)>,
    /// Pièces d'artillerie qui ont tiré (tir indirect) : numéro → (cap du dernier coup, rad
    /// depuis l'est ; tick de réception), gardées [`DUREE_POINTAGE`] ticks : la pièce reste
    /// pointée, canon haut, entre deux coups.
    pub pointages: BTreeMap<u32, (f32, u64)>,
    /// Feu des tiles proches (dernier état reçu de chacune) : cases en feu et brûlées (A-06).
    pub feux: BTreeMap<TileId, FeuTile>,
    /// Tick du message qui a porté le dernier état du feu de chaque tile (P-27 : la prévision de
    /// l'allumage nucléaire cède la place à l'état du serveur qui le contient).
    pub feux_ticks: BTreeMap<TileId, u64>,
    /// Incrémenté à chaque message de feux.
    pub version_feux: u64,
    /// Corps des tiles proches (A-16) : (case de 10 m, nombre), cases croissantes ;
    /// dessinés en tas (module `tas`).
    pub corps: BTreeMap<TileId, Vec<(u16, u16)>>,
    /// Incrémenté à chaque message de corps.
    pub version_corps: u64,
    /// Constructions et chantiers des tiles proches (dernier état reçu de chacune), numéros croissants.
    pub constructions: BTreeMap<TileId, Vec<ConstructionVue>>,
    /// Type des dernières constructions qui n'y sont plus, par numéro : l'alerte d'une destruction les nomme encore.
    pub disparues: BTreeMap<u32, u16>,
    /// Cratères et ponts touchés des tiles proches (B-05), dernier état reçu de chacune.
    pub coupures: crate::crateres::Coupures,
    /// Incrémenté à chaque message de coupures.
    pub version_coupures: u64,
    /// Colons des logements des tiles proches (A-15), dernier état reçu de chacune.
    pub habitants: BTreeMap<TileId, Logements>,
    /// Incrémenté à chaque message de logements.
    pub version_habitants: u64,
    /// Colons dehors, dans les rues des tiles proches (A-15), par tile de leur logement.
    pub dehors: BTreeMap<TileId, Vec<Passant>>,
    /// Ce qui manque aux chantiers de ces tiles, qu'aucun dépôt à leur portée n'a : à livrer.
    pub manques: BTreeMap<TileId, Vec<beta1_common::protocol::ManqueChantier>>,
    /// Derniers accusés des poses de ce client : (numéro d'arrivée, jeton, éléments, refus) ;
    /// l'interface montre ceux qu'elle n'a pas vus.
    pub accuses: Vec<Accuse>,
    /// Incrémenté à chaque message de constructions.
    pub version_constructions: u64,
    /// Dépôts proches de la vue (dernière liste reçue), numéros croissants.
    pub depots: Vec<DepotVue>,
    /// Soutes d'aviation des navires vus (pont d'envol) : elles suivent leur navire et ne servent
    /// que ce qui est sur son pont ; ni sur la carte, ni dans la liste des dépôts.
    pub soutes: Vec<DepotVue>,
    /// Cargaison des véhicules à fret suivis (G-03) : numéro → (ressource, quantité),
    /// dernière reçue de chacun ; vide : il ne porte rien.
    pub cargaisons: BTreeMap<u32, CargaisonVue>,
    /// Passagers des véhicules et des aéronefs suivis : numéro → unités à bord, dernière liste
    /// reçue de chacun (à croire seulement s'il compte des passagers).
    pub passagers: BTreeMap<u32, Vec<beta1_common::protocol::PassagerVue>>,
    /// Alertes communes (D-04), dernière liste entière reçue.
    pub alertes: Vec<AlerteVue>,
    /// Actions en cours près de la vue, et leur avancement.
    pub actions: Vec<beta1_common::protocol::ActionVue>,
    pub zones_actives: Vec<beta1_common::protocol::ZoneActive>,
    /// Organigramme (D-01) : les formations reçues.
    pub organigramme: crate::organigramme::Organigramme,
    /// Totaux de la partie (bandeau, D-04), derniers reçus.
    pub bilan: Option<beta1_common::protocol::Bilan>,
    /// État de chaque commune reçu (vue contrôle, C-02) : code → état.
    pub communes: BTreeMap<u32, beta1_common::protocol::EtatCommune>,
    /// Incrémenté quand l'état d'une commune change.
    pub version_communes: u64,
    /// Toutes les unités et tous les aéronefs du monde (C-02), dernière liste reçue :
    /// (tile, numéro) croissants ; la carte et le globe les montrent toutes.
    pub positions: Vec<PositionVue>,
    /// Change avec elles.
    pub version_positions: u64,
    /// Heure UTC (ms) d'un tick connu : (tick, heure), donnée au `Welcome`.
    pub horloge: Option<(u64, i64)>,
    /// Météo au centre de la vue (dernière reçue ; calme avant).
    pub meteo: MeteoLocale,
    /// Prévision au centre de la vue, à partir de l'heure qu'il est (dernière reçue ; vide avant).
    pub prevision: PrevisionVue,
    /// Météo du territoire de la vue (C-02), et le tick où elle a été envoyée ; `None` avant, ou sans prévision.
    pub carte_meteo: Option<(u64, CarteMeteo)>,
    /// Constructions bâties qui ont un rôle, partout (C-02), numéros croissants.
    pub installations: Vec<InstallationVue>,
    /// Épaves d'aéronefs (G-05), partout.
    pub epaves: Vec<EpaveVue>,
    /// Pistes en service (B-07), partout, références croissantes.
    pub pistes: Vec<PisteVue>,
    /// Ce que les joueurs se disent (H-03).
    pub discussion: crate::discussion::Discussion,
    /// Régiments sous contrôle exclusif (H-03).
    pub verrous: crate::verrous::Verrous,
    /// Groupements tactiques des joueurs (D-01).
    pub groupements: crate::groupements::Groupements,
    /// Consignes de tir (D-02) autres que celle par défaut, partout.
    pub consignes_tir: Vec<ConsigneTirVue>,
    /// Ce qu'il reste de la ressource cherchée ([`crate::recherche`]), derniers reçus.
    pub trouvailles: Option<Trouvailles>,
    /// Transports du monde (D-03), derniers reçus : le serveur ne les dit qu'à qui les regarde ([`crate::transports`]).
    pub transports: Option<TransportsVus>,
    /// Ce que le lien supporte, d'après le serveur (H-05).
    pub liaison: NiveauLiaison,
    /// Explosions nucléaires de la partie (P-27), toutes depuis le début.
    pub nucleaires: Vec<beta1_common::protocol::ExplosionNucleaire>,
    /// Dégâts des bâtiments par tile (P-27) : l'état de chacun, dans l'ordre de la section.
    pub degats: BTreeMap<TileId, Arc<Vec<u8>>>,
    /// Cases que le génie a dégagées des gravats d'un bâtiment effondré, par tile (B-02).
    pub deblayees: Arc<BTreeMap<TileId, Plages>>,
    /// Souffles qui ont abattu des arbres (G-05), par tile, dans leur ordre.
    pub souffles: BTreeMap<TileId, Vec<SouffleArbres>>,
    /// Feu des bâtiments par tile (P-27), pour les tiles où l'un brûle ou a brûlé.
    pub feux_bati: BTreeMap<TileId, Arc<Vec<u8>>>,
    /// Votes en cours et récents (H-04), au dernier état reçu, et son tick.
    pub votes: Vec<beta1_common::protocol::VoteVue>,
    pub tick_votes: u64,
    /// Dissuasion (G-05) : CTM, missiles des SNLE, tirs en cours.
    pub dissuasion: beta1_common::protocol::EtatDissuasion,
    /// Réponses du serveur aux demandes de ce client, pas encore montrées.
    pub reponses: Vec<Result<u32, beta1_common::protocol::RefusDemande>>,
    /// Pourquoi un ordre de ce client s'est perdu (H-02), pas encore dit au joueur.
    pub ordre_perdu: Option<beta1_common::protocol::RaisonPerdu>,
    /// Aéronefs qui n'exécutent pas un ordre de ce client, et pourquoi (B-07), pas encore dit au joueur.
    pub vols_refuses: Vec<(u32, RefusVol)>,
    /// Messages invalides reçus (ignorés).
    pub invalid: u64,
    /// Joueurs connectés, au dernier état reçu.
    pub joueurs: Option<u16>,
    /// Itinéraires des unités suivies ([`crate::itineraires`]), par numéro.
    pub itineraires: BTreeMap<u32, ItineraireRecu>,
}

/// Ticks pendant lesquels un tir reste affiché : 0,3 s.
pub const DUREE_TIRS: u64 = TICKS_PER_SECOND as u64 * 3 / 10;
/// Ticks pendant lesquels une explosion reste affichée (boule de feu, puis fumée) : 20 s.
pub const DUREE_EXPLOSIONS: u64 = 20 * TICKS_PER_SECOND as u64;
/// Ticks pendant lesquels une pièce reste pointée après son dernier coup : 90 s.
pub const DUREE_POINTAGE: u64 = 90 * TICKS_PER_SECOND as u64;
/// Constructions disparues dont on retient le type, au plus.
const DISPARUES_MAX: usize = 256;

impl Default for ClientState {
    fn default() -> Self {
        ClientState {
            status: ConnectionStatus::Connecting,
            textes: None,
            reconnexion: false,
            tick: None,
            camera: None,
            depart: None,
            catalogue: None,
            affichage: None,
            comptes: Arc::default(),
            version_comptes: 0,
            zombies: ZombiesSuivis::default(),
            densites: BTreeMap::new(),
            version_densites: 0,
            actives: None,
            unites: Vec::new(),
            aeronefs: Vec::new(),
            navires: Vec::new(),
            trains: Vec::new(),
            rang_scenario: None,
            poches: Vec::new(),
            garnisons: Default::default(),
            energie: Default::default(),
            productions: Default::default(),
            haute_mer: Default::default(),
            cales: Default::default(),
            munitions: Vec::new(),
            batiments: Vec::new(),
            plateformes: Vec::new(),
            vitesse: 1.0,
            cadence: beta1_common::protocol::CADENCE_PLEINE,
            tick_unites: 0,
            tirs: Vec::new(),
            chargeurs: Default::default(),
            impacts: Vec::new(),
            explosions: Vec::new(),
            pointages: BTreeMap::new(),
            feux: BTreeMap::new(),
            feux_ticks: BTreeMap::new(),
            version_feux: 0,
            corps: BTreeMap::new(),
            version_corps: 0,
            constructions: BTreeMap::new(),
            disparues: BTreeMap::new(),
            coupures: BTreeMap::new(),
            version_coupures: 0,
            habitants: BTreeMap::new(),
            version_habitants: 0,
            dehors: BTreeMap::new(),
            manques: BTreeMap::new(),
            accuses: Vec::new(),
            version_constructions: 0,
            depots: Vec::new(),
            soutes: Vec::new(),
            cargaisons: BTreeMap::new(),
            passagers: BTreeMap::new(),
            alertes: Vec::new(),
            actions: Vec::new(),
            zones_actives: Vec::new(),
            organigramme: crate::organigramme::Organigramme::default(),
            bilan: None,
            communes: BTreeMap::new(),
            version_communes: 0,
            positions: Vec::new(),
            version_positions: 0,
            horloge: None,
            meteo: MeteoLocale::CALME,
            prevision: PrevisionVue::AUCUNE,
            carte_meteo: None,
            installations: Vec::new(),
            epaves: Vec::new(),
            pistes: Vec::new(),
            discussion: crate::discussion::Discussion::default(),
            verrous: crate::verrous::Verrous::default(),
            groupements: Default::default(),
            consignes_tir: Vec::new(),
            trouvailles: None,
            transports: None,
            liaison: NiveauLiaison::Libre,
            nucleaires: Vec::new(),
            degats: BTreeMap::new(),
            deblayees: Arc::default(),
            souffles: BTreeMap::new(),
            feux_bati: BTreeMap::new(),
            votes: Vec::new(),
            tick_votes: 0,
            dissuasion: Default::default(),
            reponses: Vec::new(),
            ordre_perdu: None,
            vols_refuses: Vec::new(),
            invalid: 0,
            joueurs: None,
            itineraires: BTreeMap::new(),
        }
    }
}

/// Accusé d'une pose : (numéro d'arrivée, jeton, éléments, refus (rang, raison)).
pub type Accuse = (u64, u16, u16, Vec<(u16, beta1_common::protocol::RefusChantier)>);

/// Premier message à envoyer.
pub fn hello() -> Vec<u8> {
    ClientMessage::Hello { fingerprint: FINGERPRINT }.encode()
}

/// Chantiers à poser (CONSTRUCTIONS.md) : un élément, une ligne ou un plan, en un ordre par
/// part de [`MAX_ELEMENTS_POSE`](beta1_common::protocol::MAX_ELEMENTS_POSE) éléments, dans
/// l'ordre (un élément empilé après celui du dessous) ; le seul ordre possible sans unité. Toutes
/// les parts portent la zone de la pose entière : les unités données (triées, sans doublon, 256 au
/// plus) qui savent bâtir y vont. `anciens` : ce que la pose déplace, à démonter dans la même zone. Chaque part a son jeton, à partir de `jeton` : l'accusé du serveur
/// le rend.
pub fn construire(mut unites: Vec<u32>, elements: &[ElementPose], anciens: &[ElementPose], jeton: u16) -> Vec<Vec<u8>> {
    unites.sort_unstable();
    unites.dedup();
    unites.truncate(beta1_common::protocol::MAX_UNITES_ORDRE);
    let tous = [elements, anciens].concat();
    let Some(zone) = beta1_common::protocol::ZonePose::de(&tous) else { return Vec::new() };
    elements
        .chunks(beta1_common::protocol::MAX_ELEMENTS_POSE)
        .enumerate()
        .map(|(k, part)| {
            let consigne = beta1_common::protocol::Consigne::Construire {
                elements: part.to_vec(),
                zone,
                jeton: jeton.wrapping_add(k as u16),
            };
            ClientMessage::Ordre { unites: unites.clone(), consigne }.encode()
        })
        .collect()
}

/// Ordre à une formation (D-01) : son chef le décompose, sur le serveur.
pub fn ordre_formation(formation: u32, consigne: beta1_common::protocol::Consigne) -> Vec<u8> {
    ClientMessage::OrdreFormation { formation, consigne }.encode()
}

/// Ordre à des unités (D-02) : numéros triés, sans doublon, 256 au plus ; `None` sans unité, si la consigne
/// en demande.
pub fn ordre(mut unites: Vec<u32>, consigne: beta1_common::protocol::Consigne) -> Option<Vec<u8>> {
    unites.sort_unstable();
    unites.dedup();
    unites.truncate(beta1_common::protocol::MAX_UNITES_ORDRE);
    (!unites.is_empty() || consigne.sans_unite()).then(|| ClientMessage::Ordre { unites, consigne }.encode())
}

/// Garde le dernier état reçu d'une tile ; vide, il n'y a plus rien à y garder.
fn garder<T>(de: &mut BTreeMap<TileId, T>, tile: TileId, etat: T, vide: impl Fn(&T) -> bool) {
    if vide(&etat) {
        de.remove(&tile);
    } else {
        de.insert(tile, etat);
    }
}

impl ClientState {
    /// Retient le type des constructions de `tile` qui ne sont plus dans sa nouvelle `liste`.
    fn retenir_disparues(&mut self, tile: TileId, liste: &[ConstructionVue]) {
        let avant = self.constructions.get(&tile).into_iter().flatten();
        let parties = avant.filter(|c| !liste.iter().any(|x| x.numero == c.numero));
        self.disparues.extend(parties.map(|c| (c.numero, c.genre)));
        while self.disparues.len() > DISPARUES_MAX {
            self.disparues.pop_first();
        }
    }

    /// Garde le dernier état des tiles proches : corps, constructions, coupures, logements habités, colons dehors.
    fn garder_tiles(&mut self, m: ServerMessage) {
        match m {
            ServerMessage::Corps { tiles, .. } => {
                for t in tiles {
                    garder(&mut self.corps, t.tile, t.cases, Vec::is_empty);
                }
                self.version_corps += 1;
            }
            ServerMessage::Constructions { tiles, .. } => {
                for t in tiles {
                    self.retenir_disparues(t.tile, &t.liste);
                    garder(&mut self.manques, t.tile, t.manques, Vec::is_empty);
                    garder(&mut self.constructions, t.tile, t.liste, Vec::is_empty);
                }
                self.version_constructions += 1;
            }
            ServerMessage::Coupures { tiles, .. } => {
                for t in tiles {
                    garder(&mut self.coupures, t.tile, t, |t| t.crateres.is_empty() && t.ponts.is_empty());
                }
                self.version_coupures += 1;
            }
            ServerMessage::Habitants { tiles, .. } => {
                for t in tiles {
                    garder(&mut self.habitants, t.tile, t.logements, Vec::is_empty);
                }
                self.version_habitants += 1;
            }
            ServerMessage::Passants { tick, tiles } => {
                let marche = self.catalogue.as_ref().and_then(|c| c.colons()).map_or(1.0, |r| r.marche);
                self.dehors.extend(tiles.into_iter().map(|t| (t.tile, t.passants)));
                // Aucun message ne dit qu'ils sont arrivés, ni qu'on ne les suit plus.
                self.dehors.retain(|_, l| {
                    l.retain(|p| secondes(p.depart) + f64::from(p.trajet.longueur() / marche) > secondes(tick));
                    !l.is_empty()
                });
            }
            _ => {}
        }
    }

    /// Garde le dernier état de ce qui ne dépend pas de la vue : unités et navires de tout le pays, ses lieux, ses
    /// constructions utiles, son temps, la dissuasion, la ressource cherchée.
    fn garder_pays(&mut self, m: ServerMessage) {
        match m {
            ServerMessage::Positions { positions, .. } => {
                self.positions = positions;
                self.version_positions += 1;
                self.haute_mer.positions_recues();
            }
            ServerMessage::Traversees { tick, navires } => self.haute_mer.recevoir(tick, navires),
            ServerMessage::Cales { navires, .. } => {
                self.cales = navires.into_iter().map(|x| (x.numero, x)).collect();
            }
            ServerMessage::Poches { poches, .. } => self.poches = poches,
            ServerMessage::Garnisons { lieux, .. } => {
                self.garnisons = lieux.iter().map(|g| ((g.categorie, g.rang), g.nombre)).collect();
            }
            ServerMessage::Energie { centrales, secours, .. } => self.energie.recevoir(centrales, &secours),
            ServerMessage::Production { sites, .. } => {
                self.productions = sites.into_iter().map(|v| ((v.categorie, v.rang), v)).collect();
            }
            ServerMessage::Nucleaire { explosions } => self.nucleaires = explosions,
            ServerMessage::Votes { tick, votes } => (self.tick_votes, self.votes) = (tick, votes),
            ServerMessage::Dissuasion(d) => self.dissuasion = d,
            ServerMessage::Controle { bilan, communes, .. } => {
                self.bilan = Some(bilan);
                self.version_communes += u64::from(!communes.is_empty());
                self.communes.extend(communes.into_iter().map(|c| (c.code, c)));
            }
            ServerMessage::CarteMeteo { tick, carte } => self.carte_meteo = Some((tick, carte)),
            ServerMessage::Installations { installations, .. } => self.installations = installations,
            ServerMessage::Epaves { epaves } => self.epaves = epaves,
            ServerMessage::Pistes { pistes } => self.pistes = pistes,
            ServerMessage::ConsignesTir { groupes } => self.consignes_tir = groupes,
            ServerMessage::Trouvailles { trouvailles, .. } => self.trouvailles = Some(trouvailles),
            ServerMessage::Transports { transports, .. } => self.transports = Some(transports),
            ServerMessage::Liaison { niveau } => self.liaison = niveau,
            _ => {}
        }
    }

    /// Secondes de jeu par seconde réelle : la vitesse de l'essai, à la cadence du serveur.
    pub fn vitesse_du_temps(&self) -> f32 {
        self.vitesse.max(1.0) * f32::from(self.cadence) / 100.0
    }

    /// Ce qu'on ne connaît que de loin : par une position sur la carte ou le globe, ou en haute mer.
    pub fn de_loin(&self) -> BTreeSet<u32> {
        self.positions.iter().map(|p| p.numero).chain(self.haute_mer.numeros()).collect()
    }

    /// Unités parmi `choisies` encore à bord d'un navire (G-06), par navire : rien ne les montre, l'organigramme seul
    /// les connaît.
    pub fn embarquees(&self, choisies: &BTreeSet<u32>) -> BTreeMap<u32, Vec<u32>> {
        let mut par: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let a_bord = self.organigramme.embarquees(choisies);
        if a_bord.is_empty() {
            return par;
        }
        // Déjà à terre, celles de sa formation qu'on voit.
        let vues: BTreeSet<u32> = self.unites.iter().map(|u| u.numero).chain(self.de_loin()).collect();
        for (unite, navire) in a_bord.into_iter().filter(|(u, _)| !vues.contains(u)) {
            par.entry(navire).or_default().push(unite);
        }
        par
    }

    /// Unités parmi `choisies` à bord d'un véhicule ou d'un aéronef : de même, l'organigramme seul les connaît ; il oublie
    /// les morts.
    pub fn a_bord_de_vehicules(&self, choisies: &BTreeSet<u32>) -> Vec<u32> {
        let mut dedans: BTreeSet<u32> =
            choisies.iter().copied().filter(|u| self.organigramme.formation_de(*u).is_some()).collect();
        if dedans.is_empty() {
            return Vec::new();
        }
        let proches = self.unites.iter().map(|u| u.numero).chain(self.aeronefs.iter().map(|a| a.numero));
        let proches = proches.chain(self.navires.iter().map(|n| n.numero)).chain(self.trains.iter().map(|t| t.numero));
        proches.for_each(|n| {
            dedans.remove(&n);
        });
        for n in self.organigramme.embarquees(choisies).into_keys() {
            dedans.remove(&n);
        }
        // Le plus souvent, on les connaît tous : la carte entière ne se parcourt pas à chaque image.
        if !dedans.is_empty() {
            for n in self.positions.iter().map(|p| p.numero).chain(self.haute_mer.numeros()) {
                dedans.remove(&n);
            }
        }
        dedans.into_iter().collect()
    }

    /// Unités choisies à bord d'un navire, d'un véhicule ou d'un aéronef, si toute la sélection est une formation (D-01) :
    /// elles font son ordre. Des hommes pris un par un, eux, ne le recevraient pas.
    pub fn a_bord_en_formation(&self, choisies: &BTreeSet<u32>) -> Vec<u32> {
        let mut v: Vec<u32> = self.embarquees(choisies).into_values().flatten().collect();
        v.extend(self.a_bord_de_vehicules(choisies));
        if v.is_empty() || self.organigramme.choisie(choisies).is_none() {
            return Vec::new();
        }
        v
    }

    /// Le scénario que joue le serveur, une fois connus le catalogue et l'état du serveur.
    pub fn scenario(&self) -> Option<&Scenario> {
        self.catalogue.as_ref()?.contenu().scenarios.get(self.rang_scenario?)
    }

    /// Nom propre du navire de rang `rang` dans le scénario (« Tonnerre ») ; vide : il n'en a pas.
    pub fn nom_navire(&self, rang: u16) -> Option<String> {
        self.scenario()?.navires.get(usize::from(rang)).map(|n| n.nom.clone())
    }

    /// Nom d'une unité, d'un aéronef, d'un train ou d'un navire, où qu'il soit : un navire de près ou en haute mer a le
    /// sien, sinon son type. `None` : on ne le connaît pas, ou plus.
    pub fn nom_de(&self, textes: &Textes, n: u32) -> Option<String> {
        let c = self.catalogue.as_ref()?;
        let en_vue = self.navires.iter().find(|x| x.numero == n).map(|x| (x.rang, x.genre));
        if let Some((rang, genre)) = en_vue.or_else(|| self.haute_mer.traversee(n).map(|x| (x.rang, x.genre))) {
            let propre = self.nom_navire(rang).filter(|nom| !nom.is_empty());
            return Some(propre.unwrap_or_else(|| textes.nom_navire(c, genre)));
        }
        if let Some(u) = self.unites.iter().find(|x| x.numero == n) {
            return Some(textes.nom_unite(c, u.genre));
        }
        if let Some(genre) = self.genre_train(n) {
            return Some(textes.nom_train(c, genre));
        }
        let p = self.positions.iter().find(|x| x.numero == n)?;
        Some(match p.sorte {
            Sorte::Unite => textes.nom_unite(c, p.genre),
            Sorte::Aeronef => textes.nom_aeronef(c, p.genre),
            Sorte::Navire => textes.nom_navire(c, p.genre),
            Sorte::Train => textes.nom_train(c, p.genre),
        })
    }

    /// Nom de la formation `f` (D-01), avec celles au-dessus d'elle si `complet`. Un groupe naval, une patrouille ou un
    /// groupe ad hoc n'a qu'un numéro : le nom de son premier membre dit duquel il s'agit (« 1er groupe naval · Charles
    /// de Gaulle », « Groupe 11 · Griffon »).
    pub fn nom_de_formation(&self, textes: &Textes, f: u32, complet: bool) -> String {
        let (o, c) = (&self.organigramme, self.catalogue.as_ref());
        let nom = if complet { o.nom(f, c, textes) } else { majuscule(&o.nom_court(f, c, textes)) };
        let ad_hoc = |x: &FormationVue| x.echelon == Echelon::Groupe && x.modele.is_none() && x.ordinal == 0;
        let sans_nom = o.formations.get(&f).filter(|x| !x.echelon.a_terre() || ad_hoc(x));
        match sans_nom.and_then(|x| self.nom_de(textes, x.membres.cases().next()?)) {
            Some(premier) => format!("{nom} · {premier}"),
            None => nom,
        }
    }

    /// La sélection `tous`, telle que l'organigramme la lit : ses navires et ses aéronefs peuvent n'être d'aucune
    /// formation, et n'entrent pas dans n'importe laquelle.
    pub fn choix<'a>(&self, tous: &'a BTreeSet<u32>) -> Choix<'a> {
        let au_loin = |sorte: Sorte| self.positions.iter().filter(move |p| p.sorte == sorte).map(|p| p.numero);
        let parmi = |numeros: &mut dyn Iterator<Item = u32>| numeros.filter(|n| tous.contains(n)).collect();
        let traversees = tous.iter().copied().filter(|n| self.haute_mer.traversee(*n).is_some());
        let en_vue = self.navires.iter().map(|x| x.numero);
        Choix {
            tous,
            navires: parmi(&mut en_vue.chain(au_loin(Sorte::Navire)).chain(traversees)),
            aeronefs: parmi(&mut self.aeronefs.iter().map(|x| x.numero).chain(au_loin(Sorte::Aeronef))),
        }
    }

    /// Type du navire `numero`, en vue, au loin sur la carte ou en haute mer.
    pub fn genre_navire(&self, numero: u32) -> Option<u16> {
        let en_vue = self.navires.iter().find(|n| n.numero == numero).map(|n| n.genre);
        let au_loin = || self.genre_au_loin(Sorte::Navire, numero);
        en_vue.or_else(au_loin).or_else(|| self.haute_mer.traversee(numero).map(|t| t.genre))
    }

    /// Consigne de tir de l'unité, de l'aéronef ou du navire `numero` (D-02).
    pub fn consigne_tir(&self, numero: u32) -> ConsigneTir {
        self.consignes_tir.iter().find(|g| g.unites.contient(numero)).map(|g| g.consigne).unwrap_or_default()
    }

    /// Trains parmi ces numéros, en vue ou non : ils ne vont que d'une gare à l'autre (D-03).
    pub fn trains_parmi(&self, numeros: &BTreeSet<u32>) -> Vec<u32> {
        numeros.iter().copied().filter(|n| self.genre_train(*n).is_some()).collect()
    }

    /// L'unité `u` sait-elle bâtir le type `t` ? Son métier, et son régiment si le chantier en veut un.
    pub fn sait_batir(&self, t: &TypeConstruction, u: &UniteVue) -> bool {
        t.batie_par(IdUnite(u.genre), self.organigramme.regiment_de(u.numero))
    }

    /// Type du train `numero`, en vue ou au loin sur la carte.
    pub fn genre_train(&self, numero: u32) -> Option<u16> {
        let en_vue = self.trains.iter().find(|t| t.numero == numero).map(|t| t.genre);
        en_vue.or_else(|| self.genre_au_loin(Sorte::Train, numero))
    }

    /// Type de ce qui est au loin sur la carte sous le numéro `numero`, si c'est de la sorte `sorte`.
    fn genre_au_loin(&self, sorte: Sorte, numero: u32) -> Option<u16> {
        self.positions.iter().find(|p| p.numero == numero && p.sorte == sorte).map(|p| p.genre)
    }

    /// Garde l'accusé d'une pose, avec les seize derniers : l'interface montre ceux qu'elle n'a pas vus.
    fn noter_accuse(&mut self, jeton: u16, elements: u16, refus: Vec<(u16, beta1_common::protocol::RefusChantier)>) {
        let serie = self.accuses.last().map_or(1, |a| a.0 + 1);
        self.accuses.push((serie, jeton, elements, refus));
        if self.accuses.len() > 16 {
            self.accuses.remove(0);
        }
    }

    /// Contenu du jeu reçu au `Welcome`.
    fn recevoir_contenu(&mut self, catalogue: &[u8], affichage: &[u8]) {
        // Un catalogue illisible est un défaut du serveur : on le compte, la carte reste utilisable.
        self.catalogue = Catalogue::decode(catalogue).ok();
        // Affichage illisible : pas de bâtiments, le reste fonctionne.
        self.affichage = Affichage::decode(affichage).ok();
        let illisibles = [self.catalogue.is_none(), self.affichage.is_none()];
        self.invalid += illisibles.into_iter().map(u64::from).sum::<u64>();
    }

    /// Le bâtiment de rang `i` de la tile `t` n'est ni en feu, ni brûlé, ni effondré : on peut y entrer
    /// (A-06, B-02).
    pub fn habitable(&self, t: TileId, i: usize) -> bool {
        let etat = |x: &BTreeMap<TileId, Arc<Vec<u8>>>| x.get(&t).and_then(|v| v.get(i)).copied().unwrap_or(0);
        etat(&self.feux_bati) == BATIMENT_SANS_FEU && etat(&self.degats) != BATIMENT_EFFONDRE
    }

    /// Ce qui bouge sous la caméra, en différences avec le message précédent (H-05).
    fn recevoir_unites(&mut self, m: ServerMessage) {
        let ServerMessage::Unites {
            tick,
            unites,
            aeronefs,
            navires,
            trains,
            tirs,
            explosions,
            munitions,
            plateformes,
            batiments,
        } = m
        else {
            return;
        };
        unites.recevoir(&mut self.unites);
        aeronefs.recevoir(&mut self.aeronefs);
        navires.recevoir(&mut self.navires);
        trains.recevoir(&mut self.trains);
        (self.plateformes, self.munitions) = (plateformes, munitions);
        if let Some(occupes) = batiments {
            self.batiments = occupes;
        }
        self.tick_unites = tick;
        self.recevoir_tirs(tick, tirs, explosions);
    }

    /// Applique un message du serveur.
    pub fn receive(&mut self, bytes: &[u8]) {
        match (ServerMessage::decode(bytes), self.status) {
            (
                Ok(ServerMessage::Welcome { tick, heure, vitesse, camera, depart, catalogue, affichage }),
                ConnectionStatus::Connecting,
            ) => {
                self.status = ConnectionStatus::Connected;
                self.vitesse = f32::from(vitesse.max(1));
                self.tick = Some(tick);
                self.horloge = Some((tick, heure));
                self.camera = Some(camera);
                self.depart = Some(depart);
                self.recevoir_contenu(&catalogue, &affichage);
            }
            (Ok(ServerMessage::Rejected { reason }), ConnectionStatus::Connecting) => {
                self.status = ConnectionStatus::Rejected(reason)
            }
            (Ok(ServerMessage::State { tick, joueurs, cadence }), ConnectionStatus::Connected) => {
                self.tick = Some(tick);
                self.joueurs = Some(joueurs);
                self.cadence = cadence;
            }
            (
                Ok(ServerMessage::Zombies { tick, ancre, total, retraits, poses, corrections }),
                ConnectionStatus::Connected,
            ) => self.zombies.recevoir((tick, total), ancre, &retraits, &poses, &corrections),
            (Ok(ServerMessage::Densites { tiles, .. }), ConnectionStatus::Connected) => {
                self.densites.extend(tiles.into_iter().map(|t| (t.tile, t.niveaux)));
                self.version_densites += 1;
            }
            (Ok(m @ ServerMessage::Unites { .. }), ConnectionStatus::Connected) => self.recevoir_unites(m),
            (Ok(ServerMessage::Itineraires { itineraires, .. }), ConnectionStatus::Connected) => {
                for i in itineraires {
                    let unite = self.unites.iter().find(|u| u.numero == i.numero).map(|u| u.pos);
                    let navire = || self.navires.iter().find(|n| n.numero == i.numero).map(|n| n.pos);
                    let depart = unite.or_else(navire);
                    self.itineraires.insert(i.numero, ItineraireRecu::new(i, depart));
                }
            }
            (Ok(ServerMessage::Feux { tick, tiles }), ConnectionStatus::Connected) => {
                for t in tiles {
                    self.feux_ticks.insert(t.tile, tick);
                    self.feux.insert(t.tile, t);
                }
                self.version_feux += 1;
            }
            (
                Ok(
                    m @ (ServerMessage::Corps { .. }
                    | ServerMessage::Constructions { .. }
                    | ServerMessage::Coupures { .. }
                    | ServerMessage::Habitants { .. }
                    | ServerMessage::Passants { .. }),
                ),
                ConnectionStatus::Connected,
            ) => self.garder_tiles(m),
            (Ok(ServerMessage::AccusePose { jeton, elements, refus }), ConnectionStatus::Connected) => {
                self.noter_accuse(jeton, elements, refus)
            }
            (Ok(ServerMessage::Depots { depots, .. }), ConnectionStatus::Connected) => {
                (self.soutes, self.depots) = depots.into_iter().partition(|d| d.navire.is_some());
            }
            (Ok(ServerMessage::Cargaisons { cargaisons, .. }), ConnectionStatus::Connected) => {
                for c in cargaisons {
                    self.cargaisons.insert(c.numero, c);
                }
            }
            (Ok(ServerMessage::Passagers { vehicules, .. }), ConnectionStatus::Connected) => {
                for v in vehicules {
                    self.passagers.insert(v.numero, v.unites);
                }
            }
            (Ok(ServerMessage::Actions { unites, zones, .. }), ConnectionStatus::Connected) => {
                (self.actions, self.zones_actives) = (unites, zones);
            }
            (Ok(ServerMessage::Alertes { alertes, .. }), ConnectionStatus::Connected) => self.alertes = alertes,
            (Ok(ServerMessage::Organigramme { formations, .. }), ConnectionStatus::Connected) => {
                self.organigramme.recevoir(formations);
                self.verrous.colorier(&self.organigramme, &self.groupements);
            }
            (Ok(ServerMessage::Actives(v)), ConnectionStatus::Connected) => self.actives = Some(v),
            (Ok(ServerMessage::Meteo { meteo, .. }), ConnectionStatus::Connected) => self.meteo = meteo,
            (Ok(ServerMessage::Prevision(v)), ConnectionStatus::Connected) => self.prevision = v,
            (
                Ok(
                    m @ (ServerMessage::Controle { .. }
                    | ServerMessage::Positions { .. }
                    | ServerMessage::Traversees { .. }
                    | ServerMessage::Cales { .. }
                    | ServerMessage::Poches { .. }
                    | ServerMessage::Garnisons { .. }
                    | ServerMessage::Energie { .. }
                    | ServerMessage::Production { .. }
                    | ServerMessage::Nucleaire { .. }
                    | ServerMessage::Votes { .. }
                    | ServerMessage::Dissuasion(_)
                    | ServerMessage::CarteMeteo { .. }
                    | ServerMessage::Installations { .. }
                    | ServerMessage::Epaves { .. }
                    | ServerMessage::Pistes { .. }
                    | ServerMessage::ConsignesTir { .. }
                    | ServerMessage::Trouvailles { .. }
                    | ServerMessage::Transports { .. }
                    | ServerMessage::Liaison { .. }),
                ),
                ConnectionStatus::Connected,
            ) => self.garder_pays(m),
            (Ok(ServerMessage::AccuseDemande { reponse }), ConnectionStatus::Connected) => self.reponses.push(reponse),
            (Ok(ServerMessage::OrdrePerdu { raison }), ConnectionStatus::Connected) => self.ordre_perdu = Some(raison),
            (Ok(ServerMessage::VolRefuse { aeronef, refus }), ConnectionStatus::Connected) => {
                self.vols_refuses.push((aeronef, refus))
            }
            (Ok(ServerMessage::Paroles { paroles }), ConnectionStatus::Connected) => self.discussion.recevoir(paroles),
            (Ok(ServerMessage::Verrous { verrous }), ConnectionStatus::Connected) => {
                self.verrous.recevoir(verrous, self.tick.unwrap_or(0), &self.organigramme, &self.groupements);
            }
            (Ok(ServerMessage::Groupements { groupements }), ConnectionStatus::Connected) => {
                self.groupements.recevoir(groupements);
                self.verrous.colorier(&self.organigramme, &self.groupements);
            }
            // L'administrateur exclut ce joueur en pleine partie.
            (Ok(ServerMessage::Rejected { reason: RejectReason::Exclu }), ConnectionStatus::Connected) => {
                self.status = ConnectionStatus::Rejected(RejectReason::Exclu);
            }
            (Ok(ServerMessage::Degats { tiles, .. }), ConnectionStatus::Connected) => {
                tiles.into_iter().for_each(|t| self.recevoir_degats(t));
            }
            (Ok(ServerMessage::Comptes { tiles, .. }), ConnectionStatus::Connected) => {
                // On garde tout ce que le serveur envoie, départ compris : il ne renvoie
                // une tile revenue au départ qu'une fois.
                Arc::make_mut(&mut self.comptes).extend(tiles);
                self.version_comptes += 1;
            }
            // Message valide hors de propos, ou invalide : ignoré, compté.
            _ => self.invalid += 1,
        }
    }

    /// Tirs et explosions d'un tick : pièces pointées, obus en vol jusqu'à leur éclatement, ce qui est fini oublié.
    fn recevoir_tirs(&mut self, tick: u64, tirs: Vec<TirVue>, explosions: Vec<ExplosionVue>) {
        let catalogue = self.catalogue.as_ref();
        self.tirs.retain(|(x, t)| t + catalogue.map_or(0, |c| ticks_de_vol(c, x)) + DUREE_TIRS > tick);
        // Départ d'un coup d'artillerie : la pièce qui l'a tiré reste pointée.
        for t in &tirs {
            let indirect = self
                .catalogue
                .as_ref()
                .and_then(|c| c.armes().get(usize::from(t.arme)))
                .is_some_and(|a| a.indirect.is_some());
            if indirect && let Some((n, cap)) = pointage(&self.unites, t) {
                self.pointages.insert(n, (cap, tick));
            }
        }
        self.pointages.retain(|_, (_, t)| *t + DUREE_POINTAGE > tick);
        // Obus explosif : un éclatement au point d'impact, à la taille de son rayon d'effet,
        // quand l'obus y arrive (le serveur le fait éclater à ce tick).
        if let Some(c) = self.catalogue.as_ref() {
            for t in &tirs {
                let r = rayon_tir(c, t);
                if r > 0.0 {
                    let rayon = r.round().clamp(1.0, f32::from(u16::MAX)) as u16;
                    let x = ExplosionVue { pos: t.vers(), rayon, incendiaire: false };
                    self.impacts.push((x, tick + ticks_de_vol(c, t)));
                }
            }
        }
        if let Some(c) = self.catalogue.as_ref() {
            self.chargeurs.compter(c, &self.unites, &tirs, tick);
        }
        self.tirs.extend(tirs.into_iter().map(|x| (x, tick)));
        self.explosions.retain(|(_, t)| t + DUREE_EXPLOSIONS > tick);
        let arrives = self.impacts.iter().filter(|(_, a)| *a <= tick).map(|(x, _)| (*x, tick));
        self.explosions.extend(arrives.collect::<Vec<_>>());
        self.impacts.retain(|(_, a)| *a > tick);
        self.explosions.extend(explosions.into_iter().map(|x| (x, tick)));
    }

    /// Dégâts d'une tile : état et feu de ses bâtiments, arbres abattus, cases dégagées de leurs gravats.
    fn recevoir_degats(&mut self, t: DegatsTile) {
        if t.feux.iter().any(|&f| f > 0) {
            self.feux_bati.insert(t.tile, Arc::new(t.feux));
        } else {
            self.feux_bati.remove(&t.tile);
        }
        self.degats.insert(t.tile, Arc::new(t.etats));
        self.souffles.insert(t.tile, t.souffles);
        // Changées seulement : ce qui les montre se refait à chaque nouvel `Arc`.
        if self.deblayees.get(&t.tile).unwrap_or(&Plages::default()) != &t.deblayees {
            Arc::make_mut(&mut self.deblayees).insert(t.tile, t.deblayees);
        }
    }
    /// Heure UTC (ms) du dernier tick reçu, plus `secondes` ; `None` avant le `Welcome`.
    pub fn heure(&self, secondes: f32) -> Option<i64> {
        let (t0, h0) = self.horloge?;
        let t = self.tick.unwrap_or(t0);
        let ms = (t as i64 - t0 as i64) * 1000 / i64::from(TICKS_PER_SECOND);
        Some(h0 + ms + (secondes * 1000.0) as i64)
    }
    /// Oublie les densités des tiles à plus de `distance` mètres de `centre`.
    pub fn oublier_densites(&mut self, centre: Pos, distance: f32) {
        self.densites.retain(|t, _| proche(*t, centre, distance));
    }

    /// Les densités des tiles à moins de `distance` m de `centre` : celles que garde [`oublier_densites`](Self::oublier_densites).
    pub fn densites_proches(&self, centre: Pos, distance: f32) -> BTreeMap<TileId, &Vec<u8>> {
        self.densites.iter().filter(|(t, _)| proche(**t, centre, distance)).map(|(t, n)| (*t, n)).collect()
    }

    /// Rayon dans lequel les zombies sont dessinés un par un (m depuis `centre`) :
    /// tout le kilomètre si tous sont suivis, sinon jusqu'au plus lointain suivi.
    pub fn rayon_individuel(&self, centre: Pos) -> f32 {
        let z = &self.zombies;
        if z.estimes.is_empty() || z.total as usize <= z.estimes.len() {
            return beta1_common::protocol::RAYON_MAX;
        }
        z.positions(0.0).map(|p| centre.distance(p)).fold(0.0, f32::max)
    }

    /// Connexion fermée ; un refus, que le serveur fait suivre d'une fermeture, garde sa raison.
    pub fn close(&mut self, r: Rupture) {
        if !matches!(self.status, ConnectionStatus::Rejected(_)) {
            self.status = ConnectionStatus::Closed(r);
        }
    }
    /// Ligne d'état affichée au joueur.
    pub fn status_line(&self) -> String {
        match self.status {
            ConnectionStatus::Connecting => "Connexion au serveur…".to_owned(),
            ConnectionStatus::Connected => match self.tick {
                Some(t) => {
                    let z = &self.zombies;
                    let vus = if z.total as usize > z.estimes.len() {
                        format!("{} suivis sur {} à moins de 1 km", zombies(z.estimes.len() as u32), z.total)
                    } else {
                        format!("{} à moins de 1 km", zombies(z.total))
                    };
                    let unites = match self.unites.len() {
                        0 => String::new(),
                        1 => ", 1 unité".to_owned(),
                        n => format!(", {n} unités"),
                    };
                    format!(
                        "Connecté, tick {t} ({:.1} s de jeu) : {vus}{unites}",
                        t as f64 / f64::from(TICKS_PER_SECOND)
                    )
                }
                None => "Connecté".to_owned(),
            },
            ConnectionStatus::Rejected(r) => refus(r).to_owned(),
            ConnectionStatus::Closed(_) if self.reconnexion => "Connexion perdue, reconnexion…".to_owned(),
            ConnectionStatus::Closed(r) => r.texte().to_owned(),
        }
    }
}

/// « 1 zombie », « 2 zombies ».
fn zombies(n: u32) -> String {
    if n < 2 { format!("{n} zombie") } else { format!("{n} zombies") }
}

/// Rayon d'effet (m) de la munition tirée par `t` (0 : une balle, un obus flèche).
pub fn rayon_tir(c: &Catalogue, t: &TirVue) -> f32 {
    c.armes()
        .get(usize::from(t.arme))
        .and_then(|a| a.munitions.get(usize::from(t.munition)))
        .map_or(0.0, |m| m.rayon_effet)
}

/// Tile où rien ne brûle ni n'a brûlé.
pub(crate) fn sans_feu(tile: TileId) -> FeuTile {
    let rien = Plages::default;
    FeuTile { tile, en_feu: rien(), brulees: rien(), mouillees: rien(), retardant: rien(), objets: Vec::new() }
}

/// Munition tirée par `t`.
pub fn munition_tir<'a>(c: &'a Catalogue, t: &TirVue) -> Option<&'a beta1_common::catalogue::MunitionArme> {
    c.armes().get(usize::from(t.arme)).and_then(|a| a.munitions.get(usize::from(t.munition)))
}

/// Ticks de vol du coup `t`, comme au serveur : du tireur (et sa hauteur) au point visé, à la
/// vitesse de sa munition ; 0 sans vitesse (tir indirect).
pub fn ticks_de_vol(c: &Catalogue, t: &TirVue) -> u64 {
    let v = munition_tir(c, t).map_or(0.0, |m| m.vitesse);
    let d = t.de.distance(t.vers()).hypot(f32::from(t.hauteur));
    if v > 0.0 { (d / v * TICKS_PER_SECOND as f32).round().max(0.0) as u64 } else { 0 }
}

/// Pièce qui a tiré `t` : l'unité la plus proche de son départ, à moins de 6 m, et le cap du
/// coup (rad, depuis l'est, sens direct).
pub fn pointage(unites: &[UniteVue], t: &TirVue) -> Option<(u32, f32)> {
    let u = unites
        .iter()
        .map(|u| (u.pos.distance(t.de), u))
        .filter(|(d, _)| *d < 6.0)
        .min_by(|a, b| a.0.total_cmp(&b.0))?
        .1;
    let v = t.de.vector_to(t.vers());
    Some((u.numero, v[1].atan2(v[0])))
}

/// Le type d'unité `genre` a une arme à tir indirect : une pièce d'artillerie.
pub fn artillerie(c: &Catalogue, genre: u16) -> bool {
    c.unites()
        .get(usize::from(genre))
        .is_some_and(|t| t.armes.iter().any(|d| c.arme(d.arme).is_some_and(|a| a.indirect.is_some())))
}

/// Plus grand rayon d'effet des munitions d'une arme : un canon, s'il est positif.
pub fn rayon_max(a: &beta1_common::catalogue::TypeArme) -> f32 {
    a.munitions.iter().map(|m| m.rayon_effet).fold(0.0, f32::max)
}

/// Le centre de la tile est à `distance` m de `centre` au plus.
fn proche(tile: TileId, centre: Pos, distance: f32) -> bool {
    centre.distance(Pos { tile, local: [0.0, 0.0] }) <= distance
}

/// Avance le temps du jeu de l'image, à la vitesse du temps en vigueur.
pub(crate) fn avancer_temps_du_jeu(state: Res<StateRes>, temps: Res<Time>, mut jeu: ResMut<TempsDuJeu>) {
    jeu.0 += temps.delta_secs() * state.0.vitesse_du_temps();
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn pose_en_parts_et_accuses() {
        use beta1_common::protocol::{Consigne, MAX_ELEMENTS_POSE, RefusChantier};
        let p = Pos { tile: beta1_common::geo::TileId { ix: 396, iy: 6931 }, local: [0.0; 2] };
        let e = ElementPose { construction: 1, pos: p, cap: 0, niveau: 0 };
        // Une ligne de plus de MAX_ELEMENTS_POSE éléments : deux ordres, deux jetons, une zone, qui
        // couvre aussi l'élément à 300 m de l'autre part.
        let mut elements = vec![e; MAX_ELEMENTS_POSE + 2];
        elements[0].pos = p.offset([300.0, 0.0]);
        let zone = beta1_common::protocol::ZonePose::de(&elements).unwrap();
        let m = construire(vec![3, 1, 3], &elements, &[], u16::MAX);
        assert_eq!(m.len(), 2);
        let ordres: Vec<_> = m.iter().map(|b| ClientMessage::decode(b).unwrap()).collect();
        match &ordres[1] {
            ClientMessage::Ordre { unites, consigne: Consigne::Construire { elements, zone: z, jeton } } => {
                assert_eq!((unites.as_slice(), elements.len(), *jeton), (&[1, 3][..], 2, 0));
                assert!(*z == zone && zone.rayon > 100, "{zone:?}");
            }
            o => panic!("{o:?}"),
        }
        // Les accusés reçus sont numérotés, les seize derniers gardés.
        let mut s = ClientState { status: ConnectionStatus::Connected, ..ClientState::default() };
        for k in 0..20u16 {
            s.receive(
                &ServerMessage::AccusePose { jeton: k, elements: 2, refus: vec![(1, RefusChantier::Terrain)] }.encode(),
            );
        }
        assert_eq!(s.accuses.len(), 16);
        assert_eq!((s.accuses[15].0, s.accuses[15].1), (20, 19));
    }
    use beta1_common::geo::TileId;
    use beta1_common::protocol::{Correction, Ecarts, Pose, vitesse_etat};

    fn zombies(tick: u64, total: u32, retraits: Vec<u16>, poses: Vec<Pose>, corrections: Vec<Correction>) -> Vec<u8> {
        ServerMessage::Zombies { tick, ancre: BREST.tile, total, retraits, poses, corrections }.encode()
    }

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    fn welcome(tick: u64) -> Vec<u8> {
        let depart = Depart { publication: "abcd".into(), densite: 0.75, zones: 1, sans_zombie: Vec::new() };
        ServerMessage::Welcome {
            tick,
            heure: 1_796_040_000_000,
            vitesse: 1,
            camera: BREST,
            depart,
            catalogue: catalogue().octets().to_vec(),
            affichage: crate::batiments::tests::affichage().octets().to_vec(),
        }
        .encode()
    }

    fn catalogue() -> Catalogue {
        let contenu =
            beta1_common::catalogue::Contenu { mods: vec![("base".into(), "0.1.0".into())], ..Default::default() };
        Catalogue::new(contenu).unwrap()
    }

    #[test]
    fn poches_recues() {
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        let poches = vec![PocheVue { etat: beta1_common::protocol::EtatPoche::Tient, survivants: 80, jusqu_au: 900 }];
        s.receive(&ServerMessage::Poches { tick: 10, poches: poches.clone() }.encode());
        assert_eq!(s.poches, poches);
    }

    #[test]
    fn garnisons_recues() {
        use beta1_common::protocol::GarnisonVue;
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        for nombre in [12, 9] {
            let lieux = vec![GarnisonVue { categorie: 6, rang: 40, nombre }];
            s.receive(&ServerMessage::Garnisons { tick: 10, lieux }.encode());
            assert_eq!(s.garnisons, [((6, 40), nombre)].into());
        }
    }

    #[test]
    fn energie_recue() {
        use crate::energie::{Courant, Etape};
        use beta1_common::protocol::{EN_MARCHE, SecoursVue};
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        let secours = vec![SecoursVue { categorie: 12, rang: 3, groupes: true }];
        s.receive(&ServerMessage::Energie { tick: 10, centrales: vec![0, EN_MARCHE], secours }.encode());
        assert_eq!((s.energie.centrale(0), s.energie.centrale(1)), (Etape::Arret, Etape::EnMarche));
        assert_eq!(s.energie.courant((12, 3)), Courant::Groupes);
    }

    #[test]
    fn couches_de_la_carte_recues() {
        use beta1_common::protocol::{EndroitVu, Garde};
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        assert!(s.carte_meteo.is_none() && s.installations.is_empty());
        let points = vec![MeteoLocale::CALME; 4];
        let carte = CarteMeteo { sud: 48_000, ouest: -5_000, pas: 250, lignes: 2, colonnes: 2, points };
        s.receive(&ServerMessage::CarteMeteo { tick: 7, carte: carte.clone() }.encode());
        assert_eq!(s.carte_meteo, Some((7, carte)));
        let pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [1.0, 2.0] };
        let hopital = InstallationVue { numero: 4, genre: 1, pos };
        for liste in [vec![hopital], Vec::new()] {
            s.receive(&ServerMessage::Installations { tick: 8, installations: liste.clone() }.encode());
            assert_eq!(s.installations, liste);
        }
        // La ressource cherchée : les derniers reçus remplacent les autres.
        assert_eq!(s.trouvailles, None);
        let endroit = EndroitVu { garde: Garde::Depot(4), pos: Some(pos), quantite: 12.0, ferme: false };
        for endroits in [vec![endroit], Vec::new()] {
            let trouvailles = Trouvailles::nouvelles(3, endroits);
            s.receive(&ServerMessage::Trouvailles { tick: 9, trouvailles: trouvailles.clone() }.encode());
            assert_eq!(s.trouvailles, Some(trouvailles));
        }
        // Les transports, pour qui les regarde.
        assert_eq!(s.transports, None);
        s.receive(&ServerMessage::Transports { tick: 9, transports: TransportsVus::default() }.encode());
        assert_eq!(s.transports, Some(TransportsVus::default()));
        // Le lien : libre tant que le serveur ne dit rien.
        assert_eq!(s.liaison, NiveauLiaison::Libre);
        for niveau in [NiveauLiaison::Engorgee, NiveauLiaison::Libre] {
            s.receive(&ServerMessage::Liaison { niveau }.encode());
            assert_eq!(s.liaison, niveau);
        }
    }

    #[test]
    fn production_recue() {
        use beta1_common::protocol::{EtatProduction, ProductionVue, TacheVue};
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        let v = ProductionVue {
            categorie: 11,
            rang: 3,
            etat: EtatProduction::Marche,
            file: vec![TacheVue { recette: 0, lots: 4, avancement: 9 }],
            lots: 2,
            ouvriers: 0,
            qualifies: 0,
        };
        s.receive(&ServerMessage::Production { tick: 10, sites: vec![v.clone()] }.encode());
        assert_eq!(s.productions, [((11, 3), v)].into());
        s.receive(&ServerMessage::Production { tick: 20, sites: vec![] }.encode());
        assert!(s.productions.is_empty(), "un site qu'on arrête n'y est plus");
    }

    #[test]
    fn unites_et_tirs_recus() {
        use beta1_common::protocol::{TirVue, UniteVue};
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        let u = UniteVue {
            numero: 4,
            genre: 0,
            pos: BREST,
            cap: 0,
            drapeaux: 0,
            but: None,
            vehicule: None,
            munitions: [None; 4],
            secondee: false,
            tourelle: None,
            sante: None,
            tache: Default::default(),
        };
        let tir = TirVue::new(BREST, 0.0, BREST.offset([30.0, 0.0]), true, 0, 0).unwrap();
        s.receive(
            &ServerMessage::Unites {
                tick: 10,
                unites: Ecarts::entiers(&[u]),
                aeronefs: Ecarts::default(),
                navires: Ecarts::default(),
                trains: Ecarts::default(),
                tirs: vec![tir],
                explosions: vec![],
                munitions: vec![],
                plateformes: vec![],
                batiments: None,
            }
            .encode(),
        );
        assert_eq!((s.unites.len(), s.tirs.len()), (1, 1));
        // La pièce qui tire : l'unité à son départ ; cap vers l'est. Loin du départ : aucune.
        assert_eq!(pointage(&s.unites, &tir), Some((4, 0.0)));
        let loin = TirVue::new(BREST.offset([0.0, 50.0]), 0.0, BREST.offset([0.0, 80.0]), false, 0, 0).unwrap();
        assert_eq!(pointage(&s.unites, &loin), None);
        s.receive(
            &ServerMessage::Unites {
                tick: 12,
                unites: Ecarts { partis: vec![4], changes: vec![] },
                aeronefs: Ecarts::default(),
                navires: Ecarts::default(),
                trains: Ecarts::default(),
                tirs: vec![],
                explosions: vec![],
                munitions: vec![],
                plateformes: vec![],
                batiments: None,
            }
            .encode(),
        );
        assert_eq!((s.unites.len(), s.tirs.len()), (0, 1), "tir encore affiché");
        s.receive(
            &ServerMessage::Unites {
                tick: 16,
                unites: Ecarts::default(),
                aeronefs: Ecarts::default(),
                navires: Ecarts::default(),
                trains: Ecarts::default(),
                tirs: vec![],
                explosions: vec![],
                munitions: vec![],
                plateformes: vec![],
                batiments: None,
            }
            .encode(),
        );
        assert!(s.tirs.is_empty());
        assert_eq!(s.invalid, 0);
    }

    /// Un canon de 25 mm à obus explosif de 5 m tiré en direct (arme 0) et un canon de 155 à
    /// tir indirect (arme 1), dont les obus, explosif et éclairant, sont des bombes du catalogue, suivies en vol.
    pub fn catalogue_artillerie() -> Catalogue {
        use beta1_common::catalogue::{
            Charge, Contenu, Fusee, IdBombe, IdRessource, MunitionArme, TirIndirect, TypeArme, TypeBombe,
            TypeRessource, UniteCompte,
        };
        let munition = |ressource, rayon_effet, vitesse, obus| MunitionArme {
            ressource: IdRessource(ressource),
            rayon_effet,
            efficacite: 1.0,
            obus,
            incendiaire: false,
            extinction: None,
            vitesse,
        };
        let arme = |id: &str, munitions, indirect| TypeArme {
            id: id.into(),
            munitions,
            portee: 30_000.0,
            portee_errants: 50.0,
            intervalle: 10.0,
            rafale: [1, 1],
            pause: [1.0, 1.0],
            chargeur: 1,
            rechargement: 1.0,
            reaction: [0.5, 0.5],
            touche_pres: 0.5,
            distance_touche: 50.0,
            touche_plancher: 0.0,
            facteur_mouvement: 0.5,
            portee_bruit: 100.0,
            tourelle: false,
            indirect,
            groupe_min: 1,
            servie: None,
            tuyaux: 0.0,
        };
        let ressource =
            |id: &str| TypeRessource { id: id.into(), unite: UniteCompte::Piece, masse: 1.0, volume: 1.0, feu: 0.0 };
        let charge = Charge {
            rendement: 6.0,
            hauteur: 0.0,
            bruit: 10_000.0,
            eclats: None,
            incendiaire: None,
            cratere: None,
            nucleaire: false,
        };
        let indirect = TirIndirect { portee_min: 1000.0, portee_max: 30_000.0, mise_en_batterie: 60.0 };
        let explosif = TypeBombe {
            id: "obus-155".into(),
            munition: IdRessource(0),
            portee_largage: 40_000.0,
            vitesse: 300.0,
            precision: 10.0,
            ecart_sans_guidage: 50.0,
            tous_temps: false,
            charge,
            nucleaire: None,
            eau: None,
            fusee: None,
        };
        let eclairant = TypeBombe {
            id: "obus-155-eclairant".into(),
            munition: IdRessource(1),
            charge: Charge { rendement: 0.0, bruit: 0.0, ..charge },
            fusee: Some(Fusee { rayon: 500.0, duree: 70.0, hauteur: 400.0, attirance: 2000.0 }),
            ..explosif.clone()
        };
        Catalogue::new(Contenu {
            mods: vec![("base".into(), "0.1.0".into())],
            ressources: vec![ressource("obus-155"), ressource("obus-155-eclairant"), ressource("obus-25")],
            bombes: vec![explosif, eclairant],
            armes: vec![
                arme("a-canon-25", vec![munition(2, 5.0, 1000.0, None)], None),
                arme("b-canon-155", [0, 1].map(|k| munition(k, 0.0, 0.0, Some(IdBombe(k)))).to_vec(), Some(indirect)),
            ],
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn obus_eclate_a_son_arrivee_et_piece_pointee() {
        use beta1_common::protocol::{TirVue, UniteVue};
        let mut s = ClientState { status: ConnectionStatus::Connected, ..ClientState::default() };
        s.catalogue = Some(catalogue_artillerie());
        let unite = |numero, pos| UniteVue {
            numero,
            genre: 0,
            pos,
            cap: 0,
            drapeaux: 0,
            but: None,
            vehicule: None,
            munitions: [None; 4],
            secondee: false,
            tourelle: None,
            sante: None,
            tache: Default::default(),
        };
        let pieces = vec![unite(4, BREST), unite(5, BREST.offset([500.0, 0.0]))];
        let unites = |tick, tirs| {
            ServerMessage::Unites {
                tick,
                unites: Ecarts::entiers(&pieces),
                aeronefs: Ecarts::default(),
                navires: Ecarts::default(),
                trains: Ecarts::default(),
                tirs,
                explosions: vec![],
                munitions: vec![],
                plateformes: vec![],
                batiments: None,
            }
            .encode()
        };
        // Obus de 25 mm vers le nord, à 3 km : 3 s de vol (60 ticks) ; un coup de 155 vers l'est.
        let vers = BREST.offset([0.0, 3000.0]);
        let obus = TirVue::new(BREST, 0.0, vers, false, 0, 0).unwrap();
        let depart = BREST.offset([500.0, 0.0]);
        let coup = TirVue::new(depart, 0.0, depart.offset([3000.0, 0.0]), false, 1, 0).unwrap();
        s.receive(&unites(10, vec![obus, coup]));
        assert_eq!(ticks_de_vol(s.catalogue.as_ref().unwrap(), &obus), 60);
        // Seule la pièce à tir indirect reste pointée, vers l'est.
        assert_eq!(s.pointages.keys().copied().collect::<Vec<_>>(), [5]);
        assert!(s.pointages[&5].0.abs() < 1e-4);
        // L'obus explosif éclatera à son arrivée ; celui du 155, bombe suivie en vol, n'est pas là.
        assert_eq!((s.impacts.len(), s.explosions.len()), (1, 0));
        s.receive(&unites(69, vec![]));
        assert_eq!((s.tirs.len(), s.impacts.len(), s.explosions.len()), (1, 1, 0), "l'obus en vol");
        s.receive(&unites(70, vec![]));
        assert_eq!((s.impacts.len(), s.explosions.len()), (0, 1));
        let (x, tick) = s.explosions[0];
        assert_eq!((x.pos.distance(vers) < 0.1, x.rayon, x.incendiaire, tick), (true, 5, false, 70));
        // La pièce reste pointée 90 s ; l'éclatement s'efface après 20 s.
        s.receive(&unites(10 + DUREE_POINTAGE - 1, vec![]));
        assert_eq!((s.pointages.len(), s.explosions.len(), s.tirs.len()), (1, 0, 0));
        s.receive(&unites(10 + DUREE_POINTAGE, vec![]));
        assert!(s.pointages.is_empty());
        assert_eq!(s.invalid, 0);
    }

    #[test]
    fn tiles_videes_puis_oubliees() {
        use beta1_common::protocol::{ConstructionsTile, EtatCommune, ManqueChantier};
        let mut s = ClientState { status: ConnectionStatus::Connected, ..ClientState::default() };
        let t = BREST.tile;
        let constructions = |manques: Vec<_>, liste: Vec<_>| {
            ServerMessage::Constructions { tick: 1, tiles: vec![ConstructionsTile { tile: t, manques, liste }] }
                .encode()
        };
        let chantier = ConstructionVue {
            numero: 1,
            genre: 0,
            local: [0.0; 2],
            cap: 0,
            niveau: 0,
            avancement: 3,
            drapeaux: 0,
            vie: beta1_common::protocol::INTACTE,
        };
        s.receive(&constructions(vec![ManqueChantier { numero: 1, ressource: 0, quantite: 2.0 }], vec![chantier]));
        assert_eq!((s.manques.len(), s.constructions.len(), s.version_constructions), (1, 1, 1));
        // Chantier fini, plus rien ne manque : la tile n'a plus d'entrée.
        assert!(s.disparues.is_empty());
        s.receive(&constructions(vec![], vec![]));
        assert_eq!((s.manques.len(), s.constructions.len(), s.version_constructions), (0, 0, 2));
        assert_eq!(s.disparues, BTreeMap::from([(1, 0)]), "on sait encore ce que c'était");
        // Bâtiments : en feu, puis éteints (l'état des dégâts reste).
        let souffle =
            SouffleArbres::new(Pos { tile: t, local: [3.0, 4.0] }, &beta1_common::nucleaire::Explosion::tna());
        let degats = |feux: Vec<u8>| {
            let (etats, deblayees, souffles) = (vec![1, 0], Plages(vec![(3, 5)]), vec![souffle]);
            ServerMessage::Degats { tick: 1, tiles: vec![DegatsTile { tile: t, etats, feux, deblayees, souffles }] }
                .encode()
        };
        use beta1_common::protocol::{BATIMENT_BRULE, BATIMENT_EN_FEU, BATIMENT_SANS_FEU};
        s.receive(&degats(vec![BATIMENT_SANS_FEU, BATIMENT_EN_FEU]));
        assert!(s.feux_bati.contains_key(&t) && s.degats.contains_key(&t));
        assert!(s.habitable(t, 0) && !s.habitable(t, 1), "on n'entre pas dans un bâtiment en feu");
        s.receive(&degats(vec![BATIMENT_SANS_FEU, BATIMENT_BRULE]));
        assert!(s.feux_bati.contains_key(&t), "brûlé : sa façade noircie reste");
        assert!(!s.habitable(t, 1));
        s.receive(&degats(vec![BATIMENT_SANS_FEU; 2]));
        assert!(!s.feux_bati.contains_key(&t) && s.degats.contains_key(&t));
        assert!(s.deblayees[&t].contient(4));
        assert_eq!(s.souffles[&t], [souffle]);
        // Contrôle : le bilan à chaque message, la carte des communes seulement quand elle change.
        let controle = |communes: Vec<EtatCommune>| {
            ServerMessage::Controle { tick: 1, bilan: Default::default(), communes }.encode()
        };
        s.receive(&controle(vec![]));
        assert_eq!((s.bilan.is_some(), s.version_communes), (true, 0));
        let brest = EtatCommune {
            code: 29019,
            zombies: 3,
            corps: 0,
            mairie: false,
            incinerateur: false,
            colons: 0,
            malades: 0,
            travaillent: 0,
            hygiene: Default::default(),
        };
        s.receive(&controle(vec![brest]));
        assert_eq!((s.communes.len(), s.version_communes), (1, 1));
        assert_eq!(s.invalid, 0);
    }

    #[test]
    fn ordre_valide() {
        use beta1_common::protocol::{Consigne, MAX_UNITES_ORDRE};
        assert_eq!(ordre(Vec::new(), Consigne::Tenir), None);
        let b = ordre(vec![5, 2, 5, 9], Consigne::Rejoindre { but: BREST }).unwrap();
        let attendu = ClientMessage::Ordre { unites: vec![2, 5, 9], consigne: Consigne::Rejoindre { but: BREST } };
        assert_eq!(ClientMessage::decode(&b), Ok(attendu));
        let b = ordre((0..1000).rev().collect(), Consigne::Tenir).unwrap();
        let Ok(ClientMessage::Ordre { unites, .. }) = ClientMessage::decode(&b) else { panic!("illisible") };
        assert_eq!(unites.len(), MAX_UNITES_ORDRE);
    }

    #[test]
    fn catalogue_au_welcome() {
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        assert_eq!(s.catalogue.as_ref().map(Catalogue::hash), Some(catalogue().hash()));
        assert!(s.affichage.as_ref().is_some_and(|a| a.style("D029").id == "defaut"));
        assert_eq!(s.invalid, 0);
        let mut t = ClientState::default();
        let depart = Depart { publication: "abcd".into(), densite: 0.75, zones: 1, sans_zombie: Vec::new() };
        let w = ServerMessage::Welcome {
            tick: 1,
            heure: 0,
            vitesse: 1,
            camera: BREST,
            depart,
            catalogue: b"CATA".to_vec(),
            affichage: b"AFFI".to_vec(),
        };
        t.receive(&w.encode());
        assert_eq!(
            (t.status, t.catalogue.is_none(), t.affichage.is_none(), t.invalid),
            (ConnectionStatus::Connected, true, true, 2)
        );
    }

    #[test]
    fn depart_puis_comptes() {
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        assert_eq!(s.depart.as_ref().map(|d| d.densite), Some(0.75));
        let loin = TileId { ix: 600, iy: 6500 };
        s.receive(&ServerMessage::Comptes { tick: 40, tiles: vec![(loin, 70)] }.encode());
        s.receive(&ServerMessage::Comptes { tick: 80, tiles: vec![(loin, 64)] }.encode());
        assert_eq!(s.comptes.get(&loin), Some(&64));
        assert_eq!(s.version_comptes, 2);
    }

    #[test]
    fn cargaisons_et_alertes_recues() {
        use beta1_common::protocol::{AlerteVue, ConteneurVue, EmballeVue, GenreAlerte};
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        let emballes = vec![EmballeVue { ressource: 2, caisses: 0.0, palettes: 9000.0 }];
        let conteneurs = vec![ConteneurVue { nombre: 2, contenu: vec![(2, 800.0), (9, 4.0)] }];
        let pleine = CargaisonVue { numero: 7, lots: vec![(2, 9000.0), (5, 12.0)], emballes, conteneurs };
        s.receive(&ServerMessage::Cargaisons { tick: 4, cargaisons: vec![pleine.clone()] }.encode());
        assert_eq!(s.cargaisons.get(&7), Some(&pleine));
        let vide = CargaisonVue { numero: 7, lots: vec![], emballes: vec![], conteneurs: vec![] };
        s.receive(&ServerMessage::Cargaisons { tick: 8, cargaisons: vec![vide.clone()] }.encode());
        assert_eq!(s.cargaisons.get(&7), Some(&vide), "vide : il ne porte rien");
        use beta1_common::protocol::{PassagerVue, PassagersVue};
        let p = PassagerVue { numero: 12, genre: 1, etat: 0 };
        s.receive(
            &ServerMessage::Passagers { tick: 9, vehicules: vec![PassagersVue { numero: 7, unites: vec![p] }] }
                .encode(),
        );
        assert_eq!(s.passagers.get(&7), Some(&vec![p]));
        let a = AlerteVue {
            unite: 3,
            genre: GenreAlerte::MunitionsBasses,
            pos: Pos { tile: TileId { ix: 396, iy: 6931 }, local: [0.0; 2] },
            depuis: 2,
        };
        s.receive(&ServerMessage::Alertes { tick: 9, alertes: vec![a] }.encode());
        assert_eq!(s.alertes, vec![a]);
        // Vue contrôle : les communes reçues s'ajoutent à celles déjà connues.
        use beta1_common::protocol::{Bilan, EtatCommune};
        let c = |code, zombies| EtatCommune {
            code,
            zombies,
            corps: 0,
            mairie: false,
            incinerateur: false,
            colons: 0,
            malades: 0,
            travaillent: 0,
            hygiene: Default::default(),
        };
        let bilan = Bilan { elimines: 3, incineres: 0, restants: 40, ..Bilan::default() };
        s.receive(&ServerMessage::Controle { tick: 9, bilan, communes: vec![c(1, 10), c(2, 30)] }.encode());
        s.receive(&ServerMessage::Controle { tick: 10, bilan, communes: vec![c(2, 0)] }.encode());
        assert_eq!((s.bilan, s.communes.len(), s.communes[&2].zombies, s.version_communes), (Some(bilan), 2, 0, 2));
        s.receive(&ServerMessage::Alertes { tick: 10, alertes: vec![] }.encode());
        assert!(s.alertes.is_empty() && s.invalid == 0);
        let raison = beta1_common::protocol::RaisonPerdu::Debit;
        s.receive(&ServerMessage::OrdrePerdu { raison }.encode());
        assert_eq!(s.ordre_perdu, Some(raison));
        let p = PositionVue::new(
            12,
            3,
            beta1_common::protocol::Sorte::Aeronef,
            Pos { tile: TileId { ix: 396, iy: 6931 }, local: [40.0, -8.0] },
        );
        s.receive(&ServerMessage::Positions { tick: 11, positions: vec![p] }.encode());
        assert_eq!(s.positions, vec![p]);
        assert_eq!(s.invalid, 0);
    }

    #[test]
    fn corps_recus_puis_enleves() {
        use beta1_common::protocol::CorpsTile;
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        let t = TileId { ix: 146, iy: 6839 };
        s.receive(
            &ServerMessage::Corps { tick: 40, tiles: vec![CorpsTile { tile: t, cases: vec![(3, 2), (250, 7)] }] }
                .encode(),
        );
        assert_eq!(s.corps.get(&t), Some(&vec![(3, 2), (250, 7)]));
        s.receive(&ServerMessage::Corps { tick: 80, tiles: vec![CorpsTile { tile: t, cases: vec![] }] }.encode());
        assert!(s.corps.is_empty(), "liste vide : plus de corps dans la tile");
        assert_eq!((s.version_corps, s.invalid), (2, 0));
    }

    #[test]
    fn logements_recus_puis_vides() {
        use beta1_common::protocol::HabitantsTile;
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        let tile = TileId { ix: 146, iy: 6839 };
        let habitants =
            |logements| ServerMessage::Habitants { tick: 40, tiles: vec![HabitantsTile { tile, logements }] }.encode();
        s.receive(&habitants(vec![(3, 5), (250, 1)]));
        assert_eq!(crate::colons::presents(&s.habitants, (tile, 250)), 1);
        s.receive(&habitants(vec![]));
        assert!(s.habitants.is_empty(), "plus personne dans la tile");
        assert_eq!((s.version_habitants, s.invalid), (2, 0));
    }

    #[test]
    fn colons_dehors_jusqu_a_leur_arrivee() {
        use beta1_common::protocol::{PassantsTile, Sortie, Trajet};
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        let [t, u] = [146, 147].map(|ix| TileId { ix, iy: 6839 });
        // 100 m : 100 s à 1 m/s, faute de catalogue ; 2 000 ticks.
        let trajet = Trajet::new([0.0, 100.0].map(|x| Pos { tile: t, local: [x, 0.0] })).unwrap();
        let p = |numero, depart| {
            let trajet = trajet.clone();
            Passant { numero, sortie: Sortie::Voisin, retour: false, metier: None, depart, trajet }
        };
        let mut recevoir = |tick, tile, passants| {
            s.receive(&ServerMessage::Passants { tick, tiles: vec![PassantsTile { tile, passants }] }.encode());
            s.dehors.iter().flat_map(|(t, l)| l.iter().map(|p| (*t, p.numero))).collect::<Vec<_>>()
        };
        assert_eq!(recevoir(100, t, vec![p(1, 0), p(2, 900)]), [(t, 1), (t, 2)]);
        assert_eq!(recevoir(2_001, u, vec![p(3, 2_100)]), [(t, 2), (u, 3)], "le premier est arrivé");
        assert!(recevoir(3_000, u, vec![]).is_empty(), "plus personne dans l'une, tous arrivés dans l'autre");
        assert_eq!(s.invalid, 0);
    }

    #[test]
    fn tiles_actives_recues() {
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        assert!(s.actives.is_none(), "rien n'est grisé avant de savoir");
        for active in [true, false] {
            let v = ActivesVues::autour(BREST.tile, |t| active && t == BREST.tile);
            s.receive(&ServerMessage::Actives(v).encode());
            assert_eq!(s.actives.map(|v| v.active(BREST.tile)), Some(active));
        }
    }

    #[test]
    fn densites_recues_puis_oubliees() {
        use beta1_common::protocol::DensiteTile;
        let mut s = ClientState::default();
        s.receive(&welcome(1));
        let loin = TileId { ix: 160, iy: 6839 };
        let tiles = [BREST.tile, loin].map(|tile| DensiteTile { tile, niveaux: vec![3; 400] }).to_vec();
        s.receive(&ServerMessage::Densites { tick: 40, tiles }.encode());
        assert_eq!((s.densites.len(), s.version_densites), (2, 1));
        // Ce qu'on en peint est déjà ce qui en restera.
        assert_eq!(s.densites_proches(BREST, 10_000.0).into_keys().collect::<Vec<_>>(), [BREST.tile]);
        s.oublier_densites(BREST, 10_000.0);
        assert_eq!(s.densites.keys().copied().collect::<Vec<_>>(), [BREST.tile]);
        // Budget suffisant : tout le kilomètre ; sinon, jusqu'au plus lointain reçu.
        assert_eq!(s.rayon_individuel(BREST), 1000.0);
        let p = Pose::new(0, BREST.tile, BREST.offset([300.0, 0.0]), 0, 0).unwrap();
        s.receive(&zombies(2, 9, vec![], vec![p], vec![]));
        assert!((s.rayon_individuel(BREST) - 300.0).abs() < 0.1);
    }

    #[test]
    fn camera_puis_zombies() {
        let mut s = ClientState::default();
        s.receive(&welcome(10));
        assert_eq!(s.camera, Some(BREST));
        // Pose d'un zombie qui va vers l'est à 1 m/s : 1 m plus loin 20 ticks après.
        let p = Pose::new(7, BREST.tile, BREST.offset([12.3, -4.5]), 0, vitesse_etat(1.0, 0)).unwrap();
        s.receive(&zombies(12, 3, vec![], vec![p], vec![]));
        assert_eq!((s.zombies.tick, s.zombies.total, s.zombies.estimes.len()), (12, 3, 1));
        let a = s.zombies.positions(20.0).next().unwrap();
        assert!(a.distance(BREST.offset([13.3, -4.5])) < 0.08);
        // Correction au tick 22 : la position estimée (+0,5 m) décalée de 2 m vers le nord.
        let c = Correction { n: 7, d: [0, 20], cap: 64, ve: 0 };
        s.receive(&zombies(22, 3, vec![], vec![], vec![c]));
        let a = s.zombies.positions(0.0).next().unwrap();
        assert!(a.distance(BREST.offset([12.8, -2.5])) < 0.08, "{a:?}");
        // Correction d'un numéro inconnu : ignorée ; retrait.
        s.receive(&zombies(24, 3, vec![], vec![], vec![Correction { n: 99, d: [0, 0], cap: 0, ve: 0 }]));
        s.receive(&ServerMessage::State { tick: 24, joueurs: 1, cadence: 100 }.encode());
        assert!(s.status_line().contains("1 zombie suivis sur 3"), "{}", s.status_line());
        s.receive(&zombies(26, 0, vec![7], vec![], vec![]));
        assert!(s.zombies.estimes.is_empty());
    }

    #[test]
    fn handshake_puis_etats() {
        let mut s = ClientState::default();
        assert_eq!(ClientMessage::decode(&hello()), Ok(ClientMessage::Hello { fingerprint: FINGERPRINT }));
        s.receive(&ServerMessage::State { tick: 3, joueurs: 1, cadence: 100 }.encode());
        assert_eq!((s.status, s.tick, s.invalid), (ConnectionStatus::Connecting, None, 1));
        s.receive(&welcome(10));
        s.receive(&ServerMessage::State { tick: 12, joueurs: 1, cadence: 100 }.encode());
        assert_eq!((s.status, s.tick), (ConnectionStatus::Connected, Some(12)));
        assert!(s.status_line().contains("tick 12"));
        assert_eq!(s.vitesse_du_temps(), 1.0);
        // Le serveur ne suit plus : le temps ralentit (A-02).
        s.receive(&ServerMessage::State { tick: 13, joueurs: 1, cadence: 25 }.encode());
        assert_eq!((s.cadence, s.vitesse_du_temps()), (25, 0.25));
    }

    #[test]
    fn rejet_de_version_garde_son_message() {
        let mut s = ClientState::default();
        s.receive(&ServerMessage::Rejected { reason: RejectReason::Version }.encode());
        s.close(Rupture::Serveur);
        assert_eq!(s.status, ConnectionStatus::Rejected(RejectReason::Version));
        assert!(s.status_line().contains("téléchargez"));
    }

    #[test]
    fn une_coupure_n_est_pas_une_fermeture_du_serveur() {
        let dit = |r, reconnexion| {
            let mut s = ClientState { reconnexion, ..Default::default() };
            s.close(r);
            s.status_line()
        };
        assert!(dit(Rupture::Serveur, false).contains("Le serveur a fermé la connexion"));
        assert_eq!(dit(Rupture::Coupure, false), "Connexion perdue.");
        assert_eq!(dit(Rupture::Coupure, true), "Connexion perdue, reconnexion…");
    }

    #[test]
    fn octets_invalides_ignores() {
        let mut s = ClientState::default();
        s.receive(&[0xFF, 1, 2]);
        s.receive(&[]);
        assert_eq!((s.status, s.invalid), (ConnectionStatus::Connecting, 2));
    }
}

#[cfg(test)]
mod tests_meteo {
    use super::*;

    #[test]
    fn heure_et_meteo() {
        let mut s = ClientState::default();
        assert_eq!(s.heure(0.0), None);
        let depart = Depart { publication: "abcd".into(), densite: 0.0, zones: 1, sans_zombie: Vec::new() };
        let camera = beta1_common::geo::Pos { tile: beta1_common::geo::TileId { ix: 146, iy: 6839 }, local: [0.0; 2] };
        s.receive(
            &ServerMessage::Welcome {
                tick: 100,
                heure: 5_000,
                vitesse: 1,
                camera,
                depart,
                catalogue: vec![],
                affichage: vec![],
            }
            .encode(),
        );
        assert_eq!(s.heure(0.0), Some(5_000));
        s.receive(&ServerMessage::State { tick: 140, joueurs: 1, cadence: 100 }.encode());
        assert_eq!(s.heure(0.5), Some(7_500));
        assert_eq!(s.meteo, MeteoLocale::CALME);
        let pluie = MeteoLocale { pluie: 30, ..MeteoLocale::CALME };
        s.receive(&ServerMessage::Meteo { tick: 140, meteo: pluie }.encode());
        assert_eq!(s.meteo, pluie);
        assert_eq!(s.prevision, PrevisionVue::AUCUNE);
        let v = PrevisionVue { run: 0, debut: 3_600_000, pas: 3_600_000, echeances: vec![pluie; 3] };
        s.receive(&ServerMessage::Prevision(v.clone()).encode());
        assert_eq!(s.prevision, v);
    }

    #[test]
    fn itineraires_recus() {
        use beta1_common::protocol::{EtatItineraire, ItineraireVue, PointItineraire};
        let mut s = ClientState::default();
        let depart = Depart { publication: "abcd".into(), densite: 0.0, zones: 1, sans_zombie: Vec::new() };
        let p = beta1_common::geo::Pos { tile: beta1_common::geo::TileId { ix: 146, iy: 6839 }, local: [0.0; 2] };
        s.receive(
            &ServerMessage::Welcome {
                tick: 100,
                heure: 0,
                vitesse: 1,
                camera: p,
                depart,
                catalogue: vec![],
                affichage: vec![],
            }
            .encode(),
        );
        let pret = ItineraireVue {
            numero: 7,
            etat: EtatItineraire::Pret,
            points: vec![PointItineraire::new(p.offset([30.0, 40.0]), 1.5)],
            suite: Default::default(),
        };
        let sans_points = |etat| ItineraireVue { numero: 9, etat, points: vec![], suite: Default::default() };
        let calcul = sans_points(EtatItineraire::Calcul);
        s.receive(&ServerMessage::Itineraires { tick: 101, itineraires: vec![pret, calcul] }.encode());
        assert_eq!(s.itineraires.len(), 2);
        // Unité 7 hors de l'état des unités : départ au premier point.
        let r = s.itineraires[&7].restant(p.offset([30.0, 40.0])).unwrap();
        assert!(r.distance < 0.01);
        assert!(s.itineraires[&9].restant(p).is_none());
        // Un nouvel envoi remplace l'ancien.
        let echec = sans_points(EtatItineraire::Echec);
        s.receive(&ServerMessage::Itineraires { tick: 102, itineraires: vec![echec] }.encode());
        assert_eq!(s.itineraires[&9].etat, EtatItineraire::Echec);
        assert_eq!(s.itineraires.len(), 2);
    }
}
