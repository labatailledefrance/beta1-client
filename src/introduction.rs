//! Introduction, après l'écran de chargement : fondu au noir, puis les textes
//! du scénario un par un, chacun en fondu (apparition, tenue, disparition) ; le
//! dernier ne disparaît pas : le jeu s'ouvre dessus, sans fondu. Les textes sont
//! ceux du catalogue (`introduction-1`, `introduction-2`… du mod `base`, en
//! Fluent) : un mod les change sans toucher au client. Une touche ou un clic
//! passe au texte suivant, Entrée ou Échap au jeu (consigne affichée en bas à
//! droite). Logique pure, testée en natif ; l'écran est posé par `app`.

/// Fondu au noir de l'écran de chargement (s).
pub const FONDU_NOIR: f32 = 1.0;
/// Fondus d'un texte (s).
pub const APPARITION: f32 = 1.2;
pub const DISPARITION: f32 = 1.2;
/// Noir entre deux textes (s).
pub const NOIR: f32 = 0.5;

/// Tenue d'un texte de `n` caractères (s) : le temps de le lire.
pub fn tenue(n: usize) -> f32 {
    1.5 + n as f32 / 22.0
}

/// Textes de l'introduction : `introduction-1`, `introduction-2`… tant qu'ils existent.
pub fn textes<'a>(texte: impl Fn(&str) -> Option<&'a str>) -> Vec<String> {
    (1..).map_while(|k| texte(&format!("introduction-{k}")).map(str::to_owned)).collect()
}

/// Ce que montre l'introduction à un instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Moment {
    /// Fondu au noir : opacité du voile posé sur l'écran de chargement.
    Noir(f32),
    /// Texte `k`, et son opacité.
    Texte(usize, f32),
    /// Fini : le jeu.
    Fin,
}

/// Début du texte `k`, de textes de `longueurs` caractères (s).
fn debut(k: usize, longueurs: &[usize]) -> f32 {
    FONDU_NOIR + longueurs[..k].iter().map(|n| APPARITION + tenue(*n) + DISPARITION + NOIR).sum::<f32>()
}

/// Durée totale : le dernier texte s'arrête au bout de sa tenue (s).
pub fn duree(longueurs: &[usize]) -> f32 {
    match longueurs.split_last() {
        Some((n, _)) => debut(longueurs.len() - 1, longueurs) + APPARITION + tenue(*n),
        None => 0.0,
    }
}

fn lisse(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Moment de l'introduction `t` secondes après son début.
pub fn moment(t: f32, longueurs: &[usize]) -> Moment {
    if longueurs.is_empty() || t >= duree(longueurs) {
        return Moment::Fin;
    }
    if t < FONDU_NOIR {
        return Moment::Noir(lisse(t / FONDU_NOIR));
    }
    let k = (0..longueurs.len()).rev().find(|k| t >= debut(*k, longueurs)).unwrap_or(0);
    let x = t - debut(k, longueurs);
    let tenu = APPARITION + tenue(longueurs[k]);
    let o = if x < APPARITION {
        lisse(x / APPARITION)
    } else if x < tenu {
        1.0
    } else {
        lisse(1.0 - (x - tenu) / DISPARITION)
    };
    Moment::Texte(k, o)
}

/// Temps où reprendre quand le joueur passe à `t` : le texte courant disparaît depuis
/// son opacité (sans saut), ou le suivant commence s'il disparaît déjà ; le dernier
/// mène au jeu.
pub fn passer(t: f32, longueurs: &[usize]) -> f32 {
    match moment(t, longueurs) {
        Moment::Fin => t,
        Moment::Noir(_) => FONDU_NOIR,
        Moment::Texte(k, _) => {
            if k + 1 == longueurs.len() {
                return duree(longueurs);
            }
            let tenu = debut(k, longueurs) + APPARITION + tenue(longueurs[k]);
            if t >= tenu {
                return debut(k + 1, longueurs);
            }
            // Même lissage aux deux bouts : à x de l'apparition répond 1 - x de la disparition.
            let x = (t - debut(k, longueurs)) / APPARITION;
            tenu + (1.0 - x.min(1.0)) * DISPARITION
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: [usize; 3] = [100, 50, 40];

    #[test]
    fn enchainement() {
        assert_eq!(moment(0.0, &L), Moment::Noir(0.0));
        assert_eq!(moment(FONDU_NOIR, &L), Moment::Texte(0, 0.0));
        assert_eq!(moment(FONDU_NOIR + APPARITION + 0.1, &L), Moment::Texte(0, 1.0));
        // Disparition du premier, noir, puis le deuxième.
        let fin0 = FONDU_NOIR + APPARITION + tenue(100) + DISPARITION;
        assert!(matches!(moment(fin0 - 0.01, &L), Moment::Texte(0, o) if o < 0.01));
        assert!(matches!(moment(fin0 + NOIR / 2.0, &L), Moment::Texte(0, 0.0)));
        assert_eq!(moment(fin0 + NOIR, &L), Moment::Texte(1, 0.0));
        // Le dernier reste plein jusqu'à la fin, puis le jeu, sans fondu.
        let d = duree(&L);
        assert_eq!(moment(d - 0.01, &L), Moment::Texte(2, 1.0));
        assert_eq!(moment(d, &L), Moment::Fin);
        assert_eq!(moment(0.0, &[]), Moment::Fin);
    }

    #[test]
    fn passer_au_suivant() {
        // Pendant le fondu au noir : le premier texte.
        assert_eq!(passer(0.3, &L), FONDU_NOIR);
        // En pleine tenue : le texte disparaît, puis le suivant vient.
        let t = FONDU_NOIR + APPARITION + 1.0;
        let u = passer(t, &L);
        assert_eq!(moment(u, &L), Moment::Texte(0, 1.0));
        assert!(matches!(moment(u + 0.1, &L), Moment::Texte(0, o) if o < 1.0));
        // Pendant l'apparition : même opacité, en disparition.
        let t = FONDU_NOIR + APPARITION / 4.0;
        let (Moment::Texte(0, a), Moment::Texte(0, b)) = (moment(t, &L), moment(passer(t, &L), &L)) else { panic!() };
        assert!((a - b).abs() < 1e-3, "{a} {b}");
        // En disparition : le suivant.
        let t = FONDU_NOIR + APPARITION + tenue(100) + 0.2;
        assert_eq!(moment(passer(t, &L), &L), Moment::Texte(1, 0.0));
        // Le dernier : le jeu.
        let t = duree(&L) - 1.0;
        assert_eq!(moment(passer(t, &L), &L), Moment::Fin);
    }

    #[test]
    fn textes_du_catalogue() {
        let m = std::collections::BTreeMap::from([
            ("introduction-1", "Un."),
            ("introduction-2", "Deux."),
            ("introduction-4", "Quatre, après un trou : ignoré."),
        ]);
        assert_eq!(textes(|k| m.get(k).copied()), ["Un.", "Deux."]);
        assert!(textes(|_| None).is_empty());
    }
}
