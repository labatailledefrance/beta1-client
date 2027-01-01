//! Réglages du joueur (menu d'options) : graphismes, un réglage à la fois, volumes du son
//! par catégorie, et touches du clavier réattribuables. Logique pure : valeurs par défaut,
//! bornes, conflits, lecture et écriture des fichiers de préférences (`graphismes`, `sons`,
//! `touches`) ; leur mise en place et leurs changements en jeu sont dans `reglages`. Le menu et
//! l'application au rendu sont dans `interface::options` ; les réglages d'accessibilité dans
//! [`crate::accessibilite`].
//!
//! Les touches sont des positions physiques ([`KeyCode`]) : Z, Q, S, D sur un clavier
//! AZERTY sont W, A, S, D en QWERTY. Leur nom à l'écran est celui que le clavier du
//! joueur y imprime, appris quand il les presse ([`Touches::etiquette`]).

pub mod effets;
pub mod elements;
pub(crate) mod reglages;

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use bevy::prelude::{ButtonInput, KeyCode, Resource};
use bevy::render::render_resource::RenderPipelineDescriptor;

use effets::{Effet, Effets};

/// Une commande du clavier réattribuable. Échap, Entrée, Maj, Alt et la souris ne le sont pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    CameraGauche,
    CameraDroite,
    CameraAvant,
    CameraArriere,
    Territoire1,
    Territoire2,
    Territoire3,
    Territoire4,
    Territoire5,
    Territoire6,
    Commandement,
    Construction,
    Logistique,
    Dissuasion,
    Tenir,
    Debarquer,
    Patrouiller,
    Frapper,
    MissionDeFeu,
    Larguer,
    Charger,
    Ravitailler,
    Decontaminer,
    Securiser,
    Tourner,
    JournalAlertes,
    Filtres,
    Encyclopedie,
    Previsions,
    Organigramme,
    Territoires,
    Production,
    Tutoriels,
    Cinema,
    Capture,
    SuivreUnite,
    PointCle,
    Trajectoire,
    EffacerTrajectoire,
    EchelonSuperieur,
    Monter,
    Decharger,
    Signaler,
    CameraDeCombat,
}

/// Touches d'une action au plus.
pub const PAR_ACTION: usize = 2;

impl Action {
    /// Toutes, dans l'ordre du menu.
    pub const TOUTES: [Action; 44] = [
        Action::CameraAvant,
        Action::CameraArriere,
        Action::CameraGauche,
        Action::CameraDroite,
        Action::Territoire1,
        Action::Territoire2,
        Action::Territoire3,
        Action::Territoire4,
        Action::Territoire5,
        Action::Territoire6,
        Action::Commandement,
        Action::Construction,
        Action::Logistique,
        Action::Dissuasion,
        Action::Tenir,
        Action::Monter,
        Action::Debarquer,
        Action::Patrouiller,
        Action::Frapper,
        Action::MissionDeFeu,
        Action::Larguer,
        Action::Charger,
        Action::Decharger,
        Action::Ravitailler,
        Action::Decontaminer,
        Action::Securiser,
        Action::EchelonSuperieur,
        Action::Tourner,
        Action::Signaler,
        Action::JournalAlertes,
        Action::Filtres,
        Action::Encyclopedie,
        Action::Previsions,
        Action::Organigramme,
        Action::Territoires,
        Action::Production,
        Action::Tutoriels,
        Action::Cinema,
        Action::CameraDeCombat,
        Action::Capture,
        Action::SuivreUnite,
        Action::PointCle,
        Action::Trajectoire,
        Action::EffacerTrajectoire,
    ];

