//! Les gestes de la souris dans le monde : choisir une unité, un cadre, une formation ou une icône de la carte, puis
//! donner d'un clic la cible de l'ordre qui l'attend.

use beta1_common::catalogue::Echelon;
use beta1_common::geo::Pos;
use beta1_common::protocol::{
    CONSIGNE_TENIR, ConsigneTir, ConsigneTirVue, DepotVue, Destination, Disposition, FormationVue, ModeTir, PisteVue,
    Plages, PositionVue, RefusVol, Sorte, UniteVue,
};

use super::*;
use crate::encyclopedie::{Entree, Rubrique, entree};
use crate::interface::barre::{MenuBarre, MenuOuvert};
use crate::interface::dispositions::BoutonDisposition;
use crate::interface::dose::BoutonDose;
use crate::interface::encyclopedie::Page;
use crate::interface::saisie::{SaisieOrdre, Saisir, Transbordement};
use crate::interface::tir::BoutonTir;
use crate::lancement::Mode;
use crate::pistes::{self, tests::avion};
use crate::positions::{Amas, IconesCarte};
use crate::state::StateRes;

/// Écart toléré entre le point voulu et celui de l'ordre (m).
const PRES: f32 = 1.5;
/// Le dépôt posé au sud-est des unités.
const DEPOT: u32 = 9;

/// La place de l'unité `k` : celles du groupe ([`groupe`]), à pied (1, 2, 4), un char (3), un véhicule de combat (5) et un
/// camion (6), puis un second camion (7).
fn unite(k: u32) -> Pos {
    BREST.offset([(k - 1) as f32 * 12.0, 0.0])
}

/// Un point où il n'y a rien.
fn sol() -> Pos {
    BREST.offset([10.0, -20.0])
}

fn depot() -> Pos {
    BREST.offset([45.0, -25.0])
}

/// La caméra au-dessus d'elles et de leur dépôt.
fn devant_brest() -> Banc {
    let mut troupe = groupe();
    troupe.push(UniteVue { numero: 7, pos: unite(7), ..troupe[5] });
    let mut b = partie();
    b.etat(1004, &troupe);
    let stock = DepotVue {
        numero: DEPOT,
        pos: depot(),
        rayon: 50.0,
        stocks: vec![(0, 5000.0)],
        emballes: vec![],
        conteneurs: vec![],
        mairie: false,
        ferme: false,
        ruine: None,
        navire: None,
        fosse: None,
    };
    b.envoyer(&ServerMessage::Depots { tick: 1004, depots: vec![stock] });
    b.regarder(BREST, 0.2, "devant Brest");
    b
}

/// Clique en ce point de l'écran, où rien de l'interface ne prend le clic au monde.
fn cliquer_la(b: &mut Banc, bouton: MouseButton, ou: Vec2, quand: &str) {
    b.pointer(ou, quand);
    assert!(!b.monde().resource::<SourisSurInterface>().0, "{quand} : un panneau couvre {ou}");
    b.clic(bouton, ou, quand);
    b.images(2, quand);
}

/// Clique en ce point du monde.
fn cliquer_en(b: &mut Banc, bouton: MouseButton, p: Pos, quand: &str) {
    let ou = b.a_l_ecran(p);
    cliquer_la(b, bouton, ou, quand);
}

/// Fait `geste` la touche Maj enfoncée.
fn avec_maj(b: &mut Banc, quand: &str, geste: impl FnOnce(&mut Banc)) {
    b.tenir((KeyCode::ShiftLeft, Key::Shift), quand, geste);
}

fn presser_touche(b: &mut Banc, a: Action, quand: &str) {
    let k = b.monde().resource::<Touches>().de(a)[0].unwrap();
    b.touche(k, quand);
    b.images(2, quand);
}

fn choisies(b: &Banc) -> Vec<u32> {
    b.monde().resource::<SelectionRes>().selection.numeros()
}

fn saisie(b: &Banc) -> &SaisieOrdre {
    b.monde().resource::<SaisieOrdre>()
}

fn annonce(b: &Banc) -> &str {
    &b.monde().resource::<Toast>().texte
}

/// Ce que fait le joueur.
type Geste<'a> = &'a dyn Fn(&mut Banc);

/// Clique sur le bouton de l'ordre `o`, dans la barre.
fn ordonner(b: &mut Banc, o: Ordre) {
    b.presser::<BoutonOrdre>(|x| x.0 == o, o.nom());
}

/// Arme `s` comme le fait un bouton d'une fiche.
fn armer(b: &mut Banc, s: Saisir) {
    b.app.world_mut().write_message(s);
    b.images(2, &format!("{s:?}"));
}

/// Clique sur la dernière ligne de la liste des lots que `si` retient.
fn ligne(b: &mut Banc, si: impl Fn(&str) -> bool, quand: &str) {
    let lignes = vus::<With<chargement::BoutonLot>>(b);
    let Some((_, r)) = lignes.iter().rfind(|x| si(&x.0)) else { panic!("{quand} : {lignes:?}") };
    b.clic(MouseButton::Left, r.center(), quand);
    b.images(2, quand);
}

