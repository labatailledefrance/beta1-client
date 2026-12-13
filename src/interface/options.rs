//! Menu d'options (Bevy UI) : graphismes, un réglage à la fois, et touches du clavier
//! réattribuables (clic sur une case, puis la touche voulue). Ouvert par le bouton
//! « Options » du bandeau ou par Échap quand rien n'est en cours (sinon Échap annule
//! d'abord ce qui l'est), et par le menu principal. En partie, il propose « Quitter vers le
//! menu » ; au menu, « Vider le cache ». Le même panneau montre les crédits, ouverts par le
//! menu principal seulement (F-04, 2026-12-12) : le projet, ses données, les œuvres tierces
//! de `ATTRIBUTIONS.md`, page par page, sur un seul écran. Les réglages s'appliquent tout de suite et sont gardés dans les
//! préférences (fichiers `graphismes` et `touches`). La logique pure est dans
//! [`crate::options`].

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::{ButtonState, InputSystems};
use bevy::light::DirectionalLightShadowMap;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};

use super::charte::*;
use super::patrouille::Patrouillage;
use super::{Bloque, Suivi};
use crate::app::{CameraPrincipale, Mode, SelectionRes, ServeurRes, jeu_ouvert};
use crate::carte_lieux::{ecrire_pref, lire_pref};
use crate::commandement::Ordre;
use crate::credits::{self, Oeuvre};
use crate::options::{ARBRES, Action, CARTES_OMBRES, Graphismes, PAR_ACTION, RELIEF, Touches, attribuable};
use crate::pixel::Pixel;
use crate::reseau::Requetes;

/// Fichiers de préférences.
const GRAPHISMES: &str = "graphismes";
const TOUCHES: &str = "touches";
/// Œuvres par page de l'onglet Crédits.
const PAR_PAGE: usize = 12;

/// État du menu.
#[derive(Resource, Default)]
pub struct Menu {
    /// Ouvert : les actions du clavier ne répondent plus, la souris ne va plus au monde.
    pub ouvert: bool,
    onglet: Onglet,
    /// Case qui attend une touche : (action, case).
    capture: Option<(Action, usize)>,
    /// Ligne d'information (conflit, touche attendue).
    message: String,
    /// Page de l'onglet Crédits.
    page: usize,
}

/// Œuvres tierces des crédits, demandées à la première ouverture de l'onglet.
#[derive(Resource, Default)]
struct Credits {
    demande: bool,
    oeuvres: Option<Vec<Oeuvre>>,
    echec: bool,
}

#[derive(Clone, Copy)]
struct ReqCredits;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Onglet {
    #[default]
    Graphismes,
    Touches,
    Credits,
}

/// Un réglage graphique du menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reglage {
    Pixel,
    Ombres,
    CarteOmbres,
    Cascades,
    Relief,
    Batiments,
    Arbres,
    Vsync,
    PleinEcran,
}

impl Reglage {
    const TOUS: [Reglage; 9] = [
        Reglage::Pixel,
        Reglage::Ombres,
        Reglage::CarteOmbres,
        Reglage::Cascades,
        Reglage::Relief,
        Reglage::Batiments,
        Reglage::Arbres,
        Reglage::Vsync,
        Reglage::PleinEcran,
    ];

