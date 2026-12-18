//! Relief en 3D : tiles lues par plages HTTP autour du point visé,
//! décodées en tâches de fond, maillées sur le thread principal, posées
//! relativement à l'origine du rendu. Logique pure dans [`crate::relief`].
//!
//! Tiles décodées en tâches de fond, sur tous les cœurs (seize à la fois).
//! Les maillages à refaire (relief, bâtiments, arbres) partagent un budget de
//! sommets par image : chaque sommet est recopié vers le GPU dans l'image où
//! son maillage est ajouté, et ce coût suit le nombre de sommets. Comme un
//! serveur qui limite le débit d'un client pour garder la main : le relief
//! d'abord (le sol avant ce qui pose dessus), puis le plus proche de la caméra,
//! le reste à l'image suivante.
//!
//! Les bâtiments (B-02, [`crate::batiments`]) sont maillés à moins de 12 km,
//! par morceaux de 250 m ; au-delà de 7 km, seul le bâti qui compte dans le
//! paysage (ni annexes légères ni petites emprises), sans ombre portée ; plus
//! loin, leurs maillages sont rendus.
//!
//! Les arbres (B-04, [`crate::arbres`]) sont semés au décodage d'une tile et
//! posés par morceaux de 125 m avec les modèles d'`arbres.p24a`
//! ([`crate::modeles_arbres`], téléchargés au chargement) : de près, une
//! instance du modèle complet par arbre, sous-étage compris ; jusqu'à 400 m,
//! le niveau 2 des modèles de l'étage dominant, fusionné par morceau ; jusqu'à
//! 2,5 km, ses silhouettes ; jusqu'à 6 km, un dominant sur cinq, élargi, sans
//! ombre portée ; rien au-delà. Un seul matériau, que le vent reçu du serveur
//! plie (A-11).
//!
//! La marée (A-11, G-02) recouvre et découvre l'estran des tiles côtières : la
//! hauteur d'eau vient de `marees.bin` (les constantes FES2022 de la chaîne,
//! surchargées par le catalogue comme au serveur), recalculée chaque minute de
//! jeu ; une case d'estran sous l'eau prend la classe « mer », une case de mer
//! découverte la classe « sable ». La marée est prévisible : rien ne passe
//! par le protocole, client et serveur la calculent chacun.

use std::collections::{BTreeMap, VecDeque};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};

use beta1_common::geo::{Pos, TileId};
use beta1_common::marees::{Arguments, Marees};
use beta1_common::paquets::Paquets;
use beta1_common::piste::{self, Piste, RefPiste};
use beta1_common::tile::sections::Bitmap;
use beta1_common::tile::{self, SectionId, passage, relief as rel, sections};

use crate::app::{CameraPrincipale, ChargementRes, DonneesRes, GlobeRes, StateRes, VueRes};
use beta1_common::affichage::Affichage;

use crate::arbres::{self, Foret, Palier};
use crate::batiments::{self, Bati};
use crate::chargement::Etape;
use crate::donnees;
use crate::grain;
use crate::modeles_arbres::{self, Modeles, Region};
use crate::plages;
use crate::relief::{self, Sol};
use crate::rendu::{Facade, MatArbre, MatBatiment, MatSol, SolExt, Vent};
use crate::reseau::{Echec, Requetes};
use crate::sol;

/// Requêtes du relief.
#[derive(Clone, Copy)]
enum Req {
    Paquets,
    /// Marées des tiles côtières (`marees.bin`, publication des tiles).
    Marees,
    /// Grain du sol (`sol.p24t`, publication d'assets).
    GrainSol,
    /// Grain des matériaux des bâtiments (`batiments.p24t`, publication d'assets).
    Grain,
    /// Modèles d'arbres (`arbres.p24a`, publication d'assets).
    Arbres,
    /// Textures des arbres (`arbres.p24t`, publication d'assets).
    TexturesArbres,
    /// Planches du feu et de la fumée (`effets.p24t`, publication d'assets).
    Effets,
    /// Index d'un paquet : (rang du département dans la liste, bx, by).
    Index(u16, i32, i32),
    /// Plage de tiles voisines d'un paquet (numéro dans `Terrain::plages`).
    Plage(u32),
}

/// Tiles d'une plage : (tile, décalage, taille).
type Morceaux = Vec<(TileId, u64, u64)>;
/// Paquet de tiles : (rang du département dans la liste, bloc).
type PaquetTiles = (usize, (i32, i32));

/// Index d'un paquet de tiles : demandé, absent, ou (ix, iy dans la zone) → (décalage, taille).
enum Index {
    Demande,
    Absent,
    Pret(BTreeMap<(i32, i32), (u64, u64)>),
}

/// Morceau d'arbres posé : entité, maillage fusionné (aucun au palier proche,
/// où les arbres sont des instances enfants de l'entité), palier.
type MorceauArbres = (Entity, Option<Handle<Mesh>>, Palier);

/// Modèles d'arbres prêts : données et maillages de leurs niveaux 0 et 1 (instances).
struct ModelesArbres {
    modeles: Modeles,
    meshes: Vec<[Handle<Mesh>; 2]>,
}

/// Une tile du relief.
// Les tiles prêtes sont presque toutes celles de la table : les mettre en boîte ne gagnerait rien.
#[allow(clippy::large_enum_variant)]
enum Tuile {
    Demandee,
    /// Mer, ou hors des données.
    Absente,
    Prete {
        sol: Box<Sol>,
        niveau: Option<u8>,
        entite: Option<Entity>,
        mesh: Option<Handle<Mesh>>,
        /// Bâtiments de la tile (absents en mer ou à la campagne vide).
        bati: Option<Box<Bati>>,
        /// Classes du sol (`sol::classes`), en attendant d'être une image du GPU.
        classes: Option<Vec<u8>>,
        /// Matériau du sol de la tile et sa carte des classes.
        mat_sol: Option<(Handle<MatSol>, Handle<Image>)>,
        /// Rang du département de la tile dans `paquets.bin` : il choisit le style (B-02).
        departement: usize,
        /// Morceaux de bâtiments déjà maillés (0 à 16).
        bati_faits: usize,
        /// Entités des morceaux maillés non vides.
        bati_entites: Vec<(Entity, Handle<Mesh>)>,
        /// Morceaux maillés en bâti lointain (gros bâtiments seuls).
        bati_loin: bool,
        /// Dégâts du souffle (P-27) : état montré de chaque bâtiment, morceaux à refaire.
        degats: DegatsBati,
        /// Arbres de la tile (absents sans végétation).
        foret: Option<Box<Foret>>,
        /// Morceaux d'arbres posés (`arbres::MORCEAUX`).
        arbres_faits: Vec<Option<MorceauArbres>>,
        /// Cases de 2 m où l'on bâtit, comme le serveur les voit (`tile::passage`).
        constructibles: Option<Box<Bitmap>>,
        /// Pistes en dur rangées dans la tile, dans l'ordre de leur rang (`piste::pistes`).
        pistes: Vec<Piste>,
        /// Estran de la tile (`passage::estran`) : (case, altitude en cm), par altitude.
        estran: Vec<(u32, i32)>,
        /// Tile côtière posée : ses classes sans marée et le nombre de cases couvertes
        /// affichées (`usize::MAX` : pas encore calculé).
        maree: Option<(Box<[u8]>, usize)>,
        /// Commune de chaque case de 10 m (absente : la tile n'a pas de carte des communes).
        communes: Option<Box<Communes10m>>,
        /// Occupation du sol à 2 m (P-27 : la prévision de l'allumage nucléaire en tire le
        /// combustible de chaque case, comme le serveur).
        occupation: Option<std::sync::Arc<Vec<u8>>>,
    },
}

/// Commune de chaque case de 10 m d'une tile, celle de son centre, comme le serveur y rattache
/// un incinérateur (un par commune, A-16).
pub struct Communes10m {
    /// Codes des communes de la tile.
    codes: Vec<u32>,
    /// Par case (`j * 100 + i`) : indice dans `codes`, [`AUCUNE`] en mer ou à l'étranger.
    cases: Box<[u8]>,
}

/// Case de 10 m hors de toute commune.
const AUCUNE: u8 = u8::MAX;

impl Communes10m {
    fn new(c: &sections::Communes) -> Communes10m {
        use beta1_common::protocol::{CASE_CORPS, CASES_CORPS};
        let codes: Vec<u32> = c.fragments.iter().map(|f| f.code).take(usize::from(AUCUNE)).collect();
        let cases = (0..CASES_CORPS * CASES_CORPS)
            .map(|k| {
                let (i, j) = ((k % CASES_CORPS) as f32, (k / CASES_CORPS) as f32);
                let centre = [(i + 0.5) * CASE_CORPS - 500.0, (j + 0.5) * CASE_CORPS - 500.0];
                c.code_10m(centre).and_then(|x| codes.iter().position(|y| *y == x)).map_or(AUCUNE, |x| x as u8)
            })
            .collect();
        Communes10m { codes, cases }
    }

    /// Code de la commune de la case de 10 m qui contient `local`.
    fn code(&self, local: [f32; 2]) -> Option<u32> {
        use beta1_common::protocol::{CASE_CORPS, CASES_CORPS};
        let n = CASES_CORPS - 1;
        let case = |v: f32| (((v + 500.0) / CASE_CORPS).floor().max(0.0) as usize).min(n);
        let x = *self.cases.get(case(local[1]) * CASES_CORPS + case(local[0]))?;
        self.codes.get(usize::from(x)).copied()
    }
}

