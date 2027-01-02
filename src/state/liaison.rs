//! Liaison avec le serveur : le WebSocket vidé dans l'état reçu, les changements que d'autres y demandent, les réponses
//! qu'on en transmet, la vue envoyée. L'état reçu n'est écrit que par ce domaine.

use beta1_common::protocol::NiveauLiaison;
use bevy::prelude::*;

use super::{ConnectionStatus, StateRes};
use crate::app::VueRes;
use crate::chargement::ChargementRes;
use crate::lancement::ServeurRes;
use crate::reseau::{Connection, NetEvent};
use crate::textes::Textes;
use crate::vue::VueEnvoyee;

/// Densités gardées jusqu'à cette distance de la caméra (m).
pub(crate) const OUBLI_DENSITES: f32 = 12_000.0;

/// Ce qu'une autre source que la connexion change à l'état reçu : la scène du fond du menu
/// (connexion simulée, comme une partie), les réglages qui demandent de repeindre les couches, l'éditeur.
/// L'état reçu n'est écrit qu'ici.
#[derive(Message, Debug, Clone)]
pub(crate) enum ModifierEtat {
    /// Catalogue et affichage de la scène du fond : connexion simulée.
    Scene(Box<(beta1_common::catalogue::Catalogue, beta1_common::affichage::Affichage)>),
    /// Heure de la scène du fond : (tick, ms depuis 1970).
    Horloge(u64, i64),
    /// Tick de la scène, puis ses messages du serveur encodés, reçus comme ceux d'une partie.
    Recevoir(u64, Vec<Vec<u8>>),
    /// Couleurs changées (daltonisme) : les couches de la carte se repeignent.
    Repeindre,
    /// Dégâts des bâtiments d'une tile dans le scénario édité : l'état de chacun ; `None` : tous intacts.
    Degats(beta1_common::geo::TileId, Option<Vec<u8>>),
    /// Connexion fermée, et le client cherche à rejoindre la partie : la ligne d'état le dit.
    Reconnexion,
    /// Unités que l'interface suit encore : l'itinéraire des autres s'oublie.
    Suivies(Vec<u32>),
}

/// Réponse du serveur à une demande du joueur (vote) : au panneau qui l'a faite.
#[derive(Message, Debug, Clone)]
pub(crate) struct ReponseDemande(pub Result<u32, beta1_common::protocol::RefusDemande>);

/// Un ordre du joueur s'est perdu (H-02) : l'interface le lui dit.
#[derive(Message, Debug, Clone)]
pub(crate) struct OrdrePerdu(pub beta1_common::protocol::RaisonPerdu);

/// Des aéronefs n'exécutent pas un ordre du joueur (B-07), et pourquoi : l'interface le lui dit.
#[derive(Message, Debug, Clone)]
pub(crate) struct VolsRefuses(pub Vec<(u32, beta1_common::protocol::RefusVol)>);

/// Applique les changements demandés à l'état reçu, dans l'ordre.
pub(crate) fn modifier_etat(mut lus: MessageReader<ModifierEtat>, mut state: ResMut<StateRes>) {
    if lus.is_empty() {
        return;
    }
    let s = &mut state.0;
    for m in lus.read() {
        match m {
            ModifierEtat::Scene(x) => {
                s.catalogue = Some(x.0.clone());
                s.affichage = Some(x.1.clone());
                s.status = ConnectionStatus::Connected;
            }
            ModifierEtat::Horloge(tick, ms) => s.horloge = Some((*tick, *ms)),
            ModifierEtat::Recevoir(tick, messages) => {
                s.tick = Some(*tick);
                for m in messages {
                    s.receive(m);
                }
            }
            ModifierEtat::Repeindre => {
                s.version_communes += 1;
                s.version_densites += 1;
                s.version_comptes += 1;
            }
            ModifierEtat::Degats(t, etats) => {
                match etats {
                    Some(e) => s.degats.insert(*t, std::sync::Arc::new(e.clone())),
                    None => s.degats.remove(t),
                };
            }
            ModifierEtat::Reconnexion => s.reconnexion = true,
            ModifierEtat::Suivies(suivies) => s.itineraires.retain(|n, _| suivies.contains(n)),
        }
    }
}