    /// Identifiant stable, celui du fichier de préférences.
    pub fn id(self) -> &'static str {
        match self {
            Action::CameraGauche => "camera-gauche",
            Action::CameraDroite => "camera-droite",
            Action::CameraAvant => "camera-avant",
            Action::CameraArriere => "camera-arriere",
            Action::Territoire1 => "territoire-1",
            Action::Territoire2 => "territoire-2",
            Action::Territoire3 => "territoire-3",
            Action::Territoire4 => "territoire-4",
            Action::Territoire5 => "territoire-5",
            Action::Territoire6 => "territoire-6",
            Action::Commandement => "affichage-commandement",
            Action::Construction => "affichage-construction",
            Action::Logistique => "affichage-logistique",
            Action::Dissuasion => "affichage-dissuasion",
            Action::Tenir => "tenir",
            Action::Monter => "monter",
            Action::Debarquer => "debarquer",
            Action::Patrouiller => "patrouiller",
            Action::Frapper => "frapper",
            Action::MissionDeFeu => "mission-de-feu",
            Action::Larguer => "larguer",
            Action::Charger => "charger",
            Action::Decharger => "decharger",
            Action::Ravitailler => "ravitailler",
            Action::Decontaminer => "decontaminer",
            Action::Securiser => "securiser",
            Action::Tourner => "tourner",
            Action::JournalAlertes => "journal-alertes",
            Action::Filtres => "filtres-affichage",
            Action::Encyclopedie => "encyclopedie",
            Action::Previsions => "previsions",
            Action::Organigramme => "organigramme",
            Action::Territoires => "territoires",
            Action::Production => "production",
            Action::Tutoriels => "tutoriels",
            Action::Cinema => "cinema",
            Action::Capture => "capture",
            Action::SuivreUnite => "suivre-unite",
            Action::PointCle => "point-cle",
            Action::Trajectoire => "trajectoire",
            Action::EffacerTrajectoire => "effacer-trajectoire",
            Action::EchelonSuperieur => "echelon-superieur",
            Action::Signaler => "signaler",
            Action::CameraDeCombat => "camera-de-combat",
        }
    }

    /// Nom dans le menu.
    pub fn nom(self) -> &'static str {
        match self {
            Action::CameraGauche => "Caméra : à gauche",
            Action::CameraDroite => "Caméra : à droite",
            Action::CameraAvant => "Caméra : en avant",
            Action::CameraArriere => "Caméra : en arrière",
            Action::Territoire1 => "Territoire 1 (métropole)",
            Action::Territoire2 => "Territoire 2 (Antilles)",
            Action::Territoire3 => "Territoire 3 (Guyane)",
            Action::Territoire4 => "Territoire 4 (La Réunion)",
            Action::Territoire5 => "Territoire 5 (Mayotte)",
            Action::Territoire6 => "Territoire 6 (Saint-Pierre)",
            Action::Commandement => "Affichage Commandement",
            Action::Construction => "Affichage Construction",
            Action::Logistique => "Affichage Logistique",
            Action::Dissuasion => "Affichage Dissuasion",
            Action::Tenir => "Tenir",
            Action::Monter => "Monter dans ses véhicules",
            Action::Debarquer => "Débarquer",
            Action::Patrouiller => "Patrouiller",
            Action::Frapper => "Frapper",
            Action::MissionDeFeu => "Mission de feu",
            Action::Larguer => "Larguer",
            Action::Charger => "Charger",
            Action::Decharger => "Décharger",
            Action::Ravitailler => "Ravitailler",
            Action::Decontaminer => "Décontaminer",
            Action::Securiser => "Sécuriser une commune",
            Action::Tourner => "Tourner (construction, patrouille), changer d'obus",
            Action::JournalAlertes => "Journal des alertes",
            Action::Filtres => "Filtres d'affichage (couches, lieux)",
            Action::Encyclopedie => "Encyclopédie",
            Action::Previsions => "Prévisions (météo, marées, lune)",
            Action::Organigramme => "Organigramme (formations)",
            Action::Territoires => "Menu Territoires",
            Action::Production => "Menu Production",
            Action::Tutoriels => "Tutoriels",
            Action::Cinema => "Mode cinéma (masquer l'interface)",
            Action::Capture => "Capture d'écran",
            Action::SuivreUnite => "Caméra : suivre l'unité choisie",
            Action::PointCle => "Caméra : ajouter un point clé",
            Action::Trajectoire => "Caméra : jouer la trajectoire",
            Action::EffacerTrajectoire => "Caméra : effacer la trajectoire",
            Action::EchelonSuperieur => "Choisir l'échelon supérieur (groupe, section, compagnie…)",
            Action::Signaler => "Signaler un lieu aux autres joueurs",
            Action::CameraDeCombat => "Caméra : filmer le combat le plus vif",
        }
    }

    /// Touches par défaut.
    pub fn defaut(self) -> [Option<KeyCode>; PAR_ACTION] {
        use KeyCode::*;
        let (a, b) = match self {
            Action::CameraGauche => (ArrowLeft, Some(KeyA)),
            Action::CameraDroite => (ArrowRight, Some(KeyD)),
            Action::CameraAvant => (ArrowUp, Some(KeyW)),
            Action::CameraArriere => (ArrowDown, Some(KeyS)),
            Action::Territoire1 => (Digit1, None),
            Action::Territoire2 => (Digit2, None),
            Action::Territoire3 => (Digit3, None),
            Action::Territoire4 => (Digit4, None),
            Action::Territoire5 => (Digit5, None),
            Action::Territoire6 => (Digit6, None),
            Action::Commandement => (F1, None),
            Action::Construction => (F2, None),
            Action::Logistique => (F3, None),
            Action::Dissuasion => (F4, None),
            Action::Tenir => (KeyT, None),
            Action::Monter => (KeyI, None),
            Action::Debarquer => (KeyB, None),
            Action::Patrouiller => (KeyP, None),
            Action::Frapper => (KeyF, None),
            Action::MissionDeFeu => (KeyG, None),
            Action::Larguer => (KeyL, None),
            Action::Charger => (KeyC, None),
            Action::Decharger => (KeyO, None),
            Action::Ravitailler => (KeyV, None),
            Action::Decontaminer => (KeyX, None),
            Action::Securiser => (KeyU, None),
            Action::Tourner => (KeyR, None),
            Action::JournalAlertes => (F5, None),
            Action::Filtres => (F6, None),
            Action::Encyclopedie => (F7, None),
            Action::Previsions => (F8, None),
            Action::Organigramme => (F9, None),
            Action::Territoires => (F10, None),
            Action::Production => (KeyM, None),
            Action::Tutoriels => (F11, None),
            Action::Cinema => (KeyH, None),
            Action::Capture => (F12, None),
            Action::SuivreUnite => (KeyJ, None),
            Action::PointCle => (KeyK, None),
            Action::Trajectoire => (KeyY, None),
            Action::EffacerTrajectoire => (KeyN, None),
            Action::EchelonSuperieur => (KeyE, None),
            Action::Signaler => (KeyQ, None),
            Action::CameraDeCombat => (KeyZ, None),
        };
        [Some(a), b]
    }

    fn rang(self) -> usize {
        Action::TOUTES.iter().position(|&a| a == self).unwrap_or(0)
    }
}

/// Touches qu'on peut donner à une action, avec leur nom de fichier et leur nom par défaut
/// à l'écran (celui d'un clavier QWERTY, en caractères qu'ont les polices de l'interface). Échap, Entrée, Retour arrière (qui efface, dans le
/// menu) et les touches de modification n'y sont pas.
const NOMS: &[(KeyCode, &str, &str)] = {
    use KeyCode::*;
    &[
        (KeyA, "KeyA", "A"),
        (KeyB, "KeyB", "B"),
        (KeyC, "KeyC", "C"),
        (KeyD, "KeyD", "D"),
        (KeyE, "KeyE", "E"),
        (KeyF, "KeyF", "F"),
        (KeyG, "KeyG", "G"),
        (KeyH, "KeyH", "H"),
        (KeyI, "KeyI", "I"),
        (KeyJ, "KeyJ", "J"),
        (KeyK, "KeyK", "K"),
        (KeyL, "KeyL", "L"),
        (KeyM, "KeyM", "M"),
        (KeyN, "KeyN", "N"),
        (KeyO, "KeyO", "O"),
        (KeyP, "KeyP", "P"),
        (KeyQ, "KeyQ", "Q"),
        (KeyR, "KeyR", "R"),
        (KeyS, "KeyS", "S"),
        (KeyT, "KeyT", "T"),
        (KeyU, "KeyU", "U"),
        (KeyV, "KeyV", "V"),
        (KeyW, "KeyW", "W"),
        (KeyX, "KeyX", "X"),
        (KeyY, "KeyY", "Y"),
        (KeyZ, "KeyZ", "Z"),
        (Digit0, "Digit0", "0"),
        (Digit1, "Digit1", "1"),
        (Digit2, "Digit2", "2"),
        (Digit3, "Digit3", "3"),
        (Digit4, "Digit4", "4"),
        (Digit5, "Digit5", "5"),
        (Digit6, "Digit6", "6"),
        (Digit7, "Digit7", "7"),
        (Digit8, "Digit8", "8"),
        (Digit9, "Digit9", "9"),
        (F1, "F1", "F1"),
        (F2, "F2", "F2"),
        (F3, "F3", "F3"),
        (F4, "F4", "F4"),
        (F5, "F5", "F5"),
        (F6, "F6", "F6"),
        (F7, "F7", "F7"),
        (F8, "F8", "F8"),
        (F9, "F9", "F9"),
        (F10, "F10", "F10"),
        (F11, "F11", "F11"),
        (F12, "F12", "F12"),
        (ArrowUp, "ArrowUp", "Fl. haut"),
        (ArrowDown, "ArrowDown", "Fl. bas"),
        (ArrowLeft, "ArrowLeft", "Fl. gauche"),
        (ArrowRight, "ArrowRight", "Fl. droite"),
        (Numpad0, "Numpad0", "Pavé 0"),
        (Numpad1, "Numpad1", "Pavé 1"),
        (Numpad2, "Numpad2", "Pavé 2"),
        (Numpad3, "Numpad3", "Pavé 3"),
        (Numpad4, "Numpad4", "Pavé 4"),
        (Numpad5, "Numpad5", "Pavé 5"),
        (Numpad6, "Numpad6", "Pavé 6"),
        (Numpad7, "Numpad7", "Pavé 7"),
        (Numpad8, "Numpad8", "Pavé 8"),
        (Numpad9, "Numpad9", "Pavé 9"),
        (NumpadAdd, "NumpadAdd", "Pavé +"),
        (NumpadSubtract, "NumpadSubtract", "Pavé -"),
        (NumpadMultiply, "NumpadMultiply", "Pavé *"),
        (NumpadDivide, "NumpadDivide", "Pavé /"),
        (NumpadDecimal, "NumpadDecimal", "Pavé ."),
        (Space, "Space", "Espace"),
        (Tab, "Tab", "Tab"),
        (Minus, "Minus", "-"),
        (Equal, "Equal", "="),
        (BracketLeft, "BracketLeft", "["),
        (BracketRight, "BracketRight", "]"),
        (Backslash, "Backslash", "\\"),
        (Semicolon, "Semicolon", ";"),
        (Quote, "Quote", "'"),
        (Backquote, "Backquote", "`"),
        (Comma, "Comma", ","),
        (Period, "Period", "."),
        (Slash, "Slash", "/"),
        (IntlBackslash, "IntlBackslash", "<"),
        (Insert, "Insert", "Inser"),
        (Delete, "Delete", "Suppr"),
        (Home, "Home", "Début"),
        (End, "End", "Fin"),
        (PageUp, "PageUp", "Page préc."),
        (PageDown, "PageDown", "Page suiv."),
    ]
};

