//! Éditeur de scénario (F-03, G-06) : on pose des soldats, des véhicules, des formations
//! entières (D-01), des aéronefs, des navires, des constructions déjà bâties et des dépôts sur
//! le relief, on ajoute, retire ou endommage des bâtiments, on en remplace par un monument (B-02), et l'éditeur écrit le fichier
//! TOML du scénario d'un mod. Le client en [`Mode::Editeur`] lui donne le monde, la caméra et la
//! connexion au serveur du contenu (catalogue et modèles).
//!
//! On l'ouvre par « Éditeur de scénario » au menu principal (on y choisit le serveur du
//! contenu, puis le client se relance en éditeur), ou en ligne de commande :
//!
//! ```text
//! labatailledefrance --editeur [scenario.toml]
//! ```
//!
//! - [`document`] : le fichier du scénario, lu et réécrit sans perte (logique pure) ;
//! - [`historique`] : annuler et rétablir (logique pure) ;
//! - [`placement`] : places des membres d'un groupe et d'une formation, ce que devient une
//!   formation décomposée, objet sous le curseur (logique pure) ;
//! - [`ensemble`] : plusieurs objets à la fois, copier-coller, pose à la chaîne (logique pure) ;
//! - `fichiers` : les fichiers du mod autour du scénario ;
//! - `plan` : les constructions choisies, écrites en plan de pose du mod (logique pure) ;
//! - `types` : ce que l'éditeur sait du catalogue reçu ;
//! - `jugement` : ce que le serveur refuserait du scénario au démarrage (logique pure) ;
//! - [`batiments`] : les bâtiments que le scénario ajoute, retire ou endommage (logique pure) ;
//! - `apercu` : ces bâtiments montrés dans le monde ;
//! - `monuments` : les monuments du mod, leurs fichiers et leurs refus (logique pure) ;
//! - `atelier` : le monument qu'on règle, montré dans le monde (egui) ;
//! - `flotte` : ce que portent les navires, et ce que le serveur en refuserait (logique pure) ;
//! - `action` : ce que l'interface demande ;
//! - `proprietes` : les propriétés de l'objet choisi (egui) ;
//! - `dessin` : les objets dans le monde (modèles, traits) ;
//! - [`app`] : l'éditeur dans Bevy (interface egui, souris, enregistrement).

mod action;
mod apercu;
pub mod app;
pub mod atelier;
pub mod batiments;
mod dessin;
pub mod document;
pub mod ensemble;
mod fichiers;
mod flotte;
pub mod historique;
mod jugement;
mod monuments;
mod palette;
pub mod placement;
pub mod places;
mod plan;
mod proprietes;
mod types;

use std::path::PathBuf;
use std::process::ExitCode;

use bevy::prelude::App;

use crate::app::Mode;
use crate::lancement::{Relance, relancer};
use app::{EditeurPlugin, Edition};
use atelier::Atelier;
use document::{Document, SCENARIO_VIDE};

/// Argument de la ligne de commande qui ouvre l'éditeur.
pub const ARGUMENT: &str = "--editeur";

/// Lance l'éditeur sur `chemin`, sinon sur le fichier choisi dans le sélecteur du système.
/// Un fichier qui n'existe pas encore part d'un scénario vide ([`SCENARIO_VIDE`]), écrit au
/// premier enregistrement. Sélecteur annulé, ou fichier illisible : retour au menu principal
/// (avec la raison).
pub fn lancer(chemin: Option<PathBuf>) -> ExitCode {
    let Some(chemin) = chemin.or_else(choisir) else {
        return vers_menu(None);
    };
    // Texte sur le disque (vide pour un nouveau fichier) et texte de départ.
    let (texte, depart) = match std::fs::read_to_string(&chemin) {
        Ok(t) => (t.clone(), t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("{} : nouveau scénario, écrit au premier enregistrement", chemin.display());
            (String::new(), SCENARIO_VIDE.to_owned())
        }
        Err(e) => return vers_menu(Some(format!("Scénario illisible : {e}"))),
    };
    let doc = match Document::lire(&depart) {
        Ok(d) => d,
        Err(e) => return vers_menu(Some(format!("Scénario refusé : {e}"))),
    };
    let mut app = crate::app::application(Mode::Editeur);
    ajouter(&mut app, chemin, texte, doc);
    app.run();
    ExitCode::SUCCESS
}

/// Ajoute l'éditeur au client `app`, ouvert sur `doc` : le scénario du fichier `chemin`, dont le texte sur le disque
/// est `texte`.
pub(crate) fn ajouter(app: &mut App, chemin: PathBuf, texte: String, doc: Document) {
    app.insert_resource(Atelier::ouvrir(&chemin));
    app.insert_resource(Edition::ouvrir(chemin, texte, doc)).add_plugins(EditeurPlugin);
}

/// Relance le client sur le menu principal, avec la raison s'il y en a une.
fn vers_menu(message: Option<String>) -> ExitCode {
    if let Some(m) = &message {
        eprintln!("{m}");
    }
    match relancer(&Relance::vers_menu(message.as_deref())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("relance du client : {e}");
            ExitCode::from(1)
        }
    }
}

/// Fichier du scénario choisi dans le sélecteur du système : un scénario existant, sinon
/// (Annuler) le fichier d'un nouveau ; `None` si les deux sont annulés. Appelé avant que
/// Bevy ouvre sa fenêtre (winit accepte l'application macOS déjà créée par le sélecteur).
fn choisir() -> Option<PathBuf> {
    let dialogue = || rfd::FileDialog::new().add_filter("Scénario (TOML)", &["toml"]);
    dialogue()
        .set_title("Ouvrir un scénario (Annuler : en commencer un nouveau)")
        .pick_file()
        .or_else(|| dialogue().set_title("Nouveau scénario").set_file_name("scenario.toml").save_file())
}
