//! L'écran des tutoriels, ouvert par son bouton de la barre ou sa touche (F11) : il couvre tout, sans rien laisser voir du
//! jeu, qui continue derrière. À gauche, les chapitres et leurs tutoriels ; à droite, l'étape qu'on lit : sa scène animée
//! ([`scene`]), son texte, et de quoi aller à la suivante. Tant qu'il est là, ni le clavier ni la souris ne vont au jeu.
//! Où l'on en est : [`lecture::Lecture`].

use beta1_common::affichage::tutoriels::{Morceau, Tutoriel};
use bevy::ecs::message::MessageCursor;
use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::menu::AuMenu;
use super::{Bloque, defilement};
use crate::app::StateRes;
use crate::charte::*;
use crate::cinema::Cinema;
use crate::options::reglages::ReglerTouche;
use crate::options::{Action, Touches};
use crate::state::ClientState;
use crate::tutoriels::{colle, du_scenario, mots, nom_touche};

pub(super) mod lecture;
pub(super) mod scene;

use lecture::Lecture;

/// Largeur de la liste des tutoriels, et taille du texte d'une étape (px).
const LISTE: f32 = 290.0;
const TEXTE: f32 = 26.0;
/// Hauteur gardée au texte (px), trois lignes : la scène garde sa taille d'une étape à l'autre.
const HAUTEUR_TEXTE: f32 = 90.0;

/// Le bouton de la barre des affichages.
#[derive(Component)]
pub(super) struct BoutonTutoriels;

/// L'écran, et la page qu'il montre : tutoriel, étape, pause.
#[derive(Component, Default)]
pub(super) struct Racine(Option<(usize, usize, bool)>);

/// Ce qui se remplit : la liste une fois, le reste à chaque page.
#[derive(Component, Clone, Copy)]
pub(super) enum Zone {
    Liste,
    Titre,
    Texte,
    Navigation,
}

/// La liste des tutoriels.
#[derive(Component)]
pub(super) struct Liste;

/// Ce que fait un clic.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Clic {
    Fermer,
    Precedent,
    Suivant,
    Pause,
    Tutoriel(usize),
    Etape(usize),
}

/// Les tutoriels du scénario que joue le serveur.
fn tutoriels(s: &ClientState) -> Vec<&Tutoriel> {
    let tous = s.affichage.as_ref().map_or(&[][..], |a| a.tutoriels());
    du_scenario(tous, s.scenario().map(|x| x.id.as_str()))
}

/// Combien d'étapes a chacun.
fn etapes(s: &ClientState) -> Vec<usize> {
    tutoriels(s).iter().map(|t| t.etapes.len()).collect()
}

fn fermer(lecture: &mut Lecture, touches: &mut MessageWriter<ReglerTouche>) {
    lecture.ouvert = false;
    touches.write(ReglerTouche::Bloquer(false));
}

/// Ce que demande un clic ou une touche.
fn suivre_le_geste(c: Clic, lecture: &mut Lecture, touches: &mut MessageWriter<ReglerTouche>, etapes: &[usize]) {
    let page = match c {
        Clic::Fermer => return fermer(lecture, touches),
        Clic::Pause => {
            lecture.pause = !lecture.pause;
            return;
        }
        Clic::Precedent => lecture.avant(etapes),
        Clic::Suivant => lecture.apres(etapes),
        Clic::Tutoriel(t) => Some((t, 0)),
        Clic::Etape(e) => Some((lecture.tutoriel, e)),
    };
    if let Some((t, e)) = page {
        lecture.aller(t, e, etapes);
    }
}

