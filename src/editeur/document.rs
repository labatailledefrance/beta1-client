//! Le fichier du scénario : un document TOML lu et réécrit par `toml_edit`, qui garde les
//! commentaires, l'ordre et la mise en forme. L'éditeur ne touche que les entrées qu'il
//! sait poser (`[[scenario.groupes]]`, `[[scenario.aeronefs]]`, `[[scenario.navires]]`,
//! `[[scenario.constructions]]`, `[[scenario.depots]]`) ;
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

use beta1_common::geo::ZONES;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};

/// Genre d'objet posé par le scénario : un tableau de `[scenario]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Genre {
    /// Groupe d'unités (soldats, véhicules) ; le premier membre commande (D-01).
    Groupe,
    /// Aéronef posé.
    Aeronef,
    /// Dépôt de ressources, sans modèle.
    Depot,
    /// Construction déjà bâtie au départ (G-06).
    Construction,
    /// Navire à flot, ou embarcation à bord d'un autre (G-01).
    Navire,
}

impl Genre {
    /// Tous, dans l'ordre des listes.
    pub const TOUS: [Genre; 5] = [Genre::Groupe, Genre::Aeronef, Genre::Navire, Genre::Construction, Genre::Depot];

    /// Le genre a un cap (degrés, 0 = nord, sens horaire).
    pub fn a_un_cap(self) -> bool {
        self != Genre::Depot
    }

    /// Clé du tableau dans `[scenario]`.
    pub fn cle(self) -> &'static str {
        match self {
            Genre::Groupe => "groupes",
            Genre::Aeronef => "aeronefs",
            Genre::Depot => "depots",
            Genre::Construction => "constructions",
            Genre::Navire => "navires",
        }
    }

    /// Nom au pluriel, pour les listes.
    pub fn titre(self) -> &'static str {
        match self {
            Genre::Groupe => "Groupes",
            Genre::Aeronef => "Aéronefs",
            Genre::Depot => "Dépôts",
            Genre::Construction => "Constructions",
            Genre::Navire => "Navires",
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

/// Ce qui distingue un objet de son genre.
#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    Groupe {
        /// Types des membres (identifiants d'objets `unite`), dans l'ordre de commandement.
        membres: Vec<String>,
        /// Rayon dégagé de zombies au départ (m) ; `None` : celui du serveur par défaut.
        rayon_degage: Option<f64>,
        /// À bord de ce navire (son nom) au départ.
        a_bord: Option<String>,
    },
    Aeronef {
        /// Type (identifiant d'un objet `aeronef`).
        genre: String,
        /// Remplissage du réservoir, de 0 à 1 ; `None` : plein.
        carburant: Option<f64>,
    },
    Depot {
        /// Rayon où l'on y puise (m).
        rayon: f64,
        /// Stock par ressource (identifiant d'un objet `ressource`), dans l'ordre du fichier.
        stocks: Vec<(String, f64)>,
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
    },
}

impl Detail {
    /// Genre de l'objet.
    pub fn genre(&self) -> Genre {
        match self {
            Detail::Groupe { .. } => Genre::Groupe,
            Detail::Aeronef { .. } => Genre::Aeronef,
            Detail::Depot { .. } => Genre::Depot,
            Detail::Construction { .. } => Genre::Construction,
            Detail::Navire { .. } => Genre::Navire,
        }
    }

