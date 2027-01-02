//! Relief en 3D : tiles lues par plages HTTP autour du point visé ([`reception`]),
//! décodées en tâches de fond ([`decodage`]), maillées sur le thread principal
//! ([`maillage`], [`bati`], [`boisement`]), posées relativement à l'origine du
//! rendu. Logique pure des maillages dans [`crate::relief`]. Ce fichier garde les
//! tiles, et ce que les autres modules en lisent ([`Terrain`]).
//!
//! Les maillages à refaire (relief, bâtiments, arbres) partagent un budget de
//! sommets par image : chaque sommet est recopié vers le GPU dans l'image où
//! son maillage est ajouté, et ce coût suit le nombre de sommets. Comme un
//! serveur qui limite le débit d'un client pour garder la main : le relief
//! d'abord (le sol avant ce qui pose dessus), puis le plus proche de la caméra,
//! le reste à l'image suivante.
//!
//! Le sol est maillé au pas de 4 m ; de près, le relief de 1 m de la tile s'y grave dans l'ombrage, sans un
//! sommet de plus ([`fin`], [`crate::relief_fin`], B-01).
//!
//! Les bâtiments (B-02, [`crate::batiments`]) sont maillés à moins de 12 km,
//! par morceaux de 250 m, en tâches de fond ; au-delà de 7 km, seul le bâti qui
//! compte dans le paysage (ni annexes légères ni petites emprises), sans ombre
//! portée ; plus loin, leurs maillages sont rendus. Les plus proches se montrent
//! un par un, en détail ([`bati_detail`], E-01), dans un budget de triangles.
//!
//! Les arbres (B-04, [`crate::arbres`]) sont semés au décodage d'une tile, selon
//! les peuplements du catalogue comme au serveur, couchés par le souffle (G-05) et
//! posés par morceaux de 125 m avec les modèles d'`arbres.p24a`
//! ([`crate::modeles_arbres`], téléchargés au chargement) : de près, une
//! instance du modèle complet par arbre, sous-étage compris ; jusqu'à 400 m,
//! le niveau 2 des modèles de l'étage dominant, fusionné par morceau ; jusqu'à
//! 2,5 km, ses silhouettes ; jusqu'à 6 km, un dominant sur cinq, élargi, sans
//! ombre portée ; rien au-delà. Un seul matériau, que le vent reçu du serveur
//! plie (A-11).
//!
//! La marée ([`maree`], A-11, G-02) recouvre et découvre l'estran des tiles côtières : la
//! hauteur d'eau vient de `marees.bin` (les constantes FES2022 de la chaîne,
//! surchargées par le catalogue comme au serveur), recalculée chaque minute de
//! jeu ; une case d'estran sous l'eau prend la classe « mer », une case de mer
//! découverte la classe « sable ». La marée est prévisible : rien ne passe
//! par le protocole, client et serveur la calculent chacun.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use beta1_common::affichage::Style;
use beta1_common::catalogue::{Essence, ReglesEpaves};
use beta1_common::geo::{Pos, TileId};
use beta1_common::marees::Marees;
use beta1_common::paquets::Paquets;
use beta1_common::piste::{self, Piste, RefPiste};
use beta1_common::pont::Dessous;
use beta1_common::protocol::BATIMENT_EN_FEU;
use beta1_common::tile::passage;
use beta1_common::tile::sections::{self, Bitmap, Building};
use bevy::prelude::*;

use crate::arbres::{self, Foret, Palier, Tenue, Vegetation};
use crate::batiments::Bati;
use crate::grain;
use crate::matieres::Matieres;
use crate::modeles_arbres::Modeles;
use crate::relief::Sol;
use crate::rendu::{MatArbre, MatBatiment, MatDetail, MatRoute, MatSol};
use crate::reseau::Requetes;
use crate::routes::Routes;
use crate::routes::dessus::Dessus;
use crate::state::ClientState;

mod bati;
mod bati_detail;
mod boisement;
mod crateres;
mod decodage;
mod eaux;
mod epaves;
#[cfg(test)]
mod essais;
mod fin;
mod herbage;
mod maillage;
mod maree;
mod masque;
mod reception;
mod retouches;
mod roussi;
mod routes;
pub(crate) mod tabliers;
mod tarmac;
mod visee;

use bati::BatiPose;
pub(crate) use bati::Debout;
pub(crate) use bati_detail::modele;
use crateres::{Creuse, Tranchees};
use decodage::{Decodage, Decodee};
pub(crate) use eaux::{Cotiere, Etendue, PleineMer};
pub(crate) use maillage::mesh;
pub(crate) use masque::Regard;
pub(crate) use retouches::{LieuxDits, MontrerMonuments, Retoucher, SituerLieux};
pub(crate) use visee::Connu;

