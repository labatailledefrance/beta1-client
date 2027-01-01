//! Tutoriels (bouton de la barre du bas) : leur texte, et ce que montre une scène à un instant de sa boucle.
//! Le serveur les envoie dans l'affichage ([`beta1_common::affichage::tutoriels`]) ; l'écran est dans
//! `interface::tutoriels`. Logique pure.
//!
//! Analogie : un lecteur de film d'animation. Le serveur donne les images clés, ce module celles d'entre deux.

use beta1_common::affichage::tutoriels::{
    Appui, Bulle, Cle, GESTES, Geste, Morceau, TOUCHES, Trait, Tutoriel, decouper,
};

use crate::options::{Action, Touches};

pub mod dessins;
pub mod fonds;

/// Le curseur se déplace en ce temps, puis attend (centièmes de seconde) ; en glissant, il prend tout le temps qu'il a.
const TRAJET: f32 = 80.0;
/// Une bulle paraît et s'efface en ce temps (centièmes).
const PARAITRE: f32 = 20.0;
/// Une boucle commence et finit en fondu, en ce temps (centièmes).
const FONDU: f32 = 25.0;

/// Les tutoriels du scénario que joue le serveur, dans l'ordre du menu ; tous tant qu'on ne le connaît pas.
pub fn du_scenario<'a>(tous: &'a [Tutoriel], scenario: Option<&str>) -> Vec<&'a Tutoriel> {
    let mut v: Vec<&Tutoriel> = tous.iter().filter(|t| scenario.is_none_or(|s| t.scenario == s)).collect();
    v.sort_by_key(|t| t.ordre);
    v
}

/// État d'un acteur à un instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Etat {
    /// Son milieu, en part de la scène.
    pub place: [f32; 2],
    /// Rotation (rad, sens horaire).
    pub rotation: f32,
    pub echelle: f32,
    pub opacite: f32,
    /// Remplissage d'une barre.
    pub niveau: f32,
}

/// De 0 à 1, sans à-coup au départ ni à l'arrivée.
fn lisse(k: f32) -> f32 {
    k * k * (3.0 - 2.0 * k)
}

fn entre(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// Où en est `t` entre `a` et `b`, de 0 à 1.
fn part(a: f32, b: f32, t: f32) -> f32 {
    if b <= a { f32::from(u8::from(t >= b)) } else { ((t - a) / (b - a)).clamp(0.0, 1.0) }
}

/// Les deux éléments qui entourent l'instant `t` (centièmes) : le même deux fois avant le premier et après le dernier.
fn autour<T>(v: &[T], instant: impl Fn(&T) -> u16, t: f32) -> Option<(&T, &T)> {
    let apres = v.iter().position(|x| f32::from(instant(x)) > t).unwrap_or(v.len());
    let avant = v.get(apres.saturating_sub(1))?;
    Some((avant, v.get(apres).filter(|_| apres > 0).unwrap_or(avant)))
}

/// État d'un acteur à `t` (centièmes) : il avance, tourne et se remplit à vitesse constante entre deux clés ; son échelle
/// et son opacité changent sans à-coup.
pub fn etat(cles: &[Cle], t: f32) -> Option<Etat> {
    let (a, b) = autour(cles, |c| c.t, t)?;
    let k = part(f32::from(a.t), f32::from(b.t), t);
    let centieme = |a: u16, b: u16, k| entre(f32::from(a), f32::from(b), k) / 100.0;
    Some(Etat {
        place: std::array::from_fn(|i| entre(f32::from(a.place[i]), f32::from(b.place[i]), k) / 1000.0),
        rotation: entre(f32::from(a.rotation), f32::from(b.rotation), k).to_radians(),
        echelle: centieme(a.echelle, b.echelle, lisse(k)),
        opacite: centieme(a.opacite.into(), b.opacite.into(), lisse(k)),
        niveau: centieme(a.niveau.into(), b.niveau.into(), k),
    })
}

/// Ce qui est tracé d'un trait à `t`, de 0 à 1 ; `None` : il ne se voit pas.
pub fn trace(x: &Trait, t: f32) -> Option<f32> {
    let [debut, entier, fin] = [x.debut, x.trace, x.fin].map(f32::from);
    (debut..=fin).contains(&t).then(|| part(debut, entier, t))
}

/// Le curseur à un instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointeur {
    /// Sa pointe, en part de la scène.
    pub place: [f32; 2],
    /// Ce qu'il fait ou vient de faire : rang dans `GESTES`.
    pub geste: u8,
    /// Depuis combien de temps (centièmes).
    pub depuis: f32,
}

