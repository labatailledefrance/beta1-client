//! Production des usines et des raffineries tenues (A-09) : le menu **Production** de la barre des affichages, qui les liste
//! avec où elles en sont, et, dans la fenêtre du contenu ([`super::fenetre`]), la file de l'une d'elles, à la Factorio. Un
//! clic sur une recette l'ajoute au bout de la file, pour un lot, cinq ou sans fin ; chaque tâche s'avance, se recule ou se
//! retire. La logique pure est dans [`crate::production`].

use beta1_common::protocol::{GesteFile, MAX_FILE};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::Suivi;
use super::barre::{Contenu, MenuBarre, MenuOuvert};
use super::fenetre::{DuJeu, Fenetre, cadre_de_tuile, grille, image};
use super::renvois::mener;
use crate::annonces::Annonce;
use crate::app::{SelectionRes, StateRes, VueRes};
use crate::carte_lieux::CarteLieux;
use crate::charte::*;
use crate::contenu::Quoi;
use crate::production::{Cle, Site, arret, ordre, part};
use crate::renvois::de_la_chose;
use crate::reseau::Connection;
use crate::sons::Retour;

/// Largeur du menu (px).
pub(super) const LARGEUR: f32 = 560.0;

/// Ce que fait un clic.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) enum BoutonSite {
    /// La caméra y va, et sa fenêtre s'ouvre.
    Ouvrir(Cle, beta1_common::geo::Pos),
    /// Sa file change ainsi.
    File(Cle, GesteFile),
}

/// Où en est le site de la fenêtre, et la barre de son lot en cours : seuls à changer à chaque instant.
#[derive(Component)]
pub(super) struct EtatSite(Cle);
#[derive(Component)]
pub(super) struct BarreSite(Cle);

/// Un site du menu, et sa distance en mots.
type Ligne = (Site, String);

/// Clic sur un site du menu, ou sur sa file.
pub(super) fn cliquer(
    connection: Option<NonSend<Connection>>,
    souris: Res<ButtonInput<MouseButton>>,
    (mut fenetre, mut suivi): (ResMut<Fenetre>, ResMut<Suivi>),
    (mut viser, mut annonces, mut retours): (
        MessageWriter<crate::app::Viser>,
        MessageWriter<Annonce>,
        MessageWriter<Retour>,
    ),
    mut boutons: Query<(&BoutonSite, &RelativeCursorPosition, &mut BackgroundColor)>,
) {
    let mut clic = None;
    for (b, r, mut fond) in &mut boutons {
        let dessus = r.cursor_over();
        fond.set_if_neq(BackgroundColor(if dessus { ACTIF } else { CADRE }));
        if dessus && souris.just_pressed(MouseButton::Left) {
            clic = Some(*b);
        }
    }
    match clic {
        Some(BoutonSite::Ouvrir(cle, p)) => {
            suivi.0 = None;
            viser.write(crate::app::Viser::centre(p));
            fenetre.ouverte = Some(Quoi::Site(cle));
        }
        Some(BoutonSite::File(cle, geste)) => {
            let Some(c) = &connection else { return };
            super::envoyer(c, vec![ordre(cle, geste)], None, &mut annonces, &mut retours);
        }
        None => {}
    }
}

/// Liste des sites, les plus proches du point visé d'abord, refaite quand ce qu'elle montre change.
pub(super) fn liste(
    mut commands: Commands,
    ouvert: Res<MenuOuvert>,
    (state, sel, vue): (Res<StateRes>, Res<SelectionRes>, Res<VueRes>),
    lieux: Res<CarteLieux>,
    contenus: Query<(Entity, &Contenu)>,
    mut faite: Local<Option<Vec<Ligne>>>,
) {
    if ouvert.0 != Some(MenuBarre::Production) {
        return;
    }
    let (Some(textes), Some(v)) = (&sel.textes, &vue.0) else { return };
    let Some((e, _)) = contenus.iter().find(|(_, c)| c.0 == MenuBarre::Production) else { return };
    let mut sites: Vec<(f32, Site)> =
        lieux.sites(&state.0, textes).into_iter().map(|s| (s.pos.distance(v.centre), s)).collect();
    sites.sort_by(|a, b| a.0.total_cmp(&b.0));
    let voulues: Vec<Ligne> = sites.into_iter().map(|(d, s)| (s, super::logistique::distance(d))).collect();
    if faite.as_ref() == Some(&voulues) {
        return;
    }
    commands.entity(e).despawn_children().with_children(|l| {
        let dit = if voulues.is_empty() {
            "Aucune usine ni raffinerie tenue."
        } else {
            "Un clic sur un site y mène et ouvre sa file de production."
        };
        l.spawn(texte(dit, 17.0, DOUX));
        for x in &voulues {
            site(l, x);
        }
    });
    *faite = Some(voulues);
}

/// Un site du menu : son nom, où il en est, qui y travaille.
fn site(l: &mut ChildSpawnerCommands, (s, distance): &Ligne) {
    let cadre = Node {
        width: percent(100),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        padding: UiRect::axes(px(8), px(4)),
        border: UiRect::all(px(1)),
        row_gap: px(3),
        ..default()
    };
    let ouvrir = (BoutonSite::Ouvrir(s.cle, s.pos), RelativeCursorPosition::default());
    l.spawn((ouvrir, cadre, BackgroundColor(CADRE), BorderColor::all(TRAIT))).with_children(|b| {
        b.spawn(texte(format!("{} · {distance}", s.nom), 19.0, PAPIER));
        b.spawn(texte(s.etat.clone(), 17.0, if arrete(s) { CUIVRE } else { PAPIER }));
        if !s.equipe.is_empty() {
            b.spawn(texte(s.equipe.clone(), 17.0, DOUX));
        }
        if s.vue.is_some() {
            jauge(b, s, ());
        }
    });
}

