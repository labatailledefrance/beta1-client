//! Annuler et rétablir : des instantanés du texte du document (quelques ko chacun).
//!
//! Une suite de modifications du même champ (glisser un objet, faire défiler un nombre)
//! ne compte qu'une fois : un instantané n'est noté que si la clé de la modification
//! change, ou après une pause.

/// Instantanés gardés au plus.
const MAX: usize = 500;
/// Pause (s) après laquelle une modification de la même clé est notée à nouveau.
const PAUSE: f64 = 1.0;

/// Historique des modifications.
#[derive(Debug, Default)]
pub struct Historique {
    passe: Vec<String>,
    futur: Vec<String>,
    /// Clé et instant de la dernière modification notée.
    derniere: Option<(String, f64)>,
}

impl Historique {
    /// Note l'état `avant` une modification, sauf si elle continue la précédente (même
    /// `cle`, moins de [`PAUSE`] depuis). Le futur est oublié.
    pub fn noter(&mut self, avant: String, cle: Option<&str>, t: f64) {
        let suite = matches!((&self.derniere, cle), (Some((d, dt)), Some(c)) if d == c && t - dt < PAUSE);
        self.derniere = cle.map(|c| (c.to_owned(), t));
        self.futur.clear();
        if suite {
            return;
        }
        self.passe.push(avant);
        if self.passe.len() > MAX {
            self.passe.remove(0);
        }
    }

    /// Revient à l'état d'avant la dernière modification ; `actuel` passe au futur.
    pub fn annuler(&mut self, actuel: String) -> Option<String> {
        let t = self.passe.pop()?;
        self.futur.push(actuel);
        self.derniere = None;
        Some(t)
    }

    /// Refait la dernière modification annulée ; `actuel` repasse au passé.
    pub fn retablir(&mut self, actuel: String) -> Option<String> {
        let t = self.futur.pop()?;
        self.passe.push(actuel);
        self.derniere = None;
        Some(t)
    }

    /// Il y a de quoi annuler.
    pub fn peut_annuler(&self) -> bool {
        !self.passe.is_empty()
    }

    /// Il y a de quoi rétablir.
    pub fn peut_retablir(&self) -> bool {
        !self.futur.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annuler_et_retablir() {
        let mut h = Historique::default();
        h.noter("a".into(), None, 0.0);
        h.noter("b".into(), None, 0.1);
        // Document actuel : « c ».
        assert_eq!(h.annuler("c".into()).as_deref(), Some("b"));
        assert_eq!(h.annuler("b".into()).as_deref(), Some("a"));
        assert_eq!(h.annuler("a".into()), None);
        assert_eq!(h.retablir("a".into()).as_deref(), Some("b"));
        assert_eq!(h.retablir("b".into()).as_deref(), Some("c"));
        assert!(!h.peut_retablir());
        // Une nouvelle modification oublie le futur.
        h.annuler("c".into());
        h.noter("b".into(), None, 1.0);
        assert!(!h.peut_retablir());
    }

    #[test]
    fn un_glisser_compte_une_fois() {
        let mut h = Historique::default();
        for k in 0..20 {
            h.noter(format!("{k}"), Some("glisser groupe 0"), f64::from(k) * 0.05);
        }
        assert_eq!(h.annuler("fin".into()).as_deref(), Some("0"));
        assert!(!h.peut_annuler());
        // Après une pause, ou pour une autre clé : noté à nouveau.
        h.noter("x".into(), Some("k"), 10.0);
        h.noter("y".into(), Some("k"), 12.0);
        h.noter("z".into(), Some("autre"), 12.1);
        assert_eq!(h.passe.len(), 3);
    }
}