/// Relief : liste des paquets, index des paquets, tiles.
#[derive(Resource, Default)]
pub struct Terrain {
    paquets: Option<Paquets>,
    paquets_demandes: bool,
    index: BTreeMap<(u16, i32, i32), Index>,
    tiles: BTreeMap<TileId, Tuile>,
    /// Tiles reçues, à décoder : (tile, rang du département, octets).
    recues: VecDeque<(TileId, usize, Vec<u8>)>,
    /// Tiles en cours de décodage, en tâches de fond : (tile, rang du département, tâche).
    decodages: Vec<(TileId, usize, Decodage)>,
    /// Requêtes en vol (index de paquets et plages).
    en_vol: usize,
    /// Plages en vol : (rang du département, tiles).
    plages: BTreeMap<u32, (usize, Morceaux)>,
    prochaine: u32,
    /// Matériaux des bâtiments, un par style (façades dessinées par le shader).
    materiaux_bati: BTreeMap<String, Handle<MatBatiment>>,
    /// Grain des matériaux : demandé, puis prêt (`Some`) ou absent (`None` : teintes unies).
    grain_demande: bool,
    grain: Option<Option<Handle<Image>>>,
    /// Tableau reçu, à poser comme image (il faut `Assets<Image>`).
    grain_recu: Option<Option<grain::Tableau>>,
    /// Planches d'effets reçues, à poser comme image (module `feux`).
    effets_recus: Option<grain::Tableau>,
    /// Grain du sol : comme celui des bâtiments.
    grain_sol: Option<Option<Handle<Image>>>,
    grain_sol_recu: Option<Option<grain::Tableau>>,
    /// Matériau des arbres (un seul : le vent est le même pour tous).
    pub(crate) mat_arbres: Option<Handle<MatArbre>>,
    /// Modèles d'arbres reçus, à poser (il faut `Assets<Mesh>`) ; `Some(None)` : absents.
    arbres_recus: Option<Option<Modeles>>,
    /// Textures des arbres reçues, à poser avec les modèles ; `Some(None)` : absentes.
    textures_arbres_recues: Option<Option<grain::Tableau>>,
    /// Modèles d'arbres prêts ; `Some(None)` : absents, pas d'arbres.
    modeles_arbres: Option<Option<ModelesArbres>>,
    /// Marées : demandées, puis prêtes (`Some`) ou absentes (`Some(None)`) ; les tiles
    /// attendent d'être connues pour calculer leur estran.
    marees_demandees: bool,
    marees: Option<Option<Marees>>,
    /// Surcharges du catalogue appliquées aux marées.
    marees_surchargees: bool,
    /// Menu principal : pas de catalogue, les tiles se décodent sans les surcharges de marée
    /// (rade de Brest, loin du fond du menu) ; la partie les appliquera.
    au_menu: bool,
    /// Minute de jeu de la dernière marée affichée.
    minute_maree: Option<i64>,
}

/// Requêtes du relief en vol au plus (index de paquets et plages).
const EN_VOL_MAX: usize = 4;
/// Tiles manquantes examinées par image au plus, avant d'être regroupées en plages.
const TILES_PAR_PASSE: usize = 48;
/// Sommets maillés par image au plus, relief, bâtiments et arbres ensemble (au
/// moins un travail par image) : une dizaine de millisecondes de copie vers le GPU.
const SOMMETS_PAR_IMAGE: usize = 150_000;
/// Tiles décodées en même temps, en tâches de fond.
const DECODAGES_EN_VOL: usize = 16;
/// Hauteur des jupes sous les bords des tiles (m).
const JUPE: f32 = 30.0;
/// Tiles oubliées au-delà de cette distance du point visé (m), au moins : plus loin
/// si le relief des réglages va plus loin ([`oubli`]).
const OUBLI: f32 = 16_000.0;
/// Niveau de relief le moins fin qui porte tous les bâtiments (jusqu'à 7 km) ; le bâti
/// lointain va jusqu'au niveau des réglages (`crate::options::niveau_batiments`, 3 par défaut).
const NIVEAU_BATI: u8 = 2;

/// Distance d'oubli des tiles en cours (m) : au-delà des tiles demandées.
fn oubli() -> f32 {
    OUBLI.max(relief::niveaux()[3] * 1.12 + 2000.0)
}
/// Arbres en instances des modèles sous cette distance de la caméra au centre
/// du morceau (m), et retour plus loin (hystérésis).
const ARBRES_PRES: (f32, f32) = (220.0, 270.0);
/// Niveau 2 des modèles pour l'étage dominant seul sous cette distance (m) :
/// environ 60 000 sommets par morceau de forêt fermée, le palier le plus lourd.
const ARBRES_MOYEN: (f32, f32) = (400.0, 450.0);
/// Silhouettes de l'étage dominant sous cette distance (m), au plus jusqu'à celle des arbres.
const ARBRES_LOIN: (f32, f32) = (2500.0, 2700.0);
/// Un dominant sur cinq jusqu'à la distance des arbres des réglages, et oubli 400 m plus loin.
const RETOUR_HORIZON: f32 = 400.0;
/// Coût d'une instance d'arbre dans le budget de sommets : son modèle est déjà
/// sur le GPU, mais chaque instance est une entité à créer et à préparer.
const COUT_INSTANCE: usize = 40;

impl Terrain {
    /// Grain du sol, une fois connu : `Some(None)` si le fichier est absent ou illisible.
    pub(crate) fn grain_sol(&self) -> Option<Option<Handle<Image>>> {
        self.grain_sol.clone()
    }

    /// Arbres d'une tile chargée, s'il y en a.
    pub fn foret(&self, t: TileId) -> Option<&Foret> {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { foret, .. }) => foret.as_deref(),
            _ => None,
        }
    }

    /// Planches d'effets reçues, une seule fois.
    pub fn prendre_effets(&mut self) -> Option<grain::Tableau> {
        self.effets_recus.take()
    }

    /// Bâtiments d'une tile chargée, s'il y en a.
    pub fn bati(&self, t: TileId) -> Option<&Bati> {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { bati, .. }) => bati.as_deref(),
            _ => None,
        }
    }

    /// Relief d'une tile chargée.
    /// Tiles prêtes avec leur occupation du sol (P-27, prévision de l'allumage).
    pub(crate) fn occupations(&self) -> impl Iterator<Item = (TileId, &Sol, &std::sync::Arc<Vec<u8>>)> + '_ {
        self.tiles.iter().filter_map(|(t, x)| match x {
            Tuile::Prete { sol, occupation: Some(o), .. } => Some((*t, &**sol, o)),
            _ => None,
        })
    }

    pub fn sol(&self, t: TileId) -> Option<&Sol> {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { sol, .. }) => Some(sol),
            _ => None,
        }
    }

    /// On peut poser un élément au sol sur la case `k` (`j * 500 + i`) de la tile `t`,
    /// comme le serveur en juge (terre où l'on marche, hors de l'eau) ; `None` : tile pas
    /// encore chargée.
    pub fn constructible(&self, t: TileId, k: usize) -> Option<bool> {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { constructibles: Some(c), .. }) => {
                Some(c.words.get(k >> 6).is_some_and(|w| w >> (k & 63) & 1 == 1))
            }
            Some(Tuile::Absente) => Some(false),
            _ => None,
        }
    }

    /// Commune de la case de 10 m de `p` (`Some(None)` : aucune) ; `None` tant que sa tile
    /// n'est pas chargée.
    pub fn commune(&self, p: Pos) -> Option<Option<u32>> {
        match self.tiles.get(&p.tile) {
            Some(Tuile::Prete { communes, .. }) => Some(communes.as_ref().and_then(|c| c.code(p.local))),
            Some(Tuile::Absente) => Some(None),
            _ => None,
        }
    }

    /// Pistes en dur rangées dans les 9 tiles autour de `p`, avec leur référence, comme le
    /// serveur les voit ; `None` tant que l'une de ces tiles n'est pas chargée.
    pub fn pistes_autour(&self, p: Pos) -> Option<Vec<(RefPiste, Piste)>> {
        let mut v = Vec::new();
        for t in piste::tiles_autour(p.tile) {
            match self.tiles.get(&t) {
                Some(Tuile::Prete { pistes, .. }) => {
                    v.extend(pistes.iter().enumerate().map(|(k, x)| (RefPiste { tile: t, rang: k as u16 }, *x)));
                }
                Some(Tuile::Absente) => {}
                _ => return None,
            }
        }
        Some(v)
    }

    /// Bâtiment où l'on peut entrer sous `p` (B-02) : la tile qui le possède et son
    /// identifiant, s'il y en a un dans les tiles chargées autour.
    pub fn batiment_sous(&self, p: Pos) -> Option<(TileId, u64)> {
        for t in piste::tiles_autour(p.tile) {
            let Some(Tuile::Prete { bati: Some(bati), .. }) = self.tiles.get(&t) else { continue };
            let q = Pos { tile: t, local: [0.0; 2] }.vector_to(p);
            if let Some(b) = bati.bats.iter().find(|b| {
                beta1_common::batiment::occupable(b)
                    && b.polygons.iter().filter_map(|x| x.first()).any(|anneau| dedans(anneau, q))
            }) {
                return Some((t, b.id));
            }
        }
        None
    }

    /// Contour au sol d'un bâtiment de la tile `t`, si elle est chargée.
    pub fn contour(&self, t: TileId, id: u64) -> Option<Vec<Pos>> {
        let Some(Tuile::Prete { bati: Some(bati), .. }) = self.tiles.get(&t) else { return None };
        let anneau = bati.bats.iter().find(|b| b.id == id)?.polygons.first()?.first()?;
        Some(anneau.iter().map(|&[x, y]| Pos { tile: t, local: [0.0; 2] }.offset([x, y])).collect())
    }

    /// Altitude du sol (m) en `p`, si sa tile est chargée.
    pub fn altitude(&self, p: Pos) -> Option<f32> {
        match self.tiles.get(&p.tile) {
            Some(Tuile::Prete { sol, .. }) => Some(sol.altitude(p.local)),
            Some(Tuile::Absente) => Some(0.0),
            _ => None,
        }
    }
}