/// Tiles d'une plage : (tile, décalage, taille).
type Morceaux = Vec<(TileId, u64, u64)>;

/// Index d'un paquet de tiles : demandé, absent, ou (ix, iy dans la zone) → (décalage, taille).
enum Index {
    Demande,
    Absent,
    Pret(BTreeMap<(i32, i32), (u64, u64)>),
}

/// Morceau d'arbres posé : entité, maillage fusionné (aucun au palier proche,
/// où les arbres sont des instances enfants de l'entité), palier.
type MorceauArbres = (Entity, Option<Handle<Mesh>>, Palier);

/// Modèles d'arbres prêts : données, maillages de leurs niveaux 0 et 1 (instances), et tenue de chaque
/// essence face au souffle.
struct ModelesArbres {
    modeles: Modeles,
    meshes: Vec<[Handle<Mesh>; 2]>,
    tenues: [Tenue; Essence::TOUTES.len()],
}

/// Une tile du relief.
// Les tiles prêtes sont presque toutes celles de la table : les mettre en boîte ne gagnerait rien.
#[allow(clippy::large_enum_variant)]
enum Tuile {
    Demandee,
    /// Mer, ou hors des données.
    Absente,
    Prete {
        /// Relief, lu aussi par les tâches qui maillent les bâtiments.
        sol: Arc<Sol>,
        niveau: Option<u8>,
        entite: Option<Entity>,
        mesh: Option<Handle<Mesh>>,
        /// Cratères, fossés et talus qui façonnent le relief (B-05).
        creuse: Creuse,
        /// Bâtiments de la tile (absents en mer ou à la campagne vide).
        bati: Option<Arc<Bati>>,
        /// Classes du sol (`sol::classes`), en attendant d'être une image du GPU.
        classes: Option<Vec<u8>>,
        /// Matériau du sol de la tile et sa carte des classes.
        mat_sol: Option<(Handle<MatSol>, Handle<Image>)>,
        /// Relief de 1 m que montre le sol de près (B-01).
        fin: fin::Fin,
        /// Rang du département de la tile dans `paquets.bin` : il choisit le style (B-02).
        departement: usize,
        /// Bâtiments posés : morceaux, détails, dégâts montrés.
        pose: Box<BatiPose>,
        /// Arbres de la tile (absents sans végétation).
        foret: Option<Box<Foret>>,
        /// Morceaux d'arbres posés (`arbres::MORCEAUX`).
        arbres_faits: Vec<Option<MorceauArbres>>,
        /// Cases de 2 m où l'on bâtit, comme le serveur les voit (`tile::passage`).
        constructibles: Option<Box<Bitmap>>,
        /// Cases de 2 m d'une route ou d'une voie ferrée au sol.
        voies: Box<Bitmap>,
        /// Tabliers des ponts de la carte.
        dessus: Vec<Dessus>,
        /// Pistes en dur rangées dans la tile, dans l'ordre de leur rang (`piste::pistes`).
        pistes: Vec<Piste>,
        /// Cases de 2 m où pousse l'herbe ([`crate::herbes`]) ; leur classe se relit dans `occupation`.
        herbeuses: Option<Box<Bitmap>>,
        /// Estran de la tile (`passage::estran`) : (case, altitude en cm), par altitude.
        estran: Vec<(u32, i32)>,
        /// Où la tile porte de la mer ([`eaux`]) : ses blocs de 100 m, et ses carreaux, si elle y vient.
        eaux: eaux::Eaux,
        etendue: Option<Arc<Etendue>>,
        /// Ce que son relief cache de la mer ([`masque`]).
        masque: masque::Masque,
        /// Commune de chaque case de 10 m (absente : la tile n'a pas de carte des communes).
        communes: Option<Box<Communes10m>>,
        /// Occupation du sol à 2 m (P-27 : la prévision de l'allumage nucléaire en tire le
        /// combustible de chaque case, comme le serveur).
        occupation: Option<std::sync::Arc<Vec<u8>>>,
        /// Routes décodées (C-09), à mailler avec le premier relief de la tile.
        routes: Option<Box<Routes>>,
        /// Leurs maillages, gardés pour reposer les enfants du relief s'il revient.
        routes_maillees: Option<routes::RoutesMaillees>,
        /// Sa part des surfaces revêtues des aérodromes ([`tarmac`]).
        tarmac: Box<tarmac::Part>,
        /// Mobilier et panneaux au bord des rues ([`crate::mobilier`]).
        mobilier: Vec<crate::routes::mobilier::Pose>,
        /// Épaves semées sur ses routes ([`epaves`]).
        epaves: epaves::Semees,
        /// Traces des explosions nucléaires ([`roussi`], G-05).
        roussi: Box<roussi::Roussi>,
    },
}

