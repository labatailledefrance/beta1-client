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

/// Quantité avec son unité de compte : « 30 000 L », « 12 kg », « 48 ».
pub fn quantite(q: f32, unite: Option<UniteCompte>) -> String {
    match unite {
        Some(UniteCompte::Litre) => format!("{} L", arrondi(q)),
        Some(UniteCompte::Kilogramme) => format!("{} kg", arrondi(q)),
        _ => arrondi(q),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_la_francaise() {
        assert_eq!(milliers(693_905), "693\u{202f}905");
        assert_eq!(milliers(12), "12");
        assert_eq!(arrondi(-3.0), "0");
        assert_eq!(quantite(12.4, Some(UniteCompte::Kilogramme)), "12 kg");
        assert_eq!(quantite(1_234_567.0, Some(UniteCompte::Piece)), "1\u{202f}234\u{202f}567");
    }
}