/// Textes du catalogue, une fois reçu.
pub(crate) fn lire_textes(mut state: ResMut<StateRes>) {
    if state.0.textes.is_some() {
        return;
    }
    let textes = state.0.catalogue.as_ref().map(Textes::new);
    if textes.is_some() {
        state.0.textes = textes;
    }
}

/// Transmet les réponses du serveur aux demandes et aux ordres du joueur, reçues avec l'état.
pub(crate) fn transmettre_reponses(
    mut state: ResMut<StateRes>,
    mut sortie: MessageWriter<ReponseDemande>,
    mut perdus: MessageWriter<OrdrePerdu>,
    mut vols: MessageWriter<VolsRefuses>,
) {
    if state.0.reponses.is_empty() && state.0.ordre_perdu.is_none() && state.0.vols_refuses.is_empty() {
        return;
    }
    sortie.write_batch(std::mem::take(&mut state.0.reponses).into_iter().map(ReponseDemande));
    perdus.write_batch(state.0.ordre_perdu.take().map(OrdrePerdu));
    let refuses = std::mem::take(&mut state.0.vols_refuses);
    vols.write_batch((!refuses.is_empty()).then_some(VolsRefuses(refuses)));
}

/// Vide la file du WebSocket dans l'état ; ménage les tiles quand le serveur dit que le lien ne suit plus, sauf
/// derrière l'écran de chargement, qui les attend.
pub(crate) fn poll_network(
    connection: Option<NonSend<Connection>>,
    chargement: Res<ChargementRes>,
    mut state: ResMut<StateRes>,
) {
    let Some(connection) = connection else { return };
    for e in connection.drain() {
        match e {
            NetEvent::Message(b) => state.0.receive(&b),
            NetEvent::Closed(fin) => {
                let duree = fin.duree.map_or_else(|| "jamais ouverte".to_owned(), |d| format!("{} s", d.as_secs()));
                let tick = state.0.tick.map_or_else(|| "aucun".to_owned(), |t| t.to_string());
                warn!("WebSocket {} ; durée : {duree} ; dernier tick reçu : {tick}", fin.cause);
                state.0.close(fin.rupture);
            }
        }
    }
    crate::reseau::menager(chargement.0.ferme && state.0.liaison >= NiveauLiaison::TilesUneAUne);
}

/// Retrouve dans le catalogue le scénario que joue le serveur, une fois l'un et l'autre connus.
pub(crate) fn trouver_scenario(serveur: Res<ServeurRes>, mut state: ResMut<StateRes>) {
    let scenarios = state.0.catalogue.as_ref().map(|c| &c.contenu().scenarios);
    let rang = scenarios.and_then(|s| s.iter().position(|s| s.id == serveur.scenario()));
    if state.0.rang_scenario != rang {
        state.0.rang_scenario = rang;
    }
}

/// Oublie les densités des tiles loin du point visé, quand il en arrive.
pub(crate) fn oublier_densites(mut state: ResMut<StateRes>, vue: Res<VueRes>, mut faite: Local<u64>) {
    let Some(v) = &vue.0 else { return };
    let version = state.0.version_densites;
    if version != *faite {
        *faite = version;
        // Oublier les tiles lointaines ne doit pas repeindre la ligne d'état.
        state.bypass_change_detection().0.oublier_densites(v.centre, OUBLI_DENSITES);
    }
}

/// Envoie la vue au serveur quand la caméra a bougé.
pub(crate) fn envoyer_vue(
    connection: Option<NonSend<Connection>>,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    mut envoyee: Local<VueEnvoyee>,
) {
    let (Some(connection), Some(v)) = (connection, &vue.0) else { return };
    if state.0.status != ConnectionStatus::Connected {
        envoyee.oublier();
        return;
    }
    if let Some(m) = envoyee.message(v)
        && !connection.send(&m.encode())
    {
        warn!("vue non envoyée");
    }
}
