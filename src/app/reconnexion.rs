//! La partie perd son serveur : le client cherche à la rejoindre, sinon revient au menu en disant pourquoi.
//!
//! Il demande son état au serveur (`GET /etat`), à intervalles, et se relance dans la partie, à la même vue, dès que
//! celui-ci répond. Un processus neuf, plutôt qu'une nouvelle connexion dans celui-ci : rien de ce que le client sait du
//! monde ne survit à l'accueil du serveur, et rien d'ancien ne s'y mêle. Un refus ne se discute pas : il ne se réessaie
//! pas.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};

use beta1_common::protocol::RejectReason;

use super::*;
use crate::lancement::{Etat, Mode, ReponseSonde, ServeurRes};
use crate::reseau::Rupture;
use crate::state::liaison::ModifierEtat;
use crate::state::{StateRes, refus};

/// Temps laissé au serveur pour répondre (s).
const PATIENCE: f32 = 30.0;
/// Temps entre deux demandes, et avant la première : un serveur qui s'arrête peut encore répondre (s).
const ESPACEMENT: f32 = 3.0;
/// Une partie rejointe après une coupure, et perdue avant ce temps (s), ne se rejoint pas encore : le client se
/// relancerait sans fin.
const REPRISE_BREVE: f32 = 60.0;

/// Ce que fait le client, sa connexion perdue.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Suite {
    Attendre,
    /// Demander son état au serveur.
    Sonder,
    Rejoindre,
    /// Au menu, avec cette raison.
    Menu(&'static str),
}

/// Où en est la partie avec son serveur.
#[derive(Resource)]
pub(crate) struct Reconnexion {
    reponses: Mutex<Receiver<ReponseSonde>>,
    /// Où les sondes répondent.
    pub(super) sortie: Sender<ReponseSonde>,
    /// Quand le serveur a accueilli le client, et quand il l'a perdu (s).
    jointe: Option<f32>,
    perdue: Option<f32>,
    sondee: f32,
    /// Il a répondu, sans une place libre.
    plein: bool,
    /// La relance demandée : une seule.
    pub(super) issue: Option<Relance>,
}

impl Default for Reconnexion {
    fn default() -> Self {
        let (sortie, reponses) = channel();
        let reponses = Mutex::new(reponses);
        Reconnexion { reponses, sortie, jointe: None, perdue: None, sondee: 0.0, plein: false, issue: None }
    }
}

impl Reconnexion {
    /// À l'instant `t`, la connexion rompue ; `reprise` : ce client avait déjà rejoint la partie après une coupure ;
    /// `etats` : ce que le serveur a répondu depuis.
    fn suite(&mut self, t: f32, rupture: Rupture, reprise: bool, etats: &[Etat]) -> Suite {
        let perdue = *self.perdue.get_or_insert(t);
        let Some(jointe) = self.jointe else { return Suite::Menu(rupture.texte()) };
        if reprise && perdue - jointe < REPRISE_BREVE {
            return Suite::Menu(rupture.texte());
        }
        if let Some(e) = etats.last() {
            if !e.compatible() {
                return Suite::Menu(refus(RejectReason::Version));
            }
            if !e.plein() {
                return Suite::Rejoindre;
            }
            // La place de ce client, peut-être : le serveur n'a pas toujours vu la coupure.
            self.plein = true;
        }
        if t - perdue >= PATIENCE {
            return Suite::Menu(if self.plein { refus(RejectReason::Full) } else { rupture.texte() });
        }
        if t - self.sondee.max(perdue) < ESPACEMENT {
            return Suite::Attendre;
        }
        self.sondee = t;
        Suite::Sonder
    }

    /// Les états reçus depuis le dernier appel ; un serveur muet n'en donne pas.
    fn etats(&self) -> Vec<Etat> {
        let Ok(r) = self.reponses.lock() else { return Vec::new() };
        r.try_iter().filter_map(|(_, r)| r.ok()).map(|(e, _)| e).collect()
    }
}

