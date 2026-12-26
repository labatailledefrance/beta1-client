//! Textes du catalogue, en clés de traduction (E-05) : le sous-ensemble de Fluent qu'emploie
//! le mod `base`, et les noms des types (unités, aéronefs, navires, trains, bombes, constructions,
//! ressources) qu'en tirent l'interface, le commandement, l'organigramme et l'éditeur.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, IdRegiment, IdRessource, UniteCompte};

use crate::nombres::{nombre, precise};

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
    /// Nom d'une catégorie de lieux.
    pub fn nom_categorie(&self, id: &str) -> String {
        self.texte(&format!("categorie_lieux-{id}"))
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
    pub fn nom_ressource(&self, c: &Catalogue, r: IdRessource) -> String {
        match c.ressource(r) {
            Some(x) => self.texte(&format!("ressource-{}", x.id)),
            None => format!("ressource {}", r.0),
        }
    }
    /// Une quantité et sa ressource dans une phrase : « 30 sacs de sable », « 1 gabion HESCO »,
    /// « 200 kg de bois ». Le singulier est le texte `ressource-<id>-un`, à défaut le nom.
    pub fn compte(&self, c: &Catalogue, r: IdRessource, q: f32) -> String {
        let nom = minuscule(&self.nom_ressource(c, r));
        match c.ressource(r) {
            Some(x) if x.unite != UniteCompte::Piece => {
                let voyelle = nom.starts_with(['a', 'e', 'é', 'è', 'ê', 'i', 'o', 'u']);
                format!("{} {}{nom}", precise(q, Some(x.unite)), if voyelle { "d'" } else { "de " })
            }
            x => {
                let un = x.and_then(|x| self.get(&format!("ressource-{}-un", x.id))).filter(|_| q < 2.0);
                format!("{} {}", nombre(q), un.unwrap_or(&nom))
            }
        }
    }
    /// Nom d'un type de navire.
    pub fn nom_navire(&self, c: &Catalogue, genre: u16) -> String {
        match c.navires().get(genre as usize) {
            Some(n) => self.texte(&format!("navire-{}", n.id)),
            None => format!("navire {genre}"),
        }
    }

    /// Nom d'un type de train.
    pub fn nom_train(&self, c: &Catalogue, genre: u16) -> String {
        match c.trains().get(usize::from(genre)) {
            Some(t) => self.texte(&format!("train-{}", t.id)),
            None => format!("train {genre}"),
        }
    }

    /// Noms de ces régiments, séparés par des virgules.
    pub fn noms_regiments(&self, c: &Catalogue, regiments: &[IdRegiment]) -> String {
        let types = regiments.iter().filter_map(|r| c.regiments().get(usize::from(r.0)));
        types.map(|r| self.texte(&format!("regiment-{}", r.id))).collect::<Vec<_>>().join(", ")
    }

    /// Nom d'un type d'aéronef.
    pub fn nom_aeronef(&self, c: &Catalogue, genre: u16) -> String {
        match c.aeronefs().get(genre as usize) {
            Some(a) => self.texte(&format!("aeronef-{}", a.id)),
            None => format!("aéronef {genre}"),
        }
    }
}

/// Un nom au milieu d'une phrase : sa première lettre en minuscule, ses sigles gardés.
pub fn minuscule(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |p| p.to_lowercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::{self, Contenu, TypeRessource};

    use super::*;

    #[test]
    fn quantites_dans_une_phrase() {
        let r = |id: &str, unite| TypeRessource { id: id.into(), unite, masse: 1.0, volume: 1.0, feu: 0.0 };
        let source = "ressource-gabions = Gabions HESCO\nressource-gabions-un = gabion HESCO\n\
                      ressource-palettes = Palettes\nressource-bois = Bois\nressource-acier = Acier\n";
        let contenu = Contenu {
            ressources: vec![
                r("acier", UniteCompte::Kilogramme),
                r("bois", UniteCompte::Kilogramme),
                r("gabions", UniteCompte::Piece),
                r("palettes", UniteCompte::Piece),
            ],
            textes: vec![catalogue::Textes { module: "base".into(), chemin: "fr.ftl".into(), source: source.into() }],
            ..crate::commandement::tests::contenu()
        };
        let c = Catalogue::new(contenu).unwrap();
        let t = Textes::new(&c);
        let compte = |r, q| t.compte(&c, IdRessource(r), q);
        assert_eq!([compte(2, 1.0), compte(2, 12.0)], ["1 gabion HESCO", "12 gabions HESCO"]);
        assert_eq!(compte(3, 1.0), "1 palettes", "sans singulier au catalogue : son nom");
        assert_eq!([compte(1, 200.0), compte(0, 2.5)], ["200 kg de bois", "2,5 kg d'acier"]);
        assert_eq!(minuscule("Éléments en béton"), "éléments en béton");
    }
}
