//! Alertes communes dans le HUD (D-04) : la liste du serveur (`Alertes`), la même
//! pour tous, en haut à droite : genre, unité, depuis quand. Comme une console
//! de supervision : ce qui demande une action, le plus récent d'abord ; un clic
//! choisit l'unité et la caméra la suit. Pas de résumé du front (D-04).
//!
//! **Journal des alertes** (accessibilité, C-08) : chaque alerte vue depuis l'arrivée dans
//! la partie, avec son heure de début et de fin, à relire à son rythme (bouton « Journal »
//! du bandeau ou F4), page par page ; comme le journal d'une console de supervision, à côté
//! de la liste des alertes en cours. Gardé en mémoire le temps de la partie.

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::protocol::{AlerteVue, GenreAlerte, TICKS_PER_SECOND};

use super::charte::*;
use super::{BANDEAU, Suivi, panneau};
use crate::app::{SelectionRes, StateRes};
use crate::selection::Selection;

/// Alertes affichées au plus ; les autres sont comptées.
const MAX_LIGNES: usize = 6;
/// Entrées gardées au plus dans le journal (les plus anciennes partent).
const JOURNAL_MAX: usize = 500;
/// Entrées par page du journal.
const PAR_PAGE: usize = 10;

/// Colonne du haut à droite : les territoires (posés plus tard, en tête), puis les
/// alertes ; ils se suivent sans se chevaucher.
#[derive(Component)]
pub struct ColonneDroite;
/// Panneau des alertes.
#[derive(Component)]
pub(super) struct PanneauAlertes;
/// Contenu du panneau.
#[derive(Component)]
pub(super) struct ListeAlertes;
/// Une alerte : clic, son unité.
#[derive(Component)]
pub(super) struct BoutonAlerte(u32);

/// Une alerte vue : son début et, une fois réglée, sa fin.
#[derive(Debug, Clone, PartialEq)]
pub struct Entree {
    pub unite: u32,
    pub genre: GenreAlerte,
    pub pos: beta1_common::geo::Pos,
    /// Tick de début (celui du serveur), et de fin quand l'alerte a quitté la liste.
    pub depuis: u64,
    pub fin: Option<u64>,
}

/// Journal des alertes de la partie, les plus anciennes d'abord.
#[derive(Resource, Default)]
pub struct Journal {
    pub entrees: Vec<Entree>,
    pub ouvert: bool,
    page: usize,
}

impl Journal {
    /// Note les alertes nouvelles de la liste `alertes` reçue au tick `tick`, et la fin de
    /// celles qui l'ont quittée ; vrai si le journal a changé.
    pub fn noter(&mut self, alertes: &[AlerteVue], tick: u64) -> bool {
        let mut change = false;
        for e in self.entrees.iter_mut().filter(|e| e.fin.is_none()) {
            if !alertes.iter().any(|a| (a.unite, a.genre, a.depuis) == (e.unite, e.genre, e.depuis)) {
                e.fin = Some(tick);
                change = true;
            }
        }
        for a in alertes {
            let vue = self.entrees.iter().rev().any(|e| (e.unite, e.genre, e.depuis) == (a.unite, a.genre, a.depuis));
            if !vue {
                self.entrees.push(Entree { unite: a.unite, genre: a.genre, pos: a.pos, depuis: a.depuis, fin: None });
                change = true;
            }
        }
        if self.entrees.len() > JOURNAL_MAX {
            let trop = self.entrees.len() - JOURNAL_MAX;
            self.entrees.drain(..trop);
        }
        change
    }

    /// Entrées de la page `page`, les plus récentes d'abord, et le nombre de pages.
    pub fn page(&self, page: usize) -> (Vec<&Entree>, usize) {
        let pages = self.entrees.len().div_ceil(PAR_PAGE).max(1);
        let page = page.min(pages - 1);
        (self.entrees.iter().rev().skip(page * PAR_PAGE).take(PAR_PAGE).collect(), pages)
    }
}

/// Page du journal affichée : page, nombre de pages, lignes (texte, fin).
type PageFaite = (usize, usize, Vec<(String, String)>);

