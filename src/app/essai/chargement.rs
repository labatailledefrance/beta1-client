//! Le chargement, du premier fichier à l'ouverture du jeu, quand les réponses n'arrivent ni dans l'ordre ni toutes ; puis
//! l'aller du menu à la partie, et le retour.

use super::rupture::{a_l_ecran, couper, dit};
use super::*;
use crate::carte::tuiles::CarteRes;
use crate::chargement::ChargementRes;
use crate::donnees::{DonneesRes, POLICE, POLICE_DYSLEXIE, POLICE_TEXTE, POLICE_TITRE};
use crate::lancement::{Mode, RETOUR_MENU, ServeurRes};
use crate::ouverture::ecran::OuvertureRes;
use crate::polices::{Police, Polices};

/// Une partie dans Brest, sur des données que le serveur sert selon `humeur`, accueillie par le serveur de jeu. Rien sans
/// le jeu d'essai.
fn rejoindre(tiles: PathBuf, humeur: brest::Humeur) -> (Banc, brest::Donnees) {
    let donnees = brest::Donnees::servir_selon(tiles, humeur);
    crate::reseau::tests::servir_depuis(&donnees.url);
    let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
    b.accueillir(brest::PUBLICATION, &catalogue());
    (b, donnees)
}

/// Chacune des polices de l'interface est là.
fn polices_lues(b: &Banc) -> [bool; 4] {
    let (fonts, p) = (b.monde().resource::<Assets<Font>>(), b.monde().resource::<Polices>());
    [&b.monde().resource::<Police>().0, &p.texte, &p.titre, &p.dyslexie].map(|h| fonts.contains(h))
}

/// Ce que le chargement laisse : les données nationales, le globe, la carte du pays, et rien qui manque.
fn tout_est_la(b: &Banc, donnees: &brest::Donnees) {
    let d = &b.monde().resource::<DonneesRes>().0;
    assert_eq!(d.erreur, None);
    assert!(d.publications.is_some() && d.departements.is_some() && d.constructions.is_some() && d.index.is_some());
    assert!(!b.monde().resource::<GlobeRes>().morceaux.is_empty(), "pas de globe");
    let nationaux = b.monde().resource::<CarteRes>().nationaux;
    assert!(nationaux.is_some_and(|(demandes, recus)| demandes > 0 && demandes == recus), "{nationaux:?}");
    assert_eq!(donnees.absents(), Vec::<String>::new(), "fichiers demandés que la publication n'a pas");
}

fn ouvert(m: &World) -> bool {
    m.resource::<ChargementRes>().0.ferme
}

/// Chaque réponse arrive après celles qui la suivent : l'état du serveur après les publications, les polices à rebours, le
/// manifeste des tiles après celui des assets, l'index après le masque des terres, les paquets de la carte en vrac.
#[test]
fn le_chargement_finit_dans_n_importe_quel_ordre() {
    fn tard(chemin: &str) -> Option<Duration> {
        let polices = [POLICE, POLICE_TEXTE, POLICE_TITRE, POLICE_DYSLEXIE];
        let ms = match chemin.strip_prefix(brest::TILES) {
            Some("MANIFESTE") => 600,
            Some("index.bin") => 900,
            Some(c) if c.starts_with("carte/") => c.bytes().map(u64::from).sum::<u64>() % 7 * 60,
            Some(_) => 0,
            None if chemin == "/etat" => 500,
            None => polices.iter().rev().position(|p| chemin.ends_with(p)).map_or(0, |rang| rang as u64 * 200),
        };
        Some(Duration::from_millis(ms))
    }
    let Some(tiles) = brest::publication() else { return };
    dans_un_fil(move || {
        let (mut b, donnees) = rejoindre(tiles, tard);
        b.attendre("polices", |m| m.resource::<DonneesRes>().0.publications.is_some());
        assert_eq!(polices_lues(&b), [true; 4], "le reste attend les polices");
        assert!(!ouvert(b.monde()));
        b.attendre("chargement", ouvert);
        tout_est_la(&b, &donnees);
        assert!(!b.monde().resource::<Polices>().dyslexie_absente);
        b.dessiner(2, "le jeu ouvert");
    });
}

