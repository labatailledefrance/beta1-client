//! Tous les boutons de l'interface, un par un, dans chaque affichage et pour chaque genre d'unité choisie : aucun
//! n'arrête le jeu ni n'envoie au serveur ce qu'il ne lirait pas, et aucun panneau ne sort de l'écran. Les options ont leur
//! essai ([`super::options`]) ; la Dissuasion n'est pas de celui-ci.

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::query::QueryFilter;
use bevy::input::keyboard::Key;
use bevy::ui::CalculatedClip;

use beta1_common::protocol::{
    AeronefVue, BatimentVue, ClientMessage, Ecarts, EndroitVu, Forme, Garde, PassagerVue, PassagersVue, PhaseVol,
    ServerMessage, Trouvailles,
};

use super::*;
use crate::app::Choisir;
use crate::app::essai::{self, Banc, ECRAN, catalogue, dans_un_fil, groupe, quartier, zombies};
use crate::commandement::tests::BREST;
use crate::edifice::Edifice;
use crate::lancement::{Lancement, Mode};
use crate::selection::tests::nh90;
use crate::state::StateRes;

mod boussole;
mod discussion;
mod donnees;
mod echelons;
mod elements;
mod fenetres;
mod gestes;
mod lieux;
mod repos;
mod tutoriels;
mod verrou;

/// Clics au plus dans une même situation : une liste qui se renouvelle n'en finirait pas.
const CLICS: usize = 120;
/// Écart toléré au bord de l'écran (pixels) : l'arrondi de la mise en page.
const BORD: f32 = 1.0;

const AFFICHAGES: [Affichage; 3] = [Affichage::Commandement, Affichage::Construction, Affichage::Logistique];

/// Ce que le joueur a choisi : rien, un groupe, un hélicoptère, un navire.
const CHOIX: [(&str, &[u32]); 4] =
    [("rien", &[]), ("un groupe", &[1, 2, 3]), ("un hélicoptère", &[20]), ("un navire", &[31])];

/// Ce que l'interface a posé à l'écran : ce qui y est écrit, et son cadre.
type Vu = (String, Rect);

/// Ce qui sort de l'écran, et la première fois qu'on l'a vu.
type Debords = BTreeMap<String, String>;

/// Une partie en marche, avec un peu de tout.
fn partie() -> Banc {
    let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
    b.ouvrir(&catalogue());
    b.etat(1002, &groupe());
    b.envoyer(&zombies(1002));
    quartier(&b, BREST);
    b.images(10, "partie");
    b
}

/// Met la partie dans cette situation, rien en cours.
fn situer(b: &mut Banc, affichage: Affichage, choix: &[u32], quand: &str) {
    b.annuler_tout(quand);
    remettre(b, affichage, choix, quand);
    b.images(4, quand);
}

/// Rend à la partie son affichage et ses unités choisies, si un clic les a changés.
fn remettre(b: &mut Banc, affichage: Affichage, choix: &[u32], quand: &str) {
    let w = b.app.world_mut();
    let unites: BTreeSet<u32> = choix.iter().copied().collect();
    let change = w.resource_mut::<Affichage>().set_if_neq(affichage);
    if change || w.resource::<SelectionRes>().selection.0 != unites {
        w.write_message(Choisir { unites, oublier_edifice: true });
        b.images(2, quand);
    }
}

/// Ce que `F` retient de l'interface et que rien ne rogne, de haut en bas ; au même endroit, le plus petit d'abord.
fn vus<F: QueryFilter>(b: &mut Banc) -> Vec<Vu> {
    type Noeud = (
        Entity,
        &'static UiGlobalTransform,
        &'static ComputedNode,
        &'static InheritedVisibility,
        Option<&'static CalculatedClip>,
    );
    let w = b.app.world_mut();
    let mut noeuds = w.query_filtered::<Noeud, F>();
    let mut enfants = w.query::<&Children>();
    let mut textes = w.query::<&Text>();
    let mut vus: Vec<Vu> = Vec::new();
    for (e, t, n, v, rogne) in noeuds.iter(w) {
        if !v.get() || n.is_empty() || rogne.is_some_and(|c| !c.contains_point(t.translation)) {
            continue;
        }
        let (mut dit, mut reste) = (Vec::new(), vec![e]);
        while let Some(e) = reste.pop() {
            dit.extend(textes.get(w, e).ok().map(|t| t.0.clone()));
            reste.extend(enfants.get(w, e).into_iter().flat_map(|c| c.iter()));
        }
        vus.push((dit.join(" "), Rect::from_center_size(t.translation, n.size())));
    }
    // Un cadre dit aussi ce que disent ses boutons, et commence souvent avec le premier : le bouton d'abord.
    vus.sort_by_key(|(_, r)| [r.min.y, r.min.x, r.width() * r.height()].map(|x| x.round() as i32));
    vus
}