/// `choix` choisis et leur ordre armé par `armer`, un clic en `p` lui donne sa cible : ce qui part.
fn donner(
    b: &mut Banc,
    choix: &[u32],
    armer: impl FnOnce(&mut Banc),
    p: Pos,
    quand: &str,
) -> Vec<(Vec<u32>, Consigne)> {
    situer(b, Affichage::Commandement, choix, quand);
    armer(b);
    assert!(saisie(b).en_saisie(), "{quand} : aucun ordre n'attend sa cible");
    assert!(donnes(b).is_empty(), "{quand} : rien ne part avant sa cible");
    cliquer_en(b, MouseButton::Left, p, quand);
    donnes(b)
}

/// Un seul ordre est parti, à `unites`, tel que `si`.
fn verifier(parti: &[(Vec<u32>, Consigne)], unites: &[u32], si: impl Fn(&Consigne) -> bool) {
    assert!(matches!(parti, [(n, c)] if n == unites && si(c)), "{unites:?} : {parti:?}");
}

#[test]
fn un_clic_choisit_une_unite_et_maj_plusieurs() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let quand = "choisir";
        situer(&mut b, Affichage::Commandement, &[], quand);
        cliquer_en(&mut b, MouseButton::Left, unite(2), quand);
        assert_eq!(choisies(&b), [2]);
        avec_maj(&mut b, quand, |b| cliquer_en(b, MouseButton::Left, unite(4), quand));
        assert_eq!(choisies(&b), [2, 4]);
        avec_maj(&mut b, quand, |b| cliquer_en(b, MouseButton::Left, unite(2), quand));
        assert_eq!(choisies(&b), [4], "Maj sur une unité choisie l'en retire");

        let cadre = [[-6.0, 6.0], [30.0, -6.0]].map(|d| b.a_l_ecran(BREST.offset(d)));
        avec_maj(&mut b, quand, |b| b.glisser(MouseButton::Left, cadre, quand));
        assert_eq!(choisies(&b), [1, 2, 3], "le cadre remplace ce qui était choisi");
        assert_eq!(b.monde().resource::<SelectionRes>().rectangle, None);
        cliquer_en(&mut b, MouseButton::Left, sol(), quand);
        assert_eq!(choisies(&b), [0; 0], "un clic dans le vide ne garde personne");
    });
}

/// La touche de l'échelon supérieur (D-01) étend le choix à la formation, qui reçoit alors l'ordre à la place des siens.
#[test]
fn l_echelon_superieur_se_choisit_d_une_touche() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let quand = "échelon supérieur";
        let formation = |numero, echelon, parent, membres| FormationVue {
            numero,
            modele: None,
            echelon,
            parent,
            ordinal: 1,
            regiment: None,
            membres: Plages(vec![membres]),
            consigne: CONSIGNE_TENIR,
            but: None,
            propre: false,
            dissoute: false,
            navire: None,
        };
        let formations =
            vec![formation(0, Echelon::Section, None, (4, 8)), formation(1, Echelon::Groupe, Some(0), (1, 4))];
        b.envoyer(&ServerMessage::Organigramme { tick: 1004, formations });
        situer(&mut b, Affichage::Commandement, &[1, 2], quand);
        presser_touche(&mut b, Action::EchelonSuperieur, quand);
        assert_eq!(choisies(&b), [1, 2, 3], "leur groupe");

        b.ordres();
        cliquer_en(&mut b, MouseButton::Right, sol(), quand);
        let ordre = |m| {
            if let ClientMessage::OrdreFormation { formation, consigne } = m {
                Some((formation, consigne))
            } else {
                None
            }
        };
        let partis: Vec<(u32, Consigne)> = b.ordres().into_iter().filter_map(ordre).collect();
        let serres = Disposition::Groupee;
        let au_groupe = matches!(
            &partis[..],
            [(1, Consigne::Former { but, disposition })] if *disposition == serres && but.distance(sol()) < PRES
        );
        assert!(au_groupe, "{partis:?}");

        presser_touche(&mut b, Action::EchelonSuperieur, quand);
        assert_eq!(choisies(&b), [1, 2, 3, 4, 5, 6, 7], "leur section");
        presser_touche(&mut b, Action::EchelonSuperieur, quand);
        assert_eq!((choisies(&b).len(), annonce(&b)), (7, "Aucun échelon au-dessus"));
    });
}

