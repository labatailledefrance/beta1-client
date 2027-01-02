//! Décodage des tiles reçues, en tâches de fond sur tous les cœurs (relief, sol, bâtiments,
//! semis des arbres : quelques millisecondes par tile). [`decoder`] ne dépend que des octets de
//! la tile : cases constructibles, estran et pistes y sont calculés comme au serveur.

use std::collections::BTreeSet;
use std::sync::Arc;

use beta1_common::arbres::Arbre;
use beta1_common::catalogue::ReglesEpaves;
use beta1_common::geo::TileId;
use beta1_common::piste::{self, Piste};
use beta1_common::surcharges::{self, Grilles, Retouches};
use beta1_common::tile::sections::{self, Bitmap, Building, Network};
use beta1_common::tile::{self, SectionId, Tile, passage, relief as rel};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};

use super::eaux::{self, Etendue};
use super::epaves::Semees;
use super::masque::Masque;
use super::retouches::LieuxDits;
use super::{Communes10m, Terrain, Tuile, attendue};
use crate::arbres::{Foret, Vegetation};
use crate::batiments::Bati;
use crate::lancement::{Mode, ServeurRes};
use crate::modeles_arbres::Region;
use crate::relief::Sol;
use crate::routes::{self, Reglages, Routes};
use crate::sol;
use crate::state::StateRes;
use crate::tarmac::{self, Revetement};

/// Tiles décodées en même temps, en tâches de fond.
const DECODAGES_EN_VOL: usize = 16;
/// Au menu, attente du catalogue au plus (s) : le serveur peut ne pas le donner, le fond est alors le
/// relief seul.
const ATTENTE_AU_MENU: f32 = 5.0;

/// Décodage d'une tile en tâche de fond.
pub(super) type Decodage = Task<Result<Option<Decodee>, ()>>;

/// Tile décodée.
pub(super) struct Decodee {
    pub sol: Sol,
    pub bati: Option<Bati>,
    /// Classes du sol (`sol::classes`).
    pub classes: Vec<u8>,
    pub foret: Option<Foret>,
    /// Cases de 2 m où l'on bâtit.
    pub constructibles: Option<Bitmap>,
    /// Cases d'une route revêtue ou d'une voie ferrée (`sol::voies`).
    pub voies: Bitmap,
    pub pistes: Vec<Piste>,
    /// Surfaces revêtues des aérodromes : pistes, voies de circulation, aires.
    pub revetements: Vec<Revetement>,
    /// Estran : (case, altitude en cm), par altitude.
    pub estran: Vec<(u32, i32)>,
    /// Où la mer vient dans la tile, et ce que le relief en cache.
    pub etendue: Option<Arc<Etendue>>,
    pub masque: Masque,
    pub communes: Option<Communes10m>,
    /// Occupation du sol à 2 m.
    pub occupation: Option<Vec<u8>>,
    /// Routes en rubans, carrefours et ponts (C-09).
    pub routes: Option<Routes>,
    /// Épaves de ces routes (B-05).
    pub epaves: Semees,
}

/// Ce que le contenu du serveur donne au décodage, le même pour toutes les tiles.
#[derive(Clone, Default)]
struct Contenu {
    /// Réglages des routes.
    reglages: Arc<Reglages>,
    /// Essences et peuplements.
    vegetation: Arc<Vegetation>,
    /// Règles des épaves.
    epaves: Option<Arc<ReglesEpaves>>,
    /// Bâtiments retouchés.
    retouches: Arc<Retouches>,
    /// Bâtiments habillés par un monument.
    habilles: Arc<BTreeSet<u64>>,
    /// Lieux à occuper.
    lieux: LieuxDits,
}

