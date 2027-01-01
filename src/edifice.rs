//! Bâtiments et constructions qu'on désigne d'un clic (D-04, B-02) : lequel, ce qu'on en dit, qui et quoi est dedans. La
//! fiche est dessinée par [`crate::interface`], dans le panneau de sélection ; tout ce qu'elle dit vient de l'état reçu,
//! du catalogue et de la BD TOPO.

use beta1_common::affichage::{MURS, TOITS};
use beta1_common::batiment;
use beta1_common::catalogue::{Catalogue, IdRessource, TypeConstruction};
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{
    BATIMENT_BRULE, BATIMENT_EFFONDRE, BATIMENT_EN_FEU, BATIMENT_EVENTRE, BATIMENT_SANS_FEU, BATIMENT_VITRES, C_BLOQUE,
    ConstructionVue, DepotVue, FosseVue, PhaseVol, S_GRAVE, S_OPERE, Sorte, U_EN_MARCHE, UniteVue,
};
use beta1_common::tile::codes::{USAGES, label};

use crate::apercus::Sujet;
use crate::batiments::materiaux_connus;
use crate::cargaison::{self, Contenu, Mots, Noeud, Porteur};
use crate::carte_lieux::CarteLieux;
use crate::commandement::{self, Contenant, Occupant, etat_sante};
use crate::constructions::{self, Ouvrage, Vue, etat_ouvrage, face_aux_zombies, vues};
use crate::encyclopedie::{Entree, Rubrique, entree};
use crate::exemples::BATIMENTS;
use crate::nombres::{arrondi, nombre};
use crate::state::ClientState;
use crate::terrain::{Connu, Terrain};
use crate::textes::{Textes, minuscule};

/// Distance (m) du point visé au centre d'une construction que le regard peut toucher avant lui.
const PORTEE: f32 = 60.0;
/// Marge autour d'une construction où un clic au sol la désigne (m).
const MARGE: f32 = 0.5;
/// Pas en hauteur auquel on suit le regard le long d'une construction (m).
const PAS: f32 = 0.25;
/// Écart au plus entre une construction et son dépôt, posé en son centre (m) : l'arrondi.
const PORTEE_DEPOT: f32 = 1.0;
/// Écart au plus entre un hôtel de ville et le dépôt de sa mairie (m).
const PORTEE_MAIRIE: f32 = 100.0;
/// Rayon (m) où l'on cherche ceux que se partagent des abris, des hôpitaux ou des ateliers voisins.
const VOISINAGE: f32 = 200.0;

/// Ce dont la fiche est ouverte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Edifice {
    /// Un bâtiment : sa tile, son identifiant.
    Batiment(TileId, u64),
    /// Une construction : sa tile, son numéro ; d'une pile, l'élément du bas.
    Construction(TileId, u32),
}

/// De quoi écrire une fiche.
#[derive(Clone, Copy)]
pub(crate) struct Monde<'a> {
    pub s: &'a ClientState,
    pub terrain: &'a Terrain,
    pub lieux: &'a CarteLieux,
    pub textes: &'a Textes,
}

/// Ce que dit la fiche, hors de ses occupants ([`qui`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Description {
    pub nom: String,
    /// Sa fiche dans l'encyclopédie.
    pub entree: Option<Entree>,
    /// Son modèle, qui tourne ; un bâtiment n'a que celui du monde.
    pub modele: Option<Sujet>,
    /// Où il en est, une phrase chacun ; vrai : quelque chose ne va pas.
    pub etat: Vec<(String, bool)>,
    /// Ce qu'il est : (quoi, combien).
    pub lignes: Vec<(&'static str, String)>,
    pub stocks: Vec<Stocks>,
    /// Son numéro, si c'est un chantier : il se supprime.
    pub chantier: Option<u32>,
}