/// Ce qui se clique.
fn boutons(b: &mut Banc) -> Vec<Vu> {
    vus::<(With<RelativeCursorPosition>, Without<Bloque>)>(b)
}

/// L'écran, et ce qu'on lui tolère.
fn ecran(b: &mut Banc) -> Rect {
    let f = b.fenetre();
    Rect::from_corners(Vec2::ZERO, Vec2::new(f.width(), f.height())).inflate(BORD)
}

/// Relève les panneaux qui dépassent, les boutons montrés qu'on n'atteint pas, et les blocs que le joueur ne peut ni régler
/// ni cacher.
fn relever(b: &mut Banc, quand: &str, debords: &mut Debords) {
    for bloc in elements::sans_element(b) {
        debords.entry(format!("bloc sans Element : {bloc}")).or_insert_with(|| quand.to_owned());
    }
    let ecran = ecran(b);
    for (dit, r) in vus::<With<Bloque>>(b) {
        if !(ecran.contains(r.min) && ecran.contains(r.max)) {
            let debut: String = dit.chars().take(60).collect();
            debords.entry(format!("panneau « {debut} » de {} à {}", r.min, r.max)).or_insert_with(|| quand.to_owned());
        }
    }
    for (dit, r) in boutons(b) {
        if !ecran.contains(r.center()) {
            debords.entry(format!("bouton « {dit} » en {}", r.center())).or_insert_with(|| quand.to_owned());
        }
    }
}

/// Clique une fois sur chaque bouton de la situation, [`CLICS`] au plus, et relève ce qui sort de l'écran.
fn tout_cliquer(b: &mut Banc, affichage: Affichage, (nom, choix): (&str, &[u32]), debords: &mut Debords) {
    let ou = format!("{affichage:?}, {nom}");
    situer(b, affichage, choix, &ou);
    let mut faits: BTreeSet<(String, [i32; 2])> = BTreeSet::new();
    while faits.len() < CLICS {
        let cle = |(dit, r): &Vu| (dit.clone(), r.center().to_array().map(|x| x as i32));
        let ecran = ecran(b);
        let permis = |x: &Vu| {
            let dissuasion = x.0.to_lowercase().contains("dissuasion");
            !dissuasion && ecran.contains(x.1.center()) && !faits.contains(&cle(x))
        };
        let Some(bouton) = boutons(b).into_iter().find(permis) else { break };
        let quand = format!("{ou}, « {} »", bouton.0);
        b.clic(MouseButton::Left, bouton.1.center(), &quand);
        b.images(2, &quand);
        relever(b, &quand, debords);
        faits.insert(cle(&bouton));
        if b.menu_ouvert() {
            b.annuler_tout(&quand);
        }
        remettre(b, affichage, choix, &quand);
    }
    println!("{ou} : {} clics", faits.len());
    assert!(faits.len() > 5, "{ou} : {faits:?}");
    b.dessiner(1, &ou);
    // Le serveur lit tout ce qui lui est envoyé.
    b.ordres();
}

/// Ouvre l'un après l'autre les panneaux qui ont leur touche, et relève ce qui sort de l'écran.
fn tout_ouvrir(b: &mut Banc, ou: &str, debords: &mut Debords) {
    for a in [
        Action::JournalAlertes,
        Action::Filtres,
        Action::Encyclopedie,
        Action::Previsions,
        Action::Organigramme,
        Action::Production,
    ] {
        let k = b.monde().resource::<Touches>().de(a)[0].unwrap();
        let quand = format!("{ou}, {}", a.nom());
        b.touche(k, &quand);
        b.images(3, &quand);
        relever(b, &quand, debords);
        b.touche(k, &quand);
    }
}

