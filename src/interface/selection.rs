//! Panneau de sélection : cartes des unités choisies, santé, ordre en cours, fiches des contenants (qui est dedans) ;
//! rien de choisi, celle du bâtiment ou de la construction qu'on a cliqué ([`crate::edifice`]).

use super::cargaison::{Deplies, Noeuds, arbre};
use super::renvois::mener;
#[allow(unused_imports)]
use super::*;
use crate::apercus::{Sujet, vignette};
use crate::cargaison::{self, Contenu, Mots, Porteur};
use crate::colons::DesChoisis;
use crate::commandement::Contenant;
use crate::commandement::navires::{Bord, cartes_navires};
use crate::commandement::trains::cartes_trains;
use crate::communes::CommunesRes;
use crate::edifice::{self, Description, Edifice};
use crate::encyclopedie::{Entree, Rubrique, entree};
use crate::fumee::Foyers;
use crate::organigramme::arbre::Noeud;
use crate::renvois;
use crate::symboles::{Symbole, Symboles};
use crate::terrain::Terrain;
use beta1_common::catalogue::IdCommandement;
use beta1_common::geo::Pos;
use beta1_common::protocol::{Tache, UniteVue};

#[derive(Component)]
pub(super) struct CarteSel(pub(super) Vec<u32>);

/// Modèle du panneau de sélection : reconstruit quand il change.
#[derive(Default, PartialEq)]
pub(super) struct ModeleSelection {
    pub(super) cartes: Vec<Carte>,
    /// Santé des personnes choisies.
    pub(super) sante: Option<commandement::ResumeSante>,
    /// Ce que leur fait la fumée d'un incendie (A-06).
    pub(super) fumee: Option<String>,
    /// Provisions des soldats choisis (D-05).
    pub(super) provisions: Option<crate::inventaire::Resume>,
    /// Attelages et avaries des véhicules choisis.
    pub(super) vehicules: Option<crate::depannage::Etat>,
    /// Camp d'entraînement où sont les choisies, et ce qu'elles peuvent y apprendre (G-06).
    pub(super) instruction: Option<crate::instruction::Etat>,
    /// Nom de l'ordre en cours ; son détail (distance, durée) change en marche
    /// et se met à jour en place, sans reconstruire le panneau.
    pub(super) ordre: Option<&'static str>,
    /// Nom de la formation choisie, si la sélection en est une (D-01).
    pub(super) formation: Option<String>,
    /// Ce qui commande les choisies, du plus proche au sommet (D-01).
    pub(super) hierarchie: Vec<Superieur>,
    /// Qui commande leur régiment (H-03).
    pub(super) controle: Option<verrou::Controle>,
    /// Couleur de qui commande seul toutes les choisies (H-03).
    pub(super) joueur: Option<u16>,
    /// Formations à bord des navires choisis (G-06).
    pub(super) a_bord: Option<String>,
    /// Colons des navires choisis (A-15).
    pub(super) colons: DesChoisis,
    /// Cales des navires choisis, wagons des trains, et leur liaison de fret (D-03).
    pub(super) fret: Option<crate::fret::Etat>,
    /// Port où est le seul navire choisi, gare où est le seul train (A-18).
    pub(super) quai: Option<String>,
    /// Il est à portée des zombies, contre la terre (G-02).
    pub(super) expose: Option<&'static str>,
    /// Carburant et obus des navires choisis (G-01).
    pub(super) soutes: Option<crate::soutes::Etat>,
    /// Le seul choisi, s'il a un contenu à montrer ([`crate::contenu`]).
    pub(super) porteur: Option<u32>,
    /// Ce qu'on dit du bâtiment ou de la construction qu'on a ouvert, rien d'autre n'étant choisi.
    pub(super) edifice: Option<Description>,
    /// Qui y est, ou à bord du seul véhicule ou aéronef choisi.
    pub(super) fiche: Option<commandement::Fiche>,
    /// Qui vit dans le bâtiment ouvert, en mots : ses colons, ou les survivants qui s'y tiennent ; vide : personne.
    pub(super) habitants: String,
    /// Formations qu'on peut lever parmi eux, si ce sont des colons (A-18).
    pub(super) levables: Vec<crate::mobilisation::Levable>,
}

/// Un échelon au-dessus de la sélection : son nom, et la formation qu'un clic choisit ; `None` : un commandement, qui range
/// sans se commander.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Superieur {
    nom: String,
    formation: Option<u32>,
}

/// Lignes au plus de la fiche d'un contenant.
pub(super) const FICHE_LIGNES: usize = 12;