/// Prend dans le catalogue, une fois reçu, ce dont le décodage a besoin : les surcharges des marées, pour
/// que l'estran suive la même plus haute mer qu'au serveur, les arbres, les épaves, les bâtiments retouchés, les
/// réglages des routes et les bâtiments que les monuments habillent (mod `base`).
/// Les tiles déjà décodées gardent les leurs, sauf leurs bâtiments : le scénario peut n'être connu qu'après.
pub(super) fn apprendre(
    etat: Res<StateRes>,
    serveur: Option<Res<ServeurRes>>,
    mode: Option<Res<Mode>>,
    temps: Res<Time>,
    mut terrain: ResMut<Terrain>,
) {
    let t = &mut *terrain;
    let Some(c) = &etat.0.catalogue else {
        if serveur.as_ref().is_some_and(|s| s.au_menu()) {
            t.attente_au_menu += temps.delta_secs();
        } else {
            t.attente_au_menu = 0.0;
        }
        return;
    };
    if let Some(a) = &etat.0.affichage
        && t.affichage_appris != Some(a.hash())
    {
        t.affichage_appris = Some(a.hash());
        t.reglages_routes = Arc::new(Reglages::new(a));
        t.habilles = Arc::new(a.monuments().iter().flat_map(|m| m.batiments.iter().copied()).collect());
    }
    if t.vegetation.is_none() {
        t.vegetation = Some(Arc::new(Vegetation::de(c)));
        t.regles_epaves = c.epaves().cloned().map(Arc::new);
    }
    // L'éditeur montre le scénario qu'on y ouvre, pas celui que joue le serveur.
    let joue = serveur.as_ref().filter(|_| mode.is_none_or(|m| *m == Mode::Jeu)).map_or("", |s| s.scenario());
    t.retouches.apprendre(joue, || Retouches::new(c.batiments_changes(c.scenario(joue))));
    if !t.marees_surchargees
        && let Some(Some(m)) = &mut t.marees
    {
        for s in c.surcharges_marees() {
            m.surcharger(s.source, &s.tiles);
        }
        t.marees_surchargees = true;
    }
}

/// Le catalogue a tardé au menu : le fond se décode sans lui.
fn sans_catalogue(t: &Terrain) -> bool {
    t.attente_au_menu > ATTENTE_AU_MENU
}

/// Les marées sont connues (prêtes et corrigées, ou absentes).
pub(super) fn marees_pretes(t: &Terrain) -> bool {
    match &t.marees {
        None => false,
        Some(None) => true,
        Some(Some(_)) => t.marees_surchargees || sans_catalogue(t),
    }
}

/// Tout ce que le décodage d'une tile attend est là.
fn pret(t: &Terrain) -> bool {
    marees_pretes(t) && (t.vegetation.is_some() || sans_catalogue(t))
}

/// Lance le décodage des tiles reçues, une fois les marées et le catalogue connus.
pub(super) fn lancer(t: &mut Terrain) {
    while t.decodages.len() < DECODAGES_EN_VOL && pret(t) {
        let Some((id, k, b)) = t.recues.pop_front() else { break };
        let plus_haute_mer = t.marees.as_ref().and_then(|m| m.as_ref()?.constantes(id)).map(|c| c.plus_haute_mer());
        // Région forestière du département de la tile (modèles d'arbres pondérés).
        let region =
            t.paquets.as_ref().and_then(|p| p.departements().get(k)).map_or(Region::default(), |(d, _)| Region::de(d));
        let contenu = Contenu {
            reglages: t.reglages_routes.clone(),
            vegetation: t.vegetation.clone().unwrap_or_default(),
            epaves: t.regles_epaves.clone(),
            retouches: t.retouches.connues.clone().unwrap_or_default(),
            habilles: t.habilles.clone(),
            lieux: t.lieux.clone(),
        };
        let tache = AsyncComputeTaskPool::get().spawn(async move { decoder(id, &b, region, plus_haute_mer, &contenu) });
        t.decodages.push((id, k, tache));
    }
}