/// Bouton « Journal » du bandeau.
#[derive(Component)]
pub struct BoutonJournal;
/// Panneau du journal et son contenu.
#[derive(Component)]
pub(super) struct PanneauJournal;
#[derive(Component)]
pub(super) struct ListeJournal;
/// Ce qui se clique dans le journal : une entrée (son rang), une page, fermer.
#[derive(Component, Clone, Copy)]
pub(super) enum ClicJournal {
    Entree(usize),
    Page(bool),
    Fermer,
}

/// Bouton « Journal » du bandeau, avec sa touche.
pub fn bouton_journal() -> impl Bundle {
    (
        BoutonJournal,
        super::Bloque,
        RelativeCursorPosition::default(),
        Node {
            padding: UiRect::axes(px(10), px(2)),
            column_gap: px(8),
            align_items: AlignItems::Center,
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![
            texte("Journal", 19.0, PAPIER),
            super::options::touche_action(crate::options::Action::JournalAlertes, "F4")
        ],
    )
}

/// Genre en mots.
pub fn genre(g: GenreAlerte) -> &'static str {
    match g {
        GenreAlerte::MunitionsBasses => "Munitions basses",
        GenreAlerte::CarburantBas => "Carburant bas",
        GenreAlerte::PisteBloquee => "Piste bloquée",
        GenreAlerte::BlesseGrave => "Blessé grave",
        GenreAlerte::BlessePsychique => "Blessé psychique",
        GenreAlerte::Debandade => "Débandade",
        GenreAlerte::Releve => "Relève",
        GenreAlerte::Malade => "Malade",
        GenreAlerte::Vivres => "Faim, soif",
        GenreAlerte::Attaquee => "Unité attaquée",
        GenreAlerte::ChantierBloque => "Chantier bloqué",
    }
}

/// Âge en mots : « à l'instant », « 40 s », « 3 min », « 2 h ».
pub fn age(secondes: u64) -> String {
    match secondes {
        0..10 => "à l'instant".to_owned(),
        10..60 => format!("{secondes} s"),
        60..3600 => format!("{} min", secondes / 60),
        _ => format!("{} h", secondes / 3600),
    }
}

/// Lignes affichées : (unité, texte, âge), et le nombre des autres.
type Lignes = (Vec<(u32, String, String)>, usize);

/// Lignes à afficher : (unité, texte, âge), les plus récentes d'abord, [`MAX_LIGNES`] au
/// plus, et le nombre des autres. `nom` donne le nom d'une unité.
pub fn lignes(alertes: &[AlerteVue], tick: u64, nom: impl Fn(u32) -> String) -> Lignes {
    let mut a: Vec<&AlerteVue> = alertes.iter().collect();
    a.sort_by(|x, y| y.depuis.cmp(&x.depuis).then(x.unite.cmp(&y.unite)));
    let autres = a.len().saturating_sub(MAX_LIGNES);
    let l = a
        .into_iter()
        .take(MAX_LIGNES)
        .map(|x| {
            let s = tick.saturating_sub(x.depuis) / u64::from(TICKS_PER_SECOND);
            (x.unite, format!("{} · {}", genre(x.genre), nom(x.unite)), age(s))
        })
        .collect();
    (l, autres)
}

/// Panneau (à la création de l'interface), caché sans alerte, dans la colonne de droite.
pub(super) fn poser(commands: &mut Commands) {
    let colonne = commands
        .spawn((
            ColonneDroite,
            Node {
                position_type: PositionType::Absolute,
                right: px(12),
                top: px(BANDEAU + 12.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                row_gap: px(10),
                ..default()
            },
        ))
        .id();
    let e = panneau(commands, Node { width: px(380), display: Display::None, ..default() }, PanneauAlertes);
    commands.entity(colonne).add_child(e);
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(8)), FlexDirection::Column, 4.0)).with_children(|i| {
            i.spawn(titre("Alertes", 20.0));
            i.spawn((ListeAlertes, Node { flex_direction: FlexDirection::Column, row_gap: px(3), ..default() }));
        });
    });
    let j = panneau(commands, Node { width: px(460), display: Display::None, ..default() }, PanneauJournal);
    commands.entity(colonne).add_child(j);
    commands.entity(j).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(8)), FlexDirection::Column, 4.0)).with_children(|i| {
            i.spawn(titre("Journal des alertes", 20.0));
            i.spawn((ListeJournal, Node { flex_direction: FlexDirection::Column, row_gap: px(3), ..default() }));
        });
    });
}

