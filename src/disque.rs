//! Cache sur disque des fichiers immuables, permanent : `cache/` à côté de
//! l'exécutable (sinon, et toujours sous macOS, dans le dossier de cache de
//! l'utilisateur, voir [`crate::dossiers`]). Clés, intégrité et ménage dans
//! [`crate::cache`]. Au mieux : une erreur d'écriture coupe le cache, le
//! client lit le réseau comme avant.
//!
//! Un dossier par serveur (H-06, 2026-12-12), `<hôte>[_port]-<scénario>-<publication des
//! tiles>` ([`crate::lancement::dossier_cache`]), choisi une fois la publication et le
//! scénario connus ; rien n'est lu ni écrit avant. Chaque dossier porte `serveur.txt`
//! (adresse, scénario) : le ménage reconnaît les siens sans dépendre du nom, où un hôte
//! peut contenir des `-`.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use bevy::log::{info, warn};

use crate::cache::{self, Entree};
use crate::dossiers;

static LUS: AtomicU64 = AtomicU64::new(0);
static ECRITS: AtomicU64 = AtomicU64::new(0);
static HORS_SERVICE: AtomicBool = AtomicBool::new(false);

/// Fichier qui dit à quel serveur est un dossier : adresse, puis scénario, une ligne chacun.
const SERVEUR: &str = "serveur.txt";

/// Dossier du serveur de ce processus, une fois choisi ([`choisir`]).
static DOSSIER: OnceLock<PathBuf> = OnceLock::new();

/// Dossier du cache : `cache/` à côté de l'exécutable (le jeu se déplace avec
/// ses données) ; s'il n'est pas inscriptible (installation système), et
/// toujours sous macOS (application scellée), `cache/` dans le dossier de cache
/// de l'utilisateur ([`dossiers::cache`]).
fn racine() -> Option<&'static PathBuf> {
    static R: OnceLock<Option<PathBuf>> = OnceLock::new();
    R.get_or_init(|| {
        let inscriptible = |d: &PathBuf| {
            let essai = d.join(".essai");
            let ok = std::fs::create_dir_all(d).is_ok() && std::fs::write(&essai, b"").is_ok();
            let _ = std::fs::remove_file(&essai);
            ok
        };
        let pres = std::env::current_exe()
            .ok()
            .filter(|_| dossiers::CACHE_PRES_DE_L_EXECUTABLE)
            .and_then(|e| Some(e.parent()?.join(cache::RACINE)));
        if let Some(d) = pres.filter(inscriptible) {
            info!("cache : {}", d.display());
            return Some(d);
        }
        let d = dossiers::cache()?.join(cache::RACINE);
        info!("cache : {}", d.display());
        Some(d)
    })
    .as_ref()
}

fn chemin(e: &Entree) -> Option<PathBuf> {
    // Noms produits par `cache` (sans `/` ni `..`) : restent sous le dossier du serveur.
    Some(DOSSIER.get()?.join(&e.dossier).join(&e.nom))
}

/// Choisit le dossier du serveur de ce processus (`nom` : [`crate::lancement::dossier_cache`]).
pub fn choisir(nom: &str, adresse: &str, scenario: &str) {
    let Some(r) = racine() else { return };
    let d = r.join(nom);
    let ok = std::fs::create_dir_all(&d).is_ok()
        && std::fs::write(d.join(SERVEUR), format!("{adresse}\n{scenario}\n")).is_ok();
    if !ok {
        HORS_SERVICE.store(true, Ordering::Relaxed);
        warn!("cache : {} inscriptible, plus d'écriture", d.display());
    }
    info!("cache du serveur : {}", d.display());
    let _ = DOSSIER.set(d);
}

/// Serveur d'un dossier du cache (adresse, scénario), lu dans son `serveur.txt`.
fn serveur_de(d: &std::path::Path) -> Option<(String, String)> {
    let t = std::fs::read_to_string(d.join(SERVEUR)).ok()?;
    let mut l = t.lines();
    Some((l.next()?.to_owned(), l.next().unwrap_or_default().to_owned()))
}

/// Un dossier du cache : chemin, nom, serveur (adresse, scénario) s'il est connu.
type Dossier = (PathBuf, String, Option<(String, String)>);

/// Dossiers du cache, hors celui de ce processus.
fn autres() -> Vec<Dossier> {
    let Some(r) = racine() else { return Vec::new() };
    let Ok(lecture) = std::fs::read_dir(r) else { return Vec::new() };
    lecture
        .flatten()
        .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()))
        .map(|d| (d.path(), d.file_name().to_string_lossy().into_owned()))
        .filter(|(p, _)| DOSSIER.get() != Some(p))
        .map(|(p, n)| {
            let s = serveur_de(&p);
            (p, n, s)
        })
        .collect()
}

/// Retire les dossiers d'un serveur supprimé de la liste.
pub fn oublier(adresse: &str) {
    for (p, nom, s) in autres() {
        if s.is_some_and(|(a, _)| a == adresse) && std::fs::remove_dir_all(&p).is_ok() {
            info!("cache : {nom} supprimé (serveur retiré de la liste)");
        }
    }
}

/// Vide le cache (bouton des options) : tous les dossiers, sauf celui de ce processus ;
/// rend les octets libérés.
pub fn vider() -> u64 {
    let mut libere = 0;
    for (p, nom, _) in autres() {
        let taille = taille(&p);
        if std::fs::remove_dir_all(&p).is_ok() {
            libere += taille;
            info!("cache : {nom} supprimé");
        }
    }
    libere
}

/// Octets d'un dossier, sous-dossiers compris.
fn taille(d: &std::path::Path) -> u64 {
    std::fs::read_dir(d).map_or(0, |l| {
        l.flatten()
            .map(|e| match e.file_type() {
                Ok(t) if t.is_dir() => taille(&e.path()),
                _ => e.metadata().map_or(0, |m| m.len()),
            })
            .sum()
    })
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

/// Ménage : dans le dossier de ce serveur, les publications qui ne sont plus courantes ;
/// les anciens dossiers du même serveur et du même scénario ; ceux d'avant le cache par
/// serveur (`tiles-…`, `assets-…` à la racine).
pub fn nettoyer(garder: [String; 2], adresse: &str, scenario: &str) {
    if let Some(d) = DOSSIER.get()
        && let Ok(lecture) = std::fs::read_dir(d)
    {
        for e in lecture.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
            let nom = e.file_name().to_string_lossy().into_owned();
            if !garder.contains(&nom) && std::fs::remove_dir_all(e.path()).is_ok() {
                info!("cache : {nom} supprimé (publication ancienne)");
            }
        }
    }
    for (p, nom, s) in autres() {
        let ancien_du_serveur = s.is_some_and(|(a, sc)| a == adresse && sc == scenario);
        let d_avant = nom.starts_with("tiles-") || nom.starts_with("assets-");
        if (ancien_du_serveur || d_avant) && std::fs::remove_dir_all(&p).is_ok() {
            info!("cache : {nom} supprimé (ancien)");
        }
    }
}
