//! Contrôle exclusif d'un régiment ou d'un groupement tactique (H-03), au panneau de sélection et au menu Organigramme : qui
//! commande ceux de la sélection, et de quoi le prendre, le garder encore ou le rendre.

use std::collections::BTreeMap;

use beta1_common::protocol::{CibleVerrou, ClientMessage, VerrouVue};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use crate::annonces::{Annonce, Annoncer};
use crate::app::{SelectionRes, StateRes};
use crate::charte::*;
use crate::discussion::Pseudo;
use crate::joueurs;
use crate::reseau::Connection;
use crate::state::ClientState;
use crate::verrous::{BIENTOT, regiment, reste};

/// Ce que fait un clic.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoutonVerrou {
    /// En prendre le contrôle, ou le garder encore.
    Prendre(CibleVerrou),
    Rendre(CibleVerrou),
}

/// Un régiment ou un groupement de la sélection, et qui le commande.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Controle {
    cible: CibleVerrou,
    nom: String,
    qui: Qui,
}

#[derive(Debug, Clone, PartialEq)]
enum Qui {
    Tous,
    /// Ce joueur : sa couleur, et le temps qu'il lui reste.
    Moi(u16, String),
    /// Un autre : son pseudo, sa couleur, et le temps qu'il lui reste.
    Autre(String, u16, String),
}

impl From<VerrouVue> for Qui {
    fn from(v: VerrouVue) -> Qui {
        let reste = reste(v.reste);
        if v.a_moi { Qui::Moi(v.couleur, reste) } else { Qui::Autre(v.auteur, v.couleur, reste) }
    }
}

fn nom(s: &ClientState, sel: &SelectionRes, cible: CibleVerrou) -> String {
    match cible {
        CibleVerrou::Regiment(f) => s.nom_de_formation(&sel.textes.clone().unwrap_or_default(), f, false),
        CibleVerrou::Groupement(n) => {
            s.groupements.get(n).map_or_else(|| "Groupement".to_owned(), |g| format!("« {} »", g.nom))
        }
    }
}

/// Qui commande cette cible.
pub(super) fn controle(s: &ClientState, sel: &SelectionRes, cible: CibleVerrou) -> Option<Controle> {
    let qui = s.verrous.de(cible, s.tick?).map_or(Qui::Tous, Qui::from);
    Some(Controle { cible, nom: nom(s, sel, cible), qui })
}

/// Qui commande le régiment et le groupement de la sélection, quand elle est toute de l'un ou de l'autre.
pub(super) fn controles(s: &ClientState, sel: &SelectionRes) -> Vec<Controle> {
    let choisies = &sel.selection.0;
    let regiment = regiment(&s.organigramme, choisies).map(CibleVerrou::Regiment);
    let groupement = s.groupements.commun(choisies).map(|g| CibleVerrou::Groupement(g.numero));
    groupement.into_iter().chain(regiment).filter_map(|c| controle(s, sel, c)).collect()
}

/// Qui commande ce qui est pris, en deux mots, et sa couleur.
pub(super) fn pris(s: &ClientState) -> BTreeMap<CibleVerrou, (String, u16)> {
    let dit = |v: VerrouVue| {
        let qui = if v.a_moi { "à vous".to_owned() } else { format!("à {}", v.auteur) };
        (v.cible, (qui, v.couleur))
    };
    s.verrous.en_cours(s.tick.unwrap_or(0)).map(dit).collect()
}

/// La ligne qui le dit, et ses boutons.
pub(super) fn ligne(p: &mut ChildSpawnerCommands, c: &Controle) {
    let (dit, couleur) = match &c.qui {
        Qui::Tous => (format!("{} : ouvert à tous", c.nom), DOUX),
        Qui::Moi(joueur, reste) => (format!("{} : à vous, {reste}", c.nom), joueurs::couleur(*joueur)),
        Qui::Autre(auteur, joueur, reste) => (format!("{} : à {auteur}, {reste}", c.nom), joueurs::couleur(*joueur)),
    };
    let place = Node {
        flex_wrap: FlexWrap::Wrap,
        column_gap: px(8),
        row_gap: px(3),
        align_items: AlignItems::Center,
        ..default()
    };
    p.spawn(place).with_children(|l| {
        l.spawn(texte(dit, 17.0, couleur));
        match c.qui {
            Qui::Tous => bouton(l, BoutonVerrou::Prendre(c.cible), "Contrôle exclusif"),
            Qui::Moi(..) => {
                bouton(l, BoutonVerrou::Prendre(c.cible), "Renouveler");
                bouton(l, BoutonVerrou::Rendre(c.cible), "Rendre");
            }
            Qui::Autre(..) => {}
        }
    });
}

fn bouton(p: &mut ChildSpawnerCommands, action: BoutonVerrou, nom: &'static str) {
    p.spawn((
        action,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![texte(nom, 17.0, PAPIER)],
    ));
}

/// Clic sur un de ces boutons : la demande part au serveur, qui répond par la liste.
pub(super) fn cliquer(
    connection: Option<NonSend<Connection>>,
    (souris, pseudo): (Res<ButtonInput<MouseButton>>, Res<Pseudo>),
    mut boutons: Query<(&BoutonVerrou, &RelativeCursorPosition, &mut BorderColor)>,
) {
    for (b, r, mut bord) in &mut boutons {
        let dessus = r.cursor_over();
        bord.set_if_neq(BorderColor::all(if dessus { TOUCHE } else { TRAIT }));
        if !dessus || !souris.just_pressed(MouseButton::Left) {
            continue;
        }
        let demande = match *b {
            BoutonVerrou::Prendre(cible) => ClientMessage::Verrouiller { cible, auteur: pseudo.0.clone() },
            BoutonVerrou::Rendre(cible) => ClientMessage::Liberer { cible },
        };
        if !connection.as_ref().is_some_and(|c| c.send(&demande.encode())) {
            warn!("contrôle exclusif : demande non envoyée");
        }
    }
}

/// Dit au joueur qu'un régiment ou un groupement est à lui, qu'il ne l'est plus pour longtemps, puis qu'il ne l'est plus.
pub(super) fn prevenir(
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    mut annonces: MessageWriter<Annonce>,
    mut miens: Local<BTreeMap<CibleVerrou, bool>>,
) {
    let s = &state.0;
    let Some(tick) = s.tick.filter(|_| state.is_changed()) else { return };
    // Vrai : il finit bientôt.
    let a_moi: BTreeMap<CibleVerrou, bool> =
        s.verrous.en_cours(tick).filter(|v| v.a_moi).map(|v| (v.cible, v.reste <= BIENTOT)).collect();
    if *miens == a_moi {
        return;
    }
    for (n, bientot) in &a_moi {
        match (miens.get(n), bientot) {
            (None, _) => annonces.montrer(format!("{} : à vous pour 5 minutes", nom(s, &sel, *n))),
            (Some(false), true) => annonces.montrer(format!("{} : à renouveler, il reste 1 minute", nom(s, &sel, *n))),
            _ => {}
        }
    }
    for n in miens.keys().filter(|n| !a_moi.contains_key(n)) {
        annonces.montrer(format!("{} : de nouveau ouvert à tous", nom(s, &sel, *n)));
    }
    *miens = a_moi;
}