/// La touche peut-elle être donnée à une action ?
pub fn attribuable(k: KeyCode) -> bool {
    NOMS.iter().any(|n| n.0 == k)
}

/// Nom de fichier d'une touche.
fn code(k: KeyCode) -> Option<&'static str> {
    NOMS.iter().find(|n| n.0 == k).map(|n| n.1)
}

/// Touche d'un nom de fichier.
fn touche_de(nom: &str) -> Option<KeyCode> {
    NOMS.iter().find(|n| n.1 == nom).map(|n| n.0)
}

/// Touches des actions, et noms appris du clavier du joueur.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct Touches {
    liaisons: [[Option<KeyCode>; PAR_ACTION]; Action::TOUTES.len()],
    /// Ce que le clavier du joueur imprime sur une touche (« Z » pour `KeyW` en AZERTY).
    etiquettes: BTreeMap<KeyCode, String>,
    /// Menu ouvert : aucune action ne répond.
    pub bloque: bool,
}

impl Default for Touches {
    fn default() -> Self {
        let mut liaisons = [[None; PAR_ACTION]; Action::TOUTES.len()];
        for a in Action::TOUTES {
            liaisons[a.rang()] = a.defaut();
        }
        Touches { liaisons, etiquettes: BTreeMap::new(), bloque: false }
    }
}

impl Touches {
    /// Touches d'une action (case vide : `None`).
    pub fn de(&self, a: Action) -> [Option<KeyCode>; PAR_ACTION] {
        self.liaisons[a.rang()]
    }

    /// L'action vient d'être déclenchée (une de ses touches pressée à cette image).
    pub fn juste(&self, a: Action, clavier: &ButtonInput<KeyCode>) -> bool {
        !self.bloque && self.de(a).iter().flatten().any(|k| clavier.just_pressed(*k))
    }

    /// Une touche de l'action est tenue.
    pub fn tenue(&self, a: Action, clavier: &ButtonInput<KeyCode>) -> bool {
        !self.bloque && self.de(a).iter().flatten().any(|k| clavier.pressed(*k))
    }

    /// Donne la touche `k` à la case `case` de l'action `a` ; une autre action qui l'avait
    /// la perd, et elle est rendue (le conflit à signaler au joueur). Sans effet pour une
    /// touche non attribuable.
    pub fn donner(&mut self, a: Action, case: usize, k: KeyCode) -> Option<Action> {
        if !attribuable(k) || case >= PAR_ACTION {
            return None;
        }
        let mut perdue = None;
        for b in Action::TOUTES {
            for (c, place) in self.liaisons[b.rang()].iter_mut().enumerate() {
                if (b, c) != (a, case) && *place == Some(k) {
                    *place = None;
                    if b != a {
                        perdue = Some(b);
                    }
                }
            }
        }
        self.liaisons[a.rang()][case] = Some(k);
        perdue
    }

    /// Vide une case.
    pub fn effacer(&mut self, a: Action, case: usize) {
        if case < PAR_ACTION {
            self.liaisons[a.rang()][case] = None;
        }
    }

    /// Les touches par défaut, les noms appris gardés.
    pub fn par_defaut(&mut self) {
        let etiquettes = std::mem::take(&mut self.etiquettes);
        *self = Touches { etiquettes, ..Touches::default() };
    }

    /// Retient ce que le clavier imprime sur une touche (lettres et ponctuation : un chiffre
    /// garde son nom, « 1 » plutôt que le « & » d'un clavier AZERTY) ; vrai si c'est nouveau.
    pub fn apprendre(&mut self, k: KeyCode, texte: &str) -> bool {
        use KeyCode::*;
        let t = texte.trim().to_uppercase();
        let chiffre =
            matches!(k, Digit0 | Digit1 | Digit2 | Digit3 | Digit4 | Digit5 | Digit6 | Digit7 | Digit8 | Digit9);
        if !attribuable(k) || chiffre || t.is_empty() || t.chars().count() > 2 || t.chars().any(char::is_control) {
            return false;
        }
        if self.etiquettes.get(&k) == Some(&t) {
            return false;
        }
        self.etiquettes.insert(k, t);
        true
    }

    /// Nom d'une touche à l'écran : celui du clavier du joueur s'il est connu.
    pub fn etiquette(&self, k: KeyCode) -> String {
        if let Some(t) = self.etiquettes.get(&k) {
            return t.clone();
        }
        NOMS.iter().find(|n| n.0 == k).map_or_else(|| format!("{k:?}"), |n| n.2.to_owned())
    }

    /// Touches d'une action à l'écran : « ↑ ou Z », « — » sans touche.
    pub fn texte(&self, a: Action) -> String {
        let v: Vec<String> = self.de(a).iter().flatten().map(|k| self.etiquette(*k)).collect();
        if v.is_empty() { "aucune".to_owned() } else { v.join(" ou ") }
    }

    /// Fichier de préférences : son format, une ligne par action dont le joueur a changé les touches (`id = Code Code` ;
    /// les autres suivent les touches par défaut, même quand elles changent), puis les noms appris (`@Code = texte`).
    pub fn ecrire(&self) -> String {
        let mut s = format!("format = {FORMAT}\n");
        for a in Action::TOUTES.into_iter().filter(|&a| self.de(a) != a.defaut()) {
            let codes: Vec<&str> = self.de(a).iter().flatten().filter_map(|k| code(*k)).collect();
            s.push_str(&format!("{} = {}\n", a.id(), codes.join(" ")));
        }
        for (k, t) in &self.etiquettes {
            if let Some(c) = code(*k) {
                s.push_str(&format!("@{c} = {t}\n"));
            }
        }
        s
    }