/// Bouton de la fiche d'un contenant : ce que fait un clic.
#[derive(Component, Clone)]
pub(super) enum BoutonFiche {
    /// Envoie ces ordres ; le nom de l'action pour la confirmation.
    Ordres(Vec<(Vec<u32>, Consigne)>, &'static str),
    /// Choisit cette unité (occupant d'un bâtiment : elle est dans le monde, à sa porte).
    Choisir(u32),
    /// Choisit cette formation entière, au-dessus de la sélection.
    Formation(u32),
    /// Commence l'ordre d'installer les colons des navires choisis, ou d'aller en chercher (A-15).
    Installer,
    /// Ouvre le panneau de fret des navires choisis (D-03).
    Fret,
    /// Ouvre le panneau de ce que ce porteur a à bord.
    Contenu(u32),
    /// Commence l'ordre de lever cette formation parmi les colons des environs (A-18).
    Mobiliser(u16),
}

/// Bouton de la fiche d'un chantier : il disparaît aussitôt, et rend ce qu'il a reçu.
const SUPPRIMER: &str = "Supprimer le chantier";

/// Formations à bord d'un navire nommées dans le panneau ; les autres sont comptées.
pub(super) const FORMATIONS_A_BORD: usize = 8;

/// Détail de l'ordre en cours (distance, durée).
#[derive(Component)]
pub(super) struct OrdreDetail;

/// Nom et détail de l'ordre en cours ; la tâche commune des choisis (`tache`) dit pourquoi ils y vont, ou ce
/// qu'ils font là où ils sont.
pub(super) fn ordre_texte(o: &OrdreEnCours, tache: Option<Tache>) -> (&'static str, String) {
    let travail = tache.filter(|t| !matches!(t, Tache::Tenir | Tache::Rejoindre)).map(crate::actions::nom_tache);
    match o {
        OrdreEnCours::Tenir if travail.is_some() => (travail.unwrap_or_default(), "sur place".to_owned()),
        OrdreEnCours::Tenir => ("Tenir", "tient sa position et se défend".to_owned()),
        OrdreEnCours::Divers => ("Divers", "ordres différents".to_owned()),
        OrdreEnCours::Appareils(nom, quoi) => (nom, (*quoi).to_owned()),
        OrdreEnCours::Patrouiller { forme, rayon } => (
            "Patrouiller",
            format!(
                "{} de {}",
                match forme {
                    beta1_common::protocol::Forme::Cercle => "cercle",
                    beta1_common::protocol::Forme::Huit => "huit",
                },
                commandement::distance(f32::from(*rayon))
            ),
        ),
        OrdreEnCours::Rejoindre { distance, secondes, route, .. } => {
            (travail.unwrap_or("Rejoindre"), commandement::trajet(*distance, *secondes, route))
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn selection(
    mut commands: Commands,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    (symboles, lieux, accostages): (Res<Symboles>, Res<crate::carte_lieux::CarteLieux>, Res<Accostages>),
    (terrain, foyers, communes): (Res<Terrain>, Res<Foyers>, Option<Res<CommunesRes>>),
    (deplies, saisie): (Res<Deplies>, Res<saisie::SaisieOrdre>),
    mut avant: Local<ModeleSelection>,
    contenu: Query<Entity, With<ContenuSelection>>,
    mut panneaux: Query<(&mut Node, Has<PanneauOrdres>), Or<(With<PanneauSelection>, With<PanneauOrdres>)>>,
    mut aide: Query<&mut Node, (With<Aide>, Without<PanneauSelection>, Without<PanneauOrdres>)>,
    mut detail: Query<&mut Text, With<OrdreDetail>>,
) {
    let change = state.is_changed() || sel.is_changed() || accostages.is_changed() || deplies.is_changed();
    if !change && !saisie.is_changed() {
        return;
    }
    let s = &state.0;
    let commune = |p| {
        let nom = communes.as_ref()?.lues()?.commune(terrain.commune(p)??)?.nom.clone();
        Some(nom)
    };
    let (m, ordre) = modele(s, &sel, (&lieux, &accostages, &foyers, &deplies), &terrain, commune);
    let vide = m.cartes.is_empty() && m.edifice.is_none();
    // Un bâtiment seul : pas d'ordres, rien n'est choisi. Couverts par une liste, ils se verraient au travers.
    let ordres_vus = !m.cartes.is_empty() && !saisie.couvre_les_ordres();
    for (mut n, ordres) in &mut panneaux {
        montrer(&mut n, if ordres { ordres_vus } else { !vide });
    }
    for mut n in &mut aide {
        montrer(&mut n, vide);
    }
    // Même panneau : seul le détail de l'ordre change, en place.
    if *avant == m && !vide {
        for mut t in &mut detail {
            if let Some((_, d)) = ordre.as_ref().filter(|(_, d)| t.0 != *d) {
                t.0.clone_from(d);
            }
        }
        return;
    }
    let Ok(racine) = contenu.single() else { return };
    commands.entity(racine).despawn_children();
    if vide {
        *avant = m;
        return;
    }
    commands.entity(racine).with_children(|p| {
        // Un bâtiment ou une construction, rien de choisi : sa fiche seule.
        if let Some(d) = &m.edifice {
            ecrire_edifice(p, d);
            if let Some(f) = &m.fiche {
                fiche(p, f, &s.unites, &m.habitants);
            }
            if !m.levables.is_empty() {
                lever(p, &m.levables);
            }
            d.stocks.iter().for_each(|x| stocks(p, x));
            return;
        }
        let des_armes = |nom: &str| renvois::de_l_arme(s.catalogue.as_ref()?, sel.textes.as_ref()?, nom);
        en_tete(p, &m, &symboles, &des_armes);
        hierarchie(p, &m.hierarchie);
        if let Some(c) = &m.controle {
            verrou::ligne(p, c);
        }
        etat(p, &m);
        if let Some((nom, detail)) = ordre {
            en_cours(p, nom, detail);
        }
        // Cartes.
        p.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(8), ..default() }).with_children(
            |g| {
                for k in &m.cartes {
                    carte(g, k, (&symboles, m.joueur), (sujet(k, s), &des_armes));
                }
            },
        );
        if let Some(n) = m.porteur {
            p.spawn(Node::default()).with_children(|l| bouton_fiche(l, "Contenu", BoutonFiche::Contenu(n)));
        }
        // Le seul véhicule ou aéronef choisi : qui est à bord.
        if let Some(f) = &m.fiche {
            fiche(p, f, &s.unites, &m.habitants);
        }
    });
    *avant = m;
}

/// Montre ou cache un panneau.
fn montrer(n: &mut Mut<Node>, visible: bool) {
    let d = if visible { Display::Flex } else { Display::None };
    if n.display != d {
        n.display = d;
    }
}

/// En-tête : le symbole du plus grand nombre, la formation choisie, combien elles sont, leurs munitions.
fn en_tete(p: &mut ChildSpawnerCommands, m: &ModeleSelection, symboles: &Symboles, des_armes: DesArmes) {
    let total: usize = m.cartes.iter().map(|k| k.nombre).sum();
    let mordues: usize = m.cartes.iter().map(|k| k.mordues).sum();
    let principal = m.cartes.iter().max_by_key(|k| k.nombre).map(|k| k.symbole).unwrap_or(Symbole::Infanterie);
    let mut sous = if total > 1 { format!("{total} unités") } else { "1 unité".to_owned() };
    if mordues > 0 {
        sous.push_str(&format!(" · {mordues} mordue{}", if mordues > 1 { "s" } else { "" }));
    }
    p.spawn(Node { column_gap: px(12), align_items: AlignItems::Center, ..default() }).with_children(|e| {
        if let Some(h) = symboles.de(principal, m.joueur) {
            e.spawn((ImageNode::new(h.clone()), Node { width: px(40), height: px(28), ..default() }));
        }
        e.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|n| {
            n.spawn(titre("Sélection", 26.0));
            // La formation choisie (D-01) : un ordre lui sera donné, que son chef décompose.
            if let Some(f) = &m.formation {
                n.spawn(texte(f.clone(), 19.0, AMI));
            }
            n.spawn(texte(sous, 19.0, DOUX));
        });
        e.spawn(Node { flex_grow: 1.0, ..default() });
        e.spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(3), ..default() }).with_children(|a| {
            for (nom, p) in commandement::munitions(&m.cartes) {
                jauge(a, &nom, p, des_armes(&nom));
            }
        });
    });
}

