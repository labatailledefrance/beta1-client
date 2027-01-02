//! La discussion et les signaux (H-03) comme un joueur s'en sert : ce qu'il tape part au serveur et ne commande rien ; ce que
//! les autres disent se lit, et un clic sur un signal mène à son lieu.

use beta1_common::geo::Pos;
use beta1_common::protocol::Parole;

use super::*;
use crate::discussion::Pseudo;
use crate::etiquettes::Noeud;
use crate::interface::discussion::{ChampParole, LigneSignal, Signaux};
use crate::state::StateRes;

/// Ce que le joueur a dit : le texte, et le lieu si c'est un signal.
fn dites(b: &Banc) -> Vec<(String, Option<Pos>)> {
    let pseudo = Pseudo::default().0;
    let une = |m| {
        let ClientMessage::Parler { auteur, texte, lieu } = m else { return None };
        assert_eq!(auteur, pseudo);
        Some((texte, lieu))
    };
    b.ordres().into_iter().filter_map(une).collect()
}

fn ouvert(b: &mut Banc) -> bool {
    vus::<With<ChampParole>>(b).len() == 1
}

fn entree_(b: &mut Banc, quand: &str) {
    b.tenir((KeyCode::Enter, Key::Enter), quand, |_| {});
    b.images(2, quand);
}

fn recevoir(b: &mut Banc, numero: u32, texte: &str, lieu: Option<Pos>) {
    let tick = b.monde().resource::<StateRes>().0.tick.unwrap();
    let parole = Parole { numero, tick, auteur: "Marin".into(), couleur: 2, texte: texte.into(), lieu };
    b.envoyer(&ServerMessage::Paroles { paroles: vec![parole] });
    b.images(3, texte);
}

/// Les étiquettes des signaux à l'écran.
fn signaux(b: &mut Banc) -> Vec<String> {
    vus::<With<Noeud<Signaux>>>(b).into_iter().map(|x| x.0).collect()
}

#[test]
fn ce_qu_on_dit_part_a_tous_et_ne_commande_rien() {
    dans_un_fil(|| {
        let mut b = partie();
        b.regarder(BREST, 0.2, "devant Brest");
        let quand = "discussion";
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], quand);
        dites(&b);
        assert!(!ouvert(&mut b));
        entree_(&mut b, quand);
        assert!(ouvert(&mut b), "Entrée ouvre le champ");
        // La touche Tenir, comme une lettre : aucun ordre.
        let tenir = b.monde().resource::<Touches>().de(Action::Tenir)[0].unwrap();
        b.tenir((tenir, Key::Character("t".into())), quand, |_| {});
        b.taper("out le monde à Crozon", quand);
        entree_(&mut b, quand);
        assert!(!ouvert(&mut b), "dit, le champ se ferme");
        let partis = b.ordres();
        let dit = |m: &ClientMessage| match m {
            ClientMessage::Parler { texte, lieu: None, .. } => texte == "tout le monde à Crozon",
            _ => false,
        };
        assert!(partis.iter().any(dit), "{partis:?}");
        assert!(!partis.iter().any(|m| matches!(m, ClientMessage::Ordre { .. })), "{partis:?}");

        // Échap ferme le champ sans ouvrir le menu ; rien de tapé, rien ne part.
        entree_(&mut b, quand);
        b.taper("rien", quand);
        b.touche(KeyCode::Escape, quand);
        b.images(2, quand);
        assert!(!ouvert(&mut b) && !b.menu_ouvert());
        entree_(&mut b, quand);
        entree_(&mut b, quand);
        assert_eq!((ouvert(&mut b), dites(&b)), (false, vec![]));
    });
}

#[test]
fn un_signal_se_pose_et_y_mene() {
    dans_un_fil(|| {
        let mut b = partie();
        b.regarder(BREST, 0.2, "devant Brest");
        let quand = "un signal";
        situer(&mut b, Affichage::Commandement, &[], quand);
        dites(&b);
        let ici = BREST.offset([10.0, -20.0]);
        let ou = b.a_l_ecran(ici);
        b.pointer(ou, quand);
        let signaler = b.monde().resource::<Touches>().de(Action::Signaler)[0].unwrap();
        b.touche(signaler, quand);
        b.images(2, quand);
        assert!(ouvert(&mut b));
        assert_eq!(signaux(&mut b), ["Signaler ce lieu"]);
        b.taper("pont coupé", quand);
        entree_(&mut b, quand);
        let dites = dites(&b);
        let [(texte, Some(lieu))] = &dites[..] else { panic!("{dites:?}") };
        assert!(texte == "pont coupé" && lieu.distance(ici) < 1.5, "à {} m", lieu.distance(ici));

        // Celui d'un autre joueur, plus loin : sa ligne y mène, et son étiquette s'y voit.
        let la = BREST.offset([1500.0, 800.0]);
        recevoir(&mut b, 0, "bonjour", None);
        recevoir(&mut b, 1, "des zombies", Some(la));
        assert_eq!(signaux(&mut b), [] as [String; 0]);
        b.presser(|l: &LigneSignal| l.0 == la, quand);
        b.images(60, quand);
        let centre = b.monde().resource::<VueRes>().0.as_ref().unwrap().centre;
        assert!(centre.distance(la) < 10.0, "à {} m du signal", centre.distance(la));
        assert_eq!(signaux(&mut b), ["Marin : des zombies"]);
        // De la carte aussi, et du globe.
        for echelle in [60.0, 12_000.0] {
            b.regarder(la, echelle, "de loin");
            b.images(5, "de loin");
            assert_eq!(signaux(&mut b), ["Marin : des zombies"], "à {echelle} m par pixel");
        }
        b.dessiner(2, quand);
    });
}
