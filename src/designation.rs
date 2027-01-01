//! Ce que fera le prochain clic : l'objet sous le curseur, l'ordre qu'il donnerait, et les
//! autres choix possibles à l'écran. Trois retours au joueur (D-04) :
//!
//! - la **surbrillance** : l'objet désigné, cerné d'un trait plein ; tant qu'un ordre attend sa
//!   cible, les choix possibles, cernés de pointillés ;
//! - le **curseur** ([`crate::curseurs`]) et, pour un ordre, son nom à côté de lui ;
//! - l'**éclat** : au clic, la surbrillance s'élargit et s'efface en une demi-seconde, avec un
//!   son ([`crate::sons`]).
//!
//! La prévision ([`Contexte::prevoir`]) passe par les règles mêmes du clic ([`Contexte::droit`],
//! [`crate::commandement::destination`]…) : ce que le curseur annonce est ce qui se passera.

use bevy::prelude::*;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

use beta1_common::geo::{Pos, cap_radians};
use beta1_common::protocol::{
    AeronefVue, Consigne, DepotVue, Destination, NavireVue, PhaseVol, RAYON_INCENDIE, Sorte, U_EN_MARCHE, UniteVue,
};

use crate::accostages::Accostages;
use crate::app::{Extrapolees, SelectionRes, sol};
use crate::carte_lieux::CarteLieux;
use crate::charte::{KO, PAPIER, alerte};
use crate::commandement::{self, Ordre};
use crate::constructions::Ouvrage;
use crate::edifice;
use crate::interface::saisie::{SaisieOrdre, Transbordement};
use crate::options::elements::Element;
use crate::selection;
use crate::state::ClientState;
use crate::terrain::Terrain;
use crate::textes::minuscule;
use crate::vue::Vue;

mod vols;

/// Clics qui ont choisi quelque chose dans le monde, sans donner d'ordre : chacun a son son.
pub static CHOIX: AtomicU64 = AtomicU64::new(0);

/// Durée d'un éclat (s).
const ECLAT: f32 = 0.5;
/// Éclats à la fois, au plus.
const ECLATS: usize = 8;
/// Choix possibles cernés au plus, les plus proches du curseur d'abord.
const POSSIBLES: usize = 200;
/// Rayon d'une surbrillance à l'écran, au moins (pixels).
const PIXELS: f32 = 11.0;

/// Pourquoi un train ne va pas là.
const TRAIN_HORS_GARE: &str = "Un train va d'une gare à l'autre : choisir une gare";
/// Pourquoi un engin de débarquement ne va pas sur un autre territoire.
const ENGIN_EN_HAUTE_MER: &str = "Un engin de débarquement ne traverse pas la haute mer : il voyage à bord d'un navire";

/// Ce que fait un clic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Geste {
    /// Rien.
    Rien,
    /// Choisir une unité, un navire, une icône.
    Choisir,
    /// Ouvrir un dépôt dans la liste, ou y puiser.
    Puiser,
    /// Y envoyer la sélection.
    Aller,
    /// Poser un point de passage.
    Passage,
    /// Refermer le parcours sur son premier point.
    Boucler,
    /// Monter à bord.
    Embarquer,
    /// Se poser sur un pont d'envol.
    Apponter,
    /// Se poser sur cette piste, ou là pour un hélicoptère (B-07).
    SePoser,
    /// Décoller et tourner autour de cette piste (B-07).
    Decoller,
    /// Entrer dans un bâtiment.
    Entrer,
    /// Se tenir au treuil au-dessus d'un bâtiment (D-03).
    Treuiller,
    /// Se poster en haut d'une tour de guet.
    Poster,
    /// Bâtir les chantiers de la zone.
    Batir,
    /// Réparer les constructions de la zone.
    Reparer,
    /// Démonter une construction.
    Demonter,
    /// Renoncer à démonter une construction.
    Garder,
    /// Prendre en main ce qu'on déplace.
    Prendre,
    /// Porter ce qui manque aux chantiers de la zone.
    Approvisionner,
    /// S'affecter à un incinérateur.
    Incinerer,
    /// S'affecter à une fosse commune.
    Enterrer,
    /// Livrer le lot choisi.
    Livrer,
    /// Y décharger toute la cargaison.
    Decharger,
    /// Tenir ce groupe ravitaillé.
    Ravitailler,
    /// Passer la cargaison à ce véhicule.
    Transvaser,
    /// Remorquer ce véhicule jusqu'à l'atelier.
    Depanner,
    /// Le charger sur le porte-char.
    Porter,
    /// Remettre en route ce véhicule abandonné, dans cet état.
    RemettreEnRoute(crate::remises::Etat),
    /// Éteindre le feu autour de ce point (A-06).
    Eteindre,
    /// Installer des colons autour de ce point (A-15).
    Installer,
    /// En embarquer au port d'outre-mer le plus proche (A-15).
    ChercherColons,
    /// Lever une formation parmi les colons, qui se rassemble en ce point (A-18).
    Mobiliser,
    /// Vider ce navire avec les engins de débarquement.
    Vider,
    /// Débarquer sur cette grève.
    Debarquer,
    /// Rembarquer sur ce navire, depuis une grève (G-06).
    Rembarquer,
    /// Attendre là les engins ou les hélicoptères qui y prennent les unités.
    Attendre,
    /// Reprendre les stocks de ce dépôt laissé sur une grève (G-06).
    Reprendre,
    /// Aller sur un autre territoire, par la haute mer (G-01).
    Traverser,
    /// Mener un train à cette gare (D-03).
    AllerEnGare,
    /// Centre d'une zone à décontaminer.
    Decontaminer,
    /// Sécuriser la commune de ce point (G-06).
    Securiser,
    /// Poser un élément de construction.
    Construire,
    /// Élément qui ne tient pas là : son étiquette dit pourquoi.
    Bloque,
    /// Tracer un circuit, un axe, une zone de tir.
    Tracer,
    /// Ouvrir la fiche d'un bâtiment ou d'une construction : ce que c'est, qui et quoi est dedans.
    Fiche,
    /// Lire dans l'encyclopédie la fiche de ce qui est là (Alt + clic).
    Consulter,
    /// Rien n'est possible ici, et pourquoi.
    Refus(&'static str),
}

impl Geste {
    /// Nom à côté du curseur ; `None` : le curseur suffit.
    pub fn nom(self) -> Option<&'static str> {
        Some(match self {
            Geste::Rien | Geste::Choisir | Geste::Aller | Geste::Construire | Geste::Bloque | Geste::Tracer => {
                return None;
            }
            Geste::Passage => "Point de passage",
            Geste::Boucler => "Tourner en boucle",
            Geste::Puiser => "Ouvrir ce dépôt",
            Geste::Fiche => "Voir ce qu'il y a dedans",
            Geste::Consulter => "Encyclopédie",
            Geste::Embarquer => "Embarquer",
            Geste::Apponter => "Se poser sur le pont",
            Geste::SePoser => "Se poser ici",
            Geste::Decoller => "Décoller et tourner ici",
            Geste::Entrer => "Entrer",
            Geste::Treuiller => "Se tenir au-dessus du toit",
            Geste::Poster => "Se poster en haut",
            Geste::Batir => "Bâtir",
            Geste::Reparer => "Réparer",
            Geste::Demonter => "Démonter",
            Geste::Garder => "Ne plus démonter",
            Geste::Prendre => "Déplacer",
            Geste::Approvisionner => "Approvisionner les chantiers",
            Geste::Incinerer => "S'affecter à l'incinérateur",
            Geste::Enterrer => "S'affecter à la fosse commune",
            Geste::Livrer => "Livrer ici",
            Geste::Decharger => "Décharger ici",
            Geste::Ravitailler => "Ravitailler ce groupe",
            Geste::Transvaser => "Lui passer la cargaison",
            Geste::Depanner => "Dépanner",
            Geste::Porter => "Charger sur le porte-char",
            Geste::RemettreEnRoute(_) => "Remettre en route",
            Geste::Eteindre => "Éteindre le feu",
            Geste::Installer => "Installer les colons",
            Geste::ChercherColons => "Embarquer des colons",
            Geste::Mobiliser => "Rassembler ici",
            Geste::Vider => "Vider ce navire",
            Geste::Debarquer => "Débarquer ici",
            Geste::Rembarquer => "Rembarquer sur ce navire",
            Geste::Attendre => "Attendre ici pour rembarquer",
            Geste::Reprendre => "Reprendre ces stocks",
            Geste::Traverser => "Y aller par la haute mer",
            Geste::AllerEnGare => "Aller à cette gare",
            Geste::Decontaminer => "Décontaminer ici",
            Geste::Securiser => "Sécuriser cette commune",
            Geste::Refus(pourquoi) => pourquoi,
        })
    }
}

/// Ce que vise un clic, et ce qu'on cerne.
#[derive(Debug, Clone, PartialEq)]
pub enum Objet {
    /// Une unité, un aéronef, un navire, un train ou une munition en vol.
    Numero(u32),
    /// Un dépôt.
    Depot(u32),
    /// Une emprise ou un bâtiment : son contour au sol.
    Contour(Vec<Pos>),
    /// Un point du sol.
    Sol(Pos),
    /// Une zone : centre, rayon (m).
    Zone(Pos, f32),
    /// Une icône de la carte ou du globe : son centre à l'écran (pixels de la fenêtre).
    Icone(Vec2),
}

/// Le prochain clic : ce qu'il fait, de quel bouton, sur quoi.
#[derive(Debug, Clone, PartialEq)]
pub struct Prevision {
    pub geste: Geste,
    /// Bouton droit ; sinon, le gauche.
    pub droit: bool,
    pub objet: Option<Objet>,
}

impl Prevision {
    /// Un geste sans objet.
    pub fn seul(geste: Geste) -> Prevision {
        Prevision { geste, ..Prevision::RIEN }
    }
    const RIEN: Prevision = Prevision { geste: Geste::Rien, droit: false, objet: None };
    pub fn gauche(geste: Geste, objet: Objet) -> Prevision {
        Prevision { geste, droit: false, objet: Some(objet) }
    }
    pub fn droit(geste: Geste, objet: Objet) -> Prevision {
        Prevision { geste, droit: true, objet: Some(objet) }
    }
    pub fn refus(pourquoi: &'static str) -> Prevision {
        Prevision { geste: Geste::Refus(pourquoi), droit: false, objet: None }
    }
}

