//! Encyclopédie (D-04) : une fiche par élément du jeu, tirée du catalogue du serveur. Rien n'est
//! écrit ici de ce qui décrit le jeu : les nombres sont ceux de la simulation, les liens entre
//! fiches (qui porte cette arme, ce que bâtit ce soldat) se déduisent du catalogue, et la
//! description est le texte `encyclopedie-<genre>-<id>` du mod, s'il en a un. Un mod qui ajoute
//! un objet a donc sa fiche. En logique pure ; [`crate::interface::encyclopedie`] l'affiche.
//!
//! Analogie : la page d'un service dans un catalogue généré depuis l'inventaire, avec ses
//! dépendances dans les deux sens.

use beta1_common::affichage::Affichage;
use beta1_common::catalogue::{
    Abri, ArmeDeBord, Catalogue, Categorie, Depannage, Electrique, Engin, Extinction, Fret, Fusee, Gabarit, IdBombe,
    IdConstruction, IdFormation, IdRessource, IdUnite, Motorisation, PontDuGenie, Recette, ReglesSante, Remise,
    Reparation, Traitement, TypeAeronef, TypeArme, TypeBombe, TypeConstruction, TypeFormation, TypeLieu, TypeNavire,
    TypeTrain, TypeUnite, UniteCompte, VueDeNuit,
};

use crate::apercus::Sujet;
use crate::commandement::{Ordre, distance};
use crate::constructions::face_aux_zombies;
use crate::exemples::BATIMENTS;
use crate::nombres::{arrondi, duree, nombre, precise, quantite};
use crate::textes::Textes;

/// Une rubrique de l'encyclopédie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rubrique {
    Unites,
    Aeronefs,
    Navires,
    Trains,
    Armes,
    Munitions,
    Constructions,
    Ressources,
    Zombies,
    Formations,
    Batiments,
    Lieux,
    Ordres,
}

impl Rubrique {
    /// Toutes, dans l'ordre des onglets.
    pub const TOUTES: [Rubrique; 13] = [
        Rubrique::Unites,
        Rubrique::Aeronefs,
        Rubrique::Navires,
        Rubrique::Trains,
        Rubrique::Armes,
        Rubrique::Munitions,
        Rubrique::Constructions,
        Rubrique::Ressources,
        Rubrique::Zombies,
        Rubrique::Formations,
        Rubrique::Batiments,
        Rubrique::Lieux,
        Rubrique::Ordres,
    ];

    /// Nom de son onglet.
    pub fn nom(self) -> &'static str {
        match self {
            Rubrique::Unites => "Unités",
            Rubrique::Aeronefs => "Aéronefs",
            Rubrique::Navires => "Navires",
            Rubrique::Trains => "Trains",
            Rubrique::Armes => "Armes",
            Rubrique::Munitions => "Munitions",
            Rubrique::Constructions => "Constructions",
            Rubrique::Ressources => "Ressources",
            Rubrique::Zombies => "Zombies",
            Rubrique::Formations => "Formations",
            Rubrique::Batiments => "Bâtiments",
            Rubrique::Lieux => "Lieux",
            Rubrique::Ordres => "Ordres",
        }
    }
}

/// Une entrée : sa rubrique, et son rang dans le catalogue (ou dans la liste de la rubrique).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Entree {
    pub rubrique: Rubrique,
    pub rang: u16,
}

pub(crate) fn entree(rubrique: Rubrique, rang: u16) -> Entree {
    Entree { rubrique, rang }
}

/// L'entrée d'un engin que montent les usines.
fn entree_engin(e: Engin) -> Entree {
    match e {
        Engin::Unite(x) => entree(Rubrique::Unites, x.0),
        Engin::Aeronef(x) => entree(Rubrique::Aeronefs, x.0),
        Engin::Navire(x) => entree(Rubrique::Navires, x.0),
    }
}

/// Image d'une fiche.
#[derive(Debug, Clone, PartialEq)]
pub enum Image {
    /// Modèle 3D, qui tourne.
    Modele(Sujet),
    /// Icône de la publication d'assets : (catégorie, identifiant).
    Icone(&'static str, String),
}

/// Une ligne d'une fiche ; `lien` : la fiche de ce qu'elle nomme.
#[derive(Debug, Clone, PartialEq)]
pub struct Ligne {
    pub nom: String,
    pub valeur: String,
    pub lien: Option<Entree>,
}

/// Des lignes sous un titre.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub titre: &'static str,
    pub lignes: Vec<Ligne>,
}

impl Section {
    fn new(titre: &'static str) -> Section {
        Section { titre, lignes: Vec::new() }
    }

    fn ligne(&mut self, nom: &str, valeur: impl Into<String>) {
        self.lignes.push(Ligne { nom: nom.to_owned(), valeur: valeur.into(), lien: None });
    }

    fn lien(&mut self, nom: impl Into<String>, valeur: impl Into<String>, lien: Entree) {
        self.lignes.push(Ligne { nom: nom.into(), valeur: valeur.into(), lien: Some(lien) });
    }
}

/// Une fiche.
#[derive(Debug, Clone, PartialEq)]
pub struct Fiche {
    pub nom: String,
    pub image: Option<Image>,
    pub description: Option<String>,
    /// Sections, jamais vides.
    pub sections: Vec<Section>,
}

/// De quoi écrire les fiches.
#[derive(Clone, Copy)]
pub struct Livre<'a> {
    pub c: &'a Catalogue,
    pub affichage: Option<&'a Affichage>,
    pub textes: &'a Textes,
}

/// Mètres par seconde, en km/h.
fn vitesse(ms: f32) -> String {
    format!("{} km/h", nombre((ms * 3.6).round()))
}

fn metres(m: f32) -> String {
    format!("{} m", nombre(m))
}

/// Combien de temps les `piles` d'un soldat font marcher ce qu'il a d'électrique : son optique (A-11), ses drones.
fn piles(s: &mut Section, u: &TypeUnite, piles: f32, r: &ReglesSante) {
    let usages = [
        (u.optique, r.piles_par_heure, "Piles de son optique", "de nuit"),
        (u.reconnaissance > 0.0, r.piles_drone_par_heure, "Piles de ses drones", "de vol"),
    ];
    for (_, usure, quoi, quand) in usages.into_iter().filter(|x| x.0 && x.1 > 0.0) {
        let tiennent = duree(piles / usure * 3600.0);
        s.ligne(quoi, format!("{tiennent} {quand} ; rechargées là où il y a du courant"));
    }
}

/// Quand un groupe à pied s'abrite de lui-même (D-02), selon les seuils de son chef.
fn abri(a: &Abri) -> String {
    let zombies = if a.menace < 2.0 { "zombie" } else { "zombies" };
    let menace = format!("dès {} {zombies} en chasse par homme", nombre(a.menace));
    if a.pertes < 1.0 {
        format!("{menace}, ou un seul après {} % de pertes", arrondi(a.pertes * 100.0))
    } else {
        menace
    }
}

/// Durée courte : « 45 s », « 2,5 s », puis « ≈ 5 min ».
fn temps(s: f32) -> String {
    if s < 90.0 { format!("{} s", nombre(s)) } else { duree(s) }
}

/// Ce que fait la charge d'une munition qui explose.
fn charge(s: &mut Section, b: &TypeBombe) {
    s.ligne("Rendement", rendement(b.charge.rendement));
    if let Some(n) = &b.nucleaire {
        s.ligne("Têtes", format!("{}, une cible chacune", n.tetes));
        s.ligne("Emploi", "sur un vote des joueurs");
    }
    if b.charge.hauteur > 0.0 {
        s.ligne("Explose à", distance(b.charge.hauteur));
    }
    if let Some(e) = &b.charge.eclats {
        s.ligne("Éclats", metres(e.rayon));
    }
    if let Some(r) = b.charge.incendiaire {
        s.ligne("Met le feu à", format!("{} autour, bâtiments compris", metres(r)));
    }
    if let Some(r) = b.charge.cratere {
        s.ligne("Cratère", format!("{} de rayon", metres(r)));
    }
    s.ligne("Bruit entendu à", distance(b.charge.bruit));
}

/// Ce qu'éclaire la fusée d'un obus (A-11).
fn fusee(s: &mut Section, f: &Fusee) {
    s.ligne("S'ouvre à", format!("{} de haut", distance(f.hauteur)));
    s.ligne("Éclaire", format!("la nuit, à {} : on y voit comme de jour", distance(f.rayon)));
    s.ligne("Brûle", temps(f.duree));
    s.ligne("Attire les zombies", format!("à {}", distance(f.attirance)));
}

/// Justesse d'une munition : ni un missile balistique, ni un largage d'eau. Guidée, elle l'est par un JTAC ou un aéronef qui
/// désigne au laser (D-02) ; une roquette tombe pareil dans les deux cas.
fn ecarts(s: &mut Section, b: &TypeBombe) {
    if b.eau.is_none() && b.nucleaire.as_ref().is_none_or(|n| n.balistique.is_none()) {
        let guidee = b.ecart_sans_guidage > b.precision;
        s.ligne(if guidee { "Écart avec guidage" } else { "Écart" }, format!("{} au plus", metres(b.precision)));
        if guidee {
            s.ligne("Écart sans guidage", format!("{} au plus", metres(b.ecart_sans_guidage)));
        }
        if b.tous_temps {
            s.ligne("Nuages", "larguée au travers");
        }
    }
}

/// Arme servie à deux (D-02) : où se tient le second, et ce que perd un tireur seul.
fn servie(s: &mut Section, x: &TypeArme) {
    let Some(v) = &x.servie else { return };
    s.ligne("Servie à deux", format!("le second à {} au plus", distance(v.portee)));
    if v.rechargement_seul > 1.0 {
        s.ligne("Rechargement, seul", temps(x.rechargement * v.rechargement_seul));
    }
    if v.precision_seul < 1.0 {
        s.ligne("Coups au but, seul", format!("{} % de ceux d'un binôme", arrondi(v.precision_seul * 100.0)));
    }
}

/// Ce que mouille une lance ou un largage (A-06).
fn extinction(s: &mut Section, e: &Extinction) {
    s.ligne("Mouille", format!("{} autour du point visé", metres(e.rayon)));
    s.ligne(if e.retardant { "Retardant actif" } else { "Mouillé pendant" }, duree(e.duree));
}

/// Un intervalle : « 2 à 4 s », ou une seule valeur.
fn entre(a: f32, b: f32, unite: &str) -> String {
    if a == b { format!("{} {unite}", nombre(a)) } else { format!("{} à {} {unite}", nombre(a), nombre(b)) }
}

/// Ce que voit la nuit qui n'a pas d'optique : « 50 m, 150 m sous la pleine lune » (A-11).
fn de_nuit(v: VueDeNuit) -> String {
    format!("{}, {} sous la pleine lune", metres(v.noire), metres(v.pleine_lune))
}

/// La vue la nuit de qui porte une arme ; avec une `optique` à piles, ce qu'il lui en reste sans elles.
fn tir_de_nuit(s: &mut Section, v: Option<VueDeNuit>, optique: bool) {
    let sans = v.map(de_nuit);
    s.ligne("Vise la nuit à", sans.clone().filter(|_| !optique).unwrap_or_else(|| "comme le jour".to_owned()));
    if let Some(x) = sans.filter(|_| optique) {
        s.ligne("Sans piles", x);
    }
}

/// Rendement : « 87 kg de TNT », « 100 kt de TNT ».
fn rendement(kg: f32) -> String {
    match kg {
        k if k >= 1e6 => format!("{} kt de TNT", nombre(k / 1e6)),
        k if k >= 1e3 => format!("{} t de TNT", nombre(k / 1e3)),
        k => format!("{} kg de TNT", nombre(k)),
    }
}

fn gabarit(g: Gabarit) -> &'static str {
    match g {
        Gabarit::Chasseur => "chasseur",
        Gabarit::GrosPorteur => "gros porteur",
    }
}

/// Ce qu'une unité fait de plus que les autres, sans qu'on le lui ordonne.
fn metier(s: &mut Section, u: &TypeUnite) {
    if u.commandement > 0.0 {
        s.ligne("Soutient le tir et le moral à", distance(u.commandement));
    }
    if u.guidage > 0.0 {
        s.ligne("Guide les frappes à", format!("{}, s'il voit le point visé", distance(u.guidage)));
    }
    if u.reconnaissance > 0.0 {
        s.ligne("Reconnaissance", distance(u.reconnaissance));
    }
    if u.respirateur {
        s.ligne("Appareil respiratoire", "la fumée ne l'intoxique pas");
    }
    if let Some(m) = &u.mecanicien {
        let gain = arrondi(m.gain * 100.0);
        s.ligne("Répare et entretient à", format!("{}, sans ordre et à l'arrêt", distance(m.portee)));
        s.ligne("Hâte le travail de", format!("{gain} % chacun, {} au plus par engin", m.equipe));
    }
}

