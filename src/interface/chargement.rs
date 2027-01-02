//! Ordre Charger (G-03, D-03) : les porteurs choisis, véhicules à fret et avions de transport, vont prendre un lot dans un
//! dépôt et le gardent à bord ; Décharger et Larguer sont d'autres ordres. Le bouton Charger (ou C) ouvre la liste des
//! dépôts proches de la sélection, le plus proche déplié sur ses lots, leur modèle devant chacun (un clic sur un autre
//! dépôt l'ouvre à sa place ; dans le monde aussi) ; un clic sur un lot ouvre son réglage, au plein ([`super::dose`]).
//! « Navette » seule demande où livrer, d'un clic dans le monde (`app::souris_unites`) : une unité à ravitailler, un
//! dépôt, ou le sol (un dépôt y naît) ; c'est un ordre permanent, qui recommence sans fin. Échap annule.
//!
//! La même liste met un lot en caisses, sur palettes ou en conteneurs, ou le déballe (D-05) : on
//! choisit le travail en tête, puis un clic sur le lot donne l'ordre, sans destination. « Passer
//! la cargaison » (Transvaser) attend un clic sur un autre véhicule à fret.
//!
//! Ordre Ravitailler (bouton ou V, D-03 « tenir ce groupe ravitaillé ») : la même
//! liste, réduite aux dépôts ; un clic sur un dépôt, puis sur une unité : les
//! véhicules à fret tiennent son groupe ravitaillé depuis ce dépôt.
//!
//! Navette de largage (bouton Navette, un avion de transport choisi, D-05) : la même liste ;
//! « Tout le dépôt », ou les lots cochés d'un clic puis « Tracer l'axe » ; reste à tracer
//! l'axe de largage ([`super::patrouille`]).
//!
//! La liste tient entre le bandeau et la barre du bas, et défile ([`super::defilement`]).

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::{Catalogue, Colis, IdRessource};
use beta1_common::geo::Pos;
use beta1_common::protocol::{Consigne, DepotVue};

use super::defilement::{self, MARGE};
use super::gabarit::Gabarit;
use super::patrouille::Patrouillage;
use super::renvois::mener;
use super::{ACote, Affichage, BARRE, GAUCHE, PanneauDe, SurBarre, Toast, dose, panneau};
use crate::annonces::Annoncer;
use crate::apercus::{Sujet, tournante};
use crate::app::SelectionRes;
use crate::charte::*;
use crate::commandement::{self, Ordre};
use crate::dose::Dose;
use crate::emballage::{self, Travail};
use crate::encyclopedie::{Rubrique, entree};
use crate::nombres::arrondi;
use crate::options::elements::Element;
use crate::reseau::Connection;
use crate::sons::Retour;
use crate::state::StateRes;
use crate::textes::Textes;

/// Dépôts proposés au plus, les plus proches de la sélection d'abord.
const MAX_DEPOTS: usize = 4;
/// Largeur du panneau, sur une et sur deux colonnes (px).
const LARGEUR: f32 = 380.0;
const LARGEUR_DOUBLE: f32 = 720.0;
/// Au-delà, les lots d'un dépôt se rangent sur deux colonnes.
const UNE_COLONNE: usize = 12;
/// Largeur du modèle d'un lot (px).
const MODELE: f32 = 56.0;

/// Panneau de la liste des lots.
#[derive(Component)]
pub(super) struct PanneauLots;
/// Contenu de la liste.
#[derive(Component)]
pub(super) struct ListeLots;
/// Titre du panneau : l'ordre en cours de saisie.
#[derive(Component)]
pub(super) struct TitreLots;
/// Aide sous la liste.
#[derive(Component)]
pub(super) struct AideLots;
/// Un lot de la liste : (dépôt, ressource).
#[derive(Component)]
pub(super) struct BoutonLot(u32, u16);