#[test]
fn une_icone_de_la_carte_choisit_ce_qu_elle_reunit() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let quand = "sur la carte";
        let a_terre = (1..8).map(|k| PositionVue::new(k, 0, Sorte::Unite, unite(k)));
        let en_mer = [(30, 0, 900.0), (31, 1, 1200.0)];
        let en_mer = en_mer.map(|(k, genre, x)| PositionVue::new(k, genre, Sorte::Navire, BREST.offset([x, 0.0])));
        b.envoyer(&ServerMessage::Positions { tick: 1004, positions: a_terre.chain(en_mer).collect() });
        b.regarder(BREST, 10.0, quand);
        situer(&mut b, Affichage::Commandement, &[], quand);
        let icone = |k: u32| -> Amas {
            let icones = b.monde().resource::<IconesCarte>();
            assert!(icones.actives);
            icones.amas.iter().find(|a| a.numeros.contains(&k)).unwrap_or_else(|| panic!("{:?}", icones.amas)).clone()
        };
        let (terre, mer) = (icone(1), icone(31));
        assert_eq!(terre.numeros, [1, 2, 3, 4, 5, 6, 7]);
        let tout: Vec<u32> = terre.numeros.iter().chain(&mer.numeros).copied().collect();

        cliquer_la(&mut b, MouseButton::Left, terre.centre, quand);
        assert_eq!(choisies(&b), terre.numeros);
        avec_maj(&mut b, quand, |b| cliquer_la(b, MouseButton::Left, mer.centre, quand));
        assert_eq!(choisies(&b), tout);
        avec_maj(&mut b, quand, |b| cliquer_la(b, MouseButton::Left, terre.centre, quand));
        assert_eq!(choisies(&b), mer.numeros);
        let cadre = [terre.centre - Vec2::splat(20.0), mer.centre + Vec2::splat(20.0)];
        avec_maj(&mut b, quand, |b| b.glisser(MouseButton::Left, cadre, quand));
        assert!(tout.iter().all(|k| choisies(&b).contains(k)), "{:?}", choisies(&b));
    });
}

/// Un ordre de la barre attend son clic, et ne part qu'à ceux qui peuvent le suivre ; une cible qui ne convient pas le
/// laisse attendre.
#[test]
fn un_clic_donne_a_l_ordre_sa_cible() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let ici = |voulu: Pos| move |p: &Pos| p.distance(voulu) < PRES;
        // Au-dessus du menu des dispositions (D-01) ; celle qu'on y choisit reste pour les ordres suivants.
        let la = BREST.offset([10.0, 20.0]);
        let en_cercle = |b: &mut Banc| {
            ordonner(b, Ordre::Rejoindre);
            b.presser::<BoutonDisposition>(|x| x.0 == Disposition::Cercle, "en cercle");
        };
        let rejoindre = |b: &mut Banc| ordonner(b, Ordre::Rejoindre);
        let facons: [(&str, Geste); 2] = [("en cercle", &en_cercle), ("de même", &rejoindre)];
        for (quand, armer) in facons {
            let parti = donner(&mut b, &[1, 2, 3], armer, la, quand);
            verifier(
                &parti,
                &[1, 2, 3],
                |c| matches!(c, Consigne::Former { but, disposition: Disposition::Cercle } if ici(la)(but)),
            );
        }
        let parti = donner(&mut b, &[1], rejoindre, la, "seule");
        verifier(&parti, &[1], |c| matches!(c, Consigne::Rejoindre { but } if ici(la)(but)));
        // Chacun dans son véhicule : rien à viser.
        situer(&mut b, Affichage::Commandement, &[1, 2], "monter");
        b.ordres();
        ordonner(&mut b, Ordre::Monter);
        verifier(&donnes(&b), &[1, 2], |c| *c == Consigne::Monter);
        assert!(!saisie(&b).en_saisie());

        let places = |b: &mut Banc| vus::<With<Text>>(b).into_iter().any(|x| x.0 == "9 places");
        assert!(!places(&mut b), "les places ne se disent que pour embarquer");
        let embarquer = |b: &mut Banc| {
            ordonner(b, Ordre::Embarquer);
            b.images(3, "embarquer");
            assert!(places(b), "celles du véhicule de combat");
        };
        let parti = donner(&mut b, &[1, 2], embarquer, sol(), "embarquer");
        assert_eq!((parti.len(), saisie(&b).viser), (0, Some(Ordre::Embarquer)), "rien où monter : il attend encore");
        cliquer_en(&mut b, MouseButton::Left, unite(5), "embarquer");
        verifier(&donnes(&b), &[1, 2], |c| *c == Consigne::Embarquer { vehicule: 5 });
        assert!(!saisie(&b).en_saisie());

        // Au milieu de l'écran : ailleurs, les panneaux des camions le couvrent.
        let chantier = BREST.offset([30.0, -40.0]);
        b.regarder(chantier, 0.2, "le chantier");
        let parti = donner(&mut b, &[6, 7], |b| ordonner(b, Ordre::Approvisionner), chantier, "approvisionner");
        verifier(&parti, &[6, 7], |c| matches!(c, Consigne::Approvisionner { zone } if ici(chantier)(zone)));
        b.regarder(BREST, 0.2, "de retour");

        let touche = |b: &mut Banc| presser_touche(b, Action::Decontaminer, "décontaminer");
        let parti = donner(&mut b, &[1, 2, 3, 4], touche, sol(), "décontaminer");
        verifier(&parti, &[1, 2, 4], |c| matches!(c, Consigne::Decontaminer { zone } if ici(sol())(zone)));

        // Personne n'est armé pour chercher des zombies : la touche dit pourquoi elle ne fait rien.
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], "sécuriser");
        presser_touche(&mut b, Action::Securiser, "sécuriser");
        assert!(!saisie(&b).en_saisie() && annonce(&b).starts_with("Il faut des unités armées"));
        let parti = donner(&mut b, &[1, 2, 3, 4], |b| armer(b, Saisir::Securiser), sol(), "sécuriser");
        verifier(&parti, &[1, 2, 3, 4], |c| matches!(c, Consigne::Securiser { zone } if ici(sol())(zone)));

        let parti = donner(&mut b, &[], |b| armer(b, Saisir::Mobiliser(0)), sol(), "mobiliser");
        verifier(&parti, &[], |c| matches!(c, Consigne::Mobiliser { modele: 0, zone } if ici(sol())(zone)));

        // Un autre affichage : plus rien n'attend.
        situer(&mut b, Affichage::Commandement, &[1, 2, 3], "changer d'affichage");
        ordonner(&mut b, Ordre::Rejoindre);
        remettre(&mut b, Affichage::Construction, &[1, 2, 3], "changer d'affichage");
        b.images(3, "changer d'affichage");
        assert!(!saisie(&b).en_saisie());
    });
}