/// Ce qui commande les choisies, jusqu'au sommet : un bouton par formation, un simple nom par commandement ; la suite passe
/// à la ligne.
fn hierarchie(p: &mut ChildSpawnerCommands, superieurs: &[Superieur]) {
    if superieurs.is_empty() {
        return;
    }
    let rangee = Node {
        flex_wrap: FlexWrap::Wrap,
        column_gap: px(6),
        row_gap: px(3),
        align_items: AlignItems::Center,
        ..default()
    };
    p.spawn(rangee).with_children(|l| {
        l.spawn(texte("Relève de :", 17.0, DOUX));
        for (k, x) in superieurs.iter().enumerate() {
            if k > 0 {
                l.spawn(texte("›", 17.0, DOUX));
            }
            match x.formation {
                Some(f) => bouton_fiche(l, &x.nom, BoutonFiche::Formation(f)),
                None => {
                    l.spawn(texte(x.nom.clone(), 17.0, PAPIER));
                }
            }
        }
    });
}

/// Ce qu'on sait des choisis, une ligne ou un bloc par sujet : bord, soutes, santé, inventaire, véhicules, instruction.
fn etat(p: &mut ChildSpawnerCommands, m: &ModeleSelection) {
    // Formations à bord des navires choisis (G-06) : ce qu'une navette en débarquera.
    if let Some(noms) = &m.a_bord {
        p.spawn(texte(format!("À bord : {noms}"), 17.0, PAPIER));
    }
    colons(p, m.colons);
    if let Some(danger) = m.expose {
        p.spawn(texte(danger, 17.0, CUIVRE));
    }
    navires(p, m.quai.as_deref(), m.fret.as_ref(), m.soutes.as_ref());
    sante(p, m.sante.as_ref(), m.fumee.as_deref());
    // Inventaire des soldats (D-05) : en cuivre si une provision est épuisée.
    if let Some(i) = &m.provisions {
        p.spawn(texte(format!("Inventaire : {}", i.texte), 17.0, if i.epuise { CUIVRE } else { PAPIER }));
    }
    if let Some(e) = &m.vehicules {
        vehicules(p, e);
    }
    if let Some(e) = &m.instruction {
        instruire(p, e);
    }
}

/// L'ordre en cours : son nom et son détail, seul à changer en place ([`OrdreDetail`]).
fn en_cours(p: &mut ChildSpawnerCommands, nom: &'static str, detail: String) {
    p.spawn((
        Node { padding: UiRect::axes(px(10), px(4)), column_gap: px(10), border: UiRect::left(px(3)), ..default() },
        BackgroundColor(ACTIF),
        BorderColor::all(AMI),
    ))
    .with_children(|b| {
        b.spawn(texte("Ordre", 19.0, DOUX));
        b.spawn(texte(nom, 19.0, AMI));
        b.spawn(Node { flex_grow: 1.0, ..default() });
        b.spawn((OrdreDetail, texte(detail, 19.0, DOUX)));
    });
}

/// Colons des navires choisis, et le bouton qui les installe ou va en chercher (A-15).
fn colons(p: &mut ChildSpawnerCommands, choisis: DesChoisis) {
    let Some(bouton) = choisis.bouton() else { return };
    p.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|l| {
        if choisis.nombre > 0 {
            l.spawn(texte(format!("À bord : {}", crate::colons::en_mots(choisis.nombre)), 17.0, PAPIER));
        }
        bouton_fiche(l, bouton, BoutonFiche::Installer);
    });
}

/// Où est le navire choisi (`quai`), et ce que les navires choisis ont à bord : cales et ordre de fret, puis carburant,
/// obus et munitions de bord, en cuivre s'ils manquent de carburant.
fn navires(
    p: &mut ChildSpawnerCommands,
    quai: Option<&str>,
    fret: Option<&crate::fret::Etat>,
    soutes: Option<&crate::soutes::Etat>,
) {
    if let Some(t) = quai {
        p.spawn(texte(t.to_owned(), 17.0, PAPIER));
    }
    if let Some(x) = fret {
        cales(p, x);
    }
    let Some(x) = soutes else { return };
    if let Some((t, avarie)) = &x.coque {
        p.spawn(texte(t.clone(), 17.0, if *avarie { CUIVRE } else { PAPIER }));
    }
    if let Some(t) = &x.carburant {
        // Jamais par la seule couleur (C-08).
        let t = if x.bas { format!("{t} · bas") } else { t.clone() };
        p.spawn(texte(t, 17.0, if x.bas || x.attend && !x.avarie { CUIVRE } else { PAPIER }));
    }
    for t in x.obus.iter().chain(&x.armes) {
        p.spawn(texte(t.clone(), 17.0, PAPIER));
    }
}

/// Les cales des navires choisis, ce qu'il y a de plus lourd dedans, et le bouton de leur ordre de fret.
fn cales(p: &mut ChildSpawnerCommands, x: &crate::fret::Etat) {
    p.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|l| {
        l.spawn(texte(x.cales.clone(), 17.0, PAPIER));
        bouton_fiche(l, "Fret", BoutonFiche::Fret);
    });
    if !x.contenu.is_empty() {
        p.spawn(texte(x.contenu.clone(), 17.0, DOUX));
    }
}

/// Ce que la fumée fait aux unités choisies ; santé des personnes : jauges moyennes, états.
fn sante(p: &mut ChildSpawnerCommands, x: Option<&commandement::ResumeSante>, fumee: Option<&str>) {
    if let Some(t) = fumee {
        p.spawn(texte(t.to_owned(), 17.0, CUIVRE));
    }
    let Some(x) = x else { return };
    p.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: px(14), row_gap: px(3), ..default() }).with_children(|g| {
        for &(nom, pourcent, haute_mauvaise) in &x.jauges {
            jauge_sante(g, nom, pourcent, haute_mauvaise);
        }
    });
    if !x.etats.is_empty() {
        let t: Vec<String> = x.etats.iter().map(|(nom, n)| format!("{n} {nom}")).collect();
        p.spawn(texte(t.join(" · "), 17.0, CUIVRE));
    }
}