/// Range les tiles dont le décodage est fini.
pub(super) fn poser(t: &mut Terrain) {
    let mut i = 0;
    while i < t.decodages.len() {
        let Some(r) = block_on(future::poll_once(&mut t.decodages[i].2)) else {
            i += 1;
            continue;
        };
        let (id, k, _) = t.decodages.swap_remove(i);
        ranger(t, id, k, r);
    }
}

/// Range une tile décodée. Oubliée entre-temps (caméra partie), ou déjà prête (décodée deux
/// fois), le résultat est jeté : écraser une tile prête perdrait les entités de ses maillages,
/// qui resteraient affichées sous les nouveaux. Une tile qu'on relit cède la place : l'ancienne est mise de côté, pour
/// que ses entités soient rendues.
fn ranger(t: &mut Terrain, id: TileId, departement: usize, r: Result<Option<Decodee>, ()>) {
    if !attendue(t, id) {
        return;
    }
    let etat = match r {
        Ok(Some(mut d)) => {
            t.emprises.ranger(id, std::mem::take(&mut d.revetements));
            Tuile::prete(d, departement)
        }
        Ok(None) => Tuile::Absente,
        Err(()) => {
            warn!("relief : tile ({}, {}) illisible", id.ix, id.iy);
            Tuile::Absente
        }
    };
    let ancienne = t.tiles.insert(id, etat);
    if t.retouches.relues.remove(&id) {
        t.retouches.remplacees.extend(ancienne);
    }
}

/// Section `id` d'une tile, lue par `lire` ; absente ou illisible : `None`.
fn section<T, E>(t: &Tile, id: SectionId, lire: impl FnOnce(&[u8]) -> Result<T, E>) -> Option<T> {
    lire(&t.section(id).ok().flatten()?).ok()
}

/// Bâtiments d'une tile, dans l'ordre de la publication ; illisibles : aucun.
fn batiments(t: &Tile) -> Vec<Building> {
    match t.section(SectionId::Buildings).ok().flatten().map(|b| sections::buildings(&b)) {
        Some(Ok(v)) => v,
        Some(Err(_)) => {
            warn!("bâtiments illisibles");
            Vec::new()
        }
        None => Vec::new(),
    }
}

