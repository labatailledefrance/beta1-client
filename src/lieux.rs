//! Lieux d'intérêt sur la carte et le globe (C-02), en logique pure :
//! catégories affichées, boutons, ce qu'on écrit en clair.
//!
//! Un bouton par catégorie ; l'état est gardé dans les préférences du joueur,
//! rien côté serveur. Les catégories denses (mairies, gares, pistes, ports,
//! hôpitaux) ne s'affichent qu'à une échelle assez fine, et les sites militaires
//! (des centaines) qu'à l'échelle d'une région, faute encore de critère
//! d'importance dans les données ; les mairies sont masquées par défaut.

use beta1_common::geo::{Pos, TileId};
use beta1_common::lieux::{CATEGORIES, Lieu, Lieux};
use beta1_common::protocol::{DepotVue, Garde};

/// Nom affiché de chaque catégorie (ordre de [`CATEGORIES`]).
pub const NOMS: [&str; 14] = [
    "CTM",
    "FOB",
    "Centrales nucléaires",
    "Barrages",
    "Pistes",
    "Gares",
    "Ports",
    "Mairies",
    "Survivants",
    "Militaire",
    "Raffineries",
    "Armement",
    "Hôpitaux",
    "Eau potable",
];

/// Icône de chaque catégorie (`icones/lieux/<icone>.png` de la publication d'assets).
pub const ICONES: [&str; 14] = [
    "ctm",
    "fob",
    "cnpe",
    "barrage",
    "base-aerienne",
    "gare",
    "port",
    "mairie",
    "survivants",
    "base-militaire",
    "raffinerie",
    "usine-armement",
    "hopital",
    "eau-potable",
];

/// Couleur (sRGB) du symbole de chaque catégorie.
pub const COULEURS: [[u8; 3]; 14] = [
    [230, 60, 60],
    [80, 200, 255],
    [255, 220, 60],
    [90, 140, 255],
    [200, 200, 230],
    [210, 120, 255],
    [60, 200, 200],
    [240, 240, 240],
    [120, 255, 120],
    [150, 170, 90],
    [255, 150, 60],
    [200, 80, 40],
    [255, 90, 160],
    [80, 170, 255],
];

/// Forme du symbole d'une catégorie, au centre de son cercle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forme {
    Rond,
    Carre,
    Triangle,
    Losange,
    Plus,
    Sautoir,
    Hexagone,
}

/// Couleurs pour daltoniens (palette d'Okabe et Ito) et formes de chaque catégorie : la
/// couleur seule ne suffit pas à distinguer quatorze catégories, la paire (couleur, forme),
/// si (WCAG 1.4.1). Ordre de [`CATEGORIES`].
pub const DALTONISME: [([u8; 3], Forme); 14] = {
    use crate::accessibilite::okabe_ito::*;
    [
        (VERMILLON, Forme::Carre),
        (BLEU, Forme::Losange),
        (JAUNE, Forme::Triangle),
        (BLEU_CIEL, Forme::Carre),
        (BLANC, Forme::Plus),
        (POURPRE, Forme::Hexagone),
        (BLEU_CIEL, Forme::Losange),
        (BLANC, Forme::Rond),
        (VERT_BLEU, Forme::Rond),
        (VERT_BLEU, Forme::Sautoir),
        (ORANGE, Forme::Triangle),
        (VERMILLON, Forme::Sautoir),
        (VERMILLON, Forme::Plus),
        (BLEU, Forme::Rond),
    ]
};

/// Couleur (sRGB) du symbole de la catégorie `cat`, pour daltoniens ou non.
pub fn couleur(cat: u8, daltonisme: bool) -> [u8; 3] {
    let k = usize::from(cat).min(COULEURS.len() - 1);
    if daltonisme { DALTONISME[k].0 } else { COULEURS[k] }
}

/// Forme du symbole de la catégorie `cat` : un rond sans les couleurs pour daltoniens.
pub fn forme(cat: u8, daltonisme: bool) -> Forme {
    if daltonisme { DALTONISME[usize::from(cat).min(DALTONISME.len() - 1)].1 } else { Forme::Rond }
}