/// Qui monte à bord d'un véhicule, qui le conduit, et ce qui leur arrive face aux zombies.
fn occupants(s: &mut Section, v: &Motorisation) {
    if v.places > 0 {
        s.ligne("Places", v.places.to_string());
    }
    if v.conducteur {
        s.ligne("Conduite", "un de ses passagers");
    }
    if v.soins {
        let par = if v.conducteur { "un infirmier à son bord" } else { "son équipage" };
        s.ligne("Soins à bord", format!("{par} panse et stabilise ses passagers blessés"));
    }
    match v.ouvert {
        None => s.ligne("Zombies au contact", "sans effet : il est fermé"),
        Some(x) if x.equipage == 0 => s.ligne("Zombies au contact", "à l'arrêt, ils mordent ses passagers"),
        Some(x) => {
            s.ligne("Zombies au contact", "à l'arrêt, ils mordent ses passagers, puis son équipage");
            s.ligne("Équipage", format!("{} ; mordu, il faut un passager pour conduire", x.equipage));
        }
    }
    if v.tireurs > 0 {
        s.ligne("Tirent sans descendre", format!("{} de ses passagers, à balles", v.tireurs));
    }
}

/// « 24,5 t ».
fn tonnes(kg: f32) -> String {
    format!("{} t", nombre(kg / 1000.0))
}

/// Ce qu'un aéronef transporte et largue de vivant ou de roulant, et son ravitaillement en vol (D-05).
fn transport(s: &mut Section, x: &TypeAeronef) {
    if let Some(v) = &x.soute {
        let plancher = format!("{} × {}", nombre(v.longueur), metres(v.largeur));
        s.ligne("Véhicules en soute", format!("{} au plus, sur {plancher}, sans fret", tonnes(v.masse)));
    }
    if let Some(t) = &x.treuil {
        let (descente, montee) = (temps(t.descente), temps(t.montee));
        s.ligne(
            "Treuil",
            format!("à {}, sans se poser : {descente} pour descendre, {montee} pour monter", metres(t.hauteur)),
        );
    }
    if let Some(e) = &x.elingue {
        let allure = format!("{} km/h", arrondi(e.vitesse * 3.6));
        s.ligne("Sous élingue", format!("un véhicule de {} au plus, à {allure}", tonnes(e.masse)));
    }
    if let Some(h) = &x.heliportage {
        let duree = format!("{} s", arrondi(h.chargement));
        s.ligne("Héliportage", format!("vide un porte-hélicoptères de ses formations à pied, {duree} pour embarquer"));
    }
    if let Some(p) = &x.saut {
        s.ligne("Parachutistes", format!("sautent à {}, un tous les {}", distance(p.hauteur), metres(p.intervalle)));
    }
    if let Some(e) = &x.ejection {
        let combien = match e.equipage.len() {
            1 => "son pilote s'éjecte".to_owned(),
            n => format!("ses {n} membres d'équipage s'éjectent"),
        };
        s.ligne("Panne sèche", format!("{combien}, à récupérer au sol"));
    }
    if let Some(r) = &x.ravitailleur {
        s.ligne("Ravitaille en vol", format!("{} à la fois, {} L/min chacun", r.tuyaux, arrondi(r.debit * 60.0)));
    }
    if x.perche {
        s.ligne("Perche", "fait le plein en vol auprès d'un ravitailleur en patrouille");
    }
}

fn fret(s: &mut Section, f: &Fret) {
    s.ligne("Fret", format!("{} kg, {} m³", arrondi(f.masse), nombre(f.volume / 1000.0)));
    if f.citerne > 0.0 {
        s.ligne("Citerne", format!("{} L", arrondi(f.citerne)));
    }
    if f.levage > 0.0 {
        s.ligne("Conteneur plein", format!("pris ou posé en {}", temps(f.levage)));
    }
}

