//! Matières des bâtiments vus de près (B-02, E-01) : couches de `modeles/matieres.p24m` (dépôt
//! beta1-assets, `conversion::matieres`), taille réelle d'une répétition, part de salissure.
//!
//! Une pièce porte un [`Fini`] : une matière et sa teinte. La texture ne donne que le détail
//! autour de sa moyenne ; la teinte vient du style régional ou de la famille.

use crate::relief::lineaire;

/// Couleur linéaire.
pub type Rvb = [f32; 3];

/// Première couche ajourée : en dessous, les matières opaques.
pub const AJOUREES: u8 = 32;

/// Matière d'une pièce. Le numéro est celui de la couche ; les ajourées commencent à [`AJOUREES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Mat {
    /// Granite en moellons.
    Granite = 0,
    /// Pierre de taille.
    Taille,
    /// Meulière.
    Meuliere,
    /// Moellon calcaire.
    Moellon,
    /// Brique.
    Brique,
    /// Enduit.
    Enduit,
    /// Enduit usé, toile.
    EnduitUse,
    /// Béton brut.
    Beton,
    /// Béton lisse, préfabriqué.
    BetonLisse,
    /// Bardage de bois à clins.
    Bardage,
    /// Planches brutes.
    Planches,
    /// Planches peintes.
    PlanchesPeintes,
    /// Tuile canal.
    Canal,
    /// Tuile plate.
    Plate,
    /// Tuile mécanique.
    Mecanique,
    /// Ardoise.
    Ardoise,
    /// Tôle ondulée.
    Tole,
    /// Tôle ondulée rouillée.
    ToleRouille,
    /// Bac acier.
    Bac,
    /// Gravier.
    Gravier,
    /// Pavés.
    Pave,
    /// Parpaings.
    Parpaing,
    /// Zinc à joint debout.
    Zinc,
    /// Lames de persienne.
    Persienne,
    /// Rideau de fer.
    Rideau,
    /// Panneau de façade.
    Panneau,
    /// Peinture, métal, terre cuite : sans dessin.
    Uni,
    /// Bronze ou cuivre patiné.
    Patine,
    /// Vitrage sale de serre ou de marquise.
    Verre,
    /// Vitrail.
    Vitrail,
    /// Vitre d'une fenêtre : sombre et lisse, sans texture.
    Vitre,
    /// Garde-corps de fer forgé.
    Ferronnerie = AJOUREES,
    /// Barreaux droits.
    Barreaux,
    /// Grillage.
    Grillage,
    /// Frise de bois découpé.
    Lambrequin,
    /// Garde-corps de chalet.
    Balustre,
    /// Lierre, feuillage.
    Lierre,
    /// Feuillage en fleurs.
    Fleurs,
    /// Touffe d'herbe.
    Touffe,
    /// Cadran d'horloge.
    Horloge,
    /// Inscriptions, première planche.
    Texte,
    /// Inscriptions, seconde planche.
    Texte2,
}

impl Mat {
    /// Matière découpée, dessinée des deux faces dans le maillage ajouré.
    pub const fn ajouree(self) -> bool {
        self as u8 >= AJOUREES
    }

    /// Taille réelle (m) d'une répétition, en largeur.
    pub const fn echelle(self) -> f32 {
        match self {
            Mat::Granite | Mat::Meuliere | Mat::Moellon | Mat::Beton | Mat::Planches | Mat::Bac | Mat::Parpaing => 2.0,
            Mat::Taille => 2.4,
            Mat::Brique => 1.4,
            Mat::Enduit => 4.0,
            Mat::EnduitUse => 3.6,
            Mat::BetonLisse => 2.7,
            Mat::Bardage => 1.57,
            Mat::PlanchesPeintes | Mat::ToleRouille => 1.8,
            Mat::Canal | Mat::Pave => 2.5,
            Mat::Plate | Mat::Zinc => 2.6,
            Mat::Mecanique => 3.5,
            Mat::Ardoise | Mat::Verre => 3.0,
            Mat::Tole => 1.12,
            Mat::Gravier => 2.1,
            Mat::Persienne => 0.5,
            Mat::Panneau => 2.0,
            Mat::Patine => 1.5,
            _ => 1.0,
        }
    }

    /// Hauteur d'une répétition, en part de sa largeur : les photos d'ardoises et de tuiles
    /// mécaniques sont coupées à un nombre entier de rangs.
    pub const fn hauteur(self) -> f32 {
        match self {
            Mat::Ardoise => 0.863_281_25,
            Mat::Mecanique => 0.885_742_2,
            _ => 1.0,
        }
    }

    /// Part de salissure (pied humide, coulures sous l'égout).
    pub const fn sale(self) -> f32 {
        match self {
            Mat::Vitre | Mat::Vitrail | Mat::Texte | Mat::Texte2 => 0.0,
            Mat::Ferronnerie | Mat::Lierre | Mat::Touffe | Mat::Fleurs => 0.0,
            Mat::Verre | Mat::Uni => 0.25,
            Mat::Persienne => 0.4,
            _ => 1.0,
        }
    }
}

/// Matière et teinte d'une pièce.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fini {
    /// Matière.
    pub mat: Mat,
    /// Teinte (linéaire).
    pub c: Rvb,
}