/// Le clavier va à l'écran ouvert : Échap ou sa touche le ferme, les flèches tournent les pages, Espace arrête la scène. Le
/// reste du jeu n'en voit rien ; une touche encore tenue le reste, pour ne pas passer pour une autre pression.
pub(super) fn clavier(
    mut frappes: ResMut<Messages<KeyboardInput>>,
    mut lues: Local<MessageCursor<KeyboardInput>>,
    mut clavier: ResMut<ButtonInput<KeyCode>>,
    (state, reglees): (Res<StateRes>, Res<Touches>),
    mut lecture: ResMut<Lecture>,
    mut touches: MessageWriter<ReglerTouche>,
) {
    if !lecture.ouvert {
        lues.clear(&frappes);
        return;
    }
    for e in lues.read(&frappes).filter(|e| e.state == ButtonState::Pressed) {
        let sienne = reglees.de(Action::Tutoriels).contains(&Some(e.key_code));
        let geste = match e.key_code {
            KeyCode::Escape if !e.repeat => Clic::Fermer,
            _ if sienne && !e.repeat => Clic::Fermer,
            KeyCode::Space if !e.repeat => Clic::Pause,
            KeyCode::ArrowLeft => Clic::Precedent,
            KeyCode::ArrowRight => Clic::Suivant,
            KeyCode::ArrowUp => Clic::Tutoriel(lecture.tutoriel.saturating_sub(1)),
            KeyCode::ArrowDown => Clic::Tutoriel(lecture.tutoriel + 1),
            _ => continue,
        };
        suivre_le_geste(geste, &mut lecture, &mut touches, &etapes(&state.0));
        if !lecture.ouvert {
            break;
        }
    }
    lues.clear(&frappes);
    frappes.clear();
    clavier.clear();
}

/// Clic sur le bouton de la barre, ou sa touche : l'écran s'ouvre à la page qu'on lisait. Pas pendant qu'on filme.
pub(super) fn ouvrir(
    (clavier, souris): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    boutons: Query<&RelativeCursorPosition, With<BoutonTutoriels>>,
    (state, cinema, reglees): (Res<StateRes>, Res<Cinema>, Res<Touches>),
    mut lecture: ResMut<Lecture>,
    mut touches: MessageWriter<ReglerTouche>,
) {
    let clic = souris.just_pressed(MouseButton::Left) && !crate::renvois::alt(&clavier);
    let voulu = reglees.juste(Action::Tutoriels, &clavier) || (clic && boutons.iter().any(|r| r.cursor_over));
    if !voulu || cinema.actif || cinema.combat {
        return;
    }
    let (t, e) = (lecture.tutoriel, lecture.etape);
    lecture.aller(t, e, &etapes(&state.0));
    lecture.ouvert = true;
    touches.write(ReglerTouche::Bloquer(true));
}

/// Plus de partie : plus d'écran.
pub(super) fn quitter(mut lecture: ResMut<Lecture>, mut touches: MessageWriter<ReglerTouche>) {
    if lecture.ouvert {
        fermer(&mut lecture, &mut touches);
    }
}

/// Clics dans l'écran, et allure de ses boutons.
pub(super) fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    state: Res<StateRes>,
    mut lecture: ResMut<Lecture>,
    mut touches: MessageWriter<ReglerTouche>,
    mut boutons: Query<(&Clic, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor)>,
) {
    let mut clic = None;
    for (c, r, mut fond, mut bord) in &mut boutons {
        if r.cursor_over && souris.just_pressed(MouseButton::Left) {
            clic = Some(*c);
        }
        let choisi = match *c {
            Clic::Tutoriel(t) => t == lecture.tutoriel,
            Clic::Etape(e) => e == lecture.etape,
            _ => false,
        };
        let (f, b) = match (choisi, r.cursor_over) {
            (true, _) if matches!(c, Clic::Etape(_)) => (PAPIER, PAPIER),
            (true, _) => (AMI_FOND, AMI),
            (false, true) => (ACTIF, PAPIER),
            (false, false) => (CADRE, TRAIT),
        };
        fond.set_if_neq(BackgroundColor(f));
        bord.set_if_neq(BorderColor::all(b));
    }
    if let Some(c) = clic {
        suivre_le_geste(c, &mut lecture, &mut touches, &etapes(&state.0));
    }
}

/// L'écran paraît et disparaît.
pub(super) fn montrer(
    mut commands: Commands,
    (lecture, state): (Res<Lecture>, Res<StateRes>),
    racines: Query<Entity, With<Racine>>,
) {
    if !lecture.ouvert {
        racines.iter().for_each(|e| commands.entity(e).despawn());
    } else if racines.is_empty() {
        poser(&mut commands, tutoriels(&state.0).is_empty());
    }
}

fn colonne(gap: f32) -> Node {
    Node { flex_direction: FlexDirection::Column, row_gap: px(gap), ..default() }
}

