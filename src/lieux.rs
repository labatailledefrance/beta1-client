//! Lieux d'intérêt sur la carte et le globe (C-02), en logique pure :
//! catégories affichées, boutons, ce qu'on écrit en clair.
//!
//! Les catégories et leurs symboles viennent du mod ([`Categories`]). Un bouton par catégorie ; ce que le joueur
//! change est gardé dans ses préférences, rien côté serveur. De loin, seuls les lieux les plus importants
//! d'une catégorie se montrent ([`crate::importance`]).

use std::collections::BTreeMap;

use beta1_common::affichage::Affichage;
use beta1_common::affichage::lieux::{self as aff, CategorieLieux};
use beta1_common::catalogue::Catalogue;
use beta1_common::geo::{Pos, TileId};
use beta1_common::lieux::{CATEGORIES, Lieu, Lieux};
use beta1_common::piste::tiles_autour;
use beta1_common::protocol::{DepotVue, Garde};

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

/// Formes, dans l'ordre de celles de l'affichage ([`aff::FORMES`]).
const FORMES: [Forme; aff::FORMES.len()] =
    [Forme::Rond, Forme::Carre, Forme::Triangle, Forme::Losange, Forme::Plus, Forme::Sautoir, Forme::Hexagone];

/// Couleurs pour daltoniens (Okabe et Ito), dans l'ordre de celles de l'affichage
/// ([`aff::PALETTE`]).
const PALETTE: [[u8; 3]; aff::PALETTE.len()] = {
    use crate::accessibilite::okabe_ito::*;
    [BLANC, ORANGE, BLEU_CIEL, VERT_BLEU, JAUNE, BLEU, VERMILLON, POURPRE]
};

/// Catégories de lieux du serveur, dans l'ordre de leurs codes : celles de la chaîne, puis celles de ses mods.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Categories(Vec<CategorieLieux>);

impl Categories {
    /// Celles du catalogue `c`, telles que l'affichage `a` les montre ; ce qu'il ne décrit pas est gris, et se voit.
    pub fn new(c: &Catalogue, a: &Affichage) -> Categories {
        let inconnue = |id: &str| CategorieLieux {
            id: id.to_owned(),
            icone: id.to_owned(),
            couleur: [200; 3],
            daltonisme: (0, 0),
            visible: true,
            nommee: false,
            ecart: 0,
        };
        Categories(
            c.categories_lieux().map(|id| a.categorie_lieux(id).cloned().unwrap_or_else(|| inconnue(id))).collect(),
        )
    }

    /// Catégorie de code `code`.
    pub fn get(&self, code: u8) -> Option<&CategorieLieux> {
        self.0.get(usize::from(code))
    }

    /// Couleur (sRGB) du symbole de la catégorie `code`, pour daltoniens ou non.
    pub fn couleur(&self, code: u8, daltonisme: bool) -> [u8; 3] {
        self.get(code).map_or(PALETTE[0], |c| if daltonisme { PALETTE[usize::from(c.daltonisme.0)] } else { c.couleur })
    }

    /// Forme du symbole de la catégorie `code` : un rond sans les couleurs pour daltoniens, qui ne se distinguent que par
    /// paires (couleur, forme) (WCAG 1.4.1).
    pub fn forme(&self, code: u8, daltonisme: bool) -> Forme {
        self.get(code).filter(|_| daltonisme).map_or(Forme::Rond, |c| FORMES[usize::from(c.daltonisme.1)])
    }

