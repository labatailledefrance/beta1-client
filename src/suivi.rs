//! Unités suivies : le client demande au serveur l'itinéraire, la cargaison et l'équipage de ce qui est choisi
//! ([`ClientMessage::Suivre`]), et le serveur les renvoie quand ils changent. Comme un abonnement à un flux d'événements.

use beta1_common::protocol::{AeronefVue, ClientMessage, MAX_SUIVIES, NavireVue, UniteVue};
use bevy::prelude::*;

use crate::app::SelectionRes;
use crate::reseau::Connection;
use crate::selection::Selection;
use crate::state::liaison::ModifierEtat;
use crate::state::{ConnectionStatus, StateRes};

/// Demande au serveur les itinéraires des unités au sol choisies quand la sélection
/// change ; oublie ceux des unités qui ne sont plus suivies.
pub(crate) fn envoyer_suivies(
    connection: Option<NonSend<Connection>>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    mut abonnement: Local<Abonnement>,
    mut modifier: MessageWriter<ModifierEtat>,
) {
    let Some(connection) = connection else { return };
    if state.0.status != ConnectionStatus::Connected {
        abonnement.oublier();
        return;
    }
    if !sel.is_changed() && !state.is_changed() {
        return;
    }
    let (unites, navires) = (sel.connues.unites(&state.0.unites), sel.connues.navires(&state.0.navires));
    let aeronefs = sel.connues.aeronefs(&state.0.aeronefs);
    // Les trains choisis aussi : qui est à leur bord.
    let trains = state.0.trains_parmi(&sel.selection.0);
    let armuriers = crate::transport::armuriers_a_suivre(&state.0, &sel.selection, &aeronefs);
    let voulue = a_suivre(&sel.selection, (&unites, &aeronefs), (&navires, &trains), &armuriers);
    let Some(m) = abonnement.message(voulue) else { return };
    if !connection.send(&m.encode()) {
        warn!("unités suivies non envoyées");
        abonnement.oublier();
        return;
    }
    let suivies = abonnement.suivies();
    if state.0.itineraires.keys().any(|n| !suivies.contains(n)) {
        modifier.write(ModifierEtat::Suivies(suivies.to_vec()));
    }
}

/// Unités à suivre pour la sélection : les unités au sol, les aéronefs, les navires et les trains choisis, par numéro
/// croissant, [`MAX_SUIVIES`] au plus. Un aéronef posé sans passagers aussi : il a peut-être du fret, que le serveur ne dit
/// que de ceux qu'on suit. Puis, s'il reste de la place, les `autres` dont on veut la cargaison sans les avoir choisis.
pub fn a_suivre(
    sel: &Selection,
    (unites, aeronefs): (&[UniteVue], &[AeronefVue]),
    (navires, trains): (&[NavireVue], &[u32]),
    autres: &[u32],
) -> Vec<u32> {
    let numeros = unites.iter().map(|u| u.numero).chain(navires.iter().map(|n| n.numero));
    let numeros = numeros.chain(aeronefs.iter().map(|a| a.numero));
    let numeros = numeros.chain(trains.iter().copied());
    let mut n: Vec<u32> = numeros.filter(|n| sel.0.contains(n)).collect();
    n.sort_unstable();
    n.dedup();
    n.truncate(MAX_SUIVIES);
    for x in autres {
        if n.len() < MAX_SUIVIES && !n.contains(x) {
            n.push(*x);
        }
    }
    n.sort_unstable();
    n
}

/// Abonnement en cours : la liste envoyée au serveur.
#[derive(Debug, Default)]
pub struct Abonnement {
    envoye: Option<Vec<u32>>,
}

impl Abonnement {
    /// Message à envoyer si la liste `voulue` diffère de la dernière envoyée.
    pub fn message(&mut self, voulue: Vec<u32>) -> Option<ClientMessage> {
        if self.envoye.as_ref() == Some(&voulue) {
            return None;
        }
        self.envoye = Some(voulue.clone());
        Some(ClientMessage::Suivre { unites: voulue })
    }

    /// Liste envoyée (vide avant le premier envoi).
    pub fn suivies(&self) -> &[u32] {
        self.envoye.as_deref().unwrap_or_default()
    }

    /// Connexion perdue : tout est à renvoyer.
    pub fn oublier(&mut self) {
        self.envoye = None;
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::geo::{Pos, TileId};

    use super::*;
    use crate::itineraires::tests::unite;

    const BREST: Pos = Pos { tile: TileId { ix: 145, iy: 6838 }, local: [0.0, 0.0] };

    #[test]
    fn suivies_et_abonnement() {
        let sel = Selection([3, 1, 40, 2].into_iter().collect());
        let unites: Vec<UniteVue> = (0..40).map(|n| unite(n, BREST)).collect();
        // 40 n'est pas une unité au sol vue (aéronef, chantier) : pas suivie.
        assert_eq!(a_suivre(&sel, (&unites, &[]), (&[], &[]), &[]), vec![1, 2, 3]);
        // Un aéronef posé, vide : il a peut-être du fret.
        let pose = |n| crate::selection::tests::nh90(n, [0.0, 0.0], beta1_common::protocol::PhaseVol::Pose);
        assert_eq!(a_suivre(&sel, (&[], &[pose(3), pose(40), pose(41)]), (&[], &[]), &[]), vec![3, 40]);
        // Un camion près de lui, qu'on n'a pas choisi : une fois, et jamais à la place d'un choisi.
        assert_eq!(a_suivre(&sel, (&[], &[pose(3)]), (&[], &[]), &[7, 3, 1, 7]), vec![1, 3, 7]);
        let tout = Selection((0..100).collect());
        assert_eq!(a_suivre(&tout, (&unites, &[]), (&[], &[]), &[200]), (0..MAX_SUIVIES as u32).collect::<Vec<_>>());
        let mut a = Abonnement::default();
        assert_eq!(a.message(vec![1, 2]), Some(ClientMessage::Suivre { unites: vec![1, 2] }));
        assert_eq!(a.message(vec![1, 2]), None);
        assert_eq!(a.suivies(), &[1, 2]);
        a.oublier();
        assert!(a.message(vec![1, 2]).is_some());
        assert_eq!(a.message(vec![]), Some(ClientMessage::Suivre { unites: vec![] }));
    }
}