/// Ce geste tient le bouton jusqu'au suivant.
pub fn tenu(geste: u8) -> bool {
    GESTES.get(usize::from(geste)).is_some_and(|g| g.starts_with("glisser"))
}

/// Où est le curseur à `t`, et ce qu'il fait ; `None` : il n'y en a pas.
pub fn pointeur(gestes: &[Geste], t: f32) -> Option<Pointeur> {
    let (a, b) = autour(gestes, |g| g.t, t)?;
    let [debut, fin] = [a.t, b.t].map(f32::from);
    let k = if tenu(a.geste) { part(debut, fin, t) } else { lisse(part(debut.max(fin - TRAJET), fin, t)) };
    let place = std::array::from_fn(|i| entre(f32::from(a.place[i]), f32::from(b.place[i]), k) / 1000.0);
    let deja = t >= debut;
    Some(Pointeur { place, geste: if deja { a.geste } else { 0 }, depuis: (t - debut).max(0.0) })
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
    use beta1_common::affichage::GenreModele;
    use beta1_common::affichage::tutoriels::{Acteur, COULEURS, DESSINS, Etape, FORMES, Image, SYMBOLES};

    use super::*;

    /// Deux tutoriels qui montrent tout ce qu'une scène peut montrer, même ce que ce client n'a pas.
    pub(crate) fn exemples() -> Vec<Tutoriel> {
        let acteur = |k: i16, image, etiquette: &str| {
            let debut = Cle { t: 0, place: [60 * k, 300], rotation: 0, echelle: 100, opacite: 100, niveau: 10 };
            let fin = Cle { t: 200, place: [60 * k, 600], rotation: 90, echelle: 50, opacite: 40, niveau: 90 };
            Acteur {
                image,
                couleur: (k as usize % COULEURS.len()) as u8,
                etiquette: etiquette.into(),
                taille: 60,
                hauteur: 0,
                miroir: k % 2 == 0,
                cles: vec![debut, fin],
            }
        };
        let inconnu = || "inconnu-d-ici".to_owned();
        let mut images = vec![
            (Image::Rien, "Une étiquette seule"),
            (Image::Dessin(0), "Un arbre"),
            (Image::Symbole(0), ""),
            (Image::Modele { genre: GenreModele::Unite, id: inconnu() }, "Un modèle"),
            (Image::Icone { categorie: inconnu(), id: inconnu() }, ""),
        ];
        images.extend((0..FORMES.len() as u8).map(|k| (Image::Forme(k), "Une forme")));
        let acteurs = (1..).zip(images).map(|(k, (i, e))| acteur(k, i, e)).collect();
        let geste = |t, x, geste| Geste { t, place: [x, 500], geste };
        let premiere = Etape {
            texte: "{touche:monter} : montez. Puis {touche:tutoriels} ?".into(),
            fond: 0,
            duree: 300,
            acteurs,
            traits: vec![Trait {
                de: [100, 100],
                a: [900, 800],
                couleur: 1,
                fleche: true,
                debut: 0,
                trace: 100,
                fin: 300,
            }],
            curseur: vec![geste(0, 100, 0), geste(100, 900, 1), geste(200, 500, 4)],
            touches: vec![Appui { touche: 15, debut: 100, fin: 150 }, Appui { touche: 43, debut: 200, fin: 250 }],
            bulles: vec![Bulle { acteur: 1, cote: 0, debut: 0, fin: 300, texte: "Appuyez sur {touche:monter}".into() }],
        };
        let seule = |k: u8| Etape {
            texte: "Une scène de plus.".into(),
            fond: k % 8,
            duree: 200,
            acteurs: vec![
                acteur(5, Image::Dessin(k % DESSINS.len() as u8), ""),
                acteur(9, Image::Symbole(k % SYMBOLES.len() as u8), ""),
            ],
            traits: vec![],
            curseur: vec![],
            touches: vec![],
            bulles: vec![],
        };
        let tutoriel = |id: &str, ordre, etapes| Tutoriel {
            id: id.into(),
            scenario: "essai".into(),
            chapitre: format!("Chapitre {ordre}"),
            ordre,
            titre: format!("Tutoriel {id}"),
            etapes,
        };
        vec![tutoriel("a", 1, vec![premiere, seule(1)]), tutoriel("b", 2, (2..8).map(seule).collect())]
    }

    #[test]
    fn les_exemples_passent_au_client() {
        assert!(exemples().iter().all(Tutoriel::valide));
    }

    fn cle(t: u16, x: i16, opacite: u8) -> Cle {
        Cle { t, place: [x, 500], rotation: 0, echelle: 100, opacite, niveau: 0 }
    }

    fn geste(t: u16, x: i16, geste: &str) -> Geste {
        let geste = GESTES.iter().position(|g| *g == geste).unwrap() as u8;
        Geste { t, place: [x, 0], geste }
    }

    #[test]
    fn un_acteur_va_d_une_cle_a_l_autre() {
        let cles = [cle(100, 200, 0), cle(200, 400, 100), cle(300, 0, 100)];
        let a = |t| etat(&cles, t).unwrap();
        assert_eq!((a(0.0).place, a(0.0).opacite), ([0.2, 0.5], 0.0), "avant la première");
        assert!((a(150.0).place[0] - 0.3).abs() < 1e-6 && (a(150.0).opacite - 0.5).abs() < 1e-6);
        assert!((a(125.0).place[0] - 0.25).abs() < 1e-6, "à vitesse constante");
        assert!(a(125.0).opacite < 0.2, "sans à-coup");
        assert_eq!(a(200.0).place[0], 0.4);
        assert_eq!(a(900.0).place[0], 0.0, "après la dernière");
        assert_eq!(etat(&[], 0.0), None);
    }

    #[test]
    fn une_cle_tourne_grandit_et_remplit() {
        let fin = Cle { rotation: 180, echelle: 300, niveau: 50, ..cle(100, 0, 100) };
        let e = etat(&[cle(0, 0, 100), fin], 50.0).unwrap();
        assert!((e.rotation - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert!((e.echelle - 2.0).abs() < 1e-5 && (e.niveau - 0.25).abs() < 1e-5);
    }

    #[test]
    fn le_curseur_attend_puis_va_vite_et_glisse_lentement() {
        let gestes = [geste(0, 0, "aucun"), geste(300, 900, "glisser"), geste(500, 100, "clic")];
        let p = |t| pointeur(&gestes, t).unwrap();
        assert_eq!(p(200.0).place[0], 0.0, "il attend");
        assert!(p(260.0).place[0] > 0.0 && p(260.0).geste == 0);
        assert!((p(400.0).place[0] - 0.5).abs() < 1e-6 && tenu(p(400.0).geste), "il glisse");
        let fin = p(600.0);
        assert!((fin.place[0] - 0.1).abs() < 1e-6 && !tenu(fin.geste) && fin.geste > 0);
        assert_eq!(fin.depuis, 100.0);
        assert_eq!(pointeur(&gestes[1..], 10.0).unwrap().geste, 0, "rien avant le premier geste");
        assert_eq!(pointeur(&[], 0.0), None);
    }

    #[test]
    fn traits_touches_bulles_et_fondu() {
        let x = Trait { de: [0; 2], a: [1; 2], couleur: 0, fleche: false, debut: 100, trace: 200, fin: 300 };
        assert_eq!(
            [50.0, 100.0, 150.0, 250.0, 301.0].map(|t| trace(&x, t)),
            [None, Some(0.0), Some(0.5), Some(1.0), None]
        );
        assert_eq!(trace(&Trait { trace: 100, ..x }, 100.0), Some(1.0), "entier dès le départ");
        let appuis = [Appui { touche: 3, debut: 50, fin: 80 }];
        assert!(enfoncee(&appuis, 3, 60.0) && !enfoncee(&appuis, 3, 90.0) && !enfoncee(&appuis, 4, 60.0));
        let b = Bulle { acteur: 0, cote: 0, debut: 100, fin: 300, texte: "Ici".into() };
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
        for a in Action::TOUTES {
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

    #[test]
    fn seuls_ceux_du_scenario_dans_l_ordre() {
        let t = |id: &str, scenario: &str, ordre| Tutoriel {
            id: id.into(),
            scenario: scenario.into(),
            chapitre: "Un".into(),
            ordre,
            titre: id.into(),
            etapes: Vec::new(),
        };
        let tous = [t("a", "officiel", 20), t("b", "autre", 5), t("c", "officiel", 10)];
        let ids = |s| du_scenario(&tous, s).iter().map(|t| t.id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids(Some("officiel")), ["c", "a"]);
        assert_eq!(ids(None), ["b", "c", "a"]);
        assert!(ids(Some("vide")).is_empty());
    }
}
