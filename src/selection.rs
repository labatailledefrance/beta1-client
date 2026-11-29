//! Sélection des unités et textes du catalogue (logique pure, testée en natif).
//!
//! Clic : l'unité la plus proche du curseur, à quelques pixels près ; Maj +
//! clic l'ajoute ou la retire. Maj + glisser : toutes les unités du rectangle.
//! Clic droit : la sélection rejoint le point (en formation, le serveur la
//! place) ; T : elle tient sa position.

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::protocol::UniteVue;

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
}

/// Unités sélectionnées, par numéro.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection(pub BTreeSet<u32>);

impl Selection {
    /// Clic en `p` : l'unité la plus proche à moins de `rayon` m. Sans `ajouter`, elle remplace
    /// la sélection (un clic dans le vide la vide) ; avec, elle y entre ou en sort.
    pub fn cliquer(&mut self, unites: &[UniteVue], p: Pos, rayon: f32, ajouter: bool) {
        let proche = unites
            .iter()
            .map(|u| (u.pos.distance(p), u.numero))
            .filter(|(d, _)| *d <= rayon)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, n)| n);
        if !ajouter {
            self.0.clear();
        }
        if let Some(n) = proche {
            if ajouter && self.0.contains(&n) {
                self.0.remove(&n);
            } else {
                self.0.insert(n);
            }
        }
    }

    /// Toutes les unités du rectangle de coins `a` et `b`, ajoutées à la sélection si `ajouter`.
    pub fn rectangle(&mut self, unites: &[UniteVue], a: Pos, b: Pos, ajouter: bool) {
        if !ajouter {
            self.0.clear();
        }
        let v = a.vector_to(b);
        let (x0, x1) = (v[0].min(0.0), v[0].max(0.0));
        let (y0, y1) = (v[1].min(0.0), v[1].max(0.0));
        for u in unites {
            let w = a.vector_to(u.pos);
            if (x0..=x1).contains(&w[0]) && (y0..=y1).contains(&w[1]) {
                self.0.insert(u.numero);
            }
        }
    }

    /// Oublie les unités qui ne sont plus vues (perdues, ou hors de la vue).
    pub fn garder_vues(&mut self, unites: &[UniteVue]) {
        let vues: BTreeSet<u32> = unites.iter().map(|u| u.numero).collect();
        self.0.retain(|n| vues.contains(n));
    }

    /// Numéros, croissants.
    pub fn numeros(&self) -> Vec<u32> {
        self.0.iter().copied().collect()
    }

    /// « Sélection : Chef de groupe, Fusilier ×5 », ou une aide sans sélection.
    pub fn resume(&self, unites: &[UniteVue], c: Option<&Catalogue>, textes: &Textes) -> String {
        if self.0.is_empty() {
            return "Clic : choisir une unité — Maj + glisser : plusieurs".to_owned();
        }
        let mut par_genre: BTreeMap<u16, usize> = BTreeMap::new();
        for u in unites.iter().filter(|u| self.0.contains(&u.numero)) {
            *par_genre.entry(u.genre).or_default() += 1;
        }
        let noms: Vec<String> = par_genre
            .into_iter()
            .map(|(g, n)| {
                let nom = c.map_or_else(|| format!("unité {g}"), |c| textes.nom_unite(c, g));
                if n > 1 { format!("{nom} ×{n}") } else { nom }
            })
            .collect();
        format!("Sélection : {} — clic droit : y aller, T : tenir", noms.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::catalogue::{ClasseItineraire, Contenu, IdItineraire, Textes as Source, TypeUnite};
    use beta1_common::geo::TileId;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };

    fn u(numero: u32, genre: u16, d: [f32; 2]) -> UniteVue {
        UniteVue { numero, genre, pos: BREST.offset(d), cap: 0, drapeaux: 0, but: None }
    }

    fn catalogue() -> Catalogue {
        let unite = |id: &str| TypeUnite {
            id: id.into(),
            itineraire: IdItineraire(0),
            vitesse_marche: 1.4,
            vitesse_course: 3.5,
            arme: None,
            dotation: 0,
        };
        Catalogue::new(Contenu {
            mods: vec![("base".into(), "0.1.0".into())],
            itineraires: vec![ClasseItineraire {
                id: "pieton".into(),
                masse_t: 0,
                largeur_dm: 0,
                hauteur_dm: 0,
                chenille: true,
                vmax: [8; 7],
            }],
            unites: vec![unite("chef-de-groupe"), unite("fusilier")],
            textes: vec![Source {
                module: "base".into(),
                chemin: "locales/fr/base.ftl".into(),
                source: "# Textes\n\nunite-chef-de-groupe = Chef de groupe\nunite-fusilier = Fusilier\n".into(),
            }],
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn clic_rectangle_et_resume() {
        let unites = [u(0, 0, [0.0, 0.0]), u(1, 1, [2.0, 0.0]), u(2, 1, [4.0, 0.0]), u(3, 1, [50.0, 0.0])];
        let mut s = Selection::default();
        s.cliquer(&unites, BREST.offset([1.8, 0.3]), 1.5, false);
        assert_eq!(s.numeros(), [1]);
        s.cliquer(&unites, BREST.offset([0.1, 0.0]), 1.5, true);
        assert_eq!(s.numeros(), [0, 1]);
        s.cliquer(&unites, BREST.offset([0.1, 0.0]), 1.5, true);
        assert_eq!(s.numeros(), [1], "Maj + clic retire");
        s.cliquer(&unites, BREST.offset([20.0, 0.0]), 1.5, false);
        assert!(s.numeros().is_empty(), "clic dans le vide");
        s.rectangle(&unites, BREST.offset([5.0, 1.0]), BREST.offset([-1.0, -1.0]), false);
        assert_eq!(s.numeros(), [0, 1, 2]);
        let c = catalogue();
        let t = Textes::new(&c);
        assert_eq!(
            s.resume(&unites, Some(&c), &t),
            "Sélection : Chef de groupe, Fusilier ×2 — clic droit : y aller, T : tenir"
        );
        s.garder_vues(&unites[1..]);
        assert_eq!(s.numeros(), [1, 2]);
    }
}
