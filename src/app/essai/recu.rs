//! L'état reçu dans l'application entière : ce qu'en laissent un ordre perdu, un vol refusé, une coupure, et ce que le client
//! demande des unités choisies.

use bevy::ecs::message::Message;

use beta1_common::protocol::{EtatItineraire, ItineraireVue, RaisonPerdu, RefusVol};

use super::rupture::{a_l_ecran, couper};
use super::*;
use crate::lancement::Mode;
use crate::reseau::Rupture;
use crate::state::liaison::{OrdrePerdu, VolsRefuses};
use crate::state::{ClientState, StateRes};

/// Une partie ouverte, avec un groupe, un hélicoptère et deux navires.
fn partie() -> Banc {
    let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
    b.ouvrir(&catalogue());
    b.etat(1002, &groupe());
    b.images(5, "partie");
    b
}

fn etat(b: &Banc) -> &ClientState {
    &b.monde().resource::<StateRes>().0
}

/// Les messages `M` écrits pendant les `n` images qui suivent.
fn ecrits<M: Message + Clone>(b: &mut Banc, n: u32, quand: &str) -> Vec<M> {
    let mut lus = b.monde().resource::<Messages<M>>().get_cursor_current();
    let mut v = Vec::new();
    for _ in 0..n {
        b.images(1, quand);
        v.extend(lus.read(b.monde().resource::<Messages<M>>()).cloned());
    }
    v
}

#[test]
fn un_ordre_perdu_et_des_vols_refuses_se_disent_une_fois() {
    dans_un_fil(|| {
        let mut b = partie();
        let avant = etat(&b).unites.clone();
        b.envoyer(&ServerMessage::OrdrePerdu { raison: RaisonPerdu::Debit });
        let perdus = ecrits::<OrdrePerdu>(&mut b, 5, "ordre perdu");
        assert!(matches!(perdus[..], [OrdrePerdu(RaisonPerdu::Debit)]), "{perdus:?}");
        assert_eq!(etat(&b).ordre_perdu, None, "il se redirait");
        assert!(a_l_ecran(&mut b, "Trop d'ordres à la fois"));

        for refus in [RefusVol::Carburant, RefusVol::Place] {
            b.envoyer(&ServerMessage::VolRefuse { aeronef: 20, refus });
        }
        let vols = ecrits::<VolsRefuses>(&mut b, 5, "vols refusés");
        let [VolsRefuses(vols)] = &vols[..] else { panic!("{vols:?}") };
        assert_eq!(vols[..], [(20, RefusVol::Carburant), (20, RefusVol::Place)]);
        assert!(etat(&b).vols_refuses.is_empty(), "ils se rediraient");
        assert!(a_l_ecran(&mut b, "Ordre refusé."));
        assert_eq!((&etat(&b).unites, etat(&b).invalid), (&avant, 0));
    });
}

#[test]
fn une_coupure_garde_ce_que_le_serveur_a_dit() {
    dans_un_fil(|| {
        let mut b = partie();
        let avant = etat(&b).clone();
        couper(&mut b);
        let apres = etat(&b);
        assert_eq!(apres.status, ConnectionStatus::Closed(Rupture::Coupure));
        assert!(apres.reconnexion, "rien ne dit que le client cherche à la rejoindre");
        assert_eq!((&apres.unites, &apres.navires, apres.tick), (&avant.unites, &avant.navires, avant.tick));
        assert!(apres.catalogue.is_some());
    });
}

/// Ce que le client suit ne se demande que quand cela change, et les itinéraires des autres s'oublient.
#[test]
fn les_unites_suivies_se_demandent_une_fois() {
    dans_un_fil(|| {
        let mut b = partie();
        let choisir = |b: &mut Banc, unites: &[u32]| {
            b.ordres();
            b.app
                .world_mut()
                .write_message(Choisir { unites: unites.iter().copied().collect(), oublier_edifice: true });
            b.images(5, "choix");
            suivies(b)
        };
        assert_eq!(choisir(&mut b, &[1, 2]), [[1, 2]]);
        let calcul =
            |numero| ItineraireVue { numero, etat: EtatItineraire::Calcul, points: vec![], suite: Default::default() };
        b.envoyer(&ServerMessage::Itineraires { tick: 1002, itineraires: [1, 2].map(calcul).to_vec() });
        for tick in [1004, 1006, 1008] {
            b.etat(tick, &groupe());
            b.images(2, "l'état change, pas le choix");
        }
        assert_eq!(suivies(&b), Vec::<Vec<u32>>::new());
        let itineraires = |b: &Banc| etat(b).itineraires.keys().copied().collect::<Vec<_>>();
        assert_eq!(itineraires(&b), [1, 2]);
        assert_eq!(choisir(&mut b, &[2]), [[2]]);
        assert_eq!(itineraires(&b), [2]);
        assert_eq!(choisir(&mut b, &[]), [Vec::<u32>::new()]);
        assert_eq!(itineraires(&b), Vec::<u32>::new());
    });
}

/// Les unités que le client demande à suivre depuis le dernier appel, demande par demande.
fn suivies(b: &Banc) -> Vec<Vec<u32>> {
    let suivre = |m| if let ClientMessage::Suivre { unites } = m { Some(unites) } else { None };
    b.ordres().into_iter().filter_map(suivre).collect()
}
