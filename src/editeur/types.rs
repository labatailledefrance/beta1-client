//! Ce que l'éditeur sait du catalogue reçu au handshake : les types par identifiant (celui
//! du TOML), leurs noms et leurs modèles.

use std::collections::BTreeMap;

use beta1_common::affichage::GenreModele;
use beta1_common::catalogue::{
    Cargaison, Catalogue, Categorie, IdFormation, IdUnite, PontEnvol, TypeBombe, UniteCompte,
};
use beta1_common::lieux::DU_SCENARIO;
use beta1_common::protocol::Echelon;
use bevy::prelude::{Res, ResMut, Resource, info};

use super::batiments::degats;
use super::document::{Detail, Objet, Stocks};
use super::placement::ECART_FORMATION;
use crate::app::{StateRes, modele_de};
use crate::textes::Textes;

/// Ce que l'éditeur sait d'un type d'unité du catalogue.
#[derive(Debug, Clone)]
pub(super) struct TypeUnite {
    pub(super) nom: String,
    pub(super) vehicule: bool,
    /// Écart en formation (m).
    pub(super) ecart: f32,
    /// Gabarit au sol (m) d'un véhicule.
    pub(super) gabarit: [f32; 2],
    pub(super) modele: Option<String>,
    /// Pièce d'artillerie : canon relevé au-dessus de la cabine, comme en route au jeu.
    pub(super) artillerie: bool,
}

/// Ce que l'éditeur sait d'un type d'aéronef.
#[derive(Debug, Clone)]
pub(super) struct TypeAeronef {
    pub(super) nom: String,
    pub(super) modele: Option<String>,
    /// Chargements d'armement : identifiant et nom, dans l'ordre (le premier est celui par défaut).
    pub(super) chargements: Vec<(String, String)>,
    /// Il porte du fret.
    pub(super) fret: bool,
    /// Son chargement sans bombe, s'il en a un : il ne porte du fret qu'avec lui (bombardier d'eau).
    pub(super) vide: Option<String>,
    /// Où il apponte.
    pub(super) appontage: Appontage,
}

impl TypeAeronef {
    /// Il porte du fret avec ce chargement (`None` : celui par défaut).
    pub(super) fn porte(&self, chargement: Option<&str>) -> bool {
        let defaut = || self.chargements.first().map(|(id, _)| id.as_str());
        self.fret && (self.vide.is_none() || self.vide.as_deref() == chargement.or_else(defaut))
    }
}

/// Les ponts d'envol où se pose un aéronef.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Appontage {
    /// Tous (hélicoptère, drone à voilure tournante).
    #[default]
    Tous,
    /// Celui d'un porte-avions (avion embarqué).
    PorteAvions,
    /// Aucun (avion basé à terre).
    Aucun,
}

/// Ce que l'éditeur sait d'un type de navire.
#[derive(Debug, Clone)]
pub(super) struct TypeNavire {
    pub(super) nom: String,
    pub(super) modele: Option<String>,
    pub(super) longueur: f32,
    pub(super) largeur: f32,
    /// Engin de débarquement : il peut être à bord d'un navire à radier.
    pub(super) embarcation: bool,
    /// Places à bord : unités à pied, véhicules, embarcations (sur son radier).
    pub(super) places: [u16; 3],
    /// Colons qu'il prend au plus, sur ses places à pied (A-15).
    pub(super) colons: u16,
    /// Masse qu'il porte en cale (kg).
    pub(super) charge: f32,
    /// Ce que ses cales prennent.
    pub(super) cargaison: Cargaison,
    pub(super) pont: Option<PontEnvol>,
}

impl TypeNavire {
    /// Il porte des embarcations.
    pub(super) fn radier(&self) -> bool {
        self.places[2] > 0
    }
}