    fn nom(self) -> &'static str {
        match self {
            Reglage::Pixel => "Passe pixel art",
            Reglage::Ombres => "Ombres",
            Reglage::CarteOmbres => "Carte d'ombres",
            Reglage::Cascades => "Cascades d'ombres",
            Reglage::Relief => "Distance du relief",
            Reglage::Batiments => "Bâtiments jusqu'à",
            Reglage::Arbres => "Distance des arbres",
            Reglage::Vsync => "Synchronisation verticale",
            Reglage::PleinEcran => "Plein écran",
        }
    }

    /// Valeur affichée.
    fn valeur(self, g: &Graphismes) -> String {
        let oui = |b: bool| if b { "Oui" } else { "Non" }.to_owned();
        let km = |x: f32| format!("{} km", x.to_string().replace('.', ","));
        match self {
            Reglage::Pixel => oui(g.pixel),
            Reglage::Ombres => oui(g.ombres),
            Reglage::CarteOmbres => format!("{} px", g.carte_ombres),
            Reglage::Cascades => g.cascades.to_string(),
            Reglage::Relief => km(g.relief),
            Reglage::Batiments => km(g.batiments_km()),
            Reglage::Arbres => km(g.arbres),
            Reglage::Vsync => oui(g.vsync),
            Reglage::PleinEcran => oui(g.plein_ecran),
        }
    }

    /// Note à côté du réglage : ce qui le coupe, ou ce qu'il coûte.
    fn note(self, g: &Graphismes) -> &'static str {
        match self {
            Reglage::Pixel if !crate::pixel::active() => "coupée par LBDF_PIXEL",
            Reglage::CarteOmbres | Reglage::Cascades if !g.ombres => "sans effet : ombres coupées",
            Reglage::CarteOmbres => "plus grande : plus nettes, plus coûteuses",
            Reglage::Cascades => "plus : plus nettes de loin",
            Reglage::Relief => "au-delà : la carte",
            Reglage::Batiments => "au plus la distance du relief",
            Reglage::Vsync if crate::mesure::active() => "coupée par LBDF_MESURE",
            _ => "",
        }
    }

    /// Change le réglage d'un cran (`sens` : -1 ou +1).
    fn changer(self, g: &mut Graphismes, sens: i32) {
        let pas = |v: f32, (_, _, p): (f32, f32, f32)| v + p * sens as f32;
        match self {
            Reglage::Pixel => g.pixel = !g.pixel,
            Reglage::Ombres => g.ombres = !g.ombres,
            Reglage::CarteOmbres => {
                let k = CARTES_OMBRES.iter().position(|&c| c == g.carte_ombres).unwrap_or(2) as i32;
                g.carte_ombres = CARTES_OMBRES[(k + sens).clamp(0, CARTES_OMBRES.len() as i32 - 1) as usize];
            }
            Reglage::Cascades => g.cascades = (i32::from(g.cascades) + sens).clamp(1, 4) as u8,
            Reglage::Relief => g.relief = pas(g.relief, RELIEF),
            Reglage::Batiments => g.batiments = (i32::from(g.batiments) + sens).clamp(1, 3) as u8,
            Reglage::Arbres => g.arbres = pas(g.arbres, ARBRES),
            Reglage::Vsync => g.vsync = !g.vsync,
            Reglage::PleinEcran => g.plein_ecran = !g.plein_ecran,
        }
        *g = g.borne();
    }
}

/// Ce qu'on peut cliquer dans le menu.
#[derive(Component, Clone, Copy)]
enum Clic {
    Onglet(Onglet),
    Case(Action, usize),
    Moins(Reglage),
    Plus(Reglage),
    /// Page précédente (`false`) ou suivante (`true`) des crédits.
    Page(bool),
    ParDefaut,
    Fermer,
    Quitter,
    /// En partie : retour au menu principal (relance du client).
    QuitterVersMenu,
    /// Au menu : vide le cache des autres serveurs.
    ViderCache,
}

#[derive(Component)]
struct RacineMenu;
#[derive(Component)]
struct ContenuMenu;
#[derive(Component)]
struct MessageMenu;
#[derive(Component)]
struct TitreMenu;
#[derive(Component)]
struct BoutonsMenu;

/// Bouton « Options » du bandeau.
#[derive(Component)]
pub struct BoutonOptions;

/// Texte qui montre les touches d'une action ; suit les réglages.
#[derive(Component)]
pub struct EtiquetteAction(pub Action);

/// Réglages lus dans les préférences, appliqués à chaque changement ; menu au jeu seulement.
pub struct OptionsPlugin {
    pub jeu: bool,
}