/// Ce qu'il y a dans un dépôt de l'édifice.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stocks {
    pub depot: u32,
    /// Son nom, s'il n'est pas celui de l'édifice.
    pub nom: Option<String>,
    /// Pourquoi rien n'y entre ni n'en sort.
    pub ferme: Option<String>,
    /// Remplissage d'une fosse commune.
    pub fosse: Option<String>,
    pub lignes: Vec<cargaison::Ligne>,
}

/// Remplissage d'une fosse commune : « 312 corps sur 500 », « 500 corps : pleine ».
pub(crate) fn remplissage(f: FosseVue) -> String {
    let corps = arrondi(f.corps as f32);
    if f.corps >= f.capacite {
        format!("{corps} corps : pleine")
    } else {
        format!("{corps} corps sur {}", arrondi(f.capacite as f32))
    }
}

/// L'édifice que désigne le point `p` du sol, vu de l'`oeil` (où il est, son altitude) : celui que le regard rencontre
/// d'abord. Le sol sous le curseur est derrière la façade qu'on vise, dès que la caméra n'est plus à la verticale.
pub(crate) fn sous(s: &ClientState, terrain: &Terrain, oeil: Option<(Pos, f32)>, p: Pos) -> Option<Edifice> {
    let au_dessus = oeil.zip(terrain.altitude(p)).map(|((o, z), sol)| (o, z - sol));
    let construction = construction_regardee(s, au_dessus, p);
    let batiment = terrain.batiment_regarde(s, oeil, p);
    match (construction, batiment) {
        (Some((v, h)), b) if b.is_none_or(|b| h >= b.1) => Some(Edifice::Construction(v.pos.tile, v.numero)),
        (_, b) => b.map(|((t, id), _)| Edifice::Batiment(t, id)),
    }
}

/// Construction que le regard rencontre d'abord, et à quelle hauteur au-dessus de `p` (m) ; `oeil` : où il est, et sa
/// hauteur au-dessus de `p`.
fn construction_regardee(s: &ClientState, oeil: Option<(Pos, f32)>, p: Pos) -> Option<(Vue, f32)> {
    let c = s.catalogue.as_ref()?;
    let vers = oeil.map(|(o, z)| (p.vector_to(o), z));
    // Où passe le regard à `h` m au-dessus de `p`.
    let a = |h: f32| match vers {
        Some(([x, y], z)) if h > 0.0 && z > h => p.offset([x * h / z, y * h / z]),
        _ => p,
    };
    let vues = vues(s, p, PORTEE);
    let touchees = vues.iter().filter_map(|v| {
        let t = c.constructions().get(usize::from(v.genre))?;
        let e = Emprise::de(t, v.pos, v.cap);
        // Un chantier, un fossé : au ras du sol.
        let dessus = if v.batie() && t.terrassement.is_none() { t.hauteur * f32::from(v.niveau + 1) } else { 0.0 };
        let mut paliers = (0..=(dessus / PAS) as u32).rev().map(|k| k as f32 * PAS);
        paliers.find(|h| e.contient(a(*h), if *h > 0.0 { 0.0 } else { MARGE })).map(|h| (v, h))
    });
    let loin = |v: &Vue| v.pos.distance(p);
    let (v, h) = touchees.max_by(|a, b| a.1.total_cmp(&b.1).then(loin(b.0).total_cmp(&loin(a.0))))?;
    vues.iter().filter(|x| x.empilee_avec(v)).min_by_key(|x| x.niveau).map(|bas| (*bas, h))
}

/// La construction `numero` de la tile `t`, telle que reçue.
fn trouver(s: &ClientState, t: TileId, numero: u32) -> Option<&ConstructionVue> {
    s.constructions.get(&t)?.iter().find(|c| c.numero == numero)
}

/// Son contour au sol.
pub(crate) fn contour(s: &ClientState, terrain: &Terrain, e: Edifice) -> Option<Vec<Pos>> {
    match e {
        Edifice::Batiment(t, id) => terrain.contour(t, id),
        Edifice::Construction(t, n) => {
            trouver(s, t, n).map(|c| constructions::contour(s.catalogue.as_ref(), &Vue::de(t, c)))
        }
    }
}

