//! La partie perd son serveur, dans l'application entière : elle reprend, s'arrête au menu, ou y revient aussitôt.

use super::*;
use crate::app::reconnexion::Reconnexion;
use crate::lancement::{Etat, Mode, REPRISE, RETOUR_MENU, Relance};
use crate::reseau::{Fin, Rupture};
use crate::state::StateRes;

/// Images de trente secondes et un peu plus.
const PATIENCE_PASSEE: u32 = 31_000 / 50;

fn partie() -> Banc {
    let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
    b.ouvrir(&catalogue());
    b
}

/// Le réseau coupe la connexion.
pub(super) fn couper(b: &mut Banc) {
    let fin = Fin { rupture: Rupture::Coupure, cause: "essai".into(), duree: Some(Duration::from_secs(60)) };
    b.serveur.send(NetEvent::Closed(fin)).unwrap();
    b.images(3, "coupure");
}

fn issue(b: &Banc) -> Option<Relance> {
    b.monde().resource::<Reconnexion>().issue.clone()
}

/// Ce que la relance demandée dit au client suivant par la variable `nom`.
pub(super) fn dit(b: &Banc, nom: &str) -> Option<String> {
    issue(b)?.poser.into_iter().find(|(k, _)| *k == nom).map(|(_, v)| v)
}

/// Un texte de l'écran contient `texte`.
pub(super) fn a_l_ecran(b: &mut Banc, texte: &str) -> bool {
    let mut q = b.app.world_mut().query::<(&Text, &InheritedVisibility)>();
    q.iter(b.app.world()).any(|(t, v)| v.get() && t.0.contains(texte))
}

#[test]
fn une_coupure_puis_la_partie_reprend_a_la_meme_vue() {
    dans_un_fil(|| {
        let mut b = partie();
        b.app.world_mut().resource_mut::<VueRes>().0.as_mut().unwrap().aller(BREST, 2.5);
        b.images(2, "vue choisie");
        couper(&mut b);
        assert!(a_l_ecran(&mut b, "Connexion perdue, reconnexion…"), "rien ne dit au joueur ce qui se passe");
        b.images(80, "serveur muet");
        assert_eq!(issue(&b), None, "il reste du temps");

        let etat = format!(r#"{{"format": 1, "empreinte": "{}"}}"#, crate::lancement::empreinte_locale());
        let etat = Etat::lire(etat.as_bytes()).unwrap();
        b.monde().resource::<Reconnexion>().sortie.send(((), Ok((etat, 1)))).unwrap();
        b.images(2, "le serveur répond");
        let vue = dit(&b, REPRISE).expect("le client ne rejoint pas la partie");
        let mut suivante = Vue::new(Pos { tile: TileId { ix: 0, iy: 0 }, local: [0.0, 0.0] });
        appliquer_depart(&mut suivante, &vue);
        let ici = b.monde().resource::<VueRes>().0.as_ref().unwrap();
        assert!(suivante.centre.distance(ici.centre) < 2.0 && (suivante.echelle - ici.echelle).abs() < 0.01, "{vue}");
        assert!(dit(&b, "LBDF_SERVEUR").is_some() && dit(&b, RETOUR_MENU).is_none());
    });
}

#[test]
fn une_coupure_sans_reprise_ramene_au_menu() {
    dans_un_fil(|| {
        let mut b = partie();
        couper(&mut b);
        b.images(PATIENCE_PASSEE, "serveur muet");
        assert_eq!(dit(&b, RETOUR_MENU).as_deref(), Some("Connexion perdue."));
    });
}

#[test]
fn un_refus_ne_se_reessaie_pas() {
    dans_un_fil(|| {
        let mut b = partie();
        b.envoyer(&ServerMessage::Rejected { reason: beta1_common::protocol::RejectReason::Exclu });
        b.images(3, "exclusion");
        couper(&mut b);
        assert!(!b.monde().resource::<StateRes>().0.reconnexion);
        assert!(dit(&b, RETOUR_MENU).is_some_and(|m| m.contains("administrateur")));
    });
}