/// Relief des tiles.
pub struct TerrainPlugin;

impl Plugin for TerrainPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Terrain>().insert_non_send(Requetes::<Req>::new()).add_systems(
            Update,
            (demander, recevoir, degats_bati, mailler, maree, souffler, animer_chutes)
                .chain()
                .after(crate::app::placer_camera),
        );
    }
}

/// Distance de la caméra au point visé (m).
fn distance(v: &crate::vue::Vue, fenetres: &Query<&Window>) -> f32 {
    v.distance(fenetres.single().map_or(720.0, |f| f.height()))
}

/// Demande la liste des paquets, les index des paquets et les tiles autour du point visé.
fn demander(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    donnees: Res<DonneesRes>,
    fenetres: Query<&Window>,
    requetes: NonSend<Requetes<Req>>,
    mut terrain: ResMut<Terrain>,
    mut chargement: ResMut<ChargementRes>,
) {
    // Publication sans relief (pas de ligne `paquets`) : rien à attendre.
    if donnees.0.departements.is_some() && donnees.0.empreinte_paquets.is_none() {
        chargement.0.noter(Etape::ReliefDepart, 0, 0);
    }
    let (Some(p), Some(e)) = (&donnees.0.publications, &donnees.0.empreinte_paquets) else { return };
    let t = &mut *terrain;
    if !t.grain_demande {
        requetes.get_essentiel(Req::Grain, &p.url_assets(grain::CHEMIN));
        requetes.get_essentiel(Req::GrainSol, &p.url_assets(sol::CHEMIN));
        requetes.get_essentiel(Req::Arbres, &p.url_assets(modeles_arbres::CHEMIN));
        requetes.get_essentiel(Req::TexturesArbres, &p.url_assets(modeles_arbres::CHEMIN_TEXTURES));
        requetes.get_essentiel(Req::Effets, &p.url_assets(crate::feux::CHEMIN));
        t.grain_demande = true;
    }
    if !t.marees_demandees {
        match &donnees.0.empreinte_marees {
            Some(_) => requetes.get_essentiel(Req::Marees, &p.url_tiles("marees.bin")),
            None => t.marees = Some(None),
        }
        t.marees_demandees = true;
    }
    if !t.paquets_demandes {
        requetes.get_essentiel(Req::Paquets, &p.url_tiles("paquets.bin"));
        t.paquets_demandes = true;
        let _ = e;
    }
    let (Some(v), Some(paquets)) = (&vue.0, &t.paquets) else { return };
    let visible = !globe.actif() && distance(v, &fenetres) <= relief::VISIBLE;
    if !chargement.0.ferme {
        // Écran de chargement : tiles décodées (ou sans relief) à moins de 3 km du départ.
        let (mut pretes, mut total) = (0, 0);
        if visible {
            for tile in relief::autour(v.centre, relief::NIVEAUX[1]) {
                total += 1;
                pretes += u32::from(matches!(t.tiles.get(&tile), Some(Tuile::Prete { .. } | Tuile::Absente)));
            }
        }
        chargement.0.noter(Etape::ReliefDepart, pretes, total);
    }
    // Pause du repli (429) : rien de nouveau sur le réseau.
    if !visible || crate::reseau::en_pause() {
        return;
    }
    // Tiles à lire sur le réseau, par paquet (rang du département, bloc), dans l'ordre de priorité.
    let mut a_lire: Vec<(PaquetTiles, Morceaux)> = Vec::new();
    let mut examinees = 0;
    for tile in relief::autour(v.centre, relief::niveaux()[3] * 1.12) {
        if t.tiles.contains_key(&tile) {
            continue;
        }
        if examinees >= TILES_PAR_PASSE {
            break;
        }
        examinees += 1;
        let (zone, zi, iy) = (tile.zone(), tile.zone_ix(), tile.iy);
        let bloc = tile::pack_of(zi, iy);
        let mut attente = false;
        let mut trouve = None;
        for (k, (d, blocs)) in paquets.departements().iter().enumerate() {
            if relief::zone_departement(d) != zone || blocs.binary_search(&bloc).is_err() {
                continue;
            }
            let cle = (k as u16, bloc.0, bloc.1);
            match t.index.get(&cle) {
                None if t.en_vol >= EN_VOL_MAX => attente = true,
                None => {
                    let fin = tile::pack_index_len((tile::PACK_SIDE * tile::PACK_SIDE) as usize) as u64;
                    requetes.get_plage(
                        Req::Index(cle.0, bloc.0, bloc.1),
                        &p.url_tiles(&relief::chemin_paquet(d, bloc)),
                        0,
                        fin,
                    );
                    t.index.insert(cle, Index::Demande);
                    t.en_vol += 1;
                    attente = true;
                }
                Some(Index::Demande) => attente = true,
                Some(Index::Absent) => {}
                Some(Index::Pret(m)) => {
                    if let Some(&(o, l)) = m.get(&(zi, iy)) {
                        trouve = Some((k, o, l));
                    }
                }
            }
        }
        match trouve {
            Some((k, o, l)) => match a_lire.iter_mut().find(|(q, _)| *q == (k, bloc)) {
                Some((_, v)) => v.push((tile, o, l)),
                None => a_lire.push(((k, bloc), vec![(tile, o, l)])),
            },
            None if !attente => {
                t.tiles.insert(tile, Tuile::Absente);
            }
            None => {}
        }
    }
    // Une requête par plage de tiles voisines dans le fichier du paquet.
    'paquets: for ((k, bloc), morceaux) in a_lire {
        let Some((d, _)) = paquets.departements().get(k) else { continue };
        for plage in plages::regrouper(morceaux, plages::ECART, plages::MAX) {
            if t.en_vol >= EN_VOL_MAX {
                break 'paquets;
            }
            let id = t.prochaine;
            t.prochaine = t.prochaine.wrapping_add(1);
            let m = plage.morceaux.iter().map(|&(_, o, l)| (o, l)).collect();
            requetes.get_morceaux(
                Req::Plage(id),
                &p.url_tiles(&relief::chemin_paquet(d, bloc)),
                plage.debut,
                plage.fin,
                m,
            );
            for m in &plage.morceaux {
                t.tiles.insert(m.0, Tuile::Demandee);
            }
            t.plages.insert(id, (k, plage.morceaux));
            t.en_vol += 1;
        }
    }
}

/// Décodage d'une tile en tâche de fond.
type Decodage = Task<Result<Option<Decodee>, ()>>;

/// Tile décodée : sol, bâtiments, classes du sol, arbres, cases constructibles, pistes.
type Decodee = (
    Sol,
    Option<Bati>,
    Vec<u8>,
    Option<Foret>,
    Option<Bitmap>,
    Vec<Piste>,
    Vec<(u32, i32)>,
    Option<Communes10m>,
    Option<Vec<u8>>,
);

/// Décode une tile : relief de 2 m, occupation du sol, bâtiments, classes du
/// sol, estran (sous `plus_haute_mer`, cm, si la tile est côtière) ; `Ok(None)` pour une
/// tile sans relief (pleine mer : la carte suffit).
fn decoder(id: TileId, b: &[u8], region: Region, plus_haute_mer: Option<i32>) -> Result<Option<Decodee>, ()> {
    let t = tile::decode(b, true).map_err(|_| ())?;
    let Some(r) = t.section(SectionId::Relief).map_err(|_| ())? else { return Ok(None) };
    let r = rel::decode(&r, 2).map_err(|_| ())?;
    let occ = t.section(SectionId::Occupation).ok().flatten();
    let occ = occ.as_deref().and_then(|o| sections::occupation(o).ok());
    let Some(sol) = Sol::new(&r, occ) else { return Ok(None) };
    // Bâtiments illisibles : la tile reste, sans eux.
    let bati = match t.section(SectionId::Buildings) {
        Ok(Some(b)) => match sections::buildings(&b) {
            Ok(v) if !v.is_empty() => Some(Bati::new(v)),
            Ok(_) => None,
            Err(_) => {
                warn!("bâtiments illisibles");
                None
            }
        },
        _ => None,
    };
    let reseau = t.section(SectionId::Network).ok().flatten().and_then(|n| sections::network(&n).ok());
    let classes = sol::classes(occ, bati.as_ref().map_or(&[][..], |b| &b.bats[..]), reseau.as_ref());
    let foret = occ.map(|o| arbres::semer(id, o, &classes)).filter(|a| !a.is_empty()).map(|a| Foret::new(a, region));
    // Cases constructibles : le même calcul que le serveur (sections illisibles : inconnues).
    let franchissable = t.section(SectionId::Passable).ok().flatten().and_then(|b| sections::passable(&b).ok());
    let exclues =
        t.section(SectionId::Zone).ok().flatten().and_then(|b| sections::zone(&b).ok()).and_then(|z| z.excluded);
    let passages = occ.map(|o| passage::calculer(o, franchissable.as_ref(), exclues.as_ref()));
    let constructibles = passages.as_deref().map(passage::constructibles);
    // Estran : le même calcul que le serveur.
    let estran = match (occ, &passages, plus_haute_mer) {
        (Some(o), Some(p), Some(h)) => passage::estran(o, p, &r, h),
        _ => Vec::new(),
    };
    // Pistes en dur : le même calcul que le serveur (lieux illisibles : aucune).
    let pistes = t
        .section(SectionId::Places)
        .ok()
        .flatten()
        .and_then(|b| sections::places(&b).ok())
        .map(|l| piste::pistes(&l))
        .unwrap_or_default();
    let communes = t
        .section(SectionId::Communes)
        .ok()
        .flatten()
        .and_then(|b| sections::communes(&b).ok())
        .map(|c| Communes10m::new(&c));
    Ok(Some((sol, bati, classes, foret, constructibles, pistes, estran, communes, occ.map(<[u8]>::to_vec))))
}

