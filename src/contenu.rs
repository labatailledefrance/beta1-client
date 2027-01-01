//! Contenu de tout ce qu'on désigne (D-03, D-05, G-06) : unités choisies, véhicule, navire, bâtiment, dépôt ou usine. Une
//! seule page pour tous, faite de tuiles ([`crate::cargaison::Tuile`]) : qui y est, et ce qu'il y a. À bord d'un navire ou
//! d'un train, les formations en arbre repliable : un porte-hélicoptères a toute une brigade. La fenêtre est dans
//! l'interface.

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::protocol::{AeronefVue, Consigne, DepotVue, PassagerVue, Sorte, UniteVue};

use crate::app::SelectionRes;
use crate::cargaison::{Chose, Contenu, Geste, Ligne, Mots, Noeud, Porteur, Tuile};
use crate::commandement::{self, Contenant, Fiche, Occupant, etat_sante};
use crate::edifice::{self, Edifice, Monde};
use crate::nombres::{milliers, precise};
use crate::organigramme::Organigramme;
use crate::production::{Cle, Site};
use crate::renvois;
use crate::state::ClientState;

/// Au plus tant d'unités à bord : leurs formations se montrent dépliées.
const DEPLIEES: usize = 40;

/// Ce dont on regarde le contenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Quoi {
    /// Les unités choisies, quelles qu'elles soient : la page suit la sélection.
    Choisis,
    Edifice(Edifice),
    /// Un dépôt, par son numéro.
    Depot(u32),
    /// Une usine ou une raffinerie (A-09).
    Site(Cle),
}

/// Une partie de la page : ses tuiles, et ce qui s'y déplie.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Partie {
    pub titre: String,
    /// Ce qu'il faut en savoir, une phrase chacun ; vrai : quelque chose ne va pas.
    pub notes: Vec<(String, bool)>,
    /// Ce qu'on peut faire de tous ensemble.
    pub tous: Option<(&'static str, Geste)>,
    pub tuiles: Vec<Tuile>,
    /// À qui est l'arbre.
    pub porteur: Porteur,
    pub arbre: Vec<Ligne>,
}

impl Partie {
    fn new(titre: impl Into<String>, porteur: Porteur) -> Partie {
        Partie { titre: titre.into(), notes: Vec::new(), tous: None, tuiles: Vec::new(), porteur, arbre: Vec::new() }
    }

    fn vide(&self) -> bool {
        self.tuiles.is_empty() && self.arbre.is_empty() && self.notes.is_empty()
    }
}

/// Ce que montre la fenêtre.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Page {
    /// Ce qu'on regarde, pour la barre de titre.
    pub titre: String,
    /// Combien y sont, et combien de places ; vide : rien à en dire.
    pub places: String,
    /// Sa production, si c'est une usine tenue.
    pub site: Option<Site>,
    pub parties: Vec<Partie>,
}

/// Ce que le joueur a déplié, ou replié.
pub(crate) type Ouvert<'a> = &'a dyn Fn(Porteur, Noeud) -> bool;

/// La page de `quoi` ; `None` : on ne le connaît plus, ou rien n'est choisi.
pub(crate) fn page(m: Monde, sel: &SelectionRes, quoi: Quoi, ouvert: Ouvert) -> Option<Page> {
    let mut p = match quoi {
        Quoi::Choisis => des_choisis(m, sel, ouvert)?,
        Quoi::Edifice(e) => de_l_edifice(m, e, ouvert)?,
        Quoi::Depot(n) => {
            let d = m.s.depots.iter().find(|d| d.numero == n)?;
            Page { titre: m.lieux.nom_depot(d), parties: vec![du_depot(m, d, None, ouvert)], ..Page::default() }
        }
        Quoi::Site(cle) => {
            let site = m.lieux.site(m.s, m.textes, cle)?;
            let depots = m.lieux.depots_du_site(m.s, cle);
            let mut parties: Vec<Partie> = depots.into_iter().map(|d| du_depot(m, d, None, ouvert)).collect();
            if parties.is_empty() {
                let loin = ("Trop loin pour voir ses stocks : approchez la caméra.".to_owned(), false);
                parties.push(Partie { notes: vec![loin], ..Partie::new("Stocks", Porteur::Depot(u32::MAX)) });
            }
            Page { titre: site.nom.clone(), places: site.equipe.clone(), site: Some(site), parties }
        }
    };
    p.parties.retain(|x| !x.vide());
    Some(p)
}