    /// Nom du navire à bord duquel il est.
    pub fn a_bord(&self) -> Option<&str> {
        match self {
            Detail::Groupe { a_bord, .. } | Detail::Navire { a_bord, .. } => a_bord.as_deref(),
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
    /// Cap (degrés, 0 = nord, sens horaire) ; 0 sans `cap` dans le fichier (et pour un dépôt).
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
    objets: Vec<Objet>,
    actives: Vec<Rectangle>,
    sans_zombie: Vec<Rectangle>,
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
        let mut d = Document { doc, objets: Vec::new(), actives: Vec::new(), sans_zombie: Vec::new() };
        d.relire()?;
        Ok(d)
    }

    /// Texte du document, tel qu'on l'écrit sur le disque.
    pub fn texte(&self) -> String {
        self.doc.to_string()
    }

    /// Objets posés, groupes, puis aéronefs, constructions, dépôts, chacun dans l'ordre du fichier.
    pub fn objets(&self) -> &[Objet] {
        &self.objets
    }

    /// Un objet.
    pub fn objet(&self, id: Id) -> Option<&Objet> {
        self.objets.iter().find(|o| o.id == id)
    }

    /// Le navire nommé à bord duquel est `o`, s'il existe (pour une embarcation : avant elle,
    /// comme le serveur l'exige).
    pub fn porteur(&self, o: &Objet) -> Option<&Objet> {
        let nom = o.detail.a_bord()?;
        self.objets
            .iter()
            .find(|n| n.detail.nom_navire() == Some(nom) && (o.id.genre != Genre::Navire || n.id.rang < o.id.rang))
    }

    /// Objets à bord du navire `id` (groupes et embarcations), dans l'ordre du document.
    pub fn a_bord_de(&self, id: Id) -> Vec<&Objet> {
        self.objets.iter().filter(|o| self.porteur(o).is_some_and(|n| n.id == id)).collect()
    }

    /// Tiles actives au démarrage.
    pub fn tiles_actives(&self) -> &[Rectangle] {
        &self.actives
    }

    /// Tiles sans zombie au départ.
    pub fn sans_zombie(&self) -> &[Rectangle] {
        &self.sans_zombie
    }

    /// Ajoute un objet à la fin de son tableau, juste après le dernier de son genre.
    pub fn ajouter(&mut self, lieu: Lieu, detail: &Detail) -> Result<Id, String> {
        let genre = detail.genre();
        let scenario = self.scenario_mut()?;
        // Rang d'affichage : après la dernière table du même genre, sinon à la fin du document.
        let position = scenario
            .get(genre.cle())
            .and_then(Item::as_array_of_tables)
            .and_then(|a| a.iter().filter_map(Table::position).max());
        let mut t = Table::new();
        t.decor_mut().set_prefix("\n");
        ecrire_lieu(&mut t, lieu);
        ecrire_detail(&mut t, detail);
        let a = scenario
            .entry(genre.cle())
            .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .ok_or_else(|| format!("scenario.{} n'est pas un tableau de tables", genre.cle()))?;
        if let Some(p) = position {
            t.set_position(Some(p));
        }
        a.push(t);
        let rang = a.len() - 1;
        self.relire()?;
        self.aligner_a_bord()?;
        Ok(Id { genre, rang })
    }

    /// Déplace un objet.
    pub fn deplacer(&mut self, id: Id, lieu: Lieu) -> Result<(), String> {
        ecrire_lieu(self.table_mut(id)?, lieu);
        self.relire()?;
        self.aligner_a_bord()
    }

    /// Déplace plusieurs objets d'un coup (glisser une sélection) : le document n'est relu
    /// qu'une fois.
    pub fn deplacer_plusieurs(&mut self, lieux: &[(Id, Lieu)]) -> Result<(), String> {
        for (id, lieu) in lieux {
            ecrire_lieu(self.table_mut(*id)?, *lieu);
        }
        self.relire()?;
        self.aligner_a_bord()
    }

    /// Tourne un objet (degrés, 0 = nord, sens horaire), ramené dans [0, 360[ ; un cap nul
    /// n'est pas écrit (c'est celui par défaut).
    pub fn tourner(&mut self, id: Id, cap: f64) -> Result<(), String> {
        if !id.genre.a_un_cap() {
            return Err("un dépôt n'a pas de cap".to_owned());
        }
        let cap = (cap.rem_euclid(360.0) * 1e6).round() / 1e6;
        let cap = if cap >= 360.0 { 0.0 } else { cap };
        ecrire_optionnel(self.table_mut(id)?, "cap", (cap != 0.0).then_some(cap));
        self.relire()
    }

    /// Change ce qui distingue un objet (membres, type, carburant, rayon, stocks, nom, à
    /// bord) ; son genre ne change pas. Un navire renommé emmène ses passagers : leur
    /// `a_bord` prend le nouveau nom ; son nom vidé, ils débarquent (à flot ou à terre, là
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
                ecrire_texte(self.table_mut(p)?, "a_bord", Some(n));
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

    /// Supprime un objet, avec le commentaire qui le précède. Les objets suivants du même
    /// genre changent de rang.
    pub fn supprimer(&mut self, id: Id) -> Result<(), String> {
        let a = self
            .scenario_mut()?
            .get_mut(id.genre.cle())
            .and_then(Item::as_array_of_tables_mut)
            .ok_or("objet introuvable")?;
        if id.rang >= a.len() {
            return Err("objet introuvable".to_owned());
        }
        a.remove(id.rang);
        if a.is_empty() {
            self.scenario_mut()?.remove(id.genre.cle());
        }
        self.relire()
    }

    fn scenario_mut(&mut self) -> Result<&mut Table, String> {
        self.doc.get_mut("scenario").and_then(Item::as_table_mut).ok_or_else(|| "pas de table [scenario]".to_owned())
    }

    fn table_mut(&mut self, id: Id) -> Result<&mut Table, String> {
        self.scenario_mut()?
            .get_mut(id.genre.cle())
            .and_then(Item::as_array_of_tables_mut)
            .and_then(|a| a.get_mut(id.rang))
            .ok_or_else(|| "objet introuvable".to_owned())
    }

    /// Relit les objets et les zones après une modification.
    fn relire(&mut self) -> Result<(), String> {
        let scenario = self.doc.get("scenario").and_then(Item::as_table).ok_or("pas de table [scenario]")?;
        let mut objets = Vec::new();
        for genre in Genre::TOUS {
            let tables = match scenario.get(genre.cle()) {
                None => continue,
                Some(Item::ArrayOfTables(a)) => a,
                Some(_) => {
                    return Err(format!(
                        "scenario.{0} : l'éditeur ne sait réécrire que des entrées [[scenario.{0}]]",
                        genre.cle()
                    ));
                }
            };
            for (rang, t) in tables.iter().enumerate() {
                let ou = format!("[[scenario.{}]] n° {}", genre.cle(), rang + 1);
                let lieu = lire_lieu(t).map_err(|e| format!("{ou} : {e}"))?;
                let detail = lire_detail(genre, t).map_err(|e| format!("{ou} : {e}"))?;
                let cap = match t.get("cap") {
                    None => 0.0,
                    Some(c) => nombre(Some(c)).filter(|c| c.is_finite()).ok_or(format!("{ou} : cap illisible"))?,
                };
                objets.push(Objet { id: Id { genre, rang }, lieu, cap, detail });
            }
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
        self.objets = objets;
        Ok(())
    }
}

/// Nombre TOML, entier ou réel.
fn nombre(v: Option<&Item>) -> Option<f64> {
    let v = v?.as_value()?;
    v.as_float().or_else(|| v.as_integer().map(|i| i as f64))
}

fn zone(nom: &str) -> Result<u8, String> {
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
            Detail::Groupe { membres, rayon_degage: nombre(t.get("rayon_degage")), a_bord: texte(t, "a_bord")? }
        }
        Genre::Aeronef => Detail::Aeronef {
            genre: t.get("type").and_then(Item::as_str).ok_or("type manquant")?.to_owned(),
            carburant: nombre(t.get("carburant")),
        },
        Genre::Depot => {
            let rayon = nombre(t.get("rayon")).ok_or("rayon manquant")?;
            let s = t.get("stocks").and_then(Item::as_table_like).ok_or("stocks manquants")?;
            let mut stocks = Vec::new();
            for (k, v) in s.iter() {
                stocks.push((k.to_owned(), nombre(Some(v)).ok_or_else(|| format!("stock de {k} illisible"))?));
            }
            Detail::Depot { rayon, stocks }
        }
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
        },
    })
}

