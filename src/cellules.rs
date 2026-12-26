//! Cellule des aéronefs (G-05), en logique pure : ce qu'une explosion ou le feu a pris de leur barre de vie, en mots.

use beta1_common::catalogue::IMMOBILISE;
use beta1_common::protocol::AeronefVue;

/// Il a perdu la moitié de sa barre de vie : posé, il ne va plus que là où on le répare.
pub fn avarie(a: &AeronefVue) -> bool {
    a.perte >= IMMOBILISE
}

/// Ce que dit la carte d'un aéronef qui a perdu `perte` de sa barre de vie ; `None` : il est intact.
pub fn phrase(perte: u8) -> Option<String> {
    let reste = (f32::from(u8::MAX - perte) / 2.55).round();
    match perte {
        0 => None,
        u8::MAX => Some("détruit".to_owned()),
        IMMOBILISE.. => Some(format!("avarié, cellule à {reste} %")),
        _ => Some(format!("cellule à {reste} %")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_cellule_en_mots() {
        assert_eq!(phrase(0), None);
        assert_eq!(phrase(51).as_deref(), Some("cellule à 80 %"));
        assert_eq!(phrase(204).as_deref(), Some("avarié, cellule à 20 %"));
        assert_eq!(phrase(u8::MAX).as_deref(), Some("détruit"));
    }
}
