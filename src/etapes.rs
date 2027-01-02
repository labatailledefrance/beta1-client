//! Les étapes d'une image : ce qui vient avant quoi, dit une fois pour tous les modules, sans qu'aucun ait à connaître les
//! systèmes d'un autre.
//!
//! [`EtatRecu`] (planification à part) écrit l'état du serveur ; puis, dans `Update`, [`EtapeImage`]. Le reste d'`Update`
//! lit l'état sans rien avoir à ordonner. Un système qui écrit l'état ou la vue ailleurs rend le résultat au hasard des
//! threads : un essai le refuse (`app::essai::ordre`).
//!
//! Peu d'étapes, à dessein : dès qu'un système d'une étape crée ou retire des entités (`Commands`), Bevy met un point de
//! synchronisation entre elle et la suivante, où tout s'attend, même si elles sont liées par `chain_weak`.

use bevy::app::MainScheduleOrder;
use bevy::ecs::schedule::{ScheduleLabel, SingleThreadedExecutor};
use bevy::prelude::*;

/// Commandes du joueur au clavier et à la souris, dans le jeu : l'interface ne les laisse
/// passer que menu des options fermé. Un module y range ses systèmes sans connaître le menu.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct CommandesDuJeu;

/// Ce que le serveur a envoyé entre dans l'état reçu, avant `Update` : seule planification qui l'écrit.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub struct EtatRecu;

/// Étapes de `Update`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum EtapeImage {
    /// La vue bouge (commandes, visées, vols, recalage de l'origine), puis la caméra se place. Seule étape qui écrit la vue.
    Camera,
    /// Ce qui se place ou se lit d'après la vue et la caméra de cette image.
    Scene,
    /// Traits au sol et poses des modèles d'après l'état du serveur : [`crate::vehicules::PosesVehicules`]
    /// est rempli à la fin de cette étape ; l'éditeur y ajoute les siennes juste après.
    Dessin,
    /// Modèles posés d'après les poses.
    Modeles,
    /// Barres des actions en cours placées : ce qui s'en écarte se dessine après.
    Barres,
}

/// Déclare les étapes et leur ordre.
pub struct EtapesPlugin;

impl Plugin for EtapesPlugin {
    fn build(&self, app: &mut App) {
        // Ses systèmes écrivent tous l'état : l'un après l'autre, sur un seul thread.
        let mut etat = Schedule::new(EtatRecu);
        etat.set_executor(SingleThreadedExecutor::new());
        app.add_schedule(etat);
        app.world_mut().resource_mut::<MainScheduleOrder>().insert_after(PreUpdate, EtatRecu);
        app.configure_sets(
            Update,
            (EtapeImage::Camera.before(EtapeImage::Scene), EtapeImage::Dessin.before(EtapeImage::Modeles)),
        );
    }
}
