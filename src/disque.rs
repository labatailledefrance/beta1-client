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

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::log::{info, warn};

use crate::cache::{self, Entree};
use crate::dossiers;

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

/// Dossier du serveur de ce processus, s'il est choisi.
fn courant() -> Option<&'static Path> {
    DOSSIER.get().map(PathBuf::as_path)
}

fn chemin(dossier: &Path, e: &Entree) -> PathBuf {
    // Noms produits par `cache` (sans `/` ni `..`) : restent sous le dossier du serveur.
    dossier.join(&e.dossier).join(&e.nom)
}

/// Choisit le dossier du serveur de ce processus (`nom` : [`crate::lancement::dossier_cache`]).
pub fn choisir(nom: &str, adresse: &str, scenario: &str) {
    let Some(r) = racine() else { return };
    let d = r.join(nom);
    if preparer(&d, adresse, scenario).is_err() {
        HORS_SERVICE.store(true, Ordering::Relaxed);
        warn!("cache : {} inscriptible, plus d'écriture", d.display());
    }
    info!("cache du serveur : {}", d.display());
    let _ = DOSSIER.set(d);
}

/// Crée le dossier `d` d'un serveur et son `serveur.txt`.
fn preparer(d: &Path, adresse: &str, scenario: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(d)?;
    std::fs::write(d.join(SERVEUR), format!("{adresse}\n{scenario}\n"))
}

/// Serveur d'un dossier du cache (adresse, scénario), lu dans son `serveur.txt`.
fn serveur_de(d: &Path) -> Option<(String, String)> {
    let t = std::fs::read_to_string(d.join(SERVEUR)).ok()?;
    let mut l = t.lines();
    Some((l.next()?.to_owned(), l.next().unwrap_or_default().to_owned()))
}

/// Un dossier du cache : chemin, nom, serveur (adresse, scénario) s'il est connu.
type Dossier = (PathBuf, String, Option<(String, String)>);

/// Dossiers de `racine`, hors `courant` ; un lien symbolique n'en est pas un (jamais suivi).
fn autres(racine: &Path, courant: Option<&Path>) -> Vec<Dossier> {
    let Ok(lecture) = std::fs::read_dir(racine) else { return Vec::new() };
    lecture
        .flatten()
        .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()))
        .map(|d| (d.path(), d.file_name().to_string_lossy().into_owned()))
        .filter(|(p, _)| courant != Some(p.as_path()))
        .map(|(p, n)| {
            let s = serveur_de(&p);
            (p, n, s)
        })
        .collect()
}

/// Retire les dossiers d'un serveur supprimé de la liste.
pub fn oublier(adresse: &str) {
    if let Some(r) = racine() {
        oublier_dans(r, courant(), adresse);
    }
}

fn oublier_dans(racine: &Path, courant: Option<&Path>, adresse: &str) {
    for (p, nom, s) in autres(racine, courant) {
        if s.is_some_and(|(a, _)| a == adresse) && std::fs::remove_dir_all(&p).is_ok() {
            info!("cache : {nom} supprimé (serveur retiré de la liste)");
        }
    }
}

/// Vide le cache (bouton des options) : tous les dossiers, sauf celui de ce processus ;
/// rend les octets libérés.
pub fn vider() -> u64 {
    racine().map_or(0, |r| vider_dans(r, courant()))
}

fn vider_dans(racine: &Path, courant: Option<&Path>) -> u64 {
    let mut libere = 0;
    for (p, nom, _) in autres(racine, courant) {
        let taille = taille(&p);
        if std::fs::remove_dir_all(&p).is_ok() {
            libere += taille;
            info!("cache : {nom} supprimé");
        }
    }
    libere
}

/// Octets d'un dossier, sous-dossiers compris (sans suivre les liens symboliques).
fn taille(d: &Path) -> u64 {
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
    lire_dans(courant()?, e)
}

fn lire_dans(dossier: &Path, e: &Entree) -> Option<Vec<u8>> {
    let p = chemin(dossier, e);
    let brut = std::fs::read(&p).ok()?;
    let v = cache::deballer(brut);
    if v.is_none() {
        warn!("cache : entrée abîmée, retéléchargée");
        let _ = std::fs::remove_file(&p);
    }
    v
}

