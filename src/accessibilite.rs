//! Réglages d'accessibilité (onglet « Accessibilité » du menu d'options, fichier de
//! préférences `accessibilite`), valables au jeu comme dans l'éditeur (C-08) : police pour
//! les lecteurs dyslexiques, couleurs pour daltoniens, échelle de l'interface, contraste
//! élevé, vitesse de la caméra au plus, mode épilepsie. Pas de lecteur d'écran : le jeu
//! demande de lire vite beaucoup d'informations à l'écran, il resterait inutilisable sans
//! la vue.
//!
//! Logique pure ici : valeurs par défaut, bornes, lecture et écriture du fichier, palettes.
//! Ce que lisent les tâches de fond et la logique pure des couches (couleurs de la carte,
//! des lieux, de la vue contrôle) est publié dans des atomiques ([`publier`]), comme les
//! distances de rendu des graphismes : un réglage partagé en lecture seule, sans verrou.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bevy::prelude::Resource;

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

/// Réglages d'accessibilité, chacun réglé à part.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accessibilite {
    /// Police OpenDyslexic dans tous les textes (celles de la charte sinon).
    pub dyslexie: bool,
    /// Couleurs pour daltoniens : vue contrôle, alertes, calques, lieux.
    pub daltonisme: bool,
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
            daltonisme: false,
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
            oui(self.daltonisme),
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
                "daltonisme" => a.daltonisme = b.unwrap_or(a.daltonisme),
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

/// Publie les réglages (l'échelle de l'interface à part : [`publier_echelle`]).
pub fn publier(a: &Accessibilite) {
    DALTONISME.store(a.daltonisme, Ordering::Relaxed);
    CONTRASTE.store(a.contraste, Ordering::Relaxed);
    EPILEPSIE.store(a.epilepsie, Ordering::Relaxed);
}

/// Publie l'échelle de l'interface appliquée ([`echelle_effective`]).
pub fn publier_echelle(facteur: f32) {
    ECHELLE_UI.store((facteur * 100.0).round() as u32, Ordering::Relaxed);
}

/// Couleurs pour daltoniens.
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
            daltonisme: true,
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