impl Plugin for OptionsPlugin {
    fn build(&self, app: &mut App) {
        let graphismes = Graphismes::lire(&lire_pref(GRAPHISMES).unwrap_or_default());
        let touches = Touches::lire(&lire_pref(TOUCHES).unwrap_or_default());
        crate::options::publier(&graphismes);
        app.insert_resource(graphismes)
            .insert_resource(touches)
            .init_resource::<Menu>()
            .add_systems(Update, (apprendre, appliquer));
        if self.jeu {
            // Les clics du menu après ceux du jeu (qui ne tournent pas menu ouvert) : un clic
            // qui ferme le menu ne retombe pas sur un bouton du jeu dessous. Avant les polices.
            app.init_resource::<Credits>()
                .insert_non_send(Requetes::<ReqCredits>::new())
                .add_systems(Startup, (poser, essai))
                .add_systems(PreUpdate, echap.after(InputSystems).run_if(jeu_ouvert.or_eager(crate::app::au_menu)))
                .add_systems(Update, charger_credits)
                .add_systems(
                    PostUpdate,
                    (cliquer, capturer, dessiner, etiquettes).chain().before(crate::app::apply_font),
                );
        }
    }
}

/// Condition des clics du jeu : le menu est fermé (`cursor_over` ne voit pas ce qui recouvre
/// un nœud : sans elle, un clic dans le menu irait aussi au bouton du jeu dessous).
pub fn menu_ferme(m: Res<Menu>) -> bool {
    !m.ouvert
}

/// Touche d'une commande, dans le style des touches de l'interface, qui suit les réglages.
pub fn touche_action(a: Action, t: &str) -> impl Bundle {
    (
        Node { padding: UiRect::axes(px(4), px(0)), ..default() },
        BackgroundColor(TOUCHE),
        children![(Text::new(t), Style::Texte(16.0), TextColor(ENCRE), EtiquetteAction(a))],
    )
}

/// Action de la touche d'un ordre (Rejoindre et Embarquer : le clic droit).
pub fn action_ordre(o: Ordre) -> Option<Action> {
    match o {
        Ordre::Rejoindre | Ordre::Embarquer | Ordre::Approvisionner => None,
        Ordre::Tenir => Some(Action::Tenir),
        Ordre::Debarquer => Some(Action::Debarquer),
        Ordre::Patrouiller => Some(Action::Patrouiller),
        Ordre::Frapper => Some(Action::Frapper),
        Ordre::MissionDeFeu => Some(Action::MissionDeFeu),
        Ordre::Larguer => Some(Action::Larguer),
        Ordre::Charger => Some(Action::Charger),
        Ordre::Ravitailler => Some(Action::Ravitailler),
        Ordre::Decontaminer => Some(Action::Decontaminer),
    }
}

/// Bouton « Options » du bandeau du haut.
pub fn bouton_options() -> impl Bundle {
    (
        BoutonOptions,
        Bloque,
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
        children![texte("Options", 19.0, PAPIER), touche("Échap")],
    )
}

/// Retient le nom que le clavier du joueur imprime sur chaque touche pressée.
fn apprendre(mut lues: MessageReader<KeyboardInput>, mut touches: ResMut<Touches>) {
    let mut nouveau = false;
    for e in lues.read() {
        if e.state == ButtonState::Pressed
            && let Key::Character(s) = &e.logical_key
            && attribuable(e.key_code)
        {
            // Sans déclencher la mise à jour des étiquettes pour rien.
            nouveau |= touches.bypass_change_detection().apprendre(e.key_code, s);
        }
    }
    if nouveau {
        touches.set_changed();
        ecrire_pref(TOUCHES, &touches.ecrire());
    }
}