/// Sommets d'une forme dans un cercle de rayon 1, dans le plan (x, y) ; fermée (le premier
/// répété à la fin) ; `None` pour le rond, dessiné en cercle. Plus et sautoir : deux traits.
pub fn sommets(f: Forme) -> Option<Vec<[f32; 2]>> {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_3, TAU};
    let polygone = |n: usize, depart: f32| -> Vec<[f32; 2]> {
        (0..=n).map(|k| depart + TAU * k as f32 / n as f32).map(|a| [a.cos(), a.sin()]).collect()
    };
    match f {
        Forme::Rond => None,
        Forme::Carre => Some(polygone(4, FRAC_PI_2 / 2.0)),
        Forme::Triangle => Some(polygone(3, FRAC_PI_2)),
        Forme::Losange => Some(polygone(4, 0.0)),
        Forme::Hexagone => Some(polygone(6, FRAC_PI_3 / 2.0)),
        Forme::Plus => Some(vec![[-1.0, 0.0], [1.0, 0.0], [0.0, 0.0], [0.0, 1.0], [0.0, -1.0]]),
        Forme::Sautoir => {
            let d = std::f32::consts::FRAC_1_SQRT_2;
            Some(vec![[-d, -d], [d, d], [0.0, 0.0], [-d, d], [d, -d]])
        }
    }
}

/// Catégories denses : seulement de près.
const DENSES: [&str; 5] = ["mairies", "gares", "aerien", "ports", "hopitaux"];
/// Échelle (m par pixel) au-delà de laquelle les catégories denses sont cachées.
pub const ECHELLE_DENSE: f32 = 60.0;
/// Catégories nombreuses : jusqu'à l'échelle d'une région.
const NOMBREUSES: [&str; 1] = ["militaire"];
/// Échelle (m par pixel) au-delà de laquelle les catégories nombreuses sont cachées.
pub const ECHELLE_NOMBREUSE: f32 = 400.0;
/// Catégories dont le nom est écrit sur la carte.
const NOMMEES: [&str; 3] = ["fob", "ctm", "survivants"];
/// Échelle (m par pixel) au-delà de laquelle aucun nom n'est écrit (globe entier).
pub const ECHELLE_NOMS: f32 = 4_000.0;
/// Catégories masquées par défaut.
const MASQUEES: [&str; 1] = ["mairies"];

fn est(c: u8, liste: &[&str]) -> bool {
    CATEGORIES.get(usize::from(c)).is_some_and(|n| liste.contains(n))
}

/// Catégorie dense.
pub fn dense(c: u8) -> bool {
    est(c, &DENSES)
}

/// Nom écrit sur la carte.
pub fn nommee(c: u8) -> bool {
    est(c, &NOMMEES)
}

/// Écart au plus entre un dépôt de mairie et le lieu « mairie » qui lui donne son nom (m).
const PORTEE_NOM: f32 = 100.0;
/// Écart au plus entre un lieu et le dépôt de ses stocks, posé dessus (m) : l'arrondi.
const PORTEE_STOCKS: f32 = 1.0;

/// Lieux de la catégorie `categorie` : rang sur la carte, lieu.
pub fn de(lieux: &Lieux, categorie: u8) -> impl Iterator<Item = (usize, &Lieu)> {
    let debut = lieux.indice(categorie, 0).unwrap_or(lieux.lieux().len());
    lieux.lieux().iter().enumerate().skip(debut).take_while(move |(_, l)| l.categorie == categorie)
}

/// Lieu de la catégorie `categorie` le plus proche de `pos`, à moins de `portee` (un kilomètre au plus) ; les
/// lieux sont triés par catégorie puis par tile.
fn proche(lieux: &Lieux, categorie: u8, pos: Pos, portee: f32) -> Option<usize> {
    let l = lieux.lieux();
    let mut proche: Option<(f32, usize)> = None;
    for dx in -1..=1 {
        for dy in -1..=1 {
            let t = TileId { ix: pos.tile.ix + dx, iy: pos.tile.iy + dy };
            let debut = l.partition_point(|x| (x.categorie, x.pos.tile) < (categorie, t));
            let ici = l.iter().enumerate().skip(debut);
            for (k, x) in ici.take_while(|(_, x)| (x.categorie, x.pos.tile) == (categorie, t)) {
                let d = x.pos.distance(pos);
                if d <= portee && proche.is_none_or(|(e, _)| d < e) {
                    proche = Some((d, k));
                }
            }
        }
    }
    proche.map(|(_, k)| k)
}

/// Nom du lieu posé en `pos`, d'une de ces `categories` ; `None` : aucun, ou sans nom.
pub fn nom_en(lieux: &Lieux, mut categories: impl Iterator<Item = u8>, pos: Pos) -> Option<&str> {
    let k = categories.find_map(|c| proche(lieux, c, pos, PORTEE_STOCKS))?;
    Some(lieux.lieux()[k].nom.as_str()).filter(|n| !n.is_empty())
}