    /// Pour chaque catégorie, à `echelle` mètres par pixel, l'écart (m) sous lequel un lieu ne se montre pas
    /// ([`crate::importance`]) ; `None` : le joueur l'a masquée.
    pub fn montrees(&self, boutons: &Boutons, echelle: f32) -> Vec<Option<f32>> {
        self.0.iter().map(|c| boutons.visible(c).then_some(f32::from(c.ecart) * echelle)).collect()
    }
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

/// Échelle (m par pixel) au-delà de laquelle aucun nom n'est écrit (globe entier).
pub const ECHELLE_NOMS: f32 = 4_000.0;
/// Catégorie des mairies.
const MAIRIES: &str = "mairies";

/// Écart au plus entre un dépôt de mairie et le lieu « mairie » qui lui donne son nom (m).
const PORTEE_NOM: f32 = 100.0;
/// Écart au plus entre un lieu et le dépôt de ses stocks, posé dessus (m) : l'arrondi.
const PORTEE_STOCKS: f32 = 1.0;

/// Lieux de la catégorie `categorie` : rang sur la carte, lieu.
pub fn de(lieux: &Lieux, categorie: u8) -> impl Iterator<Item = (usize, &Lieu)> {
    let debut = lieux.indice(categorie, 0).unwrap_or(lieux.lieux().len());
    lieux.lieux().iter().enumerate().skip(debut).take_while(move |(_, l)| l.categorie == categorie)
}

/// Lieux de la catégorie `categorie` dans la tile `t` et ses voisines, avec leur rang ; ils sont triés par catégorie puis
/// par tile.
fn autour(lieux: &Lieux, categorie: u8, t: TileId) -> impl Iterator<Item = (usize, &Lieu)> {
    let l = lieux.lieux();
    tiles_autour(t).flat_map(move |t| {
        let debut = l.partition_point(|x| (x.categorie, x.pos.tile) < (categorie, t));
        let ici = l.iter().enumerate().skip(debut);
        ici.take_while(move |(_, x)| (x.categorie, x.pos.tile) == (categorie, t))
    })
}

/// Lieu de la catégorie `categorie` le plus proche de `pos`, à moins de `portee` (un kilomètre au plus).
fn proche(lieux: &Lieux, categorie: u8, pos: Pos, portee: f32) -> Option<usize> {
    let a_portee = autour(lieux, categorie, pos.tile).map(|(k, x)| (x.pos.distance(pos), k)).filter(|x| x.0 <= portee);
    a_portee.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, k)| k)
}

/// Premier lieu, dans la tile `t` ou ses voisines, dont la place est dans une emprise (`contient`).
pub fn dans(lieux: &Lieux, t: TileId, contient: impl Fn(Pos) -> bool) -> Option<usize> {
    let derniere = lieux.lieux().last()?.categorie;
    (0..=derniere).find_map(|c| autour(lieux, c, t).find(|(_, x)| contient(x.pos)).map(|(k, _)| k))
}