/// Une colonne qui prend la place que les autres lui laissent.
fn reste(gap: f32) -> Node {
    Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(0), min_height: px(0), ..colonne(gap) }
}

/// L'écran, sa page encore blanche ; `vide` : il n'y a rien à lire.
fn poser(commands: &mut Commands, vide: bool) {
    let plein = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        padding: UiRect::axes(px(22), px(14)),
        ..colonne(10.0)
    };
    let racine = (
        Racine::default(),
        AuMenu,
        Bloque,
        RelativeCursorPosition::default(),
        GlobalZIndex(900),
        BackgroundColor(ENCRE),
    );
    commands.spawn((racine, plein)).with_children(|p| {
        let haut = Node { justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center, ..default() };
        p.spawn(haut).with_children(|h| {
            h.spawn(titre("Tutoriels", 32.0));
            bouton(h, Clic::Fermer, "Fermer", Some("Échap"), true);
        });
        if vide {
            p.spawn(texte("Ce serveur n'a pas de tutoriel.", 22.0, DOUX));
            return;
        }
        p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: px(22), ..reste(0.0) }).with_children(|c| {
            c.spawn(Node { width: px(LISTE), flex_shrink: 0.0, min_height: px(0), ..colonne(0.0) }).with_children(
                |g| {
                    defilement::poser_libre(g, colonne(2.0), (Liste, Zone::Liste));
                },
            );
            c.spawn(reste(10.0)).with_children(|d| {
                d.spawn((Zone::Titre, Node { flex_shrink: 0.0, ..default() }));
                d.spawn((scene::Cadre::default(), reste(0.0)));
                let lignes = Node {
                    min_height: px(HAUTEUR_TEXTE),
                    flex_shrink: 0.0,
                    flex_wrap: FlexWrap::Wrap,
                    align_content: AlignContent::FlexStart,
                    align_items: AlignItems::Center,
                    column_gap: px(TEXTE * 0.4),
                    ..default()
                };
                d.spawn((Zone::Texte, lignes));
                let bas = Node {
                    flex_shrink: 0.0,
                    flex_wrap: FlexWrap::Wrap,
                    align_items: AlignItems::Center,
                    column_gap: px(12),
                    row_gap: px(6),
                    ..default()
                };
                d.spawn((Zone::Navigation, bas));
            });
        });
    });
}

/// Les chapitres, et sous chacun ses tutoriels.
fn lister(l: &mut ChildSpawnerCommands, liste: &[&Tutoriel]) {
    for (k, t) in liste.iter().enumerate() {
        if k == 0 || liste[k - 1].chapitre != t.chapitre {
            let haut = if k == 0 { 0.0 } else { 10.0 };
            l.spawn((texte(t.chapitre.clone(), 20.0, CUIVRE), Node { margin: UiRect::top(px(haut)), ..default() }));
        }
        l.spawn((Clic::Tutoriel(k), ligne(100.0))).with_child(texte(t.titre.clone(), 19.0, PAPIER));
    }
}

/// Un bouton et sa touche ; `possible` : il mène quelque part.
fn bouton(p: &mut ChildSpawnerCommands, clic: Clic, nom: &str, raccourci: Option<&str>, possible: bool) {
    let noeud = Node {
        padding: UiRect::axes(px(12), px(4)),
        border: UiRect::all(px(1)),
        column_gap: px(8),
        align_items: AlignItems::Center,
        flex_shrink: 0.0,
        ..default()
    };
    let couleurs = (BackgroundColor(CADRE), BorderColor::all(TRAIT));
    p.spawn((clic, RelativeCursorPosition::default(), noeud, couleurs)).with_children(|b| {
        b.spawn(texte(nom, 21.0, if possible { PAPIER } else { ETEINT }));
        if let Some(t) = raccourci {
            b.spawn(touche(t));
        }
    });
}