/// Ce qu'on en dit ; `None` : la construction n'est plus là. `ouvert` : ce que le joueur a déplié des stocks.
pub(crate) fn decrire(m: Monde, e: Edifice, ouvert: impl Fn(Porteur, Noeud) -> bool) -> Option<Description> {
    match e {
        Edifice::Batiment(t, id) => {
            let connu = m.terrain.batiment_connu(t, id, m.s.affichage.as_ref());
            let sans_tile = || Description { nom: "Bâtiment".to_owned(), ..Description::default() };
            Some(connu.map_or_else(sans_tile, |b| du_batiment(m, t, &b, ouvert)))
        }
        Edifice::Construction(t, n) => {
            let c = m.s.catalogue.as_ref()?;
            let v = trouver(m.s, t, n)?;
            let genre = c.constructions().get(usize::from(v.genre))?;
            Some(de_la_construction(m, c, (t, v, genre), ouvert))
        }
    }
}

/// Sa fiche dans l'encyclopédie : celle du lieu qu'est un bâtiment, sinon du bâtiment type qui lui ressemble.
pub(crate) fn fiche_de(
    s: &ClientState,
    (terrain, lieux): (&Terrain, Option<&CarteLieux>),
    e: Edifice,
) -> Option<Entree> {
    match e {
        Edifice::Batiment(t, id) => {
            let b = terrain.batiment_connu(t, id, s.affichage.as_ref())?;
            entree_du_batiment(&b, lieux.and_then(|l| l.categorie(lieu(l, &b)?)))
        }
        Edifice::Construction(t, n) => trouver(s, t, n).map(|v| entree(Rubrique::Constructions, v.genre)),
    }
}

/// Rang du lieu de la carte qu'est ce bâtiment.
fn lieu(lieux: &CarteLieux, b: &Connu) -> Option<usize> {
    lieux.du_batiment(b.centre, b.mairie, |p| b.est_le_lieu(p))
}

/// La fiche d'un bâtiment, ou celle du lieu qu'il est, par sa `categorie`.
fn entree_du_batiment(b: &Connu, categorie: Option<u8>) -> Option<Entree> {
    let du_lieu = categorie.map(|c| entree(Rubrique::Lieux, c.into()));
    du_lieu.or_else(|| du_batiment_type(b.genre?.1))
}

/// La fiche d'un bâtiment type, par son identifiant ([`BATIMENTS`]).
fn du_batiment_type(id: &str) -> Option<Entree> {
    BATIMENTS.iter().position(|b| b.id == id).map(|k| entree(Rubrique::Batiments, k as u16))
}

fn du_batiment(m: Monde, t: TileId, x: &Connu, ouvert: impl Fn(Porteur, Noeud) -> bool) -> Description {
    let place = lieu(m.lieux, x);
    let genre = x.genre.map_or("Bâtiment", |g| g.0);
    let mut d = Description {
        nom: genre.to_owned(),
        entree: entree_du_batiment(x, place.and_then(|k| m.lieux.categorie(k))),
        ..Description::default()
    };
    if let Some(dit) = place.and_then(|k| m.lieux.decrire(m.s, Some(m.textes), k)) {
        d.nom = [dit.nom, dit.genre.clone()].into_iter().find(|n| !n.is_empty()).unwrap_or(d.nom);
        if !dit.genre.is_empty() && dit.genre != d.nom {
            d.lignes.push(("Lieu", dit.genre));
        }
        d.etat.extend(dit.garnison.into_iter().chain(dit.dessous).map(|x| (x, false)));
    }
    let (maux, ferme) = maux(m.s, t, x.rang);
    d.etat.extend(maux.into_iter().map(|x| (x.to_owned(), true)));
    d.lignes.extend(traits(x, ferme));
    let siens = depots_du_batiment(m.s, x);
    d.stocks = siens.into_iter().map(|x| stocks(m, x, &d.nom, &ouvert)).collect();
    d
}

