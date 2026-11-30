//! Accès à l'OPFS du navigateur pour le cache des fichiers immuables (wasm32).
//! Clés, intégrité et ménage en logique pure dans [`crate::cache`].
//!
//! Tout est au mieux : sans OPFS (navigation privée, navigateur ancien),
//! quota plein ou entrée abîmée, le client lit le réseau comme avant. Un
//! cache, pas une source de vérité.

use std::cell::RefCell;
use std::collections::BTreeMap;

use bevy::log::{info, warn};
use js_sys::{ArrayBuffer, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    FileSystemDirectoryHandle, FileSystemFileHandle, FileSystemGetDirectoryOptions, FileSystemGetFileOptions,
};

use crate::cache::{self, Entree};

/// État du cache.
#[derive(Default)]
struct Etat {
    /// OPFS indisponible : plus d'essai.
    hors_service: bool,
    /// Quota atteint : plus d'écriture.
    plein: bool,
    racine: Option<FileSystemDirectoryHandle>,
    dossiers: BTreeMap<String, FileSystemDirectoryHandle>,
    /// Octets relus depuis le cache, écrits dans le cache.
    lus: u64,
    ecrits: u64,
}

thread_local! {
    static ETAT: RefCell<Etat> = RefCell::default();
}

/// Octets relus depuis le cache et écrits dedans depuis le démarrage.
pub fn bilan() -> (u64, u64) {
    ETAT.with_borrow(|e| (e.lus, e.ecrits))
}

async fn attendre(p: js_sys::Promise) -> Result<JsValue, JsValue> {
    JsFuture::from(p).await
}

async fn sous_dossier(parent: &FileSystemDirectoryHandle, nom: &str) -> Option<FileSystemDirectoryHandle> {
    let o = FileSystemGetDirectoryOptions::new();
    o.set_create(true);
    attendre(parent.get_directory_handle_with_options(nom, &o)).await.ok()?.dyn_into().ok()
}

/// Dossier `cache/` de l'OPFS.
async fn racine() -> Option<FileSystemDirectoryHandle> {
    let (hors_service, r) = ETAT.with_borrow(|e| (e.hors_service, e.racine.clone()));
    if hors_service || r.is_some() {
        return r;
    }
    let opfs = async {
        let n = web_sys::window()?.navigator();
        let d: FileSystemDirectoryHandle = attendre(n.storage().get_directory()).await.ok()?.dyn_into().ok()?;
        sous_dossier(&d, cache::RACINE).await
    };
    let r = opfs.await;
    ETAT.with_borrow_mut(|e| match &r {
        Some(d) => e.racine = Some(d.clone()),
        None => {
            if !e.hors_service {
                info!("cache : OPFS indisponible, réseau seul");
            }
            e.hors_service = true;
        }
    });
    r
}

/// Dossier d'une publication.
async fn dossier(nom: &str) -> Option<FileSystemDirectoryHandle> {
    if let Some(d) = ETAT.with_borrow(|e| e.dossiers.get(nom).cloned()) {
        return Some(d);
    }
    let d = sous_dossier(&racine().await?, nom).await?;
    ETAT.with_borrow_mut(|e| e.dossiers.insert(nom.to_owned(), d.clone()));
    Some(d)
}

/// Lit une entrée ; `None` si elle manque ou est abîmée (alors supprimée).
pub async fn lire(e: &Entree) -> Option<Vec<u8>> {
    let d = dossier(&e.dossier).await?;
    let f: FileSystemFileHandle = attendre(d.get_file_handle(&e.nom)).await.ok()?.dyn_into().ok()?;
    let fichier: web_sys::File = attendre(f.get_file()).await.ok()?.dyn_into().ok()?;
    let b: ArrayBuffer = attendre(fichier.array_buffer()).await.ok()?.dyn_into().ok()?;
    match cache::deballer(Uint8Array::new(&b).to_vec()) {
        Some(v) => {
            ETAT.with_borrow_mut(|x| x.lus += v.len() as u64);
            Some(v)
        }
        None => {
            warn!("cache : entrée abîmée, retéléchargée");
            let _ = attendre(d.remove_entry(&e.nom)).await;
            None
        }
    }
}

/// Écrit une entrée, en tâche de fond ; rien si le quota est atteint.
pub fn ecrire(e: Entree, octets: &[u8]) {
    if ETAT.with_borrow(|x| x.plein || x.hors_service) {
        return;
    }
    let contenu = cache::emballer(octets);
    wasm_bindgen_futures::spawn_local(async move {
        let r: Result<(), JsValue> = async {
            let d = dossier(&e.dossier).await.ok_or(JsValue::NULL)?;
            let o = FileSystemGetFileOptions::new();
            o.set_create(true);
            let f: FileSystemFileHandle = attendre(d.get_file_handle_with_options(&e.nom, &o)).await?.dyn_into()?;
            let w: web_sys::FileSystemWritableFileStream = attendre(f.create_writable()).await?.dyn_into()?;
            attendre(w.write_with_u8_array(&contenu)?).await?;
            // Le fichier n'apparaît, entier, qu'à la fermeture.
            attendre(w.close()).await?;
            Ok(())
        }
        .await;
        match r {
            Ok(()) => ETAT.with_borrow_mut(|x| x.ecrits += contenu.len() as u64),
            Err(err) => {
                let quota = js_sys::Reflect::get(&err, &"name".into())
                    .ok()
                    .and_then(|n| n.as_string())
                    .is_some_and(|n| n == "QuotaExceededError");
                if quota && !ETAT.with_borrow(|x| x.plein) {
                    warn!("cache : quota atteint, plus d'écriture");
                    ETAT.with_borrow_mut(|x| x.plein = true);
                }
            }
        }
    });
}

/// Supprime les dossiers des publications qui ne sont plus courantes.
pub fn nettoyer(garder: [String; 2]) {
    wasm_bindgen_futures::spawn_local(async move {
        let Some(r) = racine().await else { return };
        let it = r.keys();
        let mut anciens = Vec::new();
        while let Ok(p) = it.next() {
            let Ok(suivant) = attendre(p).await else { break };
            if js_sys::Reflect::get(&suivant, &"done".into()).ok().and_then(|d| d.as_bool()).unwrap_or(true) {
                break;
            }
            if let Some(nom) = js_sys::Reflect::get(&suivant, &"value".into()).ok().and_then(|v| v.as_string())
                && !garder.contains(&nom)
            {
                anciens.push(nom);
            }
        }
        let o = web_sys::FileSystemRemoveOptions::new();
        o.set_recursive(true);
        for nom in anciens {
            if attendre(r.remove_entry_with_options(&nom, &o)).await.is_ok() {
                info!("cache : {nom} supprimé (publication ancienne)");
            }
        }
    });
}