/// La police de la dyslexie et tout un niveau de la carte manquent : le jeu s'ouvre sans eux.
#[test]
fn une_police_et_des_paquets_absents_n_arretent_pas_le_chargement() {
    fn sans(chemin: &str) -> Option<Duration> {
        let absent = chemin.ends_with(POLICE_DYSLEXIE) || chemin.contains("/carte/n6/");
        (!absent).then_some(Duration::ZERO)
    }
    let Some(tiles) = brest::publication() else { return };
    dans_un_fil(move || {
        let (mut b, donnees) = rejoindre(tiles, sans);
        b.attendre("chargement", ouvert);
        tout_est_la(&b, &donnees);
        assert_eq!(polices_lues(&b), [true, true, true, false]);
        assert!(b.monde().resource::<Polices>().dyslexie_absente, "l'option se croit prête");
        b.regarder(BREST, 1500.0, "le pays, un niveau de carte en moins");
    });
}

/// Sans la police de repli, rien ne s'écrirait : le jeu ne s'ouvre pas, et l'écran de chargement le dit.
#[test]
fn sans_police_de_repli_le_chargement_s_arrete_et_le_dit() {
    let Some(tiles) = brest::publication() else { return };
    dans_un_fil(move || {
        let (mut b, _donnees) = rejoindre(tiles, |c| (!c.ends_with(POLICE)).then_some(Duration::ZERO));
        b.attendre("le refus de la police", |m| m.resource::<DonneesRes>().0.erreur.is_some());
        b.attendre("le reste", |m| m.resource::<DonneesRes>().0.index.is_some());
        b.images(20, "chargement arrêté");
        let erreur = b.monde().resource::<DonneesRes>().0.erreur.clone().unwrap();
        assert!(erreur.starts_with("police de l'interface"), "{erreur}");
        assert!(!ouvert(b.monde()));
        assert!(a_l_ecran(&mut b, "police de l'interface"), "rien ne dit au joueur ce qui manque");
    });
}

#[test]
fn du_menu_a_la_partie_puis_au_menu() {
    let Some(tiles) = brest::publication() else { return };
    dans_un_fil(move || {
        let donnees = brest::Donnees::servir(tiles);
        crate::reseau::tests::servir_depuis(&donnees.url);
        let mut b = Banc::new(Mode::Jeu, Lancement::Menu { ouverture: false, message: None }, |_| {});
        b.attendre("le menu", |m| m.resource::<ServeurRes>().etat.is_some() && m.resource::<OuvertureRes>().fini);
        b.attendre("les données, sous le menu", |m| m.resource::<DonneesRes>().0.index.is_some());
        b.images(20, "le menu");
        assert!(b.monde().resource::<ServeurRes>().au_menu() && !ouvert(b.monde()), "rien ne s'ouvre sous le menu");

        ouvrir_partie(b.app.world_mut());
        b.reconnecter();
        b.images(3, "la partie s'ouvre");
        assert!(!b.monde().resource::<ServeurRes>().au_menu());
        b.accueillir(brest::PUBLICATION, &catalogue());
        b.attendre("chargement", ouvert);
        tout_est_la(&b, &donnees);
        let vue = b.monde().resource::<VueRes>().0.as_ref().unwrap();
        assert!(vue.centre.distance(BREST) < 1.0, "la caméra est restée au menu");
        let gizmos = b.monde().resource::<GizmoConfigStore>().config::<DefaultGizmoConfigGroup>().0.enabled;
        assert!(gizmos, "les traits sont restés cachés");

        b.envoyer(&ServerMessage::Rejected { reason: beta1_common::protocol::RejectReason::Exclu });
        b.images(3, "exclusion");
        couper(&mut b);
        assert!(dit(&b, RETOUR_MENU).is_some_and(|m| m.contains("administrateur")));
    });
}
