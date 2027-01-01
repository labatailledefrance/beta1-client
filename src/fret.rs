//! Fret des navires et des trains (D-03, G-03), en logique pure : ce qu'ils ont dans leurs cales ou sur leurs wagons,
//! où en est leur liaison d'un port ou d'une gare à l'autre, et l'ordre qu'on leur prépare.
//!
//! Le serveur dit ce que porte chacun, où qu'il soit, haute mer comprise. Il ne dit les stocks d'un dépôt
//! qu'à qui le regarde : d'un port lointain, on ne connaît que ce que ses arrivages lui apportent.

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::catalogue::{Cargaison, Catalogue, Escale, IdRessource, TypeLieu, TypeNavire, UniteCompte};
use beta1_common::geo::Pos;
use beta1_common::protocol::{CaleVue, Consigne, DepotVue, EtatFret, Liaison, LiaisonVue, MAX_LOTS, Port};

use crate::cargaison::Contenu;
use crate::nombres::{milliers, quantite};
use crate::state::ClientState;
use crate::territoires::NOMS;
use crate::textes::Textes;

/// Cales et liaisons des navires, wagons et liaisons des trains, par numéro, d'après le serveur ; un absent n'a ni fret
/// à bord, ni liaison.
pub type Cales = BTreeMap<u32, CaleVue>;

/// Ressources nommées dans le panneau ; les autres sont comptées.
const NOMMEES: usize = 4;

/// Un port tenu, où un navire peut faire escale ; ou une gare tenue, où un train s'arrête.
#[derive(Debug, Clone, PartialEq)]
pub struct Quai {
    pub port: Port,
    pub nom: String,
    /// Son débit et ses quais, ou ceux d'une gare.
    pub escale: Option<Escale>,
    /// Où il est.
    pub pos: Pos,
    /// Tenu d'office par ses habitants : un port d'outre-mer.
    pub d_office: bool,
    /// Ce qu'on peut y charger, par ressource ; `None` : il en reçoit, on n'en voit pas le stock d'ici.
    pub stocks: BTreeMap<u16, Option<Stock>>,
}

/// Ce qu'un port a d'une ressource : les citernes d'un pétrolier ne prennent que le vrac.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stock {
    pub vrac: f32,
    /// En caisses, sur palettes, ou dans les conteneurs que lèvent ses grues.
    pub emballe: f32,
}

impl Quai {
    /// Le port `port`, de type `genre`, en `pos` ; `depots` : ceux qu'on voit.
    pub fn new(
        (port, nom, pos): (Port, &str, Pos),
        genre: &TypeLieu,
        d_office: bool,
        depots: &[DepotVue],
        corps: Option<u16>,
    ) -> Quai {
        let recus = genre.arrivages.iter().filter(|_| d_office).flat_map(|a| &a.stocks);
        let mut stocks: BTreeMap<u16, Option<Stock>> = recus.map(|x| (x.0.0, None)).collect();
        let mut ajouter = |r: u16, vrac: f32, emballe: f32| {
            if vrac + emballe > 0.0 && Some(r) != corps {
                let x = stocks.entry(r).or_default().get_or_insert_default();
                *x = Stock { vrac: x.vrac + vrac, emballe: x.emballe + emballe };
            }
        };
        let grue = genre.escale.is_some_and(|e| e.levage > 0.0);
        let ici = |d: &&DepotVue| !d.ferme && d.navire.is_none() && d.pos.distance(pos) <= d.rayon.max(genre.rayon);
        for d in depots.iter().filter(ici) {
            for &(r, q) in &d.stocks {
                let emballe = d.emballes.iter().find(|e| e.ressource == r).map_or(0.0, |e| e.caisses + e.palettes);
                ajouter(r, (q - emballe).max(0.0), emballe.min(q));
            }
            for k in d.conteneurs.iter().filter(|_| grue) {
                k.contenu.iter().for_each(|&(r, q)| ajouter(r, 0.0, k.nombre as f32 * q));
            }
        }
        Quai { port, nom: nom.to_owned(), escale: genre.escale, pos, d_office, stocks }
    }

