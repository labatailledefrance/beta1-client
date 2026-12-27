//! Réglages en jeu : lus dans les préférences au lancement, appliqués et enregistrés ici seulement. Qui veut en changer un
//! l'écrit dans un message ([`Regler`], [`ReglerTouche`]) ; il vaut à l'image suivante.

use bevy::ecs::component::Mutable;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::{ButtonState, InputSystems};
use bevy::prelude::*;

use super::{Action, Graphismes, Touches, Volumes, attribuable};
use crate::dossiers::{ecrire_pref, lire_pref};

/// Des réglages gardés dans un fichier de préférences.
pub(crate) trait Preference: Resource<Mutability = Mutable> + Clone + PartialEq {
    /// Nom du fichier.
    const FICHIER: &'static str;
    /// Lit le fichier ; par défaut, ce qui y manque.
    fn relire(texte: &str) -> Self;
    /// Ce que le fichier garde.
    fn garder(&self) -> String;
}

impl Preference for Graphismes {
    const FICHIER: &'static str = "graphismes";
    fn relire(texte: &str) -> Graphismes {
        let mut g = Graphismes::lire(texte);
        if let Ok(liste) = std::env::var("LBDF_EFFETS") {
            g.effets = super::effets::Effets::seuls(&liste);
        }
        g
    }
    fn garder(&self) -> String {
        self.ecrire()
    }
}

impl Preference for Volumes {
    const FICHIER: &'static str = "sons";
    fn relire(texte: &str) -> Volumes {
        Volumes::lire(texte)
    }
    fn garder(&self) -> String {
        self.ecrire()
    }
}

impl Preference for Touches {
    const FICHIER: &'static str = "touches";
    fn relire(texte: &str) -> Touches {
        Touches::lire(texte)
    }
    fn garder(&self) -> String {
        self.ecrire()
    }
}

/// Le joueur choisit ces réglages.
#[derive(Message, Debug, Clone)]
pub(crate) struct Regler<R: Preference>(pub R);

/// Le joueur change une touche, ou le menu les coupe.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReglerTouche {
    /// Cette touche fait l'action, dans cette case ; une autre qui l'avait la perd.
    Donner(Action, usize, KeyCode),
    /// Vide la case.
    Effacer(Action, usize),
    /// Toutes les touches par défaut.
    ParDefaut,
    /// Le menu est ouvert : les actions ne répondent plus ; fermé : elles répondent.
    Bloquer(bool),
}

/// Application des réglages (phase PreUpdate, après le clavier) : qui les change à cette phase se range avant.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Application;

/// Met en place les réglages `R`, lus dans leur fichier ; les rend.
pub(crate) fn brancher<R: Preference>(app: &mut App) -> &R {
    app.insert_resource(R::relire(&lire_pref(R::FICHIER).unwrap_or_default()))
        .add_message::<Regler<R>>()
        .add_systems(PreUpdate, appliquer::<R>.in_set(Application).after(InputSystems));
    app.world().resource::<R>()
}

/// Met en place les touches, lues dans leur fichier.
pub(crate) fn brancher_touches(app: &mut App) {
    app.insert_resource(Touches::relire(&lire_pref(Touches::FICHIER).unwrap_or_default()))
        .add_message::<ReglerTouche>()
        .add_systems(PreUpdate, (apprendre, changer).chain().in_set(Application).after(InputSystems));
}

fn appliquer<R: Preference>(mut lus: MessageReader<Regler<R>>, mut r: ResMut<R>) {
    for Regler(voulu) in lus.read() {
        if *r != *voulu {
            *r = voulu.clone();
            ecrire_pref(R::FICHIER, &r.garder());
        }
    }
}

/// Retient le nom que le clavier du joueur imprime sur chaque touche pressée.
fn apprendre(mut lues: MessageReader<KeyboardInput>, mut touches: ResMut<Touches>) {
    let mut nouveau = false;
    for e in lues.read() {
        if e.state == ButtonState::Pressed
            && let Key::Character(s) = &e.logical_key
            && attribuable(e.key_code)
        {
            // Sans déclencher la mise à jour des étiquettes pour rien.
            nouveau |= touches.bypass_change_detection().apprendre(e.key_code, s);
        }
    }
    if nouveau {
        touches.set_changed();
        ecrire_pref(Touches::FICHIER, &touches.garder());
    }
}

fn changer(mut lus: MessageReader<ReglerTouche>, mut touches: ResMut<Touches>) {
    for &x in lus.read() {
        if x.appliquer(&mut touches) {
            ecrire_pref(Touches::FICHIER, &touches.garder());
        }
    }
}

impl ReglerTouche {
    /// Change les touches ; vrai si leur fichier est à refaire.
    fn appliquer(self, touches: &mut Touches) -> bool {
        match self {
            ReglerTouche::Donner(a, case, k) => {
                touches.donner(a, case, k);
            }
            ReglerTouche::Effacer(a, case) => touches.effacer(a, case),
            ReglerTouche::ParDefaut => {
                let bloque = touches.bloque;
                touches.par_defaut();
                touches.bloque = bloque;
            }
            ReglerTouche::Bloquer(b) => {
                touches.bloque = b;
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remettre_les_touches_par_defaut_ne_rend_pas_la_main_au_jeu() {
        let mut t = Touches::default();
        assert!(!ReglerTouche::Bloquer(true).appliquer(&mut t), "rien à enregistrer");
        assert!(ReglerTouche::Donner(Action::Decontaminer, 0, KeyCode::KeyK).appliquer(&mut t));
        assert_eq!(t.de(Action::Decontaminer)[0], Some(KeyCode::KeyK));
        assert!(ReglerTouche::Effacer(Action::Decontaminer, 0).appliquer(&mut t));
        assert_eq!(t.de(Action::Decontaminer)[0], None);
        // Le menu est toujours ouvert.
        assert!(ReglerTouche::ParDefaut.appliquer(&mut t) && t.bloque);
        assert_eq!(t.de(Action::Decontaminer), Action::Decontaminer.defaut());
        assert!(!ReglerTouche::Bloquer(false).appliquer(&mut t) && !t.bloque);
    }
}
