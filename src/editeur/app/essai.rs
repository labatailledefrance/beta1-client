//! L'éditeur entier, sans fenêtre ([`Banc`]) : un scénario qui a un objet de chaque genre, ses panneaux, ses boutons, ses
//! raccourcis et la souris, sur un monde vide ; puis, dans Brest, ce qui demande un terrain et des bâtiments.
//!
//! Un bouton se trouve par son texte, qu'egui garde le temps d'un essai ([`Essai::elements`]).

use beta1_common::catalogue::{Contenu, PontEnvol, Regiment};
use bevy::input::keyboard::Key;
use bevy_egui::EguiContext;
use bevy_egui::egui::{WidgetRect, WidgetType};

use super::*;
use crate::accessibilite::Accessibilite;
use crate::app::essai::{Banc, brest, catalogue, dans_un_fil, ordre, un_endroit};
use crate::chargement::ChargementRes;
use crate::commandement::tests::BREST;
use crate::editeur::batiments::DEGATS;
use crate::editeur::document::SCENARIO_VIDE;
use crate::editeur::placement;
use crate::lancement::{Lancement, Mode};

const CTRL: (KeyCode, Key) = (KeyCode::ControlLeft, Key::Control);
const MAJ: (KeyCode, Key) = (KeyCode::ShiftLeft, Key::Shift);
/// Largeur (pixels) où tient la palette, à gauche.
const PALETTE: f32 = 250.0;

/// Un objet de chaque genre autour de [`BREST`] (146500, 6837500), dont un que le serveur ne connaît pas et ce qui est à
/// bord d'un navire.
const SCENARIO: &str = r#"[scenario]
graine = 1
tiles_actives = [{ zone = "LAMB93", x = [146, 146], y = [6837, 6837] }]
sans_zombie = [{ zone = "LAMB93", x = [146, 147], y = [6837, 6837] }]

# Le groupe de tête.
[[scenario.groupes]]
zone = "LAMB93"
x = 146500.0
y = 6837500.0
membres = ["vbci", "fusilier"]
regiment = "rima-2"

[[scenario.groupes]]
zone = "LAMB93"
x = 146440.0
y = 6837500.0
membres = ["char-inconnu"]
rayon_degage = 30.0

[[scenario.groupes]]
zone = "LAMB93"
x = 146700.0
y = 6837400.0
membres = ["fusilier"]
a_bord = "eda-r-1"

[[scenario.formations]]
formation = "section"
zone = "LAMB93"
x = 146500.0
y = 6837580.0
cap = 90.0

[[scenario.aeronefs]]
zone = "LAMB93"
x = 146560.0
y = 6837500.0
type = "nh90-caiman-tth"
carburant = 0.5
patrouille = "caiman"

[[scenario.aeronefs]]
zone = "LAMB93"
x = 146700.0
y = 6837400.0
type = "nh90-caiman-tth"
pont = "ferry"

[[scenario.depots]]
zone = "LAMB93"
x = 146440.0
y = 6837560.0
rayon = 50.0
stocks = { "f-34" = 100.0, "ressource-inconnue" = 1.0 }

[[scenario.constructions]]
zone = "LAMB93"
x = 146500.0
y = 6837440.0
type = "hesco"

[[scenario.constructions]]
zone = "LAMB93"
x = 146500.0
y = 6837440.0
type = "hesco"
niveau = 1

[[scenario.constructions]]
zone = "LAMB93"
x = 146520.0
y = 6837440.0
type = "conteneur"
cap = 45.0

[[scenario.navires]]
zone = "LAMB93"
x = 146700.0
y = 6837400.0
type = "ferry"
nom = "ferry"
nom_affiche = "Le Transbordeur"
stocks = { "f-34" = 1000.0 }
aviation = { "f-34" = 500.0 }
colons = 12
groupe = "transports"

[[scenario.navires]]
zone = "LAMB93"
x = 146700.0
y = 6837400.0
type = "eda-r"
nom = "eda-r-1"
a_bord = "ferry"

[[scenario.batiments.ajoutes]]
latitude = 48.4008853
longitude = -4.4885878
cap = 90.0 # vers l'est
longueur = 8.0
largeur = 12.0
hauteur = 6.0

[[scenario.batiments.ajoutes]]
latitude = 48.4009194
longitude = -4.4880498
contour = [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [0.0, 8.0], [-5.0, 5.0]]
hauteur = 9.0
toit = 2.0
etages = 3
nature = "Une nature inconnue"
leger = true

