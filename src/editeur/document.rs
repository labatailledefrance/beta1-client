//! Le fichier du scénario : un document TOML lu et réécrit par `toml_edit`, qui garde les
//! commentaires, l'ordre et la mise en forme. L'éditeur ne touche que les entrées qu'il
//! sait poser (`[[scenario.groupes]]`, `[[scenario.aeronefs]]`, `[[scenario.navires]]`,
//! `[[scenario.constructions]]`, `[[scenario.batiments.ajoutes]]`… : [`Genre::cle`]) ;
//! tout le reste (graine, zombies, zones, stocks des lieux, commentaires) passe tel quel.
//!
//! **À bord** : un groupe, ou une embarcation, peut être à bord d'un navire nommé (`a_bord`,
//! le `nom` du navire) ; le serveur le pose alors à la position du navire. Le document
//! garde ses coordonnées égales à celles du porteur ([`Document::deplacer`] et les autres
//! modifications les alignent), et renomme ses passagers avec lui.
//!
//! Analogie : un `kubectl edit` qui ne réécrit que les champs qu'il change. Les types
//! (identifiants d'unités, d'aéronefs, de ressources) ne sont pas vérifiés ici : c'est le
//! rôle du catalogue reçu du serveur, et du serveur lui-même (`--check`).

use std::collections::BTreeMap;

use beta1_common::geo::ZONES;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};

use super::batiments::{self, Batiment};
use super::places::{self, Place};

/// Genre d'objet posé par le scénario : un tableau de `[scenario]`. Rangés comme dans [`Genre::TOUS`] : les objets du
/// document le sont par `Id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Genre {
    /// Groupe d'unités (soldats, véhicules) ; le premier membre commande (D-01).
    Groupe,
    /// Formation du catalogue (section, compagnie, régiment), posée entière (D-01).
    Formation,
    /// Aéronef posé.
    Aeronef,
    /// Navire à flot, ou embarcation à bord d'un autre (G-01).
    Navire,
    /// Construction déjà bâtie au départ (G-06).
    Construction,
    /// Dépôt de ressources, sans modèle.
    Depot,
    /// Bâtiment que la BD TOPO n'a pas (B-02).
    Batiment,
    /// Bâtiment de la BD TOPO retiré.
    Retrait,
    /// Bâtiment de la BD TOPO endommagé au départ.
    Degats,
    /// Poche de survivants, dans un bâtiment de la BD TOPO (A-10).
    Poche,
    /// Base avancée montrée sur la carte (C-02).
    Fob,
    /// Autre lieu ajouté à ceux de la carte : un port, un musée (C-02).
    Site,
}

impl Genre {
    /// Tous, dans l'ordre des listes.
    pub const TOUS: [Genre; 12] = [
        Genre::Groupe,
        Genre::Formation,
        Genre::Aeronef,
        Genre::Navire,
        Genre::Construction,
        Genre::Depot,
        Genre::Batiment,
        Genre::Retrait,
        Genre::Degats,
        Genre::Poche,
        Genre::Fob,
        Genre::Site,
    ];

    /// Le genre a un cap (degrés, 0 = nord, sens horaire).
    pub fn a_un_cap(self) -> bool {
        self.mobile() && !matches!(self, Genre::Depot | Genre::Fob | Genre::Site)
    }

    /// Il se déplace et se copie : ni une poche, ni ce qui arrive à un bâtiment de la BD TOPO, qui restent où il est.
    pub fn mobile(self) -> bool {
        !matches!(self, Genre::Retrait | Genre::Degats | Genre::Poche)
    }

    /// Clé du tableau dans `[scenario]` ; celles des bâtiments sont sous une même table.
    pub fn cle(self) -> &'static str {
        match self {
            Genre::Groupe => "groupes",
            Genre::Formation => "formations",
            Genre::Aeronef => "aeronefs",
            Genre::Depot => "depots",
            Genre::Construction => "constructions",
            Genre::Navire => "navires",
            Genre::Batiment => "batiments.ajoutes",
            Genre::Retrait => "batiments.supprimes",
            Genre::Degats => "batiments.endommages",
            Genre::Poche => "poches",
            Genre::Fob => "fob",
            Genre::Site => "lieux",
        }
    }

    /// Nom au pluriel, pour les listes.
    pub fn titre(self) -> &'static str {
        match self {
            Genre::Groupe => "Groupes",
            Genre::Formation => "Formations",
            Genre::Aeronef => "Aéronefs",
            Genre::Depot => "Dépôts",
            Genre::Construction => "Constructions",
            Genre::Navire => "Navires",
            Genre::Batiment => "Bâtiments ajoutés",
            Genre::Retrait => "Bâtiments retirés",
            Genre::Degats => "Bâtiments endommagés",
            Genre::Poche => "Poches de survivants",
            Genre::Fob => "Bases avancées",
            Genre::Site => "Lieux ajoutés",
        }
    }
}

/// Un objet du document : son genre et son rang dans son tableau. Le rang change quand
/// on supprime un objet avant lui.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id {
    pub genre: Genre,
    pub rang: usize,
}

/// Position dans la projection d'une zone ([`ZONES`]) : mètres vers l'est et vers le nord.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lieu {
    /// Indice dans [`ZONES`].
    pub zone: u8,
    pub x: f64,
    pub y: f64,
}

/// Quantités par ressource (identifiant d'un objet `ressource`), dans l'ordre du fichier.
pub type Stocks = Vec<(String, f64)>;

/// Ce qu'un aéronef emporte au départ, et le pont où il est posé.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Emport {
    /// Chargement d'armement (un des `chargements` de son type) ; `None` : le premier.
    pub chargement: Option<String>,
    /// Fret à bord.
    pub cargaison: Stocks,
    /// Posé sur le pont d'envol de ce navire (son nom), au premier spot libre.
    pub pont: Option<String>,
    /// Patrouille : ceux qui portent ce nom volent sous un même ordre (D-01).
    pub patrouille: Option<String>,
}

/// Ce qu'un navire a à bord au départ, hors des groupes et des embarcations qui y renvoient.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cale {
    /// Nom propre affiché (« Tonnerre ») ; `None` : celui de son type.
    pub nom_affiche: Option<String>,
    /// Stocks en cale, mis à terre par une navette de débarquement.
    pub stocks: Stocks,
    /// Soute d'aviation, pour les aéronefs de son pont.
    pub aviation: Stocks,
    /// Colons (A-15), dans la limite de ses places.
    pub colons: u16,
    /// Groupe naval : ceux qui portent ce nom font route sous un même ordre (D-01).
    pub groupe: Option<String>,
}

/// Un SNLE en patrouille au départ (G-05) : il n'a pas de position.
#[derive(Debug, Clone, PartialEq)]
pub struct Snle {
    /// Nom propre affiché (« Le Triomphant »).
    pub nom: String,
    /// Missile (identifiant d'un objet `bombe` balistique).
    pub missile: String,
    /// Missiles à bord.
    pub nombre: u16,
}

/// Clé du tableau des SNLE dans `[scenario]`.
const SNLE: &str = "snle";

/// Ce qui distingue un objet de son genre.
#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    Groupe {
        /// Types des membres (identifiants d'objets `unite`), dans l'ordre de commandement.
        membres: Vec<String>,
        /// Régiment (identifiant d'un objet `regiment`).
        regiment: Option<String>,
        /// Rayon dégagé de zombies au départ (m) ; `None` : celui du serveur par défaut.
        rayon_degage: Option<f64>,
        /// À bord de ce navire (son nom) au départ.
        a_bord: Option<String>,
    },
    Formation {
        /// Modèle (identifiant d'un objet `formation`).
        modele: String,
        /// Régiment (identifiant d'un objet `regiment`), celui de tous ses membres.
        regiment: Option<String>,
        /// Rayon dégagé de zombies au départ (m) autour de chacun de ses groupes ; `None` : celui du serveur par défaut.
        rayon_degage: Option<f64>,
        /// À bord de ce navire (son nom) au départ.
        a_bord: Option<String>,
        /// Places que le scénario donne à ses groupes ([`places`]) ; ceux qui n'y sont pas gardent celle du dispositif.
        places: Vec<Place>,
    },
    Aeronef {
        /// Type (identifiant d'un objet `aeronef`).
        genre: String,
        /// Remplissage du réservoir, de 0 à 1 ; `None` : plein.
        carburant: Option<f64>,
        emport: Emport,
    },
    Depot {
        /// Rayon où l'on y puise (m).
        rayon: f64,
        stocks: Stocks,
    },
    Construction {
        /// Type (identifiant d'un objet `construction`).
        genre: String,
        /// Niveau : 0 au sol, 1 sur un élément du même type, au même centre et au même cap.
        niveau: u8,
    },
    Navire {
        /// Type (identifiant d'un objet `navire`).
        genre: String,
        /// Nom dans le scénario, unique : les groupes et les embarcations à bord y renvoient.
        nom: Option<String>,
        /// À bord de ce navire (son nom), qui le précède : une embarcation sur son radier.
        a_bord: Option<String>,
        cale: Cale,
    },
    Batiment(Box<Batiment>),
    Retrait {
        /// Identifiant du bâtiment dans la BD TOPO.
        batiment: u64,
    },
    Degats {
        /// Identifiant du bâtiment dans la BD TOPO.
        batiment: u64,
        /// Part de sa barre de vie perdue, jusqu'à 1 (effondré).
        part: f64,
    },
    Poche {
        nom: String,
        /// Identifiant du bâtiment dans la BD TOPO.
        batiment: u64,
        survivants: u16,
        stocks: Stocks,
    },
    Fob {
        nom: String,
    },
    Site {
        /// Catégorie de lieux du catalogue.
        categorie: String,
        nom: String,
    },
}