/// Ligne d'un dépôt (pseudo-ressource) : le choisir (Ravitailler), ou l'ouvrir.
const DEPOT: u16 = u16::MAX;
/// Ligne « Navette » de la liste (pseudo-ressource).
const NAVETTE: u16 = u16::MAX - 1;
/// Navette de largage : ligne « Tout le dépôt » (pseudo-ressource).
const TOUT: u16 = u16::MAX - 2;
/// Navette de largage : ligne « Tracer l'axe », une fois des lots cochés (pseudo-ressource).
const TRACER: u16 = u16::MAX - 3;
/// Ligne « Passer la cargaison à un véhicule » (pseudo-ressource).
const TRANSVASER: u16 = u16::MAX - 4;
/// Premier des travaux de [`Travail::TOUS`], un par pseudo-ressource.
const TRAVAUX: u16 = TRANSVASER - Travail::TOUS.len() as u16;
/// Réglage du lot au-dessus (pseudo-ressource, la plus petite).
const DOSE: u16 = TRAVAUX - 1;

/// Travail d'une pseudo-ressource.
fn travail_de(r: u16) -> Option<Travail> {
    r.checked_sub(TRAVAUX).and_then(|k| Travail::TOUS.get(usize::from(k)).copied())
}

/// Ouvre la liste des lots (bouton Charger ou touche C).
pub(super) fn ouvrir(saisie: &mut super::saisie::SaisieOrdre, toast: &mut impl Annoncer) {
    saisie.abandonner();
    saisie.choisir_lot = true;
    saisie.navette = false;
    saisie.travail = Travail::Charger;
    saisie.a_larguer.clear();
    saisie.depot_ouvert = None;
    toast.montrer("Charger : choisissez ce qu'ils prennent à bord".to_owned());
}

/// Un dépôt désigné dans le monde pendant que la liste est ouverte : le choisir (Ravitailler), ou
/// l'ouvrir dans la liste, comme un clic sur sa ligne.
pub(crate) fn designer(saisie: &mut super::saisie::SaisieOrdre, depot: u32, toast: &mut impl Annoncer) {
    if saisie.choisir_depot {
        saisie.choisir_lot = false;
        saisie.ravitailler = Some(depot);
        toast.montrer(format!("Ravitailler depuis le dépôt {depot} : clic sur une unité du groupe"));
    } else {
        if saisie.depot_ouvert != Some(depot) {
            saisie.a_larguer.clear();
        }
        saisie.depot_ouvert = Some(depot);
        saisie.dose = None;
    }
}

/// Ouvre la liste des dépôts (bouton Ravitailler ou touche V).
pub(super) fn ouvrir_ravitailler(saisie: &mut super::saisie::SaisieOrdre, toast: &mut impl Annoncer) {
    ouvrir(saisie, toast);
    saisie.choisir_depot = true;
    toast.montrer("Ravitailler : choisissez le dépôt où charger".to_owned());
}

/// Ouvre la liste des lots pour une navette de largage (bouton Navette, avion de transport).
pub(super) fn ouvrir_largage(saisie: &mut super::saisie::SaisieOrdre, toast: &mut impl Annoncer) {
    ouvrir(saisie, toast);
    saisie.largage = true;
    toast.montrer("Navette de largage : tout le dépôt, ou les lots à livrer".to_owned());
}

/// Panneau (à la création de l'interface), caché tant que la liste n'est pas ouverte.
pub(super) fn poser(commands: &mut Commands) {
    let e = panneau(
        commands,
        Node {
            position_type: PositionType::Absolute,
            left: px(GAUCHE),
            bottom: px(BARRE + MARGE),
            width: px(LARGEUR),
            display: Display::None,
            ..default()
        },
        // Au-dessus des panneaux qu'elle croise sur un petit écran (alertes, ordres).
        (PanneauDe(Affichage::Commandement), PanneauLots, Element::Listes, SurBarre, ACote, GlobalZIndex(5)),
    );
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 6.0)).with_children(|i| {
            i.spawn((TitreLots, titre("Charger", 24.0)));
            let liste = Node { flex_wrap: FlexWrap::Wrap, row_gap: px(6), column_gap: percent(1), ..default() };
            defilement::poser(i, e, liste, ListeLots);
            i.spawn((AideLots, texte("", 17.0, DOUX)));
        });
    });
}

/// Une ligne de la liste.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Ligne {
    depot: u32,
    /// Ressource, ou pseudo-ressource.
    ressource: u16,
    nom: String,
    quantite: String,
    /// Cochée (lot à larguer), ou dépôt ouvert.
    choisie: bool,
}

