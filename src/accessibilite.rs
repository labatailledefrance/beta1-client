//! Réglages d'accessibilité (onglet « Accessibilité » du menu d'options, fichier de
//! préférences `accessibilite`), valables au jeu comme dans l'éditeur (C-08) : police pour
//! les lecteurs dyslexiques, daltonisme (filtre plein écran pour la protanopie, la
//! deutéranopie ou la tritanopie, et couleurs de la carte pour daltoniens), échelle de
//! l'interface, contraste élevé, vitesse de la caméra au plus, mode épilepsie. Pas de lecteur
//! d'écran : le jeu demande de lire vite beaucoup d'informations à l'écran, il resterait
//! inutilisable sans la vue.
//!
//! Logique pure ici : valeurs par défaut, bornes, lecture et écriture du fichier, palettes.
//! Ce que lisent les tâches de fond et la logique pure des couches (couleurs de la carte,
//! des lieux, de la vue contrôle) est publié dans des atomiques ([`publier`]), comme les
//! distances de rendu des graphismes : un réglage partagé en lecture seule, sans verrou.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bevy::prelude::Resource;

use crate::options::reglages::Preference;

/// Échelle de l'interface (%) : bornes, pas.
pub const ECHELLE: (u16, u16, u16) = (80, 150, 10);
/// Vitesse de la caméra au plus (%) : bornes, pas.
pub const CAMERA: (u8, u8, u8) = (25, 100, 25);
/// Place que l'interface garde au moins (pixels logiques) : en dessous, ses panneaux se
/// chevauchent et le bandeau perd ses boutons.
pub const INTERFACE_MIN: (f32, f32) = (1600.0, 900.0);

/// Échelle de l'interface appliquée dans une fenêtre de `fenetre` pixels (logiques) : la
/// voulue, sans agrandir au point de laisser moins de [`INTERFACE_MIN`] à l'interface (une
/// échelle sous 100 % passe toujours).
pub fn echelle_effective(voulue: f32, fenetre: (f32, f32)) -> f32 {
    let place = (fenetre.0 / INTERFACE_MIN.0).min(fenetre.1 / INTERFACE_MIN.1).max(1.0);
    voulue.min(place)
}

/// Forme de daltonisme corrigée : un filtre plein écran ([`matrice`]) et, pour toutes, les
/// couleurs de la carte pour daltoniens (vue contrôle, alertes, calques, lieux).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Daltonisme {
    #[default]
    Aucun,
    /// Rouges mal perçus (cônes L).
    Protanopie,
    /// Verts mal perçus (cônes M) : la plus courante.
    Deuteranopie,
    /// Bleus et jaunes mal perçus (cônes S).
    Tritanopie,
}

impl Daltonisme {
    /// Toutes, dans l'ordre du menu.
    pub const TOUS: [Daltonisme; 4] =
        [Daltonisme::Aucun, Daltonisme::Protanopie, Daltonisme::Deuteranopie, Daltonisme::Tritanopie];

    /// Identifiant du fichier de préférences.
    pub fn id(self) -> &'static str {
        match self {
            Daltonisme::Aucun => "non",
            Daltonisme::Protanopie => "protanopie",
            Daltonisme::Deuteranopie => "deuteranopie",
            Daltonisme::Tritanopie => "tritanopie",
        }
    }

    /// Nom dans le menu.
    pub fn nom(self) -> &'static str {
        match self {
            Daltonisme::Aucun => "Non",
            Daltonisme::Protanopie => "Protanopie",
            Daltonisme::Deuteranopie => "Deutéranopie",
            Daltonisme::Tritanopie => "Tritanopie",
        }
    }

    /// Depuis le fichier : « oui » (avant le choix de la forme) vaut la deutéranopie.
    fn lire(v: &str) -> Option<Daltonisme> {
        match v {
            "oui" => Some(Daltonisme::Deuteranopie),
            _ => Daltonisme::TOUS.into_iter().find(|d| d.id() == v),
        }
    }

    /// La suivante (`sens` : +1) ou la précédente (-1), en boucle.
    pub fn autre(self, sens: i32) -> Daltonisme {
        let n = Daltonisme::TOUS.len() as i32;
        let k = Daltonisme::TOUS.iter().position(|d| *d == self).unwrap_or(0) as i32;
        Daltonisme::TOUS[(k + sens).rem_euclid(n) as usize]
    }
}