    /// Il n'a pas de quoi lever un conteneur.
    fn sans_grue(&self) -> bool {
        self.escale.is_some_and(|e| e.levage <= 0.0)
    }

    /// Une gare.
    pub fn rail(&self) -> bool {
        self.escale.is_some_and(|e| e.rail)
    }

    /// Zone de projection : son territoire.
    fn zone(&self) -> u8 {
        self.pos.tile.zone()
    }

    /// Son territoire.
    fn territoire(&self) -> &'static str {
        NOMS.get(usize::from(self.zone())).copied().unwrap_or_default()
    }
}

/// Navires choisis qui ont des cales à eux : ni un engin de débarquement, ni un navire sans fret ; s'il n'y en a aucun,
/// les trains de fret choisis. Un même ordre ne va pas des uns aux autres : ils n'ont pas les mêmes quais.
pub fn cargos(s: &ClientState, choisis: &BTreeSet<u32>) -> Vec<u32> {
    let Some(c) = &s.catalogue else { return Vec::new() };
    let portent = choisis.iter().copied().filter(|n| charge(s, c, *n).is_some());
    let (trains, navires): (Vec<u32>, Vec<u32>) = portent.partition(|n| sur_rail(s, *n));
    if navires.is_empty() { trains } else { navires }
}

/// Types des navires parmi `numeros`.
pub fn types<'a>(s: &ClientState, c: &'a Catalogue, numeros: &[u32]) -> Vec<&'a TypeNavire> {
    numeros.iter().filter_map(|n| c.navires().get(usize::from(s.genre_navire(*n)?))).collect()
}

/// `numero` est un train.
pub fn sur_rail(s: &ClientState, numero: u32) -> bool {
    s.genre_train(numero).is_some()
}

/// Ce que portent au plus les cales du navire `numero` ou les wagons du train `numero` (kg), en vue, au loin sur la
/// carte ou en haute mer ; `None` : il n'en a pas.
fn charge(s: &ClientState, c: &Catalogue, numero: u32) -> Option<f32> {
    if let Some(g) = s.genre_train(numero) {
        return c.trains().get(usize::from(g)).map(|t| t.charge).filter(|x| *x > 0.0);
    }
    let t = c.navires().get(usize::from(s.genre_navire(numero)?)).filter(|t| !t.embarcation && t.charge > 0.0)?;
    Some(t.charge)
}

/// Les cales des navires choisis, ou les wagons des trains choisis, pour leur panneau.
#[derive(Debug, Clone, PartialEq)]
pub struct Etat {
    /// « Cales : 1 254 t sur 7 000 t » ; « Wagons : … ».
    pub cales: String,
    /// Ce qu'il y a de plus lourd à bord, en mots ; vide : rien.
    pub contenu: String,
    /// La liaison d'un navire ou d'un train choisi seul.
    liaison: Option<Suivi>,
}

/// Une liaison en cours, en mots.
#[derive(Debug, Clone, PartialEq)]
struct Suivi {
    nom: &'static str,
    phrase: String,
    en_route: bool,
}