/// Ce que montre la liste.
pub(super) struct Contenu<'a> {
    /// Dépôts, le plus proche de la sélection d'abord : (distance, dépôt, nom).
    pub(super) depots: Vec<(f32, &'a DepotVue, String)>,
    /// Les dépôts seuls (Ravitailler).
    pub(super) depots_seuls: bool,
    /// Navette de largage : lots cochés ; sinon, Charger en navette ou non.
    pub(super) largage: Option<&'a std::collections::BTreeSet<u16>>,
    pub(super) navette: bool,
    /// Lot qu'on règle (dépôt, ressource).
    pub(super) regle: Option<(u32, u16)>,
    /// Travail choisi ; `None` : aucun véhicule à fret choisi, qui seul emballe.
    pub(super) travail: Option<Travail>,
    /// Un véhicule choisi porte des conteneurs : ce qu'ils contiennent se charge aussi.
    pub(super) leve: bool,
    pub(super) ouvert: Option<u32>,
}

/// Dépôt déplié : celui qu'on a ouvert s'il est encore là, sinon le plus proche qui a du stock.
fn deplie(c: &Contenu) -> Option<u32> {
    let a_du_stock = |d: &DepotVue| !d.conteneurs.is_empty() || d.stocks.iter().any(|(_, q)| *q > 0.0);
    let mut proches = c.depots.iter().map(|x| x.1);
    c.ouvert
        .filter(|n| c.depots.iter().any(|x| x.1.numero == *n))
        .or_else(|| proches.find(|d| a_du_stock(d)).map(|d| d.numero))
}

/// Lignes de la liste : les dépôts, et les lots de celui qui est déplié.
pub(super) fn lignes(x: &Contenu, c: &Catalogue, textes: &Textes) -> Vec<Ligne> {
    let ligne =
        |depot, ressource, nom: String, quantite: String, choisie| Ligne { depot, ressource, nom, quantite, choisie };
    let mut v = Vec::new();
    let travail = x.travail.filter(|_| !x.depots_seuls && x.largage.is_none());
    if let Some(choisi) = travail {
        for (k, t) in (TRAVAUX..).zip(Travail::TOUS) {
            v.push(ligne(0, k, t.nom().to_owned(), String::new(), t == choisi));
        }
    }
    let travail = travail.unwrap_or_default();
    if !x.depots_seuls && x.largage.is_none() && travail == Travail::Charger {
        if x.travail.is_some() {
            v.push(ligne(0, TRANSVASER, "Passer la cargaison à un autre véhicule".to_owned(), String::new(), false));
        }
        let oui = if x.navette { "oui" } else { "non" }.to_owned();
        v.push(ligne(0, NAVETTE, "Navette : livrer, et recommencer sans fin".to_owned(), oui, x.navette));
    }
    let deplie = deplie(x).filter(|_| !x.depots_seuls);
    for (d, depot, nom) in &x.depots {
        let n = depot.numero;
        let mut loin = format!("à {} m", (d / 10.0).round() * 10.0);
        if let Some(vides) = travail.vides(c, depot) {
            loin = format!("{vides} · {loin}");
        }
        v.push(ligne(n, DEPOT, nom.clone(), loin, deplie == Some(n)));
        if deplie != Some(n) {
            continue;
        }
        let stocks = travail.lots(c, depot, x.leve);
        if let Some(coches) = x.largage.filter(|_| !stocks.is_empty()) {
            if coches.is_empty() {
                let masse = |&(r, q): &(u16, f32)| c.ressource(IdRessource(r)).map_or(0.0, |t| t.masse * q);
                let tonnes = stocks.iter().map(masse).sum::<f32>() / 1000.0;
                let tonnes = format!("{} t", arrondi(tonnes.ceil()));
                v.push(ligne(n, TOUT, "Tout le dépôt : tracer l'axe".to_owned(), tonnes, true));
            } else {
                let k = coches.len();
                let lots = format!("{k} lot{}", if k > 1 { "s" } else { "" });
                v.push(ligne(n, TRACER, "Les lots cochés : tracer l'axe".to_owned(), lots, true));
            }
        }
        for (r, q) in stocks {
            let regle = x.regle == Some((n, r));
            let coche = regle || x.largage.is_some_and(|l| l.contains(&r));
            let (mut nom, q) = emballage::lot(Some(c), textes, &depot.emballes, (r, q));
            if travail == Travail::Charger && x.leve {
                nom += &emballage::dans_conteneurs(&depot.conteneurs, r);
            }
            v.push(ligne(n, r, nom, q, coche));
            if regle {
                v.push(ligne(n, DOSE, String::new(), String::new(), x.navette));
            }
        }
    }
    v
}