    /// Lit le fichier : les actions absentes gardent leurs touches par défaut ; une touche
    /// donnée deux fois ne reste qu'à la première action ; le reste est ignoré.
    pub fn lire(texte: &str) -> Touches {
        let mut t = Touches::default();
        let lues = t.relever(texte);
        for a in Action::TOUTES.into_iter().filter(|a| lues[a.rang()].is_some()) {
            t.liaisons[a.rang()] = [None; PAR_ACTION];
        }
        // Dans l'ordre des actions du fichier : une touche déjà prise par l'une d'elles est ignorée.
        for (a, touches) in Action::TOUTES.into_iter().filter_map(|a| Some((a, lues[a.rang()]?))) {
            for (case, k) in touches.into_iter().enumerate().filter(|x| x.1.is_some()) {
                if !t.prise(&lues, k) {
                    t.liaisons[a.rang()][case] = k;
                }
            }
        }
        // Une action laissée par défaut ne garde pas une touche prise par une autre.
        for a in Action::TOUTES.into_iter().filter(|a| lues[a.rang()].is_none()) {
            t.liaisons[a.rang()] = t.de(a).map(|k| k.filter(|_| !t.prise(&lues, k)));
        }
        t
    }

    /// Les touches que donne un fichier ; les noms de touches qu'il porte sont appris.
    fn relever(&mut self, texte: &str) -> Lues {
        let mut lues: Lues = [None; Action::TOUTES.len()];
        let mut ancien = true;
        for (cle, valeur) in texte.lines().filter_map(|l| l.split_once('=')).map(|(c, v)| (c.trim(), v.trim())) {
            if cle == "format" {
                ancien = false;
            } else if let Some(c) = cle.strip_prefix('@') {
                if let Some(k) = touche_de(c) {
                    self.apprendre(k, valeur);
                }
            } else if let Some(a) = Action::TOUTES.into_iter().find(|a| a.id() == cle) {
                let mut codes = valeur.split_whitespace().filter_map(touche_de);
                lues[a.rang()] = Some(std::array::from_fn(|_| codes.next()));
            }
        }
        if ancien {
            for a in laissees(&lues) {
                lues[a.rang()] = None;
            }
        }
        lues
    }

    /// Une action du fichier a-t-elle déjà la touche `k` ?
    fn prise(&self, lues: &Lues, k: Option<KeyCode>) -> bool {
        Action::TOUTES.into_iter().any(|b| lues[b.rang()].is_some() && self.de(b).contains(&k))
    }
}

/// Touches que donne un fichier à chaque action ; `None` : elle n'y est pas.
type Lues = [Option<[Option<KeyCode>; PAR_ACTION]>; Action::TOUTES.len()];

/// Format du fichier des touches : seulement ce que le joueur a changé. Sans cette ligne, toutes les actions y étaient,
/// changées ou non.
const FORMAT: u8 = 2;

/// Touches par défaut du premier format qui ont changé depuis.
const ANCIENNES: [(Action, KeyCode); 2] = [(Action::Dissuasion, KeyCode::F5), (Action::JournalAlertes, KeyCode::F4)];

/// Actions d'un fichier du premier format que le joueur avait laissées à leur ancienne touche, et dont la nouvelle est
/// libre : elles la prennent.
fn laissees(lues: &Lues) -> Vec<Action> {
    let intacte = |a: Action| ANCIENNES.iter().any(|&(b, k)| a == b && lues[a.rang()] == Some([Some(k), None]));
    let libre = |k: KeyCode| {
        Action::TOUTES.into_iter().all(|b| intacte(b) || lues[b.rang()].is_none_or(|v| !v.contains(&Some(k))))
    };
    let anciennes = ANCIENNES.iter().map(|x| x.0);
    anciennes.filter(|&a| intacte(a) && a.defaut().into_iter().flatten().all(libre)).collect()
}

/// Taille de la carte d'ombres (px), au choix. La portée des cascades suit la distance de la
/// caméra : à 2048, un texel d'ombre reste plus fin qu'un pixel de l'écran à toutes les
/// distances, et 4096 n'y change presque rien pour deux fois le coût de la passe des ombres ;
/// au-delà, ce coût explose (cinq fois celui de 4096 à 8192 sur la carte de référence, F-02)
/// pour la même image.
pub const CARTES_OMBRES: [usize; 3] = [1024, 2048, 4096];

/// Réglages graphiques, chacun réglé à part.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Graphismes {
    /// Résolution du monde (% de celle de l'écran, par pas de [`PAS_ECHELLE`]) ; l'interface garde la sienne.
    pub echelle: u8,
    /// Matières lues dans leurs textures et lumière complète ; sinon, une teinte par surface et une lumière simple. Lu au
    /// lancement.
    pub matieres: bool,
    /// Passe pixel art plein écran.
    pub pixel: bool,
    /// Côté d'un pixel de cette passe, en pixels de l'écran (1 à [`TAILLE_PIXEL`]).
    pub taille_pixel: u8,
    /// Nuages bas en volume, avec leur ombre au sol (sinon, peints sur le ciel).
    pub nuages: bool,
    /// Fumée des grands incendies en volume (sinon, seulement celle des planches animées).
    pub fumees: bool,
    /// Clarté de la nuit au sol (%, par pas de [`PAS_NUIT`]) : 0, la plus sombre ; 100, trois fois plus claire.
    pub nuit: u8,
    /// Ombres du soleil et de la lune.
    pub ombres: bool,
    /// Taille d'une carte d'ombres (px, une des [`CARTES_OMBRES`]).
    pub carte_ombres: usize,
    /// Cascades d'ombres (1 à 4).
    pub cascades: u8,
    /// Distance du relief maillé (km).
    pub relief: f32,
    /// Finesse du relief maillé : 0 (un point tous les 20 m), 1 (8 m) ou 2 (4 m près de l'œil).
    pub finesse: u8,
    /// Montagnes et côtes au-delà, jusqu'à l'horizon.
    pub lointain: bool,
    /// Bâtiments jusqu'au niveau de relief : 1 (3,5 km), 2 (7 km), 3 (la distance du relief).
    pub batiments: u8,
    /// Bâtiments proches en détail : 0 (aucun) à 3 ([`Graphismes::detail_m`]).
    pub detail: u8,
    /// Distance des arbres (km).
    pub arbres: f32,
    /// Mobilier et panneaux des rues : 0 (aucun) à 3 ([`Graphismes::mobilier_m`]).
    pub mobilier: u8,
    /// Détail des modèles 3D : 0 (simplifiés dès le premier mètre), 1 (de plus près) ou 2 (à leur distance).
    pub modeles: u8,
    /// Résolution des textures des modèles : 0 (le quart), 1 (la moitié) ou 2 (entières), lue à leur chargement.
    pub textures: u8,
    /// Synchronisation verticale.
    pub vsync: bool,
    /// Plein écran (sinon fenêtré).
    pub plein_ecran: bool,
    /// Effets du rendu (onglet « Effets »).
    pub effets: Effets,
}