impl Detail {
    /// Genre de l'objet.
    pub fn genre(&self) -> Genre {
        match self {
            Detail::Groupe { .. } => Genre::Groupe,
            Detail::Formation { .. } => Genre::Formation,
            Detail::Aeronef { .. } => Genre::Aeronef,
            Detail::Depot { .. } => Genre::Depot,
            Detail::Construction { .. } => Genre::Construction,
            Detail::Navire { .. } => Genre::Navire,
            Detail::Batiment(_) => Genre::Batiment,
            Detail::Retrait { .. } => Genre::Retrait,
            Detail::Degats { .. } => Genre::Degats,
            Detail::Poche { .. } => Genre::Poche,
            Detail::Fob { .. } => Genre::Fob,
            Detail::Site { .. } => Genre::Site,
        }
    }

    /// Bâtiment de la BD TOPO auquel il tient.
    pub fn batiment(&self) -> Option<u64> {
        match self {
            Detail::Retrait { batiment } | Detail::Degats { batiment, .. } | Detail::Poche { batiment, .. } => {
                Some(*batiment)
            }
            _ => None,
        }
    }

    /// Nom du navire à bord duquel il est, ou sur le pont duquel il est posé.
    pub fn a_bord(&self) -> Option<&str> {
        match self {
            Detail::Groupe { a_bord, .. } | Detail::Formation { a_bord, .. } | Detail::Navire { a_bord, .. } => {
                a_bord.as_deref()
            }
            Detail::Aeronef { emport, .. } => emport.pont.as_deref(),
            _ => None,
        }
    }

    /// Nom d'un navire nommé.
    pub fn nom_navire(&self) -> Option<&str> {
        match self {
            Detail::Navire { nom, .. } => nom.as_deref(),
            _ => None,
        }
    }
}

/// Un objet posé par le scénario.
#[derive(Debug, Clone, PartialEq)]
pub struct Objet {
    pub id: Id,
    pub lieu: Lieu,
    /// Cap (degrés, 0 = nord, sens horaire) ; 0 sans `cap` dans le fichier (et pour un dépôt). Le nord est celui de la
    /// grille, sauf pour un bâtiment : le nord géographique.
    pub cap: f64,
    pub detail: Detail,
}

/// Rectangle de tiles d'une zone : colonnes et lignes (km), bornes comprises.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rectangle {
    pub zone: u8,
    pub x: [i32; 2],
    pub y: [i32; 2],
}

/// Le document du scénario et ce que l'éditeur en a lu.
#[derive(Debug, Clone)]
pub struct Document {
    doc: DocumentMut,
    /// Rangés par [`Id`].
    objets: Vec<Objet>,
    /// Porteur de chaque objet, dans le même ordre : son indice dans `objets`.
    porteurs: Vec<Option<usize>>,
    actives: Vec<Rectangle>,
    sans_zombie: Vec<Rectangle>,
    snle: Vec<Snle>,
}

/// Scénario vide, point de départ d'un nouveau fichier : les champs que le serveur exige,
/// zombies au départ comme la partie officielle (un par habitant en métropole).
pub const SCENARIO_VIDE: &str = r#"# Scénario écrit avec l'éditeur de scénario de La Bataille de France.
[scenario]
graine = 1
# Zombies par habitant en métropole (A-10) ; l'outre-mer est humain.
densite_zombies = 1.0
type_zombie = "ordinaire"
zones_peuplees = ["LAMB93"]
tiles_actives = []
"#;

/// Arrondi des coordonnées écrites (m) : au centimètre. Au décimètre, deux éléments accrochés
/// en diagonale pouvaient se recouvrir de plus que la tolérance du serveur.
const ARRONDI: f64 = 100.0;

impl Document {
    /// Lit le texte d'un fichier de scénario ; refuse ce que l'éditeur ne saurait réécrire
    /// sans perte (pas de `[scenario]`, tableaux en ligne, zone ou coordonnées illisibles).
    pub fn lire(texte: &str) -> Result<Document, String> {
        let doc: DocumentMut = texte.parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
        let mut d = Document {
            doc,
            objets: Vec::new(),
            porteurs: Vec::new(),
            actives: Vec::new(),
            sans_zombie: Vec::new(),
            snle: Vec::new(),
        };
        d.relire()?;
        Ok(d)
    }

    /// Texte du document, tel qu'on l'écrit sur le disque.
    pub fn texte(&self) -> String {
        self.doc.to_string()
    }

    /// Objets posés, genre par genre ([`Genre::TOUS`]), chacun dans l'ordre du fichier.
    pub fn objets(&self) -> &[Objet] {
        &self.objets
    }

    /// Un objet.
    pub fn objet(&self, id: Id) -> Option<&Objet> {
        self.objets.get(self.indice(id)?)
    }

    fn indice(&self, id: Id) -> Option<usize> {
        self.objets.binary_search_by_key(&id, |o| o.id).ok()
    }

    /// Le navire nommé à bord duquel est `o`, s'il existe (pour une embarcation : avant elle,
    /// comme le serveur l'exige).
    pub fn porteur(&self, o: &Objet) -> Option<&Objet> {
        let k = self.porteurs.get(self.indice(o.id)?).copied().flatten()?;
        self.objets.get(k)
    }

    /// Objets à bord du navire `id` (groupes, formations, aéronefs sur son pont, embarcations), dans l'ordre du
    /// document.
    pub fn a_bord_de(&self, id: Id) -> Vec<&Objet> {
        let Some(navire) = self.indice(id) else { return Vec::new() };
        self.objets.iter().zip(&self.porteurs).filter(|(_, p)| **p == Some(navire)).map(|(o, _)| o).collect()
    }

    /// Tiles actives au démarrage.
    pub fn tiles_actives(&self) -> &[Rectangle] {
        &self.actives
    }

    /// Tiles sans zombie au départ.
    pub fn sans_zombie(&self) -> &[Rectangle] {
        &self.sans_zombie
    }

    /// SNLE en patrouille au départ.
    pub fn snle(&self) -> &[Snle] {
        &self.snle
    }

    /// Remplace la liste des SNLE : ceux qui restent sont réécrits en place, les autres retirés ou ajoutés à la fin.
    pub fn ecrire_snle(&mut self, liste: &[Snle]) -> Result<(), String> {
        let a = self.tables_mut(SNLE)?;
        while a.len() > liste.len() {
            a.remove(a.len() - 1);
        }
        for (k, x) in liste.iter().enumerate() {
            if k == a.len() {
                let mut t = Table::new();
                t.decor_mut().set_prefix("\n");
                t.set_position(k.checked_sub(1).and_then(|k| a.get(k)).and_then(Table::position));
                a.push(t);
            }
            let Some(t) = a.get_mut(k) else { continue };
            ecrire_type(t, "nom", &x.nom);
            ecrire_type(t, "missile", &x.missile);
            if t.get("nombre").and_then(Item::as_integer) != Some(i64::from(x.nombre)) {
                remplacer(t, "nombre", Value::from(i64::from(x.nombre)));
            }
        }
        if liste.is_empty() {
            self.scenario_mut()?.remove(SNLE);
        }
        self.relire()
    }

    /// Ajoute un objet à la fin de son tableau, juste après le dernier de son genre.
    pub fn ajouter(&mut self, lieu: Lieu, detail: &Detail) -> Result<Id, String> {
        let genre = detail.genre();
        let scenario = self.scenario_mut()?;
        // Rang d'affichage : après la dernière table du même genre, sinon à la fin du document.
        let position = tableau(scenario, genre.cle())
            .and_then(Item::as_array_of_tables)
            .and_then(|a| a.iter().filter_map(Table::position).max());
        let mut t = Table::new();
        t.decor_mut().set_prefix("\n");
        ecrire_place(genre, &mut t, lieu)?;
        ecrire_detail(&mut t, detail);
        if let Some(p) = position {
            t.set_position(Some(p));
        }
        let a = self.tables_mut(genre.cle())?;
        a.push(t);
        let rang = a.len() - 1;
        self.relire()?;
        self.aligner_a_bord()?;
        Ok(Id { genre, rang })
    }

