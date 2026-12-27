//! Lecture de `modeles/matieres.p24m` (publication d'assets, dépôt beta1-assets), en logique pure :
//! les textures des bâtiments vus de près, déjà compressées pour la carte graphique.
//!
//! Format (petit-boutien) : `"P24M"`, u32 côté, u32 couches opaques, u32 couches ajourées, puis
//! trois tableaux, couche par couche, chacune avec ses mipmaps du côté à 1 px : couleurs opaques
//! (BC1, sRGB), reliefs opaques (BC5 : x et y de la normale), couleurs ajourées (BC3, sRGB). Une
//! couleur vaut environ 0,4 × (texel / moyenne de la couche) : la teinte reste au style.

use super::matiere::{AJOUREES, Mat};

/// Chemin du fichier dans la publication d'assets.
pub const CHEMIN: &str = "modeles/matieres.p24m";
/// Couches opaques attendues (la vitre, dernière matière opaque, n'a pas de texture).
pub const OPAQUES: u32 = Mat::Vitre as u32;
/// Couches ajourées attendues.
pub const AJOURS: u32 = Mat::Texte2 as u32 + 1 - AJOUREES as u32;
/// Côté maximal accepté (px) : borne contre un fichier hostile.
const COTE_MAX: u32 = 2048;

/// Fichier décodé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Textures {
    /// Côté (px), puissance de deux.
    pub cote: u32,
    /// Couleurs des matières opaques, en BC1.
    pub couleurs: Vec<u8>,
    /// Reliefs des matières opaques, en BC5.
    pub reliefs: Vec<u8>,
    /// Couleurs des matières ajourées, en BC3.
    pub ajours: Vec<u8>,
}

/// Octets d'une couche et de ses mipmaps, en blocs de 4 × 4 px de `bloc` octets.
fn couche(cote: u32, bloc: usize) -> usize {
    (0..=cote.trailing_zeros()).map(|k| ((cote >> k).div_ceil(4) as usize).pow(2) * bloc).sum()
}

/// Décode le fichier ; `None` s'il est mal formé ou n'a pas les couches attendues.
pub fn decoder(b: &[u8]) -> Option<Textures> {
    let u32_a = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    if b.get(..4)? != b"P24M" {
        return None;
    }
    let cote = u32_a(4)?;
    if !cote.is_power_of_two() || !(4..=COTE_MAX).contains(&cote) || (u32_a(8)?, u32_a(12)?) != (OPAQUES, AJOURS) {
        return None;
    }
    let n =
        [OPAQUES as usize * couche(cote, 8), OPAQUES as usize * couche(cote, 16), AJOURS as usize * couche(cote, 16)];
    let (couleurs, reste) = b.get(16..)?.split_at_checked(n[0])?;
    let (reliefs, ajours) = reste.split_at_checked(n[1])?;
    (ajours.len() == n[2]).then(|| Textures {
        cote,
        couleurs: couleurs.to_vec(),
        reliefs: reliefs.to_vec(),
        ajours: ajours.to_vec(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Fichier minimal : des couches unies de `cote` pixels.
    pub(crate) fn fichier(cote: u32, opaques: u32) -> Vec<u8> {
        let mut b = b"P24M".to_vec();
        for x in [cote, opaques, AJOURS] {
            b.extend(x.to_le_bytes());
        }
        let n = opaques as usize * (couche(cote, 8) + couche(cote, 16)) + AJOURS as usize * couche(cote, 16);
        b.resize(16 + n, 7);
        b
    }

    #[test]
    fn lecture() {
        assert_eq!((OPAQUES, AJOURS), (30, 11));
        // 8 px : 4 blocs, puis 1, 1 et 1.
        assert_eq!(couche(8, 8), 7 * 8);
        // La taille du fichier publié, en 512 px.
        assert_eq!(fichier(512, OPAQUES).len(), 19_574_928);
        let t = decoder(&fichier(8, OPAQUES)).unwrap_or_else(|| panic!());
        assert_eq!((t.cote, t.couleurs.len(), t.ajours.len()), (8, 30 * 56, 11 * 112));
        assert_eq!(decoder(&fichier(8, 12)), None);
        assert_eq!(decoder(&fichier(6, OPAQUES)), None);
        let mut b = fichier(8, OPAQUES);
        b.pop();
        assert_eq!(decoder(&b), None);
        assert_eq!(decoder(b"P24"), None);
    }
}
