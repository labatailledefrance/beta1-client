//! Où en est le joueur dans les tutoriels : la page qu'il lit, et celles d'avant et d'après.

use bevy::prelude::Resource;

/// L'écran des tutoriels : ouvert ou non, et ce que le joueur y lit. Fermé, il garde sa page.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct Lecture {
    /// Il couvre tout l'écran : ni le clavier ni la souris ne vont au jeu.
    pub ouvert: bool,
    /// Rang du tutoriel, dans l'ordre du menu.
    pub tutoriel: usize,
    /// Rang de son étape.
    pub etape: usize,
    /// La scène est arrêtée.
    pub pause: bool,
}

impl Lecture {
    /// Va à une page ; `etapes` : combien chaque tutoriel en a. Une page qui n'existe pas ou plus mène à la plus proche.
    pub fn aller(&mut self, tutoriel: usize, etape: usize, etapes: &[usize]) {
        self.tutoriel = tutoriel.min(etapes.len().saturating_sub(1));
        self.etape = etape.min(etapes.get(self.tutoriel).map_or(0, |n| n.saturating_sub(1)));
        self.pause = false;
    }

    /// La page d'après : l'étape suivante, puis le tutoriel suivant ; `None` à la toute dernière.
    pub fn apres(&self, etapes: &[usize]) -> Option<(usize, usize)> {
        if self.etape + 1 < *etapes.get(self.tutoriel)? {
            return Some((self.tutoriel, self.etape + 1));
        }
        (self.tutoriel + 1 < etapes.len()).then_some((self.tutoriel + 1, 0))
    }

    /// La page d'avant ; `None` à la toute première.
    pub fn avant(&self, etapes: &[usize]) -> Option<(usize, usize)> {
        if self.etape > 0 {
            return Some((self.tutoriel, self.etape - 1));
        }
        let t = self.tutoriel.checked_sub(1)?;
        Some((t, etapes.get(t)?.saturating_sub(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_va_d_un_tutoriel_a_l_autre() {
        let etapes = [2, 3];
        let mut l = Lecture::default();
        assert_eq!(l.avant(&etapes), None);
        let mut pages = vec![(0, 0)];
        while let Some((t, e)) = l.apres(&etapes) {
            l.aller(t, e, &etapes);
            pages.push((t, e));
        }
        assert_eq!(pages, [(0, 0), (0, 1), (1, 0), (1, 1), (1, 2)]);
        l.aller(1, 0, &etapes);
        assert_eq!(l.avant(&etapes), Some((0, 1)), "à la dernière étape du précédent");
        // Un autre serveur en a moins.
        l.aller(7, 7, &etapes);
        assert_eq!((l.tutoriel, l.etape), (1, 2));
        l.aller(3, 1, &[]);
        assert_eq!((l.tutoriel, l.etape, l.apres(&[]), l.avant(&[])), (0, 0, None, None));
    }
}