/// Ce qui commande la sélection ([`crate::organigramme::Organigramme::hierarchie`]) ; `choisie` : la formation qu'elle est
/// toute.
fn superieurs(
    s: &crate::state::ClientState,
    sel: &SelectionRes,
    textes: &crate::textes::Textes,
    choisie: Option<u32>,
) -> Vec<Superieur> {
    let c = s.catalogue.as_ref();
    let superieur = |n: Noeud| {
        Some(match n {
            Noeud::Formation(f) => Superieur { nom: s.nom_de_formation(textes, f, false), formation: Some(f) },
            Noeud::Commandement(k) => {
                let x = c?.commandement(IdCommandement(k))?;
                Superieur { nom: organigramme::nom_du_commandement(textes, x), formation: None }
            }
        })
    };
    s.organigramme.hierarchie(&sel.selection.0, choisie, c).into_iter().filter_map(superieur).collect()
}

/// Modèle du panneau pour la sélection `sel`, et le nom et le détail de son ordre en cours.
fn modele(
    s: &crate::state::ClientState,
    sel: &SelectionRes,
    (lieux, accostages, foyers, deplies): (&crate::carte_lieux::CarteLieux, &Accostages, &Foyers, &Deplies),
    terrain: &Terrain,
    commune: impl FnOnce(Pos) -> Option<String>,
) -> (ModeleSelection, Option<(&'static str, String)>) {
    let textes = sel.textes.clone().unwrap_or_default();
    let c = s.catalogue.as_ref();
    let mots = Mots { catalogue: c, textes: &textes };
    let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
    let tache = crate::actions::tache(&sel.selection.0, &unites);
    let ordre = commandement::ordre_en_cours(&sel.selection, &unites, &aeronefs, c, &s.itineraires)
        .or_else(|| {
            let navires = sel.connues.navires(&s.navires);
            commandement::navires::ordre_des_navires(&sel.selection, &navires, c, &s.itineraires)
        })
        .map(|o| {
            // Sans but, mais au travail (chargement, emballage…) : elles ne tiennent pas.
            let sans_but = matches!(o, OrdreEnCours::Tenir);
            let travail = sans_but.then(|| crate::actions::travail(&sel.selection.0, &s.actions)).flatten();
            travail.unwrap_or_else(|| {
                let dit = parcours::annoter(s, sel, &o, ordre_texte(&o, tache));
                crate::securite::annoter(&s.organigramme, &sel.selection.0, &o, dit, commune)
            })
        });
    // Des trains (D-03) : la gare où ils vont, et ce qui les retient.
    let trains = sel.connues.trains(&s.trains);
    let ordre = ordre.or_else(|| commandement::trains::ordre(&trains, |p| lieux.nom_port(p)));
    // Par la haute mer (G-01) : le voyage entier, pas la seule route jusqu'au large.
    let soutes = crate::soutes::etat(s, &sel.selection.0);
    let attente = || crate::soutes::attente(soutes.as_ref());
    let ordre = traversees::ordre(s, &sel.selection).or_else(attente).or(ordre);
    // Un navire en liaison (D-03) : ce qu'il va faire au port, pas la seule route.
    let fret = crate::fret::etat(s, &sel.selection.0, &textes, |p| lieux.nom_port(p));
    let ordre = fret.as_ref().and_then(|f| f.ordre(ordre.as_ref())).or(ordre);
    // Un bâtiment ou une construction, rien de choisi : sa fiche.
    let monde = edifice::Monde { s, terrain, lieux, textes: &textes };
    let ouvert = sel.edifice.filter(|_| sel.selection.0.is_empty());
    let decrit = ouvert.and_then(|e| edifice::decrire(monde, e, |porteur, noeud| deplies.ouvert(porteur, noeud)));
    let batiment = ouvert.and_then(|e| match e {
        Edifice::Batiment(t, id) => Some((t, id)),
        Edifice::Construction(..) => None,
    });
    let (choisie, formation) = formation_choisie(s, sel).unzip();
    let m = ModeleSelection {
        cartes: {
            let mut k = commandement::cartes(&sel.selection, &unites, &aeronefs, (c, s.affichage.as_ref()), &textes);
            for carte in &mut k {
                let ouvert = deplies.de(porteur(carte));
                let bord = Contenu::des_vehicules(&carte.numeros, &s.cargaisons);
                carte.cargaison = bord.map(|x| x.arbre(mots, &ouvert));
                carte.abri = commandement::abri(&carte.numeros, &s.batiments);
            }
            let navires = sel.connues.navires(&s.navires);
            let bords = navires.iter().map(Bord::from).chain(s.haute_mer.au_large().map(Bord::from));
            let mut flotte = cartes_navires(&sel.selection, bords, c, &textes, |r| s.nom_navire(r));
            for carte in &mut flotte {
                let soute = commandement::navires::soute_aviation(&carte.numeros, &s.soutes, c, &textes);
                if !soute.is_empty() {
                    carte.cargaison.get_or_insert_default().extend(soute);
                }
            }
            flotte.extend(cartes_trains(&trains, c, &textes));
            for carte in &mut flotte {
                let (p, cales) = (porteur(carte), Contenu::des_cales(&carte.numeros, &s.cales));
                if let Some(l) = &mut carte.cargaison {
                    cargaison::detailler(l, &cales, mots, &deplies.de(p));
                }
            }
            k.extend(flotte);
            // Choisies de loin, sur la carte ou le globe.
            let proches = unites
                .iter()
                .map(|u| u.numero)
                .chain(aeronefs.iter().map(|a| a.numero))
                .chain(navires.iter().map(|n| n.numero))
                .chain(s.haute_mer.au_large().map(|t| t.numero))
                .chain(trains.iter().map(|t| t.numero));
            let lointaines = crate::selection::lointaines(&sel.selection, proches, &s.de_loin());
            k.extend(commandement::cartes_lointaines(&lointaines, &s.positions, (c, s.affichage.as_ref()), &textes));
            let a_bord = s.embarquees(&sel.selection.0);
            k.extend(commandement::navires::cartes_embarquees(&a_bord, |n| s.nom_de(&textes, n)));
            k.extend(commandement::navires::carte_dans_les_vehicules(&s.a_bord_de_vehicules(&sel.selection.0)));
            k.extend(commandement::cartes_munitions(&sel.selection, &s.munitions, c, &textes));
            k
        },
        sante: commandement::sante(&sel.selection, &unites),
        fumee: foyers.phrase(s, &sel.selection.0),
        provisions: crate::inventaire::resume(&sel.selection, &unites, c, &textes),
        vehicules: crate::depannage::etat(&sel.selection, &unites, c),
        instruction: crate::instruction::etat(&sel.selection, &unites, &lieux.camps(s), c, &textes),
        ordre: ordre.as_ref().map(|o| o.0),
        formation,
        hierarchie: superieurs(s, sel, &textes, choisie),
        controle: verrou::controle(s, sel),
        joueur: s.verrous.couleur_commune(&sel.selection.0.iter().copied().collect::<Vec<_>>()),
        a_bord: commandement::navires::formations_a_bord(
            &sel.selection,
            &s.organigramme,
            c,
            &textes,
            FORMATIONS_A_BORD,
        ),
        colons: crate::colons::des_choisis(&sel.connues.navires(&s.navires), c, |n| sel.selection.0.contains(&n)),
        fret,
        quai: seule(&sel.selection.0).and_then(|n| accostages.phrase(n)),
        expose: seule(&sel.selection.0).and_then(|n| accostages.expose(s.navires.iter().find(|x| x.numero == n)?)),
        soutes,
        porteur: crate::contenu::choisi(s, sel),
        habitants: batiment.and_then(|b| habitants(s, b)).unwrap_or_default(),
        levables: batiment
            .filter(|b| crate::colons::presents(&s.habitants, *b) > 0)
            .and(c)
            .map(|c| crate::mobilisation::levables(c, &textes))
            .unwrap_or_default(),
        fiche: match ouvert {
            Some(e) => edifice::qui(monde, e),
            None => commandement::fiche_vehicule(&sel.selection, &unites, &aeronefs, &s.passagers, c, &textes),
        },
        edifice: decrit,
    };
    (m, ordre)
}

/// Ce que désigne une carte dans l'arbre de sa cargaison.
fn porteur(k: &Carte) -> Porteur {
    Porteur::Carte(k.cle.0, k.cle.1)
}

/// La seule choisie, s'il n'y en a qu'une.
fn seule(choisies: &std::collections::BTreeSet<u32>) -> Option<u32> {
    choisies.first().copied().filter(|_| choisies.len() == 1)
}

/// Qui vit dans le bâtiment `b` (sa tile, son identifiant), en mots.
fn habitants(s: &crate::state::ClientState, b: (beta1_common::geo::TileId, u64)) -> Option<String> {
    let poche = crate::poches::retranches(s.scenario(), &s.poches, b.1, s.tick.unwrap_or_default());
    let colons = crate::colons::presents(&s.habitants, b);
    poche.or_else(|| (colons > 0).then(|| format!("Logement : {}", crate::colons::en_mots(colons))))
}

/// Largeur d'une carte (px) : trois par rangée ; et celle de son modèle.
const CARTE: f32 = 180.0;
const VIGNETTE: f32 = 112.0;

/// Modèle de ce que montre une carte, d'après sa clé.
fn sujet(k: &Carte, s: &crate::state::ClientState) -> Option<Sujet> {
    let (c, a, genre) = (s.catalogue.as_ref()?, s.affichage.as_ref(), k.cle.1);
    match k.cle.0 {
        3 if k.symbole == Symbole::Munition => Sujet::bombe(c, beta1_common::catalogue::IdBombe(genre)),
        // Au-delà de 3 : hors de vue, 4 + sorte.
        0 | 1 | 4 => Sujet::unite(c, a, genre),
        2 | 5 => Sujet::aeronef(c, a, genre),
        7 | crate::commandement::trains::CLE => Sujet::train(c, genre),
        commandement::navires::CLE_A_BORD => None,
        _ => Sujet::navire(c, a, genre),
    }
}

/// Fiche de l'encyclopédie de ce que montre une carte, d'après sa clé, comme [`sujet`].
fn fiche_de_carte(k: &Carte) -> Option<Entree> {
    let genre = k.cle.1;
    Some(match k.cle.0 {
        3 if k.symbole == Symbole::Munition => entree(Rubrique::Munitions, genre),
        0 | 1 | 4 => entree(Rubrique::Unites, genre),
        2 | 5 => entree(Rubrique::Aeronefs, genre),
        7 | crate::commandement::trains::CLE => entree(Rubrique::Trains, genre),
        commandement::navires::CLE_A_BORD => return None,
        _ => entree(Rubrique::Navires, genre),
    })
}

/// La fiche de l'encyclopédie d'une arme, par le nom qu'en donnent les jauges.
type DesArmes<'a> = &'a dyn Fn(&str) -> Option<Entree>;

/// Carte d'un type d'unité choisi : modèle, symbole, nombre, nom, état, armes, cargaison, membres.
fn carte(
    g: &mut ChildSpawnerCommands,
    k: &Carte,
    (symboles, joueur): (&Symboles, Option<u16>),
    (modele, des_armes): (Option<Sujet>, DesArmes),
) {
    let alerte = k.mordues > 0;
    let mut e = g.spawn((
        CarteSel(k.numeros.clone()),
        RelativeCursorPosition::default(),
        Node {
            width: px(CARTE),
            padding: UiRect::all(px(7)),
            border: UiRect::all(px(1)),
            flex_direction: FlexDirection::Column,
            row_gap: px(3),
            ..default()
        },
        BackgroundColor(CADRE),
        BorderColor::all(if alerte { CUIVRE } else { TRAIT }),
    ));
    mener(&mut e, fiche_de_carte(k));
    e.with_children(|c| {
        c.spawn(Node { column_gap: px(8), align_items: AlignItems::Center, ..default() }).with_children(|l| {
            if let Some(m) = modele {
                l.spawn(vignette(m, VIGNETTE));
            }
            l.spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() }).with_children(|n| {
                if let Some(h) = symboles.de(k.symbole, joueur) {
                    n.spawn((ImageNode::new(h.clone()), Node { width: px(30), height: px(21), ..default() }));
                }
                if k.nombre > 1 {
                    n.spawn(titre(&format!("×{}", k.nombre), 22.0));
                }
            });
        });
        c.spawn(texte(k.nom.clone(), 20.0, PAPIER));
        let (etat, couleur) = match (&k.etat, k.mordues) {
            (_, n) if n > 0 => (format!("{n} mordu{}", if n > 1 { "s" } else { "" }), CUIVRE),
            _ if k.abri.is_some_and(|(_, z)| z > 0) => {
                let (n, z) = k.abri.unwrap_or_default();
                (format!("Dans un bâtiment ({n}) · {z} zombie{} entré{0}", if z > 1 { "s" } else { "" }), CUIVRE)
            }
            _ if k.abri.is_some() => (format!("Dans un bâtiment ({})", k.abri.unwrap_or_default().0), AMI),
            (Etat::EnMarche, _) => ("En marche".to_owned(), AMI),
            (Etat::Arret, _) => ("À l'arrêt".to_owned(), DOUX),
            (Etat::Vol(p), _) => ((*p).to_owned(), AMI),
            (Etat::Impact(t), _) => (format!("En vol · impact dans {t} s"), CUIVRE),
            (Etat::Allumage(t), _) => (format!("En vol · s'ouvre dans {t} s"), CUIVRE),
            (Etat::Eclaire, _) => ("Éclaire en descendant".to_owned(), AMI),
        };
        c.spawn(texte(etat, 18.0, couleur));
        for (nom, p) in &k.armes {
            jauge(c, nom, *p, des_armes(nom));
        }
        if let Some(detail) = k.detail() {
            c.spawn(texte(detail, 17.0, DOUX));
        }
        if let Some(lignes) = &k.cargaison {
            c.spawn(texte(if lignes.is_empty() { "Cargaison : vide" } else { "Cargaison" }, 17.0, TOUCHE));
            arbre(c, porteur(k), lignes);
        }
        c.spawn(Node { column_gap: px(3), flex_wrap: FlexWrap::Wrap, row_gap: px(3), ..default() }).with_children(
            |mm| {
                for &mordue in k.membres.iter().take(24) {
                    mm.spawn((
                        Node { width: px(9), height: px(9), ..default() },
                        BackgroundColor(if mordue { CUIVRE } else { AMI }),
                    ));
                }
            },
        );
    });
}