    /// Déplace un objet.
    pub fn deplacer(&mut self, id: Id, lieu: Lieu) -> Result<(), String> {
        if !id.genre.mobile() {
            return Err("il tient à un bâtiment de la BD TOPO".to_owned());
        }
        ecrire_place(id.genre, self.table_mut(id)?, lieu)?;
        self.relire()?;
        self.aligner_a_bord()
    }

    /// Déplace plusieurs objets d'un coup (glisser une sélection) : le document n'est relu
    /// qu'une fois.
    pub fn deplacer_plusieurs(&mut self, lieux: &[(Id, Lieu)]) -> Result<(), String> {
        for (id, lieu) in lieux.iter().filter(|(id, _)| id.genre.mobile()) {
            ecrire_place(id.genre, self.table_mut(*id)?, *lieu)?;
        }
        self.relire()?;
        self.aligner_a_bord()
    }

    /// Tourne un objet jusqu'à ce cap ([`Document::poser_au_cap`]), une formation avec les places de ses groupes.
    pub fn tourner(&mut self, id: Id, cap: f64) -> Result<(), String> {
        if id.genre == Genre::Formation {
            let avant = self.objet(id).map_or(cap, |o| o.cap);
            places::tourner(self.table_mut(id)?, cap - avant)?;
        }
        self.poser_au_cap(id, cap)
    }

    /// Donne son cap à un objet qu'on vient de poser (degrés, 0 = nord, sens horaire), ramené dans [0, 360[ ; un cap
    /// nul n'est pas écrit (c'est celui par défaut).
    pub fn poser_au_cap(&mut self, id: Id, cap: f64) -> Result<(), String> {
        if !id.genre.a_un_cap() {
            return Err("cet objet n'a pas de cap".to_owned());
        }
        let cap = (cap.rem_euclid(360.0) * 1e6).round() / 1e6;
        let cap = if cap >= 360.0 { 0.0 } else { cap };
        ecrire_optionnel(self.table_mut(id)?, "cap", (cap != 0.0).then_some(cap));
        self.relire()
    }

    /// Change ce qui distingue un objet (membres, type, carburant, rayon, stocks, nom, à
    /// bord) ; son genre ne change pas. Un navire renommé emmène ses passagers : leur
    /// `a_bord` (leur `pont`) prend le nouveau nom ; son nom vidé, ils débarquent (à flot ou à terre, là
    /// où il est), plutôt que de renvoyer à un navire qui n'existe plus.
    pub fn modifier(&mut self, id: Id, detail: &Detail) -> Result<(), String> {
        if detail.genre() != id.genre {
            return Err("un objet ne change pas de genre".to_owned());
        }
        let ancien = self.objet(id).and_then(|o| o.detail.nom_navire()).map(str::to_owned);
        let passagers: Vec<Id> = self.a_bord_de(id).iter().map(|o| o.id).collect();
        ecrire_detail(self.table_mut(id)?, detail);
        if let (Some(a), Some(n)) = (ancien, detail.nom_navire())
            && a != n
        {
            for p in passagers {
                let cle = if p.genre == Genre::Aeronef { "pont" } else { "a_bord" };
                ecrire_texte(self.table_mut(p)?, cle, Some(n));
            }
        }
        self.relire()?;
        self.aligner_a_bord()
    }

    /// Met chaque objet à bord aux coordonnées de son porteur (en cascade : le navire, ses
    /// embarcations, leurs groupes) ; seuls les objets qui en diffèrent sont réécrits.
    fn aligner_a_bord(&mut self) -> Result<(), String> {
        for _ in 0..4 {
            let ecarts: Vec<(Id, Lieu)> = self
                .objets
                .iter()
                .filter_map(|o| self.porteur(o).filter(|n| n.lieu != o.lieu).map(|n| (o.id, n.lieu)))
                .collect();
            if ecarts.is_empty() {
                return Ok(());
            }
            for (id, lieu) in ecarts {
                ecrire_lieu(self.table_mut(id)?, lieu);
            }
            self.relire()?;
        }
        Ok(())
    }

    /// Remplace la formation `id` par ces objets : des formations plus petites, à son rang (elles débarquent d'un
    /// navire dans l'ordre du fichier), et des groupes, à la fin des leurs. Son commentaire reste devant la première, et
    /// son ordre du départ est donné à chacun, sauf à qui a le sien.
    /// Rend les nouveaux.
    pub fn decomposer(&mut self, id: Id, objets: &[(Lieu, f64, Detail)]) -> Result<Vec<Id>, String> {
        let ancienne = self.table_mut(id)?.clone();
        if id.genre != Genre::Formation || objets.is_empty() {
            return Err("rien à décomposer".to_owned());
        }
        self.supprimer(id)?;
        let mut rang = id.rang;
        let mut ids = Vec::with_capacity(objets.len());
        for (lieu, cap, detail) in objets {
            let place = match detail.genre() {
                Genre::Formation => {
                    let mut t = Table::new();
                    if rang == id.rang {
                        *t.decor_mut() = ancienne.decor().clone();
                    } else {
                        t.decor_mut().set_prefix("\n");
                    }
                    t.set_position(ancienne.position());
                    ecrire_lieu(&mut t, *lieu);
                    ecrire_detail(&mut t, detail);
                    self.tables_mut(Genre::Formation.cle())?.insert(rang, t);
                    self.relire()?;
                    let place = Id { genre: Genre::Formation, rang };
                    rang += 1;
                    place
                }
                _ => self.ajouter(*lieu, detail)?,
            };
            let sien = (place.genre == Genre::Groupe).then(|| places::ordre_du_commandement(&ancienne)).flatten();
            if let Some(ordre) = sien.or_else(|| ancienne.get("ordre").cloned()) {
                self.table_mut(place)?.insert("ordre", ordre);
            }
            if place.genre.a_un_cap() && *cap != 0.0 {
                self.poser_au_cap(place, *cap)?;
            }
            ids.push(place);
        }
        self.aligner_a_bord()?;
        Ok(ids)
    }

    /// Supprime un objet, avec le commentaire qui le précède. Les objets suivants du même
    /// genre changent de rang.
    pub fn supprimer(&mut self, id: Id) -> Result<(), String> {
        let cle = id.genre.cle();
        let a = self.tables_mut(cle)?;
        if id.rang >= a.len() {
            return Err("objet introuvable".to_owned());
        }
        a.remove(id.rang);
        if a.is_empty() {
            let scenario = self.scenario_mut()?;
            match cle.split_once('.') {
                None => drop(scenario.remove(cle)),
                Some((dessus, cle)) => {
                    let reste = scenario.get_mut(dessus).and_then(Item::as_table_mut);
                    if reste.is_some_and(|t| t.remove(cle).is_some() && t.is_empty()) {
                        scenario.remove(dessus);
                    }
                }
            }
        }
        self.relire()
    }

    fn scenario_mut(&mut self) -> Result<&mut Table, String> {
        self.doc.get_mut("scenario").and_then(Item::as_table_mut).ok_or_else(|| "pas de table [scenario]".to_owned())
    }

    /// Tableau `cle` de `[scenario]` (`table.cle` : dans une de ses tables), créé s'il n'existe pas encore.
    fn tables_mut(&mut self, cle: &str) -> Result<&mut ArrayOfTables, String> {
        let mut table = self.scenario_mut()?;
        let mut nom = cle;
        if let Some((dessus, dedans)) = cle.split_once('.') {
            let mut vide = Table::new();
            // Sans `[scenario.batiments]` dans le fichier : l'en-tête de ses entrées suffit.
            vide.set_implicit(true);
            let t = table.entry(dessus).or_insert(Item::Table(vide)).as_table_mut();
            table = t.ok_or_else(|| format!("scenario.{dessus} n'est pas une table"))?;
            nom = dedans;
        }
        table
            .entry(nom)
            .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .ok_or_else(|| format!("scenario.{cle} n'est pas un tableau de tables"))
    }

    fn table_mut(&mut self, id: Id) -> Result<&mut Table, String> {
        self.tables_mut(id.genre.cle())?.get_mut(id.rang).ok_or_else(|| "objet introuvable".to_owned())
    }