/// Texte facultatif d'une table.
fn texte(t: &Table, cle: &str) -> Result<Option<String>, String> {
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
fn remplacer(t: &mut dyn TableLike, cle: &str, mut v: Value) {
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

fn arrondi(x: f64) -> f64 {
    (x * ARRONDI).round() / ARRONDI
}

fn ecrire_lieu(t: &mut Table, lieu: Lieu) {
    let nom = ZONES.get(usize::from(lieu.zone)).copied().unwrap_or(ZONES[0]);
    if t.get("zone").and_then(Item::as_str) != Some(nom) {
        remplacer(t, "zone", Value::from(nom));
    }
    remplacer(t, "x", Value::from(arrondi(lieu.x)));
    remplacer(t, "y", Value::from(arrondi(lieu.y)));
}

fn ecrire_optionnel(t: &mut Table, cle: &str, v: Option<f64>) {
    match v {
        Some(v) => remplacer(t, cle, Value::from(v)),
        None => {
            t.remove(cle);
        }
    }
}

/// Texte facultatif : écrit s'il change, retiré quand il est vide.
fn ecrire_texte(t: &mut Table, cle: &str, v: Option<&str>) {
    match v.filter(|v| !v.is_empty()) {
        Some(v) if t.get(cle).and_then(Item::as_str) == Some(v) => {}
        Some(v) => remplacer(t, cle, Value::from(v)),
        None => {
            t.remove(cle);
        }
    }
}

fn ecrire_detail(t: &mut Table, detail: &Detail) {
    match detail {
        Detail::Groupe { membres, rayon_degage, a_bord } => {
            ecrire_optionnel(t, "rayon_degage", *rayon_degage);
            let mut a: Array = membres.iter().map(String::as_str).collect();
            a.fmt();
            remplacer(t, "membres", Value::Array(a));
            ecrire_texte(t, "a_bord", a_bord.as_deref());
        }
        Detail::Navire { genre, nom, a_bord } => {
            if t.get("type").and_then(Item::as_str) != Some(genre.as_str()) {
                remplacer(t, "type", Value::from(genre.as_str()));
            }
            ecrire_texte(t, "nom", nom.as_deref());
            ecrire_texte(t, "a_bord", a_bord.as_deref());
        }
        Detail::Aeronef { genre, carburant } => {
            if t.get("type").and_then(Item::as_str) != Some(genre.as_str()) {
                remplacer(t, "type", Value::from(genre.as_str()));
            }
            ecrire_optionnel(t, "carburant", *carburant);
        }
        Detail::Construction { genre, niveau } => {
            if t.get("type").and_then(Item::as_str) != Some(genre.as_str()) {
                remplacer(t, "type", Value::from(genre.as_str()));
            }
            match niveau {
                0 => {
                    t.remove("niveau");
                }
                n => remplacer(t, "niveau", Value::from(i64::from(*n))),
            }
        }
        Detail::Depot { rayon, stocks } => {
            remplacer(t, "rayon", Value::from(*rayon));
            // Stocks modifiés en place : ordre, guillemets et commentaires gardés.
            let existe = t.get("stocks").and_then(Item::as_table_like).is_some();
            if !existe {
                t.insert("stocks", Item::Value(Value::InlineTable(InlineTable::new())));
            }
            if let Some(s) = t.get_mut("stocks").and_then(Item::as_table_like_mut) {
                let gardes: Vec<String> =
                    s.iter().map(|(k, _)| k.to_owned()).filter(|k| stocks.iter().any(|(r, _)| r == k)).collect();
                let partis: Vec<String> = s.iter().map(|(k, _)| k.to_owned()).filter(|k| !gardes.contains(k)).collect();
                for k in partis {
                    s.remove(&k);
                }
                for (r, q) in stocks {
                    remplacer(s, r, Value::from(*q));
                }
            }
        }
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
            Detail::Groupe { membres: vec!["vbci".into()], rayon_degage: Some(300.0), a_bord: None }
        );
        assert_eq!(o[2].detail, Detail::Aeronef { genre: "nh90-caiman-tth".into(), carburant: None });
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
        let id = d.ajouter(lieu, &Detail::Aeronef { genre: "tigre-hap".into(), carburant: Some(0.5) }).unwrap();
        assert_eq!(id, Id { genre: Genre::Aeronef, rang: 1 });
        let t = d.texte();
        let attendu = "type = \"nh90-caiman-tth\"\n\n[[scenario.aeronefs]]\nzone = \"LAMB93\"\nx = 104900.0\ny = 6848450.0\ntype = \"tigre-hap\"\ncarburant = 0.5\n\n# Dépôt de l'aérodrome.";
        assert!(t.contains(attendu), "{t}");
        assert_eq!(Document::lire(&t).unwrap().objets().len(), 5);
        // Un groupe : après la tête de pont, avant les stocks des lieux.
        let g = Detail::Groupe { membres: vec!["vbci".into(), "leclerc".into()], rayon_degage: None, a_bord: None };
        d.ajouter(lieu, &g).unwrap();
        let t = d.texte();
        let (avant, apres) = t.split_once("membres = [\"vbci\"]\n").unwrap();
        assert!(!avant.contains("leclerc"));
        assert!(apres.starts_with("\n[[scenario.groupes]]\nzone = \"LAMB93\""), "{apres}");
        assert!(apres.contains("membres = [\"vbci\", \"leclerc\"]\n\n[[scenario.stocks_lieux]]"), "{apres}");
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
        d.modifier(g, &Detail::Groupe { membres, rayon_degage: Some(80.0), a_bord: None }).unwrap();
        let a = Id { genre: Genre::Aeronef, rang: 0 };
        d.modifier(a, &Detail::Aeronef { genre: "nh90-caiman-tth".into(), carburant: Some(0.25) }).unwrap();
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
            Detail::Navire { genre: "eda-r".into(), nom: Some("eda-r-1".into()), a_bord: Some("pha".into()) }
        );
        assert_eq!(d.objet(pha).unwrap().cap, 270.0);
        assert_eq!(d.porteur(d.objet(eda).unwrap()).map(|o| o.id), Some(pha));
        assert_eq!(d.porteur(d.objet(vbci).unwrap()).map(|o| o.id), Some(eda));
        assert_eq!(d.a_bord_de(pha).iter().map(|o| o.id).collect::<Vec<_>>(), [eda]);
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
        // L'EDA-R et le groupe à son bord, en cascade ; le groupe à terre ne bouge pas.
        assert_eq!(d.objet(Id { genre: Genre::Navire, rang: 1 }).unwrap().lieu, ailleurs);
        assert_eq!(d.objet(Id { genre: Genre::Groupe, rang: 0 }).unwrap().lieu, ailleurs);
        assert_eq!(d.objet(Id { genre: Genre::Groupe, rang: 1 }).unwrap().lieu.x, 141_000.0);
        // Renommé, le PHA emmène son embarcation ; un nom vidé disparaît du fichier.
        let renomme = Detail::Navire { genre: "pha-mistral".into(), nom: Some("dixmude".into()), a_bord: None };
        d.modifier(pha, &renomme).unwrap();
        let t = d.texte();
        assert!(t.contains("nom = \"dixmude\"") && t.contains("a_bord = \"dixmude\""), "{t}");
        assert!(t.contains("a_bord = \"eda-r-1\""), "{t}");
        let anonyme = Detail::Navire { genre: "pha-mistral".into(), nom: Some(String::new()), a_bord: None };
        d.modifier(pha, &anonyme).unwrap();
        assert!(!d.texte().contains("dixmude"), "{}", d.texte());
        assert!(d.porteur(d.objet(Id { genre: Genre::Navire, rang: 1 }).unwrap()).is_none());
        // Un groupe qui monte à bord prend la position du navire.
        let g = Id { genre: Genre::Groupe, rang: 1 };
        let a_bord =
            Detail::Groupe { membres: vec!["fusilier".into()], rayon_degage: None, a_bord: Some("eda-r-1".into()) };
        d.modifier(g, &a_bord).unwrap();
        assert_eq!(d.objet(g).unwrap().lieu, ailleurs);
        // Un navire posé : type et cap, sans nom.
        let n = d
            .ajouter(ailleurs, &Detail::Navire { genre: "charles-de-gaulle".into(), nom: None, a_bord: None })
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
    fn scenario_vide() {
        let mut d = Document::lire(SCENARIO_VIDE).unwrap();
        assert!(d.objets().is_empty() && d.tiles_actives().is_empty());
        let lieu = Lieu { zone: 0, x: 104850.0, y: 6848500.0 };
        d.ajouter(lieu, &Detail::Aeronef { genre: "nh90-caiman-tth".into(), carburant: None }).unwrap();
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