/// Refait le titre, le texte et la navigation quand la page change.
pub(super) fn remplir(
    mut commands: Commands,
    (lecture, state, touches): (Res<Lecture>, Res<StateRes>, Res<Touches>),
    mut racines: Query<&mut Racine>,
    zones: Query<(Entity, &Zone)>,
) {
    let page = Some((lecture.tutoriel, lecture.etape, lecture.pause));
    let Ok(mut racine) = racines.single_mut() else { return };
    if racine.0 == page {
        return;
    }
    let nouvelle = racine.0.is_none();
    racine.0 = page;
    let liste = tutoriels(&state.0);
    let Some(t) = liste.get(lecture.tutoriel) else { return };
    let Some(etape) = t.etapes.get(lecture.etape) else { return };
    for (e, zone) in zones.iter().filter(|x| nouvelle || !matches!(x.1, Zone::Liste)) {
        commands.entity(e).despawn_children().with_children(|p| match zone {
            Zone::Liste => lister(p, &liste),
            Zone::Titre => {
                p.spawn(titre(&t.titre, 30.0));
            }
            Zone::Texte => ecrire(p, &etape.texte, &touches),
            Zone::Navigation => naviguer(p, &lecture, &liste.iter().map(|t| t.etapes.len()).collect::<Vec<_>>()),
        });
    }
}

/// Un texte, mot par mot, ses touches dessinées comme au clavier.
fn ecrire(p: &mut ChildSpawnerCommands, t: &str, touches: &Touches) {
    for mot in mots(t) {
        p.spawn(Node { align_items: AlignItems::Center, ..default() }).with_children(|m| {
            for morceau in mot {
                match morceau {
                    Morceau::Mots(x) => {
                        let gauche = if colle(x) { TEXTE * 0.3 } else { 0.0 };
                        m.spawn((texte(x, TEXTE, PAPIER), Node { margin: UiRect::left(px(gauche)), ..default() }));
                    }
                    Morceau::Touche(k) => {
                        m.spawn((Node { padding: UiRect::axes(px(7), px(0)), ..default() }, BackgroundColor(TOUCHE)))
                            .with_child(texte(nom_touche(k, touches), TEXTE - 4.0, ENCRE));
                    }
                }
            }
        });
    }
}

/// « Précédent », une case par étape, où l'on en est, pause et « Suivant ».
fn naviguer(p: &mut ChildSpawnerCommands, lecture: &Lecture, etapes: &[usize]) {
    let n = etapes.get(lecture.tutoriel).copied().unwrap_or(0);
    bouton(p, Clic::Precedent, "Précédent", Some("Fl. gauche"), lecture.avant(etapes).is_some());
    p.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() }).with_children(|c| {
        for e in 0..n {
            let noeud = Node { width: px(18), height: px(18), border: UiRect::all(px(1)), ..default() };
            let couleurs = (BackgroundColor(CADRE), BorderColor::all(TRAIT));
            c.spawn((Clic::Etape(e), RelativeCursorPosition::default(), noeud, couleurs));
        }
    });
    p.spawn(texte(format!("Étape {} sur {n}", lecture.etape + 1), 20.0, DOUX));
    p.spawn(Node { flex_grow: 1.0, ..default() });
    bouton(p, Clic::Pause, if lecture.pause { "Reprendre" } else { "Pause" }, Some("Espace"), true);
    bouton(p, Clic::Suivant, "Suivant", Some("Fl. droite"), lecture.apres(etapes).is_some());
}

/// La liste défile jusqu'au tutoriel qu'on lit, quand il change.
pub(super) fn suivre_la_liste(
    lecture: Res<Lecture>,
    lignes: Query<(&Clic, &ComputedNode, &UiGlobalTransform)>,
    mut listes: Query<(&ComputedNode, &UiGlobalTransform, &mut ScrollPosition), With<Liste>>,
    mut vu: Local<Option<usize>>,
) {
    if !lecture.ouvert {
        *vu = None;
        return;
    }
    let Ok((l, place, mut defile)) = listes.single_mut() else { return };
    let sienne = |x: &(&Clic, &ComputedNode, &UiGlobalTransform)| *x.0 == Clic::Tutoriel(lecture.tutoriel);
    let Some((_, n, t)) = lignes.iter().find(sienne).filter(|x| !x.1.is_empty() && *vu != Some(lecture.tutoriel))
    else {
        return;
    };
    *vu = Some(lecture.tutoriel);
    let ecart = t.translation.y - place.translation.y;
    let marge = ((l.size().y - n.size().y) / 2.0).max(0.0);
    let manque = ecart - ecart.clamp(-marge, marge);
    if manque != 0.0 {
        defile.y = (defile.y + manque * l.inverse_scale_factor()).max(0.0);
    }
}
