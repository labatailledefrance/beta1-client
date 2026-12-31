//! Transports, dans l'affichage Logistique (D-03) : combien attendent un ordre et combien de flux tournent, en une ligne ;
//! dépliée, chaque type de transport, puis chaque flux. Un clic sur un type choisit celui qui attend le plus près, un
//! autre clic le suivant ; un clic sur un flux mène à son arrivée. La logique pure est dans [`crate::transports`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::protocol::{Bout, EndroitVu, Garde, Moyen, Sorte, TICKS_PER_SECOND, TransportsVus};

use super::Affichage;
use super::alertes::{Aller, Vers};
use super::recherche::rangee;
use super::renvois::Renvoi;
use crate::app::{SelectionRes, StateRes, VueRes};
use crate::carte_lieux::CarteLieux;
use crate::charte::*;
use crate::recherche::ou;
use crate::renvois::du_type;
use crate::reseau::Connection;
use crate::state::{ClientState, ConnectionStatus};
use crate::textes::Textes;
use crate::transports::{Abonnement, Flux, Parc, Visites, en_tete, flux, parcs};

/// Contenu du volet.
#[derive(Component)]
pub(super) struct ListeTransports;

/// Le volet est déplié ; transports déjà montrés.
#[derive(Resource, Default)]
pub(super) struct Volet {
    ouvert: bool,
    visites: Visites,
}

/// Ce que fait un clic dans le volet.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) enum BoutonTransports {
    /// Le déplie, ou le replie.
    Deplier,
    /// Choisit un transport de ce type qui attend.
    Libre(Moyen, u16),
    /// Mène au bout d'un flux.
    Aller(Vers),
}

/// Dit au serveur que le joueur regarde les transports : tant que l'affichage Logistique est ouvert.
pub(super) fn demander(
    connection: Option<NonSend<Connection>>,
    (state, a): (Res<StateRes>, Res<Affichage>),
    mut abonnement: Local<Abonnement>,
) {
    let Some(connection) = connection else { return };
    if state.0.status != ConnectionStatus::Connected {
        abonnement.oublier();
        return;
    }
    let Some(m) = abonnement.message(*a == Affichage::Logistique) else { return };
    if !connection.send(&m.encode()) {
        warn!("transports non demandés");
        abonnement.oublier();
    }
}

/// Clic : déplier, choisir un transport, aller au bout d'un flux.
pub(super) fn cliquer(
    (a, state, vue): (Res<Affichage>, Res<StateRes>, Res<VueRes>),
    souris: Res<ButtonInput<MouseButton>>,
    mut volet: ResMut<Volet>,
    mut aller: Aller,
    mut boutons: Query<(&BoutonTransports, &RelativeCursorPosition, &mut BackgroundColor)>,
) {
    if *a != Affichage::Logistique {
        return;
    }
    let mut clic = None;
    for (b, r, mut fond) in &mut boutons {
        let dessus = r.cursor_over();
        fond.set_if_neq(BackgroundColor(if dessus { ACTIF } else { CADRE }));
        if dessus && souris.just_pressed(MouseButton::Left) {
            clic = Some(*b);
        }
    }
    match clic {
        Some(BoutonTransports::Deplier) => volet.ouvert = !volet.ouvert,
        Some(BoutonTransports::Libre(moyen, genre)) => {
            let vus = state.0.transports.iter().flat_map(|t| &t.parcs);
            let parc = vus.into_iter().find(|p| (p.moyen, p.genre) == (moyen, genre));
            let (Some(p), Some(v)) = (parc, &vue.0) else { return };
            if let Some(n) = volet.visites.prochain(&p.libres, v.centre) {
                aller.vers(Vers::Unite(n));
            }
        }
        Some(BoutonTransports::Aller(v)) => aller.vers(v),
        None => {}
    }
}

/// Ce que montre le volet.
#[derive(Debug, Clone, PartialEq, Default)]
struct Contenu {
    tete: String,
    /// Replié, rien de plus.
    detail: Option<Detail>,
}

/// Ce que montre le volet déplié : les types de transports, les flux et où chacun mène, combien d'autres flux n'y sont
/// pas.
#[derive(Debug, Clone, PartialEq)]
struct Detail {
    parcs: Vec<Parc>,
    flux: Vec<(Flux, Option<Vers>)>,
    autres: u32,
}

/// Ce que le volet montre, et quand on l'a cherché : la seconde de jeu, déplié ou non, relevé reçu ou non.
#[derive(Default)]
pub(super) struct Fait {
    quand: Option<(u64, bool, bool)>,
    contenu: Contenu,
}

/// Nom d'un bout de flux, vu de `centre`.
fn nom_du_bout(s: &ClientState, textes: &Textes, lieux: &CarteLieux, centre: Pos, b: &Bout) -> String {
    let la = |nom: String, p: Pos| format!("{nom} ({})", ou(Some(p), centre));
    match *b {
        Bout::Stocks { garde, pos } => {
            let nom = lieux.nom_des_stocks(s, textes, &EndroitVu { garde, pos, quantite: 0.0, ferme: false });
            match pos {
                Some(p) => la(nom, p),
                None => nom,
            }
        }
        Bout::Port(p) => lieux.nom_port(p),
        Bout::Chantiers(p) => la("chantiers".to_owned(), p),
        Bout::Formation(f) => s.nom_de_formation(textes, f, false),
        Bout::Unite(n) => s.nom_de(textes, n).unwrap_or_else(|| "une unité".to_owned()),
        Bout::Point(p) => la("point au sol".to_owned(), p),
    }
}