/// Ce que l'éditeur sait d'un type de construction.
#[derive(Debug, Clone)]
pub(super) struct TypeConstruction {
    pub(super) nom: String,
    /// Indice dans le catalogue.
    pub(super) indice: u16,
    pub(super) categorie: Categorie,
    pub(super) niveaux: u8,
}

/// Ce que l'éditeur sait d'un modèle de formation (D-01).
#[derive(Debug, Clone)]
pub(super) struct TypeFormation {
    pub(super) nom: String,
    /// Indice dans le catalogue.
    pub(super) indice: IdFormation,
    pub(super) echelon: Echelon,
    /// Elle a des subordonnées : on peut la décomposer.
    pub(super) decomposable: bool,
    /// Ses unités, subordonnées comprises ([`composition`]).
    pub(super) composition: Vec<(String, u32)>,
}

impl TypeFormation {
    /// Ses unités, subordonnées comprises.
    pub(super) fn effectif(&self) -> u32 {
        self.composition.iter().map(|(_, n)| n).sum()
    }
}

/// Types du catalogue reçu au handshake, par identifiant, et leurs noms.
#[derive(Resource, Default)]
pub(super) struct Types {
    pub(super) pret: bool,
    pub(super) unites: BTreeMap<String, TypeUnite>,
    pub(super) aeronefs: BTreeMap<String, TypeAeronef>,
    pub(super) navires: BTreeMap<String, TypeNavire>,
    pub(super) constructions: BTreeMap<String, TypeConstruction>,
    pub(super) formations: BTreeMap<String, TypeFormation>,
    /// Régiments : nom par identifiant.
    pub(super) regiments: BTreeMap<String, String>,
    /// Ressources : (identifiant, nom), dans l'ordre du catalogue.
    pub(super) ressources: Vec<(String, String)>,
    /// Masse d'une unité de chaque ressource (kg).
    pub(super) masses: BTreeMap<String, f32>,
    /// En quoi chacune se compte.
    pub(super) unites_compte: BTreeMap<String, UniteCompte>,
    /// Catégories des lieux qu'un scénario ajoute : (identifiant, nom), dans l'ordre du catalogue.
    pub(super) categories: Vec<(String, String)>,
    /// Missiles balistiques d'un SNLE : (identifiant, nom).
    pub(super) missiles: Vec<(String, String)>,
}