/// Teinte sRGB `0xrrggbb` en linéaire.
pub fn rvb(hex: u32) -> Rvb {
    [16, 8, 0].map(|d| lineaire((hex >> d) as u8))
}

/// Fini d'une matière et d'une teinte `0xrrggbb`.
pub fn fini(mat: Mat, hex: u32) -> Fini {
    Fini { mat, c: rvb(hex) }
}

impl Fini {
    /// Teinte multipliée par `k`.
    pub fn fonce(self, k: f32) -> Fini {
        Fini { mat: self.mat, c: self.c.map(|v| v * k) }
    }

    /// Même teinte, autre matière.
    pub fn en(self, mat: Mat) -> Fini {
        Fini { mat, c: self.c }
    }

    /// Teinte mêlée à `0xrrggbb`, à la part `t`.
    pub fn vers(self, hex: u32, t: f32) -> Fini {
        let b = rvb(hex);
        Fini { mat: self.mat, c: [0, 1, 2].map(|k| self.c[k] + (b[k] - self.c[k]) * t) }
    }
}

/// Couche (planche, rang) et largeur ÷ hauteur d'une inscription.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Texte {
    /// Matière : la planche.
    pub mat: Mat,
    /// Ligne de la planche, 0 en haut.
    pub rang: u8,
    /// Largeur ÷ hauteur du texte dessiné.
    pub allonge: f32,
}

const fn texte(mat: Mat, rang: u8, allonge: f32) -> Texte {
    Texte { mat, rang, allonge }
}

/// Inscriptions des façades, dans l'ordre des planches de `beta1-assets`.
pub mod textes {
    use super::{Mat, Texte, texte};

    /// « MAIRIE ».
    pub const MAIRIE: Texte = texte(Mat::Texte, 0, 6.02);
    /// « ÉCOLE ».
    pub const ECOLE: Texte = texte(Mat::Texte, 1, 4.11);
    /// « LIBERTÉ · ÉGALITÉ · FRATERNITÉ ».
    pub const DEVISE: Texte = texte(Mat::Texte, 2, 22.05);
    /// « BOULANGERIE ».
    pub const BOULANGERIE: Texte = texte(Mat::Texte, 3, 11.75);
    /// « CAFÉ DU COMMERCE ».
    pub const CAFE: Texte = texte(Mat::Texte, 4, 13.03);
    /// « SUPERMARCHÉ ».
    pub const SUPERMARCHE: Texte = texte(Mat::Texte, 5, 5.96);
    /// « GYMNASE MUNICIPAL ».
    pub const GYMNASE: Texte = texte(Mat::Texte, 6, 11.14);
    /// « FILATURE ».
    pub const FILATURE: Texte = texte(Mat::Texte, 7, 8.35);
    /// « À NOS MORTS ».
    pub const MORTS: Texte = texte(Mat::Texte2, 0, 8.53);
    /// « 1914 — 1918 ».
    pub const GUERRE: Texte = texte(Mat::Texte2, 1, 10.28);
    /// « PHARMACIE ».
    pub const PHARMACIE: Texte = texte(Mat::Texte2, 2, 6.02);
    /// « BOUCHERIE ».
    pub const BOUCHERIE: Texte = texte(Mat::Texte2, 3, 9.74);
    /// « ÉPICERIE ».
    pub const EPICERIE: Texte = texte(Mat::Texte2, 4, 6.06);
    /// « TABAC · PRESSE ».
    pub const TABAC: Texte = texte(Mat::Texte2, 5, 8.36);
    /// « COIFFURE ».
    pub const COIFFURE: Texte = texte(Mat::Texte2, 6, 8.39);

    /// Enseignes des boutiques, avec la teinte de leur devanture et celle du store.
    pub const BOUTIQUES: [(Texte, u32, u32); 7] = [
        (BOULANGERIE, 0x6e2330, 0x8f3a3a),
        (CAFE, 0x24405a, 0x2f5a48),
        (PHARMACIE, 0x3a5a4a, 0x3f6a52),
        (BOUCHERIE, 0x7a2a26, 0x8f3a3a),
        (EPICERIE, 0x2f5040, 0x3a6a4a),
        (TABAC, 0x5a2a22, 0x7a3a30),
        (COIFFURE, 0x3a3f4a, 0x4a5a6a),
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn couches_dans_l_ordre_du_fichier() {
        assert_eq!(Mat::Granite as u8, 0);
        assert_eq!(Mat::Vitrail as u8, 29);
        assert_eq!(Mat::Vitre as u8, 30);
        assert_eq!((Mat::Ferronnerie as u8, Mat::Texte2 as u8), (32, 42));
        assert!(Mat::Touffe.ajouree() && !Mat::Vitre.ajouree());
    }

    #[test]
    fn teintes() {
        assert_eq!(rvb(0xffffff), [1.0; 3]);
        assert_eq!(rvb(0x000000), [0.0; 3]);
        let c = rvb(0xff0080);
        assert!(c[0] == 1.0 && c[1] == 0.0 && (c[2] - 0.2158).abs() < 1e-3);
        assert_eq!(fini(Mat::Uni, 0xffffff).fonce(0.5).c, [0.5; 3]);
        assert_eq!(fini(Mat::Uni, 0x000000).vers(0xffffff, 0.25).c, [0.25; 3]);
    }
}
