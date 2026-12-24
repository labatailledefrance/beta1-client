//! Plans de pose (CONSTRUCTIONS.md, Plans) écrits depuis l'éditeur (logique pure) : les constructions
//! choisies, autour d'un pivot au centre de leur emprise, dans `plans/<id>.toml` du mod. Le serveur
//! juge le fichier à son démarrage, comme le reste du catalogue.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use beta1_common::catalogue::{MAX_DECALAGE_PLAN, MAX_ELEMENTS_PLAN};

use super::document::{Detail, Lieu, Objet};
use crate::constructions::EMPILE;

/// Fichier du plan `id`, à côté du dossier du scénario (`mods/<mod>/scenarios/`) ; un scénario hors d'un
/// mod a le plan dans son propre dossier.
pub(super) fn chemin(scenario: &Path, id: &str) -> PathBuf {
    let dossier = scenario.parent().unwrap_or(Path::new(""));
    let du_mod = dossier.parent().filter(|m| m.join("mod.toml").is_file());
    du_mod.map_or_else(|| dossier.to_owned(), |m| m.join("plans")).join(format!("{id}.toml"))
}

/// Une construction à écrire.
struct Element<'a> {
    genre: &'a str,
    lieu: Lieu,
    cap: f64,
    niveau: u8,
}

/// Le plan des constructions parmi `objets` (le reste est laissé), en TOML : une ligne par élément, ceux du
/// bas d'abord ; et leur nombre. Refuse ce que le serveur refuserait à coup sûr : trop d'éléments, trop
/// loin du pivot, un étage sans l'élément du dessous.
pub(super) fn texte(objets: &[&Objet]) -> Result<(String, usize), String> {
    let mut elements: Vec<Element> = objets
        .iter()
        .filter_map(|o| match &o.detail {
            Detail::Construction { genre, niveau } => {
                Some(Element { genre, lieu: o.lieu, cap: o.cap, niveau: *niveau })
            }
            _ => None,
        })
        .collect();
    let Some(zone) = elements.first().map(|e| e.lieu.zone) else {
        return Err("Aucune construction dans la sélection".to_owned());
    };
    if elements.iter().any(|e| e.lieu.zone != zone) {
        return Err("Un plan tient dans un seul territoire".to_owned());
    }
    if elements.len() > MAX_ELEMENTS_PLAN {
        return Err(format!("{} constructions : un plan en a {MAX_ELEMENTS_PLAN} au plus", elements.len()));
    }
    let bornes = |f: fn(&Lieu) -> f64| {
        let v = || elements.iter().map(move |e| f(&e.lieu));
        (v().fold(f64::INFINITY, f64::min), v().fold(f64::NEG_INFINITY, f64::max))
    };
    let ((x0, x1), (y0, y1)) = (bornes(|l| l.x), bornes(|l| l.y));
    if (x1 - x0).max(y1 - y0) > 2.0 * f64::from(MAX_DECALAGE_PLAN) {
        return Err(format!("Plan trop étendu : {MAX_DECALAGE_PLAN} m de part et d'autre du pivot au plus"));
    }
    elements.sort_by_key(|e| e.niveau);
    let porte = |e: &Element, o: &Element| {
        let ecart = (e.lieu.x - o.lieu.x).hypot(e.lieu.y - o.lieu.y);
        o.genre == e.genre && o.cap == e.cap && o.niveau + 1 == e.niveau && ecart < f64::from(EMPILE)
    };
    if let Some(e) = elements.iter().find(|e| e.niveau > 0 && !elements.iter().any(|o| porte(e, o))) {
        return Err(format!("« {} » au niveau {} sans l'élément du dessous dans la sélection", e.genre, e.niveau));
    }
    let mut t = "# Plan enregistré depuis l'éditeur de scénario (CONSTRUCTIONS.md, Plans) ; pivot au centre.\n\
                 [plan]\nconstructions = [\n"
        .to_owned();
    for e in &elements {
        // Au centimètre : `+ 0.0` écrit 0.0, jamais -0.0.
        let ecart = |v: f64, a: f64, b: f64| ((v - (a + b) / 2.0) * 100.0).round() / 100.0 + 0.0;
        let (x, y) = (ecart(e.lieu.x, x0, x1), ecart(e.lieu.y, y0, y1));
        // Écrire dans un String n'échoue pas.
        let _ = write!(t, "    {{ type = {}, x = {x:?}, y = {y:?}", toml_edit::Value::from(e.genre));
        if e.cap != 0.0 {
            let _ = write!(t, ", cap = {:?}", e.cap);
        }
        if e.niveau > 0 {
            let _ = write!(t, ", niveau = {}", e.niveau);
        }
        t.push_str(" },\n");
    }
    t.push_str("]\n");
    Ok((t, elements.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editeur::document::{Genre, Id};

    fn objet(rang: usize, genre: &str, (x, y): (f64, f64), cap: f64, niveau: u8) -> Objet {
        Objet {
            id: Id { genre: Genre::Construction, rang },
            lieu: Lieu { zone: 0, x, y },
            cap,
            detail: Detail::Construction { genre: genre.to_owned(), niveau },
        }
    }

    #[test]
    fn un_plan_autour_de_son_centre() {
        // Le dessus avant le dessous dans le scénario : le plan les remet dans l'ordre de pose.
        let objets = [
            objet(0, "hesco", (100.0, 200.0), 90.0, 1),
            objet(1, "hesco", (100.0, 200.0), 90.0, 0),
            objet(2, "tente", (110.0, 204.006), 0.0, 0),
        ];
        let (t, n) = texte(&objets.iter().collect::<Vec<_>>()).unwrap();
        assert_eq!(n, 3);
        let lignes: Vec<&str> = t.lines().filter(|l| l.contains("type")).collect();
        assert_eq!(
            lignes,
            [
                r#"    { type = "hesco", x = -5.0, y = -2.0, cap = 90.0 },"#,
                r#"    { type = "tente", x = 5.0, y = 2.0 },"#,
                r#"    { type = "hesco", x = -5.0, y = -2.0, cap = 90.0, niveau = 1 },"#,
            ]
        );
        let doc: toml_edit::DocumentMut = t.parse().unwrap();
        assert_eq!(doc["plan"]["constructions"].as_array().map(|a| a.len()), Some(3));
    }

    #[test]
    fn refus_avant_d_ecrire() {
        let refus = |v: &[Objet]| texte(&v.iter().collect::<Vec<_>>()).unwrap_err();
        assert!(refus(&[]).contains("Aucune construction"));
        assert!(refus(&[objet(0, "hesco", (0.0, 0.0), 0.0, 1)]).contains("sans l'élément du dessous"));
        let loin = [objet(0, "hesco", (0.0, 0.0), 0.0, 0), objet(1, "hesco", (2100.0, 0.0), 0.0, 0)];
        assert!(refus(&loin).contains("trop étendu"));
    }

    #[test]
    fn dans_le_mod_du_scenario() {
        // Hors d'un mod : à côté du scénario.
        assert_eq!(chemin(Path::new("/ailleurs/essai.toml"), "fob"), Path::new("/ailleurs/fob.toml"));
    }
}
