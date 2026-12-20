//! Ce que l'éditeur sait du catalogue reçu au handshake : les types par identifiant (celui
//! du TOML), leurs noms et leurs modèles (logique pure).

use std::collections::BTreeMap;

use beta1_common::catalogue::Categorie;
use bevy::prelude::Resource;

use super::document::{Detail, Objet};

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
    /// Il porte des embarcations (radier).
    pub(super) radier: bool,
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

/// Types du catalogue reçu au handshake, par identifiant, et leurs noms.
#[derive(Resource, Default)]
pub(super) struct Types {
    pub(super) pret: bool,
    pub(super) unites: BTreeMap<String, TypeUnite>,
    pub(super) aeronefs: BTreeMap<String, TypeAeronef>,
    pub(super) navires: BTreeMap<String, TypeNavire>,
    pub(super) constructions: BTreeMap<String, TypeConstruction>,
    /// Ressources : (identifiant, nom), dans l'ordre du catalogue.
    pub(super) ressources: Vec<(String, String)>,
}

impl Types {
    pub(super) fn nom_unite<'a>(&'a self, id: &'a str) -> &'a str {
        self.unites.get(id).map_or(id, |t| t.nom.as_str())
    }

    pub(super) fn nom_ressource<'a>(&'a self, id: &'a str) -> &'a str {
        self.ressources.iter().find(|(r, _)| r == id).map_or(id, |(_, n)| n.as_str())
    }

    /// Nom d'un objet dans les listes.
    pub(super) fn nom(&self, o: &Objet) -> String {
        match &o.detail {
            Detail::Groupe { membres, .. } => match membres.as_slice() {
                [] => "Groupe vide".to_owned(),
                [m] => self.nom_unite(m).to_owned(),
                [m, reste @ ..] => format!("{} + {}", self.nom_unite(m), reste.len()),
            },
            Detail::Aeronef { genre, .. } => self.aeronefs.get(genre).map_or(genre.as_str(), |t| &t.nom).to_owned(),
            Detail::Depot { stocks, .. } => format!("Dépôt ({} ressources)", stocks.len()),
            Detail::Construction { genre, niveau } => {
                let nom = self.constructions.get(genre).map_or(genre.as_str(), |t| &t.nom);
                if *niveau > 0 { format!("{nom} (niveau {niveau})") } else { nom.to_owned() }
            }
            Detail::Navire { genre, nom, .. } => {
                let t = self.navires.get(genre).map_or(genre.as_str(), |t| &t.nom);
                match nom {
                    Some(n) => format!("{t} « {n} »"),
                    None => t.to_owned(),
                }
            }
        }
    }

    /// Identifiants inconnus du catalogue dans un objet.
    pub(super) fn inconnus(&self, o: &Objet) -> Vec<String> {
        if !self.pret {
            return Vec::new();
        }
        match &o.detail {
            Detail::Groupe { membres, .. } => {
                membres.iter().filter(|m| !self.unites.contains_key(*m)).map(|m| format!("unité « {m} »")).collect()
            }
            Detail::Aeronef { genre, .. } => {
                (!self.aeronefs.contains_key(genre)).then(|| format!("aéronef « {genre} »")).into_iter().collect()
            }
            Detail::Depot { stocks, .. } => stocks
                .iter()
                .filter(|(r, _)| !self.ressources.iter().any(|(x, _)| x == r))
                .map(|(r, _)| format!("ressource « {r} »"))
                .collect(),
            Detail::Construction { genre, niveau } => match self.constructions.get(genre) {
                None => vec![format!("construction « {genre} »")],
                Some(t) if *niveau >= t.niveaux => vec![format!("niveau {niveau} (« {genre} » en a {})", t.niveaux)],
                Some(_) => Vec::new(),
            },
            Detail::Navire { genre, .. } => {
                (!self.navires.contains_key(genre)).then(|| format!("navire « {genre} »")).into_iter().collect()
            }
        }
    }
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
            aeronefs: BTreeMap::from([("nh90".into(), TypeAeronef { nom: "NH90 Caïman".into(), modele: None })]),
            constructions: BTreeMap::from([(
                "hesco".into(),
                TypeConstruction { nom: "HESCO".into(), indice: 0, categorie: Categorie::Defenses, niveaux: 2 },
            )]),
            ressources: vec![("f-34".into(), "Carburéacteur".into())],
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
"#;

    #[test]
    fn noms_et_identifiants_inconnus() {
        let doc = Document::lire(SCENARIO).unwrap();
        let t = types();
        // Rangés par genre : groupes, aéronefs, navires, constructions, dépôts.
        let noms: Vec<String> = doc.objets().iter().map(|o| t.nom(o)).collect();
        assert_eq!(
            noms,
            ["Chef de groupe + 2", "NH90 Caïman", "pha-mistral « pha »", "HESCO (niveau 2)", "Dépôt (2 ressources)"]
        );
        let inconnus: Vec<Vec<String>> = doc.objets().iter().map(|o| t.inconnus(o)).collect();
        assert_eq!(
            inconnus,
            [
                vec!["unité « grenadier »".to_owned()],
                vec![],
                vec!["navire « pha-mistral »".to_owned()],
                vec!["niveau 2 (« hesco » en a 2)".to_owned()],
                vec!["ressource « gazole »".to_owned()],
            ]
        );
        // Catalogue pas encore reçu : rien n'est inconnu.
        assert!(doc.objets().iter().all(|o| Types::default().inconnus(o).is_empty()));
        assert_eq!((t.nom_unite("grenadier"), t.nom_ressource("f-34")), ("grenadier", "Carburéacteur"));
    }
}