/// Heure légale « 14:05:12 » d'un tick, dans la zone `zone` ; `None` avant l'horloge du serveur.
fn heure_du_tick(s: &crate::state::ClientState, zone: u8, tick: u64) -> Option<String> {
    let (t0, h0) = s.horloge?;
    let ms = h0 + (tick as i64 - t0 as i64) * 1000 / i64::from(TICKS_PER_SECOND);
    let secondes = ms.div_euclid(1000).rem_euclid(60);
    Some(format!("{}:{secondes:02}", crate::ciel::heure_locale(zone, ms).replace(" h ", ":")))
}

/// Journal des alertes : tenu à chaque image ; ouvert par F4 ou le bouton du bandeau ; un
/// clic sur une entrée y porte la caméra (et suit l'unité), comme une alerte en cours.
#[allow(clippy::too_many_arguments)]
pub(super) fn journal(
    mut commands: Commands,
    state: Res<StateRes>,
    souris: Res<ButtonInput<MouseButton>>,
    clavier: Res<ButtonInput<KeyCode>>,
    touches: Res<crate::options::Touches>,
    mut j: ResMut<Journal>,
    (mut sel, mut suivi, mut vue): (ResMut<SelectionRes>, ResMut<Suivi>, ResMut<crate::app::VueRes>),
    bouton: Query<&RelativeCursorPosition, With<BoutonJournal>>,
    clics: Query<(&ClicJournal, &RelativeCursorPosition)>,
    mut panneau: Query<&mut Node, With<PanneauJournal>>,
    contenu: Query<Entity, With<ListeJournal>>,
    menu: Res<super::options::Menu>,
    mut fait: Local<Option<PageFaite>>,
) {
    let s = &state.0;
    j.bypass_change_detection().noter(&s.alertes, s.tick_unites);
    // Menu d'options ouvert : ses clics ne vont pas au journal dessous.
    let clic = souris.just_pressed(MouseButton::Left) && !menu.ouvert;
    if touches.juste(crate::options::Action::JournalAlertes, &clavier)
        || (clic && bouton.iter().any(RelativeCursorPosition::cursor_over))
    {
        j.ouvert = !j.ouvert;
        j.page = 0;
    }
    if clic
        && j.ouvert
        && let Some((c, _)) = clics.iter().find(|(_, r)| r.cursor_over())
    {
        match *c {
            ClicJournal::Fermer => j.ouvert = false,
            ClicJournal::Page(suivante) => j.page = if suivante { j.page + 1 } else { j.page.saturating_sub(1) },
            ClicJournal::Entree(k) => {
                if let Some(e) = j.entrees.get(k) {
                    // L'unité, si elle est encore là ; sinon le lieu de l'alerte.
                    if s.unites.iter().any(|u| u.numero == e.unite) {
                        sel.selection = Selection([e.unite].into_iter().collect());
                        suivi.0 = Some(vec![e.unite]);
                    } else if let Some(v) = vue.0.as_mut() {
                        suivi.0 = None;
                        v.centre = e.pos;
                    }
                }
            }
        }
    }
    if let Ok(mut n) = panneau.single_mut() {
        let d = if j.ouvert { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
    if !j.ouvert {
        *fait = None;
        return;
    }
    let zone = vue.0.as_ref().map_or(0, |v| v.zone());
    let nom = |n: u32| {
        let genre = s.unites.iter().find(|u| u.numero == n).map(|u| u.genre);
        match (genre, s.catalogue.as_ref(), sel.textes.as_ref()) {
            (Some(g), Some(c), Some(t)) => t.nom_unite(c, g),
            _ => format!("unité {n}"),
        }
    };
    let (entrees, pages) = j.page(j.page);
    let page = j.page.min(pages - 1);
    let total = j.entrees.len();
    let lignes: Vec<(String, String)> = entrees
        .iter()
        .map(|e| {
            let debut = heure_du_tick(s, zone, e.depuis).unwrap_or_default();
            let fin = match e.fin.and_then(|f| heure_du_tick(s, zone, f)) {
                Some(h) => format!("réglée à {h}"),
                None => "en cours".to_owned(),
            };
            (format!("{debut} · {} · {}", genre(e.genre), nom(e.unite)), fin)
        })
        .collect();
    let voulu = (page, pages, lignes);
    if fait.as_ref() == Some(&voulu) {
        return;
    }
    let Ok(c) = contenu.single() else { return };
    commands.entity(c).despawn_children();
    commands.entity(c).with_children(|l| {
        if total == 0 {
            l.spawn(texte("Aucune alerte depuis l'arrivée dans la partie.", 17.0, DOUX));
        }
        for (k, (t, fin)) in voulu.2.iter().enumerate() {
            // Rang dans le journal : les plus récentes d'abord.
            let rang = total - 1 - (page * PAR_PAGE + k);
            let en_cours = fin == "en cours";
            l.spawn((
                ClicJournal::Entree(rang),
                RelativeCursorPosition::default(),
                Node {
                    width: percent(100),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::axes(px(6), px(2)),
                    border: UiRect::all(px(1)),
                    ..default()
                },
                BackgroundColor(CADRE),
                BorderColor::all(if en_cours { alerte() } else { TRAIT }),
                children![
                    texte(t.clone(), 17.0, if en_cours { alerte() } else { PAPIER }),
                    texte(fin.clone(), 16.0, DOUX)
                ],
            ));
        }
        l.spawn(Node { column_gap: px(8), align_items: AlignItems::Center, ..default() }).with_children(|b| {
            for (c, t) in [(ClicJournal::Page(false), "‹"), (ClicJournal::Page(true), "›")] {
                b.spawn((
                    c,
                    RelativeCursorPosition::default(),
                    Node {
                        width: px(30),
                        justify_content: JustifyContent::Center,
                        border: UiRect::all(px(1)),
                        ..default()
                    },
                    BackgroundColor(CADRE),
                    BorderColor::all(TRAIT),
                    children![texte(t, 18.0, PAPIER)],
                ));
            }
            b.spawn(texte(format!("page {} / {pages} · {total} alertes", page + 1), 16.0, DOUX));
            b.spawn(Node { flex_grow: 1.0, ..default() });
            b.spawn((
                ClicJournal::Fermer,
                RelativeCursorPosition::default(),
                Node { padding: UiRect::axes(px(8), px(0)), border: UiRect::all(px(1)), ..default() },
                BackgroundColor(CADRE),
                BorderColor::all(TRAIT),
                children![texte("Fermer", 17.0, PAPIER)],
            ));
        });
    });
    *fait = Some(voulu);
}

/// Liste refaite quand elle change (l'âge compris, à la seconde) ; clic sur une alerte.
#[allow(clippy::too_many_arguments)]
pub(super) fn liste(
    mut commands: Commands,
    state: Res<StateRes>,
    souris: Res<ButtonInput<MouseButton>>,
    mut sel: ResMut<SelectionRes>,
    mut suivi: ResMut<Suivi>,
    mut vue: ResMut<crate::app::VueRes>,
    boutons: Query<(&BoutonAlerte, &RelativeCursorPosition)>,
    mut panneau: Query<&mut Node, With<PanneauAlertes>>,
    contenu: Query<Entity, With<ListeAlertes>>,
    mut faite: Local<Lignes>,
) {
    let s = &state.0;
    if souris.just_pressed(MouseButton::Left)
        && let Some((b, _)) = boutons.iter().find(|(_, r)| r.cursor_over())
    {
        // Un chantier bloqué : la vue y va (ce n'est pas une unité qu'on suit).
        let chantier =
            s.alertes.iter().find(|a| a.unite == b.0 && a.genre == GenreAlerte::ChantierBloque).map(|a| a.pos);
        match (chantier, vue.0.as_mut()) {
            (Some(p), Some(v)) => {
                suivi.0 = None;
                v.centre = p;
            }
            _ => {
                sel.selection = Selection([b.0].into_iter().collect());
                suivi.0 = Some(vec![b.0]);
            }
        }
    }
    let nom = |n: u32| {
        let genre = s.unites.iter().find(|u| u.numero == n).map(|u| u.genre);
        // Un chantier : son type (les chantiers sont numérotés dans la suite des unités).
        let chantier = || s.constructions.values().flatten().find(|c| c.numero == n).map(|c| c.genre);
        match (genre, s.catalogue.as_ref(), sel.textes.as_ref()) {
            (Some(g), Some(c), Some(t)) => t.nom_unite(c, g),
            (None, Some(c), Some(t)) => chantier().map_or_else(|| format!("unité {n}"), |g| t.nom_construction(c, g)),
            _ => format!("unité {n}"),
        }
    };
    let voulues = lignes(&s.alertes, s.tick_unites, nom);
    if let Ok(mut n) = panneau.single_mut() {
        let d = if voulues.0.is_empty() { Display::None } else { Display::Flex };
        if n.display != d {
            n.display = d;
        }
    }
    let Ok(e) = contenu.single() else { return };
    if *faite == voulues {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        for (unite, t, a) in &voulues.0 {
            l.spawn((
                BoutonAlerte(*unite),
                RelativeCursorPosition::default(),
                Node {
                    width: percent(100),
                    justify_content: JustifyContent::SpaceBetween,
                    column_gap: px(10),
                    padding: UiRect::axes(px(6), px(2)),
                    border: UiRect::all(px(1)),
                    ..default()
                },
                BackgroundColor(CADRE),
                BorderColor::all(alerte()),
                children![texte(t.clone(), 17.0, alerte()), texte(a, 17.0, DOUX)],
            ));
        }
        if voulues.1 > 0 {
            l.spawn(texte(format!("et {} autres", voulues.1), 16.0, DOUX));
        }
    });
    *faite = voulues;
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::{Pos, TileId};

    fn alerte(unite: u32, depuis: u64) -> AlerteVue {
        AlerteVue {
            unite,
            genre: GenreAlerte::MunitionsBasses,
            pos: Pos { tile: TileId { ix: 396, iy: 6931 }, local: [0.0; 2] },
            depuis,
        }
    }

    #[test]
    fn journal_debut_et_fin() {
        let mut j = Journal::default();
        let a = alerte(1, 100);
        let b = alerte(2, 140);
        assert!(j.noter(&[a], 120));
        assert!(!j.noter(&[a], 130), "déjà notée");
        assert!(j.noter(&[a, b], 150));
        assert!(j.noter(&[b], 200), "la première est réglée");
        assert_eq!(j.entrees[0].fin, Some(200));
        assert_eq!(j.entrees[1].fin, None);
        // La même unité, une nouvelle alerte du même genre : une nouvelle entrée.
        assert!(j.noter(&[b, alerte(1, 300)], 310));
        assert_eq!(j.entrees.len(), 3);
        let (page, pages) = j.page(0);
        assert_eq!((page[0].depuis, pages), (300, 1), "les plus récentes d'abord");
        // Borné : les plus anciennes partent.
        for k in 0..(JOURNAL_MAX as u64 + 20) {
            j.noter(&[alerte(9, 1_000 + k)], 1_000 + k);
        }
        assert_eq!(j.entrees.len(), JOURNAL_MAX);
        assert_eq!(j.page(999).0.len(), PAR_PAGE, "page au-delà : la dernière");
    }

    #[test]
    fn plus_recentes_d_abord_et_bornees() {
        let t = u64::from(TICKS_PER_SECOND);
        let a: Vec<AlerteVue> = (0..9).map(|k| alerte(k, k as u64 * 60 * t)).collect();
        let (l, autres) = lignes(&a, 8 * 60 * t + 5 * t, |n| format!("u{n}"));
        assert_eq!((l.len(), autres), (MAX_LIGNES, 3));
        assert_eq!(l[0], (8, "Munitions basses · u8".to_owned(), "à l'instant".to_owned()));
        assert_eq!(l[1].2, "1 min");
        assert_eq!(age(45), "45 s");
        assert_eq!(age(7_300), "2 h");
    }
}