/// Attelages des véhicules choisis, un bouton pour dételer ou décharger, et ce qui est à réparer.
fn vehicules(p: &mut ChildSpawnerCommands, e: &crate::depannage::Etat) {
    if let Some(t) = e.attelages() {
        p.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|l| {
            l.spawn(texte(t, 17.0, PAPIER));
            if !e.tracteurs.is_empty() {
                let ordres = vec![(e.tracteurs.clone(), Consigne::Deteler)];
                bouton_fiche(l, e.lacher(), BoutonFiche::Ordres(ordres, e.lacher()));
            }
        });
    }
    for t in [e.conduite(), e.reparations()].into_iter().flatten() {
        p.spawn(texte(t, 17.0, CUIVRE));
    }
}

/// L'ordre qui fait sortir ces occupants : d'un bâtiment, rejoindre leur place devant la porte (tout autre ordre que tenir
/// les fait sortir) ; d'un véhicule, débarquer.
fn sortir(contenant: Contenant, numeros: Vec<u32>, unites: &[UniteVue]) -> Option<Vec<(Vec<u32>, Consigne)>> {
    match contenant {
        Contenant::Batiment => {
            let but = unites.iter().find(|u| Some(&u.numero) == numeros.first())?.pos;
            Some(vec![(numeros, Consigne::Rejoindre { but })])
        }
        Contenant::Vehicule(_) => Some(vec![(numeros, Consigne::Debarquer)]),
        // On n'y est pas entré.
        Contenant::Construction { .. } => None,
    }
}

