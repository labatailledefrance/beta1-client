//! Le contrôle exclusif d'un régiment (H-03) comme un joueur s'en sert : il le prend, le garde encore, le rend ; celui d'un
//! autre se voit, et ne se prend pas.

use beta1_common::catalogue::Echelon;
use beta1_common::protocol::{
    CONSIGNE_TENIR, CibleVerrou, DUREE_VERROU, FormationVue, Plages, RejectReason, VerrouVue,
};

use super::*;
use crate::discussion::Pseudo;
use crate::interface::verrou::BoutonVerrou;
use crate::state::{ConnectionStatus, StateRes};

const REGIMENT: u32 = 10;
const CIBLE: CibleVerrou = CibleVerrou::Regiment(REGIMENT);

/// Un régiment, dont le groupe devant Brest est toute la troupe.
fn regiment() -> Banc {
    let formation = |numero, echelon, parent, membres| FormationVue {
        numero,
        modele: None,
        echelon,
        parent,
        ordinal: 1,
        regiment: None,
        membres: Plages(membres),
        consigne: CONSIGNE_TENIR,
        but: None,
        propre: false,
        dissoute: false,
        navire: None,
    };
    let formations = vec![
        formation(REGIMENT, Echelon::Regiment, None, vec![]),
        formation(11, Echelon::Groupe, Some(REGIMENT), vec![(1, 4)]),
    ];
    let mut b = partie();
    b.envoyer(&ServerMessage::Organigramme { tick: 1004, formations });
    b.regarder(BREST, 0.2, "un régiment");
    situer(&mut b, Affichage::Commandement, &[1, 2, 3], "un régiment");
    b
}

/// Le serveur dit à qui il est, et le temps qu'il lui reste ; `None` : à personne.
fn pris(b: &mut Banc, par: Option<(&str, bool)>, reste: u16) {
    let un =
        |(auteur, a_moi): (&str, bool)| VerrouVue { cible: CIBLE, auteur: auteur.into(), couleur: 5, reste, a_moi };
    b.envoyer(&ServerMessage::Verrous { verrous: par.map(un).into_iter().collect() });
    b.images(4, "contrôle exclusif");
}

fn offerts(b: &mut Banc) -> Vec<String> {
    vus::<With<BoutonVerrou>>(b).into_iter().map(|x| x.0).collect()
}

fn annonce(b: &Banc) -> String {
    b.monde().resource::<Toast>().texte.clone()
}

#[test]
fn un_regiment_se_prend_se_garde_et_se_rend() {
    dans_un_fil(|| {
        let quand = "contrôle exclusif";
        let mut b = regiment();
        b.ordres();
        assert_eq!(offerts(&mut b), ["Contrôle exclusif"]);
        b.presser(|x: &BoutonVerrou| *x == BoutonVerrou::Prendre(CIBLE), quand);
        let demande = ClientMessage::Verrouiller { cible: CIBLE, auteur: Pseudo::default().0 };
        assert!(b.ordres().contains(&demande));

        pris(&mut b, Some(("Joueur", true)), DUREE_VERROU);
        assert_eq!(offerts(&mut b), ["Renouveler", "Rendre"]);
        assert!(annonce(&b).contains("à vous"), "{}", annonce(&b));
        pris(&mut b, Some(("Joueur", true)), 50);
        assert!(annonce(&b).contains("à renouveler"), "{}", annonce(&b));
        b.presser(|x: &BoutonVerrou| matches!(x, BoutonVerrou::Rendre(_)), quand);
        assert!(b.ordres().contains(&ClientMessage::Liberer { cible: CIBLE }));
        pris(&mut b, None, 0);
        assert_eq!(offerts(&mut b), ["Contrôle exclusif"]);
        assert!(annonce(&b).contains("ouvert à tous"), "{}", annonce(&b));

        // À un autre : son pseudo se lit, rien à prendre.
        pris(&mut b, Some(("Marin", false)), DUREE_VERROU);
        assert_eq!(offerts(&mut b), [] as [String; 0]);
        let dit = vus::<With<Bloque>>(&mut b).into_iter().any(|x| x.0.contains("à Marin"));
        assert!(dit, "le panneau dit à qui il est");
        // Ses unités et leur symbole ont la couleur de Marin.
        let w = b.monde();
        assert_eq!([1, 2, 99].map(|u| w.resource::<StateRes>().0.verrous.couleur(u)), [Some(5), Some(5), None]);
        let symboles = w.resource::<crate::symboles::Symboles>();
        let de = |joueur| symboles.de(crate::symboles::Symbole::Infanterie, joueur).unwrap().id();
        assert!(de(Some(5)) != de(None) && de(Some(6)) == de(None), "celui d'un joueur sans régiment n'existe pas");
        b.dessiner(2, quand);
    });
}

#[test]
fn l_exclusion_arrete_la_partie_avec_sa_raison() {
    dans_un_fil(|| {
        let mut b = regiment();
        b.envoyer(&ServerMessage::Rejected { reason: RejectReason::Exclu });
        b.images(2, "exclusion");
        let s = &b.monde().resource::<StateRes>().0;
        assert_eq!(s.status, ConnectionStatus::Rejected(RejectReason::Exclu));
        assert!(s.status_line().contains("administrateur"));
    });
}