impl Tuile {
    /// Tile qui vient d'être décodée, rien de posé encore ; `departement` : son rang dans
    /// `paquets.bin`.
    fn prete(mut d: Decodee, departement: usize) -> Tuile {
        Tuile::Prete {
            eaux: eaux::Eaux::new(d.occupation.as_deref(), &d.estran),
            etendue: d.etendue,
            masque: d.masque,
            herbeuses: herbage::herbeuses(&d.classes),
            sol: Arc::new(d.sol),
            niveau: None,
            entite: None,
            mesh: None,
            creuse: Creuse::default(),
            bati: d.bati.map(Arc::new),
            classes: Some(d.classes),
            mat_sol: None,
            fin: fin::Fin::default(),
            departement,
            pose: Box::default(),
            foret: d.foret.map(Box::new),
            arbres_faits: vec![None; arbres::MORCEAUX],
            constructibles: d.constructibles.map(Box::new),
            voies: Box::new(d.voies),
            pistes: d.pistes,
            estran: d.estran,
            communes: d.communes.map(Box::new),
            occupation: d.occupation.map(std::sync::Arc::new),
            mobilier: d.routes.as_mut().map(|r| std::mem::take(&mut r.mobilier)).unwrap_or_default(),
            dessus: d.routes.as_mut().map(|r| std::mem::take(&mut r.dessus)).unwrap_or_default(),
            routes: d.routes.map(Box::new),
            routes_maillees: None,
            tarmac: Box::default(),
            epaves: d.epaves,
            roussi: Box::default(),
        }
    }
}

/// Commune de chaque case de 10 m d'une tile, celle de son centre, comme le serveur y rattache
/// un incinérateur ou une fosse commune (A-16).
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
    /// Fichiers de la publication demandés (paquets, marées, matières, arbres).
    fichiers_demandes: bool,
    paquets: Option<Paquets>,
    index: BTreeMap<(u16, i32, i32), Index>,
    tiles: BTreeMap<TileId, Tuile>,
    /// Surfaces revêtues des aérodromes que rangent les tiles prêtes.
    emprises: tarmac::Emprises,
    /// Tiles reçues, à décoder : (tile, rang du département, octets).
    recues: VecDeque<(TileId, usize, Vec<u8>)>,
    /// Tiles en cours de décodage, en tâches de fond : (tile, rang du département, tâche).
    decodages: Vec<(TileId, usize, Decodage)>,
    /// Requêtes en vol (index de paquets et plages).
    en_vol: usize,
    /// Plages en vol : (rang du département, tiles).
    plages: BTreeMap<u32, (usize, Morceaux)>,
    prochaine: u32,
    /// Styles des bâtiments et leurs matériaux (façades dessinées par le shader).
    materiaux_bati: BTreeMap<String, (Arc<Style>, Handle<MatBatiment>)>,
    /// Matières reçues, à poser (il faut `Assets<Image>`) ; `Some(None)` : absentes.
    matieres_recues: Option<Option<Matieres>>,
    /// Matériaux du détail, une fois les matières posées ; sans eux, pas de détail.
    mats_detail: Option<bati_detail::Materiaux>,
    /// Matériau des arbres (un seul : le vent est le même pour tous).
    pub(crate) mat_arbres: Option<Handle<MatArbre>>,
    /// Modèles d'arbres reçus, à poser (il faut `Assets<Mesh>`) ; `Some(None)` : absents.
    arbres_recus: Option<Option<Modeles>>,
    /// Textures des arbres reçues, à poser avec les modèles ; `Some(None)` : absentes.
    textures_arbres_recues: Option<Option<grain::Tableau>>,
    /// Modèles d'arbres prêts ; `Some(None)` : absents, pas d'arbres.
    modeles_arbres: Option<Option<ModelesArbres>>,
    /// Marées : prêtes (`Some`) ou absentes (`Some(None)`) ; les tiles attendent de les
    /// connaître pour calculer leur estran.
    marees: Option<Option<Marees>>,
    /// Surcharges du catalogue appliquées aux marées.
    marees_surchargees: bool,
    /// Essences et peuplements du catalogue, une fois reçu, pour les tiles à décoder et leurs arbres.
    vegetation: Option<Arc<Vegetation>>,
    /// Règles des épaves du catalogue, pour les tiles à décoder, et ce que le serveur en dit (B-05).
    regles_epaves: Option<Arc<ReglesEpaves>>,
    epaves: epaves::Connues,
    /// Bâtiments retouchés par les mods et le scénario, pour les tiles à décoder (B-02).
    retouches: retouches::Apprises,
    /// Temps passé au menu principal sans catalogue (s).
    attente_au_menu: f32,
    /// Niveau de la mer dessinée (m), et la côte dont il suit la marée ([`maree`]).
    niveau_mer: f32,
    cote: Option<maree::Cote>,
    /// Réglages des routes (affichage du serveur ; ceux de P-28 avant de le connaître), pour les
    /// tiles à décoder.
    reglages_routes: Arc<crate::routes::Reglages>,
    /// Bâtiments que les monuments de l'affichage habillent, pour les tiles à décoder (B-02).
    habilles: Arc<BTreeSet<u64>>,
    /// Lieux à occuper de la carte, pour les tiles à décoder : leur bâtiment a son modèle.
    lieux: LieuxDits,
    /// Affichage (hash) dont ils viennent, et celui que montre le matériau des routes.
    affichage_appris: Option<[u8; 32]>,
    affichage_montre: Option<[u8; 32]>,
    /// Matériau des routes et des ponts.
    mat_routes: Option<Handle<MatRoute>>,
    /// Ponts posés : par identifiant, la tile qui le tient, son relief (parent) et l'entité.
    ponts_poses: BTreeMap<u64, (TileId, Entity, Entity)>,
    /// Tranchées des fossés bâtis, où les routes sont percées (B-05).
    tranchees: Tranchees,
    /// Tabliers des ponts du génie bâtis (A-08).
    tabliers: tabliers::Tabliers,
}

