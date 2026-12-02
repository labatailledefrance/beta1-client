//! Lieux d'intérêt sur la carte et le globe (C-02), en logique pure :
//! catégories affichées, boutons, ce qu'on écrit en clair.
//!
//! Un bouton par catégorie ; l'état est gardé dans les préférences du joueur,
//! rien côté serveur. Les catégories denses (mairies, gares, pistes, ports,
//! hôpitaux) ne s'affichent qu'à une échelle assez fine, et les sites militaires
//! (des centaines) qu'à l'échelle d'une région, faute encore de critère
//! d'importance dans les données ; les mairies sont masquées par défaut.

use beta1_common::lieux::CATEGORIES;

/// Nom affiché de chaque catégorie (ordre de [`CATEGORIES`]).
pub const NOMS: [&str; 14] = [
    "CTM",
    "FOB",
    "Centrales nucléaires",
    "Barrages",
    "Pistes",
    "Gares",
    "Ports",
    "Mairies",
    "Survivants",
    "Militaire",
    "Raffineries",
    "Armement",
    "Hôpitaux",
    "Eau potable",
];

/// Couleur (sRGB) du symbole de chaque catégorie.
pub const COULEURS: [[u8; 3]; 14] = [
    [230, 60, 60],
    [80, 200, 255],
    [255, 220, 60],
    [90, 140, 255],
    [200, 200, 230],
    [210, 120, 255],
    [60, 200, 200],
    [240, 240, 240],
    [120, 255, 120],
    [150, 170, 90],
    [255, 150, 60],
    [200, 80, 40],
    [255, 90, 160],
    [80, 170, 255],
];

/// Catégories denses : seulement de près.
const DENSES: [&str; 5] = ["mairies", "gares", "aerien", "ports", "hopitaux"];
/// Échelle (m par pixel) au-delà de laquelle les catégories denses sont cachées.
pub const ECHELLE_DENSE: f32 = 60.0;
/// Catégories nombreuses : jusqu'à l'échelle d'une région.
const NOMBREUSES: [&str; 1] = ["militaire"];
/// Échelle (m par pixel) au-delà de laquelle les catégories nombreuses sont cachées.
pub const ECHELLE_NOMBREUSE: f32 = 400.0;
/// Catégories dont le nom est écrit sur la carte.
const NOMMEES: [&str; 3] = ["fob", "ctm", "survivants"];
/// Échelle (m par pixel) au-delà de laquelle aucun nom n'est écrit (globe entier).
pub const ECHELLE_NOMS: f32 = 4_000.0;
/// Catégories masquées par défaut.
const MASQUEES: [&str; 1] = ["mairies"];

fn est(c: u8, liste: &[&str]) -> bool {
    CATEGORIES.get(usize::from(c)).is_some_and(|n| liste.contains(n))
}

/// Catégorie dense.
pub fn dense(c: u8) -> bool {
    est(c, &DENSES)
}

/// Nom écrit sur la carte.
pub fn nommee(c: u8) -> bool {
    est(c, &NOMMEES)
}

/// Boutons : une catégorie visible ou non.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boutons(pub [bool; 14]);

impl Default for Boutons {
    fn default() -> Boutons {
        Boutons(std::array::from_fn(|k| !est(k as u8, &MASQUEES)))
    }
}

impl Boutons {
    /// Depuis le texte gardé dans les préférences (`1` ou `0` par catégorie) ; défaut si illisible.
    pub fn lire(s: &str) -> Boutons {
        let b: Vec<bool> = s.bytes().map(|o| o == b'1').collect();
        if b.len() == 14 && s.bytes().all(|o| o == b'0' || o == b'1') {
            Boutons(std::array::from_fn(|k| b[k]))
        } else {
            Boutons::default()
        }
    }

    /// Texte à garder.
    pub fn ecrire(&self) -> String {
        self.0.iter().map(|&v| if v { '1' } else { '0' }).collect()
    }

    /// Lieu de catégorie `c` affiché à l'échelle `echelle`.
    pub fn affiche(&self, c: u8, echelle: f32) -> bool {
        let limite = if dense(c) {
            ECHELLE_DENSE
        } else if est(c, &NOMBREUSES) {
            ECHELLE_NOMBREUSE
        } else {
            f32::INFINITY
        };
        self.0.get(usize::from(c)).copied().unwrap_or(false) && echelle <= limite
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boutons() {
        let b = Boutons::default();
        assert!(!b.0[7], "mairies masquées par défaut");
        assert!(b.0[1]);
        assert_eq!(Boutons::lire(&b.ecrire()), b);
        assert_eq!(Boutons::lire("n'importe quoi"), b);
        assert!(b.affiche(1, 10_000.0), "la FOB se voit du globe");
        assert!(b.affiche(6, 10.0) && !b.affiche(6, 500.0), "ports : seulement de près");
        assert!(b.affiche(9, 300.0) && !b.affiche(9, 1_500.0), "militaire : jusqu'à une région");
        assert!(b.affiche(2, 20_000.0), "centrales : jusqu'au globe");
        assert!(nommee(1) && !nommee(6));
    }
}
