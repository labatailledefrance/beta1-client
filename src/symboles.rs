//! Symboles APP-6 simplifiés des unités, des aéronefs, des munitions, des navires et des trains : le
//! signe de chacun d'après son type du catalogue et, pour un chef, un mitrailleur ou un drone, d'après l'affichage du mod
//! (E-02), sur les cartes du panneau de sélection et sur la carte (positions).

use beta1_common::affichage::signes::Signe;
use beta1_common::affichage::{Affichage, GenreModele};
use beta1_common::catalogue::Catalogue;

/// Symbole APP-6 simplifié : cadre ami, signe de l'arme ou du type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Symbole {
    /// Infanterie : croix de Saint-André.
    Infanterie,
    /// Chef : infanterie, barre de commandement en bas.
    Chef,
    /// Mitrailleur : infanterie et flèche (arme collective).
    Mitrailleur,
    /// Véhicule à chenilles : ovale en bas du cadre.
    Chenilles,
    /// Véhicule à roues : deux roues en bas du cadre.
    Roues,
    /// Hélicoptère : nœud papillon couché.
    Helicoptere,
    /// Avion : silhouette en aile delta, nez en haut (pas le signe APP-6 de
    /// la voilure fixe, trop proche du nœud papillon à cette taille).
    Avion,
    /// Drone : chevron.
    Drone,
    /// Munition en vol (bombe, missile) : corps fuselé, ailettes, nez vers la droite.
    Munition,
    /// Navire : coque et superstructure, de profil.
    Navire,
    /// Train : deux voitures attelées, sur leur rail.
    Train,
}

impl Symbole {
    /// Symbole d'un type d'unité du catalogue ; inconnu, de l'infanterie.
    pub fn unite(c: Option<&Catalogue>, a: Option<&Affichage>, genre: u16) -> Symbole {
        let Some((c, t)) = c.and_then(|c| Some((c, c.unites().get(usize::from(genre))?))) else {
            return Symbole::Infanterie;
        };
        if t.vehicule.is_some() {
            let chenille = c.itineraires().get(t.itineraire.0 as usize).is_some_and(|i| i.chenille);
            return if chenille { Symbole::Chenilles } else { Symbole::Roues };
        }
        match a.and_then(|a| a.signe(GenreModele::Unite, &t.id)) {
            Some(Signe::Chef) => Symbole::Chef,
            Some(Signe::Mitrailleur) => Symbole::Mitrailleur,
            Some(Signe::Drone) | None => Symbole::Infanterie,
        }
    }

    /// Symbole d'un type d'aéronef ; inconnu, un hélicoptère.
    pub fn aeronef(c: Option<&Catalogue>, a: Option<&Affichage>, genre: u16) -> Symbole {
        let Some(t) = c.and_then(|c| c.aeronefs().get(usize::from(genre))) else { return Symbole::Helicoptere };
        if a.is_some_and(|a| a.signe(GenreModele::Aeronef, &t.id) == Some(Signe::Drone)) {
            Symbole::Drone
        } else if t.voilure_fixe.is_some() {
            Symbole::Avion
        } else {
            Symbole::Helicoptere
        }
    }
}