/// Le fret des navires ou des trains choisis ; `None` : aucun n'en porte. `nom` : celui d'un port ou d'une gare.
pub fn etat(s: &ClientState, choisis: &BTreeSet<u32>, t: &Textes, nom: impl Fn(Port) -> String) -> Option<Etat> {
    let (numeros, c) = (cargos(s, choisis), s.catalogue.as_ref()?);
    let place: f32 = numeros.iter().filter_map(|n| charge(s, c, *n)).sum();
    let mut a_bord = Contenu::default();
    a_bord.des_cales(&numeros, &s.cales);
    let masse = |r: u16, q: f32| c.ressource(IdRessource(r)).map_or(0.0, |t| t.masse * q);
    let mut lots: Vec<(f32, u16, f32)> = a_bord.totaux().into_iter().map(|(r, q)| (masse(r, q), r, q)).collect();
    lots.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut mots: Vec<String> = lots.iter().take(NOMMEES).map(|x| t.compte(c, IdRessource(x.1), x.2)).collect();
    match lots.len().saturating_sub(NOMMEES) {
        0 => {}
        1 => mots.push("et une autre ressource".to_owned()),
        n => mots.push(format!("et {n} autres ressources")),
    }
    let seul = numeros.first().filter(|_| choisis.len() == 1).and_then(|n| s.cales.get(n));
    let liaison = seul.and_then(|x| x.liaison.as_ref()).map(|v| suivi(v, nom));
    let tonnes = |kg: f32| milliers((kg / 1000.0).ceil() as u64);
    let bord = lots.iter().map(|x| x.0).sum::<f32>() + a_bord.tare(c);
    let ou = if numeros.first().is_some_and(|n| sur_rail(s, *n)) { "Wagons" } else { "Cales" };
    let cales = format!("{ou} : {} t sur {} t", tonnes(bord), tonnes(place));
    (!numeros.is_empty()).then(|| Etat { cales, contenu: mots.join(", "), liaison })
}

/// Où en est une liaison.
fn suivi(v: &LiaisonVue, nom: impl Fn(Port) -> String) -> Suivi {
    let ou = v.liaison.port(v.decharge).map(nom).unwrap_or_default();
    let fait = if v.decharge { "décharger" } else { "charger" };
    let phrase = match v.etat {
        EtatFret::EnRoute => format!("va {fait} à {ou}"),
        EtatFret::AuPort if v.decharge => format!("décharge à {ou}"),
        EtatFret::AuPort => format!("charge à {ou}"),
        EtatFret::SansGarnison => format!("attend la garnison de {ou}"),
        EtatFret::PeuProfond => format!("trop peu d'eau devant {ou}"),
        EtatFret::RienACharger => format!("attend du fret à {ou}"),
        EtatFret::SansCarburant => format!("attend un plein pour aller {fait} à {ou}"),
    };
    let nom = if v.liaison.navette { "Navette de fret" } else { "Fret" };
    Suivi { nom, phrase, en_route: v.etat == EtatFret::EnRoute }
}

impl Etat {
    /// Nom et détail de l'ordre en cours d'un navire ou d'un train en liaison ; `route` : ceux de sa route.
    pub fn ordre(&self, route: Option<&(&'static str, String)>) -> Option<(&'static str, String)> {
        let x = self.liaison.as_ref()?;
        let detail = match route.filter(|_| x.en_route) {
            Some((_, r)) => format!("{} · {r}", x.phrase),
            None => x.phrase.clone(),
        };
        Some((x.nom, detail))
    }
}

/// Ordre de fret en préparation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Projet {
    /// Port ou gare où charger, port ou gare où décharger.
    pub de: Option<Port>,
    pub vers: Option<Port>,
    /// Ressources cochées ; aucune : tout ce qu'il y a.
    pub ressources: BTreeSet<u16>,
    /// Recommencer sans fin.
    pub navette: bool,
}

/// Ce que choisit un clic dans le panneau.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choix {
    /// Port ou gare où charger, port ou gare où décharger ; celui qui l'est déjà ne l'est plus.
    De(Port),
    Vers(Port),
    /// Toutes les ressources, ou celle-ci en plus ou en moins.
    Tout,
    Ressource(u16),
    Navette,
}

impl Projet {
    /// Le projet d'une liaison en cours, qu'on veut changer.
    pub fn de_la_liaison(l: &Liaison) -> Projet {
        Projet { de: l.de, vers: l.vers, ressources: l.ressources.iter().copied().collect(), navette: l.navette }
    }