/// Dégâts et feu du bâtiment de rang `rang` dans la tile `t`, en mots ; et s'ils empêchent d'y entrer.
fn maux(s: &ClientState, t: TileId, rang: usize) -> (Vec<&'static str>, bool) {
    let degats = s.degats.get(&t).and_then(|v| v.get(rang)).copied().unwrap_or_default();
    let feu = s.feux_bati.get(&t).and_then(|v| v.get(rang)).copied().unwrap_or_default();
    let tous = [
        (degats == BATIMENT_VITRES, "Vitres soufflées"),
        (degats == BATIMENT_EVENTRE, "Toit et façades éventrés"),
        (degats == BATIMENT_EFFONDRE, "Effondré"),
        (feu == BATIMENT_EN_FEU, "En feu"),
        (feu == BATIMENT_BRULE, "Brûlé"),
    ];
    let ferme = degats == BATIMENT_EFFONDRE || feu != BATIMENT_SANS_FEU;
    (tous.into_iter().filter(|x| x.0).map(|x| x.1).collect(), ferme)
}

/// Ce que la BD TOPO sait d'un bâtiment ; `ferme` : on n'y entre plus.
fn traits(x: &Connu, ferme: bool) -> Vec<(&'static str, String)> {
    let b = x.b;
    let mut l = Vec::new();
    let usages = [b.usage1, b.usage2].into_iter().filter_map(|u| label(USAGES, u)).filter(|u| *u != "Indifférencié");
    let mut usages: Vec<String> = usages.map(minuscule).collect();
    usages.dedup();
    if !usages.is_empty() {
        l.push(("Usage", usages.join(", ")));
    }
    let etages = batiment::etages(b);
    let niveaux = if etages > 1 { format!(", {etages} niveaux") } else { String::new() };
    l.push(("Hauteur", format!("{} m{niveaux}", nombre(x.hauteur))));
    l.push(("Au sol", format!("{} m²", arrondi(batiment::emprise(b)))));
    if let Some(n) = b.dwellings.filter(|n| *n > 0) {
        l.push(("Logements", n.to_string()));
    }
    let (murs, toit) = materiaux_connus(b);
    let en_clair = |liste: &[&'static str], k: Option<u8>| materiau(liste.get(usize::from(k?))?);
    l.extend(en_clair(&MURS, murs).map(|x| ("Murs", x.to_owned())));
    l.extend(en_clair(&TOITS, toit).map(|x| ("Toit", x.to_owned())));
    l.push(if batiment::occupable(b) && !ferme {
        ("Places", format!("{} au plus", arrondi(batiment::capacite(b) as f32)))
    } else {
        ("Accès", "on n'y entre pas".to_owned())
    });
    l
}

/// Les dépôts posés dans son emprise, et pour un hôtel de ville celui de sa mairie, posé à côté.
fn depots_du_batiment<'a>(s: &'a ClientState, x: &Connu) -> Vec<&'a DepotVue> {
    let loin = |d: &DepotVue| d.pos.distance(x.centre);
    let mairies = s.depots.iter().filter(|d| x.mairie && d.mairie && loin(d) <= PORTEE_MAIRIE);
    let sienne = mairies.min_by(|a, b| loin(a).total_cmp(&loin(b))).map(|d| d.numero);
    s.depots.iter().filter(|d| Some(d.numero) == sienne || loin(d) < VOISINAGE && x.contient(d.pos)).collect()
}