/// Cet édifice a quelque chose à montrer : des stocks, des occupants, une production.
pub(crate) fn a_un_contenu(m: Monde, e: Edifice) -> bool {
    edifice::site(m, e).is_some()
        || edifice::qui(m, e).is_some_and(|f| f.nombre > 0)
        || !edifice::depots(m, e).is_empty()
}

/// L'ordre qui fait sortir ces occupants : d'un bâtiment, rejoindre leur place devant la porte (tout autre ordre que tenir
/// les fait sortir) ; d'un véhicule, débarquer.
pub(crate) fn sortir(
    contenant: Contenant,
    numeros: Vec<u32>,
    unites: &[UniteVue],
) -> Option<Vec<(Vec<u32>, Consigne)>> {
    match contenant {
        Contenant::Batiment => {
            let but: Pos = unites.iter().find(|u| Some(&u.numero) == numeros.first())?.pos;
            Some(vec![(numeros, Consigne::Rejoindre { but })])
        }
        Contenant::Vehicule(_) => Some(vec![(numeros, Consigne::Debarquer)]),
        // On n'y est pas entré.
        Contenant::Construction { .. } => None,
    }
}

/// Une tuile par type et par état, dans l'ordre où ils viennent ; `gestes` : ce qu'on peut faire de ceux d'une tuile.
fn personnes(v: &[Occupant], gestes: impl Fn(&[u32]) -> Vec<(&'static str, Geste)>) -> Vec<Tuile> {
    let mut groupes: Vec<(&Occupant, Vec<u32>)> = Vec::new();
    for o in v {
        match groupes.iter_mut().find(|(x, _)| x.genre == o.genre && x.etat == o.etat) {
            Some((_, n)) => n.push(o.numero),
            None => groupes.push((o, vec![o.numero])),
        }
    }
    let tuile = |(o, numeros): (&Occupant, Vec<u32>)| Tuile {
        nom: o.nom.clone(),
        quantite: format!("×{}", milliers(numeros.len() as u64)),
        detail: o.etat.clone(),
        alerte: !o.etat.is_empty(),
        chose: Some(Chose::Type(o.genre.0, o.genre.1)),
        gestes: gestes(&numeros),
    };
    groupes.into_iter().map(tuile).collect()
}

/// Ceux que dit la fiche d'un contenant, et de quoi les faire sortir, un par un, par type ou tous.
fn occupants(f: &Fiche, unites: &[UniteVue]) -> Partie {
    let (titre, un, groupe, tous) = match f.contenant {
        Contenant::Batiment => ("À l'intérieur", "Sortir", "Tous", "Tout sortir"),
        Contenant::Vehicule(_) => ("À bord", "Débarquer", "Tous", "Tout débarquer"),
        Contenant::Construction { quoi, .. } => (quoi, "", "", ""),
    };
    let dehors = |v: &[u32]| sortir(f.contenant, v.to_vec(), unites).filter(|_| f.bloque.is_none()).map(Geste::Ordres);
    let gestes = |v: &[u32]| {
        // Hors d'un véhicule, ils sont dans le monde : ils se choisissent.
        let choisir = !matches!(f.contenant, Contenant::Vehicule(_));
        let choisir = choisir.then(|| ("Choisir", Geste::Choisir(v.to_vec())));
        let premier = dehors(&v[..1]).map(|g| (un, g));
        let ensemble = (v.len() > 1).then(|| dehors(v)).flatten().map(|g| (groupe, g));
        choisir.into_iter().chain(premier).chain(ensemble).collect()
    };
    let mut p = Partie::new(titre, Porteur::Bord(u32::MAX));
    p.tuiles = personnes(&f.occupants, gestes);
    if f.zombies > 0 {
        let s = if f.zombies > 1 { "s" } else { "" };
        p.notes.push((format!("{} zombie{s} entré{s}", f.zombies), true));
    }
    if f.nombre > 0 {
        let en_marche = f.en_marche.then_some(("En marche : ils descendront à l'arrêt", false));
        let attente = f.bloque.map(|pourquoi| (pourquoi, true)).or(en_marche);
        p.notes.extend(attente.map(|(t, mal)| (t.to_owned(), mal)));
        if f.occupants.is_empty() {
            p.notes.push(("Liste en cours…".to_owned(), false));
        }
        let numeros = match f.contenant {
            Contenant::Vehicule(v) => vec![v],
            _ => f.occupants.iter().map(|o| o.numero).collect(),
        };
        p.tous = sortir(f.contenant, numeros, unites).filter(|_| f.tous).map(|v| (tous, Geste::Ordres(v)));
    }
    p
}

/// Les stocks d'un dépôt ; `chez` : le nom de ce qu'on regarde, s'il peut avoir celui d'un autre.
fn du_depot(m: Monde, d: &DepotVue, chez: Option<&str>, ouvert: Ouvert) -> Partie {
    let mots = Mots { catalogue: m.s.catalogue.as_ref(), textes: m.textes };
    let (contenu, porteur) = (Contenu::du_depot(d), Porteur::Depot(d.numero));
    let autre = chez.map(|x| (x, m.lieux.nom_depot(d))).filter(|(x, nom)| x != nom);
    let mut p = Partie::new(autre.map_or_else(|| "Stocks".to_owned(), |x| format!("Stocks : {}", x.1)), porteur);
    p.notes.extend(m.lieux.ferme(m.s, m.textes, d).map(|x| (x, true)));
    if let Some(f) = d.fosse {
        p.notes.push((edifice::remplissage(f), false));
        return p;
    }
    p.tuiles = contenu.tuiles(mots);
    p.arbre = contenu.pleins(mots, &|n| ouvert(porteur, n));
    if p.tuiles.is_empty() {
        p.notes.push(("vide".to_owned(), false));
    }
    p
}

fn de_l_edifice(m: Monde, e: Edifice, ouvert: Ouvert) -> Option<Page> {
    let titre = edifice::decrire(m, e)?.nom;
    let site = edifice::site(m, e).and_then(|cle| m.lieux.site(m.s, m.textes, cle));
    let mut depots = edifice::depots(m, e);
    // Le dépôt d'une usine est posé à sa place, pas toujours dans le bâtiment qu'on a cliqué.
    for d in site.iter().flat_map(|x| m.lieux.depots_du_site(m.s, x.cle)) {
        if depots.iter().all(|x| x.numero != d.numero) {
            depots.push(d);
        }
    }
    let dedans = edifice::qui(m, e).map(|f| occupants(&f, &m.s.unites));
    let stocks = depots.into_iter().map(|d| du_depot(m, d, Some(&titre), ouvert));
    let parties = dedans.into_iter().chain(stocks).collect();
    let places = site.as_ref().map_or_else(String::new, |x| x.equipe.clone());
    Some(Page { titre, places, site, parties })
}

/// Chaque unité choisie, en vue ou au loin.
fn choisies(m: Monde, sel: &SelectionRes) -> Vec<Occupant> {
    let (s, choisis) = (m.s, &sel.selection.0);
    let nom = |sorte: Sorte, genre: u16| {
        s.catalogue.as_ref().map_or_else(String::new, |c| match sorte {
            Sorte::Unite => m.textes.nom_unite(c, genre),
            Sorte::Aeronef => m.textes.nom_aeronef(c, genre),
            Sorte::Navire => m.textes.nom_navire(c, genre),
            Sorte::Train => m.textes.nom_train(c, genre),
        })
    };
    let mut v: BTreeMap<u32, (Sorte, u16, String)> = BTreeMap::new();
    v.extend(s.positions.iter().map(|p| (p.numero, (p.sorte, p.genre, String::new()))));
    for u in sel.connues.unites(&s.unites) {
        let etat = u.sante.map(|x| etat_sante(x.etat)).unwrap_or_default();
        v.insert(u.numero, (Sorte::Unite, u.genre, etat));
    }
    let autres = (sel.connues.aeronefs(&s.aeronefs).iter().map(|a| (a.numero, (Sorte::Aeronef, a.genre))))
        .chain(sel.connues.navires(&s.navires).iter().map(|n| (n.numero, (Sorte::Navire, n.genre))))
        .chain(sel.connues.trains(&s.trains).iter().map(|t| (t.numero, (Sorte::Train, t.genre))))
        .collect::<Vec<_>>();
    v.extend(autres.into_iter().map(|(n, (sorte, genre))| (n, (sorte, genre, String::new()))));
    v.retain(|n, _| choisis.contains(n));
    let mut v: Vec<Occupant> = v
        .into_iter()
        .map(|(numero, (sorte, genre, etat))| Occupant { numero, genre: (sorte, genre), nom: nom(sorte, genre), etat })
        .collect();
    v.sort_by_key(|o| (o.genre, o.numero));
    v
}

/// Les choisies : elles, qui est à bord, ce qu'elles portent, et ce qui reste à chacun.
fn des_choisis(m: Monde, sel: &SelectionRes, ouvert: Ouvert) -> Option<Page> {
    let (s, textes, choisis) = (m.s, m.textes, &sel.selection.0);
    let (c, premier) = (s.catalogue.as_ref()?, *choisis.first()?);
    let (mots, cle) = (Mots { catalogue: Some(c), textes }, Porteur::Bord(premier));
    let seul = porteur(s, sel, premier).filter(|_| choisis.len() == 1);
    let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
    let numeros: Vec<u32> = choisis.iter().copied().collect();
    let gens = choisies(m, sel);
    let titre = match (&seul, gens.as_slice()) {
        (Some(p), _) => p.nom.clone(),
        (None, [o]) => s.nom_de(textes, o.numero).unwrap_or_else(|| o.nom.clone()),
        _ => (s.organigramme.choisie(choisis).map(|f| s.nom_de_formation(textes, f, true)))
            .or_else(|| s.groupements.commun(choisis).map(|g| g.nom.clone()))
            .unwrap_or_else(|| format!("{} unités", milliers(numeros.len() as u64))),
    };
    let mut parties = Vec::new();
    if seul.is_none() {
        let choisir = |v: &[u32]| vec![("Choisir", Geste::Choisir(v.to_vec()))];
        let choisir = |v: &[u32]| if v.len() < numeros.len() { choisir(v) } else { Vec::new() };
        parties.push(Partie { tuiles: personnes(&gens, choisir), ..Partie::new("Unités", cle) });
    }
    let fiche = commandement::fiche_vehicule(&sel.selection, &unites, &aeronefs, &s.passagers, Some(c), textes);
    let passagers: Vec<PassagerVue> = numeros.iter().filter_map(|n| s.passagers.get(n)).flatten().copied().collect();
    let (bord, places) = match (&fiche, &seul) {
        (Some(f), Some(p)) => (occupants(f, &unites), places_de(p, &passagers, c)),
        (_, p) => {
            // La dernière liste reçue ne vaut que s'il compte encore du monde.
            let du_monde = p.as_ref().is_none_or(|p| p.a_bord > 0);
            let passagers = if du_monde { passagers } else { Vec::new() };
            let places = p.as_ref().map_or_else(String::new, |p| places_de(p, &passagers, c));
            (a_bord(m, &passagers, (cle, ouvert), p.as_ref().is_some_and(|p| p.a_bord > 0)), places)
        }
    };
    parties.push(bord);
    parties.push(sur_le_pont(m, c, choisis, cle));
    let mut stocks = Contenu::des_vehicules(&numeros, &s.cargaisons).unwrap_or_default();
    stocks.des_cales(&numeros, &s.cales);
    parties.push(Partie {
        tuiles: stocks.tuiles(mots),
        arbre: stocks.pleins(mots, &|n| ouvert(cle, n)),
        ..Partie::new("Stocks", cle)
    });
    let soutes = s.soutes.iter().filter(|d| d.navire.is_some_and(|n| choisis.contains(&n)));
    let soutes = soutes.flat_map(|d| &d.stocks).filter(|x| x.1 > 0.0).map(|&(r, q)| mots.tuile(r, q));
    parties.push(Partie { tuiles: soutes.collect(), ..Partie::new("Soute d'aviation", cle) });
    let provisions = crate::inventaire::totaux(&sel.selection, &unites, c).into_iter().map(|(r, [reste, plein])| {
        let unite = c.ressource(r).map(|t| t.unite);
        let quantite = format!("{} / {}", precise(reste, unite), precise(plein, unite));
        Tuile { quantite, alerte: reste <= 0.0, ..mots.tuile(r.0, reste) }
    });
    parties.push(Partie { tuiles: provisions.collect(), ..Partie::new("Inventaire", cle) });
    let cartes = commandement::cartes(&sel.selection, &unites, &aeronefs, (Some(c), s.affichage.as_ref()), textes);
    let armes = commandement::munitions(&cartes).into_iter().map(|(nom, pourcent)| Tuile {
        quantite: format!("{pourcent} %"),
        detail: "munitions".to_owned(),
        alerte: pourcent < commandement::MUNITIONS_BASSES,
        chose: renvois::arme(c, textes, &nom),
        nom,
        gestes: Vec::new(),
    });
    parties.push(Partie { tuiles: armes.collect(), ..Partie::new("Armes", cle) });
    Some(Page { titre, places, site: None, parties })
}

/// Ceux qui sont à bord, par type, puis formation par formation ; `attendus` : il doit y en avoir.
fn a_bord(m: Monde, passagers: &[PassagerVue], (cle, ouvert): (Porteur, Ouvert), attendus: bool) -> Partie {
    let (s, textes) = (m.s, m.textes);
    let nom = |genre: u16| s.catalogue.as_ref().map_or_else(String::new, |c| textes.nom_unite(c, genre));
    let un = |p: &PassagerVue| Occupant {
        numero: p.numero,
        genre: (Sorte::Unite, p.genre),
        nom: nom(p.genre),
        etat: etat_sante(p.etat),
    };
    let mut tous: Vec<Occupant> = passagers.iter().map(un).collect();
    tous.sort_by_key(|o| (o.genre, o.numero));
    let peu = passagers.len() <= DEPLIEES;
    let deplie = |x: Noeud| ouvert(cle, x) != (peu && matches!(x, Noeud::Formation(_)));
    let noms = Noms { unite: &nom, formation: &|f, complet| s.nom_de_formation(textes, f, complet) };
    let en_cours = (attendus && passagers.is_empty()).then(|| ("Liste en cours…".to_owned(), false));
    Partie {
        notes: en_cours.into_iter().collect(),
        tuiles: personnes(&tous, |_| Vec::new()),
        arbre: par_formation(passagers, &s.organigramme, &noms, &deplie),
        ..Partie::new("À bord", cle)
    }
}

/// Les aéronefs posés sur le pont de ces navires.
fn sur_le_pont(m: Monde, c: &Catalogue, navires: &BTreeSet<u32>, cle: Porteur) -> Partie {
    let poses = m.s.aeronefs.iter().filter(|a| a.pont.is_some_and(|n| navires.contains(&n)));
    let un = |a: &AeronefVue| Occupant {
        numero: a.numero,
        genre: (Sorte::Aeronef, a.genre),
        nom: m.textes.nom_aeronef(c, a.genre),
        etat: String::new(),
    };
    let poses: Vec<Occupant> = poses.map(un).collect();
    let choisir = |v: &[u32]| vec![("Choisir", Geste::Choisir(v.to_vec()))];
    Partie { tuiles: personnes(&poses, choisir), ..Partie::new("Sur le pont", cle) }
}

/// Un véhicule, un aéronef, un navire ou un train : son nom, combien d'unités il a à bord, et ses places, personnes et véhicules.
struct Bord {
    nom: String,
    a_bord: usize,
    hommes: u16,
    vehicules: u16,
}

/// Le porteur `n`, s'il peut avoir quelqu'un ou quelque chose à bord.
fn porteur(s: &ClientState, sel: &SelectionRes, n: u32) -> Option<Bord> {
    let c = s.catalogue.as_ref()?;
    let textes = sel.textes.as_ref()?;
    if let Some(u) = sel.connues.unites(&s.unites).iter().find(|u| u.numero == n) {
        let v = c.unites().get(usize::from(u.genre))?.vehicule.as_ref()?;
        let nom = textes.nom_unite(c, u.genre);
        let a_bord = u.vehicule.map_or(0, |e| usize::from(e.passagers));
        return (v.places > 0 || v.fret.is_some()).then_some(Bord { nom, a_bord, hommes: v.places, vehicules: 0 });
    }
    if let Some(a) = sel.connues.aeronefs(&s.aeronefs).iter().find(|a| a.numero == n) {
        let t = c.aeronefs().get(usize::from(a.genre))?;
        let (nom, a_bord) = (textes.nom_aeronef(c, a.genre), usize::from(a.passagers));
        return (t.places > 0 || t.fret.is_some()).then_some(Bord { nom, a_bord, hommes: t.places, vehicules: 0 });
    }
    let nom = || s.nom_de(textes, n);
    if let Some(x) = sel.connues.navires(&s.navires).iter().find(|x| x.numero == n) {
        let t = c.navires().get(usize::from(x.genre))?;
        let nom = nom().unwrap_or_else(|| textes.nom_navire(c, x.genre));
        return Some(Bord { nom, a_bord: x.unites.into(), hommes: t.passagers, vehicules: t.vehicules });
    }
    let x = s.trains.iter().find(|x| x.numero == n)?;
    let t = c.trains().get(usize::from(x.genre))?;
    let nom = nom().unwrap_or_else(|| "Train".to_owned());
    Some(Bord { nom, a_bord: x.unites.into(), hommes: t.passagers, vehicules: t.vehicules })
}

/// Combien de personnes et de véhicules il a à bord, et pour combien de places.
fn places_de(p: &Bord, passagers: &[PassagerVue], c: &Catalogue) -> String {
    let vehicule = |x: &&PassagerVue| c.unites().get(usize::from(x.genre)).is_some_and(|t| t.vehicule.is_some());
    let vehicules = passagers.iter().filter(vehicule).count();
    places(p, passagers.len() - vehicules, vehicules)
}

/// Combien sont à bord, et combien de places il a.
fn places(p: &Bord, hommes: usize, vehicules: usize) -> String {
    let s = |n: usize| if n > 1 { "s" } else { "" };
    let compte = |n: usize, quoi: &str, places: u16| {
        format!("{} {quoi}{} à bord pour {} place{}", milliers(n as u64), s(n), places, s(places.into()))
    };
    let mut v = Vec::new();
    if p.hommes > 0 {
        v.push(compte(hommes, "personne", p.hommes));
    }
    if p.vehicules > 0 || vehicules > 0 {
        v.push(compte(vehicules, "véhicule", p.vehicules));
    }
    v.join(" · ")
}

/// Une ligne « Fusilier ×6 ».
fn compte(nom: String, n: usize, niveau: u8) -> Ligne {
    Ligne { niveau, ..Ligne::simple(nom, format!("×{n}")) }
}

/// De quoi nommer les unités et les formations (vrai : avec celles au-dessus d'elle).
struct Noms<'a> {
    unite: &'a dyn Fn(u16) -> String,
    formation: &'a dyn Fn(u32, bool) -> String,
}

