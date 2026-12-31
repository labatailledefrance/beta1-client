//! Usines et raffineries tenues (A-09), en tête de l'affichage Logistique : ce que fait chacune, où elle en est,
//! et de quoi choisir ce qu'elle fera. Ce qu'un lot prend et donne se lit avant de choisir ; changer de
//! production perd le lot entamé. La logique pure est dans [`crate::production`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::renvois::mener;
use super::{Affichage, Suivi, Toast};
use crate::app::{SelectionRes, StateRes, VueRes};
use crate::charte::*;
use crate::production::{Choix, Cle, Site, arret, ordre, part};
use crate::renvois::de_la_chose;
use crate::reseau::Connection;

/// Contenu de la liste.
#[derive(Component)]
pub(super) struct ListeSites;

/// Site dont les recettes sont dépliées.
#[derive(Resource, Default)]
pub(super) struct Deplie(Option<Cle>);

/// Ce que fait un clic sur un site.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) enum BoutonSite {
    /// La caméra y va.
    Voir(beta1_common::geo::Pos),
    /// Ses recettes se montrent, ou se cachent.
    Deplier(Cle),
    /// Il fait cette recette, ou s'arrête.
    Produire(Cle, Option<u16>),
}

/// Un site de la liste : lui, sa distance en mots, ses recettes dépliées ou non.
type Ligne = (Site, String, bool);

/// Clic sur un site : y aller, déplier ses recettes, en choisir une, l'arrêter.
pub(super) fn cliquer(
    a: Res<Affichage>,
    connection: Option<NonSend<Connection>>,
    souris: Res<ButtonInput<MouseButton>>,
    (mut deplie, mut suivi, mut toast): (ResMut<Deplie>, ResMut<Suivi>, ResMut<Toast>),
    mut viser: MessageWriter<crate::app::Viser>,
    mut boutons: Query<(&BoutonSite, &RelativeCursorPosition, &mut BackgroundColor)>,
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
        Some(BoutonSite::Voir(p)) => {
            suivi.0 = None;
            viser.write(crate::app::Viser::centre(p));
        }
        Some(BoutonSite::Deplier(cle)) => deplie.0 = (deplie.0 != Some(cle)).then_some(cle),
        Some(BoutonSite::Produire(cle, recette)) => {
            let Some(c) = &connection else { return };
            super::envoyer(c, vec![ordre(cle, recette)], None, &mut toast);
            deplie.0 = None;
        }
        None => {}
    }
}

/// Liste des sites, les plus proches du point visé d'abord, refaite quand ce qu'elle montre change.
pub(super) fn liste(
    mut commands: Commands,
    (a, deplie): (Res<Affichage>, Res<Deplie>),
    (state, sel, vue): (Res<StateRes>, Res<SelectionRes>, Res<VueRes>),
    lieux: Res<crate::carte_lieux::CarteLieux>,
    contenu: Query<Entity, With<ListeSites>>,
    mut faite: Local<Option<Vec<Ligne>>>,
) {
    if *a != Affichage::Logistique {
        return;
    }
    let (Some(textes), Some(v), Ok(e)) = (&sel.textes, &vue.0, contenu.single()) else { return };
    let mut sites: Vec<(f32, Site)> =
        lieux.sites(&state.0, textes).into_iter().map(|s| (s.pos.distance(v.centre), s)).collect();
    sites.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ligne = |(d, s): (f32, Site)| {
        let ouvert = deplie.0 == Some(s.cle);
        (s, super::logistique::distance(d), ouvert)
    };
    let voulues: Vec<Ligne> = sites.into_iter().map(ligne).collect();
    if faite.as_ref() == Some(&voulues) {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        if voulues.is_empty() {
            l.spawn(texte("Aucune usine ni raffinerie tenue.", 17.0, DOUX));
        }
        for x in &voulues {
            site(l, x);
        }
    });
    *faite = Some(voulues);
}

/// Un site : son nom, où il en est, ses boutons, et ses recettes s'il est déplié.
fn site(l: &mut ChildSpawnerCommands, (s, distance, ouvert): &Ligne) {
    let cadre = Node {
        width: percent(100),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        padding: UiRect::axes(px(8), px(4)),
        border: UiRect::all(px(1)),
        row_gap: px(4),
        ..default()
    };
    l.spawn((cadre, BackgroundColor(CADRE), BorderColor::all(TRAIT))).with_children(|b| {
        bouton(b, BoutonSite::Voir(s.pos), &format!("{} · {distance}", s.nom), 19.0);
        let arretee = s.vue.as_ref().is_some_and(|v| arret(v).is_some());
        b.spawn(texte(s.etat.clone(), 17.0, if arretee { CUIVRE } else { PAPIER }));
        if !s.equipe.is_empty() {
            b.spawn(texte(s.equipe.clone(), 17.0, DOUX));
        }
        if let Some(v) = &s.vue {
            b.spawn((Node { width: percent(100), height: px(7), ..default() }, BackgroundColor(TRAIT))).with_child((
                Node { width: percent(part(v) * 100.0), height: percent(100), ..default() },
                BackgroundColor(if arretee { CUIVRE } else { TOUCHE }),
            ));
        }
        b.spawn(Node { column_gap: px(8), ..default() }).with_children(|r| {
            if s.a_choisir() {
                let nom = if *ouvert { "Replier" } else { "Choisir la production" };
                bouton(r, BoutonSite::Deplier(s.cle), nom, 17.0);
            }
            if s.vue.is_some() {
                bouton(r, BoutonSite::Produire(s.cle, None), "Arrêter", 17.0);
            }
        });
        if *ouvert {
            let en_cours = s.vue.map(|v| v.recette);
            for x in s.choix.iter().filter(|x| Some(x.recette) != en_cours) {
                recette(b, s.cle, x);
            }
        }
    });
}

/// Une recette qu'on peut choisir : son nom, à cliquer, et ce qu'un lot prend et donne.
fn recette(b: &mut ChildSpawnerCommands, cle: Cle, x: &Choix) {
    let mut e = bouton(b, BoutonSite::Produire(cle, Some(x.recette)), &x.nom, 17.0);
    mener(&mut e, x.produit.map(de_la_chose));
    b.spawn((
        texte(x.detail.clone(), 17.0, DOUX),
        Node { margin: UiRect::left(px(10)), max_width: percent(96), ..default() },
    ));
}

fn bouton<'a>(p: &'a mut ChildSpawnerCommands, action: BoutonSite, nom: &str, taille: f32) -> EntityCommands<'a> {
    p.spawn((
        action,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![texte(nom.to_owned(), taille, PAPIER)],
    ))
}