/// Décode une tile : relief de 2 m, occupation du sol, bâtiments, classes du
/// sol, estran (sous `plus_haute_mer`, cm, si la tile est côtière), routes, arbres et épaves, d'après le
/// `contenu` du serveur, qui retouche aussi les bâtiments ; `Ok(None)` pour une tile sans relief
/// (pleine mer : la carte suffit). Hors du relief, une section illisible manque, sans perdre la tile.
fn decoder(
    id: TileId,
    b: &[u8],
    region: Region,
    plus_haute_mer: Option<i32>,
    contenu: &Contenu,
) -> Result<Option<Decodee>, ()> {
    let t = tile::decode(b, true).map_err(|_| ())?;
    let Some(r) = t.section(SectionId::Relief).map_err(|_| ())? else { return Ok(None) };
    let r = rel::decode(&r, 2).map_err(|_| ())?;
    let reseau = section(&t, SectionId::Network, sections::network);
    let ponts = section(&t, SectionId::Bridges, sections::bridges).unwrap_or_default();
    let carrefours = section(&t, SectionId::Junctions, sections::junctions).unwrap_or_default();
    let mut bats = batiments(&t);
    // Bâtiments retouchés (B-02), arbres (B-04) et épaves (B-05), cases constructibles et estran : les mêmes calculs
    // et les mêmes semis que le serveur.
    let retouche = contenu.retouches.de(id);
    let mut semes = None;
    let (mut occupation, mut franchissable, mut exclues) = (None, None, None);
    if let Some(o) = section(&t, SectionId::Occupation, |o| sections::occupation(o).map(<[u8]>::to_vec)) {
        let mut g = Grilles {
            occupation: o,
            franchissable: section(&t, SectionId::Passable, sections::passable),
            exclues: section(&t, SectionId::Zone, sections::zone).and_then(|z| z.excluded),
        };
        let semer = |g: &Grilles| semer(id, g, reseau.as_ref(), contenu);
        semes = Some(surcharges::appliquer(retouche, &mut bats, &mut g, semer).0);
        (occupation, franchissable, exclues) = (Some(g.occupation), g.franchissable, g.exclues);
    } else if let Some(r) = retouche {
        r.batiments(&mut bats);
    }
    let (arbres, epaves) = semes.unwrap_or_default();
    let foret = (!arbres.is_empty()).then(|| Foret::new(id, arbres, region));
    let occ = occupation.as_deref();
    let Some(mut sol) = Sol::new(&r, occ) else { return Ok(None) };
    let lieux = section(&t, SectionId::Places, sections::places).unwrap_or_default();
    let a_occuper = contenu.lieux.get(&id).map_or(&[][..], |l| &l[..]);
    let bati =
        (!bats.is_empty()).then(|| Bati::new(bats).avec_monuments(&contenu.habilles).avec_lieux(&lieux, a_occuper));
    let classes = sol::classes(occ, bati.as_ref().map_or(&[][..], |b| &b.bats[..]), reseau.as_ref());
    // Routes en rubans et ponts, relief aplani sous les chaussées (C-09).
    let mut routes =
        reseau.as_ref().map(|n| routes::construire(n, &ponts, &carrefours, &contenu.reglages, occ, &mut sol));
    if let (Some(r), Some(b)) = (&mut routes, &bati) {
        routes::mobilier::hors_des_murs(&mut r.mobilier, &b.bats);
    }
    let voies = sol::voies(reseau.as_ref());
    // Sous un pont, l'eau ne sert qu'à l'affichage (B-05) : le client ne sait pas lesquels sont
    // détruits, il les voit debout.
    let tabliers: Vec<u32> = ponts.iter().flat_map(|p| p.water.iter().copied()).collect();
    let passages = occ.map(|o| passage::calculer(o, franchissable.as_ref(), exclues.as_ref(), &tabliers, None));
    let constructibles = passages.as_deref().map(passage::constructibles);
    let estran = match (occ, &passages, plus_haute_mer) {
        (Some(o), Some(p), Some(h)) => passage::estran(o, p, &r, h),
        _ => Vec::new(),
    };
    let etendue = eaux::etendue(occ, &estran);
    let masque = Masque::new(&sol, etendue.as_deref());
    let (pistes, revetements) = (piste::pistes(&lieux), tarmac::des_lieux(&lieux));
    let communes = section(&t, SectionId::Communes, sections::communes).map(|c| Communes10m::new(&c));
    Ok(Some(Decodee {
        sol,
        bati,
        classes,
        foret,
        constructibles,
        voies,
        pistes,
        revetements,
        estran,
        etendue,
        masque,
        communes,
        occupation,
        routes,
        epaves,
    }))
}

/// Sème les arbres et les épaves d'une tile.
fn semer(id: TileId, g: &Grilles, reseau: Option<&Network>, contenu: &Contenu) -> (Vec<Arbre>, Semees) {
    let arbres = beta1_common::arbres::semer(id, &g.occupation, reseau, &contenu.vegetation.peuplements);
    let epaves = match (&contenu.epaves, reseau) {
        (Some(r), Some(n)) => {
            let franchissable = g.franchissable.as_ref();
            Semees::new(r, beta1_common::epaves::semer(r, id, &n.roads, &g.occupation, franchissable))
        }
        _ => Semees::default(),
    };
    (arbres, epaves)
}

#[cfg(test)]
pub(super) mod tests {
    use beta1_common::catalogue::{BatimentDesigne, Batiments};

    use super::super::essais::{self, BATIMENT, COMMUNE, tile_en};
    use super::*;
    use crate::arbres;