impl Types {
    /// Tous les types du catalogue `c` ; `modele` : le modèle 3D d'un objet, s'il en a un.
    pub(super) fn du_catalogue(c: &Catalogue, modele: impl Fn(GenreModele, &str) -> Option<String>) -> Types {
        let mut types = Types { pret: true, ..Default::default() };
        let textes = Textes::new(c);
        for (k, u) in c.unites().iter().enumerate() {
            let v = u.vehicule.as_ref();
            types.unites.insert(
                u.id.clone(),
                TypeUnite {
                    nom: textes.texte(&format!("unite-{}", u.id)),
                    vehicule: v.is_some(),
                    ecart: v.map_or(ECART_FORMATION, |v| v.ecart),
                    gabarit: v.map_or([0.6, 0.6], |v| [v.longueur, v.largeur]),
                    // Un fantassin nomme un personnage (`.vat`), pas un modèle de véhicule.
                    modele: v.and_then(|_| modele(GenreModele::Unite, &u.id)),
                    artillerie: crate::state::artillerie(c, k as u16),
                },
            );
        }
        for a in c.aeronefs() {
            types.aeronefs.insert(
                a.id.clone(),
                TypeAeronef {
                    nom: textes.texte(&format!("aeronef-{}", a.id)),
                    modele: modele(GenreModele::Aeronef, &a.id),
                    chargements: a
                        .chargements
                        .iter()
                        .map(|x| (x.id.clone(), textes.texte(&format!("chargement-{}", x.id))))
                        .collect(),
                    fret: a.fret.is_some(),
                    vide: a.chargements.iter().find(|x| x.bombe.is_none()).map(|x| x.id.clone()),
                    appontage: match &a.voilure_fixe {
                        None => Appontage::Tous,
                        Some(v) if v.embarque => Appontage::PorteAvions,
                        Some(_) => Appontage::Aucun,
                    },
                },
            );
        }
        for n in c.navires() {
            types.navires.insert(
                n.id.clone(),
                TypeNavire {
                    nom: textes.texte(&format!("navire-{}", n.id)),
                    modele: modele(GenreModele::Navire, &n.id),
                    longueur: n.longueur,
                    largeur: n.largeur,
                    embarcation: n.embarcation,
                    places: [n.passagers, n.vehicules, n.embarcations],
                    colons: n.colons,
                    charge: n.charge,
                    cargaison: n.cargaison,
                    pont: n.pont.clone(),
                },
            );
        }
        for (k, t) in c.constructions().iter().enumerate() {
            types.constructions.insert(
                t.id.clone(),
                TypeConstruction {
                    nom: textes.texte(&format!("construction-{}", t.id)),
                    indice: k as u16,
                    categorie: t.categorie,
                    niveaux: t.niveaux,
                },
            );
        }
        for (k, f) in c.formations().iter().enumerate() {
            let indice = IdFormation(k as u16);
            types.formations.insert(
                f.id.clone(),
                TypeFormation {
                    nom: textes.texte(&format!("formation-{}", f.id)),
                    indice,
                    echelon: f.echelon,
                    decomposable: !f.elements.is_empty(),
                    composition: composition(c, indice),
                },
            );
        }
        types.regiments =
            c.regiments().iter().map(|r| (r.id.clone(), textes.texte(&format!("regiment-{}", r.id)))).collect();
        types.ressources =
            c.ressources().iter().map(|r| (r.id.clone(), textes.texte(&format!("ressource-{}", r.id)))).collect();
        let ajoutees = c.categories_lieux().filter(|id| !DU_SCENARIO.contains(id));
        types.categories = ajoutees.map(|id| (id.to_owned(), textes.nom_categorie(id))).collect();
        types.masses = c.ressources().iter().map(|r| (r.id.clone(), r.masse)).collect();
        types.unites_compte = c.ressources().iter().map(|r| (r.id.clone(), r.unite)).collect();
        let balistique = |b: &&TypeBombe| b.nucleaire.as_ref().is_some_and(|n| n.balistique.is_some());
        types.missiles = c
            .bombes()
            .iter()
            .filter(balistique)
            .map(|b| (b.id.clone(), textes.texte(&format!("bombe-{}", b.id))))
            .collect();
        types
    }

    /// Un aéronef du type `aeronef` se pose sur le pont d'un navire du type `navire`.
    pub(super) fn apponte(&self, aeronef: &str, navire: &str) -> bool {
        let pont = self.navires.get(navire).and_then(|t| t.pont.as_ref());
        pont.is_some_and(|p| match self.aeronefs.get(aeronef).map(|t| t.appontage) {
            Some(Appontage::Tous) => true,
            Some(Appontage::PorteAvions) => p.avions,
            Some(Appontage::Aucun) | None => false,
        })
    }

    pub(super) fn nom_unite<'a>(&'a self, id: &'a str) -> &'a str {
        self.unites.get(id).map_or(id, |t| t.nom.as_str())
    }

    pub(super) fn nom_regiment<'a>(&'a self, id: &'a str) -> &'a str {
        self.regiments.get(id).map_or(id, String::as_str)
    }

    pub(super) fn nom_ressource<'a>(&'a self, id: &'a str) -> &'a str {
        self.ressources.iter().find(|(r, _)| r == id).map_or(id, |(_, n)| n.as_str())
    }

    pub(super) fn nom_categorie<'a>(&'a self, id: &'a str) -> &'a str {
        self.categories.iter().find(|(c, _)| c == id).map_or(id, |(_, n)| n.as_str())
    }

