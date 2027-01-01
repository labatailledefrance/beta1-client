//! Tutoriels (bouton de la barre du bas) : leur texte, et ce qu'on voit par-dessus leurs films ([`film`]) à un instant.
//! Le serveur les envoie dans l'affichage ([`beta1_common::affichage::tutoriels`]) ; l'écran est dans
//! `interface::tutoriels`. Logique pure.
//!
//! Analogie : les sous-titres d'un lecteur de film. Le film est un fichier, ce module dit ce qui se pose dessus.

use beta1_common::affichage::tutoriels::{Appui, Bulle, Geste, Morceau, TOUCHES, Tutoriel, decouper};

use crate::options::{Action, Touches};

pub mod film;

/// Une bulle paraît et s'efface en ce temps (centièmes).
const PARAITRE: f32 = 20.0;
/// Une boucle commence et finit en fondu, en ce temps (centièmes).
const FONDU: f32 = 25.0;

/// Les tutoriels, dans l'ordre du menu.
pub fn du_menu(tous: &[Tutoriel]) -> Vec<&Tutoriel> {
    let mut v: Vec<&Tutoriel> = tous.iter().collect();
    v.sort_by_key(|t| t.ordre);
    v
}

/// Le dernier geste fait à `t` (centièmes de seconde), et depuis combien de temps.
pub fn dernier_geste(gestes: &[Geste], t: f32) -> Option<(Geste, f32)> {
    let g = gestes.iter().rev().find(|g| f32::from(g.t) <= t)?;
    Some((*g, t - f32::from(g.t)))
}

/// Cette touche est enfoncée à `t`.
pub fn enfoncee(appuis: &[Appui], touche: u8, t: f32) -> bool {
    appuis.iter().any(|a| a.touche == touche && (f32::from(a.debut)..f32::from(a.fin)).contains(&t))
}

/// Opacité d'une bulle à `t`.
pub fn bulle(b: &Bulle, t: f32) -> f32 {
    let [debut, fin] = [b.debut, b.fin].map(f32::from);
    ((t - debut) / PARAITRE).min((fin - t) / PARAITRE).clamp(0.0, 1.0)
}

/// Ce que le fondu cache de la scène, au début et à la fin de sa boucle, de 0 à 1.
pub fn fondu(t: f32, duree: f32) -> f32 {
    (1.0 - t.min(duree - t) / FONDU).clamp(0.0, 1.0)
}

/// La touche de rang `k` dans `TOUCHES`, telle que le joueur l'a réglée.
pub fn nom_touche(k: u8, touches: &Touches) -> String {
    let nom = TOUCHES.get(usize::from(k)).copied().unwrap_or_default();
    if let Some(a) = Action::TOUTES.into_iter().find(|a| a.id() == nom) {
        return touches.de(a).into_iter().flatten().next().map_or("aucune".into(), |t| touches.etiquette(t));
    }
    fixe(nom).unwrap_or("?").to_owned()
}

/// Les touches qui ne se règlent pas.
fn fixe(nom: &str) -> Option<&'static str> {
    Some(match nom {
        "echap" => "Échap",
        "entree" => "Entrée",
        "maj" => "Maj",
        "alt" => "Alt",
        "ctrl" => "Ctrl",
        _ => return None,
    })
}

/// Les mots d'un texte, chacun en morceaux qui ne se séparent pas : une touche et la virgule qui la suit, un mot et ses
/// deux-points.
pub fn mots(texte: &str) -> Vec<Vec<Morceau<'_>>> {
    let (mut v, mut mot) = (Vec::new(), Vec::new());
    for m in decouper(texte).unwrap_or_else(|| vec![Morceau::Mots(texte)]) {
        let Morceau::Mots(t) = m else {
            mot.push(m);
            continue;
        };
        for (k, x) in t.split(' ').enumerate() {
            if k > 0 && !colle(x) {
                v.push(std::mem::take(&mut mot));
            }
            if !x.is_empty() {
                mot.push(Morceau::Mots(x));
            }
        }
    }
    v.push(mot);
    v.retain(|mot| !mot.is_empty());
    v
}

/// Un signe qui suit une espace, mais ne va pas seul à la ligne.
pub fn colle(mot: &str) -> bool {
    matches!(mot, ":" | "?" | "!" | "%")
}