[[scenario.batiments.supprimes]]
zone = "LAMB93"
x = 146580.0
y = 6837560.0
batiment = 301499771

[[scenario.batiments.endommages]]
zone = "LAMB93"
x = 146600.0
y = 6837560.0
batiment = 301499772
degats = 0.6

[[scenario.poches]]
zone = "LAMB93"
x = 146620.0
y = 6837560.0
nom = "Mairie"
batiment = 301499773
survivants = 40
stocks = { "f-34" = 100.0 }

[[scenario.fob]]
zone = "LAMB93"
x = 146400.0
y = 6837500.0
nom = "FOB Penfeld"

[[scenario.lieux]]
zone = "LAMB93"
x = 146400.0
y = 6837450.0
categorie = "musees"
nom = "Musée des phares"
"#;

/// Le contenu du serveur : celui des essais du jeu, des formations et un régiment, et un ferry qui porte tout.
fn contenu() -> Catalogue {
    let mut c: Contenu = catalogue().contenu().clone();
    c.formations = placement::tests::catalogue().formations().to_vec();
    c.regiments = vec![Regiment { id: "rima-2".into(), moral: 1.0, debandade: 1.0, commandement: None }];
    let ferry = c.navires.iter_mut().find(|n| n.id == "ferry").unwrap();
    ferry.embarcations = 1;
    ferry.charge = 2_000_000.0;
    ferry.pont = Some(PontEnvol { hauteur: 15.0, spots: vec![[0.0, 0.0]], avions: false });
    Catalogue::new(c).unwrap()
}

/// Ce qu'egui montre et qui se nomme : un bouton, un champ, une étiquette.
#[derive(Debug)]
struct Element {
    texte: String,
    genre: WidgetType,
    /// Son milieu (pixels).
    ou: Vec2,
    actif: bool,
    /// Dans une fenêtre ou une liste déroulante, par-dessus les panneaux.
    devant: bool,
}

impl Element {
    fn se_presse(&self) -> bool {
        self.actif && !matches!(self.genre, WidgetType::Label | WidgetType::TextEdit)
    }
}

/// Un champ de saisie.
enum Champ {
    /// La recherche de la palette, à gauche.
    Palette,
    /// Le premier du panneau de droite.
    Premier,
    /// Le dernier du panneau de droite.
    Dernier,
}

/// L'éditeur en marche, sur un fichier d'un mod d'essai.
struct Essai {
    b: Banc,
    chemin: PathBuf,
}