/// L'entrée est là, sans la lire (abîmée, elle se retéléchargera à la lecture).
pub fn presente(e: &Entree) -> bool {
    courant().is_some_and(|d| chemin(d, e).is_file())
}

/// Le cache n'accepte plus d'écriture : disque plein, dossier protégé, ou aucun dossier.
pub fn hors_service() -> bool {
    HORS_SERVICE.load(Ordering::Relaxed) || courant().is_none()
}

/// Écrit une entrée (fichier temporaire puis renommage : une entrée visible est entière).
pub fn ecrire(e: Entree, octets: &[u8]) {
    if HORS_SERVICE.load(Ordering::Relaxed) {
        return;
    }
    let Some(d) = courant() else { return };
    if let Err(err) = ecrire_dans(d, &e, octets)
        && !HORS_SERVICE.swap(true, Ordering::Relaxed)
    {
        warn!("cache : {err}, plus d'écriture");
    }
}

fn ecrire_dans(dossier: &Path, e: &Entree, octets: &[u8]) -> std::io::Result<()> {
    let p = chemin(dossier, e);
    std::fs::create_dir_all(p.parent().ok_or(std::io::ErrorKind::NotFound)?)?;
    let tmp = p.with_extension(format!("partiel-{:?}", std::thread::current().id()).replace(['(', ')'], ""));
    std::fs::write(&tmp, cache::emballer(octets))?;
    std::fs::rename(&tmp, &p)
}

/// Ménage : dans le dossier de ce serveur, les publications qui ne sont plus courantes ;
/// les anciens dossiers du même serveur et du même scénario ; ceux d'avant le cache par
/// serveur (`tiles-…`, `assets-…` à la racine).
pub fn nettoyer(garder: [String; 2], adresse: &str, scenario: &str) {
    if let Some(r) = racine() {
        nettoyer_dans(r, courant(), &garder, adresse, scenario);
    }
}

