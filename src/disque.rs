//! Cache sur disque des fichiers immuables, permanent : `cache/` à côté de
//! l'exécutable (sinon `$XDG_CACHE_HOME/labatailledefrance/`). Clés, intégrité et ménage dans
//! [`crate::cache`]. Au mieux : une erreur d'écriture coupe le cache, le
//! client lit le réseau comme avant.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use bevy::log::{info, warn};

use crate::cache::{self, Entree};

static LUS: AtomicU64 = AtomicU64::new(0);
static ECRITS: AtomicU64 = AtomicU64::new(0);
static HORS_SERVICE: AtomicBool = AtomicBool::new(false);

/// Dossier du cache : `cache/` à côté de l'exécutable (le jeu se déplace avec
/// ses données) ; s'il n'est pas inscriptible (installation système),
/// `$XDG_CACHE_HOME/labatailledefrance/` (sinon `~/.cache/labatailledefrance/`).
fn racine() -> Option<&'static PathBuf> {
    static R: OnceLock<Option<PathBuf>> = OnceLock::new();
    R.get_or_init(|| {
        let inscriptible = |d: &PathBuf| {
            let essai = d.join(".essai");
            let ok = std::fs::create_dir_all(d).is_ok() && std::fs::write(&essai, b"").is_ok();
            let _ = std::fs::remove_file(&essai);
            ok
        };
        let pres = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join(cache::RACINE)));
        if let Some(d) = pres.filter(inscriptible) {
            info!("cache : {}", d.display());
            return Some(d);
        }
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
        let d = base.join("labatailledefrance").join(cache::RACINE);
        info!("cache : {}", d.display());
        Some(d)
    })
    .as_ref()
}

/// Octets relus depuis le cache et écrits dedans depuis le démarrage.
pub fn bilan() -> (u64, u64) {
    (LUS.load(Ordering::Relaxed), ECRITS.load(Ordering::Relaxed))
}

fn chemin(e: &Entree) -> Option<PathBuf> {
    // Noms produits par `cache` (sans `/` ni `..`) : restent sous la racine.
    Some(racine()?.join(&e.dossier).join(&e.nom))
}

/// Lit une entrée ; `None` si elle manque ou est abîmée (alors supprimée).
pub fn lire(e: &Entree) -> Option<Vec<u8>> {
    let p = chemin(e)?;
    let brut = std::fs::read(&p).ok()?;
    match cache::deballer(brut) {
        Some(v) => {
            LUS.fetch_add(v.len() as u64, Ordering::Relaxed);
            Some(v)
        }
        None => {
            warn!("cache : entrée abîmée, retéléchargée");
            let _ = std::fs::remove_file(&p);
            None
        }
    }
}

/// Écrit une entrée (fichier temporaire puis renommage : une entrée visible est entière).
pub fn ecrire(e: Entree, octets: &[u8]) {
    if HORS_SERVICE.load(Ordering::Relaxed) {
        return;
    }
    let Some(p) = chemin(&e) else { return };
    let contenu = cache::emballer(octets);
    let r = (|| {
        std::fs::create_dir_all(p.parent().ok_or(std::io::ErrorKind::NotFound)?)?;
        let tmp = p.with_extension(format!("partiel-{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        std::fs::write(&tmp, &contenu)?;
        std::fs::rename(&tmp, &p)
    })();
    match r {
        Ok(()) => {
            ECRITS.fetch_add(contenu.len() as u64, Ordering::Relaxed);
        }
        Err(err) => {
            if !HORS_SERVICE.swap(true, Ordering::Relaxed) {
                warn!("cache : {err}, plus d'écriture");
            }
        }
    }
}

/// Supprime les dossiers des publications qui ne sont plus courantes.
pub fn nettoyer(garder: [String; 2]) {
    let Some(r) = racine() else { return };
    let Ok(lecture) = std::fs::read_dir(r) else { return };
    for d in lecture.flatten() {
        let nom = d.file_name().to_string_lossy().into_owned();
        if !garder.contains(&nom) && std::fs::remove_dir_all(d.path()).is_ok() {
            info!("cache : {nom} supprimé (publication ancienne)");
        }
    }
}
