//! Essai des shaders (`LBDF_SHADERS=dossier`, par exemple `src/shaders`) : ceux du jeu sont remplacés par les fichiers du
//! même nom de ce dossier, relus dès qu'ils changent. On règle une couleur ou une matière pendant que le jeu tourne, sans
//! rien recompiler. Un shader refusé s'écrit au journal, et l'ancien reste.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bevy::prelude::*;
use bevy::shader::Shader;

/// Période de relecture (s).
const PERIODE: f32 = 0.5;

/// Le dossier, et la date des fichiers déjà lus.
#[derive(Resource)]
struct Dossier {
    chemin: PathBuf,
    lus: HashMap<AssetId<Shader>, SystemTime>,
}

fn relire(temps: Res<Time>, mut attente: Local<f32>, mut d: ResMut<Dossier>, mut shaders: ResMut<Assets<Shader>>) {
    *attente -= temps.delta_secs();
    if *attente > 0.0 {
        return;
    }
    *attente = PERIODE;
    let du_jeu = |s: &Shader| s.path.contains("beta1_client/shaders/");
    let connus: Vec<_> = shaders.iter().filter(|(_, s)| du_jeu(s)).map(|(id, s)| (id, s.path.clone())).collect();
    for (id, chemin) in connus {
        let Some(fichier) = Path::new(&chemin).file_name().map(|n| d.chemin.join(n)) else { continue };
        let Ok(date) = std::fs::metadata(&fichier).and_then(|m| m.modified()) else { continue };
        if d.lus.insert(id, date) == Some(date) {
            continue;
        }
        let (Ok(texte), Some(ancien)) = (std::fs::read_to_string(&fichier), shaders.get(id)) else { continue };
        if ancien.source.as_str() != texte {
            let neuf = Shader { shader_defs: ancien.shader_defs.clone(), ..Shader::from_wesl(texte, chemin) };
            info!("shader relu : {}", fichier.display());
            let _ = shaders.insert(id, neuf);
        }
    }
}

pub struct EssayagePlugin;

impl Plugin for EssayagePlugin {
    fn build(&self, app: &mut App) {
        if let Some(chemin) = std::env::var_os("LBDF_SHADERS") {
            app.insert_resource(Dossier { chemin: chemin.into(), lus: HashMap::new() }).add_systems(Update, relire);
        }
    }
}