/// Un matériau de la BD TOPO, en clair ; `None` : elle ne le connaît pas.
fn materiau(id: &'static str) -> Option<&'static str> {
    match id {
        "inconnu" => None,
        "meuliere" => Some("meulière"),
        "beton" => Some("béton"),
        "agglomere" => Some("aggloméré"),
        _ => Some(id),
    }
}

/// Ce qu'il y a dans le dépôt `d` de l'édifice `nom`.
fn stocks(m: Monde, d: &DepotVue, nom: &str, ouvert: &impl Fn(Porteur, Noeud) -> bool) -> Stocks {
    let mots = Mots { catalogue: m.s.catalogue.as_ref(), textes: m.textes };
    Stocks {
        depot: d.numero,
        nom: Some(m.lieux.nom_depot(d)).filter(|x| x != nom),
        ferme: m.lieux.ferme(m.s, m.textes, d),
        fosse: d.fosse.map(remplissage),
        lignes: Contenu::du_depot(d).arbre(mots, &|noeud| ouvert(Porteur::Depot(d.numero), noeud)),
    }
}

fn de_la_construction(
    m: Monde,
    c: &Catalogue,
    (tile, v, t): (TileId, &ConstructionVue, &TypeConstruction),
    ouvert: impl Fn(Porteur, Noeud) -> bool,
) -> Description {
    let (s, vue) = (m.s, Vue::de(tile, v));
    let mut d = Description {
        nom: m.textes.nom_construction(c, v.genre),
        entree: Some(entree(Rubrique::Constructions, v.genre)),
        modele: Sujet::construction(c, s.affichage.as_ref(), v.genre),
        chantier: (!vue.batie()).then_some(v.numero),
        ..Description::default()
    };
    if Ouvrage::de(v).is_some() {
        d.etat.push((etat_ouvrage(v, t.levage), v.drapeaux & C_BLOQUE != 0));
    }
    let manques = s.manques.get(&tile).into_iter().flatten().filter(|x| x.numero == v.numero);
    let manques: Vec<String> = manques.map(|x| m.textes.compte(c, IdRessource(x.ressource), x.quantite)).collect();
    if !manques.is_empty() {
        d.etat.push((format!("À livrer : {}", manques.join(", ")), true));
    }
    if let Some((mots, manque)) = t.electrique.and_then(|e| crate::soutien::dire(e, v.drapeaux)) {
        d.etat.push((mots.to_owned(), manque));
    }
    let pile = vues(s, vue.pos, PORTEE_DEPOT).iter().filter(|x| x.empilee_avec(&vue)).count();
    if pile > 1 {
        d.lignes.push(("Pile", format!("{pile} éléments")));
    }
    let sens = if t.terrassement.is_some_and(|x| x.creuse) { "profondeur" } else { "hauteur" };
    let (longueur, largeur, hauteur) = (nombre(t.longueur), nombre(t.largeur), nombre(t.hauteur));
    d.lignes.push(("Emprise", format!("{longueur} × {largeur} m, {sens} {hauteur} m")));
    if let Some(f) = c.zombies().first().and_then(|z| face_aux_zombies(t, z)) {
        d.lignes.push(("Zombies", f));
    }
    if let Some(rayon) = t.depot {
        d.lignes.push(("Dépôt", format!("sert les unités à {} m", nombre(rayon))));
    }
    if let Some((_, _, rayon)) = accueil(t) {
        d.lignes.push(("Rayon", format!("{} m", nombre(rayon))));
    }
    let siens = s.depots.iter().filter(|d| d.pos.distance(vue.pos) < PORTEE_DEPOT);
    d.stocks = siens.map(|x| stocks(m, x, &d.nom, &ouvert)).collect();
    d
}

/// Qui y est ; `None` : personne n'a rien à y faire.
pub(crate) fn qui(m: Monde, e: Edifice) -> Option<commandement::Fiche> {
    let (s, c) = (m.s, m.s.catalogue.as_ref());
    match e {
        Edifice::Batiment(t, id) => Some(commandement::fiche_batiment((t, id), &s.batiments, &s.unites, c, m.textes)),
        Edifice::Construction(t, n) => {
            let c = c?;
            let v = trouver(s, t, n)?;
            accueillis(m, c, &Vue::de(t, v), c.constructions().get(usize::from(v.genre))?)
        }
    }
}

/// Pour quoi l'on se tient autour d'une construction : on n'y entre pas vraiment, elle prend ceux qui sont à sa portée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accueil {
    Abri,
    Hopital,
    Atelier,
}