/// Ce que fera un clic de l'outil Démonter au point `p` du sol, sous le curseur ; `haut` : sur
/// l'élément du haut de la pile seulement ([`crate::constructions::demontage`]).
pub(crate) fn demontage(state: &ClientState, p: Option<Pos>, haut: bool) -> Prevision {
    match p.and_then(|p| crate::constructions::demontage::designee(state, p, haut)) {
        Some((v, _)) => {
            if let Some(pourquoi) = crate::constructions::demontage::refus(state.catalogue.as_ref(), &v) {
                return Prevision::refus(pourquoi);
            }
            let geste = if v.a_demonter() { Geste::Garder } else { Geste::Demonter };
            Prevision::gauche(geste, Objet::Contour(crate::constructions::contour(state.catalogue.as_ref(), &v)))
        }
        None => Prevision::refus("Choisir une construction à démonter"),
    }
}

/// Ce que prendra un clic de l'outil Déplacer au point `p` du sol : l'élément visé et le reste du bloc, à cerner lui
/// aussi ; `seul` : lui seul ([`crate::constructions::deplacement`]).
pub(crate) fn deplacement(state: &ClientState, p: Option<Pos>, seul: bool) -> (Prevision, Vec<Objet>) {
    let bloc = p.map(|p| crate::constructions::deplacement::bloc(state, p, seul)).unwrap_or_default();
    let contour = |v| Objet::Contour(crate::constructions::contour(state.catalogue.as_ref(), v));
    match bloc.split_first() {
        Some((v, reste)) => {
            (Prevision::gauche(Geste::Prendre, contour(v)), reste.iter().take(POSSIBLES).map(contour).collect())
        }
        None => (Prevision::refus("Choisir ce qui se relève sans perte : des chevaux de frise"), Vec::new()),
    }
}

/// Prochain clic et autres choix, recalculés à chaque image.
#[derive(Resource, Debug)]
pub struct Designation {
    pub prevision: Prevision,
    /// Choix possibles, quand un ordre attend sa cible.
    pub possibles: Vec<Objet>,
}

impl Default for Designation {
    fn default() -> Self {
        Designation { prevision: Prevision::RIEN, possibles: Vec::new() }
    }
}

/// Clics acceptés dont la surbrillance s'efface : (objet, instant).
#[derive(Resource, Debug, Default)]
pub struct Eclats(Vec<(Objet, f32)>);

/// Anneau d'une icône de la carte ou du globe, dans l'interface (le globe n'a pas de sol).
#[derive(Component)]
pub struct AnneauIcone;

impl Eclats {
    /// Le jeu a compris le clic sur `objet` : il s'illumine, puis s'efface. Un second clic au
    /// même endroit relance le premier éclat : jamais deux superposés.
    pub fn eclairer(&mut self, objet: Objet, maintenant: f32) {
        self.0.retain(|(o, t)| *o != objet && maintenant - t < ECLAT);
        if self.0.len() == ECLATS {
            self.0.remove(0);
        }
        self.0.push((objet, maintenant));
    }
}

/// Un clic a choisi quelque chose dans le monde : un son.
pub fn choix_fait() {
    CHOIX.fetch_add(1, Ordering::Relaxed);
}

/// Ce qu'il faut savoir pour dire ce que fait un clic.
pub(crate) struct Contexte<'a> {
    pub state: &'a ClientState,
    pub sel: &'a SelectionRes,
    /// Ordre en cours de saisie, qui attend sa cible.
    pub saisie: &'a SaisieOrdre,
    pub ex: &'a Extrapolees,
    pub terrain: &'a Terrain,
    /// Unités, aéronefs et navires vus, et les choisis hors de vue.
    pub unites: Vec<UniteVue>,
    pub aeronefs: Vec<AeronefVue>,
    pub navires: Vec<NavireVue>,
    /// Rayon du clic (m).
    pub rayon: f32,
    /// Œil de la caméra : sa position au sol et son altitude (m), pour viser ce qui est haut
    /// (un avion sur un pont, au-dessus de la mer).
    pub oeil: Option<(Pos, f32)>,
    /// Où sont les navires et les trains où des unités peuvent monter ; `None` : on n'en sait rien.
    pub accostages: Option<&'a Accostages>,
    /// Lieux de la carte, pour les gares ; `None` : on n'en sait rien.
    pub lieux: Option<&'a CarteLieux>,
}

impl<'a> Contexte<'a> {
    pub fn new(
        state: &'a ClientState,
        sel: &'a SelectionRes,
        saisie: &'a SaisieOrdre,
        ex: &'a Extrapolees,
        terrain: &'a Terrain,
        rayon: f32,
    ) -> Self {
        let unites = sel.connues.unites(&state.unites);
        let aeronefs = sel.connues.aeronefs(&state.aeronefs);
        let navires = sel.connues.navires(&state.navires);
        Contexte {
            state,
            sel,
            saisie,
            ex,
            terrain,
            unites,
            aeronefs,
            navires,
            rayon,
            oeil: None,
            accostages: None,
            lieux: None,
        }
    }

    fn choisi(&self, numero: u32) -> bool {
        self.sel.selection.0.contains(&numero)
    }

    /// Unités choisies qui vont au sol, vues de près ou de loin : ni aéronefs, ni navires, ni trains.
    pub fn au_sol(&self) -> Vec<u32> {
        let loin = self.state.positions.iter().filter(|x| x.sorte == Sorte::Unite).map(|x| x.numero);
        let connues: BTreeSet<u32> = self.unites.iter().map(|u| u.numero).chain(loin).collect();
        connues.into_iter().filter(|n| self.choisi(*n)).collect()
    }

    /// Navires choisis.
    pub fn navires_choisis(&self) -> Vec<u32> {
        self.navires.iter().map(|n| n.numero).filter(|n| self.choisi(*n)).collect()
    }

    /// Trains choisis, en vue ou non : ils ne vont que d'une gare à l'autre.
    pub fn trains_choisis(&self) -> Vec<u32> {
        self.state.trains_parmi(&self.sel.selection.0)
    }

    /// Choisies de loin, sur la carte ou le globe : connues par leur seule position, ou en haute mer ; sans les trains.
    pub fn lointaines(&self) -> Vec<u32> {
        let proches = self.unites.iter().map(|u| u.numero).chain(self.aeronefs.iter().map(|a| a.numero));
        let proches = proches.chain(self.navires_choisis()).chain(self.trains_choisis());
        selection::lointaines(&self.sel.selection, proches, &self.state.de_loin())
    }

    /// Unités choisies à bord d'un navire (G-06), d'un véhicule ou d'un aéronef, si toute la sélection est une formation :
    /// elle fera son ordre avec les autres, ou une fois à terre.
    pub fn embarquees(&self) -> Vec<u32> {
        self.state.a_bord_en_formation(&self.sel.selection.0)
    }

    /// Où déchargent les porteurs choisis, d'un clic en `p` : un dépôt, ou le sol.
    pub fn ou_decharger(&self, p: Pos) -> Destination {
        commandement::destination(p, &self.state.depots, &[], self.rayon)
    }

    /// Navires choisis que la haute mer sépare de `p` (G-01), à flot ou déjà au large : leur numéro, et s'ils sont
    /// des engins de débarquement, qui n'y vont pas.
    fn separes(&self, p: Pos) -> Vec<(u32, bool)> {
        let c = self.state.catalogue.as_ref();
        let proches = self.navires.iter().map(|n| (n.numero, n.genre, n.pos));
        let loin = self.state.positions.iter().filter(|x| x.sorte == Sorte::Navire);
        let a_flot = proches.chain(loin.map(|x| (x.numero, x.genre, x.pos())));
        let mut v: Vec<(u32, bool)> = a_flot
            .filter(|x| self.choisi(x.0) && crate::haute_mer::separes(c, x.2, p))
            .map(|x| (x.0, commandement::navires::embarcation(c, x.1)))
            .chain(self.state.haute_mer.au_large().map(|t| (t.numero, false)).filter(|x| self.choisi(x.0)))
            .collect();
        v.sort_unstable();
        v.dedup_by_key(|x| x.0);
        v
    }

    /// Choisis qui suivent des points de passage (D-02) : unités au sol, navires et aéronefs, vus ou non.
    pub fn itinerants(&self) -> Vec<u32> {
        let unites = self.unites.iter().map(|u| u.numero);
        let proches = unites.chain(self.aeronefs.iter().map(|a| a.numero)).filter(|n| self.choisi(*n));
        proches.chain(self.navires_choisis()).chain(self.lointaines()).collect()
    }

    /// Navire sous `p` que des engins de débarquement, ou les hélicoptères choisis, peuvent vider.
    pub fn a_vider(&self, p: Pos) -> Option<u32> {
        let c = self.state.catalogue.as_ref();
        let n = commandement::navires::navire_a_vider(p, &self.state.navires, c, self.rayon)?;
        let genre = self.state.navires.iter().find(|x| x.numero == n)?.genre;
        (!self.par_les_airs() || commandement::navires::a_un_pont(c, genre)).then_some(n)
    }

    /// Des hélicoptères choisis feront la navette, sans engin de débarquement : il leur faut un pont.
    fn par_les_airs(&self) -> bool {
        let (sel, c) = (&self.sel.selection, self.state.catalogue.as_ref());
        !commandement::navires::heliporteurs(sel, &self.aeronefs, c).is_empty()
            && commandement::navires::engins(sel, &self.navires, c).is_empty()
    }

    /// Navire choisi que ses engins peuvent vider, s'il n'y en a qu'un et aucun engin choisi.
    pub fn porteur(&self) -> Option<u32> {
        commandement::navires::porteur(&self.sel.selection, &self.navires, self.state.catalogue.as_ref())
    }