    /// Décode `octets` avec la végétation d'essai, sous cette plus haute mer (cm).
    fn lire(id: TileId, octets: &[u8], plus_haute_mer: Option<i32>) -> Result<Option<Decodee>, ()> {
        lire_avec(id, octets, plus_haute_mer, Retouches::default())
    }

    /// Avec des bâtiments retouchés.
    fn lire_avec(
        id: TileId,
        octets: &[u8],
        plus_haute_mer: Option<i32>,
        retouches: Retouches,
    ) -> Result<Option<Decodee>, ()> {
        let vegetation = Arc::new(arbres::tests::vegetation());
        let contenu = Contenu { vegetation, retouches: Arc::new(retouches), ..Contenu::default() };
        decoder(id, octets, Region::Atlantique, plus_haute_mer, &contenu)
    }

    /// La tile d'essai décodée, sous une plus haute mer de 3 m.
    pub fn decodee(id: TileId) -> Decodee {
        lire(id, &essais::tile_encodee(id), Some(300)).unwrap().unwrap()
    }

    #[test]
    fn decodage_en_attente_des_marees_et_du_catalogue() {
        let mut t = Terrain::default();
        assert!(!pret(&t), "marées pas encore lues");
        t.marees = Some(None);
        assert!(marees_pretes(&t) && !pret(&t), "publication sans marées : les arbres attendent le catalogue");
        t.vegetation = Some(Arc::default());
        assert!(pret(&t));
        t.marees = Some(Some(super::super::maree::tests::marees(tile_en(146))));
        assert!(!marees_pretes(&t) && !pret(&t), "surcharges du catalogue attendues");
        t.marees_surchargees = true;
        assert!(pret(&t));
        // Au menu, le fond n'attend pas indéfiniment.
        (t.marees_surchargees, t.vegetation) = (false, None);
        t.attente_au_menu = ATTENTE_AU_MENU / 2.0;
        assert!(!pret(&t));
        t.attente_au_menu = 2.0 * ATTENTE_AU_MENU;
        assert!(pret(&t));
    }

    #[test]
    fn tile_entiere() {
        let d = decodee(tile_en(146));
        assert_eq!(d.sol.altitude([100.0, 0.0]), 10.0);
        assert_eq!(d.bati.as_ref().map(|b| b.bats[0].id), Some(BATIMENT));
        let case = |i: usize, j: usize| j * 500 + i;
        let classe = |i, j| d.classes[case(i, j)];
        assert_eq!((classe(50, 250), classe(470, 30)), (sol::classe::MER, sol::classe::FORET));
        let foret = d.foret.as_ref().unwrap();
        let plantes: Vec<usize> = (0..arbres::MORCEAUX).filter(|&k| !foret.morceaux[k].is_empty()).collect();
        assert_eq!(plantes, [arbres::morceau([480.0, -480.0])], "le bois du coin sud-est, rien ailleurs");
        let c = d.constructibles.as_ref().unwrap();
        assert!(!c.get(50, 250) && c.get(300, 250));
        assert_eq!((d.pistes.len(), d.revetements.len()), (1, 1));
        assert_eq!(d.communes.as_ref().and_then(|c| c.code([0.0, 0.0])), Some(COMMUNE));
        assert_eq!(d.occupation.as_ref().map(Vec::len), Some(500 * 500));
    }