    /// Applique un clic. Un même port ne charge et ne décharge pas ; une navette a ses deux ports.
    pub fn choisir(&mut self, x: Choix) {
        let bascule = |avant: Option<Port>, p: Port| (avant != Some(p)).then_some(p);
        match x {
            Choix::De(p) => {
                self.de = bascule(self.de, p);
                self.vers = self.vers.filter(|v| Some(*v) != self.de);
                // Un autre port n'a pas les mêmes ressources.
                self.ressources.clear();
            }
            Choix::Vers(p) => {
                self.vers = bascule(self.vers, p);
                self.de = self.de.filter(|d| Some(*d) != self.vers);
            }
            Choix::Tout => self.ressources.clear(),
            Choix::Ressource(r) => {
                if !self.ressources.remove(&r) && self.ressources.len() < MAX_LOTS {
                    self.ressources.insert(r);
                }
            }
            Choix::Navette => self.navette = !self.navette,
        }
    }

    /// L'ordre, s'il est complet.
    pub fn consigne(&self) -> Option<Consigne> {
        let complet = self.de.is_some() || self.vers.is_some();
        let navette = self.navette && self.de.is_some() && self.vers.is_some();
        let ressources = self.ressources.iter().copied().filter(|_| self.de.is_some()).collect();
        complet.then_some(Consigne::Fret(Liaison { de: self.de, vers: self.vers, ressources, navette }))
    }

    /// Ce que fera l'ordre, ou ce qui lui manque.
    pub fn resume(&self) -> &'static str {
        match (self.de.is_some(), self.vers.is_some(), self.navette) {
            (false, false, _) => "Choisissez où charger, où décharger, ou les deux",
            (true, false, _) => "Il charge, et y reste",
            (false, true, _) => "Il décharge ce qu'il a à bord",
            (true, true, false) => "Il charge, décharge, et y reste",
            (true, true, true) => "Il va et vient, tant qu'on ne lui dit rien d'autre",
        }
    }
}

/// Une ligne du panneau : ce que fait un clic, ce qu'on y lit, et si elle est retenue.
#[derive(Debug, Clone, PartialEq)]
pub struct Ligne {
    pub choix: Choix,
    pub nom: String,
    pub detail: String,
    pub choisie: bool,
}

/// Ce que ces navires prennent du stock d'une ressource comptée en `unite` : `None`, rien ; `Some(None)`, on n'en voit
/// pas le stock d'ici. Des trains n'ont pas de navire : tout.
fn prennent(navires: &[&TypeNavire], unite: Option<UniteCompte>, stock: Option<Stock>) -> Option<Option<f32>> {
    let un = |f: &dyn Fn(Cargaison) -> bool| navires.is_empty() || navires.iter().any(|n| f(n.cargaison));
    let (vrac, emballe) = (un(&|c| unite.is_some_and(|u| c.prend(u))), un(&Cargaison::emballages));
    let Some(x) = stock else { return vrac.then_some(None) };
    let q = if vrac { x.vrac } else { 0.0 } + if emballe { x.emballe } else { 0.0 };
    (q > 0.0).then_some(Some(q))
}

/// Ce que prennent des cales, en mots ; rien si elles prennent tout.
pub fn nature(c: Cargaison) -> &'static str {
    match c {
        Cargaison::Mixte => "",
        Cargaison::Liquide => "des liquides en vrac seulement",
        Cargaison::Seche => "tout sauf des liquides en vrac",
    }
}