/// Une ligne qui n'est pas un lot prend toute la largeur.
fn pleine_largeur(l: &Ligne) -> bool {
    l.ressource >= TRANSVASER || l.ressource == DOSE
}

/// Largeur d'une ligne (%) : les travaux trois par rang, les lots sur deux colonnes s'il y en a
/// beaucoup.
fn largeur(l: &Ligne, double: bool) -> f32 {
    if travail_de(l.ressource).is_some() {
        32.6
    } else if double && !pleine_largeur(l) {
        49.5
    } else {
        100.0
    }
}

/// Clic sur une ligne de la liste ; rend l'ordre qu'il donne tout de suite (emballer, déballer) : les autres attendent leur
/// cible, ou leur quantité, que `doser` propose.
fn cliquer(
    &BoutonLot(depot, ressource): &BoutonLot,
    saisie: &mut super::saisie::SaisieOrdre,
    patrouillage: &mut Patrouillage,
    doser: impl Fn(u32, u16) -> Option<Dose>,
    toast: &mut impl Annoncer,
) -> Option<Consigne> {
    match ressource {
        NAVETTE => saisie.navette = !saisie.navette,
        DEPOT => designer(saisie, depot, toast),
        TOUT | TRACER => {
            saisie.choisir_lot = false;
            saisie.largage = false;
            let ressources = std::mem::take(&mut saisie.a_larguer).into_iter().collect();
            patrouillage.commencer_navette(depot, ressources, toast);
        }
        TRANSVASER => {
            saisie.abandonner();
            saisie.transvaser = true;
            toast.montrer("Passer la cargaison : clic sur un autre véhicule logistique (Échap : annuler)".to_owned());
        }
        r if saisie.largage => {
            if !saisie.a_larguer.remove(&r) {
                saisie.a_larguer.insert(r);
            }
        }
        r if let Some(t) = travail_de(r) => (saisie.travail, saisie.dose) = (t, None),
        r => {
            let consigne = saisie.travail.consigne(depot, r);
            if consigne.is_some() {
                saisie.choisir_lot = false;
                return consigne;
            }
            // Un second clic referme le réglage.
            let ouverte = saisie.dose.take().is_some_and(|d| (d.depot, d.ressource) == (depot, r));
            if !ouverte {
                saisie.dose = doser(depot, r);
                if saisie.dose.is_none() {
                    toast.montrer("Plus de place à bord pour ce lot".to_owned());
                }
            }
        }
    }
    None
}

/// Dépôts ouverts que montre la liste, le plus proche de `centre` d'abord, avec leur distance : les [`MAX_DEPOTS`]
/// plus proches, dont le dernier cède sa place à `ouvert`, celui qu'on a ouvert d'un clic dans le monde.
fn retenus(depots: &[DepotVue], centre: Pos, ouvert: Option<u32>) -> Vec<(f32, &DepotVue)> {
    let mut depots: Vec<_> = depots.iter().filter(|d| !d.ferme).map(|d| (d.pos.distance(centre), d)).collect();
    depots.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.numero.cmp(&y.1.numero)));
    if let Some(k) = depots.iter().skip(MAX_DEPOTS).position(|x| Some(x.1.numero) == ouvert) {
        depots.swap(MAX_DEPOTS - 1, MAX_DEPOTS + k);
    }
    depots.truncate(MAX_DEPOTS);
    depots
}

