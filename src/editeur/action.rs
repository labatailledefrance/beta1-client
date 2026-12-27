//! Ce que l'interface de l'éditeur demande, appliqué après son dessin, et ce que fait le clic gauche.

use super::batiments::Touche;
use super::document::{Detail, Id, Lieu, Snle};

/// Ce que fait le clic gauche.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Outil {
    /// Choisir et glisser les objets.
    Choisir,
    /// Poser cet objet à chaque clic.
    Poser(Detail),
}

/// Ce que l'interface demande, appliqué après son dessin.
pub(super) enum Action {
    Choisir(Id),
    Centrer(Lieu),
    Outil(Outil),
    /// Poser cet objet là : un bâtiment qu'on retire ou qu'on endommage, une poche de survivants.
    Placer(Lieu, Detail),
    /// Régler le monument qui remplace ce bâtiment, un nouveau s'il n'y en a pas.
    Habiller(Touche),
    Modifier(Id, Detail, String),
    Deplacer(Id, Lieu, String),
    /// Donner un cap (degrés) à un objet.
    Orienter(Id, f64, String),
    /// Remplacer la liste des SNLE en patrouille.
    Snle(Vec<Snle>),
    /// Remplacer une formation par ses subordonnées directes.
    Decomposer(Id),
    /// R (1) ou Maj+R (-1) : tourner l'objet choisi, ou celui qu'on pose.
    Tourner(i8),
    /// Ajouter un objet à la sélection, ou l'en retirer (Maj + clic dans la liste).
    Basculer(Id),
    ToutChoisir,
    /// Supprimer, dupliquer, copier, couper les objets choisis ; coller sous le curseur.
    Supprimer,
    Dupliquer,
    Copier,
    Couper,
    Coller,
    Enregistrer(bool),
    /// Écrire les constructions choisies en plan de pose de cet identifiant.
    Plan(String),
    Recharger,
    Annuler,
    Retablir,
    FermerConflit,
    /// Retour au menu principal (`true` : sans enregistrer les modifications).
    Menu(bool),
    FermerQuitter,
}
