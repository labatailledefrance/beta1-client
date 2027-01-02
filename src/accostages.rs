//! Accostages : où un navire ou un train arrêté laisse monter à bord des unités au sol, et d'où elles en descendent
//! (A-18, D-03).
//!
//! Le serveur seul en décide ; le client refait son calcul pour dire d'avance ce que fera un clic : un navire est au
//! port quand il est arrêté à portée d'un port qui a sa garnison, à quai ou au mouillage ([`crate::bassins`]) ; un train, dans la gare où le serveur le dit arrêté,
//! si elle a la sienne. Des unités y montent d'un clic droit sur lui, véhicules compris, et en descendent par l'ordre
//! Débarquer.

use std::collections::BTreeMap;

use bevy::prelude::*;

use beta1_common::catalogue::{Catalogue, Escale as TypeEscale, TypeNavire, TypeTrain};
use beta1_common::geo::Pos;
use beta1_common::protocol::{AeronefVue, Consigne, EtatFret, EtatTrain, NavireVue, TrainVue, UniteVue};

use crate::app::StateRes;
use crate::bassins::{Mer, Place, Places};
use crate::carte_lieux::CarteLieux;
use crate::commandement;
use crate::nombres::arrondi;
use crate::ordres::{Ordres, detourner};
use crate::selection::Selection;
use crate::terrain::Terrain;

/// Un port où un navire fait escale, une gare où un train s'arrête.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Escale<'a> {
    pub pos: Pos,
    pub nom: &'a str,
    /// Sa portée, son débit, ses quais.
    pub genre: TypeEscale,
    /// Il a sa garnison.
    pub tenu: bool,
}

/// Ce qui prend du monde à bord, et où : les mots changent, pas la règle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Un navire, dans un port.
    Mer,
    /// Un train, dans une gare.
    Rail,
}

/// Où est un navire ou un train qui prend des passagers ou des véhicules.
#[derive(Debug, Clone, PartialEq)]
pub enum Accostage {
    /// Arrêté dans un port tenu, dans une gare tenue.
    AuPort {
        port: String,
        /// À quai, ou au mouillage.
        place: Place,
        /// Unités qui montent ou descendent par minute.
        passages: f32,
        /// Il n'a plus de place.
        plein: bool,
    },
    /// Navire en liaison, qui charge ou décharge son fret dans ce port.
    Fret { port: String, place: Place },
    /// Dans un port ou une gare sans sa garnison.
    SansGarnison(String),
    /// En route ; un navire, en navette ou en liaison aussi.
    EnRoute,
    /// Arrêté hors de tout port, de toute gare.
    HorsPort,
}

impl Accostage {
    /// Celui du navire `n`, de type `t` ; `en_liaison` : il porte du fret d'un port à l'autre ; `place` : la sienne à une
    /// escale.
    pub fn new(
        n: &NavireVue,
        t: &TypeNavire,
        en_liaison: bool,
        ports: &[Escale],
        place: impl FnOnce(&Escale) -> Place,
    ) -> Accostage {
        if en_liaison || n.but.is_some() || n.patrouille.is_some() || n.navette.is_some() {
            return Accostage::EnRoute;
        }
        let distance = |e: &Escale| e.pos.distance(n.pos);
        // Un port tenu d'abord, puis le plus proche.
        let proche = ports
            .iter()
            .filter(|e| distance(e) <= e.genre.portee)
            .min_by(|a, b| b.tenu.cmp(&a.tenu).then(distance(a).total_cmp(&distance(b))));
        let places = (t.passagers, t.vehicules);
        proche.map_or(Accostage::HorsPort, |e| Accostage::a_l_escale(e, n.unites, places, || place(e)))
    }

    /// Celui du train `n`, de type `t` ; `gare` : celle où il est arrêté.
    pub fn du_train(n: &TrainVue, t: &TypeTrain, gare: Option<&Escale>) -> Accostage {
        match gare {
            Some(e) => Accostage::a_l_escale(e, n.unites, (t.passagers, t.vehicules), || Place::AQuai),
            None if n.etat == EtatTrain::EnRoute || n.vitesse > 0 => Accostage::EnRoute,
            None => Accostage::HorsPort,
        }
    }

