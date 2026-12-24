//! Textes du catalogue, en clés de traduction (E-05) : le sous-ensemble de Fluent qu'emploie
//! le mod `base`, et les noms des types (unités, aéronefs, navires, bombes, constructions,
//! ressources) qu'en tirent l'interface, le commandement, l'organigramme et l'éditeur.

use std::collections::BTreeMap;

use beta1_common::catalogue::Catalogue;

/// Textes du catalogue : `clé = valeur`, sur une ligne (le sous-ensemble de
/// Fluent qu'emploie le mod `base`) ; un mod chargé plus tard remplace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Textes(BTreeMap<String, String>);

impl Textes {
    /// Textes de tous les mods, dans l'ordre du catalogue.
    pub fn new(c: &Catalogue) -> Textes {
        let mut m = BTreeMap::new();
        for t in c.textes() {
            for ligne in t.source.lines() {
                let ligne = ligne.trim_end();
                if ligne.starts_with('#') || ligne.starts_with(' ') {
                    continue;
                }
                if let Some((cle, valeur)) = ligne.split_once(" = ") {
                    m.insert(cle.trim().to_owned(), valeur.trim().to_owned());
                }
            }
        }
        Textes(m)
    }
    /// Texte d'une clé, s'il existe.
    pub fn get(&self, cle: &str) -> Option<&str> {
        self.0.get(cle).map(String::as_str)
    }
    /// Texte d'une clé, ou la clé elle-même.
    pub fn texte(&self, cle: &str) -> String {
        self.0.get(cle).cloned().unwrap_or_else(|| cle.to_owned())
    }
    /// Nom d'un type d'unité.
    pub fn nom_unite(&self, c: &Catalogue, genre: u16) -> String {
        match c.unites().get(genre as usize) {
            Some(u) => self.texte(&format!("unite-{}", u.id)),
            None => format!("unité {genre}"),
        }
    }
    /// Nom d'un type de bombe.
    pub fn nom_bombe(&self, c: &Catalogue, bombe: u16) -> String {
        match c.bombes().get(usize::from(bombe)) {
            Some(b) => self.texte(&format!("bombe-{}", b.id)),
            None => format!("bombe {bombe}"),
        }
    }
    /// Nom d'un type de construction.
    pub fn nom_construction(&self, c: &Catalogue, genre: u16) -> String {
        match c.constructions().get(usize::from(genre)) {
            Some(x) => self.texte(&format!("construction-{}", x.id)),
            None => format!("construction {genre}"),
        }
    }
    /// Nom d'un plan de construction.
    pub fn nom_plan(&self, c: &Catalogue, plan: u16) -> String {
        match c.plans().get(usize::from(plan)) {
            Some(p) => self.texte(&format!("plan-{}", p.id)),
            None => format!("plan {plan}"),
        }
    }
    /// Nom d'une ressource (noms exacts de RESOURCES.md, texte `ressource-<id>`).
    pub fn nom_ressource(&self, c: &Catalogue, r: beta1_common::catalogue::IdRessource) -> String {
        match c.ressource(r) {
            Some(x) => self.texte(&format!("ressource-{}", x.id)),
            None => format!("ressource {}", r.0),
        }
    }
    /// Nom d'un type d'aéronef.
    pub fn nom_navire(&self, c: &Catalogue, genre: u16) -> String {
        match c.navires().get(genre as usize) {
            Some(n) => self.texte(&format!("navire-{}", n.id)),
            None => format!("navire {genre}"),
        }
    }

    pub fn nom_aeronef(&self, c: &Catalogue, genre: u16) -> String {
        match c.aeronefs().get(genre as usize) {
            Some(a) => self.texte(&format!("aeronef-{}", a.id)),
            None => format!("aéronef {genre}"),
        }
    }
}