/// Un lot se choisit dans la liste, son dépôt d'un clic dans le monde : chargé, il reste à bord. Décharger est un autre
/// ordre ; seule la navette, qui recommence sans fin, demande aussitôt où livrer.
#[test]
fn un_lot_se_charge_puis_se_decharge() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let ouvrir = |b: &mut Banc| {
            ordonner(b, Ordre::Charger);
            cliquer_en(b, MouseButton::Left, depot(), "le dépôt");
            assert_eq!(saisie(b).depot_ouvert, Some(DEPOT));
        };
        situer(&mut b, Affichage::Commandement, &[6], "charger");
        b.ordres();
        ouvrir(&mut b);
        ligne(&mut b, |_| true, "le lot");
        assert!(donnes(&b).is_empty(), "sa quantité d'abord");
        let charger = |b: &mut Banc| b.presser(|x: &BoutonDose| *x == BoutonDose::Charger, "charger");
        charger(&mut b);
        let a_bord = |c: &Consigne| match *c {
            Consigne::Charger { depot: DEPOT, ressource: 0, quantite, vers: Destination::ABord, navette: false } => {
                Some(quantite)
            }
            _ => None,
        };
        verifier(&donnes(&b), &[6], |c| a_bord(c) == Some(0.0));
        assert!(!saisie(&b).en_saisie() && !saisie(&b).choisir_lot, "rien d'autre à dire");

        // À moitié, puis un pas de moins : il reste de la place pour un autre lot.
        let moitie = |b: &mut Banc| {
            ligne(b, |_| true, "le lot");
            b.presser(|x: &BoutonDose| *x == BoutonDose::Piste, "le milieu du curseur");
        };
        ouvrir(&mut b);
        moitie(&mut b);
        let place = saisie(&b).dose.as_ref().unwrap().place();
        assert!((place - 0.5).abs() < 0.05, "{place}");
        b.presser(|x: &BoutonDose| *x == BoutonDose::Pas(-1.0), "un pas de moins");
        let voulue = saisie(&b).dose.as_ref().unwrap().voulue();
        assert!(voulue > 0.0 && saisie(&b).dose.as_ref().unwrap().place() < place);
        charger(&mut b);
        verifier(&donnes(&b), &[6], |c| a_bord(c) == Some(voulue));

        let navette = |b: &mut Banc| {
            ouvrir(b);
            ligne(b, |dit| dit.contains("Navette"), "en navette");
            moitie(b);
            charger(b);
        };
        let livre = |c: &Consigne| match *c {
            Consigne::Charger { depot: DEPOT, ressource: 0, quantite, vers, navette: true } if quantite > 0.0 => {
                Some(vers)
            }
            _ => None,
        };
        let parti = donner(&mut b, &[6], navette, unite(1), "livrer à une unité");
        verifier(&parti, &[6], |c| livre(c) == Some(Destination::Unite(1)));
        let parti = donner(&mut b, &[6], navette, sol(), "livrer au sol");
        verifier(&parti, &[6], |c| matches!(livre(c), Some(Destination::Point(p)) if p.distance(sol()) < PRES));

        let decharger = |b: &mut Banc| presser_touche(b, Action::Decharger, "décharger");
        let parti = donner(&mut b, &[6], decharger, depot(), "décharger au dépôt");
        verifier(&parti, &[6], |c| *c == Consigne::Decharger { vers: Destination::Depot(DEPOT) });
        let parti = donner(&mut b, &[6], decharger, sol(), "décharger au sol");
        let au_sol =
            |c: &Consigne| matches!(c, Consigne::Decharger { vers: Destination::Point(p) } if p.distance(sol()) < PRES);
        verifier(&parti, &[6], au_sol);

        let passer = |b: &mut Banc| {
            ordonner(b, Ordre::Charger);
            ligne(b, |dit| dit.contains("Passer la cargaison"), "passer la cargaison");
        };
        let parti = donner(&mut b, &[6], passer, unite(7), "passer la cargaison");
        verifier(&parti, &[6], |c| *c == Consigne::Transvaser { vers: 7 });

        let ravitailler = |b: &mut Banc| {
            ordonner(b, Ordre::Ravitailler);
            cliquer_en(b, MouseButton::Left, depot(), "le dépôt");
            assert_eq!(saisie(b).ravitailler, Some(DEPOT));
        };
        let parti = donner(&mut b, &[6], ravitailler, unite(1), "ravitailler");
        verifier(&parti, &[6], |c| *c == Consigne::Ravitailler { unite: 1, depot: DEPOT });
    });
}