    /// Arrêté à l'escale `e`, avec `unites` à bord pour ces `places` (personnes, véhicules).
    fn a_l_escale(e: &Escale, unites: u16, places: (u16, u16), place: impl FnOnce() -> Place) -> Accostage {
        if !e.tenu {
            return Accostage::SansGarnison(e.nom.to_owned());
        }
        let plein = u32::from(unites) >= u32::from(places.0) + u32::from(places.1);
        let place = place();
        Accostage::AuPort { port: e.nom.to_owned(), passages: e.genre.passages * place.part(&e.genre), place, plein }
    }

    /// Pourquoi personne n'y monte ; `None` : on y monte.
    fn refus(&self, mode: Mode) -> Option<&'static str> {
        Some(match (self, mode) {
            (Accostage::AuPort { plein: false, .. }, _) => return None,
            (Accostage::AuPort { .. }, Mode::Mer) => "Ce navire n'a plus de place",
            (Accostage::AuPort { .. }, Mode::Rail) => "Ce train n'a plus de place",
            (Accostage::Fret { .. }, _) => "Ce navire porte du fret : lui donner l'ordre de tenir d'abord",
            (Accostage::SansGarnison(_), Mode::Mer) => "Ce port n'a pas sa garnison : personne n'y embarque",
            (Accostage::SansGarnison(_), Mode::Rail) => "Cette gare n'a pas sa garnison : personne n'y embarque",
            (Accostage::EnRoute, Mode::Mer) => "Ce navire fait route : l'arrêter d'abord dans un port tenu",
            (Accostage::EnRoute, Mode::Rail) => "Ce train roule : l'envoyer d'abord dans une gare tenue",
            (Accostage::HorsPort, Mode::Mer) => "Ce navire n'est pas dans un port : l'y envoyer d'abord",
            (Accostage::HorsPort, Mode::Rail) => "Ce train n'est pas dans une gare : l'y envoyer d'abord",
        })
    }

    /// Ce qu'en dit le panneau ; `None` : rien, il est en mer ou en pleine voie.
    fn phrase(&self, mode: Mode) -> Option<String> {
        let ou = |quai, train| if mode == Mode::Mer { quai } else { train };
        match self {
            Accostage::AuPort { port, place, passages, .. } => {
                let ici = if mode == Mode::Mer { place.dire(port) } else { format!("En gare : {port}") };
                Some(format!("{ici} · {} unités par minute", arrondi(*passages)))
            }
            Accostage::Fret { port, place } => Some(place.dire(port)),
            Accostage::SansGarnison(port) => Some(format!("{} : {port}, sans sa garnison", ou("Au port", "En gare"))),
            Accostage::EnRoute | Accostage::HorsPort => None,
        }
    }
}

/// Où sont les navires et les trains en vue qui prennent des passagers ou des véhicules, par numéro.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct Accostages(pub BTreeMap<u32, (Mode, Accostage)>);

impl Accostages {
    /// Pourquoi personne ne monte à bord du navire ou du train `n` ; `None` : on y monte.
    pub fn refus(&self, n: u32) -> Option<&'static str> {
        self.0.get(&n).map_or(Some("Ce navire ne prend ni passagers ni véhicules"), |(mode, a)| a.refus(*mode))
    }

    /// Le navire ou le train `n` est au port ou en gare : ceux qu'il porte y descendent.
    pub fn a_quai(&self, n: u32) -> bool {
        matches!(self.0.get(&n), Some((_, Accostage::AuPort { .. })))
    }

    /// Le navire `n`, arrêté hors de tout port tenu, fait prendre à terre ceux qui veulent monter à bord (G-06) : des
    /// engins de débarquement, choisis ou les siens, ou des hélicoptères choisis iront les chercher.
    pub fn envoie_les_prendre(
        &self,
        n: u32,
        sel: &Selection,
        (navires, aeronefs): (&[NavireVue], &[AeronefVue]),
        c: Option<&Catalogue>,
    ) -> bool {
        let engin = navires.iter().any(|x| x.numero == n && commandement::navires::embarcation(c, x.genre));
        !engin
            && matches!(self.0.get(&n), Some((Mode::Mer, Accostage::HorsPort | Accostage::SansGarnison(_))))
            && commandement::navires::passeurs(n, sel, (navires, aeronefs), c) != (vec![], vec![])
    }

    /// Ce que dit le panneau du navire ou du train `n`.
    pub fn phrase(&self, n: u32) -> Option<String> {
        self.0.get(&n).and_then(|(mode, a)| a.phrase(*mode))
    }

    /// Le navire `n` a du monde à bord et touche la terre en métropole : les zombies y montent (G-02). Ce qu'il faut tenir.
    pub fn expose(&self, n: &NavireVue) -> Option<&'static str> {
        if n.unites == 0 || crate::colons::outre_mer(n.pos) {
            return None;
        }
        match self.0.get(&n.numero) {
            _ if n.echoue => Some("Échoué, à portée des zombies : tenir la grève"),
            Some((Mode::Mer, Accostage::AuPort { place: Place::AQuai, .. })) => {
                Some("À portée des zombies : tenir le quai")
            }
            _ => None,
        }
    }

    /// Navires et trains où l'on monte.
    pub fn ouverts(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.keys().copied().filter(|n| self.refus(*n).is_none())
    }
}

