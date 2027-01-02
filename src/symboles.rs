//! Symboles APP-6 simplifiés des unités, des aéronefs, des munitions, des navires et des trains : le
//! signe de chacun d'après son type du catalogue et, pour un chef, un mitrailleur ou un drone, d'après l'affichage du mod
//! (E-02), sur les cartes du panneau de sélection et sur la carte (positions).

use std::collections::BTreeMap;

use bevy::prelude::{Handle, Image, Message, MessageReader, ResMut, Resource};

use beta1_common::affichage::signes::Signe;
use beta1_common::affichage::{Affichage, GenreModele};
use beta1_common::catalogue::Catalogue;
use beta1_common::protocol::{PositionVue, Sorte};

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
    /// Tous.
    pub const TOUS: [Symbole; 11] = [
        Symbole::Infanterie,
        Symbole::Chef,
        Symbole::Mitrailleur,
        Symbole::Chenilles,
        Symbole::Roues,
        Symbole::Helicoptere,
        Symbole::Avion,
        Symbole::Drone,
        Symbole::Munition,
        Symbole::Navire,
        Symbole::Train,
    ];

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

/// Symboles APP-6 en images, par type et par couleur de joueur ([`crate::joueurs`]) ; 0 : celle des unités de tous.
#[derive(Resource, Default)]
pub struct Symboles(BTreeMap<(Symbole, u16), Handle<Image>>);

impl Symboles {
    /// Le symbole d'unités que le joueur de couleur `joueur` commande seul, ou que tous commandent.
    pub fn de(&self, s: Symbole, joueur: Option<u16>) -> Option<&Handle<Image>> {
        joueur.and_then(|j| self.0.get(&(s, j))).or_else(|| self.0.get(&(s, 0)))
    }

    /// Ceux de ce joueur sont-ils faits ?
    pub fn a(&self, joueur: u16) -> bool {
        self.0.contains_key(&(Symbole::Infanterie, joueur))
    }
}

/// L'image d'un symbole vient d'être peinte, à la couleur de ce joueur (0 : celle de tous).
#[derive(Message, Debug, Clone)]
pub struct Peint {
    pub symbole: Symbole,
    pub joueur: u16,
    pub image: Handle<Image>,
}

/// Retient les images peintes.
pub fn ranger(mut peints: MessageReader<Peint>, mut symboles: ResMut<Symboles>) {
    symboles.0.extend(peints.read().map(|p| ((p.symbole, p.joueur), p.image.clone())));
}

/// Symbole d'une position, d'après le catalogue et l'affichage du serveur.
pub fn symbole(catalogue: Option<&Catalogue>, affichage: Option<&Affichage>, p: &PositionVue) -> Symbole {
    match p.sorte {
        Sorte::Navire => Symbole::Navire,
        Sorte::Train => Symbole::Train,
        Sorte::Aeronef => Symbole::aeronef(catalogue, affichage, p.genre),
        Sorte::Unite => Symbole::unite(catalogue, affichage, p.genre),
    }
}