impl Livre<'_> {
    /// Entrées d'une rubrique et leur nom, dans l'ordre de la liste.
    pub fn entrees(&self, r: Rubrique) -> Vec<(Entree, String)> {
        let nombre = match r {
            Rubrique::Unites => self.c.unites().len(),
            Rubrique::Aeronefs => self.c.aeronefs().len(),
            Rubrique::Navires => self.c.navires().len(),
            Rubrique::Trains => self.c.trains().len(),
            Rubrique::Armes => self.c.armes().len(),
            Rubrique::Munitions => self.c.bombes().len(),
            Rubrique::Constructions => self.c.constructions().len(),
            Rubrique::Ressources => self.c.ressources().len(),
            Rubrique::Zombies => self.c.zombies().len(),
            Rubrique::Formations => self.c.formations().len(),
            Rubrique::Batiments => BATIMENTS.len(),
            Rubrique::Lieux => self.c.categories_lieux().count(),
            Rubrique::Ordres => Ordre::TOUS.len(),
        };
        let mut v: Vec<_> = (0..nombre as u16).map(|k| entree(r, k)).map(|e| (e, self.nom(e))).collect();
        match r {
            // Rangés par genre dans leur liste.
            Rubrique::Batiments | Rubrique::Lieux | Rubrique::Ordres => {}
            // Du groupe au régiment ; des soldats aux véhicules.
            Rubrique::Formations => v.sort_by_cached_key(|(e, nom)| {
                (self.c.formation(IdFormation(e.rang)).map(|f| f.echelon as u8), tri(nom))
            }),
            Rubrique::Unites => v.sort_by_cached_key(|(e, nom)| {
                (self.c.unite(IdUnite(e.rang)).is_some_and(|u| u.vehicule.is_some()), tri(nom))
            }),
            _ => v.sort_by_cached_key(|(_, nom)| tri(nom)),
        }
        v
    }

    /// Nom d'une entrée.
    pub fn nom(&self, e: Entree) -> String {
        let (c, t, k) = (self.c, self.textes, usize::from(e.rang));
        let texte =
            |genre: &str, id: Option<&String>| id.map_or_else(String::new, |id| t.texte(&format!("{genre}-{id}")));
        match e.rubrique {
            Rubrique::Unites => t.nom_unite(c, e.rang),
            Rubrique::Aeronefs => t.nom_aeronef(c, e.rang),
            Rubrique::Navires => t.nom_navire(c, e.rang),
            Rubrique::Trains => t.nom_train(c, e.rang),
            Rubrique::Armes => texte("arme", c.armes().get(k).map(|a| &a.id)),
            Rubrique::Munitions => t.nom_bombe(c, e.rang),
            Rubrique::Constructions => t.nom_construction(c, e.rang),
            Rubrique::Ressources => t.nom_ressource(c, IdRessource(e.rang)),
            Rubrique::Zombies => texte("zombie", c.zombies().get(k).map(|z| &z.id)),
            Rubrique::Formations => texte("formation", c.formations().get(k).map(|f| &f.id)),
            Rubrique::Batiments => BATIMENTS.get(k).map_or("", |b| b.nom).to_owned(),
            Rubrique::Lieux => c.categories_lieux().nth(k).map_or_else(String::new, |id| t.nom_categorie(id)),
            Rubrique::Ordres => Ordre::TOUS.get(k).map_or("", |o| o.nom()).to_owned(),
        }
    }

    /// Description du mod, s'il en a une.
    fn description(&self, genre: &str, id: &str) -> Option<String> {
        self.textes.get(&format!("encyclopedie-{genre}-{id}")).map(str::to_owned)
    }

    /// Fiche d'une entrée ; `None` : elle n'est pas de ce catalogue.
    pub fn fiche(&self, e: Entree) -> Option<Fiche> {
        let (c, a, k) = (self.c, self.affichage, usize::from(e.rang));
        let modele = |s: Option<Sujet>| s.map(Image::Modele);
        let (image, description, sections) = match e.rubrique {
            Rubrique::Unites => {
                let u = c.unites().get(k)?;
                (modele(Sujet::unite(c, a, e.rang)), self.description("unite", &u.id), self.unite(e.rang, u))
            }
            Rubrique::Aeronefs => {
                let x = c.aeronefs().get(k)?;
                (modele(Sujet::aeronef(c, a, e.rang)), self.description("aeronef", &x.id), self.aeronef(x))
            }
            Rubrique::Navires => {
                let n = c.navires().get(k)?;
                (modele(Sujet::navire(c, a, e.rang)), self.description("navire", &n.id), self.navire(k)?)
            }
            Rubrique::Trains => {
                let x = c.trains().get(k)?;
                (modele(Sujet::train(c, e.rang)), self.description("train", &x.id), vec![train(x)])
            }
            Rubrique::Armes => {
                let x = c.armes().get(k)?;
                let sujet = Sujet::arme(c, a, e.rang).or_else(|| self.porteur(k));
                (modele(sujet), self.description("arme", &x.id), self.arme(e.rang, x))
            }
            Rubrique::Munitions => {
                let b = c.bombes().get(k)?;
                (modele(Sujet::bombe(c, IdBombe(e.rang))), self.description("bombe", &b.id), self.munition(e.rang, b))
            }
            Rubrique::Constructions => {
                let x = c.constructions().get(k)?;
                let sujet = Sujet::construction(c, a, e.rang);
                (modele(sujet), self.description("construction", &x.id), self.construction(x))
            }
            Rubrique::Ressources => {
                let r = c.ressources().get(k)?;
                let icone = Image::Icone("ressources", r.id.clone());
                let image = modele(Sujet::ressource(c, a, IdRessource(e.rang))).unwrap_or(icone);
                (Some(image), self.description("ressource", &r.id), self.ressource(IdRessource(e.rang)))
            }
            Rubrique::Zombies => {
                let z = c.zombies().get(k)?;
                (modele(Some(Sujet::zombie())), self.description("zombie", &z.id), self.zombie(k)?)
            }
            Rubrique::Formations => {
                let f = c.formations().get(k)?;
                let sujet = self.chef(IdFormation(e.rang), 0).and_then(|u| Sujet::unite(c, a, u.0));
                (modele(sujet), self.description("formation", &f.id), self.formation(IdFormation(e.rang))?)
            }
            Rubrique::Batiments => {
                let b = BATIMENTS.get(k)?;
                (modele(Some(Sujet::Batiment(b.id))), self.description("batiment", b.id), batiment(k)?)
            }
            Rubrique::Lieux => {
                let id = c.categories_lieux().nth(k)?;
                let sections = vec![
                    self.garnisons(k),
                    self.escales(k),
                    self.services(k),
                    self.logements(k),
                    self.electricite(k),
                    self.production(k),
                    self.travail(k),
                    self.arrivages(k),
                ];
                (Some(self.image_lieu(id)), self.description("lieu", id), sections)
            }
            Rubrique::Ordres => {
                let o = *Ordre::TOUS.get(k)?;
                let mut s = Section::new("Commande");
                s.ligne("Touche", o.touche());
                (
                    Some(Image::Icone("ordres", o.icone().to_owned())),
                    Some(crate::organigramme::majuscule(aide_ordre(o, false))),
                    vec![s],
                )
            }
        };
        let neuf = self.fabrication(|x| {
            let n = x.engin.filter(|n| entree_engin(n.quoi) == e)?;
            Some(format!("un par lot, avec un équipage de {}", n.equipage))
        });
        let sections = sections.into_iter().chain([neuf]).filter(|s| !s.lignes.is_empty()).collect();
        Some(Fiche { nom: self.nom(e), image, description, sections })
    }

    /// Ligne d'une quantité d'une ressource, liée à sa fiche.
    fn lien_ressource(&self, s: &mut Section, r: IdRessource, q: f32) {
        let unite = self.c.ressource(r).map(|t| t.unite);
        s.lien(self.textes.nom_ressource(self.c, r), precise(q, unite), entree(Rubrique::Ressources, r.0));
    }

    /// Ce qu'un moteur brûle : son carburant, `reservoir` litres au plus, et celui qui le remplace là où il manque.
    fn carburants(&self, s: &mut Section, (carburant, secours): (IdRessource, Option<IdRessource>), reservoir: f32) {
        self.lien_ressource(s, carburant, reservoir);
        if let Some(r) = secours {
            s.lien(self.textes.nom_ressource(self.c, r), "là où le sien manque", entree(Rubrique::Ressources, r.0));
        }
    }

    /// Ce qu'un dépanneur remorque, ou ce qu'un porte-char porte, et comment.
    fn depannage(&self, s: &mut Section, d: &Depannage) {
        let classes = d.classes.iter().filter_map(|i| self.c.itineraires().get(usize::from(i.0)));
        let noms: Vec<String> = classes.map(|i| self.textes.texte(&format!("itineraire-{}", i.id))).collect();
        let Some(p) = d.plateau else {
            s.ligne("Remorque", noms.join(", "));
            s.ligne("Attelle en", duree(d.attelage));
            s.ligne("Vitesse, un véhicule derrière lui", vitesse(d.vitesse));
            return;
        };
        s.ligne("Porte", noms.join(", "));
        s.ligne("Baisse ses rampes en", duree(d.attelage));
        s.ligne("Vitesse en charge", vitesse(d.vitesse));
        if let Some(i) = self.c.itineraires().get(usize::from(p.charge.0)) {
            s.ligne("Poids en charge, pour les ponts", format!("{} t", i.masse_t));
        }
    }

    /// Ce qu'un incinérateur ou une fosse commune fait des corps (A-16).
    fn traitement(&self, s: &mut Section, t: &Traitement) {
        s.ligne(
            if t.fosse() { "Corps mis en terre" } else { "Corps brûlés" },
            format!("{} par heure", arrondi(t.debit)),
        );
        if let Some(n) = t.capacite {
            s.ligne("Contient", format!("{} corps, puis il en faut une autre", arrondi(n as f32)));
            s.ligne("Démontage", "impossible une fois creusée");
        }
        s.ligne("Équipes", format!("cherchent les corps à {}", distance(t.portee)));
        s.ligne("Moral des équipes", format!("baisse {} fois plus vite qu'à ramasser les corps", nombre(t.moral)));
        if t.fumee > 0.0 {
            s.ligne("Fumée", format!("attire les zombies à {}, plus loin sous le vent", distance(t.fumee)));
        }
        if let Some((r, q)) = t.combustible {
            s.ligne("Pour chaque corps", "");
            self.lien_ressource(s, r, q);
        }
    }

    /// Section des entrées d'une rubrique que retient `garder` : (rang) → valeur affichée.
    fn renvois(&self, titre: &'static str, r: Rubrique, garder: impl Fn(u16) -> Option<String>) -> Section {
        let mut s = Section::new(titre);
        for (e, nom) in self.entrees(r) {
            if let Some(valeur) = garder(e.rang) {
                s.lien(nom, valeur, e);
            }
        }
        s
    }

    fn unite(&self, rang: u16, u: &TypeUnite) -> Vec<Section> {
        let (c, t) = (self.c, self.textes);
        let mut s = Section::new("Caractéristiques");
        match &u.vehicule {
            None => {
                s.ligne("Au pas", vitesse(u.vitesse_marche));
                s.ligne("À la course", vitesse(u.vitesse_course));
                if let Some(m) = c.marche().filter(|_| !u.civil) {
                    let vers = format!("dans un véhicule qui y va aussi, à {} au plus", distance(m.rayon));
                    s.ligne("Monte en véhicule", format!("pour aller à plus de {}, {vers}", distance(m.a_pied)));
                }
                s.ligne("Chef, abrite son groupe sans ordre", abri(&u.abri));
            }
            Some(v) => {
                s.ligne("Vitesse sur route", vitesse(u.vitesse_course));
                s.ligne("Vitesse hors route", vitesse(u.vitesse_marche));
                if let Some(i) = c.itineraires().get(usize::from(u.itineraire.0)) {
                    s.ligne("Itinéraire", t.texte(&format!("itineraire-{}", i.id)));
                    let part = |x: f32| format!("{} % de sa vitesse", arrondi(x * 100.0));
                    s.ligne("Hors route, sous une forte pluie", part(i.pluie));
                    s.ligne("Sur route, neige ou verglas", part(i.neige));
                }
                s.ligne("Longueur × largeur", format!("{} × {}", nombre(v.longueur), metres(v.largeur)));
                s.ligne("Masse", tonnes(v.masse));
                s.ligne("Profondeur d'eau au plus", metres(v.gue));
                occupants(&mut s, v);
                self.carburants(&mut s, (v.carburant, v.secours), v.reservoir);
                if v.consommation > 0.0 {
                    s.ligne("Autonomie", distance(v.reservoir / v.consommation));
                }
                s.ligne("Bruit entendu à", distance(v.portee_bruit));
                if let Some(f) = &v.fret {
                    fret(&mut s, f);
                }
                for &(r, q) in &v.dotation {
                    self.lien_ressource(&mut s, r, q);
                }
                if let Some(d) = &v.depannage {
                    self.depannage(&mut s, d);
                }
                if let Some(t) = &v.travaux {
                    s.ligne("Sur un chantier", format!("vaut {} bâtisseurs", t.bras));
                    s.ligne("À l'ouvrage", format!("{} L par heure", arrondi(t.consommation * 3600.0)));
                }
            }
        }
        if let Some(e) = c.eaux() {
            let largeur = format!("à gué, s'il a {} de large au plus", metres(e.gue));
            s.ligne("Cours d'eau", format!("{largeur} ; à {} % de sa vitesse", arrondi(e.allure * 100.0)));
        }
        if u.ravitaillement > 0.0 && !u.civil {
            let ou = format!("à un dépôt à moins de {}", distance(u.ravitaillement));
            s.ligne("À court et au calme", format!("va se refaire sans ordre {ou}, puis revient"));
        }
        metier(&mut s, u);
        if let Some(r) = u.reaffectation {
            let e = entree(Rubrique::Unites, r.0);
            s.lien(self.nom(e), "son poste à l'arrière, s'il est amputé", e);
        }
        if let Some(i) = &u.inventaire {
            let sac = i.sac.map_or(0.0, |x| x.masse);
            s.ligne("Charge portée", format!("{} kg", arrondi(i.porte.masse + sac)));
            if let Some(r) = c.sante() {
                piles(&mut s, u, i.provisions.piles, r);
            }
            if i.provisions.sacs > 0.0 {
                s.ligne("Sacs mortuaires", format!("{}, un par corps ramassé", arrondi(i.provisions.sacs)));
            }
        }
        let mut armes = Section::new("Armement");
        for d in &u.armes {
            let e = entree(Rubrique::Armes, d.arme.0);
            let coups: u32 = d.coups.iter().sum();
            let pour = if d.a_passer { ", pour le tireur qu'il seconde" } else { "" };
            let unite = if c.arme(d.arme).is_some_and(|a| a.lance()) { "L" } else { "coups" };
            armes.lien(self.nom(e), format!("{} {unite}{pour}", arrondi(coups as f32)), e);
        }
        if !u.armes.is_empty() {
            tir_de_nuit(&mut armes, u.vue_de_nuit, u.optique);
        }
        let id = IdUnite(rang);
        let batit = self.renvois("Peut bâtir", Rubrique::Constructions, |k| {
            c.construction(IdConstruction(k)).filter(|x| x.batisseurs.contains(&id)).map(|x| duree(x.duree))
        });
        let formations = self.renvois("Dans les formations", Rubrique::Formations, |k| {
            let n = c.formation(IdFormation(k))?.membres.iter().filter(|m| **m == id).count();
            (n > 0).then(|| format!("×{n}"))
        });
        let mut reparation = Section::new("Réparation en atelier");
        if let Some(v) = &u.vehicule {
            self.reparation(&mut reparation, &v.reparation);
        }
        let instruction = self.renvois("Peut s'instruire pour devenir", Rubrique::Formations, |k| {
            let i = c.formation(IdFormation(k))?.instruction.as_ref()?;
            i.depuis.contains(&id).then(|| duree(i.duree))
        });
        let amputes = self.renvois("Poste à l'arrière des amputés", Rubrique::Unites, |k| {
            c.unite(IdUnite(k)).filter(|x| x.reaffectation == Some(id)).map(|_| String::new())
        });
        vec![s, armes, reparation, batit, formations, instruction, amputes]
    }

    fn aeronef(&self, x: &TypeAeronef) -> Vec<Section> {
        let mut s = Section::new("Caractéristiques");
        s.ligne("Croisière", format!("{} à {}", vitesse(x.vitesse), distance(x.hauteur_croisiere)));
        match &x.voilure_fixe {
            None if x.catapulte => s.ligne("Décollage", "par catapulte, de partout ; redescend sous parachute"),
            None => s.ligne("Décollage", "vertical, de partout"),
            Some(v) => {
                let sol = if v.sommaire { "en dur ou sommaire" } else { "en dur" };
                s.ligne("Décollage", format!("piste {sol} de {}", metres(v.roulage)));
                s.ligne("Emplacement", gabarit(v.gabarit));
                if v.embarque {
                    s.ligne("Porte-avions", "catapulté, apponte");
                }
            }
        }
        if x.places > 0 {
            s.ligne("Places", x.places.to_string());
        }
        self.carburants(&mut s, (x.carburant, x.secours), x.reservoir);
        if x.consommation > 0.0 {
            s.ligne("Autonomie", duree(x.reservoir / x.consommation));
        }
        s.ligne("Bruit entendu à", distance(x.portee_bruit));
        if let Some(v) = x.voilure_fixe.as_ref().filter(|v| v.portee_bruit > x.portee_bruit) {
            s.ligne("Au décollage et à l'atterrissage", format!("entendu à {}", distance(v.portee_bruit)));
        }
        if x.guidage > 0.0 {
            s.ligne("Guide les frappes à", format!("{}, en vol", distance(x.guidage)));
        }
        if x.reconnaissance > 0.0 {
            s.ligne("Reconnaissance", distance(x.reconnaissance));
        }
        if x.plafond > 0.0 {
            s.ligne("Voit le sol", format!("sous un plafond d'au moins {}", distance(x.plafond)));
        }
        if let Some(f) = &x.fret {
            fret(&mut s, f);
        }
        if let Some(l) = &x.largage {
            s.ligne("Largage", format!("plateformes de {} kg à {}", arrondi(l.charge), distance(l.hauteur)));
        }
        transport(&mut s, x);
        if let Some(e) = &x.ecopage {
            s.ligne("Écope", format!("en vol, sur {} d'eau libre", metres(e.longueur)));
            s.ligne("Plan d'eau", format!("à {} au plus de la ligne à arroser", distance(e.rayon)));
        }
        let mut chargements = Section::new("Chargements");
        for ch in &x.chargements {
            let nom = self.textes.texte(&format!("chargement-{}", ch.id));
            match ch.bombe {
                Some(b) => chargements.lien(nom, format!("×{}", ch.nombre), entree(Rubrique::Munitions, b.0)),
                None => chargements.ligne(&nom, "des passagers ou du fret, avec lui seul"),
            }
        }
        let mut armes = Section::new("Armes de bord");
        self.armes_de_bord(&mut armes, &x.armes);
        if !x.armes.is_empty() {
            tir_de_nuit(&mut armes, x.vue_de_nuit, false);
        }
        let mut entretien = Section::new("Entretien, dans une base aérienne tenue ou sur un navire");
        if let Some(e) = &x.entretien {
            entretien.ligne("Dû après", format!("{} de vol", duree(e.intervalle)));
            for (r, q) in &e.travail.cout {
                self.lien_ressource(&mut entretien, *r, *q);
            }
            entretien.ligne("Durée", format!("{} au plus, selon ce qu'il a volé", duree(e.travail.duree)));
        }
        let mut reparation = Section::new("Réparation, là où on l'entretient");
        self.reparation(&mut reparation, &x.reparation);
        vec![s, chargements, armes, entretien, reparation]
    }

    /// Ce que coûte la réparation d'une barre de vie entière, et sa durée.
    fn reparation(&self, s: &mut Section, x: &Reparation) {
        for (r, q) in &x.cout {
            self.lien_ressource(s, *r, *q);
        }
        s.ligne("Durée", format!("{}, d'une barre de vie vide", duree(x.duree)));
    }

    /// Les armes de bord d'un aéronef ou d'un navire, une ligne chacune, avec leur dotation.
    fn armes_de_bord(&self, s: &mut Section, armes: &[ArmeDeBord]) {
        for x in armes {
            let e = entree(Rubrique::Armes, x.dotation.arme.0);
            let coups: u32 = x.dotation.coups.iter().sum();
            s.lien(self.nom(e), format!("{} coups", arrondi(coups as f32)), e);
        }
    }

    /// Ce que consomme chaque opération là où l'on opère (`lits` : combien de blessés à la fois) ; vide ailleurs (A-18).
    fn operation(&self, lits: u16) -> Section {
        let mut s = Section::new("Par opération");
        let Some(r) = self.c.sante().filter(|_| lits > 0) else { return s };
        for (ressource, q) in [
            (r.materiel, r.materiel_chirurgie),
            (r.medicaments, r.medicaments_chirurgie),
            (r.sang, r.sang_chirurgie),
            (r.eau, r.eau_chirurgie),
        ] {
            self.lien_ressource(&mut s, ressource, q);
        }
        s
    }

    fn navire(&self, k: usize) -> Option<Vec<Section>> {
        let n = self.c.navires().get(k)?;
        let mut s = Section::new("Caractéristiques");
        s.ligne("Vitesse", format!("{} nœuds", nombre((n.vitesse * 1.944).round())));
        s.ligne("Longueur × largeur", format!("{} × {}", nombre(n.longueur), metres(n.largeur)));
        s.ligne("Tirant d'eau", metres(n.tirant_eau));
        let places = [
            ("Unités à pied", n.passagers),
            ("Dont colons", n.colons),
            ("Véhicules", n.vehicules),
            ("Embarcations", n.embarcations),
        ];
        for (nom, x) in places {
            if x > 0 {
                s.ligne(nom, format!("{x} au plus"));
            }
        }
        if n.embarcation {
            s.ligne("Débarquement", "s'échoue sur la grève");
            if n.charge > 0.0 {
                s.ligne("Stocks par rotation", format!("{} kg", arrondi(n.charge)));
            }
        } else if n.charge > 0.0 {
            let tonnes = format!("{} t", arrondi(n.charge / 1000.0));
            let quoi = Some(crate::fret::nature(n.cargaison)).filter(|x| !x.is_empty());
            s.ligne("Fret", [Some(tonnes.as_str()), quoi].into_iter().flatten().collect::<Vec<_>>().join(", "));
        }
        if n.mer > 0.0 {
            let quoi = if n.embarcation { "rien n'y débarque" } else { "rien n'y apponte" };
            s.ligne("Mer forte", format!("{quoi} au-delà de {} de vagues", metres(n.mer)));
        }
        if let Some(p) = &n.pont {
            let quoi = if p.avions { "hélicoptères et avions embarqués" } else { "hélicoptères" };
            s.ligne("Pont d'envol", format!("{} places, {quoi}", p.spots.len()));
        }
        if n.lits > 0 {
            s.ligne("Hôpital de bord", format!("{} blessés opérés à la fois, avec ses fournitures", n.lits));
        }
        if let Some(p) = &n.propulsion {
            self.lien_ressource(&mut s, p.carburant, p.reservoir);
            s.ligne("Autonomie", distance(p.autonomie(p.reservoir) as f32));
        } else {
            s.ligne("Propulsion", "nucléaire, sans carburant");
        }
        if let Some(r) = &n.ravitailleur {
            let debit = arrondi(r.debit * 3.6);
            s.ligne("Ravitaille à la mer", format!("les navires à {}, {debit} t par heure", distance(r.portee)));
        }
        let mut armes = Section::new("Armes");
        if let Some(x) = &n.canon {
            let e = entree(Rubrique::Armes, x.arme.0);
            armes.lien(self.nom(e), format!("{} obus", arrondi(f32::from(x.dotation))), e);
        }
        self.armes_de_bord(&mut armes, &n.armes);
        if !n.armes.is_empty() {
            armes.ligne("Tir des armes de bord", "sans ordre, chacune de son côté");
            tir_de_nuit(&mut armes, None, false);
        }
        // Par la haute mer (G-01).
        s.ligne("Vers un autre territoire", if n.embarcation { "à bord d'un navire" } else { "par la haute mer" });
        s.ligne("Bruit entendu à", distance(n.portee_bruit));
        s.ligne(
            "Avarié par une explosion",
            format!("va à {} % de sa vitesse, sans haute mer", arrondi(n.allure_avarie * 100.0)),
        );
        let mut reparation = Section::new("Réparation, arrêté à un port tenu");
        self.reparation(&mut reparation, &n.reparation);
        Some(vec![s, armes, self.operation(n.lits), reparation])
    }

    /// Modèle à montrer pour l'arme `k` sans modèle à elle (canon, coaxiale) : ce qui la porte, le
    /// premier du catalogue, un soldat d'abord.
    fn porteur(&self, k: usize) -> Option<Sujet> {
        let c = self.c;
        let porte = |u: &TypeUnite| u.armes.iter().any(|d| !d.a_passer && usize::from(d.arme.0) == k);
        let unite = |pied: bool| c.unites().iter().position(|u| u.vehicule.is_none() == pied && porte(u));
        let a_bord = |armes: &[ArmeDeBord]| armes.iter().any(|d| usize::from(d.dotation.arme.0) == k);
        let aeronef = || c.aeronefs().iter().position(|a| a_bord(&a.armes));
        let canon = |n: &TypeNavire| n.canon.is_some_and(|x| usize::from(x.arme.0) == k);
        let navire = || c.navires().iter().position(|n| canon(n) || a_bord(&n.armes));
        if let Some(u) = unite(true).or_else(|| unite(false)) {
            return Sujet::unite(c, self.affichage, u as u16);
        }
        match aeronef() {
            Some(a) => Sujet::aeronef(c, self.affichage, a as u16),
            None => Sujet::navire(c, self.affichage, navire()? as u16),
        }
    }

    fn arme(&self, rang: u16, x: &TypeArme) -> Vec<Section> {
        let c = self.c;
        let mut s = Section::new("Caractéristiques");
        // Un coup de lance à incendie est un litre d'eau.
        let coups = if x.lance() { "L" } else { "coups" };
        match &x.indirect {
            None => {
                s.ligne("Portée", distance(x.portee));
                if !x.lance() {
                    s.ligne("Sur un zombie qui erre", distance(x.portee_errants));
                }
                if x.rafale[1] > 1 {
                    s.ligne("Rafale", entre(f32::from(x.rafale[0]), f32::from(x.rafale[1]), coups));
                    s.ligne("Cadence", format!("{} {coups} par minute", arrondi(60.0 / x.intervalle.max(0.01))));
                }
            }
            Some(i) => {
                s.ligne("Portée", format!("{} à {}", distance(i.portee_min), distance(i.portee_max)));
                s.ligne("Tir", "indirect, sur ordre");
                s.ligne("Mise en batterie", temps(i.mise_en_batterie));
                s.ligne("Entre deux coups", entre(x.pause[0], x.pause[1], "s"));
            }
        }
        s.ligne("Chargeur", format!("{} {coups}", x.chargeur));
        if x.rechargement > 0.0 {
            s.ligne("Rechargement", temps(x.rechargement));
        }
        servie(&mut s, x);
        s.ligne("Bruit entendu à", distance(x.portee_bruit));
        if let Some(e) = x.munitions.first().and_then(|m| m.extinction.as_ref()) {
            extinction(&mut s, e);
        }
        if x.tuyaux > 0.0 {
            s.ligne("Prend son eau à", format!("un engin arrêté à {} au plus", distance(x.tuyaux)));
        }
        if x.groupe_min > 1 {
            s.ligne("Ne tire que sur", format!("{} zombies au moins", x.groupe_min));
        }
        let mut m = Section::new("Munitions");
        for y in &x.munitions {
            let effet = match (y.obus, y.incendiaire, y.rayon_effet > 0.0) {
                (_, true, _) => "incendiaire".to_owned(),
                (None, _, true) => format!("explose, {}", metres(y.rayon_effet)),
                _ => String::new(),
            };
            let lien = match y.obus {
                Some(b) => entree(Rubrique::Munitions, b.0),
                None => entree(Rubrique::Ressources, y.ressource.0),
            };
            m.lien(self.textes.nom_ressource(c, y.ressource), effet, lien);
        }
        let unites = self.renvois("Portée par", Rubrique::Unites, |k| {
            c.unite(IdUnite(k))
                .filter(|u| u.armes.iter().any(|d| !d.a_passer && d.arme.0 == rang))
                .map(|_| String::new())
        });
        let a_bord = |armes: &[ArmeDeBord]| {
            let n = armes.iter().filter(|d| d.dotation.arme.0 == rang).count();
            (n > 0).then(|| format!("×{n}"))
        };
        let aeronefs =
            self.renvois("À bord de", Rubrique::Aeronefs, |k| a_bord(&c.aeronefs().get(usize::from(k))?.armes));
        let marine =
            self.renvois("À bord des navires", Rubrique::Navires, |k| a_bord(&c.navires().get(usize::from(k))?.armes));
        let navires = self.renvois("Canon de", Rubrique::Navires, |k| {
            let canon = c.navires().get(usize::from(k))?.canon.filter(|x| x.arme.0 == rang)?;
            Some(format!("{} obus", arrondi(f32::from(canon.dotation))))
        });
        vec![s, m, unites, aeronefs, marine, navires]
    }

    fn munition(&self, rang: u16, b: &TypeBombe) -> Vec<Section> {
        let c = self.c;
        let mut s = Section::new("Caractéristiques");
        match &b.eau {
            Some(e) => {
                s.ligne("Verse", format!("{} L", arrondi(e.litres)));
                s.ligne("Largué à", distance(e.hauteur));
                extinction(&mut s, &e.extinction);
            }
            None => match &b.fusee {
                Some(f) => fusee(&mut s, f),
                None => charge(&mut s, b),
            },
        }
        ecarts(&mut s, b);
        let mut stock = Section::new("En stock");
        let e = entree(Rubrique::Ressources, b.munition.0);
        stock.lien(self.nom(e), String::new(), e);
        let aeronefs = self.renvois("Sous les ailes de", Rubrique::Aeronefs, |k| {
            let a = c.aeronefs().get(usize::from(k))?;
            a.chargements.iter().find(|x| x.bombe.is_some_and(|b| b.0 == rang)).map(|x| format!("×{}", x.nombre))
        });
        let armes = self.renvois("Tirée par", Rubrique::Armes, |k| {
            let a = c.armes().get(usize::from(k))?;
            a.munitions.iter().any(|m| m.obus.is_some_and(|o| o.0 == rang)).then(String::new)
        });
        vec![s, stock, aeronefs, armes]
    }

    /// Ce que fait une installation électrique, qui puise aux dépôts à moins de `portee` m.
    fn electrique(&self, s: &mut Section, e: Electrique, portee: f32) {
        let depot = format!("d'un dépôt à {} au plus", distance(portee));
        let par_heure = |s: &mut Section, r: IdRessource, q: f32, suite: String| {
            let q = precise(q, self.c.ressource(r).map(|t| t.unite));
            let nom = self.textes.nom_ressource(self.c, r);
            s.lien(nom, format!("{q} par heure, {suite}"), entree(Rubrique::Ressources, r.0));
        };
        match e {
            Electrique::Groupe(g) => {
                s.ligne("Alimente", format!("les installations à {} au plus", distance(g.rayon)));
                par_heure(s, g.ressource, g.par_heure, depot);
            }
            Electrique::Eclairage(e) => {
                s.ligne("Éclaire", format!("la nuit, à {} : on y voit comme de jour", distance(e.rayon)));
                s.ligne("Attire les zombies", format!("à {}", distance(e.attirance)));
            }
            Electrique::Eau(e) => {
                par_heure(
                    s,
                    e.potable,
                    e.par_heure,
                    format!("{} au plus dans ses cuves", precise(e.cuves, Some(UniteCompte::Litre))),
                );
                s.ligne("Pompe", format!("l'eau douce à {} au plus", distance(e.portee)));
                par_heure(s, e.brute, e.par_heure, format!("loin de l'eau douce, {depot}"));
            }
        }
        if e.consomme() {
            s.ligne("Courant", "de sa région, ou d'un groupe électrogène");
        }
    }

    fn construction(&self, x: &TypeConstruction) -> Vec<Section> {
        let mut s = Section::new("Caractéristiques");
        s.ligne(
            "Catégorie",
            match x.categorie {
                Categorie::Defenses => "défenses",
                Categorie::Franchissement => "franchissement",
                Categorie::Soutien => "soutien",
            },
        );
        s.ligne("Longueur × largeur", format!("{} × {}", nombre(x.longueur), metres(x.largeur)));
        s.ligne(if x.terrassement.is_some_and(|t| t.creuse) { "Profondeur" } else { "Hauteur" }, metres(x.hauteur));
        if x.niveaux > 1 {
            s.ligne("Empilable", format!("{} niveaux", x.niveaux));
        }
        s.ligne(
            "Passage",
            match (x.franchissable, x.obstacle.porte) {
                (true, _) => "libre",
                (_, true) => "libre, sauf aux zombies",
                _ => "fermé",
            },
        );
        if let Some(f) = self.c.zombies().first().and_then(|z| face_aux_zombies(x, z)) {
            s.ligne("Zombies", f);
        }
        let au_feu = Some(x.solidite.feu).filter(|m| *m > 0.0).map(|m| format!("brûle en {}", duree(m * 60.0)));
        s.ligne("Au feu", au_feu.unwrap_or_else(|| "ne brûle pas".to_owned()));
        if let Some(rayon) = x.depot {
            s.ligne("Dépôt", format!("sert les unités à {}", distance(rayon)));
        }
        if let Some(e) = &x.emplacement {
            s.ligne("Accueille", format!("un avion, gabarit {}", gabarit(e.gabarit)));
            let sol = if e.gabarit == Gabarit::GrosPorteur { "en dur ou sommaire" } else { "en dur" };
            s.ligne("Piste", format!("{sol}, à {} au plus", distance(e.portee)));
        }
        if let Some(p) = &x.piste {
            s.ligne("Bout à bout", "ses tronçons font une piste");
            s.ligne("Se pose", format!("sur un sol presque plat : {} de dénivelé au plus", metres(p.denivele)));
        }
        if let Some(h) = &x.hopital {
            s.ligne("Blessés opérés à la fois", h.lits.to_string());
            s.ligne("Prend les blessés à", distance(h.rayon));
        }
        if let Some(l) = &x.logement {
            s.ligne("Abrite", format!("{} personnes, à {} au plus", l.places, metres(l.rayon)));
            s.ligne("Par temps froid", "chauffée au bois d'un dépôt à portée");
            if let Some(repas) = self.c.repas_chaud() {
                let nom = self.textes.nom_ressource(self.c, repas.ressource);
                let r = entree(Rubrique::Ressources, repas.ressource.0);
                s.lien(nom, "d'un dépôt à portée : on y mange chaud, et on garde ses rations", r);
            }
        }
        if let Some(a) = &x.atelier {
            s.ligne("Répare", format!("{} véhicules à la fois, à {} au plus", a.postes, metres(a.rayon)));
            s.ligne("Pièces", format!("d'un dépôt à {} au plus", distance(x.portee_materiaux)));
        }
        if let Some(p) = &x.poste {
            s.ligne("On s'y poste", format!("à {} au plus, à {} du sol", p.places, metres(p.hauteur)));
        }
        if let Some(e) = x.electrique {
            self.electrique(&mut s, e, x.portee_materiaux);
        }
        if let Some(t) = &x.traitement {
            self.traitement(&mut s, t);
        }
        match x.pont {
            Some(PontDuGenie::Assaut) => s.ligne("Se pose", "ses deux bouts sur la terre ferme"),
            Some(PontDuGenie::Flottant) => s.ligne("Se pose", "sur l'eau, module après module depuis la berge"),
            None => {}
        }
        match x.remise {
            Some(Remise::Cratere) => s.ligne("Une fois bâti", "les cratères de son emprise sont comblés"),
            Some(Remise::Pont) => s.ligne("Une fois bâti", "le pont est remis en état"),
            Some(Remise::Gravats) => s.ligne("Une fois bâti", "les gravats de son emprise sont dégagés"),
            Some(Remise::Epaves) => s.ligne("Une fois bâti", "les épaves de son emprise sont tirées de côté"),
            Some(Remise::Mairie) => s.ligne("Une fois bâti", "la mairie en ruine se dresse de nouveau"),
            Some(Remise::Voie) => s.ligne("Une fois bâti", "la voie ferrée se rouvre, son cratère comblé"),
            None => {}
        }
        let mut chantier = Section::new("Chantier");
        for (r, q) in &x.cout {
            self.lien_ressource(&mut chantier, *r, *q);
        }
        if x.cout.is_empty() {
            chantier.ligne("Matériaux", "terre, prise sur place");
        }
        chantier.ligne("Bâtisseurs", format!("{} au moins, le double au plus", x.batisseurs_min));
        let engin = |b: &IdUnite| self.c.unite(*b).is_some_and(|u| u.vehicule.is_some());
        if x.batisseurs.iter().any(engin) {
            chantier.ligne("Engins", "chacun vaut plusieurs bâtisseurs, sans limite de nombre");
        }
        if x.levage {
            chantier.ligne("Grue", "indispensable pour la bâtir et la démonter");
        }
        if !x.regiments.is_empty() {
            chantier.ligne("Réservé à", self.textes.noms_regiments(self.c, &x.regiments));
        }
        chantier.ligne("Durée", format!("{}, moitié moins avec le double", duree(x.duree)));
        let batisseurs =
            self.renvois("Bâtie par", Rubrique::Unites, |k| x.batisseurs.contains(&IdUnite(k)).then(String::new));
        vec![s, self.operation(x.hopital.map_or(0, |h| h.lits)), chantier, batisseurs]
    }

    fn ressource(&self, r: IdRessource) -> Vec<Section> {
        let c = self.c;
        let Some(x) = c.ressource(r) else { return Vec::new() };
        let mut s = Section::new("Caractéristiques");
        let compte = match x.unite {
            UniteCompte::Litre => "au litre",
            UniteCompte::Kilogramme => "au kilogramme",
            UniteCompte::Piece => "à la pièce",
        };
        s.ligne("Se compte", compte);
        let kilo = Some(UniteCompte::Kilogramme);
        if x.unite != UniteCompte::Kilogramme {
            s.ligne(
                "Masse",
                if x.masse < 0.1 { format!("{} g", arrondi(x.masse * 1000.0)) } else { precise(x.masse, kilo) },
            );
        }
        if x.unite != UniteCompte::Litre {
            s.ligne(
                "Volume",
                if x.volume < 0.1 { "moins de 0,1 L".to_owned() } else { precise(x.volume, Some(UniteCompte::Litre)) },
            );
        }
        if x.feu > 0.0 {
            s.ligne("Dans un dépôt en feu", format!("{} % brûlent chaque minute", arrondi(100.0 * x.feu)));
        }
        let quantite = |q: f32| quantite(q, Some(x.unite));
        let armes = self.renvois("Tirée par", Rubrique::Armes, |k| {
            c.armes().get(usize::from(k))?.munitions.iter().any(|m| m.ressource == r).then(String::new)
        });
        let bombes =
            self.renvois("Munition", Rubrique::Munitions, |k| (c.bombe(IdBombe(k))?.munition == r).then(String::new));
        let brule = |(carburant, secours): (IdRessource, Option<IdRessource>), reservoir: f32| {
            let depannage = (secours == Some(r)).then(|| "en secours".to_owned());
            if carburant == r { Some(quantite(reservoir)) } else { depannage }
        };
        let mut moteurs = self.renvois("Carburant de", Rubrique::Unites, |k| {
            let v = c.unite(IdUnite(k))?.vehicule.as_ref()?;
            brule((v.carburant, v.secours), v.reservoir)
        });
        let aeronefs = self.renvois("", Rubrique::Aeronefs, |k| {
            let a = c.aeronefs().get(usize::from(k))?;
            brule((a.carburant, a.secours), a.reservoir)
        });
        let chantiers = self.renvois("Matériau de", Rubrique::Constructions, |k| {
            let x = c.construction(IdConstruction(k))?;
            x.cout.iter().find(|m| m.0 == r).map(|m| quantite(m.1))
        });
        moteurs.lignes.extend(aeronefs.lignes);
        vec![s, self.vivre(r), self.origine(r), armes, bombes, moteurs, chantiers, self.emplois(r)]
    }

    /// Ce qu'on en boit, mange ou brûle pour vivre, et ce qu'elle soigne (A-17, A-18).
    fn vivre(&self, r: IdRessource) -> Section {
        let mut s = Section::new("Vivre et se soigner");
        let q = |q: f32| precise(q, self.c.ressource(r).map(|x| x.unite));
        let part = |x: f32| format!("{} %", arrondi(x * 100.0));
        if let Some(c) = self.c.colons().filter(|c| c.vivres == r) {
            s.ligne("Un repas de colon", q(c.repas));
        }
        let Some(x) = self.c.sante() else { return s };
        if r == x.eau {
            s.ligne("Bue par prise", q(x.eau_par_prise));
        }
        if r == x.eau_douteuse && r != x.eau {
            s.ligne("Bue par grande soif", "sans eau potable à portée");
            s.ligne("Rend malade", format!("{} de ceux qui en boivent", part(x.maladie_eau)));
        }
        let soins = [
            (x.medicaments, "Soigne un malade", x.medicaments_maladie),
            (x.materiel, "Panse un blessé léger", x.materiel_legere),
            (x.medicaments, "Opère un blessé grave", x.medicaments_chirurgie),
            (x.materiel, "Opère un blessé grave", x.materiel_chirurgie),
            (x.sang, "Opère un blessé grave", x.sang_chirurgie),
            (x.bois, "Chauffe quelqu'un à l'abri", x.bois_par_heure),
        ];
        for (_, quoi, combien) in soins.into_iter().filter(|x| x.0 == r) {
            s.ligne(quoi, if r == x.bois { format!("{} par heure", q(combien)) } else { q(combien) });
        }
        for (_, protection) in [(x.vetements, x.protection_vetements), (x.couvertures, x.protection_couvertures)]
            .iter()
            .filter(|x| x.0 == r)
        {
            s.ligne("Protège du froid", part(*protection));
        }
        s
    }

    /// Noms des types de lieux que retient `garder`.
    fn noms_des_types(&self, garder: impl Fn(&TypeLieu) -> bool) -> String {
        let noms: Vec<String> = self.c.lieux().iter().filter(|t| garder(t)).map(|t| self.nom_du_type(t)).collect();
        noms.join(", ")
    }

    /// Les recettes que retient `rendu`, qui dit ce qu'un lot en donne : où, en combien de temps, et ce qu'il y faut (A-09).
    fn fabrication(&self, rendu: impl Fn(&Recette) -> Option<String>) -> Section {
        let mut s = Section::new("Production");
        for (k, x) in self.c.recettes().iter().enumerate() {
            let Some(lot) = rendu(x) else { continue };
            let sites = self.noms_des_types(|t| t.recettes.iter().any(|f| usize::from(f.0) == k));
            s.ligne(&sites, format!("{lot}, {}", temps(x.duree)));
            for &(i, q) in &x.intrants {
                self.lien_ressource(&mut s, i, q);
            }
        }
        s
    }

    /// D'où vient une ressource que la France produit ou reçoit (A-09, G-03) : par lot, ce qu'il en sort et ce
    /// qu'il y faut ; les arrivages.
    fn origine(&self, r: IdRessource) -> Section {
        let mut s = self.fabrication(|x| {
            let &(_, q) = x.produits.iter().find(|p| p.0 == r)?;
            Some(format!("{} par lot", self.textes.compte(self.c, r, q)))
        });
        let recue = |t: &TypeLieu| t.arrivages.as_ref().is_some_and(|a| a.stocks.iter().any(|x| x.0 == r));
        if self.c.lieux().iter().any(recue) {
            s.ligne("Importée", self.noms_des_types(recue));
        }
        s
    }

    /// Ce qu'une ressource sert à produire, ressources puis engins neufs, et combien il en faut par lot (A-09).
    fn emplois(&self, r: IdRessource) -> Section {
        let unite = self.c.ressource(r).map(|x| x.unite);
        let par_lot = |e: Entree| {
            let fait = |x: &&Recette| {
                x.produits.iter().any(|p| entree(Rubrique::Ressources, p.0.0) == e)
                    || x.engin.is_some_and(|n| entree_engin(n.quoi) == e)
            };
            let q = |x: &Recette| x.intrants.iter().find(|i| i.0 == r).map(|i| i.1);
            let q = self.c.recettes().iter().filter(fait).find_map(q)?;
            Some(format!("{} par lot", precise(q, unite)))
        };
        let mut s = Section::new("Sert à produire");
        for rubrique in [Rubrique::Ressources, Rubrique::Unites, Rubrique::Aeronefs, Rubrique::Navires] {
            s.lignes.extend(self.renvois("", rubrique, |k| par_lot(entree(rubrique, k))).lignes);
        }
        s
    }

    fn zombie(&self, k: usize) -> Option<Vec<Section>> {
        let z = self.c.zombies().get(k)?;
        // Du tick à la seconde.
        let ticks = |n: u32| temps(n as f32 / beta1_common::protocol::TICKS_PER_SECOND as f32);
        let mut s = Section::new("Comportement");
        s.ligne("Errance", vitesse(z.vitesse_errance));
        s.ligne("Course", vitesse(z.vitesse_course));
        s.ligne("Dans l'eau", format!("{} % de sa vitesse", arrondi(z.facteur_eau * 100.0)));
        s.ligne("Voit à, à découvert", distance(z.portee_vue));
        s.ligne("Voit à, en ville", distance(z.portee_vue_ville));
        s.ligne("Voit à, la nuit", de_nuit(z.vue_de_nuit));
        s.ligne("Sent à", metres(z.rayon_odorat));
        s.ligne("Attiré par la fumée d'un incendie à", distance(z.rayon_fumee));
        s.ligne("Le vent porte la fumée", format!("jusqu'au double, dès {}", vitesse(z.vent_fumee)));
        let part = format!("{} % d'entre eux par minute", arrondi(z.migration * 100.0));
        s.ligne("Loin de nous, avancent vers le bruit", part);
        s.ligne("Oublie une proie perdue après", ticks(z.memoire_proie));
        s.ligne("Donne l'alerte autour de lui à", metres(z.rayon_relais));
        let mut morsure = Section::new("Morsure et mort");
        morsure.ligne("Un mordu devient zombie en", ticks(z.delai_zombification));
        morsure.ligne("En feu, il avance encore", ticks(z.duree_brulure));
        morsure.ligne("Pour l'abattre", "toucher la tête");
        Some(vec![s, morsure])
    }

    /// Premier membre d'une formation dans l'ordre de commandement, ou d'une subordonnée ;
    /// `profondeur` : échelons déjà descendus.
    fn chef(&self, f: IdFormation, profondeur: u8) -> Option<IdUnite> {
        let t = self.c.formation(f).filter(|_| profondeur < 8)?;
        t.membres.first().copied().or_else(|| t.elements.iter().find_map(|e| self.chef(e.modele, profondeur + 1)))
    }

    fn formation(&self, id: IdFormation) -> Option<Vec<Section>> {
        let c = self.c;
        let f = c.formation(id)?;
        let mut s = Section::new("Caractéristiques");
        s.ligne("Échelon", crate::organigramme::echelon(f.echelon));
        s.ligne("Effectif", format!("{} unités", arrondi(c.effectif(id) as f32)));
        s.ligne("Écart du dispositif", metres(f.ecart));
        let mut elements = Section::new("Subordonnées");
        for e in &f.elements {
            let lien = entree(Rubrique::Formations, e.modele.0);
            elements.lien(self.nom(lien), format!("×{}", e.nombre), lien);
        }
        // Membres directs, regroupés par type, dans l'ordre de commandement.
        let mut types: Vec<(IdUnite, usize)> = Vec::new();
        for m in &f.membres {
            match types.iter_mut().find(|x| x.0 == *m) {
                Some(x) => x.1 += 1,
                None => types.push((*m, 1)),
            }
        }
        let mut membres = Section::new(if f.elements.is_empty() { "Membres" } else { "Commandement" });
        for (u, n) in types {
            membres.lien(self.textes.nom_unite(c, u.0), format!("×{n}"), entree(Rubrique::Unites, u.0));
        }
        let dans = self.renvois("Fait partie de", Rubrique::Formations, |k| {
            let e = c.formation(IdFormation(k))?.elements.iter().find(|e| e.modele == id)?;
            Some(format!("×{}", e.nombre))
        });
        Some(vec![s, elements, membres, dans, self.instruction(f)])
    }

    /// Comment une formation s'instruit (G-06) : qui, avec quelle expérience, combien de temps, où.
    fn instruction(&self, f: &TypeFormation) -> Section {
        let mut s = Section::new("Instruction dans un camp tenu par le génie");
        let Some(i) = &f.instruction else { return s };
        s.ligne("Durée", duree(i.duree));
        if i.experience > 0.0 {
            s.ligne("Expérience", format!("au moins {} %", arrondi(i.experience * 100.0)));
        }
        for u in &i.depuis {
            s.lien(self.textes.nom_unite(self.c, u.0), "peut la suivre", entree(Rubrique::Unites, u.0));
        }
        for l in self.c.lieux().iter().filter(|t| t.instruction).flat_map(|t| &t.noms) {
            s.ligne("Camp", crate::organigramme::majuscule(l));
        }
        s
    }

    /// Qui doit tenir les lieux d'une catégorie pour qu'ils servent (LOCATIONS), un type de lieu par ligne.
    fn garnisons(&self, categorie: usize) -> Section {
        let mut s = Section::new("Garnison, à pied, pour s'en servir");
        let siens = self.c.lieux().iter().filter(|t| usize::from(t.categorie) == categorie && t.garnison > 0);
        for t in siens {
            let qui = crate::garnisons::qui(t, self.c, self.textes);
            s.ligne(&self.nom_du_type(t), format!("{} ({qui})", t.garnison));
        }
        s
    }

    /// Ce qu'on répare et ce qu'on entretient dans les lieux d'une catégorie, une fois tenus (SYSTEMES, véhicules).
    fn services(&self, categorie: usize) -> Section {
        let mut s = Section::new("Réparation et entretien, avec les pièces d'un dépôt sur place");
        for t in self.c.lieux().iter().filter(|t| usize::from(t.categorie) == categorie) {
            let nom = self.nom_du_type(t);
            if let Some(a) = &t.atelier {
                s.ligne(&nom, format!("répare {} véhicules à la fois, à {} au plus", a.postes, metres(a.rayon)));
            }
            if t.entretien {
                s.ligne(&nom, "entretient les aéronefs posés");
            }
        }
        s
    }

    /// Combien des nôtres se reposent à l'abri dans les lieux d'une catégorie, une fois tenus (SYSTEMES, abris).
    fn logements(&self, categorie: usize) -> Section {
        let mut s = Section::new("Logement, une fois tenu");
        for t in self.c.lieux().iter().filter(|t| usize::from(t.categorie) == categorie && t.logement > 0) {
            s.ligne(&self.nom_du_type(t), format!("{} personnes à l'arrêt, dans son emprise", t.logement));
        }
        s
    }

    /// Ce que font les navires et les trains dans les lieux d'une catégorie, et ceux qui n'y viennent pas à quai.
    fn escales(&self, categorie: usize) -> Section {
        let mut s = Section::new("Escale, à quai ou en gare");
        for t in self.c.lieux().iter().filter(|t| usize::from(t.categorie) == categorie) {
            let (nom, Some(e)) = (self.nom_du_type(t), &t.escale) else { continue };
            let (fret, passages) = (nombre(e.debit * 3.6), nombre(e.passages));
            s.ligne(&nom, format!("{fret} t de fret par heure, {passages} unités par minute"));
            if let Some(b) = &e.bassin {
                let (longueur, tirant) = (metres(b.longueur), nombre(b.tirant));
                s.ligne("Ses quais", format!("{longueur} au plus, {tirant} m de tirant d'eau, plus la marée"));
                s.ligne("Au mouillage", format!("{} % du débit", nombre(b.chalands * 100.0)));
            }
        }
        s
    }

    /// Ce qu'il faut aux lieux d'une catégorie pour avoir du courant, ou pour en donner (G-04).
    fn electricite(&self, categorie: usize) -> Section {
        let mut s = Section::new("Électricité");
        for t in self.c.lieux().iter().filter(|t| usize::from(t.categorie) == categorie) {
            let nom = self.nom_du_type(t);
            if let Some(r) = &t.redemarrage {
                let quantite = self.textes.compte(self.c, r.ressource, r.quantite);
                s.ligne(&nom, format!("{quantite} pour redémarrer, {}", temps(r.duree)));
            }
            if let Some(g) = &t.groupes {
                let quantite = self.textes.compte(self.c, g.ressource, g.par_heure);
                s.ligne(&nom, format!("{quantite} par heure pour ses groupes, si sa région est éteinte"));
            }
        }
        s
    }

    fn nom_du_type(&self, t: &TypeLieu) -> String {
        self.textes.texte(&format!("lieu-{}", t.id))
    }

    /// Ce que savent faire les lieux d'une catégorie, une fois tenus et alimentés (A-09).
    fn production(&self, categorie: usize) -> Section {
        let mut s = Section::new("Production");
        for t in self.c.lieux().iter().filter(|t| usize::from(t.categorie) == categorie) {
            for r in &t.recettes {
                let (nom, site) = (crate::production::nom(self.c, self.textes, r.0), self.nom_du_type(t));
                match self.c.recette(*r).and_then(|x| x.engin) {
                    Some(n) => s.lien(nom, site, entree_engin(n.quoi)),
                    None => s.ligne(&nom, site),
                }
            }
        }
        s
    }

    /// Ce que les lieux d'une catégorie offrent aux colons des environs, une fois tenus et alimentés (A-15).
    fn travail(&self, categorie: usize) -> Section {
        let mut s = Section::new("Emplois des colons");
        for t in self.c.lieux().iter().filter(|t| usize::from(t.categorie) == categorie) {
            if let Some(e) = t.emploi {
                let metier = crate::production::metier(self.c, self.textes, e.metier);
                s.ligne(&self.nom_du_type(t), format!("{} postes, métier : {metier}", nombre(f32::from(e.postes))));
            }
        }
        if let (false, Some(c)) = (s.lignes.is_empty(), self.c.colons()) {
            s.ligne("Y viennent de", format!("{} au plus, à pied", metres(c.embauche)));
        }
        s
    }

    /// Ce que reçoivent les ports d'outre-mer (G-03).
    fn arrivages(&self, categorie: usize) -> Section {
        let mut s = Section::new("Arrivages, outre-mer");
        let siens = self.c.lieux().iter().filter(|t| usize::from(t.categorie) == categorie);
        // Deux types de ports qui reçoivent la même chose ne le disent qu'une fois.
        let mut dits = Vec::new();
        for a in siens.filter_map(|t| t.arrivages.as_ref()) {
            if dits.contains(&a) {
                continue;
            }
            dits.push(a);
            s.ligne("Reviennent", format!("tous les {} jours", nombre(a.periode / 86_400.0)));
            for &(r, q) in &a.stocks {
                self.lien_ressource(&mut s, r, q);
            }
        }
        s
    }

    /// Image d'une catégorie de lieux : le bâtiment type qui lui ressemble, sinon son icône.
    fn image_lieu(&self, id: &str) -> Image {
        match id {
            "mairies" => Image::Modele(Sujet::Batiment("mairie")),
            "armement" => Image::Modele(Sujet::Batiment("usine")),
            _ => {
                let decrite = self.affichage.and_then(|a| a.categorie_lieux(id));
                Image::Icone("lieux", decrite.map_or(id, |x| &x.icone).to_owned())
            }
        }
    }
}