/// Applique les réglages graphiques quand ils changent : distances, passe pixel art,
/// ombres, fenêtre (au jeu seulement : l'éditeur garde la sienne).
fn appliquer(
    g: Res<Graphismes>,
    mode: Res<Mode>,
    mut commands: Commands,
    cameras: Query<(Entity, Has<Pixel>), With<CameraPrincipale>>,
    carte_ombres: Option<ResMut<DirectionalLightShadowMap>>,
    mut fenetres: Query<&mut Window, With<PrimaryWindow>>,
    mut fait: Local<bool>,
) {
    if *fait && !g.is_changed() {
        return;
    }
    *fait = true;
    crate::options::publier(&g);
    let pixel = g.pixel && crate::pixel::active();
    for (e, a) in &cameras {
        if pixel && !a {
            commands.entity(e).insert(Pixel::retenu(0.5));
        } else if !pixel && a {
            commands.entity(e).remove::<Pixel>();
        }
    }
    if let Some(mut o) = carte_ombres
        && o.size != g.carte_ombres
    {
        o.size = g.carte_ombres;
    }
    if *mode != Mode::Jeu {
        return;
    }
    if let Ok(mut f) = fenetres.single_mut() {
        let present =
            if g.vsync && !crate::mesure::active() { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync };
        if f.present_mode != present {
            f.present_mode = present;
        }
        let voulu = if g.plein_ecran {
            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
        } else {
            WindowMode::Windowed
        };
        if f.mode != voulu {
            f.mode = voulu;
        }
    }
}

/// Échap : annule la touche attendue, ferme le menu, ou l'ouvre quand rien n'est en cours
/// (ordre en saisie, élément à poser, patrouille, suivi : Échap les annule d'abord).
#[allow(clippy::too_many_arguments)]
fn echap(
    clavier: Res<ButtonInput<KeyCode>>,
    mut menu: ResMut<Menu>,
    mut touches: ResMut<Touches>,
    sel: Res<SelectionRes>,
    pose: Res<crate::constructions::Pose>,
    patrouillage: Res<Patrouillage>,
    suivi: Res<Suivi>,
    serveur: Res<ServeurRes>,
) {
    if !clavier.just_pressed(KeyCode::Escape) {
        return;
    }
    // Au menu principal, Échap ferme les options ou les crédits, sans rien ouvrir.
    if serveur.au_menu() && !menu.ouvert {
        return;
    }
    if menu.capture.is_some() {
        menu.capture = None;
        menu.message = String::new();
    } else if menu.ouvert {
        fermer(&mut menu, &mut touches);
    } else {
        let en_cours = sel.viser
            || sel.choisir_lot
            || sel.lot.is_some()
            || sel.choisir_depot
            || sel.ravitailler.is_some()
            || pose.choisi.is_some()
            || patrouillage.actif
            || suivi.0.is_some();
        if !en_cours {
            ouvrir(&mut menu, &mut touches);
        }
    }
}

/// Ouvre les options (graphismes), depuis le menu principal.
pub fn ouvrir_options(menu: &mut Menu, touches: &mut Touches) {
    ouvrir(menu, touches);
    menu.onglet = Onglet::Graphismes;
}

/// Ouvre les crédits, depuis le menu principal : un seul écran, sans onglets.
pub fn ouvrir_credits(menu: &mut Menu, touches: &mut Touches) {
    ouvrir(menu, touches);
    menu.onglet = Onglet::Credits;
    menu.page = 0;
}

fn ouvrir(menu: &mut Menu, touches: &mut Touches) {
    menu.ouvert = true;
    menu.capture = None;
    menu.message = String::new();
    touches.bloque = true;
}

fn fermer(menu: &mut Menu, touches: &mut Touches) {
    menu.ouvert = false;
    menu.capture = None;
    menu.message = String::new();
    touches.bloque = false;
}

