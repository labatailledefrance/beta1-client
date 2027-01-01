//! La couleur de chaque joueur (H-03) : celle de son pseudo, des cercles et des symboles des régiments qu'il commande seul.
//!
//! Le serveur donne à chacun, à sa connexion, un rang que personne d'autre n'a ; il donne ici toujours la même couleur. Les
//! premières sont choisies une à une, aussi loin que possible les unes des autres, des unités amies, des zombies et des
//! alertes ; les suivantes se calculent, toutes différentes. Logique pure.

use bevy::prelude::Color;

use crate::charte::rgb;

/// Les premières, éloignées dans un espace de couleurs perçues (OKLab) : toutes se lisent sur un panneau, et un signe sombre
/// se lit sur chacune.
const PREMIERES: [u32; 24] = [
    0x01bf35, 0xf476fc, 0xcbcc3b, 0x49dfc7, 0x9477fc, 0xf9ad26, 0xfc4a93, 0x1d84f5, 0x93de04, 0x49cffc, 0xba7295,
    0x668e4f, 0xf0b3ea, 0x2a9f9a, 0xfa6e1d, 0x82e687, 0xb668c8, 0xab9017, 0xb7a0fb, 0x9cbe7a, 0xf07ec2, 0x12c281,
    0xdc44b5, 0xf75c66,
];

/// Couleur du joueur de ce rang, à partir de 1, en octets.
pub fn octets(rang: u16) -> [u8; 3] {
    let k = usize::from(rang.max(1)) - 1;
    match PREMIERES.get(k) {
        Some(&c) => [(c >> 16) as u8, (c >> 8) as u8, c as u8],
        None => suivante((k + 1 - PREMIERES.len()) as f32),
    }
}

/// Couleur du joueur de ce rang.
pub fn couleur(rang: u16) -> Color {
    let [r, v, b] = octets(rang).map(u32::from);
    rgb(r << 16 | v << 8 | b)
}

/// La `n`-ième après les premières : teinte et clarté avancent chacune d'un pas irrationnel, aucune ne revient. Ni le rouge
/// des zombies, ni les clartés qui ne se liraient pas.
fn suivante(n: f32) -> [u8; 3] {
    let (teinte, clarte) = ((n * 0.618_034).fract(), (n * 0.754_877_7).fract());
    let (l, h) = (0.64 + 0.18 * clarte, (40.0 + 310.0 * teinte).to_radians());
    let (a, b) = (0.11 * h.cos(), 0.11 * h.sin());
    // OKLab vers sRGB (B. Ottosson).
    let [x, y, z] = [
        l + 0.396_337_78 * a + 0.215_803_76 * b,
        l - 0.105_561_346 * a - 0.063_854_17 * b,
        l - 0.089_484_18 * a - 1.291_485_5 * b,
    ]
    .map(|v| v * v * v);
    [
        4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z,
        -1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z,
        -0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z,
    ]
    .map(|v| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Luminance relative (WCAG).
    fn luminance(c: [u8; 3]) -> f32 {
        let v = c.map(|v| (f32::from(v) / 255.0).powf(2.2));
        0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
    }

    #[test]
    fn chacun_a_la_sienne() {
        let toutes: BTreeSet<[u8; 3]> = (1..=1000).map(octets).collect();
        assert_eq!(toutes.len(), 1000, "mille joueurs, mille couleurs");
        assert_eq!(octets(1), [0x01, 0xbf, 0x35]);
        assert_eq!(octets(0), octets(1));
    }

    #[test]
    fn toutes_se_lisent_sur_un_panneau() {
        let encre = luminance([0x0f, 0x14, 0x1a]);
        for rang in 1..=1000 {
            let contraste = (luminance(octets(rang)) + 0.05) / (encre + 0.05);
            assert!(contraste >= 4.5, "rang {rang} : {contraste}");
        }
    }
}