impl Terrain {
    /// Matériau des routes et des ponts, une fois l'affichage du serveur connu.
    pub(crate) fn materiau_routes(&self) -> Option<Handle<MatRoute>> {
        self.mat_routes.clone()
    }

    /// Tous les matériaux des routes : le commun, et ceux des tiles marquées par un éclair.
    fn mats_routes(&self) -> impl Iterator<Item = &Handle<MatRoute>> {
        let marquees = self.tiles.values().filter_map(|t| match t {
            Tuile::Prete { roussi, .. } => roussi.routes.as_ref(),
            _ => None,
        });
        self.mat_routes.iter().chain(marquees)
    }

    /// Matériaux des bâtiments vus de près (pleins, ajourés), une fois leurs textures posées.
    pub(crate) fn mats_detail(&self) -> Option<&[Handle<MatDetail>; 2]> {
        self.mats_detail.as_ref()
    }

    /// Chemins des paquets de tiles du département `d` (`D029`) dans la publication ; vide s'il n'en a pas,
    /// ou tant que leur liste n'est pas lue.
    pub fn paquets_de(&self, d: &str) -> Vec<String> {
        let departements = self.paquets.as_ref().map_or(&[][..], Paquets::departements);
        let blocs = departements.iter().find(|(nom, _)| nom == d).map_or(&[][..], |(_, b)| &b[..]);
        blocs.iter().map(|&b| crate::relief::chemin_paquet(d, b)).collect()
    }