/// Clics : bouton « Options » du bandeau, puis tout ce qui se clique dans le menu.
#[allow(clippy::too_many_arguments)]
fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    chargement: Res<crate::app::ChargementRes>,
    bouton: Query<&RelativeCursorPosition, With<BoutonOptions>>,
    clics: Query<(&Clic, &RelativeCursorPosition, &InheritedVisibility)>,
    mut menu: ResMut<Menu>,
    mut touches: ResMut<Touches>,
    mut graphismes: ResMut<Graphismes>,
    mut sortie: MessageWriter<AppExit>,
) {
    if !souris.just_pressed(MouseButton::Left) {
        return;
    }
    // Les clics du menu principal passent par son plugin : ici, seulement le menu d'options.
    if !menu.ouvert {
        if chargement.0.ferme && bouton.iter().any(RelativeCursorPosition::cursor_over) {
            ouvrir(&mut menu, &mut touches);
        }
        return;
    }
    let Some((clic, _, _)) = clics.iter().find(|(_, r, v)| v.get() && r.cursor_over()) else { return };
    match *clic {
        Clic::Onglet(o) => {
            menu.onglet = o;
            menu.capture = None;
            menu.message = String::new();
            menu.page = 0;
        }
        Clic::Page(suivante) => {
            menu.page = if suivante { menu.page + 1 } else { menu.page.saturating_sub(1) };
        }
        Clic::Case(a, case) => {
            menu.capture = Some((a, case));
            menu.message = format!(
                "« {} », touche {} : appuyez sur la touche voulue (Retour arrière : vider la case, Échap : annuler).",
                a.nom(),
                case + 1
            );
        }
        Clic::Moins(r) | Clic::Plus(r) => {
            let sens = if matches!(clic, Clic::Plus(_)) { 1 } else { -1 };
            let mut g = *graphismes;
            r.changer(&mut g, sens);
            if g != *graphismes {
                *graphismes = g;
                ecrire_pref(GRAPHISMES, &g.ecrire());
            }
        }
        Clic::ParDefaut if menu.onglet == Onglet::Credits => {}
        Clic::ParDefaut => {
            match menu.onglet {
                Onglet::Graphismes => {
                    *graphismes = Graphismes::default();
                    ecrire_pref(GRAPHISMES, &graphismes.ecrire());
                }
                Onglet::Touches => {
                    touches.par_defaut();
                    touches.bloque = true;
                    ecrire_pref(TOUCHES, &touches.ecrire());
                }
                Onglet::Credits => {}
            }
            menu.capture = None;
            menu.message = "Réglages par défaut remis.".to_owned();
        }
        Clic::Fermer => fermer(&mut menu, &mut touches),
        Clic::Quitter => {
            sortie.write(AppExit::Success);
        }
        Clic::QuitterVersMenu => {
            info!("quitter vers le menu");
            crate::app::relancer(&crate::lancement::Relance::vers_menu(None), &mut sortie);
        }
        Clic::ViderCache => {
            let libere = crate::disque::vider();
            menu.message = format!("Cache vidé : {} Mo libérés (sauf les données du menu, en usage).", libere >> 20);
        }
    }
}

/// Touche attendue : la première pressée va à la case choisie ; une autre action qui l'avait la perd.
fn capturer(mut lues: MessageReader<KeyboardInput>, mut menu: ResMut<Menu>, mut touches: ResMut<Touches>) {
    let pressees: Vec<KeyCode> =
        lues.read().filter(|e| e.state == ButtonState::Pressed && !e.repeat).map(|e| e.key_code).collect();
    let Some((a, case)) = menu.capture else { return };
    let Some(&k) = pressees.iter().find(|&&k| k != KeyCode::Escape) else { return };
    if k == KeyCode::Backspace {
        touches.effacer(a, case);
        menu.message = format!("« {} » : case {} vidée.", a.nom(), case + 1);
    } else if attribuable(k) {
        let nom = touches.etiquette(k);
        menu.message = match touches.donner(a, case, k) {
            Some(b) => format!("« {nom} » va à « {} » ; « {} » ne l'a plus.", a.nom(), b.nom()),
            None => format!("« {nom} » va à « {} ».", a.nom()),
        };
    } else {
        menu.message =
            "Cette touche est réservée (Échap, Entrée, Maj, Ctrl, Alt…) : choisissez-en une autre.".to_owned();
        return;
    }
    menu.capture = None;
    ecrire_pref(TOUCHES, &touches.ecrire());
}