/// Réponses reçues ; quelques tiles décodées par image.
fn recevoir(requetes: NonSend<Requetes<Req>>, mut donnees: ResMut<DonneesRes>, mut terrain: ResMut<Terrain>) {
    let t = &mut *terrain;
    for (cle, r) in requetes.drain() {
        if !matches!(
            cle,
            Req::Paquets | Req::Marees | Req::Grain | Req::GrainSol | Req::Arbres | Req::TexturesArbres | Req::Effets
        ) {
            t.en_vol = t.en_vol.saturating_sub(1);
        }
        match (cle, r) {
            (Req::Paquets, Ok(rep)) => {
                let e = donnees.0.empreinte_paquets.clone().unwrap_or_default();
                match donnees::verifier("paquets.bin", &rep.octets, &e)
                    .and_then(|()| Paquets::decode(&rep.octets).map_err(|_| "paquets.bin illisible".to_owned()))
                {
                    Ok(p) => {
                        info!("relief : {} paquets dans {} départements", p.len(), p.departements().len());
                        t.paquets = Some(p);
                    }
                    Err(e) => donnees.0.erreur = Some(e),
                }
            }
            (Req::Paquets, Err(e)) => warn!("paquets.bin : {e}"),
            (Req::Marees, r) => {
                let e = donnees.0.empreinte_marees.clone().unwrap_or_default();
                let m = r.map_err(|e| e.to_string()).and_then(|rep| {
                    donnees::verifier("marees.bin", &rep.octets, &e)?;
                    Marees::decode(&rep.octets).map_err(|_| "marees.bin illisible".to_owned())
                });
                t.marees = Some(match m {
                    Ok(m) => {
                        info!("marées : {} tiles côtières", m.tiles().len());
                        Some(m)
                    }
                    Err(e) => {
                        warn!("{e} : estran sans marée");
                        None
                    }
                });
            }
            (Req::Grain, r) => {
                let tableau = r.ok().and_then(|rep| grain::decoder(&rep.octets, grain::COUCHES));
                if tableau.is_none() {
                    warn!("{} absent ou illisible : bâtiments sans grain", grain::CHEMIN);
                }
                t.grain_recu = Some(tableau);
            }
            (Req::Effets, r) => match r.ok().and_then(|rep| {
                grain::decoder(&rep.octets, crate::feux::COUCHES_EXPLOSIONS)
                    .or_else(|| grain::decoder(&rep.octets, crate::feux::COUCHES))
            }) {
                Some(tab) => {
                    info!("effets : {} couches de {} px", tab.couches, tab.cote);
                    t.effets_recus = Some(tab);
                }
                None => warn!("{} absent ou illisible : feu sans flammes", crate::feux::CHEMIN),
            },
            (Req::GrainSol, r) => {
                let tableau = r.ok().and_then(|rep| grain::decoder(&rep.octets, sol::COUCHES));
                if tableau.is_none() {
                    warn!("{} absent ou illisible : sol sans grain", sol::CHEMIN);
                }
                t.grain_sol_recu = Some(tableau);
            }
            (Req::Arbres, r) => {
                let m = match r.map_err(|e| e.to_string()).and_then(|rep| Modeles::lire(&rep.octets)) {
                    Ok(m) => {
                        info!("arbres : {} modèles", m.modeles.len());
                        Some(m)
                    }
                    Err(e) => {
                        warn!("{} absent ou illisible ({e}) : pas d'arbres", modeles_arbres::CHEMIN);
                        None
                    }
                };
                t.arbres_recus = Some(m);
            }
            (Req::TexturesArbres, r) => {
                // Le nombre de couches est vérifié contre les modèles une fois les deux reçus.
                let tableau = r.ok().and_then(|rep| {
                    let n = rep.octets.get(8..12).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))?;
                    grain::decoder(&rep.octets, n)
                });
                if tableau.is_none() {
                    warn!("{} absent ou illisible : pas d'arbres", modeles_arbres::CHEMIN_TEXTURES);
                }
                t.textures_arbres_recues = Some(tableau);
            }
            // Refusé par la limite de débit : redemandé après la pause.
            (Req::Index(d, bx, by), Err(Echec::Sature)) => {
                t.index.remove(&(d, bx, by));
            }
            (Req::Index(d, bx, by), r) => {
                let etat = match r.ok().and_then(|rep| {
                    tile::decode_pack_index(rep.plage(0, rep.debut + rep.octets.len() as u64).unwrap_or(&[])).ok()
                }) {
                    Some(e) => {
                        Index::Pret(e.into_iter().map(|p| ((p.ix, p.iy), (p.offset, u64::from(p.len)))).collect())
                    }
                    None => Index::Absent,
                };
                t.index.insert((d, bx, by), etat);
            }
            (Req::Plage(id), r) => {
                // Redécoupée en tiles, décodées ensuite quelques-unes par image.
                let (k, morceaux) = t.plages.remove(&id).unwrap_or_default();
                if let Err(e) = &r {
                    debug!("relief : plage de {} tiles : {e}", morceaux.len());
                }
                for (tile, o, l) in morceaux {
                    // Tile oubliée pendant le vol, ou déjà servie par une autre requête
                    // (oubliée puis redemandée) : rien à faire.
                    if !attendue(&t.tiles, tile) {
                        continue;
                    }
                    if let Err(Echec::Sature) = r {
                        t.tiles.remove(&tile);
                        continue;
                    }
                    match r.as_ref().ok().and_then(|rep| rep.plage(o, o + l)) {
                        Some(b) => t.recues.push_back((tile, k, b.to_vec())),
                        None => {
                            t.tiles.insert(tile, Tuile::Absente);
                        }
                    }
                }
            }
        }
    }
    // Décodage en tâches de fond (relief, sol, bâtiments, semis des arbres :
    // quelques millisecondes par tile), sur tous les cœurs.
    // L'estran d'une tile se calcule depuis sa plus haute mer : les marées d'abord.
    while t.decodages.len() < DECODAGES_EN_VOL && marees_pretes(t) {
        let Some((id, k, b)) = t.recues.pop_front() else { break };
        let plus_haute_mer = t.marees.as_ref().and_then(|m| m.as_ref()?.constantes(id)).map(|c| c.plus_haute_mer());
        // Région forestière du département de la tile (modèles d'arbres pondérés).
        let region =
            t.paquets.as_ref().and_then(|p| p.departements().get(k)).map_or(Region::default(), |(d, _)| Region::de(d));
        let tache = AsyncComputeTaskPool::get().spawn(async move { decoder(id, &b, region, plus_haute_mer) });
        t.decodages.push((id, k, tache));
    }
    let mut i = 0;
    while i < t.decodages.len() {
        let Some(r) = block_on(future::poll_once(&mut t.decodages[i].2)) else {
            i += 1;
            continue;
        };
        let (id, k, _) = t.decodages.swap_remove(i);
        let etat = match r {
            Ok(Some((sol, bati, classes, foret, constructibles, pistes, estran, communes, occupation))) => {
                Tuile::Prete {
                    sol: Box::new(sol),
                    niveau: None,
                    entite: None,
                    mesh: None,
                    bati: bati.map(Box::new),
                    classes: Some(classes),
                    mat_sol: None,
                    departement: k,
                    bati_faits: 0,
                    bati_entites: Vec::new(),
                    bati_loin: false,
                    degats: DegatsBati::default(),
                    foret: foret.map(Box::new),
                    arbres_faits: vec![None; arbres::MORCEAUX],
                    constructibles: constructibles.map(Box::new),
                    pistes,
                    estran,
                    maree: None,
                    communes: communes.map(Box::new),
                    occupation: occupation.map(std::sync::Arc::new),
                }
            }
            Ok(None) => Tuile::Absente,
            Err(()) => {
                warn!("relief : tile ({}, {}) illisible", id.ix, id.iy);
                Tuile::Absente
            }
        };
        // Tile oubliée entre-temps (caméra partie), ou déjà prête (décodée deux fois) : le
        // résultat est jeté. Écraser une tile prête perdrait les entités de ses maillages,
        // qui resteraient affichées sous les nouveaux.
        if attendue(&t.tiles, id) {
            t.tiles.insert(id, etat);
        }
    }
}

/// Les marées sont connues (prêtes ou absentes) ; prêtes, elles attendent les surcharges du
/// catalogue (reçu au handshake) pour que l'estran suive la même plus haute mer qu'au serveur.
fn marees_pretes(t: &Terrain) -> bool {
    match &t.marees {
        None => false,
        Some(None) => true,
        Some(Some(_)) => t.marees_surchargees || t.au_menu,
    }
}

/// Une minute de jeu, en millisecondes.
const MINUTE: i64 = 60_000;

/// Classes du sol d'une tile côtière sous une marée : les `couvertes` premières cases de
/// l'estran sont dans l'eau (classe « mer »), une case de mer découverte est de la grève
/// (classe « sable ») ; les autres gardent leur classe.
fn classes_sous_maree(base: &[u8], estran: &[(u32, i32)], couvertes: usize) -> Vec<u8> {
    let mut cl = base.to_vec();
    for (j, &(k, _)) in estran.iter().enumerate() {
        let Some(c) = cl.get_mut(k as usize) else { continue };
        if j < couvertes {
            *c = sol::classe::MER;
        } else if *c == sol::classe::MER {
            *c = sol::classe::SABLE;
        }
    }
    cl
}