/// Pas de la résolution du monde (%), qui en est aussi le minimum.
pub const PAS_ECHELLE: u8 = 25;
/// Pas de la clarté de la nuit (%).
pub const PAS_NUIT: u8 = 25;
/// Pixel le plus gros de la passe pixel art (px).
pub const TAILLE_PIXEL: u8 = 4;
/// Distance du relief (km) : bornes, pas.
pub const RELIEF: (f32, f32, f32) = (2.0, 16.0, 0.5);
/// Distance des arbres (km) : bornes, pas.
pub const ARBRES: (f32, f32, f32) = (1.0, 8.0, 0.5);

impl Default for Graphismes {
    fn default() -> Self {
        Graphismes {
            echelle: 100,
            matieres: true,
            pixel: true,
            taille_pixel: 1,
            nuages: true,
            fumees: true,
            nuit: 50,
            ombres: true,
            carte_ombres: 2048,
            cascades: 4,
            relief: 12.0,
            finesse: 2,
            lointain: true,
            batiments: 3,
            detail: 2,
            arbres: 6.0,
            mobilier: 2,
            modeles: 2,
            textures: 2,
            vsync: true,
            plein_ecran: false,
            effets: Effets::default(),
        }
    }
}

/// Oui ou non dans le fichier.
fn oui(b: bool) -> &'static str {
    if b { "oui" } else { "non" }
}

impl Graphismes {
    /// Ramené dans ses bornes.
    pub fn borne(mut self) -> Graphismes {
        let pas = |v: f32, (min, max, p): (f32, f32, f32)| ((v.clamp(min, max) / p).round() * p).clamp(min, max);
        self.relief = pas(self.relief, RELIEF);
        self.arbres = pas(self.arbres, ARBRES);
        self.echelle = self.echelle.clamp(PAS_ECHELLE, 100).next_multiple_of(PAS_ECHELLE);
        self.finesse = self.finesse.min(2);
        self.taille_pixel = self.taille_pixel.clamp(1, TAILLE_PIXEL);
        self.nuit = self.nuit.min(100).next_multiple_of(PAS_NUIT);
        self.cascades = self.cascades.clamp(1, 4);
        self.batiments = self.batiments.clamp(1, 3);
        self.detail = self.detail.min(3);
        self.mobilier = self.mobilier.min(3);
        self.modeles = self.modeles.min(2);
        self.textures = self.textures.min(2);
        if !CARTES_OMBRES.contains(&self.carte_ombres) {
            self.carte_ombres = Graphismes::default().carte_ombres;
        }
        self
    }

    /// Fichier de préférences : `cle = valeur`, une ligne par réglage.
    pub fn ecrire(&self) -> String {
        format!(
            "echelle = {}\nmatieres = {}\npixel = {}\ntaille-pixel = {}\nnuages = {}\nfumees = {}\nnuit = {}\nombres = {}\ncarte-ombres = {}\ncascades = {}\nrelief = {}\nfinesse-relief = {}\nrelief-lointain = {}\nbatiments = {}\ndetail-batiments = {}\narbres = {}\nmobilier = {}\ndetail-modeles = {}\ntextures = {}\nvsync = {}\nplein-ecran = {}\n{}",
            self.echelle,
            oui(self.matieres),
            oui(self.pixel),
            self.taille_pixel,
            oui(self.nuages),
            oui(self.fumees),
            self.nuit,
            oui(self.ombres),
            self.carte_ombres,
            self.cascades,
            self.relief,
            self.finesse,
            oui(self.lointain),
            self.batiments,
            self.detail,
            self.arbres,
            self.mobilier,
            self.modeles,
            self.textures,
            oui(self.vsync),
            oui(self.plein_ecran),
            self.effets.ecrire(),
        )
    }

    /// Lit le fichier : un réglage absent ou illisible garde sa valeur par défaut.
    pub fn lire(texte: &str) -> Graphismes {
        let mut g = Graphismes::default();
        for ligne in texte.lines() {
            let Some((cle, v)) = ligne.split_once('=') else { continue };
            let (cle, v) = (cle.trim(), v.trim());
            let b = match v {
                "oui" => Some(true),
                "non" => Some(false),
                _ => None,
            };
            let f = v.parse::<f32>().ok().filter(|x| x.is_finite());
            match cle {
                "echelle" => g.echelle = v.parse().unwrap_or(g.echelle),
                "matieres" => g.matieres = b.unwrap_or(g.matieres),
                "finesse-relief" => g.finesse = v.parse().unwrap_or(g.finesse),
                "pixel" => g.pixel = b.unwrap_or(g.pixel),
                "taille-pixel" => g.taille_pixel = v.parse().unwrap_or(g.taille_pixel),
                "nuages" => g.nuages = b.unwrap_or(g.nuages),
                "fumees" => g.fumees = b.unwrap_or(g.fumees),
                "nuit" => g.nuit = v.parse().unwrap_or(g.nuit),
                "ombres" => g.ombres = b.unwrap_or(g.ombres),
                "carte-ombres" => g.carte_ombres = v.parse().unwrap_or(g.carte_ombres),
                "cascades" => g.cascades = v.parse().unwrap_or(g.cascades),
                "relief-lointain" => g.lointain = b.unwrap_or(g.lointain),
                "relief" => g.relief = f.unwrap_or(g.relief),
                "batiments" => g.batiments = v.parse().unwrap_or(g.batiments),
                "detail-batiments" => g.detail = v.parse().unwrap_or(g.detail),
                "arbres" => g.arbres = f.unwrap_or(g.arbres),
                "mobilier" => g.mobilier = v.parse().unwrap_or(g.mobilier),
                "detail-modeles" => g.modeles = v.parse().unwrap_or(g.modeles),
                "textures" => g.textures = v.parse().unwrap_or(g.textures),
                "vsync" => g.vsync = b.unwrap_or(g.vsync),
                "plein-ecran" => g.plein_ecran = b.unwrap_or(g.plein_ecran),
                _ => g.effets.lire(cle, b),
            }
        }
        g.borne()
    }

    /// Résolution à laquelle le monde se dessine (%) : les passes qui relisent toute l'image (nuages et fumées en volume,
    /// occlusion ambiante, halo des lumières) la veulent entière.
    pub fn echelle_du_monde(&self) -> u8 {
        let entiere = self.nuages || self.fumees || self.effets.a(Effet::Occlusion) || self.effets.a(Effet::Bloom);
        if entiere { 100 } else { self.echelle }
    }

    /// Ce qui multiplie la lumière de la nuit.
    pub fn clarte_de_nuit(&self) -> f32 {
        1.0 + f32::from(self.nuit) / 50.0
    }