    /// Ordres d'un clic droit en `p`, hors navettes.
    pub fn droit(&self, p: Pos) -> Vec<(Vec<u32>, Consigne)> {
        let c = self.state.catalogue.as_ref();
        let bord = self.bord_sous(p);
        let mut o = self.sel.selection.clic_droit(
            &self.unites,
            &self.aeronefs,
            c,
            p,
            self.rayon,
            crate::constructions::chantier_sous(self.state, p).map(|v| v.pos),
            self.terrain.batiment_habitable_sous(p, self.state).filter(|_| bord.is_none()),
            crate::constructions::site_sous(self.state, p)
                .filter(|(v, _)| !crate::constructions::fosse_pleine(self.state, v))
                .map(|(v, _)| v.numero),
        );
        // Sur un navire à pont d'envol, les hélicoptères choisis vont s'y poser, et les avions
        // embarqués sur un porte-avions ; ceux qu'on ne voit que de loin aussi.
        let volants = self.volants_de_loin();
        if !volants.is_empty() {
            o.push((volants.clone(), Consigne::Rejoindre { but: p }));
        }
        self.apponter(&mut o, p);
        // Sur un navire ou un train à quai, les unités au sol montent à bord ; sur un autre, elles restent où elles
        // sont.
        match bord {
            Some((n, None)) => {
                if let Some(places) = self.places(n) {
                    crate::accostages::diriger(&mut o, &self.unites, n, places);
                }
            }
            Some((_, Some(_))) => crate::accostages::retenir(&mut o, &self.unites),
            None => {}
        }
        if let Some(a) = self.avion_sous(p) {
            crate::transport::monter(&mut o, self.state, a, &self.vehicules_choisis());
        }
        crate::depannage::diriger(&mut o, &self.sel.selection, &self.unites, c, p, self.rayon);
        crate::remises::diriger(&mut o, &self.unites, || self.epave_sous(p));
        crate::postes::diriger(&mut o, &self.unites, || crate::postes::tour_sous(self.state, p));
        crate::pompiers::diriger(&mut o, &self.unites, c, p, || self.feu_sous(p));
        // Les navires choisis y vont (une embarcation envoyée sur la grève s'y échoue), et
        // les unités choisies de loin, ou encore à bord ; pas les engins de débarquement que la haute mer en sépare.
        let retenus: Vec<u32> = self.separes(p).into_iter().filter(|x| x.1).map(|x| x.0).collect();
        for mut n in [self.navires_choisis(), self.lointaines(), self.embarquees()] {
            n.retain(|x| !retenus.contains(x) && !volants.contains(x));
            o.push((n, Consigne::Rejoindre { but: p }));
        }
        // Les trains choisis vont à la gare d'ici ; ailleurs, ils restent sur leurs voies.
        let trains = self.trains_choisis();
        if !trains.is_empty()
            && let Some(gare) = self.gare_sous(p)
        {
            o.push((trains, Consigne::Rejoindre { but: gare }));
        }
        // Ceux qui ont des colons les y installent, à terre ; outre-mer, ils en embarquent.
        let c = self.state.catalogue.as_ref();
        crate::colons::diriger(&mut o, &self.navires, c, p, || self.terrain.commune(p).flatten().is_some());
        o.retain(|(n, _)| !n.is_empty());
        o
    }

    /// Où est la gare qu'un clic en `p` désigne (D-03).
    fn gare_sous(&self, p: Pos) -> Option<Pos> {
        self.lieux?.gare_en(self.state, p).map(|e| e.pos)
    }

    /// Personnes et véhicules que prend au plus le navire ou le train `n`.
    fn places(&self, n: u32) -> Option<(u16, u16)> {
        let c = self.state.catalogue.as_ref()?;
        if let Some(g) = self.state.genre_train(n) {
            return c.trains().get(usize::from(g)).map(|t| (t.passagers, t.vehicules));
        }
        c.navires().get(usize::from(self.state.genre_navire(n)?)).map(|t| (t.passagers, t.vehicules))
    }

    /// Navire ou train sous `p` où voudraient monter les unités au sol choisies, et pourquoi elles n'y montent pas
    /// (A-18).
    fn bord_sous(&self, p: Pos) -> Option<(u32, Option<&'static str>)> {
        let accostages = self.accostages.filter(|_| self.unites.iter().any(|u| self.choisi(u.numero)))?;
        let c = self.state.catalogue.as_ref();
        let mut bords = selection::cibles_navires(&self.state.navires, c, |n| self.ex.position(n));
        bords.extend(crate::trains::cibles(&self.state.trains, self.ex));
        let n = selection::plus_proche(&bords, p, self.rayon)?;
        Some((n, accostages.refus(n)))
    }