/// Bouton du menu.
fn bouton(clic: Clic, libelle: String, largeur: f32, actif: bool) -> impl Bundle {
    (
        clic,
        RelativeCursorPosition::default(),
        Node {
            width: if largeur > 0.0 { px(largeur) } else { Val::Auto },
            height: px(30),
            padding: UiRect::axes(px(10), px(0)),
            border: UiRect::all(px(1)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(if actif { ACTIF } else { CADRE }),
        BorderColor::all(if actif { AMI } else { TRAIT }),
        children![texte(libelle, 19.0, PAPIER)],
    )
}

/// Essai (`LBDF_OPTIONS=graphismes`, `touches` ou `credits`) : le menu ouvert dès le lancement, sur cet onglet.
fn essai(mut menu: ResMut<Menu>, mut touches: ResMut<Touches>) {
    let onglet = match std::env::var("LBDF_OPTIONS").as_deref() {
        Ok("graphismes") => Onglet::Graphismes,
        Ok("touches") => Onglet::Touches,
        Ok("credits") => {
            ouvrir_credits(&mut menu, &mut touches);
            return;
        }
        _ => return,
    };
    ouvrir(&mut menu, &mut touches);
    menu.onglet = onglet;
}

/// Menu caché, posé au démarrage, par-dessus toute l'interface (écran de chargement compris :
/// il ne s'ouvre qu'une fois le jeu ouvert, sauf à l'essai) ; arrête les clics.
fn poser(mut commands: Commands) {
    commands
        .spawn((
            RacineMenu,
            super::menu::AuMenu,
            Bloque,
            RelativeCursorPosition::default(),
            GlobalZIndex(1100),
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
        ))
        .with_children(|r| {
            // Opaque : le monde ne transparaît pas sous les réglages.
            r.spawn(cartouche(Node { width: px(1060), ..default() })).insert(BackgroundColor(ENCRE)).with_children(
                |c| {
                    c.spawn((
                        Node {
                            width: percent(100),
                            border: UiRect::all(px(1)),
                            padding: UiRect::all(px(16)),
                            flex_direction: FlexDirection::Column,
                            row_gap: px(12),
                            ..default()
                        },
                        BorderColor::all(TRAIT),
                    ))
                    .with_children(|i| {
                        i.spawn((TitreMenu, titre("Options", 32.0)));
                        i.spawn((
                            ContenuMenu,
                            Node { flex_direction: FlexDirection::Column, row_gap: px(8), ..default() },
                        ));
                        i.spawn((MessageMenu, texte("", 18.0, AMI)));
                        i.spawn((
                            BoutonsMenu,
                            Node { column_gap: px(10), align_items: AlignItems::Center, ..default() },
                        ));
                    });
                },
            );
        });
}

/// Message et titre du menu.
type TexteMenu = Or<(With<MessageMenu>, With<TitreMenu>)>;

/// Montre ou cache le menu, et refait son contenu quand l'état ou les réglages changent.
fn dessiner(
    mut commands: Commands,
    menu: Res<Menu>,
    (touches, graphismes, credits): (Res<Touches>, Res<Graphismes>, Res<Credits>),
    mut racine: Query<&mut Node, With<RacineMenu>>,
    (contenu, boutons): (Query<Entity, With<ContenuMenu>>, Query<Entity, With<BoutonsMenu>>),
    mut textes: Query<(&mut Text, Has<TitreMenu>), TexteMenu>,
    serveur: Res<ServeurRes>,
) {
    if !(menu.is_changed() || touches.is_changed() || graphismes.is_changed() || credits.is_changed()) {
        return;
    }
    if let Ok(mut n) = racine.single_mut() {
        let voulu = if menu.ouvert { Display::Flex } else { Display::None };
        if n.display != voulu {
            n.display = voulu;
        }
    }
    let credits_seuls = menu.onglet == Onglet::Credits;
    for (mut t, titre) in &mut textes {
        let voulu = match (titre, credits_seuls) {
            (true, true) => "CRÉDITS",
            (true, false) => "OPTIONS",
            (false, _) => menu.message.as_str(),
        };
        if t.0 != voulu {
            t.0 = voulu.to_owned();
        }
    }
    if !menu.ouvert {
        return;
    }
    // Boutons du bas : selon qu'on est en partie, au menu principal, ou dans les crédits.
    if let Ok(b) = boutons.single() {
        commands.entity(b).despawn_children();
        commands.entity(b).with_children(|b| {
            if !credits_seuls {
                b.spawn(bouton(Clic::ParDefaut, "Par défaut".to_owned(), 0.0, false));
            }
            b.spawn(bouton(Clic::Fermer, "Fermer (Échap)".to_owned(), 0.0, false));
            b.spawn(Node { flex_grow: 1.0, ..default() });
            if serveur.au_menu() {
                if !credits_seuls {
                    b.spawn(bouton(Clic::ViderCache, "Vider le cache".to_owned(), 0.0, false));
                }
            } else {
                b.spawn(bouton(Clic::QuitterVersMenu, "Quitter vers le menu".to_owned(), 0.0, false));
                b.spawn(bouton(Clic::Quitter, "Quitter le jeu".to_owned(), 0.0, false));
            }
        });
    }
    let Ok(c) = contenu.single() else { return };
    commands.entity(c).despawn_children();
    commands.entity(c).with_children(|c| {
        // Onglets des options ; les crédits n'en ont pas (ils ne s'ouvrent que du menu principal).
        if !credits_seuls {
            c.spawn(Node { column_gap: px(8), ..default() }).with_children(|o| {
                for (onglet, nom) in [(Onglet::Graphismes, "Graphismes"), (Onglet::Touches, "Touches")] {
                    o.spawn(bouton(Clic::Onglet(onglet), nom.to_owned(), 160.0, menu.onglet == onglet));
                }
            });
        }
        match menu.onglet {
            Onglet::Graphismes => graphismes_(c, &graphismes),
            Onglet::Touches => touches_(c, &touches, menu.capture),
            Onglet::Credits => credits_(c, &credits, menu.page),
        }
    });
}

/// Demande `ATTRIBUTIONS.md` à la première ouverture de l'onglet Crédits.
fn charger_credits(
    menu: Res<Menu>,
    donnees: Res<crate::app::DonneesRes>,
    requetes: NonSend<Requetes<ReqCredits>>,
    mut credits: ResMut<Credits>,
) {
    if menu.ouvert
        && menu.onglet == Onglet::Credits
        && !credits.demande
        && let Some(p) = &donnees.0.publications
    {
        requetes.get_essentiel(ReqCredits, &p.url_assets(credits::CHEMIN));
        credits.demande = true;
    }
    for (_, r) in requetes.drain() {
        match r.map(|rep| credits::lire(&String::from_utf8_lossy(&rep.octets))) {
            Ok(o) if !o.is_empty() => credits.oeuvres = Some(o),
            r => {
                warn!("{} absent ou vide ({:?})", credits::CHEMIN, r.err());
                credits.echec = true;
            }
        }
    }
}

/// Onglet Crédits : le projet et ses données, puis les œuvres tierces, page par page.
fn credits_(c: &mut ChildSpawnerCommands, credits: &Credits, page: usize) {
    for l in credits::PROJET {
        c.spawn(texte(l, 18.0, PAPIER));
    }
    let Some(oeuvres) = &credits.oeuvres else {
        let attente = if credits.echec { "Liste indisponible." } else { "Chargement de la liste…" };
        c.spawn(texte(attente, 18.0, DOUX));
        return;
    };
    let pages = oeuvres.len().div_ceil(PAR_PAGE).max(1);
    let page = page.min(pages - 1);
    let colonnes = [470.0, 190.0, 340.0];
    let ligne = |c: &mut ChildSpawnerCommands, cases: [&str; 3], couleur: Color| {
        c.spawn(Node { column_gap: px(12), ..default() }).with_children(|l| {
            for (t, w) in cases.into_iter().zip(colonnes) {
                l.spawn((Node { width: px(w), ..default() }, children![texte(t, 17.0, couleur)]));
            }
        });
    };
    ligne(c, ["Titre", "Auteur", "Licence"], DOUX);
    for o in oeuvres.iter().skip(page * PAR_PAGE).take(PAR_PAGE) {
        ligne(c, [&o.titre, &o.auteur, &o.licence], PAPIER);
    }
    c.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|l| {
        l.spawn(bouton(Clic::Page(false), "‹".to_owned(), 36.0, false));
        l.spawn(texte(format!("page {} / {pages}", page + 1), 18.0, PAPIER));
        l.spawn(bouton(Clic::Page(true), "›".to_owned(), 36.0, false));
        l.spawn(texte(format!("{} titres", oeuvres.len()), 17.0, DOUX));
    });
}

/// Onglet Graphismes : un réglage par ligne, appliqué tout de suite.
fn graphismes_(c: &mut ChildSpawnerCommands, g: &Graphismes) {
    c.spawn(texte("Chaque réglage s'applique tout de suite et reste d'une partie à l'autre.", 18.0, DOUX));
    for r in Reglage::TOUS {
        c.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|l| {
            l.spawn((Node { width: px(300), ..default() }, children![texte(r.nom(), 19.0, PAPIER)]));
            l.spawn(bouton(Clic::Moins(r), "‹".to_owned(), 36.0, false));
            l.spawn((
                Node { width: px(130), justify_content: JustifyContent::Center, ..default() },
                children![texte(r.valeur(g), 19.0, PAPIER)],
            ));
            l.spawn(bouton(Clic::Plus(r), "›".to_owned(), 36.0, false));
            l.spawn(texte(r.note(g), 17.0, DOUX));
        });
    }
}