/// Marée sur les tiles côtières posées : surcharges du catalogue appliquées une fois, puis,
/// chaque minute de jeu (et sur une tile qui vient d'être posée), l'estran couvert ou
/// découvert redessiné là où il change.
fn maree(
    etat: Res<StateRes>,
    serveur: Option<Res<crate::app::ServeurRes>>,
    mut terrain: ResMut<Terrain>,
    mut images: ResMut<Assets<Image>>,
    mut mats_sol: ResMut<Assets<MatSol>>,
) {
    let t = &mut *terrain;
    t.au_menu = serveur.is_some_and(|s| s.au_menu());
    if !t.marees_surchargees
        && let Some(Some(m)) = &mut t.marees
        && let Some(c) = &etat.0.catalogue
    {
        for s in c.surcharges_marees() {
            m.surcharger(s.source, &s.tiles);
        }
        t.marees_surchargees = true;
    }
    let (Some(Some(marees)), Some(ms)) = (&t.marees, etat.0.heure(0.0)) else { return };
    let minute = ms.div_euclid(MINUTE);
    let nouvelle = t.minute_maree != Some(minute);
    t.minute_maree = Some(minute);
    let a = Arguments::new(minute * MINUTE);
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { estran, maree: Some((base, affichees)), mat_sol: Some((mat, image)), .. } = tuile else {
            continue;
        };
        if !nouvelle && *affichees != usize::MAX {
            continue;
        }
        let Some(h) = marees.hauteur(*id, &a) else { continue };
        // Bord de l'eau dessiné au niveau de la marée (`sol.wesl`).
        let niveau = SolExt::niveau(h as f32);
        if let Some(mut m) = mats_sol.get_mut(mat.id())
            && m.extension.reglage.w != niveau
        {
            m.extension.reglage.w = niveau;
        }
        let n = passage::couvertes(estran, (h * 100.0).round() as i32);
        if n == *affichees {
            continue;
        }
        *affichees = n;
        let _ = images.insert(image.id(), image_classes(classes_sous_maree(base, estran, n)));
        // Le matériau est repréparé avec la nouvelle image.
        let _ = mats_sol.get_mut(mat.id());
    }
}

/// Prochaine pleine ou basse mer de la tile `t` après `ms` (heure UTC), dans les 13 h : (heure,
/// hauteur dans le système du relief en m, pleine mer) ; `None` hors des tiles côtières.
pub fn prochaine_maree(terrain: &Terrain, t: TileId, ms: i64) -> Option<(i64, f64, bool)> {
    let m = terrain.marees.as_ref()?.as_ref()?;
    m.extremes(t, ms, ms + 13 * 3_600_000).into_iter().find(|e| e.0 > ms)
}

/// La tile est demandée et n'a pas encore de résultat : seule une tile dans cet état reçoit
/// celui d'une requête ou d'un décodage. Une tile oubliée (caméra partie) puis redemandée
/// pendant que sa première requête était en vol est servie deux fois : la seconde réponse
/// ne doit pas remplacer la tile déjà posée.
fn attendue(tiles: &BTreeMap<TileId, Tuile>, id: TileId) -> bool {
    matches!(tiles.get(&id), Some(Tuile::Demandee))
}

/// Maillage Bevy d'un maillage du relief.
fn mesh(m: relief::Maillage) -> Mesh {
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, m.normales)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, m.couleurs)
        .with_inserted_indices(Indices::U32(m.indices));
    // Repère en mètres (sol, toits) ou de façade (murs) ; code de façade (bâtiments).
    if !m.uv.is_empty() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, m.uv);
    }
    if !m.uv_b.is_empty() {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, m.uv_b);
    }
    mesh
}

/// Un maillage à refaire, pris dans le budget de sommets de l'image.
#[derive(Clone, Copy)]
enum Travail {
    /// Relief d'une tile au niveau voulu.
    Relief(TileId, u8),
    /// Morceaux de bâtiments qui manquent à une tile.
    Bati(TileId),
    /// Morceau d'arbres d'une tile au palier voulu.
    Arbres(TileId, usize, Palier),
}

/// Travaux d'une image : (rang, distance à la caméra en mètres, travail) ; rang 0
/// pour le relief, fait avant le reste.
type Travaux = Vec<(u8, f32, Travail)>;

/// Niveau de détail de chaque tile prête ; tiles posées, cachées de loin ou sur
/// le globe, oubliées au-delà de 16 km. Les maillages à refaire sont faits
/// ensuite, dans le budget de sommets de l'image : le relief d'abord, puis le
/// plus proche de la caméra.
#[allow(clippy::too_many_arguments)]
fn mailler(
    mut commands: Commands,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut terrain: ResMut<Terrain>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats_sol: ResMut<Assets<MatSol>>,
    mut mats_bati: ResMut<Assets<MatBatiment>>,
    mut mats_arbres: ResMut<Assets<MatArbre>>,
    mut images: ResMut<Assets<Image>>,
    mut poses: Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    etat: Res<StateRes>,
) {
    let Some(v) = &vue.0 else { return };
    let Ok(cam) = cameras.single() else { return };
    let visible = !globe.actif() && distance(v, &fenetres) <= relief::VISIBLE;
    let t = &mut *terrain;
    if let Some(recu) = t.grain_sol_recu.take() {
        t.grain_sol = Some(recu.map(|g| images.add(image_grain(g))));
    }
    // Le sol attend son grain (reçu ou absent).
    let grain_sol = t.grain_sol.clone();
    // Oubli des tiles lointaines (données et maillages).
    let loin: Vec<TileId> = t
        .tiles
        .keys()
        .filter(|id| v.centre.distance(Pos { tile: **id, local: [0.0, 0.0] }) > oubli())
        .copied()
        .collect();
    for id in loin {
        if let Some(Tuile::Prete { entite, mesh, mut bati_entites, mat_sol, arbres_faits, .. }) = t.tiles.remove(&id) {
            for (e, h, _) in arbres_faits.into_iter().flatten() {
                commands.entity(e).despawn();
                if let Some(h) = h {
                    meshes.remove(&h);
                }
            }
            if let Some((m, i)) = mat_sol {
                mats_sol.remove(&m);
                images.remove(&i);
            }
            if let Some(e) = entite {
                commands.entity(e).despawn();
            }
            if let Some(m) = mesh {
                meshes.remove(&m);
            }
            rendre(&mut commands, &mut meshes, &mut bati_entites);
        }
    }
    let mut travaux: Travaux = Vec::new();
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { sol, niveau, entite, mesh: m, classes, mat_sol, estran, maree, .. } = tuile else {
            continue;
        };
        let Some(grain_sol) = &grain_sol else { continue };
        if mat_sol.is_none()
            && let Some(cl) = classes.take()
        {
            if !estran.is_empty() {
                *maree = Some((cl.clone().into_boxed_slice(), usize::MAX));
            }
            let i = images.add(image_classes(cl));
            let base =
                StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 1.0, reflectance: 0.1, ..default() };
            *mat_sol = Some((mats_sol.add(MatSol { base, extension: SolExt::new(i.clone(), grain_sol.clone()) }), i));
        }
        if mat_sol.is_none() {
            continue;
        }
        let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
        let centre = Vec3::new(c[0], c[1], sol.altitude([0.0, 0.0]));
        let d = cam.translation.distance(centre);
        let voulu = if visible { relief::niveau(d, *niveau) } else { *niveau };
        if voulu != *niveau {
            match voulu {
                // L'ancien maillage reste affiché jusqu'au nouveau.
                Some(n) => travaux.push((0, d, Travail::Relief(*id, n))),
                // Trop loin : maillage et entité rendus tout de suite, sans coût.
                None => {
                    if let Some(old) = m.take() {
                        meshes.remove(&old);
                    }
                    if let Some(e) = entite.take() {
                        commands.entity(e).despawn();
                    }
                    *niveau = None;
                }
            }
        }
        if let Some(e) = entite
            && let Ok((mut tr, mut vis)) = poses.get_mut(*e)
        {
            tr.translation = Vec3::new(c[0], c[1], 0.0);
            let voulue = if visible { Visibility::Inherited } else { Visibility::Hidden };
            if *vis != voulue {
                *vis = voulue;
            }
        }
    }
    if let Some(recu) = t.grain_recu.take() {
        t.grain = Some(recu.map(|g| images.add(image_grain(g))));
    }
    let affichage = etat.0.affichage.as_ref();
    batir(&mut commands, v, visible, cam.translation, t, affichage, &mut meshes, &mut poses, &mut travaux);
    let materiau = t
        .mat_arbres
        .get_or_insert_with(|| {
            mats_arbres.add(MatArbre {
                // Feuillage découpé : transparence en tout ou rien (ombres comprises), les
                // deux faces des cartes ; sans `double_sided`, la normale d'enveloppe n'est
                // pas retournée sur la face arrière (la houppe s'éclaire comme un volume).
                base: StandardMaterial {
                    base_color: Color::WHITE,
                    perceptual_roughness: 0.9,
                    reflectance: 0.2,
                    alpha_mode: AlphaMode::Mask(0.5),
                    cull_mode: None,
                    ..default()
                },
                extension: Vent::default(),
            })
        })
        .clone();
    // Modèles et textures des arbres : posés ensemble, une fois les deux reçus ;
    // l'un absent, ou des textures qui ne vont pas avec les modèles : pas d'arbres.
    if t.arbres_recus.is_some() && t.textures_arbres_recues.is_some() {
        let (recu, textures) = (t.arbres_recus.take().flatten(), t.textures_arbres_recues.take().flatten());
        t.modeles_arbres = Some(match (recu, textures) {
            (Some(modeles), Some(tab)) if tab.couches as usize == modeles.genres.len() && tab.cote == modeles.cote => {
                if let Some(mut mat) = mats_arbres.get_mut(&materiau) {
                    mat.extension.textures = Some(images.add(image_grain(tab)));
                }
                let meshes =
                    modeles.modeles.iter().map(|m| [0, 1].map(|n| meshes.add(mesh_modele(&m.niveaux[n])))).collect();
                Some(ModelesArbres { modeles, meshes })
            }
            (Some(m), Some(tab)) => {
                warn!(
                    "{} : {} couches de {} px, les modèles en attendent {} de {} : pas d'arbres",
                    modeles_arbres::CHEMIN_TEXTURES,
                    tab.couches,
                    tab.cote,
                    m.genres.len(),
                    m.cote
                );
                None
            }
            _ => None,
        });
    }
    // Feu (A-06) : arbres des cases brûlées, d'après le dernier état reçu de chaque tile.
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { foret: Some(foret), .. } = tuile else { continue };
        let Some(f) = etat.0.feux.get(id) else { continue };
        let n = f.brulees.len();
        if n != foret.brulees_vues {
            foret.brulees_vues = n;
            foret.bruler(|k| f.brulees.contient(k));
        }
    }
    boiser(&mut commands, v, visible, cam.translation, t, &mut meshes, &mut poses, &mut travaux);
    travaux.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut budget = SOMMETS_PAR_IMAGE;
    for (_, _, travail) in travaux {
        if budget == 0 {
            break;
        }
        let sommets = match travail {
            Travail::Relief(id, n) => faire_relief(&mut commands, v, t, id, n, &mut meshes),
            Travail::Bati(id) => faire_bati(&mut commands, v, t, id, affichage, &mut meshes, &mut mats_bati, budget),
            Travail::Arbres(id, k, p) => faire_arbres(&mut commands, v, t, id, k, p, &materiau, &mut meshes),
        };
        budget = budget.saturating_sub(sommets);
    }
}