impl Accueil {
    fn nom(self) -> &'static str {
        match self {
            Accueil::Abri => "À l'abri",
            Accueil::Hopital => "Blessés",
            Accueil::Atelier => "En réparation",
        }
    }

    /// Ce qu'elle prend, comme le juge le serveur (A-17, A-18) : des gens à l'arrêt, des blessés graves, des véhicules
    /// endommagés.
    fn prend(self, u: &UniteVue) -> bool {
        let arret = u.drapeaux & U_EN_MARCHE == 0;
        match self {
            Accueil::Abri => u.vehicule.is_none() && arret,
            Accueil::Hopital => u.sante.is_some_and(|x| x.etat & (S_GRAVE | S_OPERE) != 0),
            // Une épave ne se répare plus.
            Accueil::Atelier => u.vehicule.is_some_and(|v| (1..u8::MAX).contains(&v.perte)) && arret,
        }
    }
}

/// Ce que prend une construction autour d'elle, combien au plus, et jusqu'où (m).
fn accueil(t: &TypeConstruction) -> Option<(Accueil, u16, f32)> {
    let abri = t.logement.map(|x| (Accueil::Abri, x.places, x.rayon));
    let hopital = t.hopital.map(|x| (Accueil::Hopital, x.lits, x.rayon));
    abri.or(hopital).or(t.atelier.map(|x| (Accueil::Atelier, x.postes, x.rayon)))
}

fn accueillis(m: Monde, c: &Catalogue, v: &Vue, t: &TypeConstruction) -> Option<commandement::Fiche> {
    if !v.batie() {
        return None;
    }
    let (s, e) = (m.s, Emprise::de(t, v.pos, v.cap));
    let ligne = |u: &UniteVue| {
        let avarie =
            u.vehicule.filter(|x| x.perte > 0).map(|x| format!("endommagé à {} %", u32::from(x.perte) * 100 / 255));
        let sante = || u.sante.map(|x| etat_sante(x.etat)).unwrap_or_default();
        Occupant {
            numero: u.numero,
            nom: m.textes.nom_unite(c, u.genre),
            genre: (Sorte::Unite, u.genre),
            etat: avarie.unwrap_or_else(sante),
        }
    };
    let (quoi, places, occupants): (_, _, Vec<Occupant>) = if let Some((a, places, _)) = accueil(t) {
        (a.nom(), places, repartis(s, c, a, v).into_iter().map(ligne).collect())
    } else if t.emplacement.is_some() {
        let poses = s.aeronefs.iter().filter(|a| a.phase == PhaseVol::Pose && a.pont.is_none());
        let avions = poses.filter(|a| e.contient(a.pos, MARGE)).map(|a| Occupant {
            numero: a.numero,
            nom: m.textes.nom_aeronef(c, a.genre),
            genre: (Sorte::Aeronef, a.genre),
            etat: String::new(),
        });
        ("Stationnés", 0, avions.collect())
    } else {
        let dessus = s.unites.iter().filter(|u| e.contient(u.pos, 0.0)).map(ligne);
        (
            if t.poste.is_some() { "En poste" } else { "Dessus ou dessous" },
            t.poste.map_or(0, |x| x.places),
            dessus.collect(),
        )
    };
    let vide = occupants.is_empty() && places == 0 && t.emplacement.is_none();
    (!vide).then(|| commandement::Fiche {
        contenant: Contenant::Construction { quoi, places },
        nom: String::new(),
        nombre: occupants.len(),
        occupants,
        zombies: 0,
        bloque: None,
        tous: false,
        en_marche: false,
    })
}