    /// Distance de rendu des bâtiments (km), pour le menu.
    pub fn batiments_km(&self) -> f32 {
        match self.batiments {
            1 => self.relief.min(3.5),
            2 => self.relief.min(7.0),
            _ => self.relief,
        }
    }

    /// Distance où une maison se montre en détail (m), pour le menu ; 0 : jamais.
    pub fn detail_m(&self) -> u32 {
        (DETAILS[usize::from(self.detail.min(3))].0 * 300.0).round() as u32
    }

    /// Distance où le mobilier et les panneaux des rues se montrent (m) ; 0 : jamais.
    pub fn mobilier_m(&self) -> u32 {
        [0, 250, 400, 600][usize::from(self.mobilier.min(3))]
    }
}

/// Détail des bâtiments, par réglage : part de la portée ordinaire (300 m pour une maison,
/// `batiments::Portee`), triangles au plus.
const DETAILS: [(f32, usize); 4] = [(0.0, 0), (0.5, 1_000_000), (1.0, 2_500_000), (5.0 / 3.0, 5_000_000)];

/// Catégorie d'un son, chacune son curseur (menu « Son ») sous le volume général.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Canal {
    /// Tirs, explosions, sifflements, cris et foule des zombies, moteurs, rotors, réacteurs.
    Effets,
    /// Vent, mer, pluie, oiseaux, incendies, musique du menu.
    Ambiance,
    /// Clics, ordres donnés et leur réponse à la radio, paroles.
    Interface,
    /// Nouvelles alertes, votes ouverts, signaux des autres joueurs.
    Alertes,
}

/// Pas des curseurs de volume (%).
pub const VOLUME_PAS: u8 = 10;

/// Volumes (%) : le général, puis un par catégorie. Le général à zéro coupe tout le son.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volumes {
    pub general: u8,
    pub effets: u8,
    pub ambiance: u8,
    pub interface: u8,
    pub alertes: u8,
}

impl Default for Volumes {
    fn default() -> Self {
        Volumes { general: 100, effets: 100, ambiance: 100, interface: 100, alertes: 100 }
    }
}

impl Volumes {
    /// Ramenés entre 0 et 100, au pas.
    pub fn borne(mut self) -> Volumes {
        let Volumes { general, effets, ambiance, interface, alertes } = &mut self;
        for v in [general, effets, ambiance, interface, alertes] {
            *v = ((*v).min(100) + VOLUME_PAS / 2) / VOLUME_PAS * VOLUME_PAS;
        }
        self
    }

    /// Gain d'un son de la catégorie `c` : le général fois le sien.
    pub fn gain(&self, c: Canal) -> f32 {
        let canal = match c {
            Canal::Effets => self.effets,
            Canal::Ambiance => self.ambiance,
            Canal::Interface => self.interface,
            Canal::Alertes => self.alertes,
        };
        f32::from(self.general) / 100.0 * f32::from(canal) / 100.0
    }

    /// Fichier de préférences (`sons`) : `cle = valeur`, une ligne par curseur.
    pub fn ecrire(&self) -> String {
        format!(
            "general = {}\neffets = {}\nambiance = {}\ninterface = {}\nalertes = {}\n",
            self.general, self.effets, self.ambiance, self.interface, self.alertes
        )
    }

    /// Lit le fichier : un curseur absent ou illisible garde sa valeur par défaut. Les alertes suivaient l'interface avant
    /// d'avoir le leur : absentes, elles gardent son volume.
    pub fn lire(texte: &str) -> Volumes {
        let mut v = Volumes::default();
        let mut alertes = None;
        for ligne in texte.lines() {
            let Some((cle, x)) = ligne.split_once('=') else { continue };
            let Ok(x) = x.trim().parse::<u8>() else { continue };
            match cle.trim() {
                "general" => v.general = x,
                "effets" => v.effets = x,
                "ambiance" => v.ambiance = x,
                "interface" => v.interface = x,
                "alertes" => alertes = Some(x),
                _ => {}
            }
        }
        v.alertes = alertes.unwrap_or(v.interface);
        v.borne()
    }
}

/// Distances de rendu en cours, lues par le relief, le bâti et les arbres à chaque image.
static RELIEF_M: AtomicU32 = AtomicU32::new(0);
/// Un si le relief lointain est coupé.
static SANS_LOINTAIN: AtomicU32 = AtomicU32::new(0);
/// Finesse du relief plus un ; 0 : pas encore publiée.
static FINESSE: AtomicU32 = AtomicU32::new(0);
/// Les matières se lisent dans leurs textures : figé au lancement, les pipelines déjà préparés ne changent plus.
static MATIERES: OnceLock<bool> = OnceLock::new();
static ARBRES_M: AtomicU32 = AtomicU32::new(0);
static BATIMENTS: AtomicU32 = AtomicU32::new(0);
/// Réglage du détail plus un ; 0 : pas encore publié.
static DETAIL: AtomicU32 = AtomicU32::new(0);
/// Détail des modèles plus un ; 0 : pas encore publié.
static MODELES: AtomicU32 = AtomicU32::new(0);
/// Niveaux de mipmaps retirés aux textures des modèles.
static REDUCTION: AtomicU32 = AtomicU32::new(0);

/// Publie les distances de rendu des réglages.
pub fn publier(g: &Graphismes) {
    RELIEF_M.store((g.relief * 1000.0).to_bits(), Ordering::Relaxed);
    FINESSE.store(u32::from(g.finesse) + 1, Ordering::Relaxed);
    MATIERES.get_or_init(|| g.matieres);
    SANS_LOINTAIN.store(u32::from(!g.lointain), Ordering::Relaxed);
    ARBRES_M.store((g.arbres * 1000.0).to_bits(), Ordering::Relaxed);
    BATIMENTS.store(u32::from(g.batiments), Ordering::Relaxed);
    DETAIL.store(u32::from(g.detail) + 1, Ordering::Relaxed);
    MODELES.store(u32::from(g.modeles) + 1, Ordering::Relaxed);
    REDUCTION.store(2 - u32::from(g.textures.min(2)), Ordering::Relaxed);
}

/// Lit une distance publiée, sinon celle des réglages par défaut.
fn lue(a: &AtomicU32, defaut: f32) -> f32 {
    match a.load(Ordering::Relaxed) {
        0 => defaut,
        b => f32::from_bits(b),
    }
}

/// Distance du relief maillé (m).
pub fn relief_m() -> f32 {
    lue(&RELIEF_M, Graphismes::default().relief * 1000.0)
}

/// Finesse du relief maillé (0 à 2).
pub fn finesse_relief() -> u8 {
    match FINESSE.load(Ordering::Relaxed) {
        0 => Graphismes::default().finesse,
        n => (n - 1).min(2) as u8,
    }
}

/// Chaque surface a-t-elle une seule teinte, sans texture, sous une lumière simple ?
pub fn surfaces_unies() -> bool {
    MATIERES.get().is_some_and(|m| !m)
}

/// Le relief va-t-il jusqu'à l'horizon ?
pub fn lointain() -> bool {
    SANS_LOINTAIN.load(Ordering::Relaxed) == 0
}