#[test]
fn chaque_bouton_se_clique() {
    dans_un_fil(|| {
        let mut b = partie();
        let mut debords = Debords::new();
        for affichage in AFFICHAGES {
            for choix in CHOIX {
                tout_cliquer(&mut b, affichage, choix, &mut debords);
            }
        }
        assert_eq!(b.monde().resource::<StateRes>().0.invalid, 0);
        assert!(debords.is_empty(), "hors de l'écran : {debords:#?}");
    });
}

#[test]
fn les_panneaux_tiennent_dans_toutes_les_fenetres() {
    dans_un_fil(|| {
        let mut b = partie();
        let mut debords = Debords::new();
        for taille in [[1280.0, 720.0], [1366.0, 768.0], [1920.0, 1080.0], [3440.0, 1440.0]].map(Vec2::from) {
            b.redimensionner(taille, "fenêtre");
            for affichage in AFFICHAGES {
                for (nom, choix) in CHOIX {
                    let ou = format!("{taille}, {affichage:?}, {nom}");
                    situer(&mut b, affichage, choix, &ou);
                    relever(&mut b, &ou, &mut debords);
                    tout_ouvrir(&mut b, &ou, &mut debords);
                }
            }
        }
        assert!(debords.is_empty(), "hors de l'écran : {debords:#?}");
    });
}

/// La partie `scene` du vrai serveur, si elle a été enregistrée, avec un lieu de chaque type autour de la caméra.
pub(super) fn vraie_partie(scene: &str) -> Option<Banc> {
    let messages = essai::partie::messages(scene)?;
    let mut b = Banc::new(Mode::Jeu, Lancement::Direct, |_| {});
    b.rejouer(messages, essai::partie::scenario(scene));
    lieux::poser(&mut b);
    Some(b)
}

/// Une unité, un aéronef ou un navire de chaque type que le joueur voit : son nom au catalogue, son numéro.
fn exemplaires(b: &Banc) -> BTreeMap<String, u32> {
    let s = &b.monde().resource::<StateRes>().0;
    let c = s.catalogue.as_ref().unwrap();
    let unites = s.unites.iter().map(|x| (c.unites()[usize::from(x.genre)].id.clone(), x.numero));
    let aeronefs = s.aeronefs.iter().map(|x| (c.aeronefs()[usize::from(x.genre)].id.clone(), x.numero));
    let navires = s.navires.iter().map(|x| (c.navires()[usize::from(x.genre)].id.clone(), x.numero));
    unites.chain(aeronefs).chain(navires).collect()
}

/// Choisit tour à tour une unité de chaque type que montre la partie `scene`, `au_moins` types en tout : sa fiche, avec ses
/// vrais noms et sa vraie cargaison, tient à l'écran.
fn montrer_chaque_fiche(scene: &'static str, au_moins: usize) {
    dans_un_fil(move || {
        let Some(mut b) = vraie_partie(scene) else { return };
        let mut debords = Debords::new();
        let types = exemplaires(&b);
        println!("{} types : {types:?}", types.len());
        assert!(types.len() >= au_moins, "{} types seulement : {types:?}", types.len());
        for taille in [Vec2::new(1280.0, 720.0), ECRAN] {
            b.redimensionner(taille, "fenêtre");
            for affichage in [Affichage::Commandement, Affichage::Logistique] {
                for (nom, numero) in &types {
                    let ou = format!("{taille}, {affichage:?}, {nom}");
                    situer(&mut b, affichage, &[*numero], &ou);
                    relever(&mut b, &ou, &mut debords);
                }
            }
        }
        assert!(debords.is_empty(), "hors de l'écran : {debords:#?}");
    });
}

#[test]
fn la_fiche_de_chaque_unite_tient_a_l_ecran() {
    montrer_chaque_fiche("base", 45);
}

