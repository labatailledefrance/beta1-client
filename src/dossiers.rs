//! Dossiers de l'utilisateur où le client écrit, selon le système (F-04) : le
//! cache (repli de `cache/` à côté de l'exécutable, seul cache sous macOS) et
//! les préférences. Sous macOS, rien à côté de l'exécutable : l'application
//! (`.app`) est scellée par sa signature, et lancée depuis une copie en lecture
//! seule tant qu'elle n'a pas été déplacée.

use std::path::PathBuf;

/// Dossier du jeu dans ceux de l'utilisateur.
const JEU: &str = "labatailledefrance";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Systeme {
    Windows,
    MacOs,
    /// Linux et les autres Unix : XDG.
    Xdg,
}

const ICI: Systeme = if cfg!(windows) {
    Systeme::Windows
} else if cfg!(target_os = "macos") {
    Systeme::MacOs
} else {
    Systeme::Xdg
};

/// Le cache s'écrit-il à côté de l'exécutable sur ce système ?
pub const CACHE_PRES_DE_L_EXECUTABLE: bool = !matches!(ICI, Systeme::MacOs);

fn variable(nom: &str) -> Option<PathBuf> {
    std::env::var_os(nom).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Dossier de cache du jeu : `%LOCALAPPDATA%\labatailledefrance` sous Windows,
/// `~/Library/Caches/labatailledefrance` sous macOS, `$XDG_CACHE_HOME/labatailledefrance`
/// (sinon `~/.cache/labatailledefrance`) ailleurs ; aucun dans les essais.
pub fn cache() -> Option<PathBuf> {
    if cfg!(test) { None } else { cache_de(ICI, variable) }
}

/// Dossier des préférences : `%APPDATA%\labatailledefrance` sous Windows,
/// `~/Library/Application Support/labatailledefrance` sous macOS,
/// `$XDG_CONFIG_HOME/labatailledefrance` (sinon `~/.config/labatailledefrance`) ailleurs ;
/// aucun dans les essais, qui n'ont ni à lire ni à changer les préférences du joueur.
pub fn configuration() -> Option<PathBuf> {
    if cfg!(test) { None } else { configuration_de(ICI, variable) }
}

fn cache_de(s: Systeme, var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let base = match s {
        Systeme::Windows => var("LOCALAPPDATA"),
        Systeme::MacOs => var("HOME").map(|h| h.join("Library").join("Caches")),
        Systeme::Xdg => var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|h| h.join(".cache"))),
    }?;
    Some(base.join(JEU))
}

fn configuration_de(s: Systeme, var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let base = match s {
        Systeme::Windows => var("APPDATA"),
        Systeme::MacOs => var("HOME").map(|h| h.join("Library").join("Application Support")),
        Systeme::Xdg => var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config"))),
    }?;
    Some(base.join(JEU))
}

/// Préférence gardée : fichier `cle` du dossier des préférences ([`configuration`]).
fn fichier_pref(cle: &str) -> Option<std::path::PathBuf> {
    Some(configuration()?.join(cle))
}

/// Préférence `cle`, si elle est gardée.
pub(crate) fn lire_pref(cle: &str) -> Option<String> {
    std::fs::read_to_string(fichier_pref(cle)?).ok()
}

/// Garde la préférence `cle`.
pub(crate) fn ecrire_pref(cle: &str, v: &str) {
    if let Some(f) = fichier_pref(cle) {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(paires: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<PathBuf> {
        move |n| paires.iter().find(|(k, _)| *k == n).map(|(_, v)| PathBuf::from(v))
    }

    #[test]
    fn windows() {
        let e = env(&[("LOCALAPPDATA", "C:/U/a/Local"), ("APPDATA", "C:/U/a/Roaming"), ("HOME", "/h")]);
        assert_eq!(cache_de(Systeme::Windows, &e), Some(PathBuf::from("C:/U/a/Local/labatailledefrance")));
        assert_eq!(configuration_de(Systeme::Windows, &e), Some(PathBuf::from("C:/U/a/Roaming/labatailledefrance")));
        // Sans LOCALAPPDATA, pas de repli sur HOME (absente d'ordinaire sous Windows).
        assert_eq!(cache_de(Systeme::Windows, env(&[("HOME", "/h")])), None);
    }

    #[test]
    fn macos() {
        let e = env(&[("HOME", "/Users/a"), ("XDG_CACHE_HOME", "/x")]);
        assert_eq!(cache_de(Systeme::MacOs, &e), Some(PathBuf::from("/Users/a/Library/Caches/labatailledefrance")));
        assert_eq!(
            configuration_de(Systeme::MacOs, &e),
            Some(PathBuf::from("/Users/a/Library/Application Support/labatailledefrance"))
        );
    }

    #[test]
    fn xdg() {
        let e = env(&[("HOME", "/home/a")]);
        assert_eq!(cache_de(Systeme::Xdg, &e), Some(PathBuf::from("/home/a/.cache/labatailledefrance")));
        assert_eq!(configuration_de(Systeme::Xdg, &e), Some(PathBuf::from("/home/a/.config/labatailledefrance")));
        let e = env(&[("HOME", "/home/a"), ("XDG_CACHE_HOME", "/c"), ("XDG_CONFIG_HOME", "/f")]);
        assert_eq!(cache_de(Systeme::Xdg, &e), Some(PathBuf::from("/c/labatailledefrance")));
        assert_eq!(configuration_de(Systeme::Xdg, &e), Some(PathBuf::from("/f/labatailledefrance")));
        assert_eq!(cache_de(Systeme::Xdg, env(&[])), None);
    }
}