/// Ce qui est à bord, rangé par formation.
#[derive(Default)]
struct Rangs {
    /// Unités de chaque formation elle-même, par type.
    directes: BTreeMap<Option<u32>, BTreeMap<u16, usize>>,
    /// Unités de chaque formation, subordonnées comprises.
    totaux: BTreeMap<u32, usize>,
    /// Subordonnées de chaque formation qui ont du monde à bord.
    sous: BTreeMap<u32, BTreeSet<u32>>,
    sommets: BTreeSet<u32>,
}

/// Unités à bord, formation par formation : la plus haute d'abord, celles qu'elle commande dessous.
fn par_formation(
    passagers: &[PassagerVue],
    o: &Organigramme,
    noms: &Noms,
    ouvert: &impl Fn(Noeud) -> bool,
) -> Vec<Ligne> {
    let mut r = Rangs::default();
    for p in passagers {
        *r.directes.entry(o.formation_de(p.numero)).or_default().entry(p.genre).or_default() += 1;
    }
    for (f, genres) in &r.directes {
        let chaine = f.map_or(Vec::new(), |f| o.chaine(f));
        for x in &chaine {
            *r.totaux.entry(*x).or_default() += genres.values().sum::<usize>();
        }
        for x in chaine.windows(2) {
            r.sous.entry(x[1]).or_default().insert(x[0]);
        }
        r.sommets.extend(chaine.last());
    }
    let mut v = Vec::new();
    // Celle à montrer, son retrait ; les suivantes au-dessous.
    let mut pile: Vec<(u32, u8)> = r.sommets.iter().rev().map(|f| (r.entiere(*f), 0)).collect();
    while let Some((f, niveau)) = pile.pop() {
        let noeud = Noeud::Formation(Some(f));
        let total = r.totaux.get(&f).copied().unwrap_or(0);
        let tete = Ligne::simple((noms.formation)(f, niveau == 0), milliers(total as u64));
        v.push(Ligne { niveau, noeud: Some((noeud, ouvert(noeud))), ..tete });
        if ouvert(noeud) {
            v.extend(r.types(Some(f), noms, niveau + 1));
            pile.extend(r.sous.get(&f).into_iter().flatten().rev().map(|x| (*x, niveau + 1)));
        }
    }
    let seules: usize = r.directes.get(&None).map_or(0, |g| g.values().sum());
    if seules > 0 {
        let noeud = Noeud::Formation(None);
        let tete = Ligne::simple("Sans formation", milliers(seules as u64));
        v.push(Ligne { noeud: Some((noeud, ouvert(noeud))), ..tete });
        if ouvert(noeud) {
            v.extend(r.types(None, noms, 1));
        }
    }
    v
}