/// Ceux que prend la construction `v`, comme les compte le serveur : chacun, par numéro, au site de la même sorte le plus
/// proche où il reste une place. Un hôpital opère d'abord le plus mal en point, ce que nous ne savons pas : tous ceux qui
/// l'attendent comptent, lits pris ou non.
fn repartis<'a>(s: &'a ClientState, c: &Catalogue, a: Accueil, v: &Vue) -> Vec<&'a UniteVue> {
    let sites = vues(s, v.pos, VOISINAGE).into_iter().filter(Vue::batie).filter_map(|x| {
        let (sorte, places, rayon) = accueil(c.constructions().get(usize::from(x.genre))?)?;
        let places = if a == Accueil::Hopital { u16::MAX } else { places };
        (sorte == a).then_some((x.numero, x.pos, places, rayon))
    });
    let mut sites: Vec<(u32, Pos, u16, f32)> = sites.collect();
    let dedans = |n: u32| s.batiments.iter().any(|b| b.occupants.contains(&n));
    let proches = s.unites.iter().filter(|u| u.pos.distance(v.pos) < VOISINAGE && a.prend(u) && !dedans(u.numero));
    let mut proches: Vec<&UniteVue> = proches.collect();
    proches.sort_unstable_by_key(|u| u.numero);
    proches.retain(|u| {
        let libres = sites.iter_mut().filter(|x| x.2 > 0 && x.1.distance(u.pos) <= x.3);
        let site = libres.min_by(|a, b| a.1.distance(u.pos).total_cmp(&b.1.distance(u.pos)).then(a.0.cmp(&b.0)));
        site.is_some_and(|x| {
            x.2 -= 1;
            x.0 == v.numero
        })
    });
    proches
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::Logement;
    use beta1_common::protocol::{BATIE, INTACTE};

    use super::*;
    use crate::commandement::tests::{BREST, u};
    use crate::constructions::tests::{catalogue_de, types};

    const TENTE: u16 = 0;
    const MUR: u16 = 2;

    fn element(numero: u32, genre: u16, x: f32, avancement: u8) -> ConstructionVue {
        ConstructionVue { numero, genre, local: [x, 0.0], cap: 0, niveau: 0, avancement, drapeaux: 0, vie: INTACTE }
    }

    /// Deux tentes de deux places, à trente mètres l'une de l'autre, un mur au loin, une tente en chantier.
    fn etat(unites: Vec<UniteVue>) -> ClientState {
        let mut t = types();
        t[usize::from(TENTE)].logement = Some(Logement { places: 2, rayon: 20.0 });
        let liste = vec![
            element(1, TENTE, 0.0, BATIE),
            element(2, TENTE, 30.0, BATIE),
            element(3, MUR, 100.0, BATIE),
            element(4, TENTE, 140.0, 10),
        ];
        let constructions = [(BREST.tile, liste)].into();
        ClientState { catalogue: Some(catalogue_de(t)), constructions, unites, ..ClientState::default() }
    }

    fn construction(n: u32) -> Edifice {
        Edifice::Construction(BREST.tile, n)
    }

    /// Numéros de ceux que la fiche de la construction `n` dit y être, et combien elle en prend.
    fn dedans(s: &ClientState, n: u32) -> Option<(Vec<u32>, u16)> {
        let (terrain, lieux, textes) = (Terrain::default(), CarteLieux::default(), Textes::default());
        let f = qui(Monde { s, terrain: &terrain, lieux: &lieux, textes: &textes }, construction(n))?;
        let Contenant::Construction { places, .. } = f.contenant else { panic!("{:?}", f.contenant) };
        Some((f.occupants.iter().map(|o| o.numero).collect(), places))
    }

    #[test]
    fn une_construction_se_designe_par_son_emprise() {
        let (s, terrain) = (etat(Vec::new()), Terrain::default());
        let en = |x: f32| sous(&s, &terrain, None, BREST.offset([x, 0.0]));
        assert_eq!(
            [en(2.0), en(15.0), en(31.0), en(100.0)],
            [Some(construction(1)), None, Some(construction(2)), Some(construction(3))]
        );
    }

    /// Le serveur remplit les abris un par un, dans l'ordre des numéros : la fiche dit les mêmes.
    #[test]
    fn un_abri_dit_ceux_qu_il_prend() {
        let mut gens: Vec<UniteVue> = (10..14).map(|n| u(n, 0, [(n - 9) as f32, 0.0])).collect();
        gens.push(u(14, 0, [29.0, 0.0]));
        let s = etat(gens.clone());
        assert_eq!(dedans(&s, 1), Some((vec![10, 11], 2)), "deux places seulement");
        assert_eq!(dedans(&s, 2), Some((vec![14], 2)), "les autres sont trop loin d'elle");
        assert_eq!(dedans(&s, 3), None, "un mur n'accueille personne");
        assert_eq!(dedans(&s, 4), None, "un chantier non plus");
        gens[0].drapeaux = U_EN_MARCHE;
        assert_eq!(dedans(&etat(gens), 1), Some((vec![11, 12], 2)), "qui marche n'est pas à l'abri");
    }

    #[test]
    fn la_fiche_dit_les_stocks_et_le_chantier() {
        let mut s = etat(Vec::new());
        s.depots = vec![DepotVue {
            numero: 9,
            pos: BREST,
            rayon: 50.0,
            stocks: vec![(0, 5000.0)],
            emballes: vec![],
            conteneurs: vec![],
            mairie: false,
            ferme: false,
            ruine: None,
            navire: None,
            fosse: None,
        }];
        let (terrain, lieux, textes) = (Terrain::default(), CarteLieux::default(), Textes::default());
        let m = Monde { s: &s, terrain: &terrain, lieux: &lieux, textes: &textes };
        let fiche = |n: u32| decrire(m, construction(n), |_, _| false);
        let tente = fiche(1).unwrap();
        assert_eq!(tente.entree, Some(entree(Rubrique::Constructions, TENTE)));
        assert_eq!(tente.stocks.iter().map(|x| (x.depot, x.lignes.len())).collect::<Vec<_>>(), [(9, 1)]);
        assert!(tente.etat.is_empty(), "{:?}", tente.etat);
        assert!(fiche(2).unwrap().stocks.is_empty());
        assert_eq!(fiche(4).unwrap().etat.len(), 1, "où en est le chantier");
        assert_eq!(fiche(5), None, "elle n'est plus là");
        let batiment = decrire(m, Edifice::Batiment(BREST.tile, 7), |_, _| false).unwrap();
        assert_eq!((batiment.nom.as_str(), batiment.entree), ("Bâtiment", None), "sa tile n'est pas encore là");
    }

    #[test]
    fn chaque_batiment_type_a_sa_fiche() {
        for (k, b) in BATIMENTS.iter().enumerate() {
            assert_eq!(du_batiment_type(b.id), Some(entree(Rubrique::Batiments, k as u16)), "{}", b.id);
        }
        assert_eq!(du_batiment_type("igloo"), None);
    }

    #[test]
    fn remplissage_d_une_fosse() {
        assert_eq!(remplissage(FosseVue { corps: 312, capacite: 500 }), "312 corps sur 500");
        assert_eq!(remplissage(FosseVue { corps: 500, capacite: 500 }), "500 corps : pleine");
    }

    #[test]
    fn ses_degats_et_son_feu_se_disent() {
        let mut s = ClientState::default();
        s.degats.insert(BREST.tile, vec![0, BATIMENT_EFFONDRE].into());
        assert_eq!(maux(&s, BREST.tile, 0), (vec![], false));
        assert_eq!(maux(&s, BREST.tile, 1), (vec!["Effondré"], true));
    }
}
