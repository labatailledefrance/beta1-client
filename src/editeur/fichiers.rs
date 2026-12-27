//! Les fichiers du mod autour du scénario ouvert (F-03) : plans de pose, monuments.

use std::path::{Path, PathBuf};

/// Dossier `genre` du mod où est le scénario (`mods/<mod>/scenarios/`) ; hors d'un mod, celui du scénario.
pub(super) fn dossier(scenario: &Path, genre: &str) -> PathBuf {
    let dossier = scenario.parent().unwrap_or(Path::new(""));
    let du_mod = dossier.parent().filter(|m| m.join("mod.toml").is_file());
    du_mod.map_or_else(|| dossier.to_owned(), |m| m.join(genre))
}

/// Écrit un fichier d'un coup : un fichier voisin, puis un renommage (pas de fichier à moitié écrit).
pub(super) fn ecrire(chemin: &Path, texte: &str) -> std::io::Result<()> {
    let nom = chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = chemin.with_file_name(format!(".{nom}.editeur"));
    std::fs::write(&tmp, texte)?;
    std::fs::rename(&tmp, chemin)
}

/// Écrit un fichier du mod, dans un dossier créé au besoin.
pub(super) fn ecrire_du_mod(chemin: &Path, texte: &str) -> Result<(), String> {
    let dossier = chemin.parent().map_or(Ok(()), std::fs::create_dir_all);
    dossier.and_then(|()| ecrire(chemin, texte)).map_err(|e| format!("Écriture impossible : {e}"))
}