fn batiment(k: usize) -> Option<Vec<Section>> {
    let b = BATIMENTS.get(k)?;
    let mut s = Section::new("Cet exemple");
    s.ligne("Hauteur sous le toit", metres(b.hauteur_dm as f32 / 10.0));
    s.ligne("Surface au sol", format!("{} m²", arrondi(b.surface())));
    if let Some(n) = b.etages {
        s.ligne("Niveaux", n.to_string());
    }
    Some(vec![s])
}

/// Clé de tri d'un nom : sans majuscules ni accents.
fn tri(nom: &str) -> String {
    nom.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Fiche d'un train (D-03).
fn train(x: &TypeTrain) -> Section {
    let mut s = Section::new("Caractéristiques");
    s.ligne("Vitesse", format!("{} km/h", arrondi(x.vitesse * 3.6)));
    s.ligne("Longueur", format!("{}, {} voitures", metres(x.longueur()), x.voitures.len()));
    for (nom, n) in [("Unités à pied", x.passagers), ("Véhicules", x.vehicules)] {
        if n > 0 {
            s.ligne(nom, format!("{n} au plus"));
        }
    }
    if x.charge > 0.0 {
        s.ligne("Fret", format!("{} t", arrondi(x.charge / 1000.0)));
    }
    s.ligne("Conduit par", "une personne à bord, quelle qu'elle soit");
    s.ligne("Propulsion", "électrique : il faut du courant dans chaque région traversée");
    s.ligne("Va", "d'une gare tenue à l'autre, par les seules voies ferrées");
    s.ligne("Bruit entendu à", distance(x.portee_bruit));
    s
}

/// Comment donner un ordre. `largage` : un avion de transport choisi, dont la navette est celle du
/// largage.
pub fn aide_ordre(o: Ordre, largage: bool) -> &'static str {
    match o {
        Ordre::Rejoindre => {
            "clic droit sur le sol, ou ce bouton puis un clic sur le sol. Le bouton ouvre le choix de la disposition à l'arrivée (groupée, en ligne, en colonne, en cercle, étendue), gardée ensuite, clic droit compris. Un navire va aussi sur un autre territoire, par la haute mer : le viser sur le globe ; s'il n'a pas de quoi traverser, il attend un plein, dans un port tenu ou d'un ravitailleur à sa portée, et part seul. Un train va d'une gare à l'autre : clic droit sur la gare ; il lui faut quelqu'un à bord, du courant et une voie sans coupure, sinon il attend et part seul."
        }
        Ordre::Tenir => {
            "les unités s'arrêtent où elles sont, tiennent leur position et se défendent. Jusqu'où et sur quoi elles tirent se règle à part, à la suite des ordres : feu libre, riposte (seulement sur ce qui charge), cessez-le-feu (seulement au contact), et la portée au plus."
        }
        Ordre::Embarquer => {
            "clic droit sur un véhicule ou un aéronef à l'arrêt (la soute d'un avion de transport prend aussi des véhicules, par la rampe, et certains hélicoptères en accrochent un léger sous eux), ou sur un navire arrêté dans un port tenu ou un train arrêté dans une gare tenue, où les véhicules montent aussi ; loin de tout port, clic droit sur un navire au mouillage puis un clic sur la grève : ses engins de débarquement, ou ceux choisis avec les unités, viennent les y prendre par formations entières, de même que des hélicoptères de transport choisis avec elles s'il a un pont d'envol ; un hélicoptère se pose sur le pont d'un PHA d'un clic droit sur lui. Au-dessus d'un toit ou sans place où se poser, un hélicoptère fait monter au treuil, un par un : clic droit sur un bâtiment pour l'y envoyer."
        }
        Ordre::Monter => {
            "les hommes à pied vont chacun à une place libre d'un véhicule de leur formation, qui s'arrête et les attend : celui de leur groupe d'abord, puis de leur section, puis de leur compagnie. Choisir la formation entière (E) les fait tous monter d'un coup."
        }
        Ordre::Debarquer => {
            "les passagers descendent à l'arrêt ; un navire arrêté dans un port tenu les y met à terre ; ailleurs, il met ses engins à l'eau, ou demande la grève où les faire débarquer ; d'un train arrêté hors d'une gare tenue, seuls ceux à pied descendent. D'un hélicoptère au treuil, ils descendent à la corde, un par un, dans le bâtiment s'il est au-dessus d'un toit."
        }
        Ordre::Decoller => {
            "les avions posés décollent et tournent en cercle, jusqu'à la réserve de carburant ou un autre ordre : ce bouton, puis un clic sur la piste autour de laquelle tourner, en surbrillance dans le monde, sur la carte et sur le globe ; ou ce bouton deux fois, et chacun tourne autour de la sienne. Sans assez de carburant, un avion reste à terre et le jeu le dit. Un hélicoptère décolle de lui-même au premier ordre de vol."
        }
        Ordre::SePoser => {
            "ce bouton montre toutes les pistes en service, dans le monde, sur la carte et sur le globe : d'un trait plein celles où les avions choisis peuvent se poser, en pointillés les autres, et le curseur dit pourquoi (trop courte ou entamée par un cratère, base sans garnison, aucun emplacement libre à leur gabarit). Un clic sur l'une les y envoie ; un clic droit près d'elle aussi. Un avion embarqué se pose sur un porte-avions, un hélicoptère sur tout pont d'envol, ou au sol, là où l'on clique."
        }
        Ordre::Charger => {
            "choisir un lot dans un dépôt : les véhicules et les avions choisis vont en faire le plein et le gardent à bord, jusqu'à l'ordre Décharger, ou Larguer pour un avion. En navette, un clic de plus dit où livrer, et ils recommencent sans fin. La même liste met un lot en caisses ou sur palettes, bien plus rapides à charger, le déballe, et passe une cargaison à un autre véhicule. Un navire qui a des cales demande un port où charger, un port où décharger, et s'il fait la navette ; un train qui a des wagons, de même, de gare en gare. Ce qui est emballé le reste, et va plus vite ; les conteneurs pleins ne se lèvent qu'aux grues d'un port ou d'une gare : là où il n'y en a pas, ils restent à quai, et ceux qui sont à bord sont ouverts."
        }
        Ordre::Decharger => {
            "ce bouton, puis un clic : dans un dépôt, ou au sol, où un dépôt naît. Toute la cargaison y passe ; un avion va s'y poser d'abord. Pour la donner à des unités, la laisser à bord : elles se servent d'elles-mêmes dans un véhicule logistique tout proche."
        }
        Ordre::Ravitailler => {
            "choisir un dépôt, puis un clic sur une unité : les véhicules à fret tiennent son groupe ravitaillé, sans fin."
        }
        Ordre::Approvisionner => {
            "clic droit sur un chantier (ou ce bouton, puis un clic) : les véhicules à fret y portent ce qui manque aux chantiers de la zone, depuis le dépôt le plus proche qui l'a, jusqu'à ce que plus rien n'y manque."
        }
        Ordre::Frapper => {
            "clic sur le premier point visé et glisser jusqu'au dernier : toutes les bombes, réparties sur l'axe ; puis l'avion rentre. Un hélicoptère tire ses roquettes ou ses missiles de loin, sans survoler l'axe, puis rentre se réarmer. Un bombardier d'eau arrose l'axe ; un avion qui écope refait son plein et recommence jusqu'à ce que la ligne soit faite et que plus rien ne brûle à côté."
        }
        Ordre::MissionDeFeu => {
            "clic au centre de la zone et glisser jusqu'à son rayon ; molette : coups par pièce ; R : obus explosifs ou éclairants. Les pièces à portée se mettent en batterie et tirent, puis tiennent. Une frégate appuie de même la côte, au canon."
        }
        Ordre::Larguer => {
            "clic sur le début de l'axe et glisser dans son sens : toute la cargaison en plateformes sous voile, une tous les 60 m, ou les passagers en parachute, un par un ; R passe de l'un à l'autre ; puis l'avion rentre. Un axe trop court pour tous se fait en plusieurs passages."
        }
        Ordre::Decontaminer => {
            "clic au centre de la zone : les fantassins y ramassent les corps et les mettent en tas au centre, à charger ensuite. Pèse sur le moral ; hors des équipes sanitaires, rend malade."
        }
        Ordre::Securiser => {
            "clic dans une commune : la formation choisie y cherche les zombies jusqu'au dernier et la garde ensuite. Chaque groupe choisit seul les siens, laisse les hordes trop nombreuses pour lui (une alerte le dit) et attend près de la mairie quand il n'a plus personne à chercher, ou plus de munitions. Des unités isolées forment d'abord un groupe."
        }
        Ordre::Transborder if largage => {
            "choisir un dépôt, tout son stock ou quelques ressources, puis tracer l'axe : l'avion charge, largue, rentre et recommence jusqu'à épuisement ou un autre ordre."
        }
        Ordre::Transborder => {
            "un navire choisi : ce bouton, puis un clic sur la grève ; ses engins se mettent à l'eau, y débarquent ses formations entières, dans l'ordre de l'organigramme, puis ses stocks, et reviennent jusqu'à l'avoir vidé. Des engins choisis : clic droit sur le navire à vider, puis un clic sur la grève. Des hélicoptères de transport choisis : ce bouton, puis le navire s'ils ne sont pas déjà sur son pont, puis un point à terre ; ils y déposent ses formations à pied, par rotations ; celles qui ont un véhicule à bord débarquent par la mer. Dans l'autre sens, un navire qui a des cales, ou des engins, choisis : clic droit sur un dépôt laissé sur une grève ; ils en portent les stocks à bord, palettes comprises, sauf les conteneurs pleins."
        }
        Ordre::Patrouiller => {
            "clic au centre et glisser : rayon et axe ; R : cercle ou huit ; jusqu'à la réserve de carburant."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::contenu;
    use beta1_common::catalogue::{Contenu, Emploi, IdMetier, IdRessource, Instruction, Metier, Redemarrage, TypeLieu};
    use beta1_common::protocol::Echelon;

    /// Catalogue d'essai : des soldats, des véhicules, une construction que bâtit le fusilier, un
    /// groupe qui en a deux, et une section de trois groupes.
    fn catalogue() -> Catalogue {
        let base = contenu();
        let fusilier = IdUnite(1);
        let mur = TypeConstruction {
            id: "mur".into(),
            categorie: Categorie::Defenses,
            longueur: 6.0,
            largeur: 1.0,
            hauteur: 2.0,
            niveaux: 2,
            cout: vec![(IdRessource(0), 40.0)],
            batisseurs: vec![fusilier],
            regiments: vec![],
            batisseurs_min: 2,
            levage: false,
            duree: 600.0,
            remblai: 240.0,
            portee_materiaux: 300.0,
            franchissable: false,
            terrassement: None,
            pont: None,
            piste: None,
            emplacement: None,
            hopital: None,
            logement: None,
            atelier: None,
            poste: None,
            electrique: None,
            traitement: None,
            remise: None,
            solidite: beta1_common::catalogue::Solidite {
                points: 3600.0,
                seuils: [5.0, 15.0],
                demontage: 0.5,
                recuperation: 0.25,
                feu: 0.0,
            },
            obstacle: beta1_common::catalogue::Obstacle { cout: 40, traversee: None, porte: false },
            depot: None,
        };
        let groupe = TypeFormation {
            id: "groupe".into(),
            echelon: Echelon::Groupe,
            membres: vec![IdUnite(0), fusilier, fusilier],
            elements: vec![],
            ecart: 20.0,
            numerotee: true,
            instruction: Some(Instruction { duree: 7200.0, experience: 0.25, depuis: vec![fusilier] }),
        };
        let element = beta1_common::catalogue::ElementFormation { modele: IdFormation(0), nombre: 3 };
        let section = TypeFormation {
            id: "section".into(),
            echelon: Echelon::Section,
            membres: vec![],
            elements: vec![element],
            instruction: None,
            ..groupe.clone()
        };
        let mut textes = base.textes.clone();
        textes[0].source.push_str("encyclopedie-unite-fusilier = Combat à pied.\nconstruction-mur = Mur\n");
        let camp = crate::garnisons::tests::genre("camp", "militaire", &["camp"], 10);
        let lieux = vec![TypeLieu { instruction: true, ..camp }];
        let formations = vec![groupe, section];
        Catalogue::new(Contenu { constructions: vec![mur], formations, lieux, textes, ..base }).unwrap()
    }

    fn lignes<'a>(f: &'a Fiche, titre: &str) -> Vec<(&'a str, &'a str)> {
        let s = f.sections.iter().find(|s| s.titre == titre);
        s.map_or_else(Vec::new, |s| s.lignes.iter().map(|l| (l.nom.as_str(), l.valeur.as_str())).collect())
    }

    #[test]
    fn chaque_entree_a_sa_fiche_et_chaque_lien_mene_quelque_part() {
        let c = catalogue();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        for r in Rubrique::TOUTES {
            for (e, nom) in livre.entrees(r) {
                let f = livre.fiche(e).unwrap_or_else(|| panic!("{nom} : sans fiche"));
                assert!(!nom.is_empty() && f.nom == nom, "{r:?} {}", e.rang);
                assert!(f.sections.iter().all(|s| !s.lignes.is_empty()), "{nom} : section vide");
                for l in f.sections.iter().flat_map(|s| &s.lignes) {
                    assert!(l.lien.is_none_or(|x| livre.fiche(x).is_some()), "{nom} → {} : lien mort", l.nom);
                }
            }
        }
        // Hors du catalogue : rien, sans paniquer.
        assert_eq!(livre.fiche(entree(Rubrique::Navires, 0)), None);
        assert_eq!(livre.fiche(entree(Rubrique::Unites, 999)), None);
    }

    #[test]
    fn un_ampute_a_un_poste_a_l_arriere() {
        let mut contenu = contenu();
        contenu.unites[1].reaffectation = Some(IdUnite(0));
        let c = Catalogue::new(contenu).unwrap();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let [arriere, metier] = [0, 1].map(|k| livre.fiche(entree(Rubrique::Unites, k)).unwrap());
        let poste = (arriere.nom.as_str(), "son poste à l'arrière, s'il est amputé");
        assert!(lignes(&metier, "Caractéristiques").contains(&poste));
        assert_eq!(lignes(&arriere, "Poste à l'arrière des amputés"), [(metier.nom.as_str(), "")]);
        assert_eq!(lignes(&metier, "Poste à l'arrière des amputés"), []);
    }

    #[test]
    fn les_renvois_vont_dans_les_deux_sens() {
        let c = catalogue();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let fiche = |r, k| livre.fiche(entree(r, k)).unwrap();
        let fusilier = fiche(Rubrique::Unites, 1);
        assert_eq!(fusilier.description.as_deref(), Some("Combat à pied."));
        assert_eq!(lignes(&fusilier, "Peut bâtir"), [("Mur", "≈ 10 min")]);
        assert_eq!(lignes(&fusilier, "Dans les formations"), [("formation-groupe", "×2")]);
        assert_eq!(lignes(&fusilier, "Peut s'instruire pour devenir"), [("formation-groupe", "≈ 2 h 00")]);
        let groupe = fiche(Rubrique::Formations, 0);
        let instruction = lignes(&groupe, "Instruction dans un camp tenu par le génie");
        let attendues =
            [("Durée", "≈ 2 h 00"), ("Expérience", "au moins 25 %"), ("Fusilier", "peut la suivre"), ("Camp", "Camp")];
        assert_eq!(instruction, attendues);
        let mur = fiche(Rubrique::Constructions, 0);
        assert_eq!(lignes(&mur, "Bâtie par"), [("Fusilier", "")]);
        assert_eq!(lignes(&mur, "Chantier")[0], ("ressource-f-34", "40 L"));
        let gazole = fiche(Rubrique::Ressources, 0);
        assert_eq!(lignes(&gazole, "Matériau de"), [("Mur", "40 L")]);
        let moteurs = lignes(&gazole, "Carburant de");
        assert!(moteurs.contains(&("Leclerc", "500 L")) && moteurs.contains(&("NH90 Caïman", "2\u{202f}500 L")));
        // Du haut vers le bas de l'organigramme, et retour.
        assert_eq!(lignes(&fiche(Rubrique::Formations, 1), "Subordonnées"), [("formation-groupe", "×3")]);
        assert_eq!(lignes(&fiche(Rubrique::Formations, 0), "Fait partie de"), [("formation-section", "×3")]);
        assert_eq!(livre.chef(IdFormation(1), 0), Some(IdUnite(0)));
    }

    /// Une arme à qui le mod donne un modèle se montre elle-même ; les autres, par ce qui les porte.
    #[test]
    fn une_arme_montre_son_modele() {
        use beta1_common::affichage::{GenreModele, Modele};
        let c = crate::state::tests::catalogue_artillerie();
        let textes = Textes::new(&c);
        let mut contenu = crate::batiments::tests::affichage().contenu().clone();
        contenu.modeles = vec![Modele { genre: GenreModele::Arme, id: "a-canon-25".into(), modele: "canon".into() }];
        let affichage = Affichage::new(contenu).unwrap_or_else(|_| panic!());
        let livre = Livre { c: &c, affichage: Some(&affichage), textes: &textes };
        let image = |k| livre.fiche(entree(Rubrique::Armes, k)).unwrap().image;
        assert_eq!(image(0), Some(Image::Modele(Sujet::Vehicule("canon".into()))));
        assert_eq!(image(1), None, "ni modèle, ni porteur");
    }

    #[test]
    fn un_obus_eclairant_ne_dit_ni_rendement_ni_eclats() {
        let c = crate::state::tests::catalogue_artillerie();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let [explosif, eclairant] = [0, 1].map(|k| livre.fiche(entree(Rubrique::Munitions, k)).unwrap());
        let noms = |f: &Fiche| lignes(f, "Caractéristiques").iter().map(|l| l.0.to_owned()).collect::<Vec<_>>();
        let ecarts = ["Écart avec guidage", "Écart sans guidage"];
        assert_eq!(noms(&explosif), [&["Rendement", "Bruit entendu à"][..], &ecarts].concat());
        let fusee = ["S'ouvre à", "Éclaire", "Brûle", "Attire les zombies"];
        assert_eq!(noms(&eclairant), [&fusee[..], &ecarts].concat());
    }

    #[test]
    fn une_lance_arrose_et_ne_tire_pas() {
        let c = crate::pompiers::tests::catalogue();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let fiche = livre.fiche(entree(Rubrique::Armes, 0)).unwrap();
        let l = lignes(&fiche, "Caractéristiques");
        for attendue in [("Cadence", "500 L par minute"), ("Mouille", "2,5 m autour du point visé")] {
            assert!(l.contains(&attendue), "{attendue:?} : {l:?}");
        }
        assert!(!l.iter().any(|(nom, _)| ["Sur un zombie qui erre", "Rechargement"].contains(nom)), "{l:?}");
    }

    #[test]
    fn un_lieu_dit_sa_garnison() {
        let c = catalogue();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let rang = |id| beta1_common::lieux::CATEGORIES.iter().position(|x| *x == id).unwrap() as u16;
        let fiche = |id| livre.fiche(entree(Rubrique::Lieux, rang(id))).unwrap();
        let base = fiche("militaire");
        assert_eq!(lignes(&base, "Garnison, à pied, pour s'en servir"), [("lieu-camp", "10 (Fusilier)")]);
        assert_eq!(fiche("gares").sections, []);
        let redemarrage = Redemarrage { ressource: IdRessource(0), quantite: 4000.0, duree: 7200.0 };
        let centrale = crate::garnisons::tests::genre("cnpe", "cnpe", &[], 100);
        let centrale = TypeLieu { redemarrage: Some(redemarrage), ..centrale };
        let emploi = Some(Emploi { postes: 60, metier: IdMetier(0) });
        let hopital = TypeLieu { emploi, ..crate::garnisons::tests::genre("hopital", "hopitaux", &[], 10) };
        let metiers = vec![Metier { id: "soignant".into(), part: 0.1 }];
        let c = Catalogue::new(Contenu { lieux: vec![centrale, hopital], metiers, ..contenu() }).unwrap();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let f = livre.fiche(entree(Rubrique::Lieux, rang("cnpe"))).unwrap();
        let quantite = textes.compte(&c, IdRessource(0), 4000.0);
        let attendue = format!("{quantite} pour redémarrer, ≈ 2 h 00");
        assert_eq!(lignes(&f, "Électricité"), [("lieu-cnpe", attendue.as_str())]);
        let f = livre.fiche(entree(Rubrique::Lieux, rang("hopitaux"))).unwrap();
        assert_eq!(lignes(&f, "Emplois des colons"), [("lieu-hopital", "60 postes, métier : metier-soignant")]);
    }

    #[test]
    fn la_production_se_lit_dans_les_deux_sens() {
        let c = crate::production::tests::catalogue();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let rang = |id| beta1_common::lieux::CATEGORIES.iter().position(|x| *x == id).unwrap() as u16;
        let usine = livre.fiche(entree(Rubrique::Lieux, rang("armement"))).unwrap();
        assert_eq!(lignes(&usine, "Production"), [("recette-aller", "lieu-usine"), ("recette-retour", "lieu-usine")]);
        let port = livre.fiche(entree(Rubrique::Lieux, rang("ports"))).unwrap();
        assert_eq!(lignes(&port, "Arrivages, outre-mer")[0], ("Reviennent", "tous les 14 jours"));
        // La ressource 0 sert à faire la 1, qui sert à refaire la 0 ; elle arrive aussi par les ports.
        let f = livre.fiche(entree(Rubrique::Ressources, 0)).unwrap();
        let origine = lignes(&f, "Production");
        let lot = format!("{} par lot, ≈ 1 h 00", textes.compte(&c, IdRessource(0), 30.0));
        assert_eq!((origine[0], origine[2]), (("lieu-usine", lot.as_str()), ("Importée", "lieu-port")));
        let sert = lignes(&f, "Sert à produire");
        assert_eq!((sert.len(), sert[0].0), (1, textes.nom_ressource(&c, IdRessource(1)).as_str()));
    }

    #[test]
    fn un_engin_dit_ou_il_se_monte() {
        let (c, quoi) = crate::production::tests::catalogue_d_engins();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let f = livre.fiche(entree_engin(quoi)).unwrap();
        let production = lignes(&f, "Production");
        assert_eq!(production[0], ("lieu-usine", "un par lot, avec un équipage de 3, ≈ 1 h 00"));
        assert_eq!(production[1].0, textes.nom_ressource(&c, IdRessource(0)));
        let matiere = livre.fiche(entree(Rubrique::Ressources, 0)).unwrap();
        assert_eq!(lignes(&matiere, "Sert à produire")[0].0, livre.nom(entree_engin(quoi)));
        // De la fiche de l'usine, on va à celle de l'engin.
        let rang = beta1_common::lieux::CATEGORIES.iter().position(|x| *x == "armement").unwrap() as u16;
        let usine = livre.fiche(entree(Rubrique::Lieux, rang)).unwrap();
        let ligne = usine.sections.iter().find(|s| s.titre == "Production").unwrap().lignes[0].lien;
        assert_eq!(ligne, Some(entree_engin(quoi)));
    }

    #[test]
    fn une_ressource_dit_ce_qu_elle_soigne() {
        let regles = ReglesSante {
            eau_douteuse: IdRessource(0),
            eau_par_prise: 2.0,
            maladie_eau: 0.1,
            ..ReglesSante::uniformes(IdRessource(1), 0.5)
        };
        let mut contenu = crate::commandement::tests::contenu();
        let autre = contenu.ressources[0].clone();
        contenu.ressources.push(beta1_common::catalogue::TypeRessource { id: "remede".into(), ..autre });
        contenu.sante = Some(regles);
        let c = Catalogue::new(contenu).unwrap();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let vivre = |k| livre.vivre(IdRessource(k)).lignes.into_iter().map(|l| (l.nom, l.valeur)).collect::<Vec<_>>();
        let attendues =
            [("Bue par grande soif", "sans eau potable à portée"), ("Rend malade", "10 % de ceux qui en boivent")];
        assert_eq!(vivre(0), attendues.map(|(nom, valeur)| (nom.to_owned(), valeur.to_owned())));
        assert!(vivre(1).iter().any(|(nom, valeur)| nom == "Protège du froid" && valeur == "50 %"));
    }

    #[test]
    fn les_listes_sont_rangees() {
        let c = catalogue();
        let textes = Textes::new(&c);
        let livre = Livre { c: &c, affichage: None, textes: &textes };
        let noms: Vec<String> = livre.entrees(Rubrique::Unites).into_iter().map(|x| x.1).collect();
        // Les soldats, puis les véhicules, par ordre alphabétique.
        assert_eq!(noms, ["Chef de groupe", "Fusilier", "Mitrailleur", "Leclerc", "unite-vtl", "VBCI"]);
        assert_eq!(tri("Écluse Évreux"), "ecluse evreux");
        assert_eq!((rendement(87.0), rendement(1e8)), ("87 kg de TNT".to_owned(), "100 kt de TNT".to_owned()));
        assert_eq!((vitesse(22.2), temps(45.0)), ("80 km/h".to_owned(), "45 s".to_owned()));
        let yeux = VueDeNuit { noire: 50.0, pleine_lune: 150.0 };
        assert_eq!(de_nuit(yeux), "50 m, 150 m sous la pleine lune");
    }

    #[test]
    fn la_nuit_avec_et_sans_piles() {
        let yeux = VueDeNuit { noire: 50.0, pleine_lune: 150.0 };
        let lignes = |v, optique| {
            let mut s = Section::new("Armement");
            tir_de_nuit(&mut s, v, optique);
            s.lignes.into_iter().map(|l| (l.nom, l.valeur)).collect::<Vec<_>>()
        };
        let ligne = |nom: &str, valeur: &str| (nom.to_owned(), valeur.to_owned());
        let jour = ligne("Vise la nuit à", "comme le jour");
        assert_eq!(lignes(Some(yeux), false), [ligne("Vise la nuit à", &de_nuit(yeux))]);
        assert_eq!(lignes(Some(yeux), true), [jour.clone(), ligne("Sans piles", &de_nuit(yeux))]);
        assert_eq!(lignes(None, false), [jour]);
    }

    #[test]
    fn reflexe_d_abri() {
        let a = Abri { menace: 1.0, rayon_menace: 60.0, pertes: 0.5, portee: 150.0 };
        assert_eq!(abri(&a), "dès 1 zombie en chasse par homme, ou un seul après 50 % de pertes");
        assert_eq!(abri(&Abri { menace: 3.0, pertes: 1.0, ..a }), "dès 3 zombies en chasse par homme");
    }
}
