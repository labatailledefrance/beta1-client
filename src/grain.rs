//! Grain des matériaux des bâtiments (B-02, E-01), en logique pure : lecture
//! du tableau `batiments.p24t` de la publication d'assets (`beta1-assets`) et
//! couche de chaque matériau.
//!
//! Format (petit-boutien) : `"P24T"`, u32 côté, u32 nombre de couches, puis
//! pour chaque couche ses mipmaps RGBA 8 bits (sRGB), du côté à 1 px. Chaque
//! texel vaut environ 0,4 × (texel / moyenne de la couche) : le shader divise
//! par 0,4 et multiplie la teinte du style, qui reste maîtresse de la couleur.

/// Chemin du tableau dans la publication d'assets.
pub const CHEMIN: &str = "modeles/batiments.p24t";
/// Couches attendues : 0 pierre, 1 meulière, 2 enduit, 3 briques, 4 bois,
/// 5 tuiles, 6 ardoises, 7 tôle et zinc, 8 béton (toit-terrasse).
pub const COUCHES: u32 = 9;
/// Côté maximal accepté (px) : borne contre un fichier hostile.
const COTE_MAX: u32 = 2048;

/// Couche d'un mur, selon son matériau principal (0 inconnu : enduit).
pub fn couche_mur(materiau: u8) -> u8 {
    match materiau {
        1 => 0,
        2 => 1,
        4 => 3,
        6 => 4,
        _ => 2,
    }
}

/// Couche d'un toit, selon son matériau principal ; inconnu : tuiles si la
/// teinte tire sur le rouge, sinon ardoises. `terrasse` : toit plat sans matériau.
pub fn couche_toit(materiau: u8, teinte: [u8; 3], terrasse: bool) -> u8 {
    match materiau {
        1 => 5,
        2 => 6,
        3 => 7,
        4 => 8,
        _ if terrasse => 8,
        _ if teinte[0] > teinte[2].saturating_add(24) => 5,
        _ => 6,
    }
}

/// Code d'un sommet, porté par l'alpha de sa couleur : couche, et 16 pour un toit.
/// Le shader le relit (`floor(alpha × 32)`) puis remet l'alpha à 1.
pub fn alpha(couche: u8, toit: bool) -> f32 {
    (f32::from(couche) + if toit { 16.0 } else { 0.0 } + 0.5) / 32.0
}

/// Tableau décodé : côté, nombre de couches, niveaux de mipmaps, octets (couche par couche, mipmaps compris).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tableau {
    /// Côté (px), puissance de deux.
    pub cote: u32,
    /// Couches.
    pub couches: u32,
    /// Niveaux de mipmaps (du côté à 1 px).
    pub niveaux: u32,
    /// RGBA 8 bits sRGB, couche par couche, chacune avec ses mipmaps.
    pub octets: Vec<u8>,
}

/// Décode un tableau P24T de `attendues` couches ; `None` s'il est mal formé.
/// Sert aussi au sol (`sol::CHEMIN`).
pub fn decoder(b: &[u8], attendues: u32) -> Option<Tableau> {
    let u32_a = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    if b.get(..4)? != b"P24T" {
        return None;
    }
    let (cote, couches) = (u32_a(4)?, u32_a(8)?);
    if !cote.is_power_of_two() || cote > COTE_MAX || couches != attendues {
        return None;
    }
    let niveaux = cote.trailing_zeros() + 1;
    let par_couche: usize = (0..niveaux).map(|k| ((cote >> k) as usize).pow(2) * 4).sum();
    let octets = b.get(12..)?;
    (octets.len() == par_couche * couches as usize).then(|| Tableau { cote, couches, niveaux, octets: octets.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fichier(cote: u32, couches: u32) -> Vec<u8> {
        let mut b = b"P24T".to_vec();
        b.extend(cote.to_le_bytes());
        b.extend(couches.to_le_bytes());
        let mut w = cote as usize;
        for _ in 0..couches {
            w = cote as usize;
            loop {
                b.extend(std::iter::repeat_n(100u8, w * w * 4));
                if w == 1 {
                    break;
                }
                w /= 2;
            }
        }
        let _ = w;
        b
    }

    #[test]
    fn lecture() {
        let t = decoder(&fichier(8, COUCHES), COUCHES).unwrap_or_else(|| panic!());
        assert_eq!((t.cote, t.couches, t.niveaux), (8, 9, 4));
        assert_eq!(t.octets.len(), (64 + 16 + 4 + 1) * 4 * 9);
        assert_eq!(decoder(&fichier(8, 12), COUCHES), None);
        assert!(decoder(&fichier(8, 8), 8).is_some());
        assert_eq!(decoder(&fichier(6, COUCHES), COUCHES), None);
        let mut b = fichier(8, COUCHES);
        b.pop();
        assert_eq!(decoder(&b, COUCHES), None);
        assert_eq!(decoder(b"P24", COUCHES), None);
    }

    #[test]
    fn couches_et_codes() {
        assert_eq!((couche_mur(1), couche_mur(3), couche_mur(4), couche_mur(0)), (0, 2, 3, 2));
        assert_eq!(couche_toit(2, [0; 3], false), 6);
        assert_eq!(couche_toit(0, [150, 90, 70], false), 5);
        assert_eq!(couche_toit(0, [90, 98, 110], false), 6);
        assert_eq!(couche_toit(0, [90, 98, 110], true), 8);
        for (c, t) in [(0u8, false), (8, true), (15, true)] {
            let code = (alpha(c, t) * 32.0).floor() as u8;
            assert_eq!((code & 15, code >= 16), (c, t));
        }
    }
}