/// Une liste ouverte cache les ordres qu'elle couvre, qui se verraient au travers ; la molette y est à elle, jamais au
/// zoom de la carte.
#[test]
fn une_liste_ouverte_cache_les_ordres_et_garde_la_molette() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let echelle = |b: &Banc| b.monde().resource::<VueRes>().0.as_ref().unwrap().echelle;
        let ordres = |b: &mut Banc| vus::<With<PanneauOrdres>>(b).len();
        situer(&mut b, Affichage::Commandement, &[6], "une liste");
        assert_eq!(ordres(&mut b), 1);
        ordonner(&mut b, Ordre::Charger);
        assert_eq!(ordres(&mut b), 0, "sous la liste");

        let lignes = vus::<With<chargement::BoutonLot>>(&mut b);
        let avant = echelle(&b);
        b.pointer(lignes[0].1.center(), "sur la liste");
        b.molette(-1.0, "sur la liste");
        assert_eq!(echelle(&b), avant, "la carte ne bouge pas");
        let ou = b.a_l_ecran(depot());
        b.pointer(ou, "dans le monde");
        b.molette(-1.0, "dans le monde");
        assert!(echelle(&b) > avant, "la carte recule");

        b.annuler_tout("fermée");
        b.images(2, "fermée");
        assert_eq!(ordres(&mut b), 1, "de retour");
    });
}

/// Navette, rembarquement, colons (G-06, A-15) : le navire se désigne du bouton ou d'un clic droit, puis la grève.
#[test]
fn un_navire_puis_une_greve_font_une_navette() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let [engin, ferry] = [30, 31];
        let (au_mouillage, greve) = (BREST.offset([1200.0, 0.0]), BREST.offset([1050.0, -150.0]));
        b.regarder(BREST.offset([1050.0, 0.0]), 1.0, "au mouillage");
        let ici = |p: &Pos| p.distance(greve) < 2.0 * PRES;

        let bouton = |b: &mut Banc| {
            ordonner(b, Ordre::Transborder);
            cliquer_en(b, MouseButton::Left, au_mouillage, "le navire à vider");
        };
        let droit = |b: &mut Banc| cliquer_en(b, MouseButton::Right, au_mouillage, "le navire à vider");
        let facons: [(&str, Geste); 2] = [("navette, au bouton", &bouton), ("navette, au clic", &droit)];
        for (quand, designer) in facons {
            let parti = donner(&mut b, &[engin], designer, greve, quand);
            verifier(&parti, &[engin], |c| matches!(c, Consigne::Transborder { navire: 31, plage } if ici(plage)));
        }

        let parti = donner(&mut b, &[1, 2, 3], droit, greve, "rembarquer");
        let [(engins, Consigne::Rembarquer { navire: 31, plage }), (unites, autre)] = &parti[..] else {
            panic!("{parti:?}")
        };
        assert_eq!((&engins[..], &unites[..]), (&[engin][..], &[1, 2, 3][..]));
        assert!(
            ici(plage) && matches!(autre, Consigne::Rembarquer { navire: 31, plage: p } if p == plage),
            "{parti:?}"
        );

        let parti = donner(&mut b, &[ferry], |b| armer(b, Saisir::Installer), greve, "installer des colons");
        verifier(&parti, &[ferry], |c| matches!(c, Consigne::Installer { zone } if ici(zone)));

        // Les raccourcis partent sans cible.
        situer(&mut b, Affichage::Commandement, &[1, 2, 20, ferry], "tenir");
        b.ordres();
        presser_touche(&mut b, Action::Tenir, "tenir");
        verifier(&donnes(&b), &[1, 2, 20, ferry], |c| *c == Consigne::Tenir);
        situer(&mut b, Affichage::Commandement, &[ferry], "débarquer");
        b.ordres();
        presser_touche(&mut b, Action::Debarquer, "débarquer");
        verifier(&donnes(&b), &[ferry], |c| *c == Consigne::Debarquer);
        assert_eq!(saisie(&b).transborder, Transbordement::Non);
    });
}