#[test]
fn la_fiche_de_chaque_navire_tient_a_l_ecran() {
    montrer_chaque_fiche("flotte", 8);
}

/// Les mêmes boutons que sur la partie écrite à la main, devant de vrais stocks, de vrais équipages et de vraies soutes :
/// chacun de ces types de la partie `scene`, dans cet affichage.
fn cliquer_devant(scene: &'static str, voulus: &'static [(&'static str, Affichage)]) {
    dans_un_fil(move || {
        let Some(mut b) = vraie_partie(scene) else { return };
        lieux::garnir(&mut b);
        let mut debords = Debords::new();
        let types = exemplaires(&b);
        for &(nom, affichage) in voulus {
            let numero = types.get(nom).unwrap_or_else(|| panic!("pas de {nom} : {types:?}"));
            tout_cliquer(&mut b, affichage, (nom, &[*numero]), &mut debords);
        }
        assert!(debords.is_empty(), "hors de l'écran : {debords:#?}");
    });
}

#[test]
fn chaque_bouton_se_clique_devant_une_vraie_unite() {
    use Affichage::{Commandement, Construction, Logistique};
    let voulus = &[
        ("a400m", Commandement),
        ("camion-citerne", Commandement),
        ("gbc-180", Commandement),
        ("gbc-180", Logistique),
        ("griffon-epc", Commandement),
        ("nh90-caiman-tth", Commandement),
        ("samp-t", Commandement),
        ("sapeur", Commandement),
        ("sapeur", Construction),
    ];
    cliquer_devant("base", voulus);
}

#[test]
fn chaque_bouton_se_clique_devant_un_vrai_navire() {
    let voulus = &[
        ("eda-s", Affichage::Commandement),
        ("pha-mistral", Affichage::Commandement),
        ("roulier", Affichage::Commandement),
        ("roulier", Affichage::Logistique),
    ];
    cliquer_devant("flotte", voulus);
}

/// La partie officielle : tout l'organigramme, tous les dépôts, les transports du monde.
#[test]
fn la_partie_officielle_se_lit() {
    dans_un_fil(|| {
        let Some(mut b) = vraie_partie("officiel") else { return };
        let mut debords = Debords::new();
        for affichage in AFFICHAGES {
            tout_cliquer(&mut b, affichage, ("rien", &[]), &mut debords);
        }
        for taille in [Vec2::new(1280.0, 720.0), ECRAN] {
            b.redimensionner(taille, "fenêtre");
            tout_ouvrir(&mut b, &format!("{taille}, partie officielle"), &mut debords);
        }
        assert!(debords.is_empty(), "hors de l'écran : {debords:#?}");
    });
}

/// Chercher une ressource (G-03) : quelques lettres et Entrée, le serveur dit ce qu'il en reste, un clic y mène.
#[test]
fn une_ressource_se_cherche() {
    dans_un_fil(|| {
        let Some(mut b) = vraie_partie("officiel") else { return };
        let quand = "recherche";
        let demandes = |b: &Banc| -> Vec<Option<u16>> {
            let une = |m| if let ClientMessage::Chercher { ressource } = m { Some(ressource) } else { None };
            b.ordres().into_iter().filter_map(une).collect()
        };
        let clic = |b: &mut Banc, dit: &str| {
            let vus = boutons(b);
            let Some((_, r)) = vus.iter().find(|x| x.0.contains(dit)) else { panic!("pas de « {dit} » : {vus:?}") };
            b.clic(MouseButton::Left, r.center(), quand);
            b.images(2, quand);
        };
        situer(&mut b, Affichage::Logistique, &[], quand);
        demandes(&b);
        clic(&mut b, "Chercher une ressource");
        b.taper("gazole r", quand);
        b.tenir((KeyCode::Enter, Key::Enter), quand, |_| {});
        b.images(2, quand);
        let etat = &b.monde().resource::<StateRes>().0;
        let gazole = etat.catalogue.as_ref().unwrap().id_ressource("gazole-routier").unwrap().0;
        let camera = etat.camera.unwrap();
        let depot =
            etat.depots.iter().max_by(|x, y| x.pos.distance(camera).total_cmp(&y.pos.distance(camera))).unwrap();
        let (tick, numero, pos) = (etat.tick.unwrap(), depot.numero, depot.pos);
        assert_eq!(demandes(&b), [Some(gazole)]);

        let la = EndroitVu { garde: Garde::Depot(numero), pos: Some(pos), quantite: 1200.0, ferme: false };
        let trouvailles = Trouvailles { ressource: gazole, total: 1200.0, ferme: 0.0, endroits: 1, gros: vec![la] };
        b.envoyer(&ServerMessage::Trouvailles { tick, trouvailles });
        b.images(3, quand);
        // Sous le nom de la ressource, dans la même colonne, l'endroit.
        let vus = boutons(&mut b);
        let (_, nom) = vus.iter().find(|x| x.0.contains("Fermer")).unwrap_or_else(|| panic!("{vus:?}"));
        let dessous = |r: &Rect| r.min.y > nom.min.y + 1.0 && (r.min.x - nom.min.x).abs() < 1.0;
        let (dit, endroit) = vus.iter().find(|x| dessous(&x.1)).unwrap_or_else(|| panic!("{vus:?}"));
        b.clic(MouseButton::Left, endroit.center(), quand);
        b.images(60, quand);
        let centre = b.monde().resource::<VueRes>().0.as_ref().unwrap().centre;
        assert!(centre.distance(pos) < 10.0, "« {dit} » mène à {} m du dépôt", centre.distance(pos));
        clic(&mut b, "Fermer");
        assert_eq!(demandes(&b), [None]);
    });
}

/// Clique sur le premier bouton qui dit `nom` ; rend les ordres partis.
fn cliquer(b: &mut Banc, nom: &str, quand: &str) -> Vec<(Vec<u32>, Consigne)> {
    let quand = format!("{quand}, « {nom} »");
    let vus = boutons(b);
    let Some((_, r)) = vus.iter().find(|x| x.0 == nom) else { panic!("{quand} : pas de tel bouton, mais {vus:?}") };
    b.ordres();
    b.clic(MouseButton::Left, r.center(), &quand);
    b.images(2, &quand);
    donnes(b)
}

/// Les ordres partis depuis la dernière fois.
fn donnes(b: &Banc) -> Vec<(Vec<u32>, Consigne)> {
    let ordre = |m| if let ClientMessage::Ordre { unites, consigne } = m { Some((unites, consigne)) } else { None };
    b.ordres().into_iter().filter_map(ordre).collect()
}

/// Ordre Patrouiller (D-02) : le circuit se trace d'un glisser, l'ordre part au relâcher, une seule fois ; R en change la
/// forme, Échap y renonce.
#[test]
fn un_circuit_se_trace_d_un_glisser() {
    dans_un_fil(|| {
        let mut b = partie();
        b.regarder(BREST, 1.0, "au-dessus de Brest");
        situer(&mut b, Affichage::Commandement, &[20], "un hélicoptère");
        let touche = |b: &Banc, a| b.monde().resource::<Touches>().de(a)[0].unwrap();
        let (patrouiller, tourner) = (touche(&b, Action::Patrouiller), touche(&b, Action::Tourner));
        let trait_ = [ECRAN / 2.0, ECRAN / 2.0 + Vec2::new(120.0, 0.0)];
        b.ordres();
        for (forme, touches) in [(Forme::Cercle, vec![patrouiller]), (Forme::Huit, vec![patrouiller, tourner])] {
            let quand = format!("{forme:?}");
            touches.into_iter().for_each(|k| b.touche(k, &quand));
            b.glisser(MouseButton::Left, trait_, &quand);
            let ordres = donnes(&b);
            let [(unites, Consigne::Patrouiller(p))] = &ordres[..] else { panic!("{quand} : {ordres:?}") };
            assert_eq!((&unites[..], p.forme), (&[20][..], forme));
            // Le tracé est fini : un autre glisser ne lui ordonne plus rien.
            b.glisser(MouseButton::Left, trait_, &quand);
            assert!(donnes(&b).is_empty(), "{quand}");
            situer(&mut b, Affichage::Commandement, &[20], &quand);
        }
        b.touche(patrouiller, "circuit abandonné");
        b.touche(KeyCode::Escape, "circuit abandonné");
        b.glisser(MouseButton::Left, trait_, "circuit abandonné");
        assert!(donnes(&b).is_empty(), "abandonné, il ne donne rien");
    });
}

/// La fenêtre d'un contenant dit qui est dedans et les fait sortir, un par un ou tous : un hélicoptère posé, puis un bâtiment.
#[test]
fn on_fait_sortir_les_occupants() {
    dans_un_fil(|| {
        let mut b = partie();
        let etat = |phase, batiments| ServerMessage::Unites {
            tick: 1004,
            unites: Ecarts::entiers(&groupe()),
            aeronefs: Ecarts::entiers(&[AeronefVue { passagers: 2, ..nh90(20, [60.0, 40.0], phase) }]),
            navires: Ecarts::default(),
            trains: Ecarts::default(),
            tirs: vec![],
            explosions: vec![],
            munitions: vec![],
            plateformes: vec![],
            batiments,
        };
        b.envoyer(&etat(PhaseVol::Pose, None));
        let passager = |numero| PassagerVue { numero, genre: 0, etat: 0 };
        let vehicules = vec![PassagersVue { numero: 20, unites: vec![passager(41), passager(42)] }];
        b.envoyer(&ServerMessage::Passagers { tick: 1004, vehicules });
        situer(&mut b, Affichage::Commandement, &[20], "un hélicoptère posé");
        // Tout son contenu, dans une fenêtre qui suit la sélection jusqu'à ce qu'on la ferme.
        let contenu = |b: &mut Banc| vus::<With<fenetre::PanneauFenetre>>(b).pop().map(|x| x.0);
        assert_eq!(contenu(&mut b), None);
        assert_eq!(cliquer(&mut b, "Contenu", "un hélicoptère posé"), []);
        let dit = contenu(&mut b).unwrap();
        assert!(["2 personnes à bord pour 20 places", "À BORD", "×2"].iter().all(|x| dit.contains(x)), "{dit}");
        let debarquer = |n| vec![(vec![n], Consigne::Debarquer)];
        assert_eq!(cliquer(&mut b, "Débarquer", "un hélicoptère posé"), debarquer(41));
        assert_eq!(cliquer(&mut b, "Tout débarquer", "un hélicoptère posé"), debarquer(20));
        remettre(&mut b, Affichage::Commandement, &[1], "un autre choix");
        b.images(3, "un autre choix");
        assert!(contenu(&mut b).is_some_and(|x| !x.contains("personnes à bord")));
        remettre(&mut b, Affichage::Commandement, &[20], "un hélicoptère posé");
        // En vol, personne ne descend.
        b.envoyer(&etat(PhaseVol::Croisiere, None));
        b.images(3, "en vol");
        let descendre = |x: &Vu| x.0 == "Débarquer" || x.0 == "Tout débarquer";
        assert!(contenu(&mut b).is_some() && !boutons(&mut b).iter().any(descendre));

        // Le groupe 1, 2 est dans un bâtiment où des zombies sont entrés.
        let batiment = BatimentVue { tile: BREST.tile, batiment: 7, occupants: vec![1, 2], zombies: 3 };
        b.envoyer(&etat(PhaseVol::Pose, Some(vec![batiment])));
        situer(&mut b, Affichage::Commandement, &[], "un bâtiment");
        assert_eq!(contenu(&mut b), None, "Échap la ferme");
        b.app.world_mut().resource_mut::<SelectionRes>().edifice = Some(Edifice::Batiment(BREST.tile, 7));
        b.images(3, "un bâtiment");
        let dit = vus::<With<Bloque>>(&mut b).into_iter().any(|x| x.0.contains("3 zombies entrés"));
        assert!(dit, "les zombies entrés se disent");
        let sortir = |unites: Vec<u32>| vec![(unites, Consigne::Rejoindre { but: BREST })];
        assert_eq!(cliquer(&mut b, "Tout sortir", "un bâtiment"), sortir(vec![1, 2]));
        assert_eq!(cliquer(&mut b, "Sortir", "un bâtiment"), sortir(vec![1]));
    });
}