/// La mairie dont l'hôtel de ville est en `pos`.
pub fn mairie_en(lieux: &Lieux, pos: Pos) -> Option<usize> {
    lieu_des_stocks(lieux, Garde::Mairie(0), pos)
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
    let derniere = lieux.lieux().last()?.categorie;
    let est_mairie = |c: u8| CATEGORIES.get(usize::from(c)) == Some(&MAIRIES);
    let mut siennes = (0..=derniere).filter(|c| est_mairie(*c) == mairie);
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

/// Clé du filtre des usines dans les préférences : aucune catégorie n'a d'identifiant qui commence ainsi.
const USINES: &str = "+usines";

/// Ce que le joueur montre ou masque, par identifiant de catégorie : ce qu'il n'a pas changé suit le mod.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Boutons(BTreeMap<String, bool>);

impl Boutons {
    /// Depuis le texte gardé dans les préférences (« mairies=1 ports=0 ») ; ce qui est illisible est ignoré.
    pub fn lire(s: &str) -> Boutons {
        let choix = |mot: &str| {
            let (id, v) = mot.split_once('=')?;
            Some((
                id.to_owned(),
                match v {
                    "0" => false,
                    "1" => true,
                    _ => return None,
                },
            ))
        };
        Boutons(s.split_whitespace().filter_map(choix).collect())
    }

    /// Texte à garder.
    pub fn ecrire(&self) -> String {
        let mots: Vec<String> = self.0.iter().map(|(id, v)| format!("{id}={}", u8::from(*v))).collect();
        mots.join(" ")
    }

    /// La catégorie `c` se voit.
    pub fn visible(&self, c: &CategorieLieux) -> bool {
        self.0.get(&c.id).copied().unwrap_or(c.visible)
    }

    /// Les usines et les raffineries se voient (A-09) : celles que tient l'armée à toute distance, même si leur catégorie est
    /// masquée.
    pub fn usines(&self) -> bool {
        self.0.get(USINES).copied().unwrap_or(true)
    }

    /// Montre ou masque les usines et les raffineries.
    pub fn basculer_usines(&mut self) {
        if self.0.remove(USINES).is_none() {
            self.0.insert(USINES.to_owned(), false);
        }
    }

    /// Montre ou masque la catégorie `c`.
    pub fn basculer(&mut self, c: &CategorieLieux) {
        let voulu = !self.visible(c);
        if voulu == c.visible {
            self.0.remove(&c.id);
        } else {
            self.0.insert(c.id.clone(), voulu);
        }
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::Contenu;

    use super::*;

    /// Des gares serrées, des mairies masquées, et une catégorie d'un mod.
    fn categories() -> Categories {
        let categorie = |id: &str, daltonisme, visible, ecart| CategorieLieux {
            id: id.into(),
            icone: "gare".into(),
            couleur: [210, 120, 255],
            daltonisme,
            visible,
            nommee: false,
            ecart,
        };
        let lieux = vec![
            categorie("gares", (7, 6), true, 32),
            categorie("mairies", (0, 0), false, 0),
            categorie("musees", (1, 1), true, 0),
        ];
        let x = crate::batiments::tests::avec_lieux(lieux);
        let c = Catalogue::new(Contenu { categories_lieux: vec!["musees".into()], ..Contenu::default() }).unwrap();
        Categories::new(&c, &x)
    }

    #[test]
    fn boutons() {
        let c = categories();
        let code = |id: &str| (0..15).find(|k| c.get(*k).is_some_and(|x| x.id == id)).unwrap();
        let (gares, mairies, musees) = (code("gares"), code("mairies"), code("musees"));
        assert_eq!(musees, 14, "à la suite de celles de la chaîne");
        let mut b = Boutons::default();
        let montree = |b: &Boutons, k: u8, echelle: f32| c.montrees(b, echelle)[usize::from(k)];
        assert_eq!((montree(&b, gares, 100.0), montree(&b, musees, 100.0)), (Some(3_200.0), Some(0.0)));
        assert_eq!(montree(&b, mairies, 1.0), None, "masquées par le mod");
        b.basculer(c.get(mairies).unwrap());
        b.basculer(c.get(gares).unwrap());
        assert_eq!((montree(&b, mairies, 1.0), montree(&b, gares, 1.0)), (Some(0.0), None));
        assert_eq!(b.ecrire(), "gares=0 mairies=1");
        assert_eq!(Boutons::lire(&b.ecrire()), b);
        b.basculer(c.get(gares).unwrap());
        assert_eq!(b.ecrire(), "mairies=1", "revenu à ce que dit le mod");
        // L'ancienne préférence, un chiffre par catégorie, ou n'importe quoi.
        assert_eq!(Boutons::lire("11111110111111"), Boutons::default());
        assert_eq!(Boutons::lire("gares=oui ports"), Boutons::default());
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
    fn symboles_pour_daltoniens_ou_non() {
        let c = categories();
        assert_eq!((c.forme(5, false), c.couleur(5, false)), (Forme::Rond, [210, 120, 255]));
        assert_eq!((c.forme(5, true), c.couleur(5, true)), (Forme::Hexagone, crate::accessibilite::okabe_ito::POURPRE));
        // Une catégorie que l'affichage ne décrit pas se voit quand même.
        assert_eq!((c.forme(6, true), c.get(6).map(|x| x.visible), c.get(15)), (Forme::Rond, Some(true), None));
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