/// Un chasseur (21) et un gros porteur (22) posés à côté du groupe et de l'hélicoptère (20) ; deux pistes en service à leur
/// nord : l'une pour des chasseurs, l'autre dont la base n'est pas tenue.
fn aerodrome() -> (Banc, [PisteVue; 2]) {
    let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
    b.ouvrir(&pistes::tests::avec_avions(catalogue().contenu().clone()));
    b.etat(1002, &groupe());
    b.envoyer(&ServerMessage::Unites {
        tick: 1004,
        unites: Ecarts::entiers(&groupe()),
        aeronefs: Ecarts::entiers(&[nh90(20, [60.0, 40.0], PhaseVol::Pose), avion(21, 1, 100.0), avion(22, 2, 160.0)]),
        navires: Ecarts::default(),
        trains: Ecarts::default(),
        tirs: vec![],
        explosions: vec![],
        munitions: vec![],
        plateformes: vec![],
        batiments: None,
    });
    let mut deux = [pistes::tests::piste(0, 400.0), PisteVue { tenue: false, ..pistes::tests::piste(0, 4_400.0) }];
    deux.sort_by_key(|x| x.reference);
    b.envoyer(&ServerMessage::Pistes { pistes: deux.to_vec() });
    b.attendre("aérodrome", |w| w.resource::<StateRes>().0.pistes.len() == 2);
    assert_eq!(b.monde().resource::<StateRes>().0.invalid, 0);
    b.images(10, "aérodrome");
    deux.sort_by_key(|x| !x.tenue);
    (b, deux)
}

/// Se poser et Décoller (B-07) : les pistes se montrent et se visent de près, sur la carte et sur le globe.
#[test]
fn un_avion_se_pose_et_decolle_d_une_piste_en_surbrillance() {
    dans_un_fil(|| {
        let (mut b, [piste, sans_garnison]) = aerodrome();
        let milieu = piste.milieu();
        // `o` armé et la piste cliquée en `ou` : ce qui part.
        let viser = |b: &mut Banc, choix: &[u32], o: Ordre, ou: Vec2, quand: &str| {
            situer(b, Affichage::Commandement, choix, quand);
            b.ordres();
            ordonner(b, o);
            let montrees = b.traits(quand);
            // Échap y renonce, le curseur toujours sur le bouton : les pistes seules s'effacent.
            b.touche(KeyCode::Escape, quand);
            b.images(2, quand);
            assert!(!saisie(b).en_saisie(), "{quand} : Échap n'y renonce pas");
            let restent = b.traits(quand);
            assert!(montrees > restent, "{quand} : aucune piste en surbrillance, {montrees} traits puis {restent}");
            ordonner(b, o);
            assert!(donnes(b).is_empty(), "{quand} : rien ne part avant sa cible");
            cliquer_la(b, MouseButton::Left, ou, quand);
            donnes(b)
        };
        let s_y_pose = |c: &Consigne| matches!(c, Consigne::Rejoindre { but } if but.distance(milieu) < PRES);
        let y_tourne = |c: &Consigne| matches!(c, Consigne::Patrouiller(p) if p.centre.distance(milieu) < PRES);

        for (echelle, a_cote, quand) in [(2.0, 10.0, "de près"), (40.0, 500.0, "sur la carte")] {
            b.regarder(milieu, echelle, quand);
            let ou = b.a_l_ecran(milieu.offset([0.0, a_cote]));
            verifier(&viser(&mut b, &[21], Ordre::SePoser, ou, quand), &[21], s_y_pose);
            verifier(&viser(&mut b, &[21], Ordre::Decoller, ou, quand), &[21], y_tourne);
            assert!(!saisie(&b).en_saisie());
            // Aucun emplacement à son gabarit : le jeu le dit, et l'ordre attend une autre piste.
            assert!(viser(&mut b, &[22], Ordre::SePoser, ou, quand).is_empty());
            let dit = pistes::sur_place(RefusVol::Emplacement);
            assert!(annonce(&b).starts_with(dit), "{quand} : {}", annonce(&b));
            assert_eq!(saisie(&b).viser, Some(Ordre::SePoser));
        }
        let ou = b.a_l_ecran(sans_garnison.milieu());
        assert!(viser(&mut b, &[21], Ordre::SePoser, ou, "sans garnison").is_empty());
        assert!(annonce(&b).starts_with(pistes::sur_place(RefusVol::Garnison)), "{}", annonce(&b));

        // Un hélicoptère se pose où l'on clique.
        b.regarder(BREST, 0.5, "un hélicoptère");
        let la = BREST.offset([0.0, 60.0]);
        let parti = donner(&mut b, &[20], |b| ordonner(b, Ordre::SePoser), la, "un hélicoptère");
        verifier(&parti, &[20], |c| matches!(c, Consigne::Rejoindre { but } if but.distance(la) < PRES));

        // Le bouton deux fois : chacun autour de sa piste, sans rien viser.
        situer(&mut b, Affichage::Commandement, &[20, 21, 22], "deux clics");
        b.ordres();
        ordonner(&mut b, Ordre::Decoller);
        ordonner(&mut b, Ordre::Decoller);
        verifier(&donnes(&b), &[21, 22], y_tourne);
        assert!(!saisie(&b).en_saisie());

        b.envoyer(&ServerMessage::Pistes { pistes: vec![piste] });
        b.regarder(milieu, 12_000.0, "sur le globe");
        let parti = viser(&mut b, &[21], Ordre::SePoser, ECRAN / 2.0, "sur le globe");
        verifier(&parti, &[21], s_y_pose);
    });
}

