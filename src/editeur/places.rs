//! Places que le scénario donne lui-même aux groupes d'une formation (G-06), un par un, au lieu de son dispositif :
//! lues, tournées avec elle, partagées entre ses subordonnées quand on la décompose, réécrites sans perte.
//!
//! Elles sont rangées en profondeur d'abord (le commandement, puis chaque subordonnée), comme le serveur les lit.

use toml_edit::{Array, InlineTable, Item, Table, Value};

use super::document::{arrondi, remplacer};

/// Clé des places dans une entrée `[[scenario.formations]]`.
const CLE: &str = "places";

/// Place d'un groupe d'une formation posée.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// Depuis la position de la formation (m vers l'est, m vers le nord).
    pub ecart: [f64; 2],
    /// Cap (degrés, 0 = nord, sens horaire).
    pub cap: f64,
    /// Ordre du départ de ce seul groupe, tel que le fichier l'écrit : l'éditeur le garde, sans le lire.
    pub ordre: Option<String>,
}

impl Place {
    fn lire(v: &Value) -> Option<Place> {
        let t = v.as_inline_table()?;
        let nombre = |cle: &str| {
            let v = t.get(cle)?;
            v.as_float().or_else(|| v.as_integer().map(|i| i as f64)).filter(|x| x.is_finite())
        };
        let ordre = t.get("ordre").map(|o| o.to_string().trim().to_owned());
        Some(Place { ecart: [nombre("x")?, nombre("y")?], cap: nombre("cap").unwrap_or_default(), ordre })
    }

    fn table(&self) -> InlineTable {
        let mut t = InlineTable::new();
        t.insert("x", Value::from(arrondi(self.ecart[0])));
        t.insert("y", Value::from(arrondi(self.ecart[1])));
        if self.cap != 0.0 {
            t.insert("cap", Value::from(self.cap));
        }
        if let Some(o) = self.ordre.as_ref().and_then(|o| o.parse::<Value>().ok()) {
            t.insert("ordre", o);
        }
        t
    }

    /// La place, tournée de `degres` (sens horaire) autour de la position de la formation.
    fn tournee(self, degres: f64) -> Place {
        let ([x, y], (s, c)) = (self.ecart, degres.to_radians().sin_cos());
        let cap = ((self.cap + degres).rem_euclid(360.0) * 1e6).round() / 1e6;
        Place { ecart: [x * c + y * s, y * c - x * s], cap: if cap >= 360.0 { 0.0 } else { cap }, ..self }
    }
}

/// Places d'une entrée `[[scenario.formations]]` ; aucune : tous ses groupes sont dans son dispositif.
pub(super) fn lire(t: &Table) -> Result<Vec<Place>, String> {
    let Some(a) = t.get(CLE) else { return Ok(Vec::new()) };
    let a = a.as_array().ok_or("places : un tableau attendu")?;
    let place =
        |(k, v): (usize, &Value)| Place::lire(v).ok_or_else(|| format!("places, n° {} : x et y attendus", k + 1));
    a.iter().enumerate().map(place).collect()
}

/// Écrit les places si elles changent, une par ligne ; aucune : la clé est retirée.
pub(super) fn ecrire(t: &mut Table, places: &[Place]) {
    if places.is_empty() {
        t.remove(CLE);
        return;
    }
    if lire(t).is_ok_and(|l| l == places) {
        return;
    }
    let mut a = Array::new();
    for p in places {
        let mut v = Value::InlineTable(p.table());
        v.decor_mut().set_prefix("\n  ");
        a.push_formatted(v);
    }
    a.set_trailing_comma(true);
    a.set_trailing("\n");
    remplacer(t, CLE, Value::Array(a));
}

/// Tourne les places d'une entrée de `degres` (sens horaire), avec la formation.
pub(super) fn tourner(t: &mut Table, degres: f64) -> Result<(), String> {
    let places: Vec<Place> = lire(t)?.into_iter().map(|p| p.tournee(degres)).collect();
    ecrire(t, &places);
    Ok(())
}

/// Ordre du départ du premier groupe d'une entrée, son commandement.
pub(super) fn ordre_du_commandement(t: &Table) -> Option<Item> {
    let ordre = lire(t).ok()?.into_iter().next()?.ordre?;
    ordre.parse::<Value>().ok().map(Item::Value)
}

/// Les places d'une subordonnée, vues de sa position à elle, `ecart` (m) depuis celle de la formation.
pub(super) fn vues_de(places: &[Place], ecart: [f64; 2]) -> Vec<Place> {
    let vue = |p: &Place| Place { ecart: [p.ecart[0] - ecart[0], p.ecart[1] - ecart[1]], ..p.clone() };
    places.iter().map(vue).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTREE: &str = r#"
places = [
  # Le poste de commandement.
  { x = -3, y = 10.5, cap = 58.5 },
  { x = 20.0, y = 0.0, ordre = { poster = { x = 1.0, y = 2.0 } } },
]
"#;

    fn table(t: &str) -> toml_edit::DocumentMut {
        t.parse().unwrap()
    }

    #[test]
    fn relues_sans_rien_changer() {
        let mut d = table(ENTREE);
        let places = lire(&d).unwrap();
        assert_eq!((places.len(), places[0].ecart, places[0].cap, places[1].cap), (2, [-3.0, 10.5], 58.5, 0.0));
        assert_eq!(places[1].ordre.as_deref(), Some("{ poster = { x = 1.0, y = 2.0 } }"));
        ecrire(&mut d, &places);
        assert_eq!(d.to_string(), ENTREE);
        assert!(lire(&table("places = [{ x = 1.0 }]")).is_err());
        assert!(lire(&table("places = 3")).is_err());
        ecrire(&mut d, &[]);
        assert!(lire(&d).unwrap().is_empty());
    }

    #[test]
    fn tournees_avec_la_formation() {
        let mut d = table(ENTREE);
        // Un quart de tour dans le sens horaire : ce qui était à l'est passe au sud.
        tourner(&mut d, 90.0).unwrap();
        let places = lire(&d).unwrap();
        assert_eq!((places[0].ecart, places[0].cap), ([10.5, 3.0], 148.5));
        assert_eq!((places[1].ecart, places[1].cap), ([0.0, -20.0], 90.0));
        assert_eq!(places[1].ordre.as_deref(), Some("{ poster = { x = 1.0, y = 2.0 } }"));
    }

    #[test]
    fn celles_d_une_subordonnee() {
        let places = lire(&table(ENTREE)).unwrap();
        let vues = vues_de(&places[1..], [20.0, 0.0]);
        assert_eq!((vues.len(), vues[0].ecart), (1, [0.0, 0.0]));
    }
}