/// Lieu dont un dépôt porte les stocks : sa mairie, ou le lieu sur lequel il est posé.
pub fn lieu_du_depot(lieux: &Lieux, d: &DepotVue) -> Option<usize> {
    lieu_des_stocks(lieux, Garde::du_depot(d), d.pos)
}

/// Lieu dont la mairie ou le dépôt `g`, en `pos`, porte les stocks.
fn lieu_des_stocks(lieux: &Lieux, g: Garde, pos: Pos) -> Option<usize> {
    let (mairie, portee) = match g {
        Garde::Mairie(_) => (true, PORTEE_NOM),
        Garde::Depot(_) => (false, PORTEE_STOCKS),
        _ => return None,
    };
    let mut siennes = (0..CATEGORIES.len() as u8).filter(|c| est(*c, &["mairies"]) == mairie);
    siennes.find_map(|c| proche(lieux, c, pos, portee))
}

/// Nom d'un dépôt dans les listes : celui de son lieu (« Mairie de Roscanvel », « Hôpital de la
/// Cavale Blanche »), sinon « Mairie 32 », « Fosse commune 32 » ou « Dépôt 32 ».
pub fn nom_depot(d: &DepotVue, lieux: Option<&Lieux>) -> String {
    nom_des_stocks(Garde::du_depot(d), Some(d.pos), lieux)
}

/// Nom de ce qui garde des stocks en `pos` : comme [`nom_depot`] ; un véhicule ou un navire, son seul numéro.
pub fn nom_des_stocks(g: Garde, pos: Option<Pos>, lieux: Option<&Lieux>) -> String {
    let lieu = lieux.zip(pos).and_then(|(l, p)| l.lieux().get(lieu_des_stocks(l, g, p)?));
    if let Some(l) = lieu.filter(|l| !l.nom.is_empty()) {
        return l.nom.clone();
    }
    match g {
        Garde::Mairie(n) => format!("Mairie {n}"),
        Garde::Fosse(n) => format!("Fosse commune {n}"),
        Garde::Depot(n) => format!("Dépôt {n}"),
        Garde::Vehicule(n) => format!("Véhicule {n}"),
        Garde::Cale(n) => format!("Navire {n}"),
    }
}

/// Ce que dit la bulle d'un lieu : son nom (sinon son type), ce qu'il est, où en est sa garnison ; dessous, une
/// ligne chacun, son courant ou le redémarrage d'une centrale, et ce qu'il produit.
pub fn bulle(nom: &str, genre: &str, garnison: Option<String>, dessous: &[String]) -> String {
    let nom = if nom.is_empty() { genre } else { nom };
    let suite: Vec<&str> = [Some(genre).filter(|g| *g != nom), garnison.as_deref()].into_iter().flatten().collect();
    let suite = Some(suite.join(" · ")).filter(|s| !s.is_empty());
    let lignes: Vec<&str> = [Some(nom), suite.as_deref()].into_iter().flatten().collect();
    lignes.into_iter().chain(dessous.iter().map(String::as_str)).collect::<Vec<&str>>().join("\n")
}

/// Boutons : une catégorie visible ou non.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boutons(pub [bool; 14]);

impl Default for Boutons {
    fn default() -> Boutons {
        Boutons(std::array::from_fn(|k| !est(k as u8, &MASQUEES)))
    }
}

impl Boutons {
    /// Depuis le texte gardé dans les préférences (`1` ou `0` par catégorie) ; défaut si illisible.
    pub fn lire(s: &str) -> Boutons {
        let b: Vec<bool> = s.bytes().map(|o| o == b'1').collect();
        if b.len() == 14 && s.bytes().all(|o| o == b'0' || o == b'1') {
            Boutons(std::array::from_fn(|k| b[k]))
        } else {
            Boutons::default()
        }
    }

    /// Texte à garder.
    pub fn ecrire(&self) -> String {
        self.0.iter().map(|&v| if v { '1' } else { '0' }).collect()
    }