/// Maille le relief de la tile `id` au niveau `n` ; rend le nombre de sommets.
fn faire_relief(
    commands: &mut Commands,
    v: &crate::vue::Vue,
    t: &mut Terrain,
    id: TileId,
    n: u8,
    meshes: &mut Assets<Mesh>,
) -> usize {
    let Some(Tuile::Prete { sol, niveau, entite, mesh: m, mat_sol: Some((materiau, _)), .. }) = t.tiles.get_mut(&id)
    else {
        return 0;
    };
    let maillage = relief::mailler(sol, n, JUPE);
    let sommets = maillage.positions.len();
    let h = meshes.add(mesh(maillage));
    if let Some(old) = m.replace(h.clone()) {
        meshes.remove(&old);
    }
    match entite {
        Some(e) => {
            commands.entity(*e).insert(Mesh3d(h));
        }
        None => {
            let c = v.monde(Pos { tile: id, local: [0.0, 0.0] });
            *entite = Some(
                commands
                    // Le relief reçoit les ombres sans en projeter : sous un soleil
                    // rasant, son ombre en cascade lointaine fait des escaliers.
                    .spawn((
                        Mesh3d(h),
                        MeshMaterial3d(materiau.clone()),
                        Transform::from_xyz(c[0], c[1], 0.0),
                        bevy::light::NotShadowCaster,
                    ))
                    .id(),
            );
        }
    }
    *niveau = Some(n);
    sommets
}

/// Maillage d'un niveau d'un modèle d'arbre (instances) : pied à l'origine,
/// hauteur 1 ; couche de texture en alpha de la couleur ; poids de flexion
/// (uv_b.x) = hauteur du sommet, phase (uv_b.y) nulle (le shader la tire de la
/// position de l'instance).
fn mesh_modele(n: &modeles_arbres::Niveau) -> Mesh {
    mesh(relief::Maillage {
        positions: n.positions.clone(),
        normales: n.normales.clone(),
        couleurs: n.couches.iter().map(|&c| [1.0, 1.0, 1.0, f32::from(c)]).collect(),
        uv: n.uv.clone(),
        uv_b: n.positions.iter().map(|p| [p[2].clamp(0.0, 1.0), 0.0]).collect(),
        indices: n.indices.clone(),
    })
}

/// Palier voulu d'un morceau à la distance `d`, avec hystérésis : on ne
/// repasse au palier plus fin, ou on ne garde le palier actuel, qu'un peu plus loin.
fn palier(d: f32, present: Option<Palier>) -> Option<Palier> {
    let horizon = crate::options::arbres_m();
    let loin = (ARBRES_LOIN.0.min(horizon), ARBRES_LOIN.1.min(horizon + RETOUR_HORIZON / 2.0));
    let garde = |p: Palier, (entree, sortie): (f32, f32)| d < entree || (present == Some(p) && d < sortie);
    if garde(Palier::Pres, ARBRES_PRES) {
        Some(Palier::Pres)
    } else if garde(Palier::Moyen, ARBRES_MOYEN) || (present == Some(Palier::Pres) && d < ARBRES_MOYEN.1) {
        Some(Palier::Moyen)
    } else if garde(Palier::Loin, loin) || (matches!(present, Some(Palier::Pres | Palier::Moyen)) && d < loin.1) {
        Some(Palier::Loin)
    } else if d < horizon || (present.is_some() && d < horizon + RETOUR_HORIZON) {
        Some(Palier::Horizon)
    } else {
        None
    }
}

/// Arbres : morceaux posés selon leur distance à la caméra (instances,
/// enveloppes, enveloppes simples, rien), cachés sur la carte et le globe ;
/// ceux à refaire vont dans `travaux`. Rien tant que les modèles ne sont pas là.
#[allow(clippy::too_many_arguments)]
fn boiser(
    commands: &mut Commands,
    v: &crate::vue::Vue,
    visible: bool,
    camera: Vec3,
    t: &mut Terrain,
    meshes: &mut Assets<Mesh>,
    poses: &mut Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    travaux: &mut Travaux,
) {
    let Some(Some(_)) = &t.modeles_arbres else { return };
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { sol, niveau, foret: Some(foret), arbres_faits, .. } = tuile else { continue };
        let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
        for (k, fait) in arbres_faits.iter_mut().enumerate() {
            if foret.morceaux[k].is_empty() {
                continue;
            }
            let m = arbres::centre_morceau(k);
            let centre = Vec3::new(c[0] + m[0], c[1] + m[1], sol.altitude(m));
            let d = camera.distance(centre);
            let present = fait.as_ref().map(|f| f.2);
            let voulu = if !visible || niveau.is_none() { None } else { palier(d, present) };
            if !visible && present.is_some() {
                // Globe ou carte : cachés, gardés pour le retour au sol.
                if let Some((e, ..)) = fait
                    && let Ok((_, mut vis)) = poses.get_mut(*e)
                {
                    *vis = Visibility::Hidden;
                }
                continue;
            }
            match (present, voulu) {
                (Some(_), None) => {
                    if let Some((e, h, _)) = fait.take() {
                        commands.entity(e).despawn();
                        if let Some(h) = h {
                            meshes.remove(&h);
                        }
                    }
                }
                (p, Some(pv)) if p != Some(pv) => travaux.push((1, d, Travail::Arbres(*id, k, pv))),
                // Des arbres y ont brûlé : refait au même palier.
                (Some(p), Some(_)) if foret.sales[k] => travaux.push((1, d, Travail::Arbres(*id, k, p))),
                _ => {}
            }
            if let Some((e, ..)) = fait
                && let Ok((mut tr, mut vis)) = poses.get_mut(*e)
            {
                tr.translation = Vec3::new(c[0], c[1], 0.0);
                if *vis != Visibility::Inherited {
                    *vis = Visibility::Inherited;
                }
            }
        }
    }
}

/// Pose le morceau `k` d'arbres de la tile `id` au palier `palier` ; rend son
/// coût en sommets (les instances comptées pour [`COUT_INSTANCE`] chacune).
#[allow(clippy::too_many_arguments)]
fn faire_arbres(
    commands: &mut Commands,
    v: &crate::vue::Vue,
    t: &mut Terrain,
    id: TileId,
    k: usize,
    palier: Palier,
    materiau: &Handle<MatArbre>,
    meshes: &mut Assets<Mesh>,
) -> usize {
    let Terrain { tiles, modeles_arbres, .. } = t;
    let Some(Some(modeles)) = modeles_arbres else { return 0 };
    let Some(Tuile::Prete { sol, foret: Some(foret), arbres_faits, .. }) = tiles.get_mut(&id) else { return 0 };
    let c = v.monde(Pos { tile: id, local: [0.0, 0.0] });
    let e = match &arbres_faits[k] {
        Some((e, ..)) => *e,
        // Visibility explicite : au palier proche, l'entité n'a pas de maillage
        // (qui l'apporterait) mais porte les instances, qui en héritent.
        None => commands
            .spawn((MeshMaterial3d(materiau.clone()), Transform::from_xyz(c[0], c[1], 0.0), Visibility::default()))
            .id(),
    };
    let ancien = arbres_faits[k].as_mut().and_then(|f| f.1.take());
    // Instances du palier précédent : remplacées en même temps que le maillage.
    commands.entity(e).despawn_related::<Children>();
    let mut cout = 0;
    let nouveau = if palier == Palier::Pres {
        let inst = foret.instances(k, sol, &modeles.modeles);
        cout = inst.len() * COUT_INSTANCE;
        commands.entity(e).remove::<Mesh3d>().with_children(|parent| {
            for i in inst {
                let Some(h) = modeles.meshes.get(i.modele as usize) else { continue };
                parent.spawn((
                    Mesh3d(h[i.niveau as usize].clone()),
                    MeshMaterial3d(materiau.clone()),
                    Transform {
                        translation: Vec3::from(i.pied),
                        rotation: Quat::from_rotation_z(i.rotation),
                        scale: Vec3::from(i.echelle),
                    },
                ));
            }
        });
        None
    } else {
        let m = foret.mailler(k, sol, palier, &modeles.modeles);
        if m.indices.is_empty() {
            // Rien à ce palier (au loin, un morceau de sous-étage seul) : pas de maillage vide.
            commands.entity(e).remove::<Mesh3d>();
            None
        } else {
            cout = m.positions.len();
            let h = meshes.add(mesh(m));
            // Le nouveau maillage remplace l'ancien sur la même entité : pas de trou d'une image.
            commands.entity(e).insert(Mesh3d(h.clone()));
            // À l'horizon, pas d'ombre : la passe d'ombre coûterait autant que l'image.
            if palier == Palier::Horizon {
                commands.entity(e).insert(bevy::light::NotShadowCaster);
            } else {
                commands.entity(e).remove::<bevy::light::NotShadowCaster>();
            }
            Some(h)
        }
    };
    if let Some(h) = ancien {
        meshes.remove(&h);
    }
    arbres_faits[k] = Some((e, nouveau, palier));
    foret.sales[k] = false;
    cout
}