/// Fiche d'un contenant : qui est dedans, un bouton pour faire sortir chacun, ou tous ; `habitants` : les
/// colons qui y vivent.
pub(super) fn fiche(p: &mut ChildSpawnerCommands, f: &commandement::Fiche, unites: &[UniteVue], habitants: &str) {
    p.spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() }).with_children(|b| {
        b.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() })
            .with_children(|l| combien(l, f, unites, habitants));
        if f.nombre > 0 && !habitants.is_empty() {
            b.spawn(texte(habitants, 17.0, DOUX));
        }
        if f.zombies > 0 {
            let s = if f.zombies > 1 { "s" } else { "" };
            b.spawn(texte(format!("{} zombie{s} entré{s}", f.zombies), 17.0, CUIVRE));
        }
        let en_marche = f.en_marche.then_some(("En marche : ils descendront à l'arrêt", DOUX));
        let attente = f.bloque.map(|pourquoi| (pourquoi, CUIVRE)).or(en_marche);
        if let Some((attente, couleur)) = attente.filter(|_| f.nombre > 0) {
            b.spawn(texte(attente, 17.0, couleur));
        }
        if f.nombre > 0 && f.occupants.is_empty() {
            b.spawn(texte("Liste en cours…", 17.0, DOUX));
        }
        for o in f.occupants.iter().take(FICHE_LIGNES) {
            occupant(b, f, o, unites);
        }
        if f.occupants.len() > FICHE_LIGNES {
            b.spawn(texte(format!("… et {} autres", f.occupants.len() - FICHE_LIGNES), 17.0, DOUX));
        }
    });
}

/// Combien sont dedans, et le bouton qui les fait tous sortir.
fn combien(l: &mut ChildSpawnerCommands, f: &commandement::Fiche, unites: &[UniteVue], habitants: &str) {
    let (compte, couleur, tous, tout) = match f.contenant {
        Contenant::Batiment => {
            let compte = match f.nombre {
                0 if !habitants.is_empty() => habitants.to_owned(),
                0 => "Personne à l'intérieur".to_owned(),
                n => format!("À l'intérieur : {n}"),
            };
            let tout = sortir(f.contenant, f.occupants.iter().map(|o| o.numero).collect(), unites);
            (compte, DOUX, "Tout sortir", tout)
        }
        Contenant::Vehicule(v) => {
            let compte = if f.nombre == 0 { "Personne à bord".to_owned() } else { format!("À bord : {}", f.nombre) };
            (compte, PAPIER, "Tout débarquer", sortir(f.contenant, vec![v], unites))
        }
        Contenant::Construction { quoi, places } => {
            let compte = match (f.nombre, places) {
                (0, 0) => "Libre".to_owned(),
                (n, 0) => format!("{quoi} : {n}"),
                (n, places) => format!("{quoi} : {n} sur {places}"),
            };
            (compte, PAPIER, "", None)
        }
    };
    l.spawn(texte(compte, 19.0, couleur));
    l.spawn(Node { flex_grow: 1.0, ..default() });
    if let Some(ordres) = tout.filter(|_| f.nombre > 0 && f.tous) {
        bouton_fiche(l, tous, BoutonFiche::Ordres(ordres, tous));
    }
}