/// Un lot entamé n'avance pas.
fn arrete(s: &Site) -> bool {
    s.vue.as_ref().is_some_and(|v| arret(v).is_some())
}

/// La part faite du lot en cours ; `marque` : sur la barre qui grandit.
fn jauge(b: &mut ChildSpawnerCommands, s: &Site, marque: impl Bundle) {
    let fait = s.vue.as_ref().map_or(0.0, part);
    b.spawn((Node { width: percent(100), height: px(7), ..default() }, BackgroundColor(TRAIT))).with_child((
        Node { width: percent(fait * 100.0), height: percent(100), ..default() },
        BackgroundColor(if arrete(s) { CUIVRE } else { TOUCHE }),
        marque,
    ));
}

/// Le même site sans ce qui change à chaque instant : sa fenêtre ne se refait pas pour si peu ([`avancer`]).
pub(super) fn sans_avancement(mut s: Site) -> Site {
    s.etat.clear();
    if let Some(t) = s.vue.as_mut().and_then(|v| v.file.first_mut()) {
        t.avancement = 0;
    }
    s
}

/// Tient à jour où en est le site de la fenêtre, et sa barre.
pub(super) fn avancer(
    (state, sel, lieux): (Res<StateRes>, Res<SelectionRes>, Res<CarteLieux>),
    mut etats: Query<(&EtatSite, &mut Text)>,
    mut barres: Query<(&BarreSite, &mut Node)>,
) {
    let Some(textes) = &sel.textes else { return };
    for (e, mut t) in &mut etats {
        if let Some(s) = lieux.site(&state.0, textes, e.0)
            && t.0 != s.etat
        {
            t.0 = s.etat;
        }
    }
    for (b, mut n) in &mut barres {
        let fait = percent(state.0.productions.get(&b.0).map_or(0.0, part) * 100.0);
        if n.width != fait {
            n.width = fait;
        }
    }
}

/// La file de production, en tête de la fenêtre : la tâche en cours d'abord, puis les suivantes.
pub(super) fn file(l: &mut ChildSpawnerCommands, s: &Site, du_jeu: DuJeu) {
    let tete = Node { justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center, ..default() };
    l.spawn(tete).with_children(|t| {
        t.spawn(titre("File de production", 19.0));
        if !s.file.is_empty() {
            bouton(t, BoutonSite::File(s.cle, GesteFile::Vider), "Tout arrêter");
        }
    });
    l.spawn((EtatSite(s.cle), texte(s.etat.clone(), 17.0, if arrete(s) { CUIVRE } else { PAPIER })));
    if s.file.is_empty() {
        l.spawn(texte("Rien en file : choisir une recette ci-dessous.", 17.0, DOUX));
        return;
    }
    jauge(l, s, BarreSite(s.cle));
    l.spawn(grille()).with_children(|g| {
        for (k, t) in s.file.iter().enumerate() {
            let (place, recette) = (k as u8, t.recette);
            let mut e = g.spawn(cadre_de_tuile(if k == 0 { AMI } else { TRAIT }));
            mener(&mut e, t.produit.map(de_la_chose));
            e.with_children(|c| {
                image(c, t.produit, du_jeu);
                c.spawn(texte(format!("{}. {}", k + 1, t.lots), 18.0, PAPIER));
                c.spawn(texte(t.nom.clone(), 16.0, PAPIER));
                c.spawn(Node { justify_content: JustifyContent::Center, ..grille() }).with_children(|b| {
                    // Une tâche sans fin reste la dernière.
                    let sans_fin = |k: usize| s.file.get(k).is_none_or(|x| x.sans_fin);
                    let vers =
                        |vers: usize| BoutonSite::File(s.cle, GesteFile::Deplacer { place, recette, vers: vers as u8 });
                    if k > 0 && !t.sans_fin {
                        bouton(b, vers(k - 1), "<");
                    }
                    bouton(b, BoutonSite::File(s.cle, GesteFile::Retirer { place, recette }), "Retirer");
                    if !t.sans_fin && !sans_fin(k + 1) {
                        bouton(b, vers(k + 1), ">");
                    }
                });
            });
        }
    });
}

/// Ce que le site sait faire : un clic l'ajoute à la file.
pub(super) fn recettes(l: &mut ChildSpawnerCommands, s: &Site, du_jeu: DuJeu) {
    l.spawn(titre("Recettes", 19.0));
    if s.file.len() >= MAX_FILE {
        l.spawn(texte("La file est pleine : en retirer une tâche d'abord.", 17.0, CUIVRE));
    }
    l.spawn(grille()).with_children(|g| {
        for x in &s.choix {
            let mut e = g.spawn(cadre_de_tuile(TRAIT));
            mener(&mut e, x.produit.map(de_la_chose));
            e.with_children(|c| {
                image(c, x.produit, du_jeu);
                c.spawn(texte(x.nom.clone(), 17.0, PAPIER));
                c.spawn(texte(x.detail.clone(), 15.0, DOUX));
                c.spawn(Node { justify_content: JustifyContent::Center, ..grille() }).with_children(|b| {
                    for (lots, nom) in [(1, "+1"), (5, "+5"), (0, "Sans fin")] {
                        let geste = GesteFile::Ajouter { recette: x.recette, lots };
                        bouton(b, BoutonSite::File(s.cle, geste), nom);
                    }
                });
            });
        }
    });
}

fn bouton(p: &mut ChildSpawnerCommands, action: BoutonSite, nom: &'static str) {
    p.spawn((
        action,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![texte(nom, 17.0, PAPIER)],
    ));
}