    /// Pourquoi un clic droit en `p` ne fait monter personne à bord du navire ou du train qui y est, ni les soldats et les
    /// véhicules choisis dans l'aéronef, ou sous lui.
    pub fn refus_a_bord(&self, p: Pos) -> Option<&'static str> {
        match self.bord_sous(p) {
            Some((_, refus)) => refus,
            None => {
                let soldats = self.unites.iter().any(|u| u.vehicule.is_none() && self.choisi(u.numero));
                crate::transport::refus(self.state, self.avion_sous(p)?, soldats, &self.vehicules_choisis())
            }
        }
    }

    /// L'aéronef posé à terre sous un clic en `p`.
    fn avion_sous(&self, p: Pos) -> Option<&AeronefVue> {
        let poses = self.state.aeronefs.iter().filter(|a| a.phase == PhaseVol::Pose && a.pont.is_none());
        let rayon = |a: &AeronefVue| selection::rayon_aeronef(self.state.catalogue.as_ref(), a.genre);
        let a_portee = |a: &&AeronefVue| a.pos.distance(p) - rayon(a) <= self.rayon;
        poses.filter(a_portee).min_by(|a, b| a.pos.distance(p).total_cmp(&b.pos.distance(p)))
    }

    /// Véhicules terrestres choisis.
    fn vehicules_choisis(&self) -> Vec<&UniteVue> {
        self.unites.iter().filter(|u| u.vehicule.is_some() && self.choisi(u.numero)).collect()
    }

    /// L'épave sous un clic en `p`, si elle peut repartir.
    fn epave_sous(&self, p: Pos) -> Option<crate::remises::ARemettre> {
        crate::remises::sous(self.terrain, self.state.catalogue.as_ref(), p, self.rayon)
    }

    /// Ça brûle sous un clic en `p` : la végétation, une construction, un dépôt ou un bâtiment.
    fn feu_sous(&self, p: Pos) -> bool {
        crate::pompiers::vegetation_en_feu(&self.state.feux, p, self.rayon)
            || crate::feux::objets::sous(&self.state.feux, p, self.rayon)
            || self.terrain.batiment_en_feu_sous(p, self.state)
    }

    /// Autour de `p`, là où le serveur cherche des logements pour y installer des colons (A-15), ou des colons
    /// à mobiliser (A-18).
    fn logements(&self, p: Pos) -> Objet {
        Objet::Zone(p, self.state.catalogue.as_ref().and_then(|c| c.colons()).map_or(0.0, |r| r.rayon))
    }

    /// Unités qu'un lot peut ravitailler : toutes celles qu'on voit, sauf les porteurs `fret`.
    pub fn ravitaillables(&self, fret: &[u32]) -> Vec<(u32, Pos)> {
        let ici = |u: &UniteVue| (u.numero, self.ex.position(u.numero).unwrap_or(u.pos));
        self.state.unites.iter().filter(|u| !fret.contains(&u.numero)).map(ici).collect()
    }

    /// Véhicules à fret qui peuvent recevoir la cargaison des choisis : tous les autres.
    fn receveurs(&self) -> Vec<(u32, Pos)> {
        let c = self.state.catalogue.as_ref();
        let fret = self.state.unites.iter().filter(|u| commandement::a_fret(c, u.genre));
        let pos = |u: &UniteVue| self.ex.position(u.numero).unwrap_or(u.pos);
        fret.filter(|u| !self.choisi(u.numero)).map(|u| (u.numero, pos(u))).collect()
    }

    /// Celui qu'un clic en `p` désigne.
    pub fn receveur(&self, p: Pos) -> Option<u32> {
        match commandement::destination(p, &[], &self.receveurs(), self.rayon) {
            Destination::Unite(n) => Some(n),
            _ => None,
        }
    }

    /// Contour au sol de l'emprise d'une construction.
    fn emprise(&self, v: &crate::constructions::Vue) -> Objet {
        Objet::Contour(crate::constructions::contour(self.state.catalogue.as_ref(), v))
    }

    /// L'ordre le plus parlant d'un clic droit en `p`, et ce qu'il vise.
    fn special(&self, p: Pos) -> Option<(Geste, Objet)> {
        let ordres = self.droit(p);
        let chantier = || crate::constructions::chantier_sous(self.state, p);
        ordres.iter().find_map(|(qui, o)| match *o {
            Consigne::Embarquer { vehicule } => {
                Some((if self.volent(qui) { Geste::Apponter } else { Geste::Embarquer }, Objet::Numero(vehicule)))
            }
            Consigne::Entrer { tile, batiment } => {
                let geste = if self.volent(qui) { Geste::Treuiller } else { Geste::Entrer };
                Some((geste, Objet::Contour(self.terrain.contour(tile, batiment)?)))
            }
            Consigne::Poster { .. } => Some((Geste::Poster, self.emprise(&crate::postes::tour_sous(self.state, p)?))),
            Consigne::Batir { .. } => {
                let v = chantier()?;
                let geste = match v.ouvrage {
                    Some(Ouvrage::Reparation) => Geste::Reparer,
                    Some(Ouvrage::Demontage) => Geste::Demonter,
                    Some(Ouvrage::Chantier) | None => Geste::Batir,
                };
                Some((geste, self.emprise(&v)))
            }
            Consigne::Approvisionner { .. } => Some((Geste::Approvisionner, self.emprise(&chantier()?))),
            Consigne::Depanner { vehicule } => {
                let porte = |n: &u32| crate::depannage::porte(&self.unites, self.state.catalogue.as_ref(), *n);
                Some((if qui.iter().any(porte) { Geste::Porter } else { Geste::Depanner }, Objet::Numero(vehicule)))
            }
            Consigne::RemettreEnRoute { .. } => {
                let x = self.epave_sous(p)?;
                Some((Geste::RemettreEnRoute(x.etat), Objet::Contour(x.contour())))
            }
            Consigne::Installer { zone } => Some((Geste::Installer, self.logements(zone))),
            Consigne::ChercherColons { zone } => Some((Geste::ChercherColons, Objet::Sol(zone))),
            Consigne::Eteindre { zone } => Some((Geste::Eteindre, Objet::Zone(zone, f32::from(RAYON_INCENDIE)))),
            Consigne::TraiterCorps { .. } => {
                let (v, t) = crate::constructions::site_sous(self.state, p)?;
                Some((if t.fosse() { Geste::Enterrer } else { Geste::Incinerer }, self.emprise(&v)))
            }
            _ => None,
        })
    }

    /// En `p` et à ces distances autour (m) : la mer, la terre, ou un relief qu'on ne connaît pas encore (`None`).
    fn mer_autour<const N: usize>(&self, p: Pos, distances: [f32; N]) -> impl Iterator<Item = Option<bool>> {
        let directions = (0..16).map(|k| (k as f32 * std::f32::consts::TAU / 16.0).sin_cos());
        let autour = directions.flat_map(move |(y, x)| distances.map(|r| [x * r, y * r]));
        autour.chain([[0.0; 2]]).map(move |d| self.terrain.en_mer(p.offset(d)))
    }

    /// Que de la mer à un kilomètre à la ronde ; faux tant que le relief n'est pas connu.
    fn au_large(&self, p: Pos) -> bool {
        self.mer_autour(p, [300.0, 600.0, 1000.0]).all(|mer| mer == Some(true))
    }

    /// Un dépôt laissé sur une grève (G-06) : ni celui d'un lieu, ni une fosse, ni la soute d'un navire ; de quoi
    /// charger hors des conteneurs et des corps ; et la mer à portée d'un engin échoué, ou un relief qu'on ne connaît pas
    /// encore : le serveur en jugera.
    fn sur_une_greve(&self, d: &DepotVue) -> bool {
        let corps = self.state.catalogue.as_ref().and_then(|c| c.sante()).map(|s| s.corps.0);
        !d.ferme
            && !d.mairie
            && d.navire.is_none()
            && d.fosse.is_none()
            && !self.lieux.is_some_and(|l| l.a_un_lieu(d))
            && d.stocks.iter().any(|&(r, q)| q > 0.0 && Some(r) != corps)
            && self.mer_autour(d.pos, [150.0, 300.0, 450.0, 600.0]).any(|mer| mer != Some(false))
    }

    /// Dépôt sous `p`, au plus près de son centre.
    pub fn depot_sous(&self, p: Pos) -> Option<u32> {
        match commandement::destination(p, &self.state.depots, &[], self.rayon) {
            Destination::Depot(n) => Some(n),
            _ => None,
        }
    }

    /// Ce que fera un clic en `p`.
    pub fn prevoir(&self, p: Pos) -> Prevision {
        let (sel, saisie) = (self.sel, self.saisie);
        let c = self.state.catalogue.as_ref();
        if saisie.lot.is_some() {
            let fret = commandement::porteurs_fret(&sel.selection, &self.unites, &self.aeronefs, c);
            let vers = commandement::destination(p, &self.state.depots, &self.ravitaillables(&fret), self.rayon);
            let objet = match vers {
                Destination::Unite(n) => Objet::Numero(n),
                Destination::Depot(n) => Objet::Depot(n),
                Destination::Point(_) | Destination::ABord => Objet::Sol(p),
            };
            return Prevision::gauche(Geste::Livrer, objet);
        }
        if saisie.ravitailler.is_some() {
            let fret = commandement::vehicules_fret(&sel.selection, &self.unites, c);
            return match commandement::destination(p, &[], &self.ravitaillables(&fret), self.rayon) {
                Destination::Unite(n) => Prevision::gauche(Geste::Ravitailler, Objet::Numero(n)),
                _ => Prevision::refus("Choisir une unité du groupe à ravitailler"),
            };
        }
        if saisie.transvaser {
            return match self.receveur(p) {
                Some(n) => Prevision::gauche(Geste::Transvaser, Objet::Numero(n)),
                None => Prevision::refus("Choisir un autre véhicule logistique"),
            };
        }
        match saisie.transborder {
            Transbordement::Non => {}
            Transbordement::Navire => {
                return match self.a_vider(p) {
                    Some(n) => Prevision::gauche(Geste::Vider, Objet::Numero(n)),
                    None => Prevision::refus("Choisir un navire à vider"),
                };
            }
            Transbordement::Plage(_) | Transbordement::Greve(_) if self.au_large(p) => {
                return Prevision::refus("Choisir un point à terre : pas de terre à un kilomètre");
            }
            Transbordement::Plage(_) => return Prevision::gauche(Geste::Debarquer, Objet::Sol(p)),
            Transbordement::Greve(_) => return Prevision::gauche(Geste::Attendre, Objet::Sol(p)),
        }
        if saisie.decontaminer {
            return Prevision::gauche(Geste::Decontaminer, Objet::Zone(p, crate::commandement::RAYON_ZONE));
        }
        let securiser = saisie.viser == Some(Ordre::Securiser);
        if saisie.installer || securiser {
            // Vu de trop loin, le client ne sait pas si c'est la terre : le serveur en jugera.
            return if self.terrain.commune(p) == Some(None) {
                Prevision::refus("Choisir un point à terre, dans une commune")
            } else if securiser {
                Prevision::gauche(Geste::Securiser, Objet::Sol(p))
            } else if crate::colons::outre_mer(p) {
                Prevision::gauche(Geste::ChercherColons, Objet::Sol(p))
            } else {
                Prevision::gauche(Geste::Installer, self.logements(p))
            };
        }
        if let Some(modele) = saisie.mobiliser {
            return match crate::mobilisation::refus(self.state, self.terrain, modele, p) {
                Some(pourquoi) => Prevision::refus(pourquoi),
                None => Prevision::gauche(Geste::Mobiliser, self.logements(p)),
            };
        }
        if saisie.viser == Some(Ordre::Decharger) {
            let objet = match self.ou_decharger(p) {
                Destination::Depot(n) => Objet::Depot(n),
                _ => Objet::Sol(p),
            };
            return Prevision::gauche(Geste::Decharger, objet);
        }
        if let Some(vol) = self.prevoir_vol(p) {
            return vol;
        }
        let special = self.special(p);
        match saisie.viser {
            Some(Ordre::Embarquer) => {
                return match special {
                    _ if let Some(n) = self.rembarque_sous(p) => Prevision::gauche(Geste::Rembarquer, Objet::Numero(n)),
                    Some((
                        g @ (Geste::Embarquer | Geste::Apponter | Geste::Entrer | Geste::Treuiller | Geste::Poster),
                        o,
                    )) => Prevision::gauche(g, o),
                    _ if let Some(pourquoi) = self.refus_a_bord(p) => Prevision::refus(pourquoi),
                    _ if self.terrain.batiment_sous(p).is_some() => {
                        Prevision::refus("On n'entre pas dans un bâtiment en feu, brûlé ou effondré")
                    }
                    _ => Prevision::refus(
                        "Choisissez un véhicule, un aéronef, un navire ou un train à l'arrêt, ou un bâtiment",
                    ),
                };
            }
            Some(Ordre::Approvisionner) => {
                return match special {
                    Some((Geste::Approvisionner, o)) => Prevision::gauche(Geste::Approvisionner, o),
                    _ => Prevision::refus("Choisir un chantier"),
                };
            }
            Some(_) => {
                return match special {
                    Some((g, o)) => Prevision::gauche(g, o),
                    None => Prevision { droit: false, ..self.aller(p) },
                };
            }
            None => {}
        }
        if saisie.choisir_lot
            && let Some(n) = self.depot_sous(p)
        {
            return Prevision::gauche(Geste::Puiser, Objet::Depot(n));
        }
        // Des unités à terre vers un navire au mouillage : elles rembarquent depuis une grève.
        if let Some(n) = self.rembarque_sous(p) {
            return Prevision::droit(Geste::Rembarquer, Objet::Numero(n));
        }
        // Un navire ou des engins vers un dépôt laissé sur une grève : ils en reprennent les stocks.
        if let Some((_, Consigne::Reprendre { depot, .. })) = self.reprise_sous(p) {
            return Prevision::droit(Geste::Reprendre, Objet::Depot(depot));
        }
        // Une navette commence d'un clic droit : des engins choisis vers un navire, ou d'un
        // navire choisi vers un engin.
        if let Some((_, objet)) = self.navette_sous(p) {
            return Prevision::droit(Geste::Vider, Objet::Numero(objet));
        }
        if let Some((g, o)) = special {
            return Prevision::droit(g, o);
        }
        if let Some(n) = selection::plus_proche(&self.cibles(), p, self.rayon) {
            return Prevision::gauche(Geste::Choisir, Objet::Numero(n));
        }
        // Rien de choisi : un clic sur un bâtiment ou une construction ouvre sa fiche.
        let edifice = || edifice::sous(self.state, self.terrain, self.oeil, p);
        if sel.selection.0.is_empty()
            && let Some(contour) = edifice().and_then(|e| edifice::contour(self.state, self.terrain, e))
        {
            return Prevision::gauche(Geste::Fiche, Objet::Contour(contour));
        }
        self.aller(p)
    }

    /// Y envoyer la sélection : par les tiles, par la haute mer, ou par les voies ferrées.
    fn aller(&self, p: Pos) -> Prevision {
        let (separes, trains) = (self.separes(p), self.trains_choisis());
        let mut ordres = self.droit(p);
        let base = |p| self.lieux.is_none_or(|l| l.entretient(self.state, p));
        let au_sol = crate::entretien::filtrer(&mut ordres, &self.aeronefs, base);
        if let Some(pourquoi) = au_sol.or(crate::coques::filtrer(&mut ordres, &self.navires))
            && ordres.iter().all(|(n, _)| n.is_empty())
        {
            return Prevision::refus(pourquoi);
        }
        if ordres.is_empty() {
            return match (separes.is_empty(), trains.is_empty()) {
                (false, _) => Prevision::refus(ENGIN_EN_HAUTE_MER),
                (true, false) => Prevision::refus(TRAIN_HORS_GARE),
                (true, true) => Prevision::RIEN,
            };
        }
        if ordres.iter().all(|(n, _)| *n == trains)
            && let Some(gare) = self.gare_sous(p)
        {
            return Prevision::droit(Geste::AllerEnGare, Objet::Sol(gare));
        }
        let geste = if separes.iter().any(|x| !x.1) { Geste::Traverser } else { Geste::Aller };
        Prevision::droit(geste, Objet::Sol(p))
    }

    /// Navette que commence un clic droit en `p` : (navire à vider, ce qu'on a désigné).
    pub fn navette_sous(&self, p: Pos) -> Option<(u32, u32)> {
        let c = self.state.catalogue.as_ref();
        if !commandement::navires::engins(&self.sel.selection, &self.navires, c).is_empty() {
            return self.a_vider(p).map(|n| (n, n));
        }
        let porteur = self.porteur()?;
        let engin = |n: &&NavireVue| commandement::navires::embarcation(c, n.genre);
        let engins: Vec<NavireVue> = self.state.navires.iter().filter(engin).copied().collect();
        let cibles = selection::cibles_navires(&engins, c, |n| self.ex.position(n));
        selection::plus_proche(&cibles, p, self.rayon).map(|n| (porteur, n))
    }

    /// L'ordre d'un clic droit en `p` sur un dépôt laissé sur une grève : des engins de débarquement le portent aux cales
    /// d'un navire (G-06).
    pub fn reprise_sous(&self, p: Pos) -> Option<(Vec<u32>, Consigne)> {
        let (sel, c) = (&self.sel.selection, self.state.catalogue.as_ref());
        let depot = self.depot_sous(p)?;
        self.state.depots.iter().find(|d| d.numero == depot).filter(|d| self.sur_une_greve(d))?;
        let (navire, engins) = commandement::navires::reprise(sel, &self.navires, c)?;
        Some((engins, Consigne::Reprendre { navire, depot }))
    }

    /// Des engins ou des hélicoptères viendront prendre à terre les unités choisies, pour le navire `n` (G-06).
    fn vient_les_chercher(&self, n: u32) -> bool {
        let (sel, c) = (&self.sel.selection, self.state.catalogue.as_ref());
        self.accostages.is_some_and(|a| a.envoie_les_prendre(n, sel, (&self.navires, &self.aeronefs), c))
    }

    /// Navire au mouillage sous `p` où rembarquent les unités à terre choisies, depuis une grève qui reste à désigner.
    pub fn rembarque_sous(&self, p: Pos) -> Option<u32> {
        self.bord_sous(p).map(|b| b.0).filter(|n| self.vient_les_chercher(*n))
    }

    /// De combien (m) un pont de la carte porte l'unité à terre `n`, en `p`.
    fn sur_un_pont(&self, n: u32, p: Pos) -> f32 {
        if self.terrain.tablier(p, None) <= 0.0 {
            return 0.0;
        }
        let unite = self.state.unites.iter().find(|u| u.numero == n);
        unite.map_or(0.0, |u| self.terrain.tablier(p, Some(cap_radians(u.cap))))
    }

    /// Tout ce qu'un clic peut choisir.
    pub fn cibles(&self) -> Vec<selection::Cible> {
        let c = self.state.catalogue.as_ref();
        let mut v = selection::cibles(&self.state.unites, &self.state.aeronefs, c);
        // Un aéronef sur un pont est au-dessus de la mer, un tireur sur sa tour ou un pont au-dessus du sol : on les vise là où le
        // rayon de l'œil qui passe par eux touche la mer, ou le sol.
        if let Some((oeil, z)) = self.oeil {
            let tours = crate::postes::Tours::de(self.state);
            for c in &mut v {
                let sur_le_pont = || self.state.aeronefs.iter().find(|a| a.numero == c.numero);
                let (h, z) = match sur_le_pont().filter(|_| c.priorite) {
                    Some(a) => (f32::from(a.hauteur) / 10.0, z),
                    None => (
                        tours.hauteur(c.pos) + self.sur_un_pont(c.numero, c.pos),
                        z - self.terrain.altitude(c.pos).unwrap_or(0.0),
                    ),
                };
                if h > 0.0 && z > h + 1.0 {
                    let d = oeil.vector_to(c.pos);
                    let t = h / (z - h);
                    c.pos = c.pos.offset([d[0] * t, d[1] * t]);
                }
            }
        }
        v.extend(selection::cibles_munitions(&self.state.munitions, |n| self.ex.position(n)));
        v.extend(selection::cibles_navires(&self.state.navires, c, |n| self.ex.position(n)));
        v.extend(crate::trains::cibles(&self.state.trains, self.ex));
        v
    }

    /// Choix possibles quand un ordre attend sa cible, les plus proches de `p` d'abord ; sinon, ce que les dépanneurs
    /// choisis peuvent aller chercher, et les épaves que des unités à pied peuvent remettre en route.
    pub fn possibles(&self, p: Pos) -> Vec<Objet> {
        let (s, sel, saisie) = (self.state, self.sel, self.saisie);
        let c = s.catalogue.as_ref();
        let mut v: Vec<(f32, Objet)> = Vec::new();
        let depots = |v: &mut Vec<(f32, Objet)>| {
            v.extend(s.depots.iter().filter(|d| !d.ferme).map(|d| (d.pos.distance(p), Objet::Depot(d.numero))));
        };
        let unites = |v: &mut Vec<(f32, Objet)>, fret: &[u32]| {
            v.extend(self.ravitaillables(fret).into_iter().map(|(n, q)| (q.distance(p), Objet::Numero(n))));
        };
        if saisie.lot.is_some() {
            depots(&mut v);
            unites(&mut v, &commandement::porteurs_fret(&sel.selection, &self.unites, &self.aeronefs, c));
        } else if saisie.ravitailler.is_some() {
            unites(&mut v, &commandement::vehicules_fret(&sel.selection, &self.unites, c));
        } else if saisie.transvaser {
            v.extend(self.receveurs().into_iter().map(|(n, q)| (q.distance(p), Objet::Numero(n))));
        } else if saisie.choisir_lot || saisie.viser == Some(Ordre::Decharger) {
            depots(&mut v);
        } else if saisie.transborder == Transbordement::Navire {
            let par_les_airs = self.par_les_airs();
            let pleins = s.navires.iter().filter(|n| {
                !commandement::navires::embarcation(c, n.genre)
                    && commandement::navires::a_debarquer(n)
                    && (!par_les_airs || commandement::navires::a_un_pont(c, n.genre))
            });
            v.extend(pleins.map(|n| (n.pos.distance(p), Objet::Numero(n.numero))));
        } else if saisie.viser == Some(Ordre::Embarquer) {
            let soldats = self.unites.iter().any(|u| u.vehicule.is_none() && self.choisi(u.numero));
            let vehicules = s.unites.iter().filter(|u| {
                soldats && u.vehicule.is_some() && u.drapeaux & U_EN_MARCHE == 0 && selection::a_des_places(c, u)
            });
            v.extend(vehicules.map(|u| (u.pos.distance(p), Objet::Numero(u.numero))));
            let roulants = self.vehicules_choisis();
            let monte = |a: &AeronefVue| {
                let prend = || roulants.iter().any(|u| crate::transport::monte(s, a, u).is_ok());
                soldats && selection::on_y_monte(c, a) || a.phase == PhaseVol::Pose && prend()
            };
            let poses = s.aeronefs.iter().filter(|a| !self.choisi(a.numero) && monte(a));
            v.extend(poses.map(|a| (a.pos.distance(p), Objet::Numero(a.numero))));
            if soldats {
                v.extend(crate::postes::en_vue(s, p).into_iter().map(|(d, contour)| (d, Objet::Contour(contour))));
            }
            let helicos = self.aeronefs.iter().any(|a| self.choisi(a.numero) && !selection::avion(c, a.genre));
            let ponts = s.navires.iter().filter(|n| helicos && selection::pont(c, n.genre));
            v.extend(ponts.map(|n| (n.pos.distance(p), Objet::Numero(n.numero))));
            // Navires à quai ou au mouillage avec des engins, trains en gare : soldats et véhicules y montent.
            let au_sol = self.unites.iter().any(|u| self.choisi(u.numero));
            let ouvert =
                |n: &u32| self.accostages.is_some_and(|a| a.refus(*n).is_none()) || self.vient_les_chercher(*n);
            let bords = s.navires.iter().map(|n| (n.numero, n.pos)).chain(s.trains.iter().map(|t| (t.numero, t.pos())));
            let bords = bords.filter(|(n, _)| au_sol && ouvert(n));
            v.extend(bords.map(|(n, q)| (q.distance(p), Objet::Numero(n))));
        } else if saisie.viser == Some(Ordre::Approvisionner) {
            let vues = crate::constructions::vues(s, p, 3_000.0);
            let a_livrer =
                |x: &&crate::constructions::Vue| matches!(x.ouvrage, Some(Ouvrage::Chantier | Ouvrage::Reparation));
            v.extend(vues.iter().filter(a_livrer).map(|x| (x.pos.distance(p), self.emprise(x))));
        } else {
            let pannes = crate::depannage::a_depanner(&sel.selection, &self.unites, c);
            v.extend(pannes.into_iter().map(|(u, _)| (u.pos.distance(p), Objet::Numero(u.numero))));
            if self.unites.iter().any(|u| u.vehicule.is_none() && self.choisi(u.numero)) {
                let epaves = crate::remises::en_vue(self.terrain, c, p);
                v.extend(epaves.map(|(d, contour)| (d, Objet::Contour(contour))));
            }
        }
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.truncate(POSSIBLES);
        v.into_iter().map(|x| x.1).collect()
    }
}