/// Ligne d'un occupant : son nom, son état, et le bouton qui le fait sortir.
fn occupant(p: &mut ChildSpawnerCommands, f: &commandement::Fiche, o: &commandement::Occupant, unites: &[UniteVue]) {
    let mut e = p.spawn(Node { column_gap: px(8), align_items: AlignItems::Center, ..default() });
    mener(&mut e, Some(renvois::du_type(o.genre)));
    e.with_children(|l| {
        // Hors d'un véhicule, il est dans le monde : un clic sur son nom le choisit.
        let action = if matches!(f.contenant, Contenant::Vehicule(_)) {
            l.spawn(texte(o.nom.clone(), 18.0, PAPIER));
            "Débarquer"
        } else {
            bouton_fiche(l, &o.nom, BoutonFiche::Choisir(o.numero));
            "Sortir"
        };
        if !o.etat.is_empty() {
            l.spawn(texte(o.etat.clone(), 17.0, CUIVRE));
        }
        l.spawn(Node { flex_grow: 1.0, ..default() });
        if let Some(ordres) = sortir(f.contenant, vec![o.numero], unites).filter(|_| f.bloque.is_none()) {
            bouton_fiche(l, action, BoutonFiche::Ordres(ordres, action));
        }
    });
}

/// Un bâtiment ou une construction : ce que c'est, où il en est, ce qu'on en sait.
fn ecrire_edifice(p: &mut ChildSpawnerCommands, d: &Description) {
    let mut e = p.spawn((Node { column_gap: px(12), ..default() }, RelativeCursorPosition::default()));
    mener(&mut e, d.entree);
    e.with_children(|l| {
        // Il tourne quand le curseur est sur la fiche.
        if let Some(m) = &d.modele {
            l.spawn(vignette(m.clone(), VIGNETTE));
        }
        let colonne = Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            flex_basis: px(0),
            min_width: px(0),
            row_gap: px(4),
            ..default()
        };
        l.spawn(colonne).with_children(|c| {
            c.spawn(titre(&d.nom, 26.0));
            for (t, mal) in &d.etat {
                c.spawn(texte(t.clone(), 17.0, if *mal { CUIVRE } else { PAPIER }));
            }
            let rangee = Node { flex_wrap: FlexWrap::Wrap, column_gap: px(16), row_gap: px(2), ..default() };
            c.spawn(rangee).with_children(|r| {
                for (nom, valeur) in &d.lignes {
                    r.spawn(Node { column_gap: px(6), ..default() }).with_children(|x| {
                        x.spawn((texte(*nom, 17.0, DOUX), Node { flex_shrink: 0.0, ..default() }));
                        x.spawn(texte(valeur.clone(), 17.0, PAPIER));
                    });
                }
            });
            if let Some(numero) = d.chantier {
                let quoi = Consigne::Demonter { constructions: vec![numero], annuler: false };
                c.spawn(Node::default()).with_children(|l| {
                    bouton_fiche(l, SUPPRIMER, BoutonFiche::Ordres(vec![(Vec::new(), quoi)], SUPPRIMER));
                });
            }
            if d.entree.is_some() {
                c.spawn(texte("Alt + clic : l'encyclopédie", 15.0, DOUX));
            }
        });
    });
}

/// Ce qu'il y a dans un de ses dépôts.
fn stocks(p: &mut ChildSpawnerCommands, x: &edifice::Stocks) {
    p.spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(2), ..default() }).with_children(|b| {
        let nom = x.nom.as_ref().map_or_else(|| "Stocks".to_owned(), |n| format!("Stocks : {n}"));
        b.spawn(texte(nom, 19.0, TOUCHE));
        if let Some(f) = &x.ferme {
            b.spawn(texte(f.clone(), 17.0, CUIVRE));
        }
        if let Some(f) = &x.fosse {
            b.spawn(texte(f.clone(), 17.0, PAPIER));
        } else if x.lignes.is_empty() {
            b.spawn(texte("vide", 17.0, DOUX));
        }
        arbre(b, cargaison::Porteur::Depot(x.depot), &x.lignes);
    });
}

/// Le camp d'entraînement où sont les choisies, et un bouton par formation qu'elles peuvent devenir.
fn instruire(p: &mut ChildSpawnerCommands, e: &crate::instruction::Etat) {
    let (tenue, tenu) = e.tenue();
    p.spawn(texte(tenue, 17.0, if tenu { PAPIER } else { CUIVRE }));
    if let Some(refus) = e.refus() {
        p.spawn(texte(refus, 17.0, CUIVRE));
    }
    if e.choix.is_empty() {
        return;
    }
    p.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(4), ..default() }).with_children(|l| {
        l.spawn(texte("Instruire, pour devenir :", 17.0, DOUX));
        for x in &e.choix {
            let nom = format!("{} {}", x.nom, super::construction::duree(x.duree));
            bouton_fiche(l, &nom, BoutonFiche::Ordres(vec![x.ordre()], "Instruire"));
        }
    });
}

/// Formations qu'on peut lever parmi les colons des environs, un bouton chacune.
fn lever(p: &mut ChildSpawnerCommands, levables: &[crate::mobilisation::Levable]) {
    p.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(4), ..default() }).with_children(|l| {
        l.spawn(texte("Mobiliser les colons des environs :", 17.0, DOUX));
        for x in levables {
            bouton_fiche(l, &x.nom, BoutonFiche::Mobiliser(x.modele));
        }
    });
}

/// Petit bouton de la fiche d'un contenant.
pub(super) fn bouton_fiche(p: &mut ChildSpawnerCommands, nom: &str, action: BoutonFiche) {
    p.spawn((
        action,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![texte(nom.to_owned(), 17.0, PAPIER)],
    ));
}