    /// Relit les objets et les zones après une modification.
    fn relire(&mut self) -> Result<(), String> {
        let scenario = self.doc.get("scenario").and_then(Item::as_table).ok_or("pas de table [scenario]")?;
        let mut objets = Vec::new();
        for genre in Genre::TOUS {
            for (rang, t, ou) in entrees(scenario, genre.cle())? {
                let place = if genre == Genre::Batiment { batiments::lire_lieu(t) } else { lire_lieu(t) };
                let lieu = place.map_err(|e| format!("{ou} : {e}"))?;
                let detail = lire_detail(genre, t).map_err(|e| format!("{ou} : {e}"))?;
                let cap = match t.get("cap") {
                    None => 0.0,
                    Some(c) => nombre(Some(c)).filter(|c| c.is_finite()).ok_or(format!("{ou} : cap illisible"))?,
                };
                objets.push(Objet { id: Id { genre, rang }, lieu, cap, detail });
            }
        }
        let mut snle = Vec::new();
        for (_, t, ou) in entrees(scenario, SNLE)? {
            snle.push(lire_snle(t).map_err(|e| format!("{ou} : {e}"))?);
        }
        let rectangles = |cle: &str| -> Result<Vec<Rectangle>, String> {
            match scenario.get(cle) {
                None => Ok(Vec::new()),
                Some(i) => {
                    let a = i.as_array().ok_or_else(|| format!("scenario.{cle} : un tableau attendu"))?;
                    a.iter().map(|v| lire_rectangle(v).map_err(|e| format!("scenario.{cle} : {e}"))).collect()
                }
            }
        };
        self.actives = rectangles("tiles_actives")?;
        self.sans_zombie = rectangles("sans_zombie")?;
        self.porteurs = porteurs(&objets);
        self.objets = objets;
        self.snle = snle;
        Ok(())
    }
}

/// Porteur de chaque objet ([`Document::porteur`]) : le premier navire du nom auquel il renvoie. Lu une fois par
/// modification : le dessin, le jugement et les panneaux le demandent à chaque image.
fn porteurs(objets: &[Objet]) -> Vec<Option<usize>> {
    let mut noms: BTreeMap<&str, usize> = BTreeMap::new();
    for (k, o) in objets.iter().enumerate() {
        if let Some(n) = o.detail.nom_navire() {
            noms.entry(n).or_insert(k);
        }
    }
    let porteur = |o: &Objet| {
        let k = *noms.get(o.detail.a_bord()?)?;
        (o.id.genre != Genre::Navire || objets[k].id.rang < o.id.rang).then_some(k)
    };
    objets.iter().map(porteur).collect()
}

/// Le tableau `cle` de `[scenario]` (`table.cle` : dans une de ses tables).
fn tableau<'a>(scenario: &'a Table, cle: &str) -> Option<&'a Item> {
    match cle.split_once('.') {
        None => scenario.get(cle),
        Some((dessus, cle)) => scenario.get(dessus)?.get(cle),
    }
}

/// Entrées du tableau `cle` : rang, table, et de quoi la désigner dans une erreur.
fn entrees<'a>(scenario: &'a Table, cle: &str) -> Result<Vec<(usize, &'a Table, String)>, String> {
    match tableau(scenario, cle) {
        None => Ok(Vec::new()),
        Some(Item::ArrayOfTables(a)) => {
            Ok(a.iter().enumerate().map(|(k, t)| (k, t, format!("[[scenario.{cle}]] n° {}", k + 1))).collect())
        }
        Some(_) => Err(format!("scenario.{cle} : l'éditeur ne sait réécrire que des entrées [[scenario.{cle}]]")),
    }
}

/// Nombre TOML, entier ou réel.
pub(super) fn nombre(v: Option<&Item>) -> Option<f64> {
    let v = v?.as_value()?;
    v.as_float().or_else(|| v.as_integer().map(|i| i as f64))
}

pub(super) fn zone(nom: &str) -> Result<u8, String> {
    ZONES.iter().position(|z| *z == nom).map(|z| z as u8).ok_or_else(|| format!("zone « {nom} » inconnue"))
}

fn lire_lieu(t: &Table) -> Result<Lieu, String> {
    let nom = t.get("zone").and_then(Item::as_str).ok_or("zone manquante")?;
    let x = nombre(t.get("x")).filter(|x| x.is_finite()).ok_or("x manquant")?;
    let y = nombre(t.get("y")).filter(|y| y.is_finite()).ok_or("y manquant")?;
    Ok(Lieu { zone: zone(nom)?, x, y })
}

fn lire_detail(genre: Genre, t: &Table) -> Result<Detail, String> {
    Ok(match genre {
        Genre::Groupe => {
            let a = t.get("membres").and_then(Item::as_array).ok_or("membres manquants")?;
            let membres =
                a.iter().map(|m| m.as_str().map(str::to_owned).ok_or("membre illisible")).collect::<Result<_, _>>()?;
            Detail::Groupe {
                membres,
                regiment: texte(t, "regiment")?,
                rayon_degage: nombre(t.get("rayon_degage")),
                a_bord: texte(t, "a_bord")?,
            }
        }
        Genre::Formation => Detail::Formation {
            modele: t.get("formation").and_then(Item::as_str).ok_or("formation manquante")?.to_owned(),
            regiment: texte(t, "regiment")?,
            rayon_degage: nombre(t.get("rayon_degage")),
            a_bord: texte(t, "a_bord")?,
            places: places::lire(t)?,
        },
        Genre::Aeronef => Detail::Aeronef {
            genre: t.get("type").and_then(Item::as_str).ok_or("type manquant")?.to_owned(),
            carburant: nombre(t.get("carburant")),
            emport: Emport {
                chargement: texte(t, "chargement")?,
                cargaison: lire_stocks(t, "cargaison")?.unwrap_or_default(),
                pont: texte(t, "pont")?,
                patrouille: texte(t, "patrouille")?,
            },
        },
        Genre::Depot => Detail::Depot {
            rayon: nombre(t.get("rayon")).ok_or("rayon manquant")?,
            stocks: lire_stocks(t, "stocks")?.ok_or("stocks manquants")?,
        },
        Genre::Construction => Detail::Construction {
            genre: t.get("type").and_then(Item::as_str).ok_or("type manquant")?.to_owned(),
            niveau: match t.get("niveau") {
                None => 0,
                Some(n) => n
                    .as_integer()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or("niveau illisible (un entier de 0 à 255 attendu)")?,
            },
        },
        Genre::Navire => Detail::Navire {
            genre: t.get("type").and_then(Item::as_str).ok_or("type manquant")?.to_owned(),
            nom: texte(t, "nom")?,
            a_bord: texte(t, "a_bord")?,
            cale: Cale {
                nom_affiche: texte(t, "nom_affiche")?,
                stocks: lire_stocks(t, "stocks")?.unwrap_or_default(),
                aviation: lire_stocks(t, "aviation")?.unwrap_or_default(),
                colons: entier(t, "colons")?.unwrap_or_default(),
                groupe: texte(t, "groupe")?,
            },
        },
        Genre::Batiment => Detail::Batiment(Box::new(Batiment::lire(t)?)),
        Genre::Retrait => Detail::Retrait { batiment: lire_batiment(t)? },
        Genre::Degats => {
            Detail::Degats { batiment: lire_batiment(t)?, part: nombre(t.get("degats")).ok_or("degats manquants")? }
        }
        Genre::Poche => Detail::Poche {
            nom: texte(t, "nom")?.ok_or("nom manquant")?,
            batiment: lire_batiment(t)?,
            survivants: entier(t, "survivants")?.ok_or("survivants manquants")?,
            stocks: lire_stocks(t, "stocks")?.ok_or("stocks manquants")?,
        },
        Genre::Fob => Detail::Fob { nom: texte(t, "nom")?.ok_or("nom manquant")? },
        Genre::Site => Detail::Site {
            categorie: texte(t, "categorie")?.ok_or("categorie manquante")?,
            nom: texte(t, "nom")?.ok_or("nom manquant")?,
        },
    })
}

/// Identifiant d'un bâtiment de la BD TOPO.
fn lire_batiment(t: &Table) -> Result<u64, String> {
    let n = t.get("batiment").and_then(Item::as_integer).and_then(|n| u64::try_from(n).ok());
    n.ok_or_else(|| "batiment : son numéro dans la BD TOPO attendu".to_owned())
}

fn lire_snle(t: &Table) -> Result<Snle, String> {
    Ok(Snle {
        nom: texte(t, "nom")?.ok_or("nom manquant")?,
        missile: texte(t, "missile")?.ok_or("missile manquant")?,
        nombre: entier(t, "nombre")?.ok_or("nombre manquant")?,
    })
}

/// Quantités par ressource, dans l'ordre du fichier ; `None` : pas de clé `cle`.
fn lire_stocks(t: &Table, cle: &str) -> Result<Option<Stocks>, String> {
    let Some(v) = t.get(cle) else { return Ok(None) };
    let s = v.as_table_like().ok_or_else(|| format!("{cle} : {{ ressource = quantité }} attendu"))?;
    let quantite = |(r, q): (&str, &Item)| {
        let q = nombre(Some(q)).ok_or_else(|| format!("{cle} : quantité de {r} illisible"))?;
        Ok((r.to_owned(), q))
    };
    s.iter().map(quantite).collect::<Result<_, String>>().map(Some)
}

/// Entier positif facultatif d'une table.
pub(super) fn entier(t: &Table, cle: &str) -> Result<Option<u16>, String> {
    let Some(v) = t.get(cle) else { return Ok(None) };
    let n = v.as_integer().and_then(|n| u16::try_from(n).ok());
    n.map(Some).ok_or_else(|| format!("{cle} : un entier de 0 à 65 535 attendu"))
}