    /// Nom d'un objet dans les listes.
    pub(super) fn nom(&self, o: &Objet) -> String {
        match &o.detail {
            Detail::Groupe { membres, .. } => match membres.as_slice() {
                [] => "Groupe vide".to_owned(),
                [m] => self.nom_unite(m).to_owned(),
                [m, reste @ ..] => format!("{} + {}", self.nom_unite(m), reste.len()),
            },
            Detail::Formation { modele, regiment, .. } => {
                let nom = self.formations.get(modele).map_or(modele.as_str(), |t| &t.nom);
                match regiment {
                    Some(r) => format!("{} ({nom})", self.nom_regiment(r)),
                    None => nom.to_owned(),
                }
            }
            Detail::Aeronef { genre, .. } => self.aeronefs.get(genre).map_or(genre.as_str(), |t| &t.nom).to_owned(),
            Detail::Depot { stocks, .. } => format!("Dépôt ({} ressources)", stocks.len()),
            Detail::Construction { genre, niveau } => {
                let nom = self.constructions.get(genre).map_or(genre.as_str(), |t| &t.nom);
                if *niveau > 0 { format!("{nom} (niveau {niveau})") } else { nom.to_owned() }
            }
            Detail::Navire { genre, nom, cale, .. } => {
                let t = self.navires.get(genre).map_or(genre.as_str(), |t| &t.nom);
                match cale.nom_affiche.as_ref().or(nom.as_ref()) {
                    Some(n) => format!("{t} « {n} »"),
                    None => t.to_owned(),
                }
            }
            Detail::Batiment(b) => match b.genre() {
                "" => "Bâtiment".to_owned(),
                genre => format!("Bâtiment ({})", genre.to_lowercase()),
            },
            Detail::Retrait { batiment } => format!("Bâtiment {batiment} retiré"),
            Detail::Degats { batiment, part } => {
                format!("Bâtiment {batiment} ({})", degats(*part).to_lowercase())
            }
            Detail::Poche { nom, .. } | Detail::Fob { nom } | Detail::Site { nom, .. } => nom.clone(),
        }
    }

    /// Identifiants inconnus du catalogue dans un objet.
    pub(super) fn inconnus(&self, o: &Objet) -> Vec<String> {
        if !self.pret {
            return Vec::new();
        }
        let ressources = |stocks: &Stocks| -> Vec<String> {
            let inconnue = |(r, _): &&(String, f64)| !self.ressources.iter().any(|(x, _)| x == r);
            stocks.iter().filter(inconnue).map(|(r, _)| format!("ressource « {r} »")).collect()
        };
        let regiment = |r: &Option<String>| -> Vec<String> {
            r.iter().filter(|r| !self.regiments.contains_key(*r)).map(|r| format!("régiment « {r} »")).collect()
        };
        match &o.detail {
            Detail::Groupe { membres, regiment: r, .. } => {
                let mut v: Vec<String> = regiment(r);
                v.extend(membres.iter().filter(|m| !self.unites.contains_key(*m)).map(|m| format!("unité « {m} »")));
                v
            }
            Detail::Formation { modele, regiment: r, .. } => {
                let mut v: Vec<String> = regiment(r);
                v.extend((!self.formations.contains_key(modele)).then(|| format!("formation « {modele} »")));
                v
            }
            Detail::Aeronef { genre, emport, .. } => match self.aeronefs.get(genre) {
                None => vec![format!("aéronef « {genre} »")],
                Some(t) => {
                    let mut v = ressources(&emport.cargaison);
                    let inconnu = |c: &&String| !t.chargements.iter().any(|(x, _)| x == *c);
                    v.extend(emport.chargement.iter().filter(inconnu).map(|c| format!("chargement « {c} »")));
                    v
                }
            },
            Detail::Depot { stocks, .. } => ressources(stocks),
            Detail::Construction { genre, niveau } => match self.constructions.get(genre) {
                None => vec![format!("construction « {genre} »")],
                Some(t) if *niveau >= t.niveaux => vec![format!("niveau {niveau} (« {genre} » en a {})", t.niveaux)],
                Some(_) => Vec::new(),
            },
            Detail::Navire { genre, cale, .. } => {
                let mut v = ressources(&cale.stocks);
                v.extend(ressources(&cale.aviation));
                v.extend((!self.navires.contains_key(genre)).then(|| format!("navire « {genre} »")));
                v
            }
            Detail::Batiment(b) => b.inconnus(),
            Detail::Poche { stocks, .. } => ressources(stocks),
            Detail::Site { categorie, .. } => {
                let connue = self.categories.iter().any(|(c, _)| c == categorie);
                (!connue).then(|| format!("catégorie de lieux « {categorie} »")).into_iter().collect()
            }
            Detail::Retrait { .. } | Detail::Degats { .. } | Detail::Fob { .. } => Vec::new(),
        }
    }
}