/// Clic droit sur le navire ou le train `bord`, qui prend des personnes et des véhicules (`places`), et où l'on
/// monte : les unités au sol qui allaient au point du clic montent à bord, celles qu'il peut prendre.
pub fn diriger(ordres: &mut Ordres, unites: &[UniteVue], bord: u32, places: (u16, u16)) {
    let a_sa_place = |u: &UniteVue| if u.vehicule.is_some() { places.1 > 0 } else { places.0 > 0 };
    let monte = |n: u32| unites.iter().any(|u| u.numero == n && a_sa_place(u));
    detourner(ordres, monte, || Some(Consigne::Embarquer { vehicule: bord }));
}

/// Clic droit sur un navire ou un train où l'on ne monte pas : aucune unité au sol ne va se mettre dessous.
pub fn retenir(ordres: &mut Ordres, unites: &[UniteVue]) {
    for (numeros, _) in ordres.iter_mut().filter(|(_, o)| matches!(o, Consigne::Rejoindre { .. })) {
        numeros.retain(|n| !unites.iter().any(|u| u.numero == *n));
    }
    ordres.retain(|(numeros, _)| !numeros.is_empty());
}

/// Tient à jour les accostages des navires et des trains en vue (jeu seulement).
pub struct AccostagesPlugin;