    /// Lieu de catégorie `c` affiché à l'échelle `echelle`.
    pub fn affiche(&self, c: u8, echelle: f32) -> bool {
        let limite = if dense(c) {
            ECHELLE_DENSE
        } else if est(c, &NOMBREUSES) {
            ECHELLE_NOMBREUSE
        } else {
            f32::INFINITY
        };
        self.0.get(usize::from(c)).copied().unwrap_or(false) && echelle <= limite
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boutons() {
        let b = Boutons::default();
        assert!(!b.0[7], "mairies masquées par défaut");
        assert!(b.0[1]);
        assert_eq!(Boutons::lire(&b.ecrire()), b);
        assert_eq!(Boutons::lire("n'importe quoi"), b);
        assert!(b.affiche(1, 10_000.0), "la FOB se voit du globe");
        assert!(b.affiche(6, 10.0) && !b.affiche(6, 500.0), "ports : seulement de près");
        assert!(b.affiche(9, 300.0) && !b.affiche(9, 1_500.0), "militaire : jusqu'à une région");
        assert!(b.affiche(2, 20_000.0), "centrales : jusqu'au globe");
        assert!(nommee(1) && !nommee(6));
    }

    #[test]
    fn bulle_d_un_lieu() {
        let garnison = || Some("à garder : 4/10".to_owned());
        assert_eq!(bulle("Port du Stiff", "Port", garnison(), &[]), "Port du Stiff\nPort · à garder : 4/10");
        assert_eq!(bulle("", "Port", garnison(), &[]), "Port\nà garder : 4/10");
        let dessous = ["alimenté par sa région".to_owned(), "ne produit rien".to_owned()];
        assert_eq!(
            bulle("Tarbes", "Usine", garnison(), &dessous),
            "Tarbes\nUsine · à garder : 4/10\nalimenté par sa région\nne produit rien"
        );
        assert_eq!(bulle("Gare de Brest", "Gares", None, &[]), "Gare de Brest\nGares");
        assert_eq!(bulle("", "Gares", None, &[]), "Gares");
    }

    #[test]
    fn paires_distinctes_pour_daltoniens() {
        for (k, a) in DALTONISME.iter().enumerate() {
            for b in &DALTONISME[k + 1..] {
                assert_ne!(a, b, "deux catégories avec la même couleur et la même forme");
            }
        }
        assert_eq!(forme(1, false), Forme::Rond);
        assert_eq!(couleur(1, false), COULEURS[1]);
        assert_ne!(couleur(1, true), COULEURS[1]);
        let t = sommets(Forme::Triangle).unwrap();
        assert_eq!(t.len(), 4);
        assert!((t[0][1] - 1.0).abs() < 1e-6, "pointe en haut");
        assert!(sommets(Forme::Rond).is_none());
    }

    #[test]
    fn noms_des_mairies() {
        use beta1_common::lieux::Lieu;
        let t = TileId { ix: 141, iy: 6828 };
        let pos = |tile: TileId, x: f32| Pos { tile, local: [x, -144.0] };
        let lieu = |categorie: u8, p: Pos, nom: &str| Lieu { categorie, pos: p, nom: nom.into() };
        let lieux = Lieux::new(vec![
            lieu(7, pos(t, -135.0), "Mairie de Roscanvel"),
            lieu(6, pos(t, -140.0), "Port du Bourg de Roscanvel"),
            lieu(7, pos(TileId { ix: 140, iy: 6828 }, 420.0), "Mairie voisine"),
            lieu(12, pos(t, 200.0), "Hôpital"),
        ])
        .unwrap();
        let depot = |x: f32, mairie: bool| DepotVue {
            numero: 32,
            pos: pos(t, x),
            rayon: 60.0,
            stocks: vec![],
            emballes: vec![],
            conteneurs: vec![],
            mairie,
            ferme: false,
            ruine: None,
            navire: None,
            fosse: None,
        };
        // Le dépôt à 7 m de la mairie prend son nom ; un dépôt ordinaire garde son numéro.
        assert_eq!(nom_depot(&depot(-142.0, true), Some(&lieux)), "Mairie de Roscanvel");
        assert_eq!(nom_depot(&depot(-142.0, false), Some(&lieux)), "Dépôt 32");
        let fosse = beta1_common::protocol::FosseVue { corps: 3, capacite: 500 };
        let fosse = DepotVue { fosse: Some(fosse), ..depot(-142.0, false) };
        assert_eq!(nom_depot(&fosse, Some(&lieux)), "Fosse commune 32");
        // Plus proche de la mairie de la tile voisine (de l'autre côté du bord) : la sienne.
        assert_eq!(nom_depot(&depot(-480.0, true), Some(&lieux)), "Mairie voisine");
        // Les stocks d'un lieu portent son nom ; un dépôt posé à côté, non.
        assert_eq!(nom_depot(&depot(200.0, false), Some(&lieux)), "Hôpital");
        assert_eq!(nom_depot(&depot(210.0, false), Some(&lieux)), "Dépôt 32");
        // Loin de toute mairie, ou sans les lieux : son numéro.
        assert_eq!(nom_depot(&depot(300.0, true), Some(&lieux)), "Mairie 32");
        assert_eq!(nom_depot(&depot(-142.0, true), None), "Mairie 32");
    }
}