fn nettoyer_dans(racine: &Path, courant: Option<&Path>, garder: &[String; 2], adresse: &str, scenario: &str) {
    if let Some(d) = courant
        && let Ok(lecture) = std::fs::read_dir(d)
    {
        for e in lecture.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
            let nom = e.file_name().to_string_lossy().into_owned();
            if !garder.contains(&nom) && std::fs::remove_dir_all(e.path()).is_ok() {
                info!("cache : {nom} supprimé (publication ancienne)");
            }
        }
    }
    for (p, nom, s) in autres(racine, courant) {
        let ancien_du_serveur = s.is_some_and(|(a, sc)| a == adresse && sc == scenario);
        let d_avant = nom.starts_with("tiles-") || nom.starts_with("assets-");
        if (ancien_du_serveur || d_avant) && std::fs::remove_dir_all(&p).is_ok() {
            info!("cache : {nom} supprimé (ancien)");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dossier vide d'un essai, propre à ce processus.
    fn essai(nom: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lbdf-disque-{}-{nom}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Un dossier de serveur sous `racine`, avec un fichier de `octets` octets.
    fn serveur(racine: &Path, nom: &str, adresse: &str, scenario: &str, octets: usize) -> PathBuf {
        let d = racine.join(nom);
        preparer(&d, adresse, scenario).unwrap();
        std::fs::create_dir_all(d.join("tiles-a")).unwrap();
        std::fs::write(d.join("tiles-a/x"), vec![0; octets]).unwrap();
        d
    }

    #[test]
    fn ecrire_puis_lire_et_entree_abimee() {
        let d = essai("entrees");
        let e = cache::fichier("/tiles/abc/index.bin").unwrap();
        assert_eq!(lire_dans(&d, &e), None, "absente");
        ecrire_dans(&d, &e, b"index").unwrap();
        assert_eq!(lire_dans(&d, &e).as_deref(), Some(&b"index"[..]));
        let fichiers: Vec<_> =
            std::fs::read_dir(d.join("tiles-abc")).unwrap().flatten().map(|f| f.file_name()).collect();
        assert_eq!(fichiers, vec![std::ffi::OsString::from(&e.nom)], "rien de partiel ne reste");
        // Abîmée (un octet changé) : ignorée et supprimée, pour être retéléchargée.
        let p = chemin(&d, &e);
        let mut brut = std::fs::read(&p).unwrap();
        brut[0] ^= 1;
        std::fs::write(&p, brut).unwrap();
        assert_eq!(lire_dans(&d, &e), None);
        assert!(!p.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn vider_garde_le_dossier_courant() {
        let r = essai("vider");
        let courant = serveur(&r, "srv-officiel-1", "https://srv.labatailledefrance.fr", "officiel", 10);
        serveur(&r, "autre-officiel-1", "https://autre.fr", "officiel", 100);
        serveur(&r, "srv-roscanvel-1", "https://srv.labatailledefrance.fr", "roscanvel", 1000);
        std::fs::write(r.join("note.txt"), b"pas un dossier").unwrap();
        let entete = |d: &str| std::fs::metadata(r.join(d).join(SERVEUR)).unwrap().len();
        let attendu = 100 + entete("autre-officiel-1") + 1000 + entete("srv-roscanvel-1");
        assert_eq!(vider_dans(&r, Some(&courant)), attendu);
        let restes: Vec<_> = std::fs::read_dir(&r).unwrap().flatten().map(|f| f.file_name()).collect();
        assert_eq!(restes.len(), 2, "{restes:?}");
        assert!(courant.join("tiles-a/x").exists() && r.join("note.txt").exists());
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn oublier_ne_retire_que_ce_serveur() {
        let r = essai("oublier");
        let courant = serveur(&r, "x-officiel-2", "https://x.fr", "officiel", 1);
        serveur(&r, "x-officiel-1", "https://x.fr", "officiel", 1);
        serveur(&r, "x-vitrine-1", "https://x.fr", "vitrine", 1);
        serveur(&r, "x.fr.evil-officiel-1", "https://x.fr.evil", "officiel", 1);
        std::fs::create_dir_all(r.join("inconnu")).unwrap();
        oublier_dans(&r, Some(&courant), "https://x.fr");
        let mut restes: Vec<_> =
            std::fs::read_dir(&r).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
        restes.sort();
        assert_eq!(restes, ["inconnu", "x-officiel-2", "x.fr.evil-officiel-1"]);
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn nettoyer_les_publications_et_dossiers_anciens() {
        let r = essai("nettoyer");
        let (adresse, scenario) = ("https://srv.labatailledefrance.fr", "officiel");
        let courant = serveur(&r, "srv-officiel-neuf", adresse, scenario, 1);
        for p in ["tiles-neuf", "assets-neuf", "assets-vieux"] {
            std::fs::create_dir_all(courant.join(p)).unwrap();
        }
        serveur(&r, "srv-officiel-vieux", adresse, scenario, 1);
        serveur(&r, "srv-vitrine-1", adresse, "vitrine", 1);
        serveur(&r, "autre-officiel-1", "https://autre.fr", scenario, 1);
        for d in ["tiles-1e15", "assets-e619", "inconnu"] {
            std::fs::create_dir_all(r.join(d)).unwrap();
        }
        nettoyer_dans(&r, Some(&courant), &cache::a_garder("neuf", "neuf"), adresse, scenario);
        let liste = |d: &Path| {
            let mut v: Vec<_> =
                std::fs::read_dir(d).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        };
        assert_eq!(liste(&courant), ["assets-neuf", SERVEUR, "tiles-neuf"]);
        assert_eq!(liste(&r), ["autre-officiel-1", "inconnu", "srv-officiel-neuf", "srv-vitrine-1"]);
        std::fs::remove_dir_all(&r).unwrap();
    }

    /// Un lien symbolique dans le cache n'est jamais suivi : ce vers quoi il pointe reste.
    #[cfg(unix)]
    #[test]
    fn liens_symboliques_jamais_suivis() {
        let r = essai("liens");
        let dehors = essai("liens-dehors");
        std::fs::write(dehors.join("precieux"), b"x").unwrap();
        std::os::unix::fs::symlink(&dehors, r.join("lien")).unwrap();
        let d = serveur(&r, "srv-officiel-1", "https://srv.labatailledefrance.fr", "officiel", 1);
        std::os::unix::fs::symlink(&dehors, d.join("tiles-a/lien")).unwrap();
        vider_dans(&r, None);
        assert!(dehors.join("precieux").exists());
        assert!(!d.exists());
        std::fs::remove_dir_all(&r).unwrap();
        std::fs::remove_dir_all(&dehors).unwrap();
    }
}