/// Distance des arbres (m).
pub fn arbres_m() -> f32 {
    lue(&ARBRES_M, Graphismes::default().arbres * 1000.0)
}

/// Dernier niveau de relief qui porte des bâtiments (1 à 3).
pub fn niveau_batiments() -> u8 {
    match BATIMENTS.load(Ordering::Relaxed) {
        0 => Graphismes::default().batiments,
        n => n.clamp(1, 3) as u8,
    }
}

/// Bâtiments proches en détail : part de leur portée, triangles au plus.
pub fn detail_batiments() -> (f32, usize) {
    let n = DETAIL.load(Ordering::Relaxed).checked_sub(1).unwrap_or(u32::from(Graphismes::default().detail));
    DETAILS[n.min(3) as usize]
}

/// Compile les shaders d'un matériau pour des surfaces unies, si le joueur en veut.
pub(crate) fn unir(d: &mut RenderPipelineDescriptor) {
    if surfaces_unies()
        && let Some(f) = d.fragment.as_mut()
    {
        f.shader_defs.push("UNIES".into());
    }
}

/// Part de sa distance ordinaire où un modèle quitte son maillage de près.
pub fn part_des_modeles() -> f32 {
    let n = MODELES.load(Ordering::Relaxed).checked_sub(1).unwrap_or(u32::from(Graphismes::default().modeles));
    [0.0, 0.4, 1.0][n.min(2) as usize]
}

