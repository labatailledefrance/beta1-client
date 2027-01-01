//! Saisie d'un ordre qui attend sa cible dans le monde (D-01, D-03, G-06) : un bouton du
//! panneau d'ordres, la liste des lots ou celle des dépôts l'arment ; le clic dans le monde la
//! complète. L'interface seule l'écrit : la souris lit la saisie, et lui envoie ce que le
//! clavier ou le clic y changent ([`Saisir`]).

use bevy::prelude::*;

use super::Toast;
use crate::app::{SelectionRes, StateRes};

/// Saisie d'une navette de débarquement, d'un héliportage ou d'un rembarquement (G-06) : un navire, puis une grève ou un
/// point à terre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Transbordement {
    /// Aucune.
    #[default]
    Non,
    /// Un clic désigne le navire à vider.
    Navire,
    /// Navire choisi (son numéro) : un clic désigne la grève, ou la zone de dépose.
    Plage(u32),
    /// Navire où rembarquent les unités choisies (son numéro) : un clic désigne la grève où ses engins les prennent, ou
    /// le point à terre où ce sont des hélicoptères.
    Greve(u32),
}

/// Ordre en cours de saisie.
#[derive(Resource, Default)]
pub(crate) struct SaisieOrdre {
    /// Un bouton Rejoindre, Embarquer, Décharger, Approvisionner ou Sécuriser attend un clic dans le monde.
    pub(crate) viser: Option<crate::commandement::Ordre>,
    /// Ordre Décontaminer : un clic sur le sol donne le centre de la zone.
    pub(crate) decontaminer: bool,
    /// Ordres Installer et ChercherColons (A-15) : un clic à terre dit où loger les colons des navires choisis, ou où
    /// en embarquer.
    pub(crate) installer: bool,
    /// Ordre Mobiliser (A-18) : formation à lever, qui attend un clic là où elle se rassemble.
    pub(crate) mobiliser: Option<u16>,
    /// Ordre Charger : la liste des lots des dépôts est ouverte.
    pub(crate) choisir_lot: bool,
    /// Navette de fret : lot choisi (dépôt, ressource), qui attend un clic sur la destination.
    pub(crate) lot: Option<(u32, u16)>,
    /// Ce que le choix d'un lot en fait : le charger, l'emballer, le déballer (D-05).
    pub(crate) travail: crate::emballage::Travail,
    /// Ordre Transvaser : un clic désigne le véhicule qui reçoit la cargaison (D-05).
    pub(crate) transvaser: bool,
    /// Ordre Ravitailler : la liste des dépôts est ouverte (celle des lots, sinon).
    pub(crate) choisir_depot: bool,
    /// Ordre Charger en navette : recommencer sans fin.
    pub(crate) navette: bool,
    /// Ordre Ravitailler : dépôt choisi, qui attend un clic sur l'unité à tenir ravitaillée.
    pub(crate) ravitailler: Option<u32>,
    /// Navette de débarquement en cours de saisie.
    pub(crate) transborder: Transbordement,
    /// Engins et hélicoptères qui la feront, retenus au choix du navire : il n'est plus en vue quand on clique
    /// la grève.
    pub(crate) engins: Vec<u32>,
    /// Navette de largage : la liste des lots est ouverte pour elle.
    pub(crate) largage: bool,
    /// Navette de largage : ressources cochées, du dépôt ouvert dans la liste.
    pub(crate) a_larguer: std::collections::BTreeSet<u16>,
    /// Dépôt ouvert dans la liste des lots (`None` : le plus proche).
    pub(crate) depot_ouvert: Option<u32>,
    /// Ordre de fret d'un navire en préparation (D-03) : son panneau est ouvert.
    pub(crate) fret: Option<crate::fret::Projet>,
    /// Véhicule, aéronef, navire ou train dont on regarde le contenu : son panneau est ouvert, un ordre le ferme.
    pub(crate) contenu: Option<u32>,
}

impl SaisieOrdre {
    /// Un ordre attend sa cible dans le monde.
    pub(crate) fn en_saisie(&self) -> bool {
        self.lot.is_some()
            || self.ravitailler.is_some()
            || self.transborder != Transbordement::Non
            || self.decontaminer
            || self.installer
            || self.mobiliser.is_some()
            || self.transvaser
            || self.viser.is_some()
    }

    /// Abandonne l'ordre en cours de saisie : un seul à la fois attend sa cible.
    pub(crate) fn abandonner(&mut self) {
        (self.viser, self.decontaminer, self.transborder) = (None, false, Transbordement::Non);
        (self.installer, self.mobiliser) = (false, None);
        (self.choisir_lot, self.choisir_depot, self.largage) = (false, false, false);
        (self.lot, self.ravitailler, self.transvaser, self.fret) = (None, None, false, None);
        self.contenu = None;
    }

