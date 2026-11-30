//! La Bataille de France, beta 1 : client navigateur. Il affiche l'état reçu
//! du serveur et envoie des ordres ; il ne simule rien (F-01).
//!
//! - [`grain`] : grain des matériaux des bâtiments, tableau `batiments.p24t` (logique pure) ;
//! - [`cache`] : cache persistant (OPFS) des fichiers immuables, clés et intégrité (logique pure) ;
//! - [`ciel`] : jour et nuit, soleil, lune, nuages, brume, heure légale, résumé de la météo (logique pure) ;
//! - [`chargement`] : écran de chargement au démarrage, étapes et avancement (logique pure) ;
//! - [`selection`] : sélection des unités, textes du catalogue (logique pure) ;
//! - [`state`] : ce que le client sait du serveur (logique pure, testée en natif) ;
//! - [`donnees`] : publications de tiles et d'assets du serveur de données (logique pure) ;
//! - [`carte`] : carte de fond, tuiles de la pyramide à demander et leurs pixels (logique pure) ;
//! - [`densite`] : couche de densité des zombies (logique pure) ;
//! - [`plages`] : plages HTTP regroupées par paquet (logique pure) ;
//! - [`population`] : population de toutes les tiles, la France vue de loin (logique pure) ;
//! - [`repli`] : repli face à la limite de débit (429), attente exponentielle (logique pure) ;
//! - [`relief`] : relief des tiles, niveaux de détail, maillage (logique pure) ;
//! - [`arbres`] : arbres semés d'après l'occupation du sol, densité réaliste, posés par morceaux de 125 m (logique pure) ;
//! - [`modeles_arbres`] : modèles d'arbres d'essences de France, trois niveaux de détail (`arbres.p24a`, logique pure) ;
//! - [`batiments`] : bâtiments des tiles, hauteur, toit, maillage par morceaux de 250 m (logique pure) ;
//! - [`sol`] : sol des tiles, une classe par case de 2 m (occupation, routes, bâti, pentes ; logique pure) ;
//! - [`territoires`] : une vue par zone de projection, liste et cadrage (logique pure) ;
//! - [`vue`] : caméra en orbite, origine du rendu, vue envoyée au serveur (logique pure) ;
//! - [`maillage`] : morceaux du globe, rectangles drapés sur l'ellipsoïde (logique pure) ;
//! - [`lieux`] : lieux d'intérêt, boutons par catégorie (logique pure) ;
//! - [`globe`] : repère du globe, bascule carte ↔ globe, vols entre territoires (logique pure) ;
//! - `web` et `app` : WebSocket du navigateur et application Bevy (wasm32 seulement).

pub mod arbres;
pub mod batiments;
pub mod cache;
pub mod carte;
pub mod chargement;
pub mod ciel;
pub mod densite;
pub mod donnees;
pub mod extrapolation;
pub mod globe;
pub mod grain;
pub mod lieux;
pub mod maillage;
pub mod modeles_arbres;
pub mod plages;
pub mod population;
pub mod relief;
pub mod repli;
pub mod selection;
pub mod sol;
pub mod state;
pub mod territoires;
pub mod vue;

// bevy est déclaré pour toutes les cibles (les derive de Bevy le cherchent là),
// mais seul le code wasm32 s'en sert.
#[cfg(not(target_arch = "wasm32"))]
use bevy as _;

#[cfg(target_arch = "wasm32")]
mod app;
#[cfg(target_arch = "wasm32")]
mod carte_lieux;
#[cfg(target_arch = "wasm32")]
mod ciel_rendu;
#[cfg(target_arch = "wasm32")]
mod opfs;
#[cfg(target_arch = "wasm32")]
mod rendu;
#[cfg(target_arch = "wasm32")]
mod terrain;
#[cfg(target_arch = "wasm32")]
mod web;

/// Point d'entrée appelé par la page.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    app::run();
}