/// Où mène un bout de flux ; `None` : on ne sait pas où il est.
fn vers(s: &ClientState, lieux: &CarteLieux, b: &Bout) -> Option<Vers> {
    match *b {
        Bout::Stocks { garde: Garde::Cale(n) | Garde::Vehicule(n), .. } | Bout::Unite(n) => Some(Vers::Unite(n)),
        Bout::Stocks { pos, .. } => pos.map(Vers::Lieu),
        Bout::Port(p) => lieux.position(p).map(Vers::Lieu),
        Bout::Chantiers(p) | Bout::Point(p) => Some(Vers::Lieu(p)),
        Bout::Formation(f) => super::organigramme::ou_est(s, f).map(Vers::Lieu),
    }
}

/// Ce que montre le volet déplié.
fn detail(
    s: &ClientState,
    (c, textes, lieux): (&Catalogue, &Textes, &CarteLieux),
    centre: Pos,
    t: &TransportsVus,
) -> Detail {
    let un = |f| {
        let mots = flux(f, c, textes, |b| nom_du_bout(s, textes, lieux, centre, b));
        (mots, f.vers.as_ref().or(f.de.as_ref()).and_then(|b| vers(s, lieux, b)))
    };
    Detail { parcs: parcs(t, c, textes), flux: t.flux.iter().map(un).collect(), autres: t.autres }
}

/// Le volet, refait quand ce qu'il montre change ; ce qu'il montre est cherché une fois par seconde de jeu : trouver un
/// lieu d'après sa place est long, et il y a jusqu'à soixante-quatre flux.
pub(super) fn montrer(
    (a, volet): (Res<Affichage>, Res<Volet>),
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    (vue, lieux): (Res<VueRes>, Res<CarteLieux>),
    mut commands: Commands,
    liste: Query<Entity, With<ListeTransports>>,
    mut fait: Local<Fait>,
) {
    if *a != Affichage::Logistique {
        return;
    }
    let s = &state.0;
    let (Some(c), Some(textes), Some(v), Ok(e)) = (&s.catalogue, &sel.textes, &vue.0, liste.single()) else { return };
    let seconde = s.tick.unwrap_or_default() / u64::from(TICKS_PER_SECOND);
    let quand = (seconde, volet.ouvert, s.transports.is_some());
    if fait.quand == Some(quand) {
        return;
    }
    fait.quand = Some(quand);
    let voulu = match &s.transports {
        None => Contenu { tete: "Transports : relevé en cours…".to_owned(), detail: None },
        Some(t) => {
            Contenu { tete: en_tete(t), detail: volet.ouvert.then(|| detail(s, (c, textes, &lieux), v.centre, t)) }
        }
    };
    if fait.contenu == voulu {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| remplir(l, &voulu));
    fait.contenu = voulu;
}

/// Refait le volet.
fn remplir(l: &mut ChildSpawnerCommands, x: &Contenu) {
    let mot = if x.detail.is_some() { "Replier" } else { "Voir" };
    l.spawn((BoutonTransports::Deplier, RelativeCursorPosition::default(), rangee(x.tete.clone(), mot.to_owned())));
    let Some(Detail { parcs, flux, autres }) = &x.detail else { return };
    for p in parcs {
        let sorte = match p.moyen {
            Moyen::Vehicule => Sorte::Unite,
            Moyen::Aeronef => Sorte::Aeronef,
            Moyen::Navire => Sorte::Navire,
            Moyen::Train => Sorte::Train,
        };
        let mut e = l.spawn((rangee(p.nom.clone(), p.detail.clone()), Renvoi(du_type((sorte, p.genre)))));
        if p.attend {
            e.insert(BoutonTransports::Libre(p.moyen, p.genre));
        }
    }
    for (f, but) in flux {
        let mut ligne = l.spawn((
            Node {
                width: percent(100),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(px(8), px(3)),
                border: UiRect::all(px(1)),
                ..default()
            },
            BackgroundColor(CADRE),
            BorderColor::all(TRAIT),
        ));
        ligne.with_children(|b| {
            let bouts = Node { justify_content: JustifyContent::SpaceBetween, column_gap: px(12), ..default() };
            b.spawn((bouts, children![texte(f.titre.clone(), 17.0, PAPIER), texte(f.detail.clone(), 17.0, DOUX)]));
            if !f.trajet.is_empty() {
                b.spawn(texte(f.trajet.clone(), 17.0, DOUX));
            }
        });
        if let Some(v) = but {
            ligne.insert((BoutonTransports::Aller(*v), RelativeCursorPosition::default()));
        }
    }
    if *autres > 0 {
        l.spawn(texte(format!("et {autres} autre{} flux", if *autres > 1 { "s" } else { "" }), 17.0, DOUX));
    }
}