/// Traits de la surbrillance : pleins et larges.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct TraitsDesignes;
/// Traits des choix possibles : en pointillés.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct TraitsPossibles;

/// Largeurs et styles des traits, sur le calque `calque`.
pub fn regler_traits(gizmos: &mut GizmoConfigStore, calque: usize) {
    let calque = bevy::camera::visibility::RenderLayers::layer(calque);
    let d = gizmos.config_mut::<TraitsDesignes>().0;
    (d.line.width, d.render_layers) = (4.0, calque.clone());
    let p = gizmos.config_mut::<TraitsPossibles>().0;
    (p.line.width, p.line.style, p.render_layers) = (3.0, GizmoLineStyle::Dotted, calque);
}

/// Ce qu'il faut pour placer un objet dans le monde.
pub(crate) struct Scene<'a> {
    pub vue: &'a Vue,
    pub relief: Option<&'a Terrain>,
    pub state: &'a ClientState,
    pub ex: &'a Extrapolees,
    /// Tours de guet, si l'on voit le relief.
    pub tours: crate::postes::Tours,
}

/// Cerne `objet` ; `marge` : de combien on l'élargit (1 : au plus près).
fn cerner<G: GizmoConfigGroup>(g: &mut Gizmos<G>, s: &Scene, objet: &Objet, marge: f32, couleur: Color) {
    let (v, state) = (s.vue, s.state);
    let pt = |p: Pos| sol(v, s.relief, p);
    let au_moins = PIXELS * v.echelle;
    let mut cercle = |c: Vec3, r: f32| {
        g.circle(Isometry3d::from_translation(c), r.max(au_moins) * marge, couleur).resolution(32);
    };
    match objet {
        Objet::Numero(n) => {
            let ici = |p: Pos| pt(s.ex.position(*n).unwrap_or(p));
            let h = Vec3::Z * if s.relief.is_some() { s.ex.hauteur(*n).unwrap_or(0.0) } else { 0.0 };
            if let Some(u) = state.unites.iter().find(|u| u.numero == *n) {
                let cap = s.ex.cap(*n).unwrap_or(cap_radians(u.cap));
                let pont = s.relief.map_or(0.0, |t| t.tablier(s.ex.position(*n).unwrap_or(u.pos), Some(cap)));
                let en_haut = Vec3::Z * (s.tours.hauteur(u.pos) + pont);
                let vehicule = || selection::rayon_vehicule(state.catalogue.as_ref(), u.genre) * 1.7;
                cercle(ici(u.pos) + en_haut, if u.vehicule.is_some() { vehicule() } else { 1.3 });
            } else if let Some(a) = state.aeronefs.iter().find(|a| a.numero == *n) {
                cercle(ici(a.pos) + h, selection::rayon_aeronef(state.catalogue.as_ref(), a.genre) * 1.4);
            } else if let Some(x) = state.navires.iter().find(|x| x.numero == *n) {
                // La coque, un peu élargie.
                let t = state.catalogue.as_ref().and_then(|c| c.navires().get(usize::from(x.genre)));
                let (l, w) = t.map_or((10.0, 10.0), |t| (t.longueur / 2.0, t.largeur / 2.0));
                let demi = [l, w].map(|x| (x + 4.0).max(au_moins) * marge);
                let cap = s.ex.cap(*n).unwrap_or(cap_radians(x.cap));
                g.linestrip(crate::coques::trace(ici(x.pos) + Vec3::Z, cap, demi), couleur);
            } else if let Some(t) = state.trains.iter().find(|t| t.numero == *n) {
                let bouts = crate::trains::bouts(v, s.relief, s.ex, t);
                g.linestrip(crate::trains::contour(&bouts, au_moins.max(1.5) * marge), couleur);
            } else if let Some(m) = state.munitions.iter().find(|m| m.numero == *n) {
                cercle(ici(m.pos) + h, selection::RAYON_MUNITION / 2.0);
            } else if let Some(x) = state.positions.iter().find(|x| x.numero == *n) {
                // Au loin : son icône.
                cercle(ici(x.pos()), PIXELS * 2.0 * v.echelle);
            }
        }
        Objet::Depot(n) => {
            if let Some(d) = state.depots.iter().find(|d| d.numero == *n) {
                cercle(pt(d.pos), 7.0);
            }
        }
        Objet::Contour(points) => {
            let n = points.len().max(1) as f32;
            let bords: Vec<Vec3> = points.iter().map(|p| pt(*p) + Vec3::Z * 0.3).collect();
            let centre = bords.iter().sum::<Vec3>() / n;
            let large = |p: &Vec3| centre + (*p - centre) * marge;
            g.linestrip(bords.iter().chain(bords.first()).map(large), couleur);
        }
        Objet::Sol(p) => {
            // Quatre traits vers le point : « ici ».
            let (c, r) = (pt(*p), au_moins.max(1.0) * marge);
            for k in 0..4 {
                let a = std::f32::consts::FRAC_PI_4 + k as f32 * std::f32::consts::FRAC_PI_2;
                let d = Vec3::new(a.cos(), a.sin(), 0.0);
                g.line(c + d * r * 0.45, c + d * r, couleur);
            }
        }
        Objet::Zone(p, r) => cercle(pt(*p), *r),
        Objet::Icone(_) => {}
    }
}