/// Le texte d'une traite, ses touches nommées.
pub fn phrase(texte: &str, touches: &Touches) -> String {
    let morceaux = decouper(texte).unwrap_or_else(|| vec![Morceau::Mots(texte)]);
    morceaux
        .into_iter()
        .map(|m| match m {
            Morceau::Mots(t) => t.to_owned(),
            Morceau::Touche(k) => nom_touche(k, touches),
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::affichage::tutoriels::{Etape, GESTES};

    use super::*;

    /// Deux tutoriels qui montrent tout ce qui se pose sur un film, triés comme le serveur les envoie ; le second ouvre le menu.
    pub(crate) fn exemples() -> Vec<Tutoriel> {
        let geste = |t, x, geste| Geste { t, place: [x, 500], geste };
        let bulle = |k: u8| Bulle {
            place: [[500, 100], [500, 900], [10, 500], [990, 500]][usize::from(k)],
            cote: k,
            debut: 0,
            fin: 200,
            texte: "Appuyez sur {touche:monter}".into(),
        };
        let seule = |texte: &str| Etape {
            texte: texte.into(),
            film: "essai".into(),
            duree: 200,
            gestes: vec![],
            touches: vec![],
            bulles: vec![],
        };
        let premiere = Etape {
            gestes: vec![geste(0, 100, 0), geste(40, 900, 1), geste(140, 500, 4)],
            touches: vec![Appui { touche: 15, debut: 50, fin: 100 }, Appui { touche: 43, debut: 120, fin: 170 }],
            bulles: (0..4).map(bulle).collect(),
            ..seule("{touche:monter} : montez. Puis {touche:tutoriels} ?")
        };
        let tutoriel = |id: &str, ordre, etapes| Tutoriel {
            id: id.into(),
            chapitre: format!("Chapitre {ordre}"),
            ordre,
            titre: format!("Tutoriel {id}"),
            etapes,
        };
        let suite = (0..6).map(|_| seule("Une étape de plus.")).collect();
        vec![tutoriel("a", 2, suite), tutoriel("b", 1, vec![premiere, seule("Une autre étape.")])]
    }

    #[test]
    fn les_exemples_passent_au_client() {
        assert!(exemples().iter().all(Tutoriel::valide));
    }

    #[test]
    fn dans_l_ordre_du_menu() {
        let tous = exemples();
        assert_eq!(du_menu(&tous).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    }

    #[test]
    fn le_dernier_geste_et_son_age() {
        let clic = GESTES.iter().position(|g| *g == "clic").unwrap() as u8;
        let gestes = [(100, clic), (300, 0)].map(|(t, geste)| Geste { t, place: [t as i16, 0], geste });
        assert_eq!(dernier_geste(&gestes, 50.0), None, "pas encore fait");
        assert_eq!(dernier_geste(&gestes, 100.0), Some((gestes[0], 0.0)));
        assert_eq!(dernier_geste(&gestes, 250.0), Some((gestes[0], 150.0)));
        assert_eq!(dernier_geste(&gestes, 400.0), Some((gestes[1], 100.0)));
        assert_eq!(dernier_geste(&[], 0.0), None);
    }

    #[test]
    fn touches_bulles_et_fondu() {
        let appuis = [Appui { touche: 3, debut: 50, fin: 80 }];
        assert!(enfoncee(&appuis, 3, 60.0) && !enfoncee(&appuis, 3, 90.0) && !enfoncee(&appuis, 4, 60.0));
        let b = Bulle { place: [0; 2], cote: 0, debut: 100, fin: 300, texte: "Ici".into() };
        assert_eq!([0.0, 110.0, 200.0, 290.0, 400.0].map(|t| bulle(&b, t)), [0.0, 0.5, 1.0, 0.5, 0.0]);
        assert_eq!([0.0, 100.0, 400.0].map(|t| fondu(t, 400.0)), [1.0, 0.0, 1.0]);
    }

    #[test]
    fn chaque_touche_a_son_nom() {
        let touches = Touches::default();
        for (k, nom) in TOUCHES.iter().enumerate() {
            let dit = nom_touche(k as u8, &touches);
            assert!(!dit.is_empty() && dit != "?" && dit != "aucune", "{nom} : {dit}");
        }
        // Aucun tutoriel ne parle encore du menu Production.
        for a in Action::TOUTES.into_iter().filter(|a| *a != Action::Production) {
            assert!(TOUCHES.contains(&a.id()), "{} : inconnue des tutoriels", a.id());
        }
    }

    #[test]
    fn les_mots_gardent_leurs_signes() {
        let touches = Touches::default();
        let texte = "{touche:monter} : montez, puis {touche:maj}. Prêt ?";
        assert_eq!(phrase(texte, &touches), "I : montez, puis Maj. Prêt ?");
        let mots: Vec<usize> = mots(texte).iter().map(Vec::len).collect();
        assert_eq!(mots, [2, 1, 1, 2, 2], "la touche et ses deux-points, la touche et son point");
        // Une accolade perdue se montre telle quelle.
        assert_eq!(phrase("a {b", &touches), "a {b");
    }
}