impl Rangs {
    /// La plus petite formation qui a tout ce que `f` a à bord : d'un régiment dont une seule section est là, la section.
    fn entiere(&self, mut f: u32) -> u32 {
        while !self.directes.contains_key(&Some(f))
            && let Some(sous) = self.sous.get(&f).filter(|x| x.len() == 1)
            && let Some(seule) = sous.first()
        {
            f = *seule;
        }
        f
    }

    /// Les unités de cette formation elle-même, par type.
    fn types(&self, f: Option<u32>, noms: &Noms, niveau: u8) -> Vec<Ligne> {
        let genres = self.directes.get(&f).into_iter().flatten();
        let unite =
            |(g, n): (&u16, &usize)| compte((noms.unite)(*g), *n, niveau).nommant(Chose::Type(Sorte::Unite, *g));
        genres.map(unite).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organigramme::tests::organigramme;

    fn passagers(numeros: &[(u32, u16)]) -> Vec<PassagerVue> {
        numeros.iter().map(|&(numero, genre)| PassagerVue { numero, genre, etat: 0 }).collect()
    }

    /// Lignes en « niveau nom quantité ».
    fn lire(p: &[(u32, u16)], ouvert: impl Fn(Noeud) -> bool) -> Vec<String> {
        let noms = Noms {
            unite: &|g| format!("type {g}"),
            formation: &|f, complet| format!("formation {f}{}", if complet { " entière" } else { "" }),
        };
        let v = par_formation(&passagers(p), &organigramme(), &noms, &ouvert);
        v.iter().map(|l| format!("{} {} {}", l.niveau, l.nom, l.quantite)).collect()
    }

    #[test]
    fn les_passagers_se_rangent_par_formation() {
        let tous = [(10, 1), (11, 1), (12, 2), (20, 1), (100, 3), (99, 1)];
        assert_eq!(lire(&tous, |_| false), ["0 formation 0 entière 5", "0 Sans formation 1"]);
        assert_eq!(
            lire(&tous, |_| true),
            [
                "0 formation 0 entière 5",
                "1 type 3 ×1",
                "1 formation 1 3",
                "2 formation 2 3",
                "3 type 1 ×2",
                "3 type 2 ×1",
                "1 formation 3 1",
                "2 formation 4 1",
                "3 type 1 ×1",
                "0 Sans formation 1",
                "1 type 1 ×1",
            ]
        );
        // Un seul groupe à bord : lui, sans dérouler sa compagnie et sa section.
        assert_eq!(lire(&[(10, 1), (11, 1)], |_| true), ["0 formation 2 entière 2", "1 type 1 ×2"]);
        assert_eq!(lire(&[], |_| true), Vec::<String>::new());
    }

    #[test]
    fn les_places_se_disent_en_mots() {
        let p = Bord { nom: String::new(), a_bord: 3, hommes: 900, vehicules: 62 };
        assert_eq!(places(&p, 812, 1), "812 personnes à bord pour 900 places · 1 véhicule à bord pour 62 places");
        let camion = Bord { hommes: 11, vehicules: 0, ..p };
        assert_eq!(places(&camion, 0, 0), "0 personne à bord pour 11 places");
    }
}