/// Clic sur un bouton de la fiche : choisir un occupant ou une formation, ou en faire sortir.
pub(super) fn fiche_cliquee(
    connection: Option<NonSend<Connection>>,
    (souris, state): (Res<ButtonInput<MouseButton>>, Res<StateRes>),
    mut choisir: MessageWriter<crate::app::Choisir>,
    mut saisir: MessageWriter<saisie::Saisir>,
    (mut toast, mut suivi): (ResMut<Toast>, ResMut<Suivi>),
    mut boutons: Query<(&BoutonFiche, &RelativeCursorPosition, &mut BackgroundColor)>,
) {
    let mut clic = None;
    for (b, r, mut fond) in &mut boutons {
        let dessus = r.cursor_over();
        let f = if dessus { ACTIF } else { CADRE };
        if fond.0 != f {
            fond.0 = f;
        }
        if dessus && souris.just_pressed(MouseButton::Left) {
            clic = Some(b.clone());
        }
    }
    match clic {
        Some(BoutonFiche::Choisir(n)) => {
            choisir.write(crate::app::Choisir { unites: std::iter::once(n).collect(), oublier_edifice: true });
        }
        Some(BoutonFiche::Formation(f)) => {
            suivi.0 = None;
            choisir.write(crate::app::Choisir { unites: state.0.organigramme.unites(f), oublier_edifice: true });
            crate::designation::choix_fait();
        }
        Some(BoutonFiche::Fret) => {
            saisir.write(saisie::Saisir::Fret);
        }
        Some(BoutonFiche::Contenu(n)) => {
            saisir.write(saisie::Saisir::Contenu(n));
        }
        Some(BoutonFiche::Installer) => {
            saisir.write(saisie::Saisir::Installer);
        }
        Some(BoutonFiche::Mobiliser(modele)) => {
            saisir.write(saisie::Saisir::Mobiliser(modele));
        }
        Some(BoutonFiche::Ordres(ordres, nom)) => {
            let Some(c) = &connection else { return };
            let n: usize = ordres.iter().map(|(u, _)| u.len()).sum();
            envoyer(c, ordres, None, &mut toast);
            toast.montrer(match n {
                0 => nom.to_owned(),
                1 => format!("{nom} (1 unité)"),
                _ => format!("{nom} ({n} unités)"),
            });
        }
        None => {}
    }
}

/// Munitions d'une arme : « HK416F ▬▬▬ 76 % », en cuivre sous le seuil ; `arme` : sa fiche.
pub(super) fn jauge(p: &mut ChildSpawnerCommands, nom: &str, pourcent: u8, arme: Option<Entree>) {
    let bas = pourcent < commandement::MUNITIONS_BASSES;
    let couleur = if bas { CUIVRE } else { TOUCHE };
    let mut e = p.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() });
    mener(&mut e, arme);
    e.with_children(|l| {
        l.spawn(texte(nom.to_owned(), 17.0, DOUX));
        l.spawn((Node { width: px(54), height: px(7), ..default() }, BackgroundColor(TRAIT))).with_child((
            Node { width: percent(f32::from(pourcent.min(100))), height: percent(100), ..default() },
            BackgroundColor(couleur),
        ));
        l.spawn(texte(format!("{pourcent} %"), 17.0, if bas { CUIVRE } else { DOUX }));
    });
}

/// Jauge de santé : « Moral ▬▬▬ 80 % », en cuivre du côté mauvais (sous 30 %, ou au-dessus de
/// 70 % pour une jauge dont le haut est mauvais : fatigue, faim, soif, usure).
pub(super) fn jauge_sante(p: &mut ChildSpawnerCommands, nom: &str, pourcent: u8, haute_mauvaise: bool) {
    let mauvais = if haute_mauvaise { pourcent > 70 } else { pourcent < 30 && nom != "Expérience" };
    let couleur = if mauvais { CUIVRE } else { TOUCHE };
    p.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() }).with_children(|l| {
        l.spawn(texte(nom.to_owned(), 17.0, DOUX));
        l.spawn((Node { width: px(44), height: px(7), ..default() }, BackgroundColor(TRAIT))).with_child((
            Node { width: percent(f32::from(pourcent.min(100))), height: percent(100), ..default() },
            BackgroundColor(couleur),
        ));
        l.spawn(texte(format!("{pourcent} %"), 17.0, if mauvais { CUIVRE } else { DOUX }));
    });
}

/// Clic sur une carte : la caméra se centre sur ces unités et les suit ;
/// Maj + clic : la sélection se réduit à ce type d'unité. Sur une ligne de sa cargaison, le clic la déplie.
pub(super) fn choisir_carte(
    souris: Res<ButtonInput<MouseButton>>,
    clavier: Res<ButtonInput<KeyCode>>,
    mut choisir: MessageWriter<crate::app::Choisir>,
    mut suivi: ResMut<Suivi>,
    cartes: Query<(&CarteSel, &RelativeCursorPosition)>,
    noeuds: Noeuds,
) {
    if clavier.just_pressed(KeyCode::Escape) {
        suivi.0 = None;
    }
    if !souris.just_pressed(MouseButton::Left) || noeuds.survoles() {
        return;
    }
    if let Some((c, _)) = cartes.iter().find(|(_, r)| r.cursor_over()) {
        if clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
            choisir.write(crate::app::Choisir { unites: c.0.iter().copied().collect(), oublier_edifice: false });
        } else {
            suivi.0 = Some(c.0.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_tache_dit_pourquoi_on_y_va() {
        let but = beta1_common::geo::Pos::new(141, 6829, 0.0, 0.0);
        let route =
            OrdreEnCours::Rejoindre { but, distance: 400.0, secondes: None, route: crate::itineraires::Route::Aucune };
        assert_eq!(ordre_texte(&route, None).0, "Rejoindre");
        assert_eq!(ordre_texte(&route, Some(Tache::Tenir)).0, "Rejoindre", "un recul, sans ordre");
        assert_eq!(ordre_texte(&route, Some(Tache::Charger)).0, "Charger");
        assert_eq!(ordre_texte(&OrdreEnCours::Tenir, Some(Tache::Rejoindre)).0, "Tenir", "arrivée");
        assert_eq!(ordre_texte(&OrdreEnCours::Tenir, Some(Tache::Livrer)), ("Livrer", "sur place".to_owned()));
        assert_eq!(ordre_texte(&OrdreEnCours::Divers, Some(Tache::Livrer)).0, "Divers");
    }
}