/// En partie, la connexion se perd ou le serveur la refuse : suit [`Reconnexion`]. Pas pour l'éditeur, ni pour un essai
/// qui capture puis quitte.
pub(super) fn deconnexion(
    state: Res<StateRes>,
    mut modifier: MessageWriter<ModifierEtat>,
    serveur: Res<ServeurRes>,
    vue: Res<VueRes>,
    (mode, temps): (Res<Mode>, Res<Time<Real>>),
    mut r: ResMut<Reconnexion>,
    mut sortie: MessageWriter<AppExit>,
) {
    if r.issue.is_some() || *mode != Mode::Jeu || !serveur.partie || std::env::var_os("LBDF_CAPTURE").is_some() {
        return;
    }
    let t = temps.elapsed_secs();
    let suite = match state.0.status {
        ConnectionStatus::Connecting => return,
        ConnectionStatus::Connected => {
            r.jointe.get_or_insert(t);
            return;
        }
        ConnectionStatus::Rejected(raison) => Suite::Menu(refus(raison)),
        ConnectionStatus::Closed(rupture) => {
            let etats = r.etats();
            r.suite(t, rupture, matches!(serveur.lancement, Lancement::Reprise(_)), &etats)
        }
    };
    let relance = match suite {
        Suite::Attendre | Suite::Sonder => {
            if !state.0.reconnexion {
                info!("connexion perdue : {PATIENCE} s pour la rétablir");
                modifier.write(ModifierEtat::Reconnexion);
            }
            if suite == Suite::Sonder
                && let Some(u) = crate::lancement::url_etat(&server_url())
            {
                crate::lancement::sonder((), u, r.sortie.clone());
            }
            return;
        }
        Suite::Rejoindre => {
            info!("le serveur répond : le client se relance dans la partie");
            Relance::vers_reprise(crate::reseau::base(), vue.0.as_ref().map(depart_de).as_deref())
        }
        Suite::Menu(raison) => {
            info!("retour au menu : {raison}");
            Relance::vers_menu(Some(raison))
        }
    };
    relancer_et_fermer(&relance, &mut sortie);
    r.issue = Some(relance);
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUPURE: Rupture = Rupture::Coupure;

    fn etat(empreinte: &str, joueurs: u32) -> Etat {
        let json = format!(r#"{{"format": 1, "empreinte": "{empreinte}", "joueurs": {joueurs}, "joueurs_max": 4}}"#);
        Etat::lire(json.as_bytes()).unwrap()
    }

    fn ici(joueurs: u32) -> Etat {
        etat(&crate::lancement::empreinte_locale(), joueurs)
    }

    fn jointe() -> Reconnexion {
        Reconnexion { jointe: Some(0.0), ..default() }
    }

    #[test]
    fn des_demandes_espacees_puis_le_menu() {
        let mut r = jointe();
        // Dix images par seconde, à partir de la coupure.
        let suites: Vec<_> = (0..=300).map(|k| r.suite(100.0 + k as f32 * 0.1, COUPURE, false, &[])).collect();
        let demandes = suites.iter().filter(|s| **s == Suite::Sonder).count();
        assert!((8..=10).contains(&demandes), "{demandes} demandes en {PATIENCE} s");
        assert!(suites[..29].iter().all(|s| *s == Suite::Attendre), "la première attend que le serveur s'arrête");
        assert_eq!(suites[300], Suite::Menu("Connexion perdue."));
    }

    #[test]
    fn la_reponse_du_serveur_decide() {
        let apres = |e: &[Etat]| jointe().suite(103.0, COUPURE, false, e);
        assert_eq!(apres(&[ici(3)]), Suite::Rejoindre);
        assert_eq!(apres(&[etat("0000000000000000", 0)]), Suite::Menu(refus(RejectReason::Version)));
        // Plein : il se vide peut-être.
        let mut r = jointe();
        assert_eq!(r.suite(100.0, COUPURE, false, &[ici(4)]), Suite::Attendre);
        assert_eq!(r.suite(130.0, COUPURE, false, &[]), Suite::Menu("Serveur plein."));
        assert_eq!(r.suite(130.0, COUPURE, false, &[ici(3)]), Suite::Rejoindre);
    }

    #[test]
    fn une_reprise_breve_ou_une_partie_jamais_jointe_ne_se_rejoint_pas() {
        let menu = Suite::Menu(COUPURE.texte());
        assert_eq!(Reconnexion::default().suite(5.0, COUPURE, false, &[]), menu);
        assert_eq!(jointe().suite(20.0, COUPURE, true, &[]), menu);
        assert_eq!(jointe().suite(90.0, COUPURE, true, &[]), Suite::Attendre);
    }
}