    /// Arbres d'une tile chargée, s'il y en a.
    pub fn foret(&self, t: TileId) -> Option<&Foret> {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { foret, .. }) => foret.as_deref(),
            _ => None,
        }
    }

    /// Bâtiments d'une tile chargée, s'il y en a.
    pub fn bati(&self, t: TileId) -> Option<&Bati> {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { bati, .. }) => bati.as_deref(),
            _ => None,
        }
    }

    /// Tiles prêtes avec leur occupation du sol (P-27, prévision de l'allumage).
    pub(crate) fn occupations(&self) -> impl Iterator<Item = (TileId, &Sol, &std::sync::Arc<Vec<u8>>)> + '_ {
        self.tiles.iter().filter_map(|(t, x)| match x {
            Tuile::Prete { sol, occupation: Some(o), .. } => Some((*t, &**sol, o)),
            _ => None,
        })
    }

    /// Tiles chargées dont les rues ont du mobilier.
    pub(crate) fn meublees(&self) -> impl Iterator<Item = TileId> + '_ {
        self.tiles.iter().filter_map(|(t, x)| match x {
            Tuile::Prete { mobilier, .. } if !mobilier.is_empty() => Some(*t),
            _ => None,
        })
    }

    /// Mobilier et panneaux au bord des rues d'une tile chargée.
    pub(crate) fn mobilier(&self, t: TileId) -> Option<&[crate::routes::mobilier::Pose]> {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { mobilier, .. }) => Some(mobilier),
            _ => None,
        }
    }

    /// Tiles chargées qui ont un estran.
    pub(crate) fn greves(&self) -> impl Iterator<Item = TileId> + '_ {
        self.tiles.keys().copied().filter(|t| !self.estran(*t).is_empty())
    }

    /// Estran d'une tile chargée : (case, altitude en cm), de bas en haut.
    pub(crate) fn estran(&self, t: TileId) -> &[(u32, i32)] {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { estran, .. }) => estran,
            _ => &[],
        }
    }

    /// Relief d'une tile chargée.
    pub fn sol(&self, t: TileId) -> Option<&Sol> {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { sol, .. }) => Some(sol),
            _ => None,
        }
    }

    /// Ce qu'il y a sous un pont du génie en la case `k` de la tile `t` ; `None` : tile pas encore chargée.
    pub fn dessous(&self, t: TileId, k: usize) -> Option<Dessous> {
        if self.constructible(t, k)? {
            return Some(Dessous::Terre);
        }
        let Some(Tuile::Prete { occupation: Some(o), .. }) = self.tiles.get(&t) else { return Some(Dessous::Rien) };
        Some(if o.get(k).is_some_and(|&x| passage::eau_douce(x)) { Dessous::Eau } else { Dessous::Rien })
    }

    /// On peut poser un élément au sol sur la case `k` (`j * 500 + i`) de la tile `t`,
    /// comme le serveur en juge (terre où l'on marche, hors de l'eau, des gravats, des épaves et des arbres
    /// abattus) ; `None` : tile pas encore chargée.
    pub fn constructible(&self, t: TileId, k: usize) -> Option<bool> {
        if self.encombree(t, k) {
            return Some(false);
        }
        // Les gravats débordent d'une tile sur l'autre (B-02) ; dégagée, la case est du sol nu.
        let gravats = piste::tiles_autour(t).find_map(|v| match self.tiles.get(&v) {
            Some(Tuile::Prete { pose, .. }) => pose.degagee((t, k as u32)),
            _ => None,
        });
        if gravats.is_some() {
            return gravats;
        }
        // Un arbre couché aussi (B-05).
        if piste::tiles_autour(t).filter_map(|v| self.foret(v)).any(|f| f.barre((t, k as u32))) {
            return Some(false);
        }
        match self.tiles.get(&t) {
            Some(Tuile::Prete { constructibles: Some(c), .. }) => {
                Some(c.words.get(k >> 6).is_some_and(|w| w >> (k & 63) & 1 == 1))
            }
            Some(Tuile::Absente) => Some(false),
            _ => None,
        }
    }

    /// Une route ou une voie ferrée passe sur la case `k` (`j * 500 + i`) de la tile `t`.
    pub(crate) fn voie(&self, t: TileId, k: usize) -> bool {
        matches!(self.tiles.get(&t), Some(Tuile::Prete { voies, .. })
            if voies.words.get(k >> 6).is_some_and(|w| w >> (k & 63) & 1 == 1))
    }

    /// Pieds des grands arbres debout à moins de `rayon` de `p` (moins d'une tile).
    pub(crate) fn troncs(&self, p: Pos, rayon: f32) -> Vec<Pos> {
        piste::tiles_autour(p.tile)
            .filter_map(|t| Some((t, self.foret(t)?)))
            .flat_map(|(t, f)| {
                let debout = f.grands().filter(|(_, couche)| couche.is_none());
                debout.map(move |(a, _)| Pos { tile: t, local: a.pos })
            })
            .filter(|a| a.distance(p) < rayon)
            .collect()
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

    /// Commune d'une tile chargée : celle de son centre, sinon l'une de celles qui s'y partagent la terre.
    pub(crate) fn commune_de(&self, t: TileId) -> Option<u32> {
        match self.tiles.get(&t) {
            Some(Tuile::Prete { communes: Some(c), .. }) => c.code([0.0, 0.0]).or_else(|| c.codes.first().copied()),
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
                    v.extend(pistes.iter().enumerate().map(|(k, x)| (RefPiste::dur(t, k), *x)));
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
        self.occupable_sous(p).map(|(t, _, id)| (t, id))
    }

    /// Le même, si l'on peut y entrer d'après l'état reçu ([`ClientState::habitable`]).
    pub fn batiment_habitable_sous(&self, p: Pos, state: &ClientState) -> Option<(TileId, u64)> {
        self.occupable_sous(p).filter(|&(t, i, _)| state.habitable(t, i)).map(|(t, _, id)| (t, id))
    }

    /// Bâtiment occupable sous `p` : sa tile, son rang dans la section de la tile, son identifiant.
    fn occupable_sous(&self, p: Pos) -> Option<(TileId, usize, u64)> {
        self.bati_sous(p, beta1_common::batiment::occupable).map(|(t, i, b)| (t, i, b.id))
    }

    /// Bâtiment sous `p`, occupable ou non, et la tile qui le possède (éditeur de scénario).
    pub(crate) fn batiment_vise(&self, p: Pos) -> Option<(TileId, &Building)> {
        self.bati_sous(p, |_| true).map(|(t, _, b)| (t, b))
    }

    /// Bâtiment `retenu` sous `p` : sa tile, son rang dans la section de la tile, et lui.
    fn bati_sous(&self, p: Pos, retenu: impl Fn(&Building) -> bool) -> Option<(TileId, usize, &Building)> {
        for t in piste::tiles_autour(p.tile) {
            let Some(Tuile::Prete { bati: Some(bati), .. }) = self.tiles.get(&t) else { continue };
            let q = Pos { tile: t, local: [0.0; 2] }.vector_to(p);
            if let Some((i, b)) =
                bati.bats.iter().enumerate().find(|(_, b)| {
                    retenu(b) && b.polygons.iter().filter_map(|x| x.first()).any(|anneau| dedans(anneau, q))
                })
            {
                return Some((t, i, b));
            }
        }
        None
    }

    /// Un bâtiment, occupable ou non, brûle-t-il sous `p` d'après l'état reçu (A-06) ?
    pub fn batiment_en_feu_sous(&self, p: Pos, state: &ClientState) -> bool {
        piste::tiles_autour(p.tile).any(|t| {
            let Some(etats) = state.feux_bati.get(&t) else { return false };
            let Some(Tuile::Prete { bati: Some(bati), .. }) = self.tiles.get(&t) else { return false };
            let q = Pos { tile: t, local: [0.0; 2] }.vector_to(p);
            let mut en_feu = bati.bats.iter().zip(etats.iter()).filter(|(_, e)| **e == BATIMENT_EN_FEU);
            en_feu.any(|(b, _)| b.polygons.iter().filter_map(|x| x.first()).any(|anneau| dedans(anneau, q)))
        })
    }

    /// Contour au sol d'un bâtiment de la tile `t`, si elle est chargée.
    pub fn contour(&self, t: TileId, id: u64) -> Option<Vec<Pos>> {
        let Some(Tuile::Prete { bati: Some(bati), .. }) = self.tiles.get(&t) else { return None };
        let anneau = bati.bats.iter().find(|b| b.id == id)?.polygons.first()?.first()?;
        Some(anneau.iter().map(|&[x, y]| Pos { tile: t, local: [0.0; 2] }.offset([x, y])).collect())
    }

    /// Ceux des bâtiments `ids` que rangent la tile `t` et ses voisines, si elles sont chargées, et leur tile.
    pub(crate) fn tiles_des_batiments(&self, t: TileId, ids: &[u64]) -> Vec<(TileId, u64)> {
        let ids: BTreeSet<u64> = ids.iter().copied().collect();
        let mut v = Vec::new();
        for t in piste::tiles_autour(t) {
            let Some(Tuile::Prete { bati: Some(bati), .. }) = self.tiles.get(&t) else { continue };
            v.extend(bati.bats.iter().filter(|b| ids.contains(&b.id)).map(|b| (t, b.id)));
        }
        v
    }

    /// Les bâtiments de la tile `t` sont chargés.
    pub fn bati_charge(&self, t: TileId) -> bool {
        matches!(self.tiles.get(&t), Some(Tuile::Prete { bati: Some(_), .. }))
    }

    /// Des bâtiments de la tile `t`, si elle est chargée, et une valeur de chacun (`ids`, identifiants
    /// croissants) : le centre de l'emprise, la hauteur (m), la valeur.
    pub fn toits<T: Copy>(&self, t: TileId, ids: &[(u64, T)]) -> Vec<(Pos, f32, T)> {
        let Some(Tuile::Prete { bati: Some(bati), .. }) = self.tiles.get(&t) else { return Vec::new() };
        let valeur = |id: u64| ids.binary_search_by_key(&id, |x| x.0).ok().map(|k| ids[k].1);
        let vus = bati.bats.iter().zip(&bati.portees);
        vus.filter_map(|(b, p)| {
            Some((Pos { tile: t, local: p.centre }, beta1_common::batiment::hauteur(b), valeur(b.id)?))
        })
        .collect()
    }

    /// Un fossé ou un talus a remué la terre en `p`.
    pub fn remuee(&self, p: Pos) -> bool {
        let Some(Tuile::Prete { creuse, .. }) = self.tiles.get(&p.tile) else { return false };
        creuse.trous.as_ref().is_some_and(|t| t.remuee(p.local))
    }

    /// Altitude (m) de ce qui porte en `p`, si sa tile est chargée : le sol, la surface de la mer là où elle le couvre, ou le
    /// dessus d'un pont du génie, d'une piste sommaire ou d'un emplacement d'avion.
    pub fn altitude(&self, p: Pos) -> Option<f32> {
        let sol = if self.en_mer(p)? { self.niveau_mer } else { self.fond(p)? };
        Some(self.tabliers.dessus(p, sol))
    }

    /// De combien (m) un pont de la carte porte ce qui est en `p`, tourné vers `cap`, au-dessus de [`altitude`](Self::altitude) :
    /// 0 sans pont, ou dessous. À part de l'altitude : un navire, un arbre, une construction sont sous le pont.
    pub fn tablier(&self, p: Pos, cap: Option<f32>) -> f32 {
        let Some(Tuile::Prete { dessus, voies, .. }) = self.tiles.get(&p.tile) else { return 0.0 };
        let case = |x: f32| ((x + 500.0) / 2.0) as usize;
        let voie = || voies.get(case(p.local[0]), case(p.local[1]));
        let z = crate::routes::dessus::porte(dessus, p.local, cap, voie);
        z.and_then(|z| Some((z - self.altitude(p)?).max(0.0))).unwrap_or(0.0)
    }

    /// Altitude du sol (m) en `p`, cratères, fossés et talus compris, sous l'eau comme à l'air ; en pleine mer, celle du fond
    /// que dessinent les tiles.
    pub(crate) fn fond(&self, p: Pos) -> Option<f32> {
        match self.tiles.get(&p.tile)? {
            Tuile::Prete { sol, creuse, .. } => {
                let avant = sol.altitude(p.local);
                Some(avant + creuse.trous.as_ref().map_or(0.0, |t| t.denivele(p.local, avant)))
            }
            Tuile::Absente => Some(crate::relief::MER),
            Tuile::Demandee => None,
        }
    }

    /// Altitude du sol (m) en `p` avant tout cratère ou terrassement : celle des constructions, qu'un cratère voisin ne
    /// déplace pas, et de ce qui le comble.
    pub fn altitude_d_avant(&self, p: Pos) -> Option<f32> {
        match self.tiles.get(&p.tile) {
            Some(Tuile::Prete { sol, .. }) => Some(sol.altitude(p.local)),
            Some(Tuile::Absente) => Some(crate::relief::MER),
            _ => None,
        }
    }
}
/// Un bâtiment vient de s'effondrer à l'écran (B-02) : le centre et le rayon de son emprise, sa hauteur (m).
#[derive(Message, Debug, Clone, Copy, PartialEq)]
pub struct Effondrement {
    pub centre: Pos,
    pub rayon: f32,
    pub hauteur: f32,
}

/// Relief des tiles.
pub struct TerrainPlugin;

impl Plugin for TerrainPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Terrain>()
            .init_resource::<herbage::Herbage>()
            .init_resource::<boisement::VentDuRendu>()
            .add_message::<tabliers::TabliersReleves>()
            .add_message::<Retoucher>()
            .add_message::<MontrerMonuments>()
            .add_message::<SituerLieux>()
            .add_message::<Effondrement>()
            .insert_non_send(Requetes::<reception::Req>::new())
            .add_systems(
                Update,
                (
                    // Ce qui a été signalé est noté dans l'image, avant l'écran de chargement.
                    (reception::demander, reception::recevoir).chain().before(crate::chargement::noter_chargement),
                    (decodage::apprendre, retouches::retoucher, retouches::montrer_monuments, retouches::situer_lieux)
                        .chain(),
                    epaves::suivre,
                    tabliers::prendre,
                    bati::degats_bati,
                    roussi::roussir,
                    boisement::abattre,
                    bati_detail::habiller,
                    bati_detail::choisir,
                    (maillage::mailler, tarmac::poser).chain(),
                    (fin::demander, fin::poser).chain(),
                    maree::maree,
                    (boisement::souffler, herbage::semer, herbage::souffler).chain(),
                    boisement::saisonner,
                    boisement::tomber,
                    bati::animer_chutes,
                )
                    .chain()
                    .in_set(crate::etapes::EtapeImage::Scene),
            );
    }
}