/// Ce que le serveur refuse à des aéronefs se dit d'une seule annonce.
#[test]
fn les_vols_refuses_se_disent() {
    dans_un_fil(|| {
        let (mut b, _) = aerodrome();
        for aeronef in [21, 22] {
            b.envoyer(&ServerMessage::VolRefuse { aeronef, refus: RefusVol::Emplacement });
        }
        // Tous deux nommés, la raison une fois.
        let noms = ["aeronef-rafale-m", "aeronef-transall"];
        b.attendre("vols refusés", |w| noms.iter().all(|n| w.resource::<Toast>().texte.contains(n)));
        let raison = pistes::en_clair(RefusVol::Emplacement);
        let dit = annonce(&b);
        assert!(dit.starts_with("Ordre refusé. ") && dit.matches(raison).count() == 1, "{dit}");
        b.images(2, "vols refusés");
    });
}

/// Consigne de tir (D-02) : un clic en change le mode, la portée se règle d'un glisser et part au relâcher, une seule fois ;
/// l'un ne touche pas à l'autre, et chaque unité garde ce qu'on ne règle pas.
#[test]
fn la_consigne_de_tir_se_regle_sans_ordre() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let mode = |b: &mut Banc, m| b.presser::<BoutonTir>(|x| *x == BoutonTir::Mode(m), "consigne de tir");
        let tir = |mode, portee| Consigne::Tirer(ConsigneTir { mode, portee });
        let quand = "consigne de tir";
        situer(&mut b, Affichage::Commandement, &[1, 2], quand);
        b.ordres();
        mode(&mut b, ModeTir::CessezLeFeu);
        assert_eq!(donnes(&b), [(vec![1, 2], tir(ModeTir::CessezLeFeu, None))]);

        // Le serveur le confirme pour l'une : la portée réglée ensuite laisse à chacune son mode.
        let groupes = vec![ConsigneTirVue {
            consigne: ConsigneTir { mode: ModeTir::CessezLeFeu, portee: None },
            unites: Plages::depuis([1]),
        }];
        b.envoyer(&ServerMessage::ConsignesTir { groupes });
        b.attendre(quand, |w| !w.resource::<StateRes>().0.consignes_tir.is_empty());
        let mut q = b.app.world_mut().query::<(&BoutonTir, &UiGlobalTransform, &ComputedNode)>();
        let piste = q.iter(b.app.world()).find(|x| *x.0 == BoutonTir::Piste).unwrap();
        let (milieu, large) = (piste.1.translation, piste.2.size().x);
        let en = |x: f32| milieu + Vec2::new((x - 0.5) * large, 0.0);
        b.glisser(MouseButton::Left, [en(0.9), en(0.5)], quand);
        b.images(2, quand);
        let parti = donnes(&b);
        let [(a, Consigne::Tirer(libre)), (c, Consigne::Tirer(cessez))] = &parti[..] else { panic!("{parti:?}") };
        assert_eq!(
            (&a[..], libre.mode, &c[..], cessez.mode),
            (&[2][..], ModeTir::Libre, &[1][..], ModeTir::CessezLeFeu)
        );
        assert!(libre.portee == cessez.portee && libre.portee.is_some_and(|p| (20..400).contains(&p)), "{parti:?}");

        // Lâché hors de la piste, tout à droite : automatique.
        b.glisser(MouseButton::Left, [en(0.5), en(1.4)], quand);
        b.images(2, quand);
        assert_eq!(donnes(&b), [(vec![2], tir(ModeTir::Libre, None)), (vec![1], tir(ModeTir::CessezLeFeu, None))]);
        assert_eq!(choisies(&b), [1, 2], "le glisser ne va pas au monde");
    });
}

/// Ce que dit le panneau de sélection, ou un autre.
fn affiche(b: &mut Banc, voulu: &str) -> bool {
    vus::<With<Bloque>>(b).iter().any(|x| x.0.contains(voulu))
}

/// La fiche où l'encyclopédie est ouverte.
fn lue(b: &Banc) -> Option<Entree> {
    let ouverte = b.monde().resource::<MenuOuvert>().0 == Some(MenuBarre::Encyclopedie);
    b.monde().resource::<Page>().entree.filter(|_| ouverte)
}

/// Fait `geste` la touche Alt enfoncée.
fn avec_alt(b: &mut Banc, quand: &str, geste: impl FnOnce(&mut Banc)) {
    b.tenir((KeyCode::AltLeft, Key::Alt), quand, geste);
    b.images(2, quand);
}

/// La construction 1 du [`quartier`], un conteneur, avec le dépôt en son centre.
fn conteneur(b: &mut Banc) -> Pos {
    let pos = BREST.offset([0.0, -40.0]);
    let stock = DepotVue {
        numero: DEPOT,
        pos,
        rayon: 50.0,
        stocks: vec![(0, 5000.0)],
        emballes: vec![],
        conteneurs: vec![],
        mairie: false,
        ferme: false,
        ruine: None,
        navire: None,
        fosse: None,
    };
    b.envoyer(&ServerMessage::Depots { tick: 1005, depots: vec![stock] });
    // À droite des panneaux.
    b.regarder(BREST.offset([-30.0, -20.0]), 0.2, "le quartier");
    pos
}