/// Titre de la liste, et ce que fait un clic.
fn titre_et_aide(saisie: &super::saisie::SaisieOrdre) -> (&'static str, &'static str) {
    if saisie.choisir_depot {
        return ("Ravitailler", "Clic sur le dépôt, puis sur une unité du groupe · Échap : annuler");
    }
    if saisie.largage {
        return ("Navette de largage", "Clic sur un lot : le cocher · sur un dépôt : l'ouvrir · Échap : annuler");
    }
    let aide = match saisie.travail {
        Travail::Emballer(Colis::Conteneur) => "Clic sur un lot : ses palettes vont en conteneurs · Échap : annuler",
        Travail::Charger if saisie.navette => "Clic sur un lot : régler la quantité, puis où livrer · Échap : annuler",
        Travail::Charger => "Clic sur un lot : régler la quantité. Il s'ajoute à ce qui est à bord · Échap : annuler",
        _ => "Clic sur un lot : le traiter en entier · sur un dépôt : l'ouvrir · Échap : annuler",
    };
    ("Charger", aide)
}

/// Touche C, Échap, clic sur une ligne ; liste refaite quand elle change.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn choisir(
    mut commands: Commands,
    a: Res<Affichage>,
    (state, connection): (Res<StateRes>, Option<NonSend<Connection>>),
    (clavier, souris): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    touches: Res<crate::options::Touches>,
    (sel, mut saisie): (Res<SelectionRes>, ResMut<super::saisie::SaisieOrdre>),
    (mut toast, mut retours): (ResMut<Toast>, MessageWriter<Retour>),
    mut patrouillage: ResMut<Patrouillage>,
    boutons: Query<(&BoutonLot, &RelativeCursorPosition)>,
    mut panneau: Query<&mut Node, With<PanneauLots>>,
    liste: Query<Entity, With<ListeLots>>,
    mut libelles: Query<(&mut Text, Has<TitreLots>), Or<(With<TitreLots>, With<AideLots>)>>,
    lieux: Res<crate::carte_lieux::CarteLieux>,
    g: Res<Gabarit>,
    mut faite: Local<(Vec<Ligne>, bool)>,
) {
    let s = &state.0;
    let c = s.catalogue.as_ref();
    let unites = sel.connues.unites(&s.unites);
    // Un avion de transport choisi seul charge aussi (fret aérien).
    let aeronefs = sel.connues.aeronefs(&s.aeronefs);
    if *a != Affichage::Commandement || clavier.just_pressed(KeyCode::Escape) {
        super::saisie::fermer_les_lots(saisie.reborrow());
    } else {
        let possible = |o| commandement::possible(o, &sel.selection, &unites, &aeronefs, c);
        // Un navire a son propre panneau ([`super::fret`]).
        if touches.juste(crate::options::Action::Charger, &clavier)
            && crate::fret::cargos(s, &sel.selection.0).is_empty()
        {
            match possible(Ordre::Charger) {
                Ok(()) => ouvrir(&mut saisie, &mut toast),
                Err(pourquoi) => toast.montrer(pourquoi.to_owned()),
            }
        }
        if touches.juste(crate::options::Action::Ravitailler, &clavier) {
            match possible(Ordre::Ravitailler) {
                Ok(()) => ouvrir_ravitailler(&mut saisie, &mut toast),
                Err(pourquoi) => toast.montrer(pourquoi.to_owned()),
            }
        }
    }
    // Plus d'avion choisi : la navette de largage n'a plus personne.
    if saisie.largage && super::patrouille::largueurs(s, &sel).is_empty() {
        saisie.choisir_lot = false;
        saisie.largage = false;
    }
    if saisie.choisir_lot
        && souris.just_pressed(MouseButton::Left)
        && let Some((b, _)) = boutons.iter().find(|(_, r)| r.cursor_over())
    {
        let doser = |depot, r| {
            let (c, d) = (c?, s.depots.iter().find(|d| d.numero == depot)?);
            let leve = unites.iter().any(|u| sel.selection.0.contains(&u.numero) && emballage::leve(c, u.genre));
            let reste = Travail::Charger.lots(c, d, leve).into_iter().find(|x| x.0 == r)?.1;
            dose::ouvrir(s, &sel, (depot, r, reste))
        };
        let consigne = cliquer(b, &mut saisie, &mut patrouillage, doser, &mut *toast);
        if let (Some(consigne), Some(connection)) = (consigne, &connection) {
            let fret = commandement::vehicules_fret(&sel.selection, &unites, c);
            super::envoyer(connection, vec![(fret, consigne)], None, &mut *toast, &mut retours);
        }
    }
    let Ok(mut noeud) = panneau.single_mut() else { return };
    let d = if saisie.choisir_lot { Display::Flex } else { Display::None };
    if noeud.display != d {
        noeud.display = d;
    }
    if !saisie.choisir_lot {
        return;
    }
    let (Some(c), Some(textes), Ok(e)) = (c, s.textes.as_ref(), liste.single()) else { return };
    let Some(centre) = commandement::centre(&sel.selection, &unites, &aeronefs) else { return };
    let depots = retenus(&s.depots, centre, saisie.depot_ouvert);
    let depots = depots.into_iter().map(|(m, d)| (m, d, lieux.nom_depot(d))).collect();
    let choisies = unites.iter().filter(|u| sel.selection.0.contains(&u.numero));
    let contenu = Contenu {
        depots,
        leve: choisies.map(|u| u.genre).any(|g| emballage::leve(c, g)),
        depots_seuls: saisie.choisir_depot,
        travail: (!commandement::vehicules_fret(&sel.selection, &unites, Some(c)).is_empty()).then_some(saisie.travail),
        largage: saisie.largage.then_some(&saisie.a_larguer),
        navette: saisie.navette,
        regle: saisie.dose.as_ref().map(|d| (d.depot, d.ressource)),
        ouvert: saisie.depot_ouvert,
    };
    let voulues = lignes(&contenu, c, textes);
    let (titre_voulu, aide) = titre_et_aide(&saisie);
    for (mut t, est_titre) in &mut libelles {
        let v = if est_titre { titre_voulu } else { aide };
        if t.0 != v {
            t.0 = v.to_owned();
        }
    }
    let double = deux_colonnes(&voulues, g.ecran(Element::Listes).x - g.a_cote(Element::Listes));
    if faite.0 == voulues && faite.1 == double {
        return;
    }
    noeud.width = px(if double { LARGEUR_DOUBLE } else { LARGEUR });
    let modele = |r: u16| Sujet::ressource(c, s.affichage.as_ref(), IdRessource(r));
    remplir(&mut commands, e, &voulues, (double, modele));
    *faite = (voulues, double);
}

