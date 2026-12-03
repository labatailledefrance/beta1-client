//! Écran d'ouverture, avant l'écran de chargement : les organismes dont le jeu
//! utilise les données, en fondu (apparition, tenue, disparition). Chacun par
//! son logo s'il est dans la publication d'assets (`logos/`), sinon par son
//! nom ; sous chaque groupe, les données qu'il fournit. Une touche ou un clic
//! le passe. Logique pure, testée en natif ; l'écran est posé par `app`.
//!
//! Il ne s'ouvre qu'une fois les polices de l'interface là : elles passent
//! avant tout le reste du chargement (le reste attend la publication, que
//! `app` ne rend qu'avec elles), et ni lui ni l'écran de chargement ne
//! s'affichent jamais dans une autre police.

/// Un organisme : nom affiché, et logo dans la publication d'assets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Organisme {
    pub nom: &'static str,
    pub logo: &'static str,
}

/// Une source : ses organismes et les données qu'ils fournissent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub organismes: &'static [Organisme],
    pub donnees: &'static str,
}

const fn org(nom: &'static str, logo: &'static str) -> Organisme {
    Organisme { nom, logo }
}

/// Sources des données du jeu, dans l'ordre affiché.
pub const SOURCES: [Source; 5] = [
    Source { organismes: &[org("IGN", "logos/ign.png")], donnees: "BD TOPO, RGE ALTI" },
    Source { organismes: &[org("Insee", "logos/insee.png")], donnees: "Population carroyée" },
    Source { organismes: &[org("Météo-France", "logos/meteo-france.png")], donnees: "Prévisions ARPEGE" },
    Source {
        organismes: &[
            org("CNES", "logos/cnes.png"),
            org("LEGOS", "logos/legos.png"),
            org("NOVELTIS", "logos/noveltis.png"),
            org("CLS", "logos/cls.png"),
        ],
        donnees: "Marées FES2022 (AVISO)",
    },
    Source { organismes: &[org("Natural Earth", "logos/natural-earth.png")], donnees: "Terres du globe" },
];

/// Tous les organismes, dans l'ordre : leur rang est celui de leur logo.
pub fn organismes() -> impl Iterator<Item = &'static Organisme> {
    SOURCES.iter().flat_map(|s| s.organismes.iter())
}

/// Durées du fondu (s).
pub const APPARITION: f32 = 0.8;
pub const TENUE: f32 = 2.6;
pub const DISPARITION: f32 = 0.8;
/// Sans polices au bout de ce délai (s), pas d'écran d'ouverture : celui de chargement dit pourquoi.
pub const ATTENTE_MAX: f32 = 15.0;

/// Opacité du contenu `t` secondes après le début ; `None` une fois fini.
pub fn opacite(t: f32) -> Option<f32> {
    let lisse = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    if t < APPARITION {
        Some(lisse(t / APPARITION))
    } else if t < APPARITION + TENUE {
        Some(1.0)
    } else if t < APPARITION + TENUE + DISPARITION {
        Some(lisse(1.0 - (t - APPARITION - TENUE) / DISPARITION))
    } else {
        None
    }
}

/// Temps où reprendre quand le joueur passe l'écran à `t` : la disparition, depuis
/// l'opacité courante (sans saut) ; inchangé s'il disparaît déjà.
pub fn passer(t: f32) -> f32 {
    let fin = APPARITION + TENUE;
    if t >= fin {
        return t;
    }
    // Même lissage aux deux bouts : à t / A de l'apparition répond 1 - t / A de la disparition.
    fin + (1.0 - (t / APPARITION).min(1.0)) * DISPARITION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fondu() {
        assert_eq!(opacite(0.0), Some(0.0));
        assert!((opacite(APPARITION / 2.0).unwrap() - 0.5).abs() < 1e-6);
        assert_eq!(opacite(APPARITION + 0.1), Some(1.0));
        assert_eq!(opacite(APPARITION + TENUE), Some(1.0));
        let o = opacite(APPARITION + TENUE + DISPARITION / 4.0).unwrap();
        assert!(o > 0.5 && o < 1.0);
        assert_eq!(opacite(APPARITION + TENUE + DISPARITION), None);
        // Croissante puis décroissante.
        let mut prec = 0.0;
        for k in 0..=80 {
            let o = opacite(k as f32 * APPARITION / 80.0).unwrap();
            assert!(o >= prec);
            prec = o;
        }
    }

    #[test]
    fn passer_sans_saut() {
        // En pleine tenue : la disparition commence.
        assert_eq!(passer(APPARITION + 1.0), APPARITION + TENUE);
        // Déjà en disparition : rien ne change.
        let t = APPARITION + TENUE + 0.3;
        assert_eq!(passer(t), t);
        // Pendant l'apparition : même opacité, mais en disparition.
        for t in [0.0, 0.1, APPARITION / 2.0, APPARITION * 0.9] {
            let u = passer(t);
            assert!(u >= APPARITION + TENUE, "{t} → {u}");
            assert!((opacite(u).unwrap_or(0.0) - opacite(t).unwrap()).abs() < 1e-3, "{t} → {u}");
        }
    }

    #[test]
    fn sources() {
        let n = organismes().count();
        assert_eq!(n, 8);
        // Logos rangés dans `logos/`, en PNG, noms ASCII en minuscules, tous différents.
        let logos: std::collections::BTreeSet<&str> = organismes().map(|o| o.logo).collect();
        assert_eq!(logos.len(), n);
        for l in logos {
            let nom = l.strip_prefix("logos/").and_then(|x| x.strip_suffix(".png")).unwrap();
            assert!(nom.bytes().all(|o| o.is_ascii_lowercase() || o == b'-'), "{l}");
        }
    }
}