/// Texte facultatif d'une table.
pub(super) fn texte(t: &Table, cle: &str) -> Result<Option<String>, String> {
    match t.get(cle) {
        None => Ok(None),
        Some(v) => v.as_str().map(|s| Some(s.to_owned())).ok_or_else(|| format!("{cle} : un texte attendu")),
    }
}

fn lire_rectangle(v: &Value) -> Result<Rectangle, String> {
    let t = v.as_inline_table().ok_or("{ zone, x, y } attendu")?;
    let nom = t.get("zone").and_then(Value::as_str).ok_or("zone manquante")?;
    let paire = |cle: &str| -> Result<[i32; 2], String> {
        let a = t.get(cle).and_then(Value::as_array).ok_or_else(|| format!("{cle} manquant"))?;
        let n: Vec<i32> = a.iter().filter_map(Value::as_integer).filter_map(|i| i32::try_from(i).ok()).collect();
        match n[..] {
            [a, b] => Ok([a, b]),
            _ => Err(format!("{cle} : [min, max] attendu")),
        }
    };
    Ok(Rectangle { zone: zone(nom)?, x: paire("x")?, y: paire("y")? })
}

/// Remplace une valeur en gardant sa mise en forme (espaces, commentaire de fin de ligne).
pub(super) fn remplacer(t: &mut dyn TableLike, cle: &str, mut v: Value) {
    match t.get_mut(cle) {
        // En place : la clé garde son écriture (guillemets), la valeur ses espaces et son commentaire.
        Some(Item::Value(ancienne)) => {
            *v.decor_mut() = ancienne.decor().clone();
            *ancienne = v;
        }
        Some(item) => *item = Item::Value(v),
        None => {
            t.insert(cle, Item::Value(v));
        }
    }
}

pub(super) fn arrondi(x: f64) -> f64 {
    (x * ARRONDI).round() / ARRONDI
}

/// Écrit la place d'un objet : un bâtiment ajouté l'est en WGS84, le reste dans la projection de sa zone.
fn ecrire_place(genre: Genre, t: &mut Table, lieu: Lieu) -> Result<(), String> {
    if genre == Genre::Batiment {
        return batiments::ecrire_lieu(t, lieu).ok_or_else(|| "hors des territoires".to_owned());
    }
    ecrire_lieu(t, lieu);
    Ok(())
}

fn ecrire_lieu(t: &mut Table, lieu: Lieu) {
    let nom = ZONES.get(usize::from(lieu.zone)).copied().unwrap_or(ZONES[0]);
    if t.get("zone").and_then(Item::as_str) != Some(nom) {
        remplacer(t, "zone", Value::from(nom));
    }
    remplacer(t, "x", Value::from(arrondi(lieu.x)));
    remplacer(t, "y", Value::from(arrondi(lieu.y)));
}

pub(super) fn ecrire_optionnel(t: &mut Table, cle: &str, v: Option<f64>) {
    match v {
        Some(v) => remplacer(t, cle, Value::from(v)),
        None => {
            t.remove(cle);
        }
    }
}

/// Entier dont 0 est la valeur par défaut : écrit s'il change, retiré quand il est nul.
pub(super) fn ecrire_entier(t: &mut Table, cle: &str, v: u16) {
    if v == 0 {
        t.remove(cle);
    } else if t.get(cle).and_then(Item::as_integer) != Some(i64::from(v)) {
        remplacer(t, cle, Value::from(i64::from(v)));
    }
}

/// Texte facultatif : écrit s'il change, retiré quand il est vide.
pub(super) fn ecrire_texte(t: &mut Table, cle: &str, v: Option<&str>) {
    match v.filter(|v| !v.is_empty()) {
        Some(v) if t.get(cle).and_then(Item::as_str) == Some(v) => {}
        Some(v) => remplacer(t, cle, Value::from(v)),
        None => {
            t.remove(cle);
        }
    }
}

/// Identifiant ou nom obligatoire : écrit s'il change.
fn ecrire_type(t: &mut Table, cle: &str, v: &str) {
    if t.get(cle).and_then(Item::as_str) != Some(v) {
        remplacer(t, cle, Value::from(v));
    }
}

/// Quantités par ressource, modifiées en place : ordre, guillemets et commentaires gardés.
fn ecrire_stocks(t: &mut Table, cle: &str, stocks: &[(String, f64)]) {
    if t.get(cle).and_then(Item::as_table_like).is_none() {
        t.insert(cle, Item::Value(Value::InlineTable(InlineTable::new())));
    }
    let Some(s) = t.get_mut(cle).and_then(Item::as_table_like_mut) else { return };
    let partis: Vec<String> =
        s.iter().map(|(k, _)| k.to_owned()).filter(|k| !stocks.iter().any(|(r, _)| r == k)).collect();
    for k in partis {
        s.remove(&k);
    }
    for (r, q) in stocks.iter() {
        if nombre(s.get(r)) != Some(*q) {
            remplacer(s, r, Value::from(*q));
        }
    }
}

/// Quantités facultatives : le serveur en refuse une nulle, qui n'est donc pas écrite, ni une liste vide.
fn ecrire_stocks_optionnels(t: &mut Table, cle: &str, stocks: &[(String, f64)]) {
    let stocks: Stocks = stocks.iter().filter(|(_, q)| *q > 0.0).cloned().collect();
    if stocks.is_empty() {
        t.remove(cle);
    } else {
        ecrire_stocks(t, cle, &stocks);
    }
}

fn ecrire_detail(t: &mut Table, detail: &Detail) {
    match detail {
        Detail::Groupe { membres, regiment, rayon_degage, a_bord } => {
            ecrire_optionnel(t, "rayon_degage", *rayon_degage);
            let mut a: Array = membres.iter().map(String::as_str).collect();
            a.fmt();
            remplacer(t, "membres", Value::Array(a));
            ecrire_texte(t, "regiment", regiment.as_deref());
            ecrire_texte(t, "a_bord", a_bord.as_deref());
        }
        Detail::Formation { modele, regiment, rayon_degage, a_bord, places } => {
            ecrire_type(t, "formation", modele);
            ecrire_optionnel(t, "rayon_degage", *rayon_degage);
            ecrire_texte(t, "regiment", regiment.as_deref());
            ecrire_texte(t, "a_bord", a_bord.as_deref());
            places::ecrire(t, places);
        }
        Detail::Navire { genre, nom, a_bord, cale } => {
            ecrire_type(t, "type", genre);
            ecrire_texte(t, "nom", nom.as_deref());
            ecrire_texte(t, "a_bord", a_bord.as_deref());
            ecrire_texte(t, "nom_affiche", cale.nom_affiche.as_deref());
            ecrire_stocks_optionnels(t, "stocks", &cale.stocks);
            ecrire_stocks_optionnels(t, "aviation", &cale.aviation);
            ecrire_entier(t, "colons", cale.colons);
            ecrire_texte(t, "groupe", cale.groupe.as_deref());
        }
        Detail::Aeronef { genre, carburant, emport } => {
            ecrire_type(t, "type", genre);
            ecrire_optionnel(t, "carburant", *carburant);
            ecrire_texte(t, "chargement", emport.chargement.as_deref());
            ecrire_stocks_optionnels(t, "cargaison", &emport.cargaison);
            ecrire_texte(t, "pont", emport.pont.as_deref());
            ecrire_texte(t, "patrouille", emport.patrouille.as_deref());
        }
        Detail::Construction { genre, niveau } => {
            ecrire_type(t, "type", genre);
            ecrire_entier(t, "niveau", u16::from(*niveau));
        }
        Detail::Depot { rayon, stocks } => {
            remplacer(t, "rayon", Value::from(*rayon));
            ecrire_stocks(t, "stocks", stocks);
        }
        Detail::Batiment(b) => b.ecrire(t),
        Detail::Retrait { batiment } => ecrire_batiment(t, *batiment),
        Detail::Degats { batiment, part } => {
            ecrire_batiment(t, *batiment);
            remplacer(t, "degats", Value::from(*part));
        }
        Detail::Poche { nom, batiment, survivants, stocks } => {
            ecrire_type(t, "nom", nom);
            ecrire_batiment(t, *batiment);
            if t.get("survivants").and_then(Item::as_integer) != Some(i64::from(*survivants)) {
                remplacer(t, "survivants", Value::from(i64::from(*survivants)));
            }
            ecrire_stocks(t, "stocks", stocks);
        }
        Detail::Fob { nom } => ecrire_type(t, "nom", nom),
        Detail::Site { categorie, nom } => {
            ecrire_type(t, "categorie", categorie);
            ecrire_type(t, "nom", nom);
        }
    }
}

/// Identifiant d'un bâtiment de la BD TOPO : écrit s'il change.
fn ecrire_batiment(t: &mut Table, batiment: u64) {
    if t.get("batiment").and_then(Item::as_integer) != Some(batiment as i64) {
        remplacer(t, "batiment", Value::from(batiment as i64));
    }
}