/// Les lots se rangent sur deux colonnes : ils sont nombreux, et la place (`place` px, du bord gauche du panneau à celui de
/// l'écran) y est.
fn deux_colonnes(lignes: &[Ligne], place: f32) -> bool {
    let lots = lignes.iter().filter(|l| !pleine_largeur(l) && travail_de(l.ressource).is_none()).count();
    lots > UNE_COLONNE && LARGEUR_DOUBLE + MARGE <= place
}

/// Refait les lignes de la liste `e`, le `modele` de chaque lot devant son nom.
fn remplir(
    commands: &mut Commands,
    e: Entity,
    lignes: &[Ligne],
    (double, modele): (bool, impl Fn(u16) -> Option<Sujet>),
) {
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        if !lignes.iter().any(|x| x.ressource == DEPOT) {
            l.spawn(texte("Aucun dépôt connu n'a de stock.", 18.0, DOUX));
        }
        for x in lignes {
            if x.ressource == DOSE {
                dose::poser(l, x.choisie);
                continue;
            }
            let (fond, bord) = if x.choisie { (AMI_FOND, AMI) } else { (CADRE, TRAIT) };
            let mut lot = l.spawn((
                BoutonLot(x.depot, x.ressource),
                RelativeCursorPosition::default(),
                Node {
                    width: percent(largeur(x, double)),
                    align_items: AlignItems::Center,
                    column_gap: px(12),
                    padding: UiRect::axes(px(8), px(3)),
                    border: UiRect::all(px(1)),
                    ..default()
                },
                BackgroundColor(fond),
                BorderColor::all(bord),
            ));
            mener(&mut lot, (x.ressource < TRAVAUX).then(|| entree(Rubrique::Ressources, x.ressource)));
            lot.with_children(|b| {
                if let Some(m) = modele(x.ressource).filter(|_| x.ressource < TRAVAUX) {
                    b.spawn(tournante(m, MODELE));
                }
                b.spawn((
                    Node { flex_grow: 1.0, flex_shrink: 1.0, ..default() },
                    children![texte(x.nom.clone(), 17.0, PAPIER)],
                ));
                b.spawn(texte(x.quantite.clone(), 17.0, DOUX));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::catalogue::{Contenu as Brut, TypeRessource, UniteCompte};
    use beta1_common::protocol::ConteneurVue;

    /// Un dépôt à `x` mètres du centre de sa tile.
    fn depot(numero: u32, x: f32, stocks: &[(u16, f32)]) -> DepotVue {
        DepotVue {
            numero,
            pos: Pos::new(100, 6800, x, 0.0),
            rayon: 50.0,
            stocks: stocks.to_vec(),
            emballes: vec![],
            conteneurs: vec![],
            mairie: false,
            ferme: false,
            ruine: None,
            navire: None,
            fosse: None,
        }
    }

    #[test]
    fn la_liste_garde_les_depots_proches_et_celui_qu_on_a_ouvert() {
        let mut depots: Vec<DepotVue> = (0..7).map(|k| depot(k, 60.0 - 10.0 * k as f32, &[])).collect();
        depots[6].ferme = true;
        let centre = depots[6].pos;
        let vus = |ouvert| retenus(&depots, centre, ouvert).iter().map(|x| x.1.numero).collect::<Vec<_>>();
        assert_eq!(vus(None), [5, 4, 3, 2], "sans celui qui est fermé, le plus proche d'abord");
        assert_eq!(vus(Some(4)), [5, 4, 3, 2]);
        assert_eq!(vus(Some(0)), [5, 4, 3, 0]);
        assert_eq!(retenus(&depots, centre, None)[1].0, 20.0);
    }

    #[test]
    fn l_aide_dit_ce_que_fait_un_clic() {
        let mut s = crate::interface::saisie::SaisieOrdre::default();
        assert_eq!(titre_et_aide(&s).0, "Charger");
        let simple = titre_et_aide(&s).1;
        s.navette = true;
        let navette = titre_et_aide(&s).1;
        s.travail = Travail::Emballer(Colis::Palette);
        let palettes = titre_et_aide(&s).1;
        s.travail = Travail::Emballer(Colis::Conteneur);
        let conteneurs = titre_et_aide(&s).1;
        let aides = std::collections::BTreeSet::from([simple, navette, palettes, conteneurs]);
        assert_eq!(aides.len(), 4, "une par travail");
        s.largage = true;
        assert_eq!(titre_et_aide(&s).0, "Navette de largage");
        s.choisir_depot = true;
        assert_eq!(titre_et_aide(&s).0, "Ravitailler");
    }

    #[test]
    fn deux_colonnes_si_l_ecran_les_porte() {
        let ligne =
            |ressource| Ligne { depot: 1, ressource, nom: String::new(), quantite: String::new(), choisie: false };
        // Les travaux et les lignes de toute la largeur ne sont pas des lots.
        let liste = |lots: u16| -> Vec<Ligne> {
            [TRAVAUX, NAVETTE, TRANSVASER, DEPOT].into_iter().chain(0..lots).map(ligne).collect()
        };
        assert!(!deux_colonnes(&liste(12), 1920.0 - GAUCHE));
        assert!(deux_colonnes(&liste(13), 1920.0 - GAUCHE));
        assert!(!deux_colonnes(&liste(13), 1280.0 - GAUCHE));
    }

    #[test]
    fn un_seul_depot_deplie_et_lots_coches() {
        let r =
            |id: &str, masse| TypeRessource { id: id.into(), unite: UniteCompte::Piece, masse, volume: 1.0, feu: 0.0 };
        let c = Catalogue::new(Brut { ressources: vec![r("eau", 1.0), r("rations", 2.0)], ..Default::default() });
        let (c, t) = (c.unwrap(), Textes::default());
        let d = |numero, stocks: &[(u16, f32)]| depot(numero, 0.0, stocks);
        // Le plus proche est vide : c'est le suivant qui s'ouvre.
        let (a, b, e) = (d(0, &[(0, 0.0)]), d(1, &[(0, 5000.0), (1, 500.0)]), d(2, &[(1, 10.0)]));
        let (rien, un) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::from([1]));
        let contenu = |ouvert, coches| {
            let depots = [&a, &b, &e].into_iter().enumerate().map(|(k, d)| (k as f32 * 100.0, d, format!("D{k}")));
            Contenu {
                depots: depots.collect(),
                depots_seuls: false,
                largage: coches,
                navette: false,
                regle: None,
                travail: None,
                leve: false,
                ouvert,
            }
        };
        let vues = |x: Contenu| -> Vec<(u32, u16, bool)> {
            lignes(&x, &c, &t).iter().map(|l| (l.depot, l.ressource, l.choisie)).collect()
        };
        assert_eq!(
            vues(contenu(None, None)),
            [(0, NAVETTE, false), (0, DEPOT, false), (1, DEPOT, true), (1, 0, false), (1, 1, false), (2, DEPOT, false)]
        );
        // Navette de largage : tout le dépôt (5 + 1 t), tant que rien n'est coché.
        let l = lignes(&contenu(None, Some(&rien)), &c, &t);
        assert_eq!((l[2].ressource, l[2].quantite.as_str()), (TOUT, "6 t"));
        let v = vues(contenu(Some(1), Some(&un)));
        assert_eq!(v[2..5], [(1, TRACER, true), (1, 0, false), (1, 1, true)]);
        // Le lot qu'on règle : coché, son réglage dessous, sur toute la largeur.
        let l = lignes(&Contenu { regle: Some((1, 0)), navette: true, ..contenu(None, None) }, &c, &t);
        let regle: Vec<_> = l[3..6].iter().map(|x| (x.ressource, x.choisie)).collect();
        assert_eq!(regle, [(0, true), (DOSE, true), (1, false)]);
        assert!(pleine_largeur(&l[4]) && travail_de(DOSE).is_none());
        // Un véhicule à fret : les travaux en tête ; emballer ne propose pas la navette. Ce contenu
        // n'emballe rien : aucun lot.
        let v = vues(Contenu { travail: Some(Travail::Charger), ..contenu(None, None) });
        assert_eq!(v[..7].iter().map(|x| x.2).collect::<Vec<_>>(), [true, false, false, false, false, false, false]);
        assert_eq!((v[5].1, v[6].1, v.len()), (TRANSVASER, NAVETTE, 12));
        let v = vues(Contenu { travail: Some(Travail::Deballer), ..contenu(None, None) });
        assert_eq!(v[4..], [(0, TRAVAUX + 4, true), (0, DEPOT, false), (1, DEPOT, true), (2, DEPOT, false)]);
        assert_eq!((0..5).filter_map(|k| travail_de(TRAVAUX + k)).collect::<Vec<_>>(), Travail::TOUS);
        assert_eq!([0, NAVETTE, TRANSVASER].map(travail_de), [None; 3]);
        // Un camion à bras compte aussi ce qui est en conteneurs.
        let conteneurs = vec![ConteneurVue { nombre: 1, contenu: vec![(1, 40.0)] }];
        let plein = DepotVue { conteneurs, ..d(1, &[(0, 5000.0)]) };
        for (leve, lots) in [(false, 1), (true, 2)] {
            let depots = vec![(0.0, &plein, "D".to_owned())];
            let l = lignes(&Contenu { depots, leve, ..contenu(None, None) }, &c, &t);
            assert_eq!(l.iter().filter(|x| x.ressource < TRAVAUX).count(), lots);
            assert_eq!(l.last().unwrap().nom.ends_with(" · dans 1 conteneur"), leve);
        }
        // Un autre dépôt ouvert : le premier se replie.
        let v = vues(contenu(Some(2), Some(&rien)));
        assert_eq!(v, [(0, DEPOT, false), (1, DEPOT, false), (2, DEPOT, true), (2, TOUT, true), (2, 1, false)]);
    }
}