/// Simulation de chaque forme de daltonisme en RVB linéaire (Machado, Oliveira et Fernandes,
/// 2009, sévérité 1) : ce qu'en voit la personne.
const SIMULATION: [[[f32; 3]; 3]; 3] = [
    [[0.152_286, 1.052_583, -0.204_868], [0.114_503, 0.786_281, 0.099_216], [-0.003_882, -0.048_116, 1.051_998]],
    [[0.367_322, 0.860_646, -0.227_968], [0.280_085, 0.672_501, 0.047_413], [-0.011_820, 0.042_940, 0.968_881]],
    [[1.255_528, -0.076_749, -0.178_779], [-0.078_411, 0.930_809, 0.147_602], [0.004_733, 0.691_367, 0.303_900]],
];

/// Ce que la personne ne voit pas (l'écart entre l'image et sa simulation), reporté sur les
/// canaux qu'elle voit (« daltonize », Fidaner, Lin et Ozguven) : le rouge perdu sur le vert et
/// le bleu, le bleu perdu sur le rouge et le vert.
const REPORT_ROUGE_VERT: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [0.7, 1.0, 0.0], [0.7, 0.0, 1.0]];
const REPORT_BLEU_JAUNE: [[f32; 3]; 3] = [[1.0, 0.0, 0.7], [0.0, 1.0, 0.7], [0.0, 0.0, 0.0]];

/// Produit de deux matrices 3 × 3.
fn produit(a: &[[f32; 3]; 3], b: &[[f32; 3]; 3]) -> [[f32; 3]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

/// Matrice simulée de la forme `d` (`None` pour aucune).
pub fn simulation(d: Daltonisme) -> Option<[[f32; 3]; 3]> {
    match d {
        Daltonisme::Aucun => None,
        Daltonisme::Protanopie => Some(SIMULATION[0]),
        Daltonisme::Deuteranopie => Some(SIMULATION[1]),
        Daltonisme::Tritanopie => Some(SIMULATION[2]),
    }
}

/// Filtre plein écran de la forme `d`, en RVB linéaire : la couleur `c` devient
/// `c + R (c - S c)`, soit une seule matrice `I + R (I - S)` ; le blanc et les gris ne
/// bougent pas (chaque ligne de `S` fait 1). `None` sans daltonisme.
pub fn matrice(d: Daltonisme) -> Option<[[f32; 3]; 3]> {
    let s = simulation(d)?;
    let report = if d == Daltonisme::Tritanopie { REPORT_BLEU_JAUNE } else { REPORT_ROUGE_VERT };
    let perdu: [[f32; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| f32::from(i == j) - s[i][j]));
    let r = produit(&report, &perdu);
    Some(std::array::from_fn(|i| std::array::from_fn(|j| f32::from(i == j) + r[i][j])))
}

/// Applique une matrice à une couleur.
pub fn appliquer(m: &[[f32; 3]; 3], c: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (0..3).map(|k| m[i][k] * c[k]).sum())
}

/// Réglages d'accessibilité, chacun réglé à part.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accessibilite {
    /// Police OpenDyslexic dans tous les textes (celles de la charte sinon).
    pub dyslexie: bool,
    /// Forme de daltonisme : filtre plein écran et couleurs de la carte pour daltoniens.
    pub daltonisme: Daltonisme,
    /// Échelle de l'interface (%) : HUD, menus, étiquettes de la carte.
    pub echelle: u16,
    /// Contraste élevé : panneaux opaques, texte sur fond uni, contours des icônes et des symboles.
    pub contraste: bool,
    /// Vitesse de la caméra au plus (%) : clavier, molette, vol vers un territoire.
    pub camera: u8,
    /// Mode épilepsie : départs de coups, explosions et feux sans éclair.
    pub epilepsie: bool,
}

impl Default for Accessibilite {
    fn default() -> Self {
        Accessibilite {
            dyslexie: false,
            daltonisme: Daltonisme::Aucun,
            echelle: 100,
            contraste: false,
            camera: 100,
            epilepsie: false,
        }
    }
}

fn oui(b: bool) -> &'static str {
    if b { "oui" } else { "non" }
}

impl Accessibilite {
    /// Ramené dans ses bornes, au pas.
    pub fn borne(mut self) -> Accessibilite {
        let (min, max, pas) = ECHELLE;
        self.echelle = (self.echelle.clamp(min, max) + pas / 2 - min) / pas * pas + min;
        self.echelle = self.echelle.min(max);
        let (min, max, pas) = CAMERA;
        self.camera = ((u16::from(self.camera.clamp(min, max)) + u16::from(pas / 2) - u16::from(min)) / u16::from(pas)
            * u16::from(pas)
            + u16::from(min))
        .min(u16::from(max)) as u8;
        self
    }

    /// Fichier de préférences : `cle = valeur`, une ligne par réglage.
    pub fn ecrire(&self) -> String {
        format!(
            "dyslexie = {}\ndaltonisme = {}\nechelle-interface = {}\ncontraste = {}\nvitesse-camera = {}\nepilepsie = {}\n",
            oui(self.dyslexie),
            self.daltonisme.id(),
            self.echelle,
            oui(self.contraste),
            self.camera,
            oui(self.epilepsie),
        )
    }

