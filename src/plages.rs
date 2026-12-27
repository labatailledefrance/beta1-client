//! Plages HTTP regroupées (C-04, H-06) : plutôt qu'une requête par tile, les
//! tiles voulues d'un même paquet sont lues en une seule plage contiguë,
//! quitte à lire au passage quelques octets inutiles entre elles. C'est
//! l'équivalent d'un accès disque séquentiel plutôt qu'aléatoire : moins
//! d'allers-retours, et moins de requêtes comptées par la limite de l'ingress.
//!
//! Dans un paquet, les tiles du relief sont rangées par ligne et les tuiles de
//! la carte par colonne : les voisines d'une ligne (ou d'une colonne) se
//! suivent dans le fichier. Logique pure, testée en natif.

/// Octets inutiles tolérés entre deux morceaux d'une même plage.
pub const ECART: u64 = 32 * 1024;
/// Taille maximale d'une plage.
pub const MAX: u64 = 1024 * 1024;

/// Une plage d'octets `[debut, fin[` d'un fichier, et les morceaux qu'elle couvre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plage<K> {
    pub debut: u64,
    pub fin: u64,
    /// (clé, décalage, taille) de chaque morceau.
    pub morceaux: Vec<(K, u64, u64)>,
}

/// Regroupe les morceaux `(clé, décalage, taille)` d'un même fichier en
/// plages : deux morceaux consécutifs dans le fichier vont ensemble si l'écart
/// entre eux est au plus `ecart` et que la plage ne dépasse pas `max` (un
/// morceau plus grand que `max` fait sa propre plage). Les plages sortent dans
/// l'ordre de priorité de leur premier morceau voulu (l'ordre d'entrée).
pub fn regrouper<K>(morceaux: Vec<(K, u64, u64)>, ecart: u64, max: u64) -> Vec<Plage<K>> {
    let mut m: Vec<(usize, (K, u64, u64))> = morceaux.into_iter().enumerate().collect();
    m.sort_by_key(|(rang, (_, o, _))| (*o, *rang));
    let mut plages: Vec<(usize, Plage<K>)> = Vec::new();
    for (rang, (k, o, l)) in m {
        let fin = o + l;
        match plages.last_mut() {
            Some((r, p)) if o <= p.fin.saturating_add(ecart) && fin.max(p.fin) - p.debut <= max => {
                p.fin = p.fin.max(fin);
                p.morceaux.push((k, o, l));
                *r = (*r).min(rang);
            }
            _ => plages.push((rang, Plage { debut: o, fin, morceaux: vec![(k, o, l)] })),
        }
    }
    plages.sort_by_key(|(r, _)| *r);
    plages.into_iter().map(|(_, p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Octets lus pour rien dans une plage (trous entre les morceaux).
    fn perdus<K>(p: &Plage<K>) -> u64 {
        let utiles: u64 = p.morceaux.iter().map(|m| m.2).sum();
        (p.fin - p.debut).saturating_sub(utiles)
    }

    #[test]
    fn voisines_ensemble() {
        // Trois tiles qui se suivent, une quatrième loin derrière.
        let m = vec![('b', 100, 50), ('a', 0, 100), ('c', 150, 10), ('d', 1_000_000, 10)];
        let p = regrouper(m, ECART, MAX);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].debut, p[0].fin), (0, 160));
        assert_eq!(p[0].morceaux.iter().map(|m| m.0).collect::<String>(), "abc");
        assert_eq!(perdus(&p[0]), 0);
        assert_eq!((p[1].debut, p[1].fin, p[1].morceaux.len()), (1_000_000, 1_000_010, 1));
    }

    #[test]
    fn ecart_et_taille() {
        // Un trou de 32 Kio passe, un de plus non.
        let p = regrouper(vec![(1, 0, 10), (2, 10 + ECART, 10)], ECART, MAX);
        assert_eq!((p.len(), perdus(&p[0])), (1, ECART));
        assert_eq!(regrouper(vec![(1, 0, 10), (2, 11 + ECART, 10)], ECART, MAX).len(), 2);
        // Pas plus de MAX par plage ; un morceau plus grand reste seul.
        let p = regrouper(vec![(1, 0, MAX - 10), (2, MAX - 10, 20), (3, MAX + 10, 2 * MAX)], ECART, MAX);
        assert_eq!(p.iter().map(|p| p.morceaux.len()).collect::<Vec<_>>(), [1, 1, 1]);
        assert!(regrouper::<u8>(Vec::new(), ECART, MAX).is_empty());
    }

    #[test]
    fn priorite() {
        // La plage du morceau voulu en premier sort en premier, même plus loin dans le fichier.
        let p = regrouper(vec![(1, 500_000, 10), (2, 0, 10), (3, 10, 10)], ECART, MAX);
        assert_eq!(p[0].debut, 500_000);
        assert_eq!(p[1].morceaux.len(), 2);
    }
}