/// Distance de la caméra au point visé (m).
fn distance(v: &crate::vue::Vue, fenetres: &Query<&Window>) -> f32 {
    v.distance(fenetres.single().map_or(720.0, |f| f.height()))
}

/// La tile est demandée et n'a pas encore de résultat : seule une tile dans cet état reçoit
/// celui d'une requête ou d'un décodage. Une tile oubliée (caméra partie) puis redemandée
/// pendant que sa première requête était en vol est servie deux fois : la seconde réponse
/// ne doit pas remplacer la tile déjà posée. Une tile qu'on relit ([`retouches`]) l'attend aussi, posée.
fn attendue(t: &Terrain, id: TileId) -> bool {
    matches!(t.tiles.get(&id), Some(Tuile::Demandee)) || t.retouches.relues.contains(&id)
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
    use super::essais::{BATIMENT, COMMUNE, centre, tile_en};
    use super::*;

    /// La tile 147 est prête, la 146 demandée, la 148 absente, les autres inconnues.
    fn terrain() -> Terrain {
        let mut t = Terrain::default();
        t.tiles.insert(tile_en(146), Tuile::Demandee);
        t.tiles.insert(tile_en(147), Tuile::prete(decodage::tests::decodee(tile_en(147)), 0));
        t.tiles.insert(tile_en(148), Tuile::Absente);
        t
    }

    fn a(tile: TileId, x: f32, y: f32) -> Pos {
        Pos { tile, local: [x, y] }
    }

    #[test]
    fn resultat_pose_sur_une_tile_demandee_seulement() {
        let mut t = terrain();
        assert!(attendue(&t, tile_en(146)));
        assert!(!attendue(&t, tile_en(147)), "déjà posée, avec son maillage : la seconde réponse est jetée");
        assert!(!attendue(&t, tile_en(148)));
        assert!(!attendue(&t, tile_en(149)), "oubliée : jetée");
        t.retouches.relues.insert(tile_en(147));
        assert!(attendue(&t, tile_en(147)), "posée, mais on la relit");
    }

    #[test]
    fn lecture_d_une_tile_prete_absente_ou_inconnue() {
        let t = terrain();
        let (prete, absente, inconnue) = (tile_en(147), tile_en(148), tile_en(149));
        assert_eq!(t.altitude(a(prete, 100.0, 0.0)), Some(10.0));
        // En pleine mer, la surface ; le fond est dessous.
        assert_eq!((t.altitude(centre(absente)), t.altitude(centre(inconnue))), (Some(0.0), None));
        assert_eq!((t.fond(centre(absente)), t.fond(centre(inconnue))), (Some(crate::relief::MER), None));
        assert_eq!([prete, absente, inconnue].map(|x| t.en_mer(a(x, 100.0, 0.0))), [Some(false), Some(true), None]);
        assert!(t.sol(prete).is_some() && t.sol(absente).is_none());
        // Case constructible : la terre, pas la mer ; hors des données, jamais.
        let case = |i: usize, j: usize| j * 500 + i;
        assert_eq!(t.constructible(prete, case(300, 250)), Some(true));
        assert_eq!(t.constructible(prete, case(50, 250)), Some(false));
        assert_eq!((t.constructible(absente, 0), t.constructible(inconnue, 0)), (Some(false), None));
        assert_eq!(t.commune(a(prete, 100.0, 0.0)), Some(Some(COMMUNE)));
        assert_eq!((t.commune(centre(absente)), t.commune(centre(inconnue))), (Some(None), None));
        assert_eq!(t.occupations().map(|(id, ..)| id).collect::<Vec<_>>(), [prete]);
        assert!(t.bati(prete).is_some() && t.bati(inconnue).is_none());
        assert!(t.foret(prete).is_some_and(|f| f.morceaux.iter().any(|m| !m.is_empty())));
    }

    #[test]
    fn un_arbre_abattu_empeche_de_batir() {
        use beta1_common::nucleaire::Explosion;
        use beta1_common::protocol::SouffleArbres;

        let mut t = terrain();
        let (tile, essences) = (tile_en(147), arbres::tests::vegetation().essences);
        // Au milieu du bois du coin sud-est.
        let ici = a(tile, 440.0, -440.0);
        let debout = t.troncs(ici, 30.0).len();
        let libres = |t: &Terrain| (0..250_000).filter(|&k| t.constructible(tile, k) == Some(true)).count();
        let avant = libres(&t);
        let Some(Tuile::Prete { foret: Some(f), .. }) = t.tiles.get_mut(&tile) else { panic!("pas d'arbres") };
        f.coucher(&[SouffleArbres::new(ici, &Explosion::chimique(500.0, 0.0))], &essences);
        assert!(debout > 0 && t.troncs(ici, 30.0).len() < debout, "un arbre couché n'est plus un tronc debout");
        assert!(libres(&t) < avant, "on ne bâtit pas sur un tronc");
    }

    #[test]
    fn batiment_sous_un_point() {
        let t = terrain();
        let tile = tile_en(147);
        assert_eq!(t.batiment_sous(a(tile, 10.0, 6.0)), Some((tile, BATIMENT)));
        assert_eq!(t.batiment_sous(a(tile, 10.0, 16.0)), None);
        assert_eq!(t.contour(tile, BATIMENT).map(|c| c.len()), Some(4));
        assert_eq!(t.contour(tile, 1), None);
    }

    #[test]
    fn pistes_connues_une_fois_les_neuf_tiles_chargees() {
        let mut t = terrain();
        let c = centre(tile_en(147));
        assert!(t.pistes_autour(c).is_none(), "voisines inconnues");
        for id in piste::tiles_autour(c.tile) {
            if !matches!(t.tiles.get(&id), Some(Tuile::Prete { .. })) {
                t.tiles.insert(id, Tuile::Absente);
            }
        }
        let p = t.pistes_autour(c).unwrap();
        assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), [RefPiste::dur(c.tile, 0)]);
    }

    #[test]
    fn point_dans_un_anneau() {
        let carre = [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]];
        assert!(dedans(&carre, [5.0, 4.0]));
        assert!(!dedans(&carre, [11.0, 4.0]));
        assert!(!dedans(&carre, [5.0, -1.0]));
    }
}