impl Plugin for AccostagesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Accostages>().add_systems(Update, relever.in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Relève où sont les navires et les trains, quand l'état ou les lieux de la carte ont changé.
fn relever(
    (state, lieux, terrain): (Res<StateRes>, Res<CarteLieux>, Res<Terrain>),
    mut places: Local<Places>,
    mut accostages: ResMut<Accostages>,
) {
    if !state.is_changed() && !lieux.is_changed() {
        return;
    }
    let s = &state.0;
    let ports = if s.navires.is_empty() { Vec::new() } else { lieux.escales(s) };
    let mer = Mer { marees: terrain.marees(), heure: s.heure(0.0) };
    let releve = s.navires.iter().filter_map(|n| {
        let t = s.catalogue.as_ref()?.navires().get(usize::from(n.genre))?;
        let liaison = s.cales.get(&n.numero).and_then(|c| c.liaison.as_ref());
        let mut place = |e: &Escale| places.de(n.numero, (&e.genre, e.pos), t, mer);
        let au_travail = liaison.filter(|v| v.etat == EtatFret::AuPort);
        let port = au_travail.and_then(|v| lieux.escale_de(s, v.liaison.port(v.decharge)?));
        let a = match port {
            Some(e) => Accostage::Fret { port: e.nom.to_owned(), place: place(&e) },
            None if t.passagers == 0 && t.vehicules == 0 => return None,
            None => Accostage::new(n, t, liaison.is_some(), &ports, place),
        };
        Some((n.numero, (Mode::Mer, a)))
    });
    let trains = s.trains.iter().filter_map(|n| {
        let t = s.catalogue.as_ref()?.trains().get(usize::from(n.genre))?;
        let gare = n.a_quai.and_then(|p| lieux.escale_de(s, p));
        Some((n.numero, (Mode::Rail, Accostage::du_train(n, t, gare.as_ref()))))
    });
    accostages.set_if_neq(Accostages(releve.chain(trains).collect()));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::bassins::tests::{COURTS, escale};
    use crate::commandement::tests::{BREST, avec_navires, n, u};
    use beta1_common::geo::{TileId, ZONE_STRIDE};
    use beta1_common::protocol::{Attelage, EtatVehicule};

    /// Le navire `navire` est à quai, avec de la place.
    pub(crate) fn a_quai(navire: u32) -> Accostages {
        let a = Accostage::AuPort { port: "Brest".into(), place: Place::AQuai, passages: 60.0, plein: false };
        Accostages(BTreeMap::from([(navire, (Mode::Mer, a))]))
    }

    /// Le navire `navire` est arrêté au large, hors de tout port.
    pub(crate) fn au_large(navire: u32) -> Accostages {
        Accostages(BTreeMap::from([(navire, (Mode::Mer, Accostage::HorsPort))]))
    }

    fn port(nom: &str, x: f32, tenu: bool) -> Escale<'_> {
        Escale { pos: BREST.offset([x, 0.0]), nom, genre: escale(None), tenu }
    }

    #[test]
    fn un_navire_est_a_quai_arrete_dans_un_port_tenu() {
        let c = avec_navires();
        let ferry = &c.navires()[1];
        let ou = |n: &NavireVue, ports: &[Escale]| Accostage::new(n, ferry, false, ports, |_| Place::AQuai);
        let arrete = n(11, 1, 0.0);
        let brest = |plein| Accostage::AuPort { port: "Brest".into(), place: Place::AQuai, passages: 60.0, plein };
        assert_eq!(ou(&arrete, &[port("Brest", 1_000.0, true)]), brest(false));
        assert_eq!(ou(&arrete, &[port("Brest", 2_000.0, true)]), Accostage::HorsPort);
        // Un port sans garnison, plus proche, ne cache pas le port tenu.
        let deux = [port("Le Conquet", 200.0, false), port("Brest", 1_000.0, true)];
        assert_eq!(ou(&arrete, &deux), brest(false));
        assert_eq!(ou(&arrete, &deux[..1]), Accostage::SansGarnison("Le Conquet".into()));
        // En route, en liaison, plein : personne n'y monte ; plein, on en descend encore.
        let en_route = NavireVue { but: Some(BREST), ..arrete };
        assert_eq!(ou(&en_route, &deux), Accostage::EnRoute);
        assert_eq!(Accostage::new(&arrete, ferry, true, &deux, |_| Place::AQuai), Accostage::EnRoute);
        let plein = ou(&NavireVue { unites: 102, ..arrete }, &deux);
        assert_eq!(plein, brest(true));
        assert!(plein.refus(Mode::Mer).is_some());
        let tous = [(11, plein), (12, brest(false)), (13, Accostage::HorsPort)];
        let tous = Accostages(tous.map(|(n, a)| (n, (Mode::Mer, a))).into());
        assert!(tous.a_quai(11) && tous.a_quai(12) && !tous.a_quai(13));
        assert_eq!(tous.ouverts().collect::<Vec<_>>(), [12]);
        assert!(tous.refus(99).is_some(), "un navire sans passagers ni véhicules");
    }

    #[test]
    fn un_train_prend_du_monde_dans_une_gare_tenue() {
        let t = crate::trains::tests::genre("passagers", 0.0);
        let arrete = crate::trains::tests::train(7);
        let genre = TypeEscale { rail: true, ..escale(None) };
        let gare = |tenu| Escale { genre, ..port("Gare de Brest", 0.0, tenu) };
        let en_gare = |t: &TypeTrain, tenu| Accostage::du_train(&arrete, t, Some(&gare(tenu)));
        let dit = |a: Accostage| Accostages(BTreeMap::from([(7, (Mode::Rail, a))]));
        let ouvert = dit(en_gare(&t, true));
        assert_eq!(ouvert.refus(7), None);
        assert_eq!(ouvert.phrase(7).as_deref(), Some("En gare : Gare de Brest · 60 unités par minute"));
        let plein = TypeTrain { passagers: 0, ..t.clone() };
        assert_eq!(dit(en_gare(&plein, true)).refus(7), Some("Ce train n'a plus de place"));
        assert!(dit(en_gare(&t, false)).refus(7).is_some_and(|x| x.starts_with("Cette gare")));
        let roule = TrainVue { etat: EtatTrain::EnRoute, ..arrete.clone() };
        assert_eq!(Accostage::du_train(&roule, &t, None), Accostage::EnRoute);
        assert_eq!(Accostage::du_train(&arrete, &t, None), Accostage::HorsPort);
    }

    #[test]
    fn soldats_et_vehicules_montent_s_ils_ont_leur_place() {
        let mut camion = u(5, 5, [80.0, 0.0]);
        camion.vehicule = Some(EtatVehicule {
            carburant: 255,
            passagers: 0,
            perte: 0,
            attelage: Attelage::Libre,
            sans_conducteur: false,
        });
        let unites = [u(1, 1, [0.0, 0.0]), camion];
        let y_aller = |n: &[u32]| (n.to_vec(), Consigne::Rejoindre { but: BREST });
        let clic = |vehicules: u16| {
            // Le navire 11, choisi avec eux, garde son ordre.
            let mut o = vec![y_aller(&[1, 5]), y_aller(&[11])];
            diriger(&mut o, &unites, 11, (100, vehicules));
            o
        };
        let monter = |n: &[u32]| (n.to_vec(), Consigne::Embarquer { vehicule: 11 });
        assert_eq!(clic(2), [y_aller(&[11]), monter(&[1, 5])]);
        assert_eq!(clic(0), [y_aller(&[5]), y_aller(&[11]), monter(&[1])]);
        let mut o = vec![y_aller(&[1, 5]), y_aller(&[11])];
        retenir(&mut o, &unites);
        assert_eq!(o, [y_aller(&[11])]);
    }

    /// Contre la terre, avec du monde à bord, il n'est plus un refuge ; vide, au large ou outre-mer, si (G-02).
    #[test]
    fn a_quai_ou_echoue_il_est_expose() {
        let charge = NavireVue { unites: 3, ..n(11, 1, 0.0) };
        let outre_mer = Pos { tile: TileId { ix: BREST.tile.ix + ZONE_STRIDE, ..BREST.tile }, ..BREST };
        assert_eq!(a_quai(11).expose(&charge), Some("À portée des zombies : tenir le quai"));
        assert_eq!(a_quai(11).expose(&NavireVue { unites: 0, ..charge }), None);
        assert_eq!(a_quai(11).expose(&NavireVue { pos: outre_mer, ..charge }), None);
        assert_eq!(au_large(11).expose(&charge), None);
        let echoue = NavireVue { echoue: true, ..charge };
        assert_eq!(au_large(11).expose(&echoue), Some("Échoué, à portée des zombies : tenir la grève"));
    }

    #[test]
    fn le_panneau_dit_ou_est_le_navire() {
        let a = a_quai(11);
        assert_eq!(a.phrase(11).as_deref(), Some("À quai : Brest · 60 unités par minute"));
        let sans = Accostage::SansGarnison("Le Conquet".into());
        assert_eq!(sans.phrase(Mode::Mer).as_deref(), Some("Au port : Le Conquet, sans sa garnison"));
        assert_eq!(Accostage::HorsPort.phrase(Mode::Mer), None);
        // Des quais trop courts pour lui : au mouillage, la moitié des passages.
        let (c, port) = (avec_navires(), Escale { genre: escale(Some(COURTS)), ..port("Le Conquet", 0.0, true) });
        let mouille = Accostage::new(&n(11, 1, 0.0), &c.navires()[1], false, &[port], |_| Place::TropLong);
        assert_eq!(mouille.refus(Mode::Mer), None);
        let phrase = "Au mouillage : Le Conquet, quais trop courts pour lui · 30 unités par minute";
        assert_eq!(mouille.phrase(Mode::Mer).as_deref(), Some(phrase));
        let fret = Accostage::Fret { port: "Jarry".into(), place: Place::AQuai };
        assert_eq!(fret.phrase(Mode::Mer).as_deref(), Some("À quai : Jarry"));
        assert!(fret.refus(Mode::Mer).is_some());
    }
}