/// Coordonnées projetées (m) d'une position du jeu, comme le serveur les lit.
pub fn lieu_de(p: beta1_common::geo::Pos) -> Lieu {
    Lieu {
        zone: p.tile.zone(),
        x: (f64::from(p.tile.zone_ix()) + 0.5) * 1000.0 + f64::from(p.local[0]),
        y: (f64::from(p.tile.iy) + 0.5) * 1000.0 + f64::from(p.local[1]),
    }
}

/// Position du jeu de coordonnées projetées, comme le serveur la calcule : le scénario
/// passe par le catalogue encodé, qui garde la position locale au 1/64 m (`codec`).
pub fn pos_de(l: Lieu) -> Option<beta1_common::geo::Pos> {
    use beta1_common::geo::{Pos, TileId};
    let (ix, iy) = ((l.x / 1000.0).floor(), (l.y / 1000.0).floor());
    let local = [(l.x - ix * 1000.0 - 500.0) as f32, (l.y - iy * 1000.0 - 500.0) as f32];
    let tile = TileId::from_zone(l.zone, ix as i32, iy as i32)?;
    let p = Pos { tile, local }.normalized();
    let quantifie = |v: f32| (v * 64.0).round().clamp(-32_000.0, 31_999.0) / 64.0;
    Some(Pos { tile: p.tile, local: p.local.map(quantifie) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCENARIO: &str = r#"#:schema ../../../schema/objet.schema.json
# Scénario d'essai.
[scenario]
graine = 2030
densite_zombies = 1.0
type_zombie = "ordinaire"
zones_peuplees = ["LAMB93"]
tiles_actives = [
  { zone = "LAMB93", x = [99, 106], y = [6845, 6850] },
]
sans_zombie = [{ zone = "LAMB93", x = [99, 106], y = [6845, 6850] }]
# Premier groupe, à Lampaul.
[[scenario.groupes]]
zone = "LAMB93"
x = 102450.0
y = 6848000.0
membres = ["chef-de-groupe", "fusilier"]

# Hélicoptère.
[[scenario.aeronefs]]
zone = "LAMB93"
x = 104850.0 # au bout de la piste
y = 6848500.0
type = "nh90-caiman-tth"

# Dépôt de l'aérodrome.
[[scenario.depots]]
zone = "LAMB93"
x = 104850.0
y = 6848500.0
rayon = 600.0
stocks = { "f-34" = 30000.0, "batteries-et-piles" = 50.0 }

# Tête de pont.
[[scenario.groupes]]
zone = "LAMB93"
x = 396500.0
y = 6931650
rayon_degage = 300.0
membres = ["vbci"]

[[scenario.stocks_lieux]]
categorie = "militaire"
rayon = 300.0
stocks = { "f-34" = 20000.0 }
"#;

    fn doc() -> Document {
        Document::lire(SCENARIO).unwrap()
    }

    #[test]
    fn relu_tel_quel() {
        assert_eq!(doc().texte(), SCENARIO);
    }

    #[test]
    fn objets_et_zones() {
        let d = doc();
        let o = d.objets();
        assert_eq!(o.len(), 4);
        assert_eq!(o[0].id, Id { genre: Genre::Groupe, rang: 0 });
        assert_eq!(o[1].id, Id { genre: Genre::Groupe, rang: 1 });
        assert_eq!(o[1].lieu, Lieu { zone: 0, x: 396500.0, y: 6931650.0 });
        assert_eq!(
            o[1].detail,
            Detail::Groupe { membres: vec!["vbci".into()], regiment: None, rayon_degage: Some(300.0), a_bord: None }
        );
        assert_eq!(
            o[2].detail,
            Detail::Aeronef { genre: "nh90-caiman-tth".into(), carburant: None, emport: Emport::default() }
        );
        assert_eq!(
            o[3].detail,
            Detail::Depot { rayon: 600.0, stocks: vec![("f-34".into(), 30000.0), ("batteries-et-piles".into(), 50.0)] }
        );
        assert_eq!(d.tiles_actives(), &[Rectangle { zone: 0, x: [99, 106], y: [6845, 6850] }]);
        assert_eq!(d.sans_zombie().len(), 1);
    }

    #[test]
    fn deplacer_garde_les_commentaires() {
        let mut d = doc();
        let id = Id { genre: Genre::Aeronef, rang: 0 };
        d.deplacer(id, Lieu { zone: 0, x: 104812.344, y: 6848499.996 }).unwrap();
        let t = d.texte();
        assert!(t.contains("x = 104812.34 # au bout de la piste\ny = 6848500.0\n"), "{t}");
        assert!(t.contains("# Hélicoptère.\n[[scenario.aeronefs]]"));
        // Le reste n'a pas bougé.
        assert_eq!(t.replace("104812.34", "104850.0"), SCENARIO);
    }

    #[test]
    fn ajouter_apres_le_dernier_du_genre() {
        let mut d = doc();
        let lieu = Lieu { zone: 0, x: 104900.0, y: 6848450.0 };
        let id = d
            .ajouter(
                lieu,
                &Detail::Aeronef { genre: "tigre-hap".into(), carburant: Some(0.5), emport: Emport::default() },
            )
            .unwrap();
        assert_eq!(id, Id { genre: Genre::Aeronef, rang: 1 });
        let t = d.texte();
        let attendu = "type = \"nh90-caiman-tth\"\n\n[[scenario.aeronefs]]\nzone = \"LAMB93\"\nx = 104900.0\ny = 6848450.0\ntype = \"tigre-hap\"\ncarburant = 0.5\n\n# Dépôt de l'aérodrome.";
        assert!(t.contains(attendu), "{t}");
        assert_eq!(Document::lire(&t).unwrap().objets().len(), 5);
        // Un groupe : après la tête de pont, avant les stocks des lieux.
        let g = Detail::Groupe {
            membres: vec!["vbci".into(), "leclerc".into()],
            regiment: None,
            rayon_degage: None,
            a_bord: None,
        };
        d.ajouter(lieu, &g).unwrap();
        let t = d.texte();
        let (avant, apres) = t.split_once("membres = [\"vbci\"]\n").unwrap();
        assert!(!avant.contains("leclerc"));
        assert!(apres.starts_with("\n[[scenario.groupes]]\nzone = \"LAMB93\""), "{apres}");
        assert!(apres.contains("membres = [\"vbci\", \"leclerc\"]\n\n[[scenario.stocks_lieux]]"), "{apres}");
    }

    #[test]
    fn un_lieu_s_ajoute_et_se_relit() {
        let mut d = doc();
        let detail = Detail::Site { categorie: "musees".into(), nom: "Musée des phares".into() };
        let id = d.ajouter(Lieu { zone: 0, x: 99_000.0, y: 6_847_000.0 }, &detail).unwrap();
        assert_eq!((id.genre.cle(), id.genre.a_un_cap(), id.genre.mobile()), ("lieux", false, true));
        let t = d.texte();
        assert!(
            t.contains("[[scenario.lieux]]") && t.contains("categorie = \"musees\"\nnom = \"Musée des phares\"\n"),
            "{t}"
        );
        assert_eq!(Document::lire(&t).unwrap().objets().last().unwrap().detail, detail);
    }

    #[test]
    fn ajouter_un_premier_du_genre() {
        let mut d = Document::lire("[scenario]\ngraine = 1\n").unwrap();
        let lieu = Lieu { zone: 0, x: 1.0, y: 2.0 };
        d.ajouter(lieu, &Detail::Depot { rayon: 50.0, stocks: vec![("f-34".into(), 10.0)] }).unwrap();
        let t = d.texte();
        assert!(
            t.contains(
                "[[scenario.depots]]\nzone = \"LAMB93\"\nx = 1.0\ny = 2.0\nrayon = 50.0\nstocks = { f-34 = 10.0 }\n"
            ),
            "{t}"
        );
        assert_eq!(Document::lire(&t).unwrap().objets().len(), 1);
    }

    #[test]
    fn supprimer_avec_son_commentaire() {
        let mut d = doc();
        d.supprimer(Id { genre: Genre::Aeronef, rang: 0 }).unwrap();
        let t = d.texte();
        assert!(!t.contains("Hélicoptère") && !t.contains("aeronefs"), "{t}");
        assert!(t.contains("# Dépôt de l'aérodrome.\n[[scenario.depots]]"));
        assert_eq!(d.objets().len(), 3);
        // Le groupe suivant prend le rang 0 : supprimer le premier.
        d.supprimer(Id { genre: Genre::Groupe, rang: 0 }).unwrap();
        assert_eq!(d.objets()[0].lieu.x, 396500.0);
    }

    #[test]
    fn modifier_les_stocks_en_place() {
        let mut d = doc();
        let id = Id { genre: Genre::Depot, rang: 0 };
        let stocks = vec![("f-34".into(), 25000.0), ("aasm-hammer".into(), 12.0)];
        d.modifier(id, &Detail::Depot { rayon: 600.0, stocks }).unwrap();
        let t = d.texte();
        assert!(t.contains("stocks = { \"f-34\" = 25000.0, aasm-hammer = 12.0 }"), "{t}");
    }

    #[test]
    fn modifier_les_membres_et_le_carburant() {
        let mut d = doc();
        let g = Id { genre: Genre::Groupe, rang: 0 };
        let membres = vec!["chef-de-groupe".into(), "fusilier".into(), "mitrailleur".into()];
        d.modifier(g, &Detail::Groupe { membres, regiment: None, rayon_degage: Some(80.0), a_bord: None }).unwrap();
        let a = Id { genre: Genre::Aeronef, rang: 0 };
        d.modifier(
            a,
            &Detail::Aeronef { genre: "nh90-caiman-tth".into(), carburant: Some(0.25), emport: Emport::default() },
        )
        .unwrap();
        let t = d.texte();
        // Une clé nouvelle (rayon dégagé) vient à la fin de sa table.
        assert!(
            t.contains("membres = [\"chef-de-groupe\", \"fusilier\", \"mitrailleur\"]\nrayon_degage = 80.0\n"),
            "{t}"
        );
        assert!(t.contains("type = \"nh90-caiman-tth\"\ncarburant = 0.25\n"), "{t}");
        assert!(d.modifier(a, &Detail::Depot { rayon: 1.0, stocks: vec![] }).is_err());
    }

    #[test]
    fn refus_de_ce_qu_on_ne_sait_pas_reecrire() {
        assert!(Document::lire("graine = 1").is_err());
        assert!(Document::lire("[scenario]\ngroupes = [{ zone = \"LAMB93\", x = 1, y = 2, membres = [] }]").is_err());
        assert!(
            Document::lire("[scenario]\n[[scenario.depots]]\nzone = \"X\"\nx = 1\ny = 2\nrayon = 1\nstocks = {}")
                .is_err()
        );
        assert!(Document::lire("[scenario\n").is_err());
    }

    #[test]
    fn constructions_et_caps() {
        let mut d = doc();
        let g = Id { genre: Genre::Groupe, rang: 0 };
        // Un cap écrit, puis ramené à 0 : la clé disparaît (c'est le défaut).
        d.tourner(g, 450.0).unwrap();
        assert_eq!(d.objet(g).unwrap().cap, 90.0);
        assert!(d.texte().contains("membres = [\"chef-de-groupe\", \"fusilier\"]\ncap = 90.0\n"), "{}", d.texte());
        d.tourner(g, 360.0).unwrap();
        assert_eq!(d.objet(g).unwrap().cap, 0.0);
        assert!(!d.texte().contains("cap ="));
        assert!(d.tourner(Id { genre: Genre::Depot, rang: 0 }, 10.0).is_err());
        // Deux HESCO empilés, au cap 45 : relus tels quels.
        let lieu = Lieu { zone: 0, x: 104_860.0, y: 6_848_510.0 };
        let bas = d.ajouter(lieu, &Detail::Construction { genre: "hesco".into(), niveau: 0 }).unwrap();
        d.tourner(bas, 45.0).unwrap();
        let haut = d.ajouter(lieu, &Detail::Construction { genre: "hesco".into(), niveau: 1 }).unwrap();
        d.tourner(haut, 45.0).unwrap();
        let t = d.texte();
        assert!(t.contains("[[scenario.constructions]]\nzone = \"LAMB93\"\nx = 104860.0\ny = 6848510.0\ntype = \"hesco\"\ncap = 45.0\n"), "{t}");
        assert!(t.contains("type = \"hesco\"\nniveau = 1\ncap = 45.0\n"), "{t}");
        let relu = Document::lire(&t).unwrap();
        let c: Vec<&Objet> = relu.objets().iter().filter(|o| o.id.genre == Genre::Construction).collect();
        assert_eq!(c.len(), 2);
        assert_eq!((c[1].cap, &c[1].detail), (45.0, &Detail::Construction { genre: "hesco".into(), niveau: 1 }));
        assert!(
            Document::lire(
                "[scenario]\n[[scenario.constructions]]\nzone = \"LAMB93\"\nx = 1\ny = 2\ntype = \"hesco\"\nniveau = -1"
            )
            .is_err()
        );
    }

    const FLOTTE: &str = r#"[scenario]
graine = 1

# Le PHA et ses deux EDA-R.
[[scenario.navires]]
zone = "LAMB93"
x = 143200.0
y = 6829400.0
type = "pha-mistral"
cap = 270.0
nom = "pha"

[[scenario.navires]]
zone = "LAMB93"
x = 143200.0
y = 6829400.0
type = "eda-r"
nom = "eda-r-1"
a_bord = "pha"

[[scenario.groupes]]
zone = "LAMB93"
x = 143200.0
y = 6829400.0
membres = ["vbci", "vbci"]
a_bord = "eda-r-1"

[[scenario.groupes]]
zone = "LAMB93"
x = 141000.0
y = 6829000.0
membres = ["fusilier"]

# Le régiment du PHA.
[[scenario.formations]]
formation = "regiment-infanterie"
zone = "LAMB93"
x = 143200.0
y = 6829400.0
regiment = "rima-2"
a_bord = "pha"
"#;

    #[test]
    fn navires_et_passagers() {
        let d = Document::lire(FLOTTE).unwrap();
        assert_eq!(d.texte(), FLOTTE);
        let pha = Id { genre: Genre::Navire, rang: 0 };
        let eda = Id { genre: Genre::Navire, rang: 1 };
        let vbci = Id { genre: Genre::Groupe, rang: 0 };
        assert_eq!(
            d.objet(eda).unwrap().detail,
            Detail::Navire {
                genre: "eda-r".into(),
                nom: Some("eda-r-1".into()),
                a_bord: Some("pha".into()),
                cale: Cale::default()
            }
        );
        assert_eq!(d.objet(pha).unwrap().cap, 270.0);
        assert_eq!(d.porteur(d.objet(eda).unwrap()).map(|o| o.id), Some(pha));
        assert_eq!(d.porteur(d.objet(vbci).unwrap()).map(|o| o.id), Some(eda));
        let regiment = Id { genre: Genre::Formation, rang: 0 };
        assert_eq!(d.a_bord_de(pha).iter().map(|o| o.id).collect::<Vec<_>>(), [regiment, eda]);
        let detail = Detail::Formation {
            modele: "regiment-infanterie".into(),
            regiment: Some("rima-2".into()),
            rayon_degage: None,
            a_bord: Some("pha".into()),
            places: Vec::new(),
        };
        assert_eq!(d.objet(regiment).unwrap().detail, detail);
        assert!(d.porteur(d.objet(Id { genre: Genre::Groupe, rang: 1 }).unwrap()).is_none());
        // Un porteur qui vient après l'embarcation ne compte pas (le serveur le refuse).
        let inverse =
            FLOTTE.replacen("nom = \"pha\"", "nom = \"x\"", 1).replacen("a_bord = \"pha\"", "a_bord = \"eda-r-1\"", 1);
        let i = Document::lire(&inverse).unwrap();
        assert!(i.porteur(i.objet(eda).unwrap()).is_none());
    }

    #[test]
    fn les_passagers_suivent_leur_navire() {
        let mut d = Document::lire(FLOTTE).unwrap();
        let pha = Id { genre: Genre::Navire, rang: 0 };
        let ailleurs = Lieu { zone: 0, x: 143_500.0, y: 6_829_100.0 };
        d.deplacer(pha, ailleurs).unwrap();
        // L'EDA-R et le groupe à son bord, en cascade, et le régiment ; le groupe à terre ne bouge pas.
        assert_eq!(d.objet(Id { genre: Genre::Formation, rang: 0 }).unwrap().lieu, ailleurs);
        assert_eq!(d.objet(Id { genre: Genre::Navire, rang: 1 }).unwrap().lieu, ailleurs);
        assert_eq!(d.objet(Id { genre: Genre::Groupe, rang: 0 }).unwrap().lieu, ailleurs);
        assert_eq!(d.objet(Id { genre: Genre::Groupe, rang: 1 }).unwrap().lieu.x, 141_000.0);
        // Renommé, le PHA emmène son embarcation et son régiment ; un nom vidé disparaît du fichier.
        let renomme = Detail::Navire {
            genre: "pha-mistral".into(),
            nom: Some("dixmude".into()),
            a_bord: None,
            cale: Cale::default(),
        };
        d.modifier(pha, &renomme).unwrap();
        let t = d.texte();
        assert!(t.contains("nom = \"dixmude\""), "{t}");
        assert_eq!(t.matches("a_bord = \"dixmude\"").count(), 2, "{t}");
        assert!(t.contains("a_bord = \"eda-r-1\""), "{t}");
        let anonyme = Detail::Navire {
            genre: "pha-mistral".into(),
            nom: Some(String::new()),
            a_bord: None,
            cale: Cale::default(),
        };
        d.modifier(pha, &anonyme).unwrap();
        assert!(!d.texte().contains("dixmude"), "{}", d.texte());
        assert!(d.porteur(d.objet(Id { genre: Genre::Navire, rang: 1 }).unwrap()).is_none());
        // Un groupe qui monte à bord prend la position du navire.
        let g = Id { genre: Genre::Groupe, rang: 1 };
        let a_bord = Detail::Groupe {
            membres: vec!["fusilier".into()],
            regiment: None,
            rayon_degage: None,
            a_bord: Some("eda-r-1".into()),
        };
        d.modifier(g, &a_bord).unwrap();
        assert_eq!(d.objet(g).unwrap().lieu, ailleurs);
        // Un navire posé : type et cap, sans nom.
        let n = d
            .ajouter(
                ailleurs,
                &Detail::Navire { genre: "charles-de-gaulle".into(), nom: None, a_bord: None, cale: Cale::default() },
            )
            .unwrap();
        d.tourner(n, 90.0).unwrap();
        // Après le dernier navire, avant les groupes.
        assert!(
            d.texte().contains("type = \"charles-de-gaulle\"\ncap = 90.0\n\n[[scenario.groupes]]"),
            "{}",
            d.texte()
        );
    }

    #[test]
    fn une_formation_se_pose_se_modifie_et_se_decompose() {
        let mut d = Document::lire(FLOTTE).unwrap();
        let id = Id { genre: Genre::Formation, rang: 0 };
        let f = |modele: &str, a_bord: Option<&str>| Detail::Formation {
            modele: modele.into(),
            regiment: None,
            rayon_degage: Some(200.0),
            a_bord: a_bord.map(str::to_owned),
            places: Vec::new(),
        };
        let terre = Lieu { zone: 0, x: 141_100.0, y: 6_829_100.0 };
        let seconde = d.ajouter(terre, &f("compagnie-infanterie", None)).unwrap();
        d.tourner(seconde, 45.0).unwrap();
        let t = d.texte();
        assert!(t.ends_with("formation = \"compagnie-infanterie\"\nrayon_degage = 200.0\ncap = 45.0\n"), "{t}");
        // Son modèle change en place ; sans régiment, la clé disparaît.
        d.modifier(id, &f("regiment-chars", Some("pha"))).unwrap();
        let t = d.texte();
        assert!(t.contains("# Le régiment du PHA.\n[[scenario.formations]]\nformation = \"regiment-chars\"\n"), "{t}");
        assert!(!t.contains("rima-2"), "{t}");
        // Décomposée : ses escadrons à son rang, avant la compagnie ; à bord, là où est le navire.
        let escadron = (terre, 0.0, f("escadron-leclerc", Some("pha")));
        let ids = d.decomposer(id, &[escadron.clone(), escadron]).unwrap();
        assert_eq!(ids.iter().map(|i| i.rang).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(d.objet(ids[1]).unwrap().lieu.x, 143_200.0);
        assert_eq!(d.objet(Id { genre: Genre::Formation, rang: 2 }).unwrap().cap, 45.0);
        assert_eq!(Document::lire(&d.texte()).unwrap().objets(), d.objets());
        assert!(d.decomposer(Id { genre: Genre::Groupe, rang: 0 }, &[]).is_err());
        assert!(Document::lire("[scenario]\n[[scenario.formations]]\nzone = \"LAMB93\"\nx = 1\ny = 2").is_err());
    }

    #[test]
    fn emport_cale_et_snle() {
        let texte = r#"[scenario]
graine = 1

[[scenario.navires]]
zone = "LAMB93"
x = 116500.0
y = 6825000.0
type = "charles-de-gaulle"
nom = "cdg"
nom_affiche = "Charles de Gaulle"
aviation = { "f-34" = 3000000, "aasm-hammer" = 200.0 }
colons = 12
groupe = "aeronaval"

[[scenario.aeronefs]]
zone = "LAMB93"
x = 116500.0
y = 6825000.0
type = "rafale-m"
pont = "cdg"
chargement = "asmp-a"
patrouille = "chasse"

# En patrouille.
[[scenario.snle]]
nom = "Le Triomphant"
missile = "m51"
nombre = 16
"#;
        let mut d = Document::lire(texte).unwrap();
        assert_eq!(d.texte(), texte);
        let (navire, avion) = (Id { genre: Genre::Navire, rang: 0 }, Id { genre: Genre::Aeronef, rang: 0 });
        assert_eq!(d.a_bord_de(navire).iter().map(|o| o.id).collect::<Vec<_>>(), [avion]);
        let Detail::Navire { genre, a_bord, cale, .. } = d.objet(navire).unwrap().detail.clone() else { panic!() };
        assert_eq!((cale.colons, cale.nom_affiche.as_deref()), (12, Some("Charles de Gaulle")));
        assert_eq!(cale.groupe.as_deref(), Some("aeronaval"));
        // Renommé : l'avion reste sur son pont ; sans colons, la clé disparaît ; une quantité inchangée garde son écriture.
        let mut aviation = cale.aviation.clone();
        aviation[1].1 = 150.0;
        aviation.push(("obus-30x113".into(), 0.0));
        let cale = Cale { aviation, colons: 0, groupe: None, ..cale };
        d.modifier(navire, &Detail::Navire { genre, nom: Some("charles".into()), a_bord, cale }).unwrap();
        let t = d.texte();
        assert!(t.contains("pont = \"charles\"\nchargement = \"asmp-a\"\npatrouille = \"chasse\"\n"), "{t}");
        assert!(t.contains("aviation = { \"f-34\" = 3000000, \"aasm-hammer\" = 150.0 }\n"), "{t}");
        assert!(!t.contains("colons") && !t.contains("groupe"), "{t}");
        // Un second SNLE, puis plus aucun.
        let mut liste = d.snle().to_vec();
        liste[0].nombre = 12;
        liste.push(Snle { nom: "Le Terrible".into(), missile: "m51".into(), nombre: 16 });
        d.ecrire_snle(&liste).unwrap();
        assert_eq!(d.snle(), liste);
        let t = d.texte();
        assert!(
            t.contains(
                "# En patrouille.\n[[scenario.snle]]\nnom = \"Le Triomphant\"\nmissile = \"m51\"\nnombre = 12\n"
            ),
            "{t}"
        );
        assert!(t.ends_with("\n[[scenario.snle]]\nnom = \"Le Terrible\"\nmissile = \"m51\"\nnombre = 16\n"), "{t}");
        d.ecrire_snle(&[]).unwrap();
        assert!(!d.texte().contains("snle"), "{}", d.texte());
        assert!(Document::lire("[scenario]\n[[scenario.snle]]\nnom = \"x\"\nmissile = \"m51\"\nnombre = -1").is_err());
    }

    #[test]
    fn scenario_vide() {
        let mut d = Document::lire(SCENARIO_VIDE).unwrap();
        assert!(d.objets().is_empty() && d.tiles_actives().is_empty());
        let lieu = Lieu { zone: 0, x: 104850.0, y: 6848500.0 };
        d.ajouter(
            lieu,
            &Detail::Aeronef { genre: "nh90-caiman-tth".into(), carburant: None, emport: Emport::default() },
        )
        .unwrap();
        assert!(d.texte().starts_with(SCENARIO_VIDE));
        assert_eq!(Document::lire(&d.texte()).unwrap().objets().len(), 1);
    }

    #[test]
    fn positions_comme_le_serveur() {
        let l = Lieu { zone: 0, x: 102450.0, y: 6848000.0 };
        let p = pos_de(l).unwrap();
        assert_eq!((p.tile.zone_ix(), p.tile.iy), (102, 6848));
        assert_eq!(p.local, [-50.0, -500.0]);
        assert_eq!(lieu_de(p), l);
        assert!(pos_de(Lieu { zone: 9, x: 0.0, y: 0.0 }).is_none());
    }

    #[test]
    fn position_comme_le_serveur() {
        // Le serveur lit le scénario du catalogue encodé : position locale au 1/64 m.
        let p = pos_de(Lieu { zone: 0, x: 105_008.9, y: 6_848_456.6 }).unwrap();
        assert_eq!(p.local, [-491.093_75, -43.406_25]);
        // Écrit au centimètre.
        let mut d = doc();
        let id = d.objets()[0].id;
        d.deplacer(id, Lieu { zone: 0, x: 102_450.834_4, y: 6_848_000.005_1 }).unwrap();
        assert!(d.texte().contains("x = 102450.83"), "{}", d.texte());
        assert!(d.texte().contains("y = 6848000.01"), "{}", d.texte());
        d.deplacer_plusieurs(&[(id, Lieu { zone: 0, x: 102_451.0, y: 6_848_001.0 })]).unwrap();
        assert_eq!((d.objet(id).unwrap().lieu.x, d.objet(id).unwrap().lieu.y), (102_451.0, 6_848_001.0));
    }
}