/// Vent des arbres : celui du centre de la vue, tourné dans le repère du rendu ; phase bornée (C-01).
fn souffler(
    etat: Res<StateRes>,
    vue: Res<VueRes>,
    temps: Res<Time>,
    terrain: Res<Terrain>,
    mut mats: ResMut<Assets<MatArbre>>,
    mut phase: Local<f32>,
) {
    *phase = (*phase + temps.delta_secs()).rem_euclid(1000.0);
    let (Some(v), Some(h)) = (&vue.0, &terrain.mat_arbres) else { return };
    let Some(g) = beta1_common::geodesie::geo_de(v.centre) else { return };
    let (est, nord) = crate::ciel::repere(v.centre.tile.zone(), g);
    let m = etat.0.meteo;
    let [u, w] = m.vent_ms();
    let vent = Vec4::new(u * est[0] + w * nord[0], u * est[1] + w * nord[1], m.rafales_ms(), *phase);
    if let Some(mut mat) = mats.get_mut(h)
        && mat.extension.vent != vent
    {
        mat.extension.vent = vent;
    }
}

/// Rend les maillages des bâtiments d'une tile.
fn rendre(commands: &mut Commands, meshes: &mut Assets<Mesh>, entites: &mut Vec<(Entity, Handle<Mesh>)>) {
    for (e, h) in entites.drain(..) {
        commands.entity(e).despawn();
        meshes.remove(&h);
    }
}

/// Bâtiments : tiles qui en portent à moins de 12 km (niveau de relief voulu),
/// rendus plus loin, posés comme le relief, cachés sur la carte et le globe ; les
/// tiles dont des morceaux manquent vont dans `travaux`. Sans affichage du
/// serveur, ni grain (reçu ou absent), rien n'est maillé.
#[allow(clippy::too_many_arguments)]
fn batir(
    commands: &mut Commands,
    v: &crate::vue::Vue,
    visible: bool,
    camera: Vec3,
    t: &mut Terrain,
    affichage: Option<&Affichage>,
    meshes: &mut Assets<Mesh>,
    poses: &mut Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    travaux: &mut Travaux,
) {
    let pret = affichage.is_some() && t.grain.is_some();
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { sol, niveau, bati, bati_faits, bati_entites, bati_loin, degats, .. } = tuile else {
            continue;
        };
        let jusqu_a = crate::options::niveau_batiments();
        let voulu = visible && bati.is_some() && niveau.is_some_and(|n| n <= jusqu_a);
        let loin = niveau.is_some_and(|n| n > NIVEAU_BATI.min(jusqu_a));
        // Passée d'un côté à l'autre des 7 km : refaite au niveau voulu.
        if voulu && *bati_faits > 0 && *bati_loin != loin {
            rendre(commands, meshes, bati_entites);
            degats.vider();
            *bati_faits = 0;
        }
        if voulu && *bati_faits == 0 {
            *bati_loin = loin;
        }
        if !voulu {
            if *bati_faits > 0 && !visible {
                // Globe ou carte : caché, gardé pour le retour au sol.
                for (e, _) in bati_entites.iter() {
                    if let Ok((_, mut vis)) = poses.get_mut(*e) {
                        *vis = Visibility::Hidden;
                    }
                }
            } else if *bati_faits > 0 {
                rendre(commands, meshes, bati_entites);
                degats.vider();
                *bati_faits = 0;
            }
            continue;
        }
        let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
        for (e, _) in bati_entites.iter() {
            if let Ok((mut tr, mut vis)) = poses.get_mut(*e) {
                tr.translation = Vec3::new(c[0], c[1], 0.0);
                if *vis != Visibility::Inherited {
                    *vis = Visibility::Inherited;
                }
            }
        }
        if pret && (*bati_faits < batiments::MORCEAUX || degats.a_faire()) {
            let d = camera.distance(Vec3::new(c[0], c[1], sol.altitude([0.0, 0.0])));
            travaux.push((1, d, Travail::Bati(*id)));
        }
    }
}

/// Maille les morceaux de bâtiments qui manquent à la tile `id`, aux teintes du
/// style de son département, tant que `budget` n'est pas atteint ; rend le
/// nombre de sommets maillés.
#[allow(clippy::too_many_arguments)]
fn faire_bati(
    commands: &mut Commands,
    v: &crate::vue::Vue,
    t: &mut Terrain,
    id: TileId,
    affichage: Option<&Affichage>,
    meshes: &mut Assets<Mesh>,
    mats_bati: &mut Assets<MatBatiment>,
    budget: usize,
) -> usize {
    let Terrain { tiles, paquets, materiaux_bati, grain, .. } = t;
    let (Some(affichage), Some(grain)) = (affichage, grain.clone()) else { return 0 };
    let Some(Tuile::Prete { sol, bati: Some(bati), departement, bati_faits, bati_entites, bati_loin, degats, .. }) =
        tiles.get_mut(&id)
    else {
        return 0;
    };
    let d = paquets.as_ref().and_then(|p| p.departements().get(*departement)).map_or("", |(d, _)| d.as_str());
    let style = affichage.style(d);
    let materiau = materiaux_bati
        .entry(style.id.clone())
        .or_insert_with(|| {
            mats_bati.add(MatBatiment {
                base: StandardMaterial {
                    base_color: Color::WHITE,
                    perceptual_roughness: 1.0,
                    reflectance: 0.1,
                    ..default()
                },
                extension: Facade::new(&style.facade, grain),
            })
        })
        .clone();
    let c = v.monde(Pos { tile: id, local: [0.0, 0.0] });
    let mut sommets = 0;
    // Bâtiments qui s'effondrent (P-27) : leur maillage d'avant, qui s'affaisse.
    for (liste, dir, debut) in std::mem::take(&mut degats.chutes) {
        let m = bati.mailler_ces(liste.iter().copied(), sol, style, *bati_loin);
        if m.indices.is_empty() {
            continue;
        }
        sommets += m.positions.len();
        let centres = bati.centres();
        let n = liste.len().max(1) as f32;
        let pivot = liste.iter().map(|(i, _)| sol.altitude(centres[*i as usize])).sum::<f32>() / n;
        let h = meshes.add(mesh(m));
        commands.spawn((
            Mesh3d(h.clone()),
            MeshMaterial3d(materiau.clone()),
            Transform::from_xyz(c[0], c[1], 0.0),
            bevy::light::NotShadowCaster,
            Chute { tile: id, debut, pivot, dir, mesh: h },
        ));
    }
    // Morceaux à refaire : le nouveau maillage posé avant que l'ancien ne parte (pas de trou).
    let refaire: Vec<usize> = std::mem::take(&mut degats.refaire);
    for k in refaire {
        let m = bati.mailler(k, sol, style, *bati_loin, &degats.etats);
        sommets += m.positions.len();
        let neuf = (!m.indices.is_empty()).then(|| {
            let h = meshes.add(mesh(m));
            let mut e = commands.spawn((
                Mesh3d(h.clone()),
                MeshMaterial3d(materiau.clone()),
                Transform::from_xyz(c[0], c[1], 0.0),
            ));
            if *bati_loin {
                e.insert(bevy::light::NotShadowCaster);
            }
            (e.id(), h)
        });
        let mut i = 0;
        while i < bati_entites.len() {
            if degats.morceaux.get(i) == Some(&k) {
                let (e, h) = bati_entites.remove(i);
                degats.morceaux.remove(i);
                commands.entity(e).despawn();
                meshes.remove(&h);
            } else {
                i += 1;
            }
        }
        if let Some(x) = neuf {
            bati_entites.push(x);
            degats.morceaux.push(k);
        }
    }
    while *bati_faits < batiments::MORCEAUX && sommets < budget {
        let k = *bati_faits;
        *bati_faits += 1;
        if bati.morceaux[k].is_empty() {
            continue;
        }
        let m = bati.mailler(k, sol, style, *bati_loin, &degats.etats);
        if m.indices.is_empty() {
            continue;
        }
        sommets += m.positions.len();
        let h = meshes.add(mesh(m));
        let mut e =
            commands.spawn((Mesh3d(h.clone()), MeshMaterial3d(materiau.clone()), Transform::from_xyz(c[0], c[1], 0.0)));
        if *bati_loin {
            e.insert(bevy::light::NotShadowCaster);
        }
        bati_entites.push((e.id(), h));
        degats.morceaux.push(k);
    }
    sommets
}

/// Dégâts du souffle sur les bâtiments d'une tile (P-27).
/// Un effondrement à montrer : bâtiments et leur état d'avant, sens du souffle, horloge de l'explosion.
type ChuteAFaire = (Vec<(u32, u8)>, [f32; 2], f64);