/// Une fois le catalogue et l'affichage reçus : les types, leurs noms et leurs modèles.
pub(super) fn connaitre_types(state: Res<StateRes>, mut types: ResMut<Types>) {
    let s = &state.0;
    let (false, Some(c), Some(_)) = (types.pret, &s.catalogue, &s.affichage) else { return };
    *types = Types::du_catalogue(c, |genre, id| modele_de(s, genre, Some(id)));
    info!(
        "catalogue : {} unités, {} formations, {} aéronefs, {} navires, {} constructions, {} ressources",
        types.unites.len(),
        types.formations.len(),
        types.aeronefs.len(),
        types.navires.len(),
        types.constructions.len(),
        types.ressources.len()
    );
}

/// Unités d'une formation, subordonnées comprises, par type : identifiant et nombre, les plus nombreuses d'abord.
fn composition(c: &Catalogue, id: IdFormation) -> Vec<(String, u32)> {
    let mut nombres: BTreeMap<IdUnite, u32> = BTreeMap::new();
    let mut pile = vec![(id, 1)];
    // Chaque subordonnée est d'un échelon plus petit (vérifié au décodage) : la descente finit.
    while let Some((modele, n)) = pile.pop() {
        let Some(t) = c.formation(modele) else { continue };
        for u in &t.membres {
            *nombres.entry(*u).or_default() += n;
        }
        pile.extend(t.elements.iter().map(|e| (e.modele, n * u32::from(e.nombre))));
    }
    let mut v: Vec<(String, u32)> =
        nombres.into_iter().filter_map(|(u, n)| Some((c.unite(u)?.id.clone(), n))).collect();
    v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editeur::document::Document;

    fn types() -> Types {
        let unite = |nom: &str| TypeUnite {
            nom: nom.into(),
            vehicule: false,
            ecart: 2.0,
            gabarit: [0.6, 0.6],
            modele: None,
            artillerie: false,
        };
        Types {
            pret: true,
            unites: BTreeMap::from([("fusilier".into(), unite("Fusilier")), ("chef".into(), unite("Chef de groupe"))]),
            aeronefs: BTreeMap::from([(
                "nh90".into(),
                TypeAeronef {
                    nom: "NH90 Caïman".into(),
                    modele: None,
                    chargements: vec![],
                    fret: false,
                    vide: None,
                    appontage: Appontage::Tous,
                },
            )]),
            constructions: BTreeMap::from([(
                "hesco".into(),
                TypeConstruction { nom: "HESCO".into(), indice: 0, categorie: Categorie::Defenses, niveaux: 2 },
            )]),
            formations: BTreeMap::from([(
                "section".into(),
                TypeFormation {
                    nom: "Section d'infanterie".into(),
                    indice: IdFormation(0),
                    echelon: Echelon::Section,
                    decomposable: true,
                    composition: vec![],
                },
            )]),
            regiments: BTreeMap::from([("ri-126".into(), "126e RI".into())]),
            ressources: vec![("f-34".into(), "Carburéacteur".into())],
            categories: vec![("ports".into(), "Ports".into())],
            ..Default::default()
        }
    }

    const SCENARIO: &str = r#"[scenario]
graine = 1
[[scenario.groupes]]
zone = "LAMB93"
x = 104000.0
y = 6848000.0
membres = ["chef", "fusilier", "grenadier"]
[[scenario.formations]]
formation = "section"
zone = "LAMB93"
x = 104000.0
y = 6848000.0
regiment = "ri-126"
[[scenario.formations]]
formation = "compagnie"
zone = "LAMB93"
x = 104000.0
y = 6848000.0
regiment = "ri-999"
[[scenario.aeronefs]]
zone = "LAMB93"
x = 104000.0
y = 6848000.0
type = "nh90"
[[scenario.constructions]]
zone = "LAMB93"
x = 104000.0
y = 6848000.0
type = "hesco"
niveau = 2
[[scenario.depots]]
zone = "LAMB93"
x = 104000.0
y = 6848000.0
rayon = 100.0
stocks = { "f-34" = 100.0, "gazole" = 50.0 }
[[scenario.navires]]
zone = "LAMB93"
x = 104000.0
y = 6848000.0
type = "pha-mistral"
nom = "pha"
[[scenario.lieux]]
categorie = "ports"
zone = "LAMB93"
x = 104000.0
y = 6848000.0
nom = "Cale du Stiff"
[[scenario.lieux]]
categorie = "musees"
zone = "LAMB93"
x = 104000.0
y = 6848000.0
nom = "Musée des phares"
"#;

    #[test]
    fn noms_et_identifiants_inconnus() {
        let doc = Document::lire(SCENARIO).unwrap();
        let t = types();
        // Rangés par genre : groupes, formations, aéronefs, navires, constructions, dépôts, lieux.
        let noms: Vec<String> = doc.objets().iter().map(|o| t.nom(o)).collect();
        assert_eq!(
            noms,
            [
                "Chef de groupe + 2",
                "126e RI (Section d'infanterie)",
                "ri-999 (compagnie)",
                "NH90 Caïman",
                "pha-mistral « pha »",
                "HESCO (niveau 2)",
                "Dépôt (2 ressources)",
                "Cale du Stiff",
                "Musée des phares"
            ]
        );
        let inconnus: Vec<Vec<String>> = doc.objets().iter().map(|o| t.inconnus(o)).collect();
        assert_eq!(
            inconnus,
            [
                vec!["unité « grenadier »".to_owned()],
                vec![],
                vec!["régiment « ri-999 »".to_owned(), "formation « compagnie »".to_owned()],
                vec![],
                vec!["navire « pha-mistral »".to_owned()],
                vec!["niveau 2 (« hesco » en a 2)".to_owned()],
                vec!["ressource « gazole »".to_owned()],
                vec![],
                vec!["catégorie de lieux « musees »".to_owned()],
            ]
        );
        // Catalogue pas encore reçu : rien n'est inconnu.
        assert!(doc.objets().iter().all(|o| Types::default().inconnus(o).is_empty()));
        assert_eq!((t.nom_unite("grenadier"), t.nom_ressource("f-34")), ("grenadier", "Carburéacteur"));
    }

    #[test]
    fn composition_d_une_formation() {
        let c = crate::editeur::placement::tests::catalogue();
        let t = Types::du_catalogue(&c, |_, _| None);
        let section = &t.formations["section"];
        // Un chef et trois groupes de trois ; les plus nombreux d'abord.
        assert_eq!((section.effectif(), section.decomposable), (10, true));
        assert_eq!(section.composition[0], ("fusilier".to_owned(), 6));
        assert_eq!(section.composition[1], ("chef-de-groupe".to_owned(), 4));
        assert!(!t.formations["groupe-de-combat"].decomposable);
    }
}