    /// Lit le fichier : un réglage absent ou illisible garde sa valeur par défaut.
    pub fn lire(texte: &str) -> Accessibilite {
        let mut a = Accessibilite::default();
        for ligne in texte.lines() {
            let Some((cle, v)) = ligne.split_once('=') else { continue };
            let (cle, v) = (cle.trim(), v.trim());
            let b = match v {
                "oui" => Some(true),
                "non" => Some(false),
                _ => None,
            };
            match cle {
                "dyslexie" => a.dyslexie = b.unwrap_or(a.dyslexie),
                "daltonisme" => a.daltonisme = Daltonisme::lire(v).unwrap_or(a.daltonisme),
                "echelle-interface" => a.echelle = v.parse().unwrap_or(a.echelle),
                "contraste" => a.contraste = b.unwrap_or(a.contraste),
                "vitesse-camera" => a.camera = v.parse().unwrap_or(a.camera),
                "epilepsie" => a.epilepsie = b.unwrap_or(a.epilepsie),
                _ => {}
            }
        }
        a.borne()
    }

    /// Échelle de l'interface, en facteur.
    pub fn facteur_interface(&self) -> f32 {
        f32::from(self.echelle) / 100.0
    }

    /// Vitesse de la caméra au plus, en facteur.
    pub fn facteur_camera(&self) -> f32 {
        f32::from(self.camera) / 100.0
    }
}

/// Réglages en cours, lus par la logique pure et les tâches de fond.
static DALTONISME: AtomicBool = AtomicBool::new(false);
static CONTRASTE: AtomicBool = AtomicBool::new(false);
static EPILEPSIE: AtomicBool = AtomicBool::new(false);
static ECHELLE_UI: AtomicU32 = AtomicU32::new(100);

impl Preference for Accessibilite {
    const FICHIER: &'static str = "accessibilite";
    fn relire(texte: &str) -> Accessibilite {
        Accessibilite::lire(texte)
    }
    fn garder(&self) -> String {
        self.ecrire()
    }
}

/// Publie les réglages (l'échelle de l'interface à part : [`publier_echelle`]).
pub fn publier(a: &Accessibilite) {
    DALTONISME.store(a.daltonisme != Daltonisme::Aucun, Ordering::Relaxed);
    CONTRASTE.store(a.contraste, Ordering::Relaxed);
    EPILEPSIE.store(a.epilepsie, Ordering::Relaxed);
}

/// Publie l'échelle de l'interface appliquée ([`echelle_effective`]).
pub fn publier_echelle(facteur: f32) {
    ECHELLE_UI.store((facteur * 100.0).round() as u32, Ordering::Relaxed);
}

/// Couleurs de la carte pour daltoniens (une forme de daltonisme est choisie).
pub fn daltonisme() -> bool {
    DALTONISME.load(Ordering::Relaxed)
}

/// Contraste élevé.
pub fn contraste() -> bool {
    CONTRASTE.load(Ordering::Relaxed)
}

/// Mode épilepsie.
pub fn epilepsie() -> bool {
    EPILEPSIE.load(Ordering::Relaxed)
}

/// Échelle de l'interface appliquée (facteur) : une position à l'écran (pixels de la fenêtre)
/// se divise par elle pour devenir une position de nœud d'interface.
pub fn echelle_ui() -> f32 {
    ECHELLE_UI.load(Ordering::Relaxed).clamp(10, 1000) as f32 / 100.0
}

/// Échelle à laquelle se dessine un élément de l'interface : la générale, et la sienne.
pub fn echelle_de(e: crate::options::elements::Element) -> f32 {
    echelle_ui() * crate::options::elements::facteur(e)
}

/// Palette d'Okabe et Ito (sRGB), distincte pour les trois formes de daltonisme.
pub mod okabe_ito {
    pub const ORANGE: [u8; 3] = [230, 159, 0];
    pub const BLEU_CIEL: [u8; 3] = [86, 180, 233];
    pub const VERT_BLEU: [u8; 3] = [0, 158, 115];
    pub const JAUNE: [u8; 3] = [240, 228, 66];
    pub const BLEU: [u8; 3] = [0, 114, 178];
    pub const VERMILLON: [u8; 3] = [213, 94, 0];
    pub const POURPRE: [u8; 3] = [204, 121, 167];
    pub const BLANC: [u8; 3] = [235, 235, 235];
}