#[derive(Default)]
pub(crate) struct DegatsBati {
    /// Morceau de chaque entité de `bati_entites`, dans le même ordre.
    morceaux: Vec<usize>,
    /// État montré de chaque bâtiment (vide : tous intacts).
    etats: Vec<u8>,
    /// Morceaux à refaire.
    refaire: Vec<usize>,
    /// Effondrements à montrer : bâtiments et leur état d'avant, sens du souffle, horloge de l'explosion.
    chutes: Vec<ChuteAFaire>,
    /// Heure d'arrivée du front sur chaque bâtiment (horloge de l'explosion), avec sa clé.
    arrivees: Option<((usize, usize, u64), Vec<f64>)>,
}

impl DegatsBati {
    /// Tout le bâti de la tile est rendu : plus rien d'ancien à remplacer ni à faire tomber.
    fn vider(&mut self) {
        self.morceaux.clear();
        self.refaire.clear();
        self.chutes.clear();
    }
    fn a_faire(&self) -> bool {
        !self.refaire.is_empty() || !self.chutes.is_empty()
    }
}

/// Durée d'un effondrement (s, horloge de l'explosion).
const DUREE_CHUTE: f64 = 1.6;

/// Un bâtiment qui s'effondre : son maillage d'avant s'affaisse sur ses gravats.
#[derive(Component)]
pub(crate) struct Chute {
    tile: TileId,
    debut: f64,
    pivot: f32,
    dir: [f32; 2],
    mesh: Handle<Mesh>,
}

/// P-27 : l'état des bâtiments envoyé par le serveur, montré au passage du front de choc ;
/// les morceaux touchés sont refaits, les effondrements lancés.
fn degats_bati(state: Res<StateRes>, nucleaire: Res<crate::nucleaire::Nucleaire>, mut terrain: ResMut<Terrain>) {
    if state.0.degats.is_empty() {
        return;
    }
    let h = nucleaire.horloge;
    for (id, tuile) in &mut terrain.tiles {
        let Tuile::Prete { bati: Some(bati), bati_faits, degats, .. } = tuile else { continue };
        let Some(etats) = state.0.degats.get(id) else { continue };
        if etats.len() != bati.bats.len() {
            continue;
        }
        let cle = (std::sync::Arc::as_ptr(etats) as usize, nucleaire.detonations.len(), nucleaire.calage);
        if degats.arrivees.as_ref().is_none_or(|(c, _)| *c != cle) {
            let centres = bati.centres();
            let arr: Vec<f64> = etats
                .iter()
                .zip(&centres)
                .map(|(&e, c)| {
                    if e == 0 {
                        return f64::INFINITY;
                    }
                    let p = Pos { tile: *id, local: *c };
                    // Sans explosion connue : tout de suite.
                    nucleaire
                        .detonations
                        .iter()
                        .map(|d| {
                            let v = d.pied.vector_to(p);
                            d.debut + f64::from(d.lois.arrivee(v[0].hypot(v[1])))
                        })
                        .fold(
                            if nucleaire.detonations.is_empty() { f64::NEG_INFINITY } else { f64::INFINITY },
                            f64::min,
                        )
                })
                .collect();
            let n = etats.iter().filter(|&&e| e > 0).count();
            let premier = arr.iter().copied().fold(f64::INFINITY, f64::min) - h;
            info!("P-27 : dégâts de la tile ({}, {}) : {n} bâtiments touchés, front dans {premier:.1} s", id.ix, id.iy);
            degats.arrivees = Some((cle, arr));
        }
        let Some((_, arr)) = &degats.arrivees else { continue };
        if degats.etats.len() != etats.len() {
            degats.etats = vec![0; etats.len()];
        }
        let mut chute = Vec::new();
        let mut refaire = Vec::new();
        let feux = state.0.feux_bati.get(id);
        for i in 0..etats.len() {
            // État montré : les dégâts au passage du front, et le bit de la carcasse brûlée.
            let brule = feux.is_some_and(|f| f.get(i) == Some(&beta1_common::protocol::BATIMENT_BRULE));
            let voulu = (if h >= arr[i] { etats[i] } else { 0 }) | if brule { batiments::BRULE } else { 0 };
            if voulu == degats.etats[i] {
                continue;
            }
            let k = batiments::morceau(&bati.bats[i]);
            if k < *bati_faits {
                refaire.push(k);
                if voulu & 3 == beta1_common::protocol::BATIMENT_EFFONDRE && degats.etats[i] & 3 != voulu & 3 {
                    chute.push((i as u32, degats.etats[i]));
                }
            }
            degats.etats[i] = voulu;
        }
        refaire.sort_unstable();
        refaire.dedup();
        for k in refaire {
            if !degats.refaire.contains(&k) {
                degats.refaire.push(k);
            }
        }
        if !chute.is_empty() {
            // Sens du souffle : du point zéro de la première explosion vers la tile.
            let dir = nucleaire.detonations.first().map_or([0.0, 0.0], |d| {
                let v = d.pied.vector_to(Pos { tile: *id, local: [0.0, 0.0] });
                let l = v[0].hypot(v[1]).max(1.0);
                [v[0] / l, v[1] / l]
            });
            degats.chutes.push((chute, dir, h));
        }
    }
}

/// Les effondrements en cours : le maillage d'avant s'affaisse en accélérant (le pied tient,
/// le haut tombe), poussé un peu par le souffle, puis disparaît sous les gravats.
fn animer_chutes(
    mut commands: Commands,
    vue: Res<VueRes>,
    nucleaire: Res<crate::nucleaire::Nucleaire>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut chutes: Query<(Entity, &mut Transform, &Chute)>,
) {
    let Some(v) = &vue.0 else { return };
    for (e, mut tr, c) in &mut chutes {
        let t = ((nucleaire.horloge - c.debut) / DUREE_CHUTE) as f32;
        if t >= 1.0 {
            commands.entity(e).despawn();
            meshes.remove(&c.mesh);
            continue;
        }
        let t = t.max(0.0);
        let s = 1.0 - 0.94 * t * t;
        let o = v.monde(Pos { tile: c.tile, local: [0.0, 0.0] });
        let pousse = 4.0 * t * t;
        tr.translation = Vec3::new(o[0] + c.dir[0] * pousse, o[1] + c.dir[1] * pousse, c.pivot * (1.0 - s));
        tr.scale = Vec3::new(1.0, 1.0, s);
    }
}

/// Image du grain : tableau de textures sRGB, mipmaps compris, répété.
fn image_grain(g: grain::Tableau) -> Image {
    use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
    use bevy::render::render_resource::{
        Extent3d, TextureDataOrder, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    };
    let mut image = Image::new(
        Extent3d { width: g.cote, height: g.cote, depth_or_array_layers: g.couches },
        TextureDimension::D2,
        g.octets,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.mip_level_count = g.niveaux;
    // Couche par couche, chacune avec ses mipmaps : l'ordre du fichier.
    image.data_order = TextureDataOrder::LayerMajor;
    image.texture_view_descriptor =
        Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..Default::default() });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        // Filtrage anisotrope : le grain du sol reste net en vue rasante.
        anisotropy_clamp: 16,
        ..Default::default()
    });
    image
}

/// Image de la carte des classes du sol : `R8Uint`, lue texel par texel.
fn image_classes(classes: Vec<u8>) -> Image {
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let c = sol::COTE as u32;
    Image::new(
        Extent3d { width: c, height: c, depth_or_array_layers: 1 },
        TextureDimension::D2,
        classes,
        TextureFormat::R8Uint,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// `p` est dans l'anneau (règle pair-impair).
fn dedans(anneau: &[[f32; 2]], p: [f32; 2]) -> bool {
    let n = anneau.len();
    let mut d = false;
    for k in 0..n {
        let (a, b) = (anneau[k], anneau[(k + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            d = !d;
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resultat_pose_sur_une_tile_demandee_seulement() {
        let tile = |ix| TileId { ix, iy: 6839 };
        let prete = Tuile::Prete {
            sol: Box::new(Sol { alt: Vec::new(), couleurs: Vec::new() }),
            niveau: Some(1),
            entite: Some(Entity::PLACEHOLDER),
            mesh: None,
            bati: None,
            classes: None,
            mat_sol: None,
            departement: 0,
            bati_faits: 0,
            bati_entites: Vec::new(),
            bati_loin: false,
            degats: DegatsBati::default(),
            foret: None,
            arbres_faits: Vec::new(),
            constructibles: None,
            pistes: Vec::new(),
            estran: Vec::new(),
            maree: None,
            communes: None,
            occupation: None,
        };
        let tiles = BTreeMap::from([(tile(146), Tuile::Demandee), (tile(147), prete), (tile(148), Tuile::Absente)]);
        assert!(attendue(&tiles, tile(146)));
        assert!(!attendue(&tiles, tile(147)), "déjà posée, avec son maillage : la seconde réponse est jetée");
        assert!(!attendue(&tiles, tile(148)));
        assert!(!attendue(&tiles, tile(149)), "oubliée : jetée");
    }

    #[test]
    fn estran_couvert_puis_decouvert() {
        use sol::classe::{MER, PRAIRIE, SABLE};
        // Case 0 : grève de la BD TOPO ; 1 : mer peu profonde ; 2 : pré bas ; 3 : mer profonde, hors estran.
        let base = [SABLE, MER, PRAIRIE, MER];
        let estran = [(1, -150), (0, 50), (2, 180)];
        assert_eq!(classes_sous_maree(&base, &estran, 0), vec![SABLE, SABLE, PRAIRIE, MER], "basse mer");
        assert_eq!(classes_sous_maree(&base, &estran, 2), vec![MER, MER, PRAIRIE, MER], "mi-marée");
        assert_eq!(classes_sous_maree(&base, &estran, 3), vec![MER, MER, MER, MER], "pleine mer");
    }

    #[test]
    fn point_dans_un_anneau() {
        let carre = [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]];
        assert!(dedans(&carre, [5.0, 4.0]));
        assert!(!dedans(&carre, [11.0, 4.0]));
        assert!(!dedans(&carre, [5.0, -1.0]));
    }
}