/// Listes du panneau, avec leurs titres : où charger, où décharger, quoi ; `reserve` : ce qui retiendrait au mouillage
/// les `navires` choisis, dont les cales ne prennent pas toutes la même chose.
pub fn listes(
    p: &Projet,
    quais: &[Quai],
    (navires, reserve): (&[&TypeNavire], impl Fn(&Quai) -> Option<&'static str>),
    (c, t): (&Catalogue, &Textes),
) -> [(&'static str, Vec<Ligne>); 3] {
    // On charge surtout là où arrivent les importations, on décharge surtout dans les ports repris.
    let mut departs: Vec<&Quai> = quais.iter().collect();
    departs.sort_by(|a, b| (a.stocks.is_empty(), a.zone(), &a.nom).cmp(&(b.stocks.is_empty(), b.zone(), &b.nom)));
    let mut arrivees: Vec<&Quai> = quais.iter().collect();
    arrivees.sort_by(|a, b| (a.d_office, a.zone(), &a.nom).cmp(&(b.d_office, b.zone(), &b.nom)));
    let ligne = |q: &Quai, choix, choisi: Option<Port>| Ligne {
        choix,
        nom: q.nom.clone(),
        detail: [Some(q.territoire()), q.sans_grue().then_some("sans grue"), reserve(q)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
        choisie: choisi == Some(q.port),
    };
    let quai = p.de.and_then(|d| quais.iter().find(|q| q.port == d));
    let mut ressources = Vec::new();
    if let Some(q) = quai {
        let tout = Ligne {
            choix: Choix::Tout,
            nom: "Tout ce qu'il y a".to_owned(),
            detail: navires
                .first()
                .filter(|x| navires.iter().all(|n| n.cargaison == x.cargaison))
                .map_or_else(String::new, |x| nature(x.cargaison).to_owned()),
            choisie: p.ressources.is_empty(),
        };
        ressources.push(tout);
        // Celles d'un ordre en cours restent, même si le port n'en a plus.
        let unite = |r: u16| c.ressource(IdRessource(r)).map(|x| x.unite);
        let prises = q.stocks.iter().filter_map(|(&r, &x)| Some((r, prennent(navires, unite(r), x)?)));
        let mut liste: BTreeMap<u16, Option<f32>> = prises.collect();
        p.ressources.iter().for_each(|r| {
            liste.entry(*r).or_default();
        });
        let mut nommees: Vec<Ligne> = liste
            .into_iter()
            .map(|(r, stock)| Ligne {
                choix: Choix::Ressource(r),
                nom: t.nom_ressource(c, IdRessource(r)),
                detail: stock.map_or_else(|| "stock inconnu d'ici".to_owned(), |x| quantite(x, unite(r))),
                choisie: p.ressources.contains(&r),
            })
            .collect();
        nommees.sort_by(|a, b| a.nom.cmp(&b.nom));
        ressources.extend(nommees);
    }
    [
        ("Charger à", departs.iter().map(|q| ligne(q, Choix::De(q.port), p.de)).collect()),
        ("Décharger à", arrivees.iter().map(|q| ligne(q, Choix::Vers(q.port), p.vers)).collect()),
        ("Ce qu'il charge", ressources),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, avec_navires, n};
    use beta1_common::catalogue::{Arrivages, Contenu, TypeRessource};
    use beta1_common::protocol::{ConteneurVue, EmballeVue, PositionVue, Sorte, TrainVue};

    const A: Port = Port { categorie: 6, rang: 0 };
    const B: Port = Port { categorie: 6, rang: 3 };

    fn catalogue() -> Catalogue {
        let r =
            |id: &str, masse| TypeRessource { id: id.into(), unite: UniteCompte::Piece, masse, volume: 1.0, feu: 0.0 };
        let mut navires = avec_navires().navires().to_vec();
        navires[1].charge = 2_000_000.0;
        let ressources = vec![r("acier", 1000.0), r("bois", 10.0), r("cuivre", 1.0)];
        let trains =
            vec![crate::trains::tests::genre("fret", 900_000.0), crate::trains::tests::genre("passagers", 0.0)];
        Catalogue::new(Contenu { ressources, navires, trains, ..Default::default() }).unwrap()
    }

    fn liaison(de: Option<Port>, vers: Option<Port>, navette: bool) -> Liaison {
        Liaison { de, vers, ressources: vec![], navette }
    }

    fn nom(p: Port) -> String {
        if p == A { "Jarry".to_owned() } else { "Brest".to_owned() }
    }

    #[test]
    fn les_cales_et_la_liaison_des_navires_choisis() {
        let mut s = ClientState { catalogue: Some(catalogue()), ..ClientState::default() };
        // Un engin de débarquement, un ferry à flot, un autre en haute mer.
        s.navires = vec![n(1, 0, 0.0), n(2, 1, 100.0)];
        let traversee = crate::haute_mer::tests::traversee(3, true);
        s.haute_mer.recevoir(0, vec![beta1_common::protocol::TraverseeVue { genre: 1, ..traversee }]);
        let choix = |n: &[u32]| n.iter().copied().collect::<BTreeSet<u32>>();
        assert_eq!(cargos(&s, &choix(&[1, 2, 3, 9])), [2, 3]);
        // Un autre, choisi au loin sur la carte ; l'unité qui a son type n'est pas un navire.
        s.positions = vec![PositionVue::new(4, 1, Sorte::Navire, BREST), PositionVue::new(5, 1, Sorte::Unite, BREST)];
        assert_eq!(cargos(&s, &choix(&[4, 5])), [4]);
        // Des trains : celui de fret seul, et jamais dans le même ordre que des navires.
        s.trains = vec![crate::trains::tests::train(6), TrainVue { genre: 1, ..crate::trains::tests::train(7) }];
        assert_eq!((cargos(&s, &choix(&[6, 7])), cargos(&s, &choix(&[4, 6, 7]))), (vec![6], vec![4]));
        let wagons = etat(&s, &choix(&[6]), &Textes::default(), nom).unwrap();
        assert_eq!(wagons.cales, "Wagons : 0 t sur 900 t");
        assert_eq!(etat(&s, &choix(&[1]), &Textes::default(), nom), None);
        let vue = LiaisonVue { liaison: liaison(Some(A), Some(B), false), decharge: true, etat: EtatFret::EnRoute };
        let lots = vec![(0, 1200.0), (1, 5.0)];
        s.cales = [(3, CaleVue { numero: 3, lots, liaison: Some(vue), ..CaleVue::default() })].into();
        let e = etat(&s, &choix(&[3]), &Textes::default(), nom).unwrap();
        assert_eq!(e.cales, "Cales : 1\u{202f}201 t sur 2\u{202f}000 t");
        assert!(e.contenu.starts_with("1\u{202f}200 ") && e.contenu.contains(", 5 "), "{}", e.contenu);
        let route = ("Haute mer", "Métropole · 12 km".to_owned());
        assert_eq!(e.ordre(Some(&route)), Some(("Fret", "va décharger à Brest · Métropole · 12 km".to_owned())));
        // Deux navires : leurs cales ensemble, l'ordre de chacun n'est pas celui des deux.
        let e = etat(&s, &choix(&[2, 3]), &Textes::default(), nom).unwrap();
        assert_eq!((e.cales.as_str(), e.ordre(None)), ("Cales : 1\u{202f}201 t sur 4\u{202f}000 t", None));
        // Ce qui est en conteneurs compte, et leur tare quand on la connaît.
        let conteneurs = vec![ConteneurVue { nombre: 2, contenu: vec![(0, 5.0)] }];
        s.cales.insert(3, CaleVue { numero: 3, conteneurs, ..CaleVue::default() });
        assert_eq!(etat(&s, &choix(&[3]), &Textes::default(), nom).unwrap().cales, "Cales : 10 t sur 2\u{202f}000 t");
        let e = etat(&s, &choix(&[2]), &Textes::default(), nom).unwrap();
        assert_eq!((e.cales.as_str(), e.contenu.as_str()), ("Cales : 0 t sur 2\u{202f}000 t", ""));
    }

    #[test]
    fn chaque_etape_se_dit() {
        let dit = |decharge, etat, navette| {
            let x = suivi(&LiaisonVue { liaison: liaison(Some(A), Some(B), navette), decharge, etat }, nom);
            (x.nom, x.phrase)
        };
        assert_eq!(dit(false, EtatFret::AuPort, true), ("Navette de fret", "charge à Jarry".to_owned()));
        assert_eq!(dit(true, EtatFret::SansGarnison, false), ("Fret", "attend la garnison de Brest".to_owned()));
        assert_eq!(dit(true, EtatFret::PeuProfond, false).1, "trop peu d'eau devant Brest");
        assert_eq!(dit(false, EtatFret::RienACharger, true).1, "attend du fret à Jarry");
        assert_eq!(dit(true, EtatFret::SansCarburant, false).1, "attend un plein pour aller décharger à Brest");
        // Arrêté, la route n'a rien à dire.
        let v = LiaisonVue { liaison: liaison(Some(A), None, false), decharge: false, etat: EtatFret::AuPort };
        let e = Etat { cales: String::new(), contenu: String::new(), liaison: Some(suivi(&v, nom)) };
        assert_eq!(e.ordre(Some(&("Tenir", "x".to_owned()))), Some(("Fret", "charge à Jarry".to_owned())));
    }

    #[test]
    fn un_projet_devient_un_ordre_que_le_serveur_accepte() {
        let mut p = Projet::default();
        assert_eq!(p.consigne(), None);
        p.choisir(Choix::Navette);
        p.choisir(Choix::De(A));
        // Une navette sans port d'arrivée n'en est pas une.
        assert_eq!(p.consigne(), Some(Consigne::Fret(liaison(Some(A), None, false))));
        p.choisir(Choix::Vers(A));
        assert_eq!((p.de, p.vers), (None, Some(A)), "pas le même port deux fois");
        p.choisir(Choix::De(B));
        p.choisir(Choix::Ressource(2));
        p.choisir(Choix::Ressource(0));
        let attendue = Liaison { ressources: vec![0, 2], ..liaison(Some(B), Some(A), true) };
        assert_eq!(p.consigne(), Some(Consigne::Fret(attendue.clone())));
        assert_eq!(Projet::de_la_liaison(&attendue), p);
        p.choisir(Choix::Ressource(0));
        assert_eq!(p.ressources, BTreeSet::from([2]));
        // Un autre port de chargement : ses ressources sont à rechoisir ; un second clic l'oublie.
        p.choisir(Choix::De(B));
        assert_eq!((p.de, p.ressources.len()), (None, 0));
        assert_eq!(p.consigne(), Some(Consigne::Fret(liaison(None, Some(A), false))));
    }

    #[test]
    fn les_ports_et_leurs_stocks() {
        let c = catalogue();
        let arrivages = Arrivages { periode: 1.0, stocks: vec![(IdRessource(0), 5.0), (IdRessource(1), 5.0)] };
        let genre = TypeLieu { arrivages: Some(arrivages), ..crate::garnisons::tests::genre("port", "ports", &[], 10) };
        let depot = DepotVue {
            numero: 1,
            pos: BREST.offset([400.0, 0.0]),
            rayon: 50.0,
            stocks: vec![(1, 30.0), (2, 8.0)],
            emballes: vec![EmballeVue { ressource: 1, caisses: 0.0, palettes: 10.0 }],
            conteneurs: vec![ConteneurVue { nombre: 2, contenu: vec![(0, 3.0), (2, 1.0)] }],
            mairie: false,
            ferme: false,
            ruine: None,
            navire: None,
            fosse: None,
        };
        let quai = |port, nom, d_office| {
            Quai::new((port, nom, BREST), &genre, d_office, std::slice::from_ref(&depot), Some(2))
        };
        let (outre_mer, repris) = (quai(A, "Jarry", true), quai(B, "Brest", false));
        // L'acier arrive, on n'en voit pas, et rien ne lève les conteneurs qui en ont ; dix unités de bois sont sur
        // palettes ; les corps ne se chargent pas.
        let bois = Some(Stock { vrac: 20.0, emballe: 10.0 });
        assert_eq!(outre_mer.stocks, [(0, None), (1, bois)].into());
        assert_eq!(repris.stocks, [(1, bois)].into(), "les importations n'arrivent qu'en outre-mer");
        let escale = |levage| Some(Escale { levage, ..crate::bassins::tests::escale(None) });
        let port = |levage| {
            let genre = TypeLieu { escale: escale(levage), ..genre.clone() };
            Quai::new((B, "Brest", BREST), &genre, false, std::slice::from_ref(&depot), Some(2))
        };
        let (petit, grand) = (port(0.0), port(10.0));
        assert_eq!((petit.sans_grue(), &petit.stocks), (true, &repris.stocks));
        let acier = Some(Stock { vrac: 0.0, emballe: 6.0 });
        assert_eq!((grand.sans_grue(), grand.stocks), (false, [(0, acier), (1, bois)].into()));
        let loin = DepotVue { pos: BREST.offset([900.0, 0.0]), ..depot.clone() };
        assert!(Quai::new((B, "", BREST), &genre, false, &[loin], None).stocks.is_empty());

        let mut p = Projet::default();
        let quais = [outre_mer, repris];
        let noms = |p: &Projet| listes(p, &quais, (&[], |_| None), (&c, &Textes::default())).map(|(_, l)| l.len());
        assert_eq!(noms(&p), [2, 2, 0], "sans port de chargement, rien à choisir");
        p.choisir(Choix::De(A));
        p.choisir(Choix::Ressource(1));
        let reserve = |q: &Quai| (q.port == B).then_some("quais trop courts");
        let [_, arrivees, ressources] = listes(&p, &quais, (&[], reserve), (&c, &Textes::default()));
        assert!(arrivees.1.iter().any(|l| l.nom == "Brest" && l.detail.ends_with(" · quais trop courts")));
        assert_eq!(arrivees.1[0].nom, "Brest", "les ports repris d'abord");
        let vues: Vec<(Choix, &str, bool)> =
            ressources.1.iter().map(|l| (l.choix, l.detail.as_str(), l.choisie)).collect();
        assert_eq!(
            vues,
            [
                (Choix::Tout, "", false),
                (Choix::Ressource(0), "stock inconnu d'ici", false),
                (Choix::Ressource(1), "30", true)
            ]
        );
        let de = |cargaison| TypeNavire { cargaison, ..c.navires()[1].clone() };
        // De ce qui est emballé, un pétrolier ne prend rien, un vraquier tout, même un liquide.
        let (liquide, sec) = (de(Cargaison::Liquide), de(Cargaison::Seche));
        let litres = |n: &TypeNavire, stock| prennent(&[n], Some(UniteCompte::Litre), stock);
        assert_eq!((litres(&liquide, bois), litres(&sec, bois)), (Some(Some(20.0)), Some(Some(10.0))));
        assert_eq!((litres(&liquide, None), litres(&sec, None)), (Some(None), None), "ce qui arrive est en vrac");
        assert_eq!(litres(&liquide, acier), None);
        // Un pétrolier n'y prend rien, un vraquier tout ; à eux deux, tout.
        let vues = |navires: &[&TypeNavire]| {
            let [.., (_, l)] = listes(&p, &quais, (navires, |_| None), (&c, &Textes::default()));
            (l.len(), l[0].detail.clone())
        };
        assert_eq!(vues(&[&sec]), (3, "tout sauf des liquides en vrac".to_owned()));
        assert_eq!(vues(&[&liquide, &sec]), (3, String::new()));
        p.choisir(Choix::Tout);
        let [.., (_, l)] = listes(&p, &quais, (&[&liquide], |_| None), (&c, &Textes::default()));
        assert_eq!((l.len(), l[0].detail.as_str()), (1, "des liquides en vrac seulement"));
    }
}