    #[test]
    fn batiments_retouches() {
        // Le bâtiment de la tile est supprimé, un autre bâti dans le bois du coin.
        let id = tile_en(146);
        let ajoutes = vec![super::super::retouches::tests::ajout(id, [470, 490], [-490, -470])];
        let supprimes = vec![BatimentDesigne { tile: id, batiment: BATIMENT }];
        let batiments = Batiments { supprimes, ajoutes, ..Batiments::default() };
        let d = lire_avec(id, &essais::tile_encodee(id), Some(300), Retouches::new([&batiments])).unwrap().unwrap();
        let bats = &d.bati.as_ref().unwrap().bats;
        assert_eq!(bats.iter().map(|b| b.id).collect::<Vec<_>>(), [surcharges::AJOUTE]);
        let c = d.constructibles.as_ref().unwrap();
        assert!(!c.get(490, 10) && c.get(430, 10), "ses murs ferment ses cases");
        let sol = |i: usize, j: usize| d.occupation.as_ref().map(|o| o[j * 500 + i]);
        assert_eq!((sol(490, 10), sol(475, 10)), (Some(0), Some(1)), "il a pris la place des arbres");
        // Sans autre bâtiment, la tile n'en a plus.
        let seul = Batiments { ajoutes: Vec::new(), ..batiments };
        let d = lire_avec(id, &essais::tile_encodee(id), None, Retouches::new([&seul])).unwrap().unwrap();
        assert!(d.bati.is_none());
    }

    #[test]
    fn estran_sous_la_plus_haute_mer() {
        let id = tile_en(146);
        let a = |d: &Decodee, i: u32| d.estran.iter().any(|&(k, _)| k == 250 * 500 + i);
        let d = decodee(id);
        assert!(a(&d, 120) && !a(&d, 300), "la grève à 1 m, pas la terre à 10 m");
        // Plus haute mer sous la grève : elle ne se couvre pas ; tile hors des marées : pas d'estran.
        let octets = essais::tile_encodee(id);
        assert!(!a(&lire(id, &octets, Some(50)).unwrap().unwrap(), 120));
        assert!(lire(id, &octets, None).unwrap().unwrap().estran.is_empty());
    }

    #[test]
    fn tile_sans_relief_illisible_ou_abimee() {
        let id = tile_en(146);
        assert!(matches!(lire(id, &essais::pleine_mer(id), None), Ok(None)));
        assert!(lire(id, b"pas une tile", None).is_err());
        let mut fausse = essais::tile_encodee(id);
        fausse[40] ^= 1;
        assert!(lire(id, &fausse, None).is_err(), "empreinte fausse");
        // Bâtiments illisibles : la tile reste, sans eux.
        let d = lire(id, &essais::batiments_illisibles(id), None).unwrap().unwrap();
        assert!(d.bati.is_none() && d.sol.altitude([100.0, 0.0]) == 10.0);
    }

    #[test]
    fn decodee_rangee_si_la_tile_est_attendue() {
        let mut t = Terrain::default();
        for ix in [146, 147, 148] {
            t.tiles.insert(tile_en(ix), Tuile::Demandee);
        }
        ranger(&mut t, tile_en(146), 3, Ok(Some(decodee(tile_en(146)))));
        ranger(&mut t, tile_en(147), 0, Ok(None));
        ranger(&mut t, tile_en(148), 0, Err(()));
        ranger(&mut t, tile_en(149), 0, Ok(None));
        assert!(matches!(t.tiles.get(&tile_en(146)), Some(Tuile::Prete { departement: 3, .. })));
        assert!(matches!(t.tiles.get(&tile_en(147)), Some(Tuile::Absente)));
        assert!(matches!(t.tiles.get(&tile_en(148)), Some(Tuile::Absente)));
        assert!(!t.tiles.contains_key(&tile_en(149)), "oubliée pendant son décodage");
        // Décodée une seconde fois : la tile prête reste.
        ranger(&mut t, tile_en(146), 0, Ok(None));
        assert!(matches!(t.tiles.get(&tile_en(146)), Some(Tuile::Prete { departement: 3, .. })));
        // On la relisait : sa nouvelle version la remplace, une fois.
        t.retouches.relues.insert(tile_en(146));
        for departement in [5, 6] {
            ranger(&mut t, tile_en(146), departement, Ok(Some(decodee(tile_en(146)))));
        }
        assert!(matches!(t.tiles.get(&tile_en(146)), Some(Tuile::Prete { departement: 5, .. })));
        assert!(matches!(t.retouches.remplacees[..], [Tuile::Prete { departement: 3, .. }]));
    }
}