/// Cerne le bâtiment ou la construction dont la fiche est ouverte (en couleur amie, sous la surbrillance).
pub(crate) fn cerner_fiche(s: &Scene, g: &mut Gizmos<TraitsDesignes>, contour: Vec<Pos>) {
    cerner(g, s, &Objet::Contour(contour), 1.0, crate::charte::AMI);
}

/// Dessine la surbrillance, les choix possibles et les éclats.
pub(crate) fn dessiner(
    s: &Scene,
    d: &Designation,
    eclats: &mut Eclats,
    maintenant: f32,
    designes: &mut Gizmos<TraitsDesignes>,
    possibles: &mut Gizmos<TraitsPossibles>,
) {
    let vise = d.prevision.objet.as_ref();
    for o in d.possibles.iter().filter(|o| Some(*o) != vise) {
        cerner(possibles, s, o, 1.0, alerte());
    }
    // « Y aller » ne cerne rien : le curseur suffit, et le sol n'est pas un choix parmi d'autres.
    if let Some(o) = vise.filter(|_| d.prevision.geste != Geste::Aller) {
        cerner(designes, s, o, 1.0, PAPIER);
    }
    eclats.0.retain(|(_, t)| maintenant - t < ECLAT);
    for (o, t) in &eclats.0 {
        let (marge, alpha) = eclat((maintenant - t) / ECLAT, crate::accessibilite::epilepsie());
        cerner(designes, s, o, marge, PAPIER.with_alpha(alpha));
    }
}

/// Un éclat à la part `t` (0 à 1) de sa durée : (marge, opacité). Une seule onde douce ; en
/// mode `calme` (épilepsie), il s'efface sans bouger et part moins vif.
fn eclat(t: f32, calme: bool) -> (f32, f32) {
    let t = t.clamp(0.0, 1.0);
    let sortie = 1.0 - (1.0 - t) * (1.0 - t);
    if calme { (1.0, 0.6 * (1.0 - t)) } else { (1.0 + 0.6 * sortie, (1.0 - t) * (1.0 - t * 0.3)) }
}

/// Nom de l'ordre à côté du curseur.
#[derive(Component)]
pub struct Bulle;