    /// Une liste ou un panneau couvre la barre d'ordres : ni survol ni clic au travers.
    pub(crate) fn couvre_les_ordres(&self) -> bool {
        self.choisir_lot || self.fret.is_some() || self.contenu.is_some()
    }
}

/// Ferme la liste des lots, et oublie ce qu'on y a choisi. Appelée à chaque image hors de Commandement : déjà fermée, elle
/// ne s'écrit pas, sinon tout ce qui guette la saisie se referait.
pub(super) fn fermer_les_lots(mut s: Mut<SaisieOrdre>) {
    if s.choisir_lot || s.lot.is_some() || s.ravitailler.is_some() || s.largage {
        (s.choisir_lot, s.lot, s.ravitailler, s.largage) = (false, None, None, false);
    }
}

/// Ce que le clavier ou le clic dans le monde change à la saisie.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Saisir {
    /// La cible est donnée, ou Échap : l'ordre en saisie est abandonné.
    Abandonner,
    /// Hors de l'affichage Commandement : plus de visée, de décontamination, de navette, ni de colons à
    /// installer ou à lever.
    QuitterCommandement,
    /// Touche Décontaminer : un clic au sol donnera le centre de la zone.
    Decontaminer,
    /// Touche Sécuriser : un clic désignera la commune.
    Securiser,
    /// Touche Décharger : un clic dira où.
    Decharger,
    /// Bouton Contenu de la sélection : ce que ce porteur a à bord.
    Contenu(u32),
    /// Bouton Fret du panneau d'un navire : ses ports et ce qu'il porte sont à choisir.
    Fret,
    /// Bouton des colons de la fiche d'un navire : un clic à terre dira où loger les siens, ou où en embarquer.
    Installer,
    /// Bouton d'une formation civile, dans la fiche d'un logement : un clic dira où elle se rassemble.
    Mobiliser(u16),
    /// Clic sur un dépôt pendant le choix d'un lot : sa liste s'ouvre.
    Depot(u32),
    /// Navire à vider par une navette de débarquement : un clic désignera la grève.
    Transborder(u32),
    /// Navire où rembarquent les unités choisies : un clic désignera la grève.
    Rembarquer(u32),
}

/// Applique à la saisie ce que la souris et le clavier y ont changé, dans l'ordre.
pub(crate) fn appliquer(
    mut lus: MessageReader<Saisir>,
    mut saisie: ResMut<SaisieOrdre>,
    (sel, state): (Res<SelectionRes>, Res<StateRes>),
    mut toast: ResMut<Toast>,
) {
    if lus.is_empty() {
        return;
    }
    for m in lus.read() {
        match *m {
            Saisir::Abandonner => saisie.abandonner(),
            Saisir::QuitterCommandement => {
                (saisie.viser, saisie.decontaminer, saisie.transborder) = (None, false, Transbordement::Non);
                (saisie.transvaser, saisie.installer, saisie.mobiliser) = (false, false, None);
                (saisie.fret, saisie.contenu, saisie.choisir_depot) = (None, None, false);
            }
            Saisir::Decontaminer => super::decontaminer(&mut saisie, &mut toast),
            Saisir::Securiser => super::viser(&mut saisie, crate::commandement::Ordre::Securiser, &mut toast),
            Saisir::Decharger => super::viser(&mut saisie, crate::commandement::Ordre::Decharger, &mut toast),
            Saisir::Contenu(n) => {
                saisie.abandonner();
                saisie.contenu = Some(n);
            }
            Saisir::Fret => super::fret::ouvrir(&mut saisie, &state.0, &sel, &mut *toast),
            Saisir::Installer => {
                saisie.abandonner();
                saisie.installer = true;
                let (navires, c) = (sel.connues.navires(&state.0.navires), state.0.catalogue.as_ref());
                let choisis = crate::colons::des_choisis(&navires, c, |n| sel.selection.0.contains(&n));
                toast.montrer(choisis.invite().to_owned());
            }
            Saisir::Mobiliser(modele) => {
                saisie.abandonner();
                saisie.mobiliser = Some(modele);
                toast.montrer("Mobiliser : cliquez là où ils se rassemblent (Échap : annuler)".to_owned());
            }
            Saisir::Depot(d) => super::chargement::designer(&mut saisie, d, &mut toast),
            Saisir::Transborder(n) => super::transborder(&sel, &mut saisie, &state.0, n, &mut toast),
            Saisir::Rembarquer(n) => super::rembarquer(&sel, &mut saisie, &state.0, n, &mut toast),
        }
    }
}