impl Essai {
    /// Écrit `texte` dans un mod à soi, et l'ouvre. Le serveur n'a pas encore répondu.
    fn ouvrir(nom: &str, texte: &str) -> Essai {
        let d = std::env::temp_dir().join(format!("lbdf-editeur-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("scenarios")).unwrap();
        std::fs::write(d.join("mod.toml"), "id = \"essai\"\n").unwrap();
        let chemin = d.join("scenarios/essai.toml");
        std::fs::write(&chemin, texte).unwrap();
        let (fichier, doc) = (chemin.clone(), Document::lire(texte).unwrap());
        let mut b = Banc::new(Mode::Editeur, Lancement::Direct, |app| {
            crate::editeur::ajouter(app, fichier, texte.to_owned(), doc);
        });
        b.images(5, "éditeur, avant l'accueil");
        let mut e = Essai { b, chemin };
        // egui ne garde les textes de ses éléments que pour les montrer ; une section s'ouvre aussitôt.
        e.egui().all_styles_mut(|s| {
            s.debug.show_interactive_widgets = true;
            s.animation_time = 0.0;
        });
        e
    }

    fn egui(&mut self) -> egui::Context {
        let monde = self.b.app.world_mut();
        let mut q = monde.query_filtered::<&mut EguiContext, With<PrimaryEguiContext>>();
        q.single_mut(monde).unwrap().get_mut().clone()
    }

    fn ed(&self) -> &Edition {
        self.b.monde().resource::<Edition>()
    }

    fn texte(&self) -> String {
        self.ed().doc.texte()
    }

    /// Nombre d'objets d'un genre.
    fn combien(&self, genre: Genre) -> usize {
        self.ed().doc.objets().iter().filter(|o| o.id.genre == genre).count()
    }

    fn detail(&self, id: Id) -> &Detail {
        &self.ed().doc.objet(id).unwrap().detail
    }

    /// Choisit ces objets, et laisse le panneau les montrer.
    fn choisir(&mut self, ids: &[Id]) {
        self.b.app.world_mut().resource_mut::<Edition>().selection = ids.to_vec();
        self.b.images(3, &format!("{ids:?} choisis"));
    }

    /// Ce qu'egui montre, de haut en bas.
    fn elements(&mut self) -> Vec<Element> {
        let ctx = self.egui();
        let zoom = ctx.zoom_factor();
        let mut v: Vec<Element> = ctx.viewport(|vue| {
            let tous = &vue.prev_pass.widgets;
            let element = |r: &WidgetRect| {
                let i = tous.info(r.id)?;
                let milieu = r.interact_rect.center();
                Some(Element {
                    texte: i.label.clone().or_else(|| i.current_text_value.clone()).unwrap_or_default(),
                    genre: i.typ,
                    ou: Vec2::new(milieu.x, milieu.y) * zoom,
                    actif: r.enabled,
                    devant: r.layer_id.order != egui::Order::Background,
                })
            };
            let visibles = tous.layers().flat_map(|(_, r)| r).filter(|r| r.interact_rect.is_positive());
            visibles.filter_map(element).collect()
        });
        v.sort_by(|a, b| a.ou.y.total_cmp(&b.ou.y).then(a.ou.x.total_cmp(&b.ou.x)));
        v
    }

    /// Clique sur le bouton, la case, la liste ou l'entrée `texte` : par-dessus les panneaux s'il y en a un, sinon le
    /// plus bas.
    fn presser(&mut self, texte: &str) {
        let tous = self.elements();
        let nomme = tous.iter().filter(|e| e.se_presse() && e.texte == texte);
        let Some(e) = nomme.max_by_key(|e| e.devant) else {
            let connus: Vec<&str> = tous.iter().filter(|e| e.se_presse()).map(|e| e.texte.as_str()).collect();
            panic!("rien à presser qui dise « {texte} » : {connus:?}");
        };
        self.b.clic(MouseButton::Left, e.ou, texte);
        self.b.images(3, texte);
    }

    /// Clique dans un champ de saisie, et y tape.
    fn saisir(&mut self, champ: Champ, texte: &str) {
        let tous = self.elements().into_iter().filter(|e| e.genre == WidgetType::TextEdit);
        let (a_gauche, mut a_droite): (Vec<_>, Vec<_>) = tous.partition(|e| e.ou.x < PALETTE);
        let e = match champ {
            Champ::Palette => a_gauche.into_iter().next(),
            Champ::Premier => a_droite.into_iter().next(),
            Champ::Dernier => a_droite.pop(),
        };
        let e = e.expect("un champ de saisie");
        self.b.clic(MouseButton::Left, e.ou, "champ de saisie");
        self.b.taper(texte, "saisie");
        self.b.images(2, "saisie");
    }

    /// Ctrl et une touche.
    fn ctrl(&mut self, k: KeyCode) {
        self.b.tenir(CTRL, "Ctrl", |b| b.touche(k, "Ctrl"));
        self.b.images(1, "Ctrl");
    }

    /// Annule tout ce qu'on a fait au scénario : rien n'a échappé à l'historique.
    fn revenir(&mut self, quand: &str, depart: &str) {
        for _ in 0..20 {
            if self.texte() == depart {
                return;
            }
            self.ctrl(KeyCode::KeyZ);
        }
        panic!("{quand} : annuler ne rend pas le scénario de départ\n{}", self.texte());
    }

    /// Clique dans le monde, en `p`.
    fn clic(&mut self, bouton: MouseButton, p: Pos, quand: &str) {
        let ou = self.b.a_l_ecran(p);
        self.b.clic(bouton, ou, quand);
        self.b.images(2, quand);
    }

    /// Ce que dit le bas de l'écran.
    fn message(&self) -> &str {
        self.ed().message.as_ref().map_or("", |m| m.0.as_str())
    }
}

/// L'objet de ce genre et de ce rang.
fn id(genre: Genre, rang: usize) -> Id {
    Id { genre, rang }
}

/// Les panneaux montrent chaque objet, seul puis avec tous les autres, sans toucher au scénario.
fn montrer_chacun(e: &mut Essai) {
    let ids: Vec<Id> = e.ed().doc.objets().iter().map(|o| o.id).collect();
    let absents: Vec<Genre> = Genre::TOUS.into_iter().filter(|g| ids.iter().all(|i| i.genre != *g)).collect();
    assert!(absents.is_empty(), "genres que le scénario d'essai n'a pas : {absents:?}");
    for id in &ids {
        e.choisir(&[*id]);
        assert_eq!(e.texte(), SCENARIO, "montrer {id:?} a changé le scénario");
    }
    for (echelle, quand) in [(0.05, "de près"), (4.0, "de haut"), (60.0, "sur la carte"), (12_000.0, "le globe")] {
        e.b.regarder(BREST, echelle, quand);
    }
    e.b.regarder(BREST, 0.5, "de retour");
    e.ctrl(KeyCode::KeyA);
    assert_eq!(e.ed().selection, ids, "Ctrl+A choisit tout");
    e.b.dessiner(2, "tout est choisi");
    assert_eq!(e.texte(), SCENARIO, "tout choisir a changé le scénario");
}

/// Les boutons du panneau de droite changent l'objet choisi, et annuler le rend.
fn retoucher(e: &mut Essai) {
    let tete = id(Genre::Groupe, 0);
    let membres = |e: &Essai| match e.detail(tete) {
        Detail::Groupe { membres, .. } => membres.join(" "),
        d => panic!("{d:?}"),
    };
    // Choisi dans la liste : la vue y va.
    e.presser("VBCI + 1");
    assert_eq!(e.ed().selection, [tete]);
    e.presser("Ajouter un membre…");
    e.presser("Mitrailleur");
    assert_eq!(membres(e), "vbci fusilier mitrailleur");
    e.presser("↑");
    assert_eq!(membres(e), "vbci mitrailleur fusilier", "le dernier monte");
    e.presser("Rayon dégagé (m)");
    assert!(matches!(e.detail(tete), Detail::Groupe { rayon_degage: Some(_), .. }));
    e.presser("Dupliquer");
    assert_eq!((e.combien(Genre::Groupe), e.ed().selection.as_slice()), (4, &[id(Genre::Groupe, 3)][..]));
    e.presser("Supprimer");
    assert_eq!((e.combien(Genre::Groupe), e.ed().selection.len()), (3, 0));
    e.revenir("un groupe", SCENARIO);

    // Une section : son chef et ses trois groupes, à leur place, que l'on choisit d'un bloc.
    e.choisir(&[id(Genre::Formation, 0)]);
    e.presser("Décomposer");
    assert_eq!((e.combien(Genre::Formation), e.combien(Genre::Groupe)), (3, 4), "{}", e.message());
    assert_eq!(e.ed().selection.len(), 4);
    e.revenir("une section décomposée", SCENARIO);

    e.choisir(&[id(Genre::Degats, 0)]);
    e.presser(DEGATS[2].0);
    assert!(matches!(e.detail(id(Genre::Degats, 0)), Detail::Degats { part, .. } if *part == 1.0));
    e.revenir("un bâtiment effondré", SCENARIO);

    // R tourne l'objet d'un seizième de tour ; à plusieurs, le bloc.
    e.choisir(&[tete]);
    e.b.touche(KeyCode::KeyR, "tourner");
    assert_eq!(e.ed().doc.objet(tete).unwrap().cap, 337.5);
    e.choisir(&[tete, id(Genre::Aeronef, 0)]);
    e.b.tenir(MAJ, "tourner", |b| b.touche(KeyCode::KeyR, "tourner"));
    assert_eq!(e.ed().doc.objet(tete).unwrap().cap, 0.0, "il revient");
    assert_ne!(e.ed().doc.objet(tete).unwrap().lieu.y, 6_837_500.0, "et tourne autour du milieu du bloc");
    e.revenir("tourner", SCENARIO);
}

/// La souris dans le monde : survoler, glisser, choisir au rectangle, poser un objet de la palette, coller.
fn a_la_souris(e: &mut Essai) {
    let (tete, helico) = (id(Genre::Groupe, 0), id(Genre::Aeronef, 0));
    e.b.regarder(BREST, 0.5, "à la souris");
    e.choisir(&[]);
    let ou = e.b.a_l_ecran(BREST);
    e.b.pointer(ou, "survol");
    assert_eq!(e.ed().survol, Some(tete));

    // Glissé, il suit le curseur ; la carte ne bouge pas.
    let cible = BREST.offset([10.0, -30.0]);
    let trajet = [ou, e.b.a_l_ecran(cible)];
    e.b.glisser(MouseButton::Left, trajet, "glisser");
    let arrivee = pos_de(e.ed().doc.objet(tete).unwrap().lieu).unwrap();
    assert!(arrivee.distance(cible) < 2.0, "{arrivee:?} au lieu de {cible:?}");
    let centre = e.b.monde().resource::<VueRes>().0.as_ref().unwrap().centre;
    assert!(centre.distance(BREST) < 0.1, "la carte a suivi : {centre:?}");
    e.revenir("glisser", SCENARIO);

    // Un objet de la sélection emmène les autres.
    e.choisir(&[tete, helico]);
    let ou_est = |e: &Essai, i: Id| pos_de(e.ed().doc.objet(i).unwrap().lieu).unwrap();
    let (d, avant) = ([20.0, -20.0], [tete, helico].map(|i| ou_est(e, i)));
    let trajet = [ou, e.b.a_l_ecran(BREST.offset(d))];
    e.b.glisser(MouseButton::Left, trajet, "glisser la sélection");
    assert_eq!(e.ed().selection, [tete, helico]);
    for (i, p) in [tete, helico].into_iter().zip(avant) {
        assert!(ou_est(e, i).distance(p.offset(d)) < 2.0, "{i:?} : {:?} depuis {p:?}", ou_est(e, i));
    }
    e.revenir("glisser la sélection", SCENARIO);

    // Un rectangle prend le groupe et l'hélicoptère ; Maj + clic en retire un.
    let coins = [[-30.0, 30.0], [80.0, -30.0]].map(|d| e.b.a_l_ecran(BREST.offset(d)));
    e.b.tenir(MAJ, "rectangle", |b| b.glisser(MouseButton::Left, coins, "rectangle"));
    assert_eq!(e.ed().selection, [tete, helico]);
    e.b.tenir(MAJ, "retirer", |b| b.clic(MouseButton::Left, ou, "retirer"));
    assert_eq!(e.ed().selection, [helico]);

    // Copié, collé sous le curseur.
    e.ctrl(KeyCode::KeyC);
    let ici = BREST.offset([0.0, -100.0]);
    let sous = e.b.a_l_ecran(ici);
    e.b.pointer(sous, "coller");
    e.ctrl(KeyCode::KeyV);
    let colle = pos_de(e.ed().doc.objet(id(Genre::Aeronef, 2)).expect("la copie").lieu).unwrap();
    assert!(colle.distance(ici) < 2.0, "{colle:?} au lieu de {ici:?}");
    e.b.touche(KeyCode::Delete, "supprimer");
    assert_eq!(e.combien(Genre::Aeronef), 2);
    e.revenir("coller", SCENARIO);

    // Un type cherché dans la palette se pose à chaque clic, jusqu'au clic droit.
    e.saisir(Champ::Palette, "vbci");
    assert_eq!(e.ed().filtre, "vbci");
    e.presser("VBCI");
    assert!(matches!(&e.ed().outil, Outil::Poser(Detail::Groupe { membres, .. }) if membres == &["vbci"]));
    for (k, d) in [[-40.0, -60.0], [40.0, -60.0]].into_iter().enumerate() {
        e.clic(MouseButton::Left, BREST.offset(d), "poser");
        assert_eq!(e.combien(Genre::Groupe), 4 + k);
    }
    e.clic(MouseButton::Right, BREST, "lâcher l'outil");
    assert_eq!(e.ed().outil, Outil::Choisir);
    e.revenir("poser", SCENARIO);
}

/// Le fichier : enregistré, changé par un autre, relu ; et le menu qu'on ne prend pas sans prévenir.
fn sur_le_disque(e: &mut Essai) {
    let lire = |e: &Essai| std::fs::read_to_string(&e.chemin).unwrap();
    e.choisir(&[id(Genre::Groupe, 0)]);
    e.b.touche(KeyCode::KeyR, "tourner");
    assert!(e.ed().modifie());
    e.presser("Menu principal");
    assert!(e.ed().quitter, "il prévient");
    e.presser("Annuler");
    assert!(!e.ed().quitter);
    e.ctrl(KeyCode::KeyS);
    assert_eq!((lire(e), e.ed().modifie()), (e.texte(), false), "{}", e.message());

    // Un autre l'écrit entre-temps : rien ne se perd sans qu'on le dise.
    let autre = format!("{SCENARIO}\n# Une ligne d'un autre éditeur.\n");
    std::fs::write(&e.chemin, &autre).unwrap();
    e.ctrl(KeyCode::KeyS);
    e.presser("Annuler");
    assert_eq!((lire(e), e.ed().conflit.is_none()), (autre.clone(), true));
    e.ctrl(KeyCode::KeyS);
    e.presser("Écraser");
    assert_eq!((lire(e), e.ed().conflit.is_none()), (e.texte(), true));
    std::fs::write(&e.chemin, &autre).unwrap();
    e.presser("Relire le fichier");
    assert_eq!(e.texte(), autre, "{}", e.message());
    e.presser("Annuler");
    assert_ne!(e.texte(), autre, "on revient à ce qu'on avait écrit");

    // Les constructions choisies font un plan de pose du mod.
    e.choisir(&[id(Genre::Construction, 0), id(Genre::Construction, 1), id(Genre::Construction, 2)]);
    e.saisir(Champ::Dernier, "poste-d-essai");
    e.presser("Enregistrer");
    let plan = plan::chemin(&e.chemin, "poste-d-essai");
    let plan = std::fs::read_to_string(&plan).unwrap_or_else(|x| panic!("{} : {x} : {}", plan.display(), e.message()));
    assert_eq!(plan.matches("hesco").count(), 2, "{plan}");
}

#[test]
fn l_editeur_montre_et_retouche_tout() {
    dans_un_fil(|| {
        let mut e = Essai::ouvrir("tout", SCENARIO);
        e.b.ouvrir(&contenu());
        e.b.images(10, "éditeur");
        ordre::verifier("éditeur", e.b.monde());
        e.b.dessiner(5, "éditeur");
        montrer_chacun(&mut e);
        retoucher(&mut e);
        a_la_souris(&mut e);
        sur_le_disque(&mut e);
        std::fs::remove_dir_all(e.chemin.ancestors().nth(2).unwrap()).unwrap();
    });
}

/// Un bâtiment de la BD TOPO près de `centre`, et un point qui est dedans.
fn un_batiment(t: &Terrain, centre: Pos) -> (Pos, u64) {
    let bati = t.bati(centre.tile).expect("les bâtiments de la tile");
    let dedans = bati.bats.iter().filter_map(|b| {
        let p = pos_de(Touche::new(centre.tile, b)?.lieu)?;
        (t.batiment_vise(p)?.1.id == b.id).then_some((p, b.id))
    });
    dedans.min_by(|a, b| a.0.distance(centre).total_cmp(&b.0.distance(centre))).expect("un bâtiment")
}

/// Un monument à la place du bâtiment désigné : abandonné ; puis nommé, habillé d'un modèle du serveur, enregistré dans le
/// mod, et rouvert par la liste.
fn un_monument(e: &mut Essai, batiment: u64) {
    let regle = |e: &Essai| e.b.monde().resource::<Atelier>().regle().cloned();
    e.presser("Le remplacer par un monument");
    let m = regle(e).expect("un monument à régler");
    assert_eq!((m.batiments.as_slice(), m.loin), (&[batiment][..], false));
    e.presser("Visible jusqu'à l'horizon");
    assert!(regle(e).is_some_and(|m| m.loin));
    e.presser("Abandonner les changements");
    assert_eq!(regle(e), None);

    e.presser("Le remplacer par un monument");
    e.saisir(Champ::Premier, "phare-d-essai");
    e.saisir(Champ::Dernier, "griff");
    e.presser("griffon");
    let m = regle(e).unwrap();
    assert_eq!((m.id.as_str(), m.modele.as_str()), ("phare-d-essai", "griffon"));
    e.b.regarder(BREST, 0.25, "un monument");
    e.presser("Enregistrer");
    let fichier = e.chemin.ancestors().nth(2).unwrap().join("monuments/phare-d-essai.toml");
    assert!(fichier.is_file(), "{} : {}", fichier.display(), e.message());
    e.presser("Fermer");
    assert_eq!(regle(e), None);

    e.presser("Monuments du mod (1)");
    e.presser("phare-d-essai");
    assert_eq!(regle(e), Some(m), "tel qu'on l'a enregistré");
    let cap = e.elements().into_iter().rfind(|x| x.genre == WidgetType::DragValue).expect("son cap");
    e.b.glisser(MouseButton::Left, [cap.ou, cap.ou + Vec2::X * 40.0], "tourner");
    e.b.images(2, "tourner");
    assert_ne!(regle(e).unwrap().cap, 0);
    e.presser("✕");
    assert!(regle(e).is_some_and(|m| m.batiments.is_empty()));
    e.presser(&format!("Remplacer aussi le bâtiment choisi ({batiment})"));
    assert_eq!(regle(e).unwrap().batiments, [batiment]);
    e.presser("Abandonner les changements");
    assert_eq!(regle(e), None);
}

/// Les réglages d'accessibilité valent aussi dans l'éditeur (C-08) : échelle, contraste élevé et OpenDyslexic, puis sans.
fn accessible(e: &mut Essai) {
    let mut regler = |a: Accessibilite| {
        e.b.app.world_mut().insert_resource(a);
        e.b.images(5, "accessibilité");
        let ctx = e.egui();
        let police = ctx.fonts(|f| f.definitions().font_data.contains_key("opendyslexic"));
        (ctx.zoom_factor(), ctx.global_style().visuals.panel_fill, police)
    };
    let sans = regler(Accessibilite::default());
    assert_eq!((sans.0, sans.2), (1.0, false));
    let avec = regler(Accessibilite { dyslexie: true, contraste: true, echelle: 110, ..default() });
    assert_eq!(avec, (1.1, egui::Color32::BLACK, true));
    assert_eq!(regler(Accessibilite::default()), sans);
}

#[test]
fn l_editeur_dans_brest() {
    let Some(tiles) = brest::publication() else { return };
    dans_un_fil(move || {
        let donnees = brest::Donnees::servir(tiles);
        crate::reseau::tests::servir_depuis(&donnees.url);
        let mut e = Essai::ouvrir("brest", SCENARIO_VIDE);
        e.b.accueillir(brest::PUBLICATION, &contenu());
        e.b.attendre("chargement", |m| m.resource::<ChargementRes>().0.ferme);
        e.b.regarder(BREST, 0.25, "Brest");

        // Un bâtiment désigné d'un clic : retiré, endommagé, habité, remplacé par un monument.
        let (p, batiment) = un_batiment(e.b.monde().resource::<Terrain>(), BREST);
        e.clic(MouseButton::Left, p, "désigner");
        assert_eq!(e.ed().batiment.as_ref().map(|b| b.batiment), Some(batiment));
        for (bouton, genre) in [
            ("Le retirer", Genre::Retrait),
            (DEGATS[1].0, Genre::Degats),
            ("Y mettre une poche de survivants", Genre::Poche),
        ] {
            e.presser(bouton);
            assert_eq!(e.ed().selection, [id(genre, 0)], "{bouton}");
            let o = e.ed().doc.objet(id(genre, 0)).unwrap();
            assert_eq!(o.detail.batiment(), Some(batiment), "{bouton}");
            e.b.regarder(BREST, 0.25, bouton);
            e.revenir(bouton, SCENARIO_VIDE);
        }
        un_monument(&mut e, batiment);
        accessible(&mut e);
        e.b.regarder(BREST, 0.25, "de retour");

        // Une construction là où le serveur la prendrait, puis une rangée d'un glisser.
        let place = un_endroit(e.b.monde().resource::<Terrain>(), BREST, true, 6);
        e.saisir(Champ::Palette, "hesco");
        e.presser("construction-hesco");
        e.clic(MouseButton::Left, place, "poser");
        assert_eq!(e.combien(Genre::Construction), 1, "{}", e.message());
        let rangee = [[-8.0, 6.0], [8.0, 6.0]].map(|d| e.b.a_l_ecran(place.offset(d)));
        e.b.glisser(MouseButton::Left, rangee, "poser à la chaîne");
        let posees = e.combien(Genre::Construction);
        assert!(posees > 8, "{posees} constructions : {}", e.message());
        e.b.dessiner(3, "une rangée");
        e.ctrl(KeyCode::KeyS);
        let ecrit = Document::lire(&std::fs::read_to_string(&e.chemin).unwrap()).unwrap();
        assert_eq!(ecrit.objets().len(), posees, "{}", e.message());
        std::fs::remove_dir_all(e.chemin.ancestors().nth(2).unwrap()).unwrap();
    });
}