/// Niveaux de mipmaps à retirer du haut d'une texture de modèle : 0 (entière) à 2 (le quart de la résolution).
pub fn reduction_textures() -> u32 {
    REDUCTION.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touches_par_defaut_sans_conflit() {
        let t = Touches::default();
        let mut vues = std::collections::BTreeSet::new();
        for a in Action::TOUTES {
            for k in t.de(a).into_iter().flatten() {
                assert!(attribuable(k), "{a:?}");
                assert!(vues.insert(k), "{k:?} donnée deux fois");
            }
        }
        assert_eq!(t.de(Action::CameraAvant), [Some(KeyCode::ArrowUp), Some(KeyCode::KeyW)]);
        assert_eq!(t.texte(Action::Tenir), "T");
    }

    #[test]
    fn donner_retire_la_touche_ailleurs() {
        let mut t = Touches::default();
        assert_eq!(t.donner(Action::Tenir, 0, KeyCode::KeyB), Some(Action::Debarquer));
        assert_eq!(t.de(Action::Tenir), [Some(KeyCode::KeyB), None]);
        assert_eq!(t.de(Action::Debarquer), [None, None]);
        assert_eq!(t.texte(Action::Debarquer), "aucune");
        // Dans la même action, d'une case à l'autre : pas de conflit à signaler.
        assert_eq!(t.donner(Action::CameraAvant, 0, KeyCode::KeyW), None);
        assert_eq!(t.de(Action::CameraAvant), [Some(KeyCode::KeyW), None]);
        // Échap et les touches de modification ne se donnent pas.
        assert_eq!(t.donner(Action::Cinema, 0, KeyCode::Escape), None);
        assert_eq!(t.donner(Action::Cinema, 0, KeyCode::ShiftLeft), None);
        assert_eq!(t.de(Action::Cinema), [Some(KeyCode::KeyH), None]);
    }

    #[test]
    fn touches_aller_retour() {
        let mut t = Touches::default();
        t.donner(Action::Cinema, 1, KeyCode::F9);
        t.effacer(Action::Territoire6, 0);
        assert!(t.apprendre(KeyCode::KeyW, "z"));
        assert!(!t.apprendre(KeyCode::KeyW, "Z"));
        assert!(!t.apprendre(KeyCode::KeyQ, "\u{7}"));
        assert!(!t.apprendre(KeyCode::Digit1, "&"));
        assert_eq!(t.etiquette(KeyCode::Digit1), "1");
        let lu = Touches::lire(&t.ecrire());
        assert_eq!(lu, t);
        assert_eq!(lu.texte(Action::CameraAvant), "Fl. haut ou Z");
    }

    /// Un fichier du premier format, où chaque action a sa ligne : `changees` à la place des touches d'alors.
    fn premier_format(changees: &str) -> String {
        let mut t = Touches::default();
        for (a, k) in ANCIENNES {
            t.liaisons[a.rang()] = [Some(k), None];
        }
        let ligne = |a: Action| {
            let codes: Vec<_> = t.de(a).into_iter().flatten().filter_map(code).collect();
            format!("{} = {}\n", a.id(), codes.join(" "))
        };
        // Venues après lui, il ne les a pas.
        let recentes = [Action::Territoires, Action::Production, Action::Tutoriels, Action::Monter, Action::Decharger];
        let garde = |a: &Action| !recentes.contains(a) && !changees.lines().any(|l| l.starts_with(a.id()));
        Action::TOUTES.into_iter().filter(garde).map(ligne).chain([changees.to_owned()]).collect()
    }

    #[test]
    fn les_touches_laissees_par_defaut_suivent_les_nouvelles() {
        // Rien de réattribué, un nom appris : tout est aux nouvelles touches.
        let t = Touches::lire(&premier_format("@KeyW = Z\n"));
        assert_eq!(t.de(Action::Dissuasion), [Some(KeyCode::F4), None]);
        assert_eq!(t.de(Action::JournalAlertes), [Some(KeyCode::F5), None]);
        assert_eq!(t.de(Action::Territoires), [Some(KeyCode::F10), None]);
        assert_eq!(t.etiquette(KeyCode::KeyW), "Z");
        assert_eq!(t, Touches::lire(&t.ecrire()));
        assert_eq!(t.ecrire(), "format = 2\n@KeyW = Z\n");
        // Le journal déplacé : la dissuasion prend sa nouvelle touche, le journal garde la sienne.
        let t = Touches::lire(&premier_format("journal-alertes = KeyO\n"));
        assert_eq!(t.de(Action::Dissuasion), [Some(KeyCode::F4), None]);
        assert_eq!(t.de(Action::JournalAlertes), [Some(KeyCode::KeyO), None]);
        assert_eq!(t.de(Action::Decharger), [None, None], "un ordre nouveau ne prend pas la touche du joueur");
        // Une touche de plus au journal, F10 au mode cinéma : personne ne perd ce qu'il avait.
        let t = Touches::lire(&premier_format("journal-alertes = F4 KeyO\ncinema = F10\n"));
        assert_eq!(t.de(Action::Dissuasion), [Some(KeyCode::F5), None]);
        assert_eq!(t.de(Action::JournalAlertes), [Some(KeyCode::F4), Some(KeyCode::KeyO)]);
        assert_eq!((t.de(Action::Cinema), t.de(Action::Territoires)), ([Some(KeyCode::F10), None], [None, None]));
        // Le nouveau format dit ce que le joueur veut, même si c'est l'ancienne touche.
        let mut voulu = Touches::default();
        voulu.donner(Action::Dissuasion, 0, KeyCode::F5);
        voulu.donner(Action::JournalAlertes, 0, KeyCode::F4);
        assert_eq!(Touches::lire(&voulu.ecrire()), voulu);
    }

    #[test]
    fn lire_resiste_aux_fichiers_abimes() {
        // Actions inconnues, touches inconnues, touche donnée deux fois, ligne vide.
        let t = Touches::lire("inconnue = KeyA\ntenir = KeyQ Bidule\ncinema = KeyQ\nfrapper =\n\nsans egal\n");
        assert_eq!(t.de(Action::Tenir), [Some(KeyCode::KeyQ), None]);
        assert_eq!(t.de(Action::Cinema), [None, None]);
        assert_eq!(t.de(Action::Frapper), [None, None]);
        // Une action absente du fichier garde ses touches, sauf celles prises.
        assert_eq!(t.de(Action::Patrouiller), [Some(KeyCode::KeyP), None]);
        let t = Touches::lire("cinema = KeyT");
        assert_eq!(t.de(Action::Cinema), [Some(KeyCode::KeyT), None]);
        assert_eq!(t.de(Action::Tenir), [None, None]);
        assert_eq!(Touches::lire(""), Touches::default());
        // L'ancienne action « son » (M, coupure du son, retirée) : ignorée, M reste au menu Production.
        let t = Touches::lire("son = KeyM\ntenir = KeyT\n");
        let a_m = |a: &Action| t.de(*a).contains(&Some(KeyCode::KeyM));
        assert_eq!(Action::TOUTES.into_iter().filter(a_m).collect::<Vec<_>>(), [Action::Production]);
        assert_eq!(t.de(Action::Tenir), [Some(KeyCode::KeyT), None]);
        assert_eq!(Touches::lire("son = KeyT"), Touches::default());
    }

    #[test]
    fn par_defaut_garde_les_noms_appris() {
        let mut t = Touches::default();
        t.apprendre(KeyCode::KeyA, "q");
        t.donner(Action::Tenir, 0, KeyCode::KeyY);
        t.par_defaut();
        assert_eq!(t.de(Action::Tenir), [Some(KeyCode::KeyT), None]);
        assert_eq!(t.etiquette(KeyCode::KeyA), "Q");
    }

    #[test]
    fn bloque_n_agit_plus() {
        let mut clavier = ButtonInput::<KeyCode>::default();
        clavier.press(KeyCode::KeyT);
        let mut t = Touches::default();
        assert!(t.juste(Action::Tenir, &clavier) && t.tenue(Action::Tenir, &clavier));
        t.bloque = true;
        assert!(!t.juste(Action::Tenir, &clavier) && !t.tenue(Action::Tenir, &clavier));
    }

    #[test]
    fn graphismes_aller_retour_et_bornes() {
        let mut effets = Effets::default();
        effets.mettre(Effet::Occlusion, false);
        let g = Graphismes {
            echelle: 50,
            matieres: false,
            pixel: false,
            taille_pixel: 3,
            nuages: false,
            fumees: false,
            nuit: 75,
            ombres: true,
            carte_ombres: 2048,
            cascades: 2,
            relief: 9.5,
            finesse: 1,
            lointain: false,
            batiments: 2,
            detail: 3,
            arbres: 3.0,
            mobilier: 0,
            modeles: 1,
            textures: 1,
            vsync: false,
            plein_ecran: true,
            effets,
        };
        assert_eq!(Graphismes::lire(&g.ecrire()), g);
        assert_eq!(Graphismes::lire(""), Graphismes::default());
        let b = Graphismes::lire(
            "echelle = 3\nfinesse-relief = 7\nrelief = 99\narbres = -3\ncascades = 9\ncarte-ombres = 3000\nbatiments = 0\ndetail-batiments = 9\nmobilier = 7\ndetail-modeles = 8\ntextures = 5\npixel = peut-etre\ntaille-pixel = 12",
        );
        assert_eq!((b.relief, b.arbres, b.cascades, b.carte_ombres, b.batiments), (16.0, 1.0, 4, 2048, 1));
        assert_eq!((b.echelle, b.finesse, b.matieres), (25, 2, true));
        assert_eq!([0, 60, 100, 200].map(|echelle| Graphismes { echelle, ..g }.borne().echelle), [25, 75, 100, 100]);
        // Une passe qui relit toute l'image la veut entière.
        let mut seule = g;
        Effet::TOUS.into_iter().for_each(|e| seule.effets.mettre(e, false));
        assert_eq!(seule.echelle_du_monde(), 50);
        assert_eq!(Graphismes { nuages: true, ..seule }.echelle_du_monde(), 100);
        seule.effets.mettre(Effet::Bloom, true);
        assert_eq!(seule.echelle_du_monde(), 100);
        let nuit = |v| Graphismes { nuit: v, ..g }.borne().clarte_de_nuit();
        assert_eq!([0, 50, 100, 130].map(nuit), [1.0, 2.0, 3.0, 3.0]);
        // Une taille qui n'est plus au choix revient à celle par défaut.
        assert_eq!(Graphismes::lire("carte-ombres = 8192").carte_ombres, 2048);
        assert_eq!((b.pixel, b.taille_pixel), (true, TAILLE_PIXEL));
        assert_eq!(Graphismes { relief: 12.26, ..g }.borne().relief, 12.5);
        assert_eq!((b.detail, b.detail_m(), Graphismes::default().detail_m()), (3, 500, 300));
        assert_eq!((b.mobilier, b.mobilier_m(), g.mobilier_m()), (3, 600, 0));
        assert_eq!((b.modeles, Graphismes::lire("detail-modeles = 0").modeles), (2, 0));
        assert_eq!((b.textures, Graphismes::default().textures), (2, 2));
        assert_eq!(g.batiments_km(), 7.0);
        assert_eq!(Graphismes { batiments: 3, ..g }.batiments_km(), 9.5);
        assert_eq!(Graphismes { relief: 3.0, ..g }.batiments_km(), 3.0, "pas au-delà du relief");
    }

    #[test]
    fn volumes_aller_retour_et_gains() {
        let v = Volumes { general: 50, effets: 30, ambiance: 0, interface: 100, alertes: 20 };
        assert_eq!(Volumes::lire(&v.ecrire()), v);
        assert_eq!(Volumes::lire(""), Volumes::default());
        let b = Volumes::lire("general = 255\neffets = 44\nambiance = -3\ninterface = 6");
        assert_eq!((b.general, b.effets, b.ambiance, b.interface, b.alertes), (100, 40, 100, 10, 10));
        assert!((v.gain(Canal::Alertes) - 0.1).abs() < 1e-6 && (v.gain(Canal::Interface) - 0.5).abs() < 1e-6);
        assert!((v.gain(Canal::Effets) - 0.15).abs() < 1e-6);
        assert_eq!(v.gain(Canal::Ambiance), 0.0);
        assert_eq!(Volumes { general: 0, ..v }.gain(Canal::Interface), 0.0, "le général à zéro coupe tout");
    }
}