/// Onglet Touches : deux colonnes d'actions, deux cases chacune.
fn touches_(c: &mut ChildSpawnerCommands, t: &Touches, capture: Option<(Action, usize)>) {
    c.spawn(texte(
        "Clic sur une case, puis la touche voulue. Échap, Entrée, Maj, Alt et la souris ne se changent pas.",
        18.0,
        DOUX,
    ));
    let moitie = Action::TOUTES.len().div_ceil(2);
    c.spawn(Node { column_gap: px(28), ..default() }).with_children(|cols| {
        for colonne in Action::TOUTES.chunks(moitie) {
            cols.spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() }).with_children(
                |col| {
                    for &a in colonne {
                        col.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() })
                            .with_children(|l| {
                                l.spawn((
                                    Node { width: px(250), ..default() },
                                    children![texte(a.nom(), 18.0, PAPIER)],
                                ));
                                for (case, k) in t.de(a).into_iter().enumerate().take(PAR_ACTION) {
                                    let attendue = capture == Some((a, case));
                                    let libelle = match (attendue, k) {
                                        (true, _) => "…".to_owned(),
                                        (false, Some(k)) => t.etiquette(k),
                                        (false, None) => "—".to_owned(),
                                    };
                                    l.spawn(bouton(Clic::Case(a, case), libelle, 112.0, attendue));
                                }
                            });
                    }
                },
            );
        }
    });
}

/// Les touches montrées dans l'interface (ordres, affichages) suivent les réglages.
fn etiquettes(touches: Res<Touches>, mut textes: Query<(&EtiquetteAction, &mut Text)>) {
    if !touches.is_changed() {
        return;
    }
    for (e, mut t) in &mut textes {
        let voulu = touches.texte(e.0);
        if t.0 != voulu {
            t.0 = voulu;
        }
    }
}