/// Un clic sur une construction ouvre sa fiche (D-04) : ce qu'elle est et ce qu'elle garde ; un clic à côté la ferme.
#[test]
fn un_clic_sur_une_construction_ouvre_sa_fiche() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let pos = conteneur(&mut b);
        let quand = "une construction";
        situer(&mut b, Affichage::Commandement, &[], quand);
        b.ordres();
        cliquer_en(&mut b, MouseButton::Left, pos, quand);
        let ouverte = Some(Edifice::Construction(BREST.tile, 1));
        assert_eq!(b.monde().resource::<SelectionRes>().edifice, ouverte);
        let s = &b.monde().resource::<StateRes>().0;
        let c = s.catalogue.as_ref().unwrap();
        let nom = s.textes.as_ref().unwrap().nom_construction(c, 0);
        let titre = nom.to_uppercase();
        assert!(affiche(&mut b, &nom) || affiche(&mut b, &titre), "son nom : {nom}");
        for voulu in ["Emprise", "STOCKS"] {
            assert!(affiche(&mut b, voulu), "« {voulu} » manque");
        }
        assert!(donnes(&b).is_empty() && choisies(&b).is_empty());

        cliquer_en(&mut b, MouseButton::Left, sol(), quand);
        assert_eq!(b.monde().resource::<SelectionRes>().edifice, None, "un clic à côté la ferme");
        assert!(!affiche(&mut b, "Emprise"));
    });
}

/// La fiche d'un chantier le supprime d'un clic, sans personne pour le faire ; celle d'une construction bâtie, non.
#[test]
fn un_chantier_se_supprime_depuis_sa_fiche() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let bati = conteneur(&mut b);
        let quand = "un chantier";
        situer(&mut b, Affichage::Commandement, &[], quand);
        cliquer_en(&mut b, MouseButton::Left, bati, quand);
        assert!(!affiche(&mut b, "Supprimer le chantier"));
        cliquer_en(&mut b, MouseButton::Left, BREST.offset([30.0, -40.0]), quand);
        assert_eq!(b.monde().resource::<SelectionRes>().edifice, Some(Edifice::Construction(BREST.tile, 3)));
        let ordres = cliquer(&mut b, "Supprimer le chantier", quand);
        assert_eq!(ordres, [(vec![], Consigne::Demonter { constructions: vec![3], annuler: false })]);
        assert_eq!(annonce(&b), "Supprimer le chantier");
    });
}

/// Alt + clic (D-04) ouvre l'encyclopédie à la fiche de ce qui est sous la souris, dans le monde et dans les panneaux ; il
/// ne choisit rien et n'ordonne rien.
#[test]
fn alt_et_un_clic_ouvrent_l_encyclopedie() {
    dans_un_fil(|| {
        let mut b = devant_brest();
        let pos = conteneur(&mut b);
        let consulter = |b: &mut Banc, choix: &[u32], quand: &str, geste: Geste| {
            situer(b, Affichage::Commandement, choix, quand);
            assert_eq!(lue(b), None, "{quand} : encore ouverte");
            b.ordres();
            avec_alt(b, quand, |b| geste(b));
            assert!(donnes(b).is_empty(), "{quand} : un ordre est parti");
            assert_eq!(choisies(b), choix, "{quand} : la sélection a changé");
            assert_eq!(b.monde().resource::<SelectionRes>().edifice, None, "{quand}");
            lue(b)
        };
        let clic = |p: Pos| move |b: &mut Banc| cliquer_en(b, MouseButton::Left, p, "Alt + clic");
        assert_eq!(consulter(&mut b, &[], "une construction", &clic(pos)), Some(entree(Rubrique::Constructions, 0)));
        assert_eq!(consulter(&mut b, &[1, 2], "une unité", &clic(unite(2))), Some(entree(Rubrique::Unites, 1)));
        assert_eq!(consulter(&mut b, &[1], "le sol", &clic(sol())), None);
        assert!(annonce(&b).contains("Pas de fiche"), "{}", annonce(&b));

        let rang = Ordre::TOUS.iter().position(|o| *o == Ordre::Tenir).unwrap() as u16;
        let bouton = |b: &mut Banc| ordonner(b, Ordre::Tenir);
        assert_eq!(consulter(&mut b, &[1, 2], "un ordre", &bouton), Some(entree(Rubrique::Ordres, rang)));
        let carte = |b: &mut Banc| b.presser::<CarteSel>(|c| c.0 == [3], "une carte");
        assert_eq!(consulter(&mut b, &[3], "une carte", &carte), Some(entree(Rubrique::Unites, 2)));

        // Un lot de la liste : il ne se charge pas, et la liste reste ouverte.
        let quand = "un lot";
        situer(&mut b, Affichage::Commandement, &[6], quand);
        b.ordres();
        ordonner(&mut b, Ordre::Charger);
        cliquer_en(&mut b, MouseButton::Left, pos, quand);
        assert_eq!(saisie(&b).depot_ouvert, Some(DEPOT));
        avec_alt(&mut b, quand, |b| ligne(b, |_| true, quand));
        assert_eq!(lue(&b), Some(entree(Rubrique::Ressources, 0)));
        assert!(donnes(&b).is_empty() && saisie(&b).choisir_lot);
    });
}
