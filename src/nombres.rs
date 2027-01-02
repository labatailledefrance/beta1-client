//! Nombres écrits à la française, pour toute l'interface.

use beta1_common::catalogue::UniteCompte;

/// Entier avec espaces fines entre milliers : « 693 905 ».
pub fn milliers(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (k, c) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

/// Nombre arrondi à l'entier ; négatif : zéro.
pub fn arrondi(x: f32) -> String {
    milliers(x.round().max(0.0) as u64)
}

/// Nombre à une décimale au plus : « 1,2 », « 12 », « 1 200 » ; négatif : zéro.
pub fn nombre(x: f32) -> String {
    let dixiemes = (f64::from(x.max(0.0)) * 10.0).round() as u64;
    let entier = milliers(dixiemes / 10);
    if dixiemes.is_multiple_of(10) { entier } else { format!("{entier},{}", dixiemes % 10) }
}

/// Quantité avec son unité de compte : « 30 000 L », « 12 kg », « 48 ».
pub fn quantite(q: f32, unite: Option<UniteCompte>) -> String {
    match unite {
        Some(UniteCompte::Litre) => format!("{} L", arrondi(q)),
        Some(UniteCompte::Kilogramme) => format!("{} kg", arrondi(q)),
        _ => arrondi(q),
    }
}

/// Petite quantité, au dixième sous 10 (« 0,4 kg », « 4 L ») ; à l'entier au-delà, et pour ce qui
/// se compte à la pièce.
pub fn precise(q: f32, unite: Option<UniteCompte>) -> String {
    let dixiemes = (q.max(0.0) * 10.0).round() as u64;
    let symbole = match unite {
        Some(UniteCompte::Litre) => "L",
        Some(UniteCompte::Kilogramme) => "kg",
        _ => return quantite(q, unite),
    };
    if dixiemes >= 100 || dixiemes.is_multiple_of(10) {
        return quantite(q, unite);
    }
    format!("{},{} {symbole}", dixiemes / 10, dixiemes % 10)
}

/// Durée en secondes, arrondie à la minute : « ≈ 5 min », « ≈ 1 h 20 », « ≈ 13 j 4 h ».
pub fn duree(s: f32) -> String {
    let mn = (s / 60.0).round().max(1.0) as u32;
    match (mn, mn / 60) {
        (0..60, _) => format!("≈ {mn} min"),
        (_, h @ 0..24) => format!("≈ {h} h {:02}", mn % 60),
        (_, h) => format!("≈ {} j {} h", h / 24, h % 24),
    }
}

/// Interpolation douce de 0 (x ≤ a) à 1 (x ≥ b).
pub fn lisse(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Hachage d'un identifiant (splitmix64) : la graine d'un bâtiment.
pub fn hacher(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_la_francaise() {
        assert_eq!(duree(4_800.0), "≈ 1 h 20");
        assert_eq!(duree(28.5 * 3_600.0), "≈ 1 j 4 h");
        assert_eq!(milliers(693_905), "693\u{202f}905");
        assert_eq!(milliers(12), "12");
        assert_eq!(arrondi(-3.0), "0");
        let voulus = ["2", "0,4", "1,2", "0", "1\u{202f}200"];
        assert_eq!([2.0, 0.44, 1.18, -3.0, 1200.0].map(nombre), voulus);
        assert_eq!(quantite(12.4, Some(UniteCompte::Kilogramme)), "12 kg");
        assert_eq!(precise(0.4, Some(UniteCompte::Kilogramme)), "0,4 kg");
        assert_eq!(precise(3.98, Some(UniteCompte::Litre)), "4 L");
        assert_eq!(precise(12.4, Some(UniteCompte::Litre)), "12 L");
        assert_eq!(precise(1.5, Some(UniteCompte::Piece)), "2");
        assert_eq!(quantite(1_234_567.0, Some(UniteCompte::Piece)), "1\u{202f}234\u{202f}567");
    }
}