/// Facteur de l'éclat d'une boule de feu (explosion, départ de coup) d'âge `age` (s) :
/// 1 sans le mode épilepsie ; avec, une lueur faible qui monte en une seconde, sans éclair
/// (WCAG 2.3.1 : un éclair est une hausse puis une baisse brusques de la luminance).
pub fn eclat(age: f32, epilepsie: bool) -> f32 {
    if !epilepsie {
        return 1.0;
    }
    let t = (age / 1.0).clamp(0.0, 1.0);
    0.3 * t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_et_bornes() {
        let a = Accessibilite {
            dyslexie: true,
            daltonisme: Daltonisme::Tritanopie,
            echelle: 130,
            contraste: true,
            camera: 50,
            epilepsie: true,
        };
        assert_eq!(Accessibilite::lire(&a.ecrire()), a);
        assert_eq!(Accessibilite::lire(""), Accessibilite::default());
        let b = Accessibilite::lire("echelle-interface = 999\nvitesse-camera = 3\ndyslexie = peut-etre\nautre = 1");
        assert_eq!((b.echelle, b.camera, b.dyslexie), (150, 25, false));
        assert_eq!(Accessibilite { echelle: 114, camera: 60, ..a }.borne().echelle, 110);
        assert_eq!(Accessibilite { camera: 60, ..a }.borne().camera, 50);
        assert_eq!(Accessibilite { camera: 65, ..a }.borne().camera, 75);
        assert_eq!(Accessibilite { echelle: 0, ..a }.borne().echelle, 80);
        assert_eq!(Accessibilite::default().facteur_interface(), 1.0);
    }

    #[test]
    fn formes_de_daltonisme() {
        for d in Daltonisme::TOUS {
            assert_eq!(Daltonisme::lire(d.id()), Some(d));
            let a = Accessibilite { daltonisme: d, ..Accessibilite::default() };
            assert_eq!(Accessibilite::lire(&a.ecrire()), a);
        }
        // Préférence d'avant le choix de la forme.
        assert_eq!(Accessibilite::lire("daltonisme = oui").daltonisme, Daltonisme::Deuteranopie);
        assert_eq!(Accessibilite::lire("daltonisme = ???").daltonisme, Daltonisme::Aucun);
        assert_eq!(Daltonisme::Aucun.autre(-1), Daltonisme::Tritanopie);
        assert_eq!(Daltonisme::Tritanopie.autre(1), Daltonisme::Aucun);
        assert!(matrice(Daltonisme::Aucun).is_none());
    }

    #[test]
    fn filtre_garde_les_gris_et_separe_les_couleurs_confondues() {
        let ecart = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
        // Couleurs que chaque forme confond (RVB linéaire) : rouge et vert, bleu et vert.
        let paires = [
            (Daltonisme::Protanopie, [0.6, 0.15, 0.1], [0.25, 0.3, 0.1]),
            (Daltonisme::Deuteranopie, [0.6, 0.15, 0.1], [0.25, 0.3, 0.1]),
            (Daltonisme::Tritanopie, [0.1, 0.3, 0.6], [0.1, 0.45, 0.3]),
        ];
        for (d, a, b) in paires {
            let (Some(m), Some(s)) = (matrice(d), simulation(d)) else { panic!("{d:?}") };
            for gris in [[1.0, 1.0, 1.0], [0.5, 0.5, 0.5], [0.0, 0.0, 0.0]] {
                let g = appliquer(&m, gris);
                assert!(ecart(g, gris) < 1e-4, "{d:?} : {gris:?} → {g:?}");
            }
            // Ce que la personne voit de la paire, sans puis avec le filtre : plus distinct.
            let sans = ecart(appliquer(&s, a), appliquer(&s, b));
            let avec = ecart(appliquer(&s, appliquer(&m, a)), appliquer(&s, appliquer(&m, b)));
            assert!(avec > sans * 1.3, "{d:?} : {sans} → {avec}");
        }
    }

    #[test]
    fn echelle_bornee_par_la_fenetre() {
        assert_eq!(echelle_effective(1.5, (2560.0, 1440.0)), 1.5);
        assert!((echelle_effective(1.5, (1920.0, 1080.0)) - 1.2).abs() < 1e-6);
        assert_eq!(echelle_effective(1.5, (1280.0, 720.0)), 1.0, "fenêtre trop petite : 100 %");
        assert_eq!(echelle_effective(0.8, (1024.0, 600.0)), 0.8, "plus petite : toujours");
    }

    #[test]
    fn eclat_sans_eclair() {
        assert_eq!(eclat(0.0, false), 1.0);
        assert_eq!(eclat(0.0, true), 0.0, "pas de saut au premier instant");
        assert!(eclat(0.5, true) < eclat(0.9, true));
        assert!((eclat(3.0, true) - 0.3).abs() < 1e-6);
    }
}