/// Crée la bulle du curseur et l'anneau des icônes.
pub fn poser_noeuds(mut commands: Commands) {
    use crate::charte::{PANNEAU, Style, TRAIT_CLAIR};
    commands.spawn((
        Bulle,
        Element::Bulles,
        Node {
            position_type: PositionType::Absolute,
            padding: UiRect::axes(px(6), px(1)),
            border: UiRect::all(px(1)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(PANNEAU),
        BorderColor::all(TRAIT_CLAIR),
        GlobalZIndex(50),
        children![(Text::new(""), Style::Texte(17.0), TextColor(PAPIER))],
    ));
    commands.spawn((
        AnneauIcone,
        Element::Icones,
        Node {
            position_type: PositionType::Absolute,
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(6)),
            display: Display::None,
            ..default()
        },
        BorderColor::all(PAPIER),
        GlobalZIndex(-1),
    ));
}

/// Cerne l'icône sous le curseur, ou celle qu'on vient de choisir.
pub fn cerner_icone(
    d: Res<Designation>,
    eclats: Res<Eclats>,
    temps: Res<Time>,
    mut anneau: Query<(&mut Node, &mut BorderColor), With<AnneauIcone>>,
) {
    let Ok((mut n, mut bord)) = anneau.single_mut() else { return };
    let maintenant = temps.elapsed_secs();
    let recent = eclats.0.iter().rev().find_map(|(o, t)| match o {
        Objet::Icone(c) if maintenant - t < ECLAT => {
            let (marge, alpha) = eclat((maintenant - t) / ECLAT, crate::accessibilite::epilepsie());
            Some((*c, marge, alpha))
        }
        _ => None,
    });
    let place = recent.or(match d.prevision.objet {
        Some(Objet::Icone(c)) => Some((c, 1.0, 1.0)),
        _ => None,
    });
    let Some((c, marge, alpha)) = place else {
        crate::charte::cacher(&mut n);
        return;
    };
    let k = crate::accessibilite::echelle_de(Element::Icones);
    let cote = Vec2::new(crate::positions::LARGEUR + 10.0, crate::positions::HAUTEUR + 10.0) * marge;
    crate::charte::placer(&mut n, c / k - cote / 2.0);
    if (n.width, n.height) != (px(cote.x), px(cote.y)) {
        (n.width, n.height) = (px(cote.x), px(cote.y));
    }
    bord.set_if_neq(BorderColor::all(PAPIER.with_alpha(alpha)));
}

/// Texte de la bulle : l'ordre, le bouton quand c'est le droit, et l'état de ce qu'on remettrait en route.
pub fn texte_bulle(p: &Prevision) -> Option<(String, bool)> {
    let nom = p.geste.nom()?;
    let refus = matches!(p.geste, Geste::Refus(_));
    let mut texte = if p.droit { format!("Clic droit : {}", minuscule(nom)) } else { nom.to_owned() };
    if let Geste::RemettreEnRoute(etat) = p.geste {
        texte = format!("{texte} · {}", etat.texte());
    }
    Some((texte, refus))
}

/// Suit le curseur et dit ce que fera le clic.
pub fn suivre_curseur(
    d: Res<Designation>,
    fenetres: Query<&Window>,
    mut bulle: Query<(&mut Node, &Children), With<Bulle>>,
    mut textes: Query<(&mut Text, &mut TextColor)>,
) {
    let Ok((mut n, enfants)) = bulle.single_mut() else { return };
    let curseur = fenetres.single().ok().and_then(|f| f.cursor_position());
    let Some(((texte, refus), c)) = texte_bulle(&d.prevision).zip(curseur) else {
        crate::charte::cacher(&mut n);
        return;
    };
    let k = crate::accessibilite::echelle_de(Element::Bulles);
    crate::charte::placer(&mut n, c / k + Vec2::new(24.0, 26.0));
    if let Some((mut t, mut couleur)) = enfants.first().and_then(|e| textes.get_mut(*e).ok()) {
        if t.0 != texte {
            t.0 = texte;
        }
        let voulue = if refus { KO } else { PAPIER };
        if couleur.0 != voulue {
            couleur.0 = voulue;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, avec_cales, avec_heliportage, avec_navires, n, u};
    use beta1_common::protocol::{Attelage, ConteneurVue, EtatVehicule, PositionVue};

    /// Trois soldats (1 à 3), un VBCI à l'arrêt (4), un camion (5), deux navires (10 : engin,
    /// 11 : ferry plein) et un dépôt (0).
    fn monde() -> ClientState {
        let vehicule = Some(EtatVehicule {
            carburant: 255,
            passagers: 0,
            perte: 0,
            attelage: Attelage::Libre,
            sans_conducteur: false,
        });
        let mut vbci = u(4, 4, [50.0, 0.0]);
        vbci.vehicule = vehicule;
        let mut camion = u(5, 5, [80.0, 0.0]);
        camion.vehicule = vehicule;
        ClientState {
            catalogue: Some(avec_navires()),
            unites: vec![u(1, 1, [0.0, 0.0]), u(2, 1, [5.0, 0.0]), u(3, 1, [10.0, 0.0]), vbci, camion],
            navires: vec![n(10, 0, -400.0), beta1_common::protocol::NavireVue { unites: 40, ..n(11, 1, -700.0) }],
            depots: vec![DepotVue {
                numero: 0,
                pos: BREST.offset([0.0, 200.0]),
                rayon: 40.0,
                stocks: vec![(0, 500.0)],
                emballes: vec![],
                conteneurs: vec![],
                mairie: false,
                ferme: false,
                navire: None,
                fosse: None,
                ruine: None,
            }],
            ..ClientState::default()
        }
    }

    /// Geste prévu en (x, y) avec cette sélection, et son bouton.
    fn geste(s: &ClientState, (sel, saisie): (&SelectionRes, &SaisieOrdre), x: f32, y: f32) -> (Geste, bool) {
        let (ex, terrain) = (Extrapolees::default(), Terrain::default());
        let p = Contexte::new(s, sel, saisie, &ex, &terrain, 1.5).prevoir(BREST.offset([x, y]));
        (p.geste, p.droit)
    }

    fn choisies(n: &[u32]) -> SelectionRes {
        SelectionRes { selection: crate::selection::Selection(n.iter().copied().collect()), ..default() }
    }

    /// Une formation encore à bord d'un navire (G-06) se commande : son ordre l'attend à terre. Quelques-uns de ses
    /// hommes, non.
    #[test]
    fn une_formation_a_bord_recoit_un_ordre_entiere() {
        use beta1_common::protocol::{CONSIGNE_TENIR, FormationVue, Plages};
        let mut s = monde();
        s.organigramme.recevoir(vec![FormationVue {
            numero: 7,
            modele: None,
            echelon: beta1_common::catalogue::Echelon::Section,
            parent: None,
            ordinal: 1,
            regiment: None,
            membres: Plages(vec![(100, 103)]),
            consigne: CONSIGNE_TENIR,
            but: None,
            propre: false,
            dissoute: false,
            navire: Some(11),
        }]);
        let but = BREST.offset([0.0, 60.0]);
        let ordres = |n: &[u32]| {
            let (sel, saisie, ex, terrain) =
                (choisies(n), SaisieOrdre::default(), Extrapolees::default(), Terrain::default());
            Contexte::new(&s, &sel, &saisie, &ex, &terrain, 1.5).droit(but)
        };
        assert_eq!(ordres(&[100, 101, 102]), [(vec![100, 101, 102], Consigne::Rejoindre { but })]);
        assert_eq!(ordres(&[100, 101]), []);
        let rien = SaisieOrdre::default();
        assert_eq!(geste(&s, (&choisies(&[100, 101, 102]), &rien), 0.0, 60.0), (Geste::Aller, true));
        assert_eq!(s.embarquees(&choisies(&[1, 100, 102]).selection.0), [(11, vec![100, 102])].into());
    }

    #[test]
    fn une_lance_va_eteindre_ce_qui_brule_sous_le_clic() {
        use beta1_common::protocol::{FeuTile, Plages};
        let mut s = ClientState { catalogue: Some(crate::pompiers::tests::catalogue()), ..monde() };
        let feu = BREST.offset([30.0, 30.0]).normalized();
        let en_feu = Plages::depuis([crate::feux::case(feu.local)]);
        s.feux.insert(feu.tile, FeuTile { en_feu, ..crate::state::sans_feu(feu.tile) });
        let rien = SaisieOrdre::default();
        // Le camion a une lance, les soldats non.
        assert_eq!(geste(&s, (&choisies(&[5]), &rien), 30.0, 30.0), (Geste::Eteindre, true));
        assert_eq!(geste(&s, (&choisies(&[1, 5]), &rien), 30.0, 30.0), (Geste::Eteindre, true));
        assert_eq!(geste(&s, (&choisies(&[1]), &rien), 30.0, 30.0), (Geste::Aller, true));
        assert_eq!(geste(&s, (&choisies(&[5]), &rien), 30.0, 70.0), (Geste::Aller, true));
    }

    #[test]
    fn le_prochain_clic_selon_ce_qu_on_a_choisi() {
        let s = monde();
        let rien = SaisieOrdre::default();
        // Rien de choisi : on choisit, ou rien.
        assert_eq!(geste(&s, (&choisies(&[]), &rien), 0.0, 0.0), (Geste::Choisir, false));
        assert_eq!(geste(&s, (&choisies(&[]), &rien), 30.0, 30.0), (Geste::Rien, false));
        // Des soldats : y aller, embarquer dans le VBCI (à places), choisir le camion (sans).
        let soldats = choisies(&[1, 2, 3]);
        assert_eq!(geste(&s, (&soldats, &rien), 30.0, 30.0), (Geste::Aller, true));
        assert_eq!(geste(&s, (&soldats, &rien), 50.0, 1.0), (Geste::Embarquer, true));
        assert_eq!(geste(&s, (&soldats, &rien), 80.0, 0.0), (Geste::Choisir, false));
        // Un engin choisi, sur le ferry ; le ferry choisi, sur l'engin : la même navette.
        assert_eq!(geste(&s, (&choisies(&[10]), &rien), -700.0, 0.0), (Geste::Vider, true));
        assert_eq!(geste(&s, (&choisies(&[11]), &rien), -400.0, 0.0), (Geste::Vider, true));
    }

    #[test]
    fn un_navire_va_sur_un_autre_territoire_par_la_haute_mer() {
        use beta1_common::catalogue::{Catalogue, LienMer, Oceans, Passage, Porte};
        use beta1_common::geodesie::Geo;
        let passage = |id: &str, lat, lon, zone| Passage {
            id: id.into(),
            geo: Geo { lat, lon },
            porte: Some(Porte { zone, bassin: 0 }),
        };
        let passages = vec![passage("antilles", 16.7, -60.4, 1), passage("iroise", 48.35, -5.9, 0)];
        let mut c = avec_navires().contenu().clone();
        c.oceans = Oceans::new(passages, vec![LienMer { entre: [0, 1], vitesse: None }]);
        let mut s = ClientState { catalogue: Catalogue::new(c).ok(), ..monde() };
        let antilles = beta1_common::geodesie::dans_zone(1, Geo { lat: 14.6, lon: -61.1 }).unwrap();
        let (saisie, ex, terrain) = (SaisieOrdre::default(), Extrapolees::default(), Terrain::default());
        let clic = |s: &ClientState, n: &[u32], p: Pos| {
            let sel = choisies(n);
            let ctx = Contexte::new(s, &sel, &saisie, &ex, &terrain, 1.5);
            (ctx.prevoir(p).geste, ctx.droit(p).into_iter().map(|o| o.0).collect::<Vec<_>>())
        };
        // Le ferry traverse ; l'engin de débarquement n'y va pas, seul ou avec lui.
        assert_eq!(clic(&s, &[11], antilles), (Geste::Traverser, vec![vec![11]]));
        assert_eq!(clic(&s, &[10], antilles), (Geste::Refus(ENGIN_EN_HAUTE_MER), vec![]));
        assert_eq!(clic(&s, &[10, 11], antilles), (Geste::Traverser, vec![vec![11]]));
        assert_eq!(clic(&s, &[11], BREST.offset([0.0, 9_000.0])).0, Geste::Aller);
        // Au large, le ferry n'est plus dans aucune tile : il reçoit encore ses ordres.
        s.navires.clear();
        s.haute_mer.recevoir(0, vec![crate::haute_mer::tests::traversee(11, true)]);
        assert_eq!(clic(&s, &[11], antilles), (Geste::Traverser, vec![vec![11]]));
    }

    #[test]
    fn on_securise_la_commune_du_clic() {
        let mut s = monde();
        // Une unité et un hélicoptère, vus de loin seulement.
        s.positions = vec![PositionVue::new(7, 1, Sorte::Unite, BREST), PositionVue::new(8, 0, Sorte::Aeronef, BREST)];
        let saisie = SaisieOrdre { viser: Some(Ordre::Securiser), ..default() };
        let sel = choisies(&[3, 1, 7, 8, 10]);
        // Le relief n'est pas encore là : le serveur jugera du point. Ni détour par ce qu'il y a sous le clic.
        assert_eq!(geste(&s, (&sel, &saisie), 50.0, 1.0), (Geste::Securiser, false));
        let (ex, terrain) = (Extrapolees::default(), Terrain::default());
        assert_eq!(Contexte::new(&s, &sel, &saisie, &ex, &terrain, 1.5).au_sol(), [1, 3, 7]);
    }

    #[test]
    fn un_train_ne_va_que_de_gare_en_gare() {
        let gare = BREST.offset([3_000.0, 0.0]);
        let x = avec_navires().contenu().clone();
        let (c, lieux) = crate::carte_lieux::tests::avec_gare(x, gare, BREST.offset([0.0, 5_000.0]));
        let train = crate::trains::tests::train(20);
        let s = ClientState { catalogue: Some(c), trains: vec![train], ..monde() };
        let (saisie, ex, terrain) = (SaisieOrdre::default(), Extrapolees::default(), Terrain::default());
        let clic = |n: &[u32], p: Pos| {
            let sel = choisies(n);
            let mut ctx = Contexte::new(&s, &sel, &saisie, &ex, &terrain, 1.5);
            ctx.lieux = Some(&lieux);
            (ctx.prevoir(p).geste, ctx.droit(p))
        };
        // Près de la gare, il y va, à elle ; ailleurs, le jeu dit pourquoi il n'y va pas.
        let (geste, ordres) = clic(&[20], gare.offset([100.0, 0.0]));
        assert_eq!((geste, ordres), (Geste::AllerEnGare, vec![(vec![20], Consigne::Rejoindre { but: gare })]));
        assert_eq!(clic(&[20], BREST.offset([1_500.0, 0.0])), (Geste::Refus(TRAIN_HORS_GARE), vec![]));
        // Un soldat choisi avec lui y va, lui, à pied.
        let (geste, ordres) = clic(&[1, 20], BREST.offset([1_500.0, 0.0]));
        assert_eq!((geste, ordres.into_iter().map(|o| o.0).collect::<Vec<_>>()), (Geste::Aller, vec![vec![1]]));
    }

    /// Clic droit d'un navire, ou d'un engin, sur un dépôt laissé sur une grève (G-06).
    #[test]
    fn on_reprend_les_stocks_d_une_greve() {
        let mut s = monde();
        s.catalogue = Some(avec_cales());
        let (ex, terrain, rien) = (Extrapolees::default(), Terrain::default(), SaisieOrdre::default());
        let depot = BREST.offset([0.0, 200.0]);
        let clic = |s: &ClientState, n: &[u32]| {
            let sel = choisies(n);
            let ctx = Contexte::new(s, &sel, &rien, &ex, &terrain, 1.5);
            (ctx.prevoir(depot).geste, ctx.reprise_sous(depot))
        };
        let reprise = Some((vec![10], Consigne::Reprendre { navire: 11, depot: 0 }));
        assert_eq!(clic(&s, &[11]), (Geste::Reprendre, reprise.clone()), "le ferry envoie son engin");
        assert_eq!(clic(&s, &[10]), (Geste::Reprendre, reprise), "l'engin sert le ferry");
        // Avec des soldats, on y va ; le dépôt d'une mairie, ou qui n'a que des conteneurs, reste où il est.
        assert_eq!(clic(&s, &[1, 11]).1, None);
        s.depots[0].mairie = true;
        assert_eq!(clic(&s, &[11]).1, None);
        s.depots[0].mairie = false;
        let contenu = std::mem::take(&mut s.depots[0].stocks);
        s.depots[0].conteneurs = vec![ConteneurVue { nombre: 1, contenu }];
        assert_eq!(clic(&s, &[11]).1, None);
    }

    #[test]
    fn on_monte_a_bord_d_un_navire_a_quai() {
        let s = monde();
        let (ex, terrain) = (Extrapolees::default(), Terrain::default());
        let embarquer = SaisieOrdre { viser: Some(Ordre::Embarquer), ..default() };
        let rien = SaisieOrdre::default();
        let clic = |navires: &Accostages, n: &[u32], saisie: &SaisieOrdre| {
            let sel = choisies(n);
            let mut ctx = Contexte::new(&s, &sel, saisie, &ex, &terrain, 1.5);
            ctx.accostages = Some(navires);
            let ferry = BREST.offset([-700.0, 0.0]);
            (ctx.prevoir(ferry).geste, ctx.droit(ferry), ctx.possibles(BREST))
        };
        // Le ferry à quai : soldats et camion y montent, d'un clic droit ou par le bouton.
        let a_quai = crate::accostages::tests::a_quai(11);
        let monter = |n: &[u32]| vec![(n.to_vec(), Consigne::Embarquer { vehicule: 11 })];
        let (geste, ordres, _) = clic(&a_quai, &[1, 5], &rien);
        assert_eq!((geste, ordres), (Geste::Embarquer, monter(&[1, 5])));
        let (geste, ordres, possibles) = clic(&a_quai, &[5], &embarquer);
        assert_eq!((geste, ordres, possibles), (Geste::Embarquer, monter(&[5]), vec![Objet::Numero(11)]));
        // Ailleurs, personne n'y monte ni ne va dans l'eau, et le jeu dit pourquoi.
        let en_mer = Accostages::default();
        let (geste, ordres, possibles) = clic(&en_mer, &[5], &embarquer);
        assert!(matches!(geste, Geste::Refus(_)) && ordres.is_empty() && possibles.is_empty());
        assert!(clic(&en_mer, &[1, 5], &rien).1.is_empty());
        // Un navire choisi avec eux garde son ordre.
        let (_, ordres, _) = clic(&en_mer, &[5, 10], &rien);
        assert_eq!(ordres.into_iter().map(|o| o.0).collect::<Vec<_>>(), [[10]]);
        // Au mouillage, un engin libre près de lui : ils rembarquent depuis une grève, d'un clic droit ou par le bouton.
        let au_large = crate::accostages::tests::au_large(11);
        assert_eq!(clic(&au_large, &[1, 5], &rien).0, Geste::Rembarquer);
        let (geste, _, possibles) = clic(&au_large, &[5], &embarquer);
        assert_eq!((geste, possibles), (Geste::Rembarquer, vec![Objet::Numero(11)]));
        // La grève : n'importe où à terre.
        let greve = SaisieOrdre { transborder: Transbordement::Greve(11), ..default() };
        assert_eq!(super::tests::geste(&s, (&choisies(&[1, 5]), &greve), 0.0, 0.0), (Geste::Attendre, false));
        // Un hélicoptère choisi avec eux va les prendre, vers un pont d'envol.
        let mut airs = monde();
        airs.navires.retain(|x| x.numero != 10);
        airs.aeronefs = vec![crate::selection::tests::nh90(20, [30.0, 0.0], PhaseVol::Pose)];
        let rembarque = |s: &ClientState, viser| {
            let (sel, saisie) = (choisies(&[1, 20]), SaisieOrdre { viser, ..default() });
            let mut ctx = Contexte::new(s, &sel, &saisie, &ex, &terrain, 1.5);
            ctx.accostages = Some(&au_large);
            ctx.prevoir(BREST.offset([-700.0, 0.0])).geste == Geste::Rembarquer
        };
        for (pont, viser) in [(true, None), (true, Some(Ordre::Embarquer)), (false, None)] {
            airs.catalogue = Some(avec_heliportage(pont));
            assert_eq!(rembarque(&airs, viser), pont, "{viser:?}");
        }
        // Sans engin, personne ne vient : le jeu dit d'aller au port.
        let mut seul = monde();
        seul.navires.retain(|x| x.numero != 10);
        let sel = choisies(&[1]);
        let mut ctx = Contexte::new(&seul, &sel, &rien, &ex, &terrain, 1.5);
        ctx.accostages = Some(&au_large);
        assert!(matches!(ctx.prevoir(BREST.offset([-700.0, 0.0])).geste, Geste::Refus(_) | Geste::Choisir));
    }

    #[test]
    fn un_ordre_qui_attend_sa_cible() {
        let s = monde();
        let possibles = |(sel, saisie): (&SelectionRes, &SaisieOrdre)| {
            let (ex, terrain) = (Extrapolees::default(), Terrain::default());
            Contexte::new(&s, sel, saisie, &ex, &terrain, 1.5).possibles(BREST)
        };
        let soldats = choisies(&[1, 2, 3]);
        assert!(possibles((&soldats, &SaisieOrdre::default())).is_empty(), "aucun ordre n'attend");
        // Embarquer : le VBCI seul ; ailleurs, le curseur le refuse au lieu d'y envoyer les soldats.
        let embarquer = (&soldats, &SaisieOrdre { viser: Some(Ordre::Embarquer), ..default() });
        assert_eq!(possibles(embarquer), vec![Objet::Numero(4)]);
        assert_eq!(geste(&s, embarquer, 50.0, 0.0), (Geste::Embarquer, false));
        assert!(matches!(geste(&s, embarquer, 30.0, 30.0), (Geste::Refus(_), false)));
        // Navette : le ferry plein, pas l'engin ; puis la grève, n'importe où.
        let engin = choisies(&[10]);
        let navette = (&engin, &SaisieOrdre { transborder: Transbordement::Navire, ..default() });
        assert_eq!(possibles(navette), vec![Objet::Numero(11)]);
        assert_eq!(geste(&s, navette, -700.0, 0.0), (Geste::Vider, false));
        assert!(matches!(geste(&s, navette, 0.0, 0.0), (Geste::Refus(_), false)));
        let greve = (&engin, &SaisieOrdre { transborder: Transbordement::Plage(11), ..default() });
        assert_eq!(geste(&s, greve, 0.0, 0.0), (Geste::Debarquer, false));
        // Des hélicoptères : un navire à pont d'envol seulement.
        let mut s = monde();
        s.aeronefs = vec![crate::selection::tests::nh90(20, [100.0, 0.0], PhaseVol::Pose)];
        s.catalogue = Some(avec_heliportage(true));
        let helico = choisies(&[20]);
        let vider = SaisieOrdre { transborder: Transbordement::Navire, ..default() };
        assert_eq!(geste(&s, (&helico, &vider), -700.0, 0.0), (Geste::Vider, false));
        s.catalogue = Some(avec_heliportage(false));
        assert!(matches!(geste(&s, (&helico, &vider), -700.0, 0.0), (Geste::Refus(_), false)));
        // Charger : liste ouverte, les dépôts ; lot choisi, dépôts et unités sauf le camion lui-même.
        let camion = choisies(&[5]);
        let liste = (&camion, &SaisieOrdre { choisir_lot: true, ..default() });
        assert_eq!(possibles(liste), vec![Objet::Depot(0)]);
        assert_eq!(geste(&s, liste, 3.0, 200.0), (Geste::Puiser, false));
        let lot = (&camion, &SaisieOrdre { lot: Some((0, 0, 0.0)), ..default() });
        assert_eq!(possibles(lot).len(), 5);
        assert!(!possibles(lot).contains(&Objet::Numero(5)));
        assert_eq!(geste(&s, lot, 30.0, 30.0), (Geste::Livrer, false));
        // Transvaser : un autre véhicule à fret seulement ; ici, il n'y en a pas.
        let transvaser = (&camion, &SaisieOrdre { transvaser: true, ..default() });
        assert!(possibles(transvaser).is_empty());
        assert!(matches!(geste(&s, transvaser, 80.0, 0.0), (Geste::Refus(_), false)));
        let vbci = (&choisies(&[4]), &SaisieOrdre { transvaser: true, ..default() });
        assert_eq!(geste(&s, vbci, 80.0, 0.0), (Geste::Transvaser, false));
    }

    #[test]
    fn le_curseur_dit_ce_que_fera_l_outil_demonter() {
        use crate::constructions::tests::ICI;
        let s = crate::constructions::demontage::tests::monde();
        let geste = |x: f32| demontage(&s, Some(ICI.offset([x, 0.0])), false).geste;
        assert_eq!(geste(0.0), Geste::Demonter);
        assert_eq!(geste(5.0), Geste::Garder, "à démonter : on y renonce");
        assert!(matches!(geste(20.0), Geste::Refus(_)));
        assert!(matches!(demontage(&s, None, false).geste, Geste::Refus(_)), "hors du sol");
    }

    #[test]
    fn un_eclat_est_une_seule_onde_douce() {
        for calme in [false, true] {
            let v: Vec<(f32, f32)> = (0..=20).map(|k| eclat(k as f32 / 20.0, calme)).collect();
            // L'opacité ne fait que baisser, jusqu'à rien ; il ne se resserre jamais.
            assert!(v.windows(2).all(|x| x[1].1 < x[0].1 && x[1].0 >= x[0].0), "{v:?}");
            assert_eq!(v[20].1, 0.0);
        }
        assert!((0..=20).all(|k| eclat(k as f32 / 20.0, true).0 == 1.0), "immobile en mode épilepsie");
    }

    #[test]
    fn un_second_clic_relance_le_meme_eclat() {
        let mut e = Eclats::default();
        for k in 0..10 {
            e.eclairer(Objet::Numero(7), 0.1 * k as f32);
        }
        assert_eq!(e.0.len(), 1);
        for n in 0..20 {
            e.eclairer(Objet::Numero(n), 1.0);
        }
        assert_eq!(e.0.len(), ECLATS);
    }

    #[test]
    fn la_bulle_dit_le_bouton_et_l_ordre() {
        let p = Prevision::droit(Geste::Embarquer, Objet::Numero(3));
        assert_eq!(texte_bulle(&p), Some(("Clic droit : embarquer".to_owned(), false)));
        let p = Prevision::gauche(Geste::Livrer, Objet::Depot(3));
        assert_eq!(texte_bulle(&p), Some(("Livrer ici".to_owned(), false)));
        assert_eq!(
            texte_bulle(&Prevision::refus("Choisir un chantier")),
            Some(("Choisir un chantier".to_owned(), true))
        );
        // Choisir et y aller : le curseur suffit.
        assert_eq!(texte_bulle(&Prevision::gauche(Geste::Choisir, Objet::Numero(3))), None);
        assert_eq!(texte_bulle(&Prevision::RIEN), None);
    }
}
