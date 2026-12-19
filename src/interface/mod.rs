//! Interface du jeu (Bevy UI) : bandeau du haut (heure, météo, serveur),
//! barre des affichages en bas (Commandement F1, Construction F2, Logistique
//! F3, Dissuasion F5 ; à droite, le journal des alertes F4 et les filtres
//! d'affichage F6), panneaux de l'affichage courant, confirmation des ordres,
//! retours dans le monde ([`monde`]). La logique pure est dans
//! [`crate::commandement`].

pub mod acces;
pub mod alertes;
pub(crate) mod chargement;
pub mod charte;
mod construction;
pub(crate) mod dissuasion;
mod logistique;
pub mod menu;
mod monde;
pub mod options;
pub mod patrouille;

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::ui::RelativeCursorPosition;

use beta1_common::protocol::{Consigne, TICKS_PER_SECOND};

use crate::app::{SelectionRes, StateRes, VueRes, jeu_ouvert};
use crate::commandement::{self, Carte, Etat, Ordre, OrdreEnCours, Symbole};
use crate::options::{Action, Touches};
use crate::reseau::Connection;
use crate::state::{ConnectionStatus, ordre};
use charte::*;

/// Hauteur de la barre des affichages (px).
pub const BARRE: f32 = 52.0;
/// Hauteur du bandeau du haut (px).
pub const BANDEAU: f32 = 36.0;

/// Affichage courant : ce que les panneaux montrent et ce que font les clics.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Affichage {
    #[default]
    Commandement,
    Construction,
    Logistique,
    /// Dissuasion (G-05, H-04) : le CTM, les missiles des SNLE, leurs tirs.
    Dissuasion,
}

impl Affichage {
    const TOUS: [(Affichage, &'static str, &'static str, Action); 4] = [
        (Affichage::Commandement, "Commandement", "F1", Action::Commandement),
        (Affichage::Construction, "Construction", "F2", Action::Construction),
        (Affichage::Logistique, "Logistique", "F3", Action::Logistique),
        (Affichage::Dissuasion, "Dissuasion", "F5", Action::Dissuasion),
    ];
}

/// Bouton de la barre des affichages : son nom et sa touche ; un onglet, ou une bascule à droite
/// (journal des alertes, filtres d'affichage).
pub(crate) fn bouton_barre(nom: &str, action: Action, touche: &str) -> impl Bundle {
    (
        RelativeCursorPosition::default(),
        Node {
            height: px(42),
            padding: UiRect::new(px(14), px(16), px(0), px(0)),
            column_gap: px(10),
            align_items: AlignItems::Center,
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![titre(nom, 24.0), options::touche_action(action, touche)],
    )
}

/// L'allure d'un bouton de la barre, actif (onglet courant, panneau ouvert) ou non.
fn allure(actif: bool, n: &mut Node, f: &mut BackgroundColor, b: &mut BorderColor) {
    n.height = px(if actif { 48 } else { 42 });
    f.0 = if actif { ACTIF } else { CADRE };
    *b = BorderColor::all(if actif { PAPIER } else { TRAIT });
}

/// Unités que la caméra suit (clic sur une carte de la sélection) ; un geste du
/// joueur (clavier, glisser) ou Échap l'arrête.
#[derive(Resource, Default)]
pub struct Suivi(pub Option<Vec<u32>>);

/// Hauteur du point visé au-dessus du sol (m) : celle des modèles suivis
/// (hauteur de vol d'un aéronef, milieu d'une unité au sol), 0 sans suivi.
#[derive(Resource, Default)]
pub struct HauteurVisee(pub f32);

/// Milieu d'un modèle au sol (m) : soldat, véhicule.
const MILIEU_AU_SOL: f32 = 1.2;

/// Le curseur est sur un panneau : les clics ne vont pas au monde.
#[derive(Resource, Default)]
pub struct SourisSurInterface(pub bool);

/// Nœud qui arrête les clics (avec `RelativeCursorPosition`).
#[derive(Component)]
pub struct Bloque;

/// Confirmation d'un ordre, en haut de l'écran, quelques secondes.
#[derive(Resource, Default)]
pub struct Toast {
    texte: String,
    jusqu_a: f32,
    nouveau: bool,
}

impl Toast {
    pub fn montrer(&mut self, texte: String) {
        self.texte = texte;
        self.nouveau = true;
    }
}

/// Symboles APP-6 en images, par type.
#[derive(Resource, Default)]
pub struct Symboles(pub BTreeMap<Symbole, Handle<Image>>);

#[derive(Component)]
struct Horloge;
#[derive(Component)]
struct MeteoTexte;
/// Prochaine pleine ou basse mer (annuaire des marées, A-11).
#[derive(Component)]
struct MareeTexte;
#[derive(Component)]
struct EtatServeur;
#[derive(Component)]
struct Onglet(Affichage);
#[derive(Component)]
struct PanneauDe(Affichage);
/// Bandeau du haut : une rangée, deux quand ses textes n'y tiennent pas (police, échelle).
#[derive(Component)]
struct Bandeau;
/// Rangé sous le bandeau (colonnes du haut à droite, confirmation des ordres) : suit sa hauteur.
#[derive(Component)]
pub(super) struct SousBandeau;
/// Monte du bas de l'écran hors des panneaux d'un affichage (la minicarte) : les listes de la
/// colonne des alertes s'arrêtent au-dessus.
#[derive(Component)]
pub struct Encombre;
#[derive(Component)]
struct PanneauSelection;
#[derive(Component)]
struct ContenuSelection;
#[derive(Component)]
struct PanneauOrdres;
#[derive(Component)]
struct BoutonOrdre(Ordre);
#[derive(Component)]
struct TexteOrdre(Ordre);
#[derive(Component)]
struct Bulle;
#[derive(Component)]
struct ToastNode;
#[derive(Component)]
struct ToastTexte;
#[derive(Component)]
struct Aide;
#[derive(Component)]
struct CarteSel(Vec<u32>);

/// Interface : celle du jeu (`jeu`), ou rien que le curseur sur les panneaux pour l'éditeur,
/// qui a la sienne ([`InterfaceExterne`]).
pub struct InterfacePlugin {
    pub jeu: bool,
}

/// Interface de l'éditeur de scénario, qu'il met à jour à chaque image.
#[derive(Resource, Default)]
pub struct InterfaceExterne {
    /// Le curseur y est : compté dans [`SourisSurInterface`] (ni clic ni glisser au monde).
    pub souris: bool,
    /// Elle prend le clavier (champ de saisie) : ni déplacement de la caméra ni touches 1 à 6.
    pub clavier: bool,
}

impl Plugin for InterfacePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Affichage>()
            .init_resource::<SourisSurInterface>()
            .init_resource::<InterfaceExterne>()
            .init_resource::<Toast>()
            .init_resource::<Suivi>()
            .init_resource::<HauteurVisee>()
            .init_resource::<patrouille::Patrouillage>()
            .init_resource::<alertes::Journal>()
            .init_resource::<alertes::Place>()
            .init_resource::<Symboles>();
        if !self.jeu {
            app.add_systems(Update, souris_sur_interface);
            return;
        }
        app.init_resource::<dissuasion::Ciblage>().add_systems(
            Update,
            (
                // Après le clic ordinaire, qui ignore un clic de ciblage : la saisie le consomme.
                (dissuasion::cliquer, dissuasion::cibler)
                    .chain()
                    .after(crate::app::souris_unites)
                    .run_if(options::menu_ferme),
                dissuasion::panneaux.after(selection),
                dissuasion::dessiner,
            )
                .run_if(jeu_ouvert),
        );
        app.add_systems(Startup, (symboles, poser)).add_systems(
            Update,
            (
                souris_sur_interface,
                changer_affichage.run_if(jeu_ouvert).run_if(options::menu_ferme),
                (crate::calques::basculer.run_if(jeu_ouvert).run_if(options::menu_ferme), onglets, bascules),
                bandeau,
                selection,
                (choisir_carte, fiche_cliquee).chain().run_if(jeu_ouvert).run_if(options::menu_ferme),
                ordres.run_if(jeu_ouvert).run_if(options::menu_ferme),
                patrouille::poser.run_if(jeu_ouvert).run_if(options::menu_ferme),
                construction::choisir.run_if(jeu_ouvert).run_if(options::menu_ferme),
                construction::fiche,
                construction::etiquette,
                construction::liste_chantiers,
                logistique::liste.run_if(jeu_ouvert).run_if(options::menu_ferme),
                chargement::choisir.run_if(jeu_ouvert).run_if(options::menu_ferme),
                (
                    sous_bandeau,
                    alertes::ranger.run_if(jeu_ouvert),
                    alertes::liste.run_if(jeu_ouvert).run_if(options::menu_ferme),
                    alertes::journal.run_if(jeu_ouvert),
                )
                    .chain(),
                logistique::dessiner,
                toast,
                monde::dessiner,
                monde::apercu_patrouille,
                essai,
            )
                .chain(),
        );
    }
}

/// Ordre Décontaminer : attend un clic au centre de la zone.
pub(crate) fn decontaminer(sel: &mut SelectionRes, toast: &mut Toast) {
    sel.abandonner();
    sel.decontaminer = true;
    toast.montrer("Décontaminer : clic au centre de la zone (Échap : annuler)".to_owned());
}

/// Nom d'une consigne, dans la confirmation d'un ordre.
fn nom_consigne(c: &Consigne) -> &'static str {
    match c {
        Consigne::Tenir => "Tenir",
        Consigne::Rejoindre { .. } => "Rejoindre",
        Consigne::Embarquer { .. } => "Embarquer",
        Consigne::Debarquer => "Débarquer",
        Consigne::Entrer { .. } => "Entrer",
        Consigne::Patrouiller(_) => "Patrouiller",
        Consigne::Frapper { .. } => "Frapper",
        Consigne::Construire { .. } => "Construire",
        Consigne::Batir { .. } => "Bâtir",
        Consigne::Charger { navette: false, .. } => "Charger",
        Consigne::Charger { navette: true, .. } => "Navette",
        Consigne::Ravitailler { .. } => "Ravitailler",
        Consigne::Approvisionner { .. } => "Approvisionner",
        Consigne::Decontaminer { .. } => "Décontaminer",
        Consigne::Incinerer { .. } => "Incinérer",
        Consigne::MissionDeFeu { .. } => "Mission de feu",
        Consigne::Larguer { .. } => "Larguer",
        Consigne::Detacher => "Détacher",
        Consigne::Rattacher { .. } => "Rattacher",
        Consigne::Transborder { .. } => "Navette",
        Consigne::NavetteLargage { .. } => "Navette de largage",
        Consigne::Armer { .. } => "Armement",
    }
}

/// Formation dont la sélection est exactement l'ensemble des unités (D-01), et son nom.
pub(crate) fn formation_choisie(s: &crate::state::ClientState, sel: &SelectionRes) -> Option<(u32, String)> {
    let f = s.organigramme.choisie(&sel.selection.0)?;
    let textes = sel.textes.clone().unwrap_or_default();
    Some((f, s.organigramme.nom(f, s.catalogue.as_ref(), &textes)))
}

/// Envoie des ordres et confirme le premier en haut de l'écran. Si la sélection est toute
/// une formation (`formation`) et que les ordres n'ont qu'une consigne pour tous, un seul
/// ordre part, à la formation : son chef le décompose sur le serveur (D-01).
pub fn envoyer(
    connection: &Connection,
    ordres: Vec<(Vec<u32>, Consigne)>,
    formation: Option<(u32, String)>,
    toast: &mut Toast,
) {
    let ordres: Vec<_> = ordres.into_iter().filter(|(n, _)| !n.is_empty()).collect();
    if let (Some((f, nom_f)), Some((_, c0))) = (formation, ordres.first())
        && ordres.iter().all(|(_, c)| c == c0)
    {
        if connection.send(&crate::state::ordre_formation(f, c0.clone())) {
            crate::sons::ORDRES_ENVOYES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            toast.montrer(format!("Ordre : {} — {nom_f}", nom_consigne(c0)));
        } else {
            warn!("ordre non envoyé");
        }
        return;
    }
    let mut premier = None;
    for (numeros, consigne) in ordres {
        let n = numeros.len();
        let nom = nom_consigne(&consigne);
        match ordre(numeros, consigne) {
            Some(m) if connection.send(&m) => {
                premier.get_or_insert((nom, n));
            }
            _ => warn!("ordre non envoyé"),
        }
    }
    if let Some((nom, n)) = premier {
        crate::sons::ORDRES_ENVOYES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let unites = if n > 1 { format!("{n} unités") } else { "1 unité".to_owned() };
        toast.montrer(format!("Ordre : {nom} — {unites}"));
    }
}

fn symboles(mut images: ResMut<Assets<Image>>, mut s: ResMut<Symboles>) {
    for sym in [
        Symbole::Infanterie,
        Symbole::Chef,
        Symbole::Mitrailleur,
        Symbole::Chenilles,
        Symbole::Roues,
        Symbole::Helicoptere,
        Symbole::Avion,
        Symbole::Drone,
        Symbole::Munition,
        Symbole::Navire,
    ] {
        let (l, h) = (40, 28);
        let mut img = Image::new(
            Extent3d { width: l, height: h, depth_or_array_layers: 1 },
            TextureDimension::D2,
            commandement::pixels(sym, l, h),
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        img.sampler = ImageSampler::nearest();
        s.0.insert(sym, images.add(img));
    }
}

/// Panneau en cartouche, posé en absolu, qui arrête les clics.
fn panneau(commands: &mut Commands, node: Node, extra: impl Bundle) -> Entity {
    commands.spawn((cartouche(node), Bloque, RelativeCursorPosition::default(), extra)).id()
}

fn poser(mut commands: Commands) {
    // Bandeau du haut : ce qui n'y tient pas passe à la rangée suivante, à droite.
    commands
        .spawn((
            Bandeau,
            Node {
                position_type: PositionType::Absolute,
                top: px(0),
                left: px(0),
                right: px(0),
                min_height: px(BANDEAU),
                padding: UiRect::axes(px(14), px(2)),
                column_gap: px(24),
                row_gap: px(2),
                flex_wrap: FlexWrap::Wrap,
                justify_content: JustifyContent::FlexEnd,
                align_items: AlignItems::Center,
                align_content: AlignContent::Center,
                border: UiRect::bottom(px(1)),
                ..default()
            },
            BackgroundColor(PANNEAU),
            BorderColor::all(TRAIT),
            Bloque,
            RelativeCursorPosition::default(),
        ))
        .with_children(|b| {
            // L'heure et la marée ne se coupent pas ; la météo et l'état du serveur, si.
            let entier = || Node { flex_shrink: 0.0, ..default() };
            b.spawn((Horloge, texte("", 20.0, PAPIER), entier()));
            b.spawn((MareeTexte, texte("", 20.0, PAPIER), entier()));
            b.spawn((MeteoTexte, texte("", 20.0, DOUX)));
            b.spawn(Node { flex_grow: 1.0, ..default() });
            // Totaux de la partie (D-04) : éliminés, incinérés, restants.
            b.spawn((crate::controle::BilanTexte, texte("", 20.0, PAPIER), entier()));
            b.spawn((EtatServeur, texte("", 20.0, DOUX)));
            b.spawn(options::bouton_options());
        });

    // Barre des affichages.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: px(0),
                left: px(0),
                right: px(0),
                height: px(BARRE),
                padding: UiRect::axes(px(16), px(0)),
                column_gap: px(6),
                align_items: AlignItems::FlexEnd,
                border: UiRect::top(px(1)),
                ..default()
            },
            BackgroundColor(PANNEAU),
            BorderColor::all(TRAIT),
            Bloque,
            RelativeCursorPosition::default(),
        ))
        .with_children(|b| {
            for (a, nom, t, action) in Affichage::TOUS {
                b.spawn((Onglet(a), bouton_barre(nom, action, t)));
            }
            // À droite : le journal des alertes et les filtres d'affichage, qui s'ouvrent par-dessus.
            b.spawn(Node { flex_grow: 1.0, ..default() });
            b.spawn((alertes::BoutonJournal, bouton_barre("Journal", Action::JournalAlertes, "F4")));
            b.spawn((crate::calques::BoutonFiltres, bouton_barre("Filtres", Action::Filtres, "F6")));
        });

    // Commandement : sélection et ordres.
    let sel = panneau(
        &mut commands,
        Node {
            position_type: PositionType::Absolute,
            left: px(16),
            bottom: px(BARRE + 12.0),
            width: px(600),
            ..default()
        },
        (PanneauSelection, PanneauDe(Affichage::Commandement)),
    );
    commands.entity(sel).with_children(|p| {
        p.spawn((ContenuSelection, interieur(UiRect::all(px(10)), FlexDirection::Column, 8.0)));
    });
    let ord = panneau(
        &mut commands,
        Node {
            position_type: PositionType::Absolute,
            left: px(628),
            bottom: px(BARRE + 12.0),
            width: px(LARGEUR_ORDRES),
            ..default()
        },
        (PanneauOrdres, PanneauDe(Affichage::Commandement)),
    );
    commands.entity(ord).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 8.0)).with_children(|i| {
            i.spawn(titre("Ordres", 22.0));
            i.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(8), ..default() }).with_children(
                |g| {
                    for o in Ordre::TOUS {
                        g.spawn((
                            BoutonOrdre(o),
                            RelativeCursorPosition::default(),
                            Node {
                                width: px(LARGEUR_ORDRE),
                                height: px(60),
                                border: UiRect::all(px(1)),
                                flex_direction: FlexDirection::Column,
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            BackgroundColor(CADRE),
                            BorderColor::all(TRAIT),
                        ))
                        .with_children(|b| {
                            b.spawn(Node {
                                position_type: PositionType::Absolute,
                                top: px(3),
                                left: px(3),
                                ..default()
                            })
                            .with_children(|k| match options::action_ordre(o) {
                                Some(a) => {
                                    k.spawn(options::touche_action(a, o.touche()));
                                }
                                None => {
                                    k.spawn(touche(o.touche()));
                                }
                            });
                            b.spawn(Node {
                                position_type: PositionType::Absolute,
                                top: px(3),
                                right: px(3),
                                ..default()
                            })
                            .with_child(crate::icones::noeud("ordres", o.icone(), 22.0));
                            b.spawn((
                                Node { margin: UiRect::top(px(14)), ..default() },
                                children![(TexteOrdre(o), texte(o.nom(), 19.0, PAPIER))],
                            ));
                        });
                    }
                },
            );
        });
    });
    commands.spawn((
        Bulle,
        Node {
            position_type: PositionType::Absolute,
            left: px(628),
            bottom: px(BARRE + 12.0 + 190.0),
            width: px(LARGEUR_ORDRES),
            padding: UiRect::axes(px(10), px(6)),
            border: UiRect::all(px(1)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(ENCRE),
        BorderColor::all(TOUCHE),
        GlobalZIndex(10),
        children![texte("", 18.0, DOUX)],
    ));
    commands.spawn((
        Aide,
        PanneauDe(Affichage::Commandement),
        Node { position_type: PositionType::Absolute, left: px(16), bottom: px(BARRE + 12.0), ..default() },
        children![texte("Clic : choisir une unité · Maj + glisser : plusieurs · clic droit : y aller", 18.0, DOUX)],
    ));

    construction::poser(&mut commands);
    logistique::poser(&mut commands);
    chargement::poser(&mut commands);
    dissuasion::poser(&mut commands);
    alertes::poser(&mut commands);

    // Confirmation des ordres.
    commands
        .spawn((
            ToastNode,
            SousBandeau,
            Node {
                position_type: PositionType::Absolute,
                top: px(BANDEAU + 12.0),
                width: percent(100),
                justify_content: JustifyContent::Center,
                display: Display::None,
                ..default()
            },
        ))
        .with_children(|t| {
            t.spawn((
                Node { padding: UiRect::axes(px(16), px(6)), border: UiRect::all(px(2)), ..default() },
                BackgroundColor(PANNEAU),
                BorderColor::all(AMI),
                children![(ToastTexte, texte("", 20.0, PAPIER))],
            ));
        });
}

/// Range sous le bandeau ce qui doit l'être, à sa hauteur mesurée (image d'avant) : une
/// rangée, ou deux quand la police ou l'échelle de l'interface élargit ses textes.
fn sous_bandeau(bandeau: Query<&ComputedNode, With<Bandeau>>, mut sous: Query<&mut Node, With<SousBandeau>>) {
    let Ok(b) = bandeau.single() else { return };
    let haut = ((b.size().y * b.inverse_scale_factor()).max(BANDEAU) * 2.0).round() / 2.0;
    let top = px(haut + 12.0);
    for mut n in &mut sous {
        if n.top != top {
            n.top = top;
        }
    }
}

fn souris_sur_interface(
    mut s: ResMut<SourisSurInterface>,
    noeuds: Query<(&RelativeCursorPosition, &InheritedVisibility, &Node), With<Bloque>>,
    externe: Res<InterfaceExterne>,
) {
    let sur = externe.souris || noeuds.iter().any(|(r, v, n)| r.cursor_over() && v.get() && n.display != Display::None);
    if s.0 != sur {
        s.0 = sur;
    }
}

/// F1, F2, F3 ou clic sur un onglet.
fn changer_affichage(
    clavier: Res<ButtonInput<KeyCode>>,
    touches: Res<Touches>,
    souris: Res<ButtonInput<MouseButton>>,
    onglets: Query<(&Onglet, &RelativeCursorPosition)>,
    mut a: ResMut<Affichage>,
) {
    let mut voulu = Affichage::TOUS.iter().find(|t| touches.juste(t.3, &clavier)).map(|t| t.0);
    if souris.just_pressed(MouseButton::Left) {
        voulu = voulu.or(onglets.iter().find(|(_, r)| r.cursor_over()).map(|(o, _)| o.0));
    }
    if let Some(v) = voulu
        && *a != v
    {
        *a = v;
    }
}

/// Allure des bascules de la barre : journal des alertes, filtres d'affichage, ouverts ou non.
#[allow(clippy::type_complexity)]
fn bascules(
    journal: Res<alertes::Journal>,
    filtres: Res<crate::calques::Filtres>,
    mut boutons: Query<
        (Has<alertes::BoutonJournal>, &mut Node, &mut BackgroundColor, &mut BorderColor),
        Or<(With<alertes::BoutonJournal>, With<crate::calques::BoutonFiltres>)>,
    >,
) {
    if !journal.is_changed() && !filtres.is_changed() {
        return;
    }
    for (j, mut n, mut f, mut b) in &mut boutons {
        allure(if j { journal.ouvert } else { filtres.0 }, &mut n, &mut f, &mut b);
    }
}

fn onglets(
    a: Res<Affichage>,
    mut onglets: Query<(&Onglet, &mut Node, &mut BackgroundColor, &mut BorderColor)>,
    mut panneaux: Query<(&PanneauDe, &mut Visibility)>,
) {
    if !a.is_changed() {
        return;
    }
    for (o, mut n, mut f, mut b) in &mut onglets {
        allure(o.0 == *a, &mut n, &mut f, &mut b);
    }
    for (p, mut v) in &mut panneaux {
        let voulu = if p.0 == *a { Visibility::Inherited } else { Visibility::Hidden };
        if *v != voulu {
            *v = voulu;
        }
    }
}

/// Ticks par seconde du serveur : mesurés sur une fenêtre de 2 s.
#[derive(Default)]
struct Cadence {
    debut: Option<(f32, u64)>,
    valeur: Option<f32>,
}

/// Prochaine marée affichée : (minute de jeu, tile visée) du calcul, et son résultat.
#[derive(Default)]
struct Annuaire(Option<(i64, beta1_common::geo::TileId)>, Option<(i64, f64, bool)>);

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn bandeau(
    state: Res<StateRes>,
    vue: Res<VueRes>,
    terrain: Res<crate::terrain::Terrain>,
    mut annuaire: Local<Annuaire>,
    donnees: Res<crate::app::DonneesRes>,
    temps: Res<Time>,
    mut cadence: Local<Cadence>,
    mut horloge: Query<&mut Text, (With<Horloge>, Without<MeteoTexte>, Without<EtatServeur>, Without<MareeTexte>)>,
    mut meteo: Query<&mut Text, (With<MeteoTexte>, Without<Horloge>, Without<EtatServeur>, Without<MareeTexte>)>,
    mut maree: Query<&mut Text, (With<MareeTexte>, Without<Horloge>, Without<MeteoTexte>, Without<EtatServeur>)>,
    mut serveur: Query<
        (&mut Text, &mut TextColor),
        (With<EtatServeur>, Without<Horloge>, Without<MeteoTexte>, Without<MareeTexte>),
    >,
) {
    let s = &state.0;
    let maintenant = temps.elapsed_secs();
    if let Some(t) = s.tick {
        match cadence.debut {
            Some((t0, k0)) if maintenant - t0 >= 2.0 => {
                cadence.valeur = Some((t.saturating_sub(k0)) as f32 / (maintenant - t0));
                cadence.debut = Some((maintenant, t));
            }
            None => cadence.debut = Some((maintenant, t)),
            _ => {}
        }
    }
    let zone = vue.0.as_ref().map_or(0, |v| v.zone());
    let heure = |ms: i64| crate::ciel::heure_locale(zone, ms).replace(" h ", ":");
    // Annuaire des marées (A-11) : la prochaine pleine ou basse mer de la tile visée, recalculée
    // chaque minute de jeu ; sans résultat (marées pas encore lues, tile au large), à chaque image.
    let minute = s.heure(0.0).map(|ms| ms.div_euclid(60_000));
    if let (Some(m), Some(v)) = (minute, &vue.0)
        && (annuaire.0 != Some((m, v.centre.tile)) || annuaire.1.is_none())
    {
        *annuaire =
            Annuaire(Some((m, v.centre.tile)), crate::terrain::prochaine_maree(&terrain, v.centre.tile, m * 60_000));
    }
    let h = s.heure(0.0).map(|ms| format!("{}  {}", heure(ms), crate::ciel::date_locale(zone, ms)));
    let m = match annuaire.1 {
        Some((quand, _, true)) => format!("pleine mer à {}", heure(quand)),
        Some((quand, _, false)) => format!("basse mer à {}", heure(quand)),
        None => String::new(),
    };
    let maj = |t: &mut Text, v: String| {
        if t.0 != v {
            t.0 = v;
        }
    };
    for mut t in &mut horloge {
        maj(&mut t, h.clone().unwrap_or_default());
    }
    for mut t in &mut maree {
        maj(&mut t, m.clone());
    }
    for mut t in &mut meteo {
        maj(&mut t, if s.horloge.is_some() { crate::ciel::resume(&s.meteo) } else { String::new() });
    }
    let reprise = crate::reseau::reprise_dans().ceil() as u32;
    let (texte, couleur) = match s.status {
        ConnectionStatus::Connected => {
            let mut v = match cadence.valeur {
                // Essai local accéléré (`--vitesse`) : jusqu'à deux fois la cadence attendue.
                Some(c) => format!("■ {:.1} ticks/s", c.min(TICKS_PER_SECOND as f32 * 2.0 * s.vitesse.max(1.0)))
                    .replace('.', ","),
                None => "■ connecté".to_owned(),
            };
            if let Some(j) = s.joueurs {
                v.push_str(&format!(" · {j} joueur{}", if j > 1 { "s" } else { "" }));
            }
            // Le serveur ne suit plus : le temps ralentit pour tous (A-02).
            let ralenti = s.cadence < beta1_common::protocol::CADENCE_PLEINE;
            if ralenti {
                v.push_str(&format!(" · temps ralenti à {} %", s.cadence));
            }
            if reprise > 0 {
                v.push_str(&format!(" · données saturées, reprise dans {reprise} s"));
            }
            if let Some(e) = &donnees.0.erreur {
                v.push_str(&format!(" · {e}"));
            }
            (v, if ralenti { KO } else { DOUX })
        }
        ConnectionStatus::Connecting => ("Connexion au serveur…".to_owned(), DOUX),
        _ => (s.status_line(), KO),
    };
    for (mut t, mut c) in &mut serveur {
        maj(&mut t, texte.clone());
        if c.0 != couleur {
            c.0 = couleur;
        }
    }
}

/// Modèle du panneau de sélection : reconstruit quand il change.
#[derive(Default, PartialEq)]
struct ModeleSelection {
    cartes: Vec<Carte>,
    /// Santé des personnes choisies.
    sante: Option<commandement::ResumeSante>,
    /// Nom de l'ordre en cours ; son détail (distance, durée) change en marche
    /// et se met à jour en place, sans reconstruire le panneau.
    ordre: Option<&'static str>,
    /// Nom de la formation choisie, si la sélection en est une (D-01).
    formation: Option<String>,
    /// Formations à bord des navires choisis (G-06).
    a_bord: Option<String>,
    /// Fiche du bâtiment ouvert, ou du seul véhicule ou aéronef choisi : qui est dedans.
    fiche: Option<commandement::Fiche>,
}

/// Lignes au plus de la fiche d'un contenant.
const FICHE_LIGNES: usize = 12;

/// Bouton de la fiche d'un contenant : ce que fait un clic.
#[derive(Component, Clone)]
enum BoutonFiche {
    /// Envoie ces ordres ; le nom de l'action pour la confirmation.
    Ordres(Vec<(Vec<u32>, Consigne)>, &'static str),
    /// Choisit cette unité (occupant d'un bâtiment : elle est dans le monde, à sa porte).
    Choisir(u32),
}

/// Largeur d'un bouton d'ordre (px) : le plus long nom (« Approvisionner ») y tient, en
/// OpenDyslexic aussi.
const LARGEUR_ORDRE: f32 = 148.0;
/// Largeur du panneau des ordres (px) : quatre boutons, leurs écarts, ses marges et ses filets.
const LARGEUR_ORDRES: f32 = 4.0 * LARGEUR_ORDRE + 3.0 * 8.0 + 32.0;

/// Formations à bord d'un navire nommées dans le panneau ; les autres sont comptées.
const FORMATIONS_A_BORD: usize = 8;

/// Détail de l'ordre en cours (distance, durée).
#[derive(Component)]
struct OrdreDetail;

/// Nom et détail de l'ordre en cours.
fn ordre_texte(o: &OrdreEnCours) -> (&'static str, String) {
    match o {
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
            ("Rejoindre", commandement::trajet(*distance, *secondes, route))
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn selection(
    mut commands: Commands,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    symboles: Res<Symboles>,
    mut avant: Local<ModeleSelection>,
    contenu: Query<Entity, With<ContenuSelection>>,
    mut panneaux: Query<(&mut Node, Has<PanneauOrdres>), Or<(With<PanneauSelection>, With<PanneauOrdres>)>>,
    mut aide: Query<&mut Node, (With<Aide>, Without<PanneauSelection>, Without<PanneauOrdres>)>,
    mut detail: Query<&mut Text, With<OrdreDetail>>,
) {
    if !state.is_changed() && !sel.is_changed() {
        return;
    }
    let s = &state.0;
    let textes = sel.textes.clone().unwrap_or_default();
    let c = s.catalogue.as_ref();
    let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
    let ordre = commandement::ordre_en_cours(&sel.selection, &unites, &aeronefs, c, &s.itineraires)
        .or_else(|| {
            let navires = sel.connues.navires(&s.navires);
            commandement::ordre_des_navires(&sel.selection, &navires, c, &s.itineraires)
        })
        .map(|o| ordre_texte(&o));
    let m = ModeleSelection {
        cartes: {
            let mut k = commandement::cartes(&sel.selection, &unites, &aeronefs, c, &textes);
            for carte in &mut k {
                carte.cargaison = commandement::cargaison(&carte.numeros, &s.cargaisons, c, &textes);
                carte.abri = commandement::abri(&carte.numeros, &s.batiments);
            }
            let navires = sel.connues.navires(&s.navires);
            let mut flotte = commandement::cartes_navires(&sel.selection, &navires, c, &textes, &s.noms_navires);
            for carte in &mut flotte {
                let soute = commandement::soute_aviation(&carte.numeros, &s.soutes, c, &textes);
                if !soute.is_empty() {
                    carte.cargaison.get_or_insert_default().extend(soute);
                }
            }
            k.extend(flotte);
            // Choisies de loin, sur la carte ou le globe.
            let proches = unites
                .iter()
                .map(|u| u.numero)
                .chain(aeronefs.iter().map(|a| a.numero))
                .chain(navires.iter().map(|n| n.numero));
            let lointaines = crate::selection::lointaines(&sel.selection, proches, &s.positions);
            k.extend(commandement::cartes_lointaines(&lointaines, &s.positions, c, &textes));
            k.extend(commandement::cartes_munitions(&sel.selection, &s.munitions, c, &textes));
            k
        },
        sante: commandement::sante(&sel.selection, &unites),
        ordre: ordre.as_ref().map(|o| o.0),
        formation: formation_choisie(s, &sel).map(|(_, nom)| nom),
        a_bord: commandement::formations_a_bord(&sel.selection, &s.organigramme, c, &textes, FORMATIONS_A_BORD),
        fiche: match sel.batiment.filter(|_| sel.selection.0.is_empty()) {
            Some(b) => Some(commandement::fiche_batiment(b, &s.batiments, &s.unites, c, &textes)),
            None => commandement::fiche_vehicule(&sel.selection, &unites, &aeronefs, &s.passagers, c, &textes),
        },
    };
    let vide = m.cartes.is_empty() && m.fiche.is_none();
    for (mut n, ordres) in &mut panneaux {
        // Un bâtiment seul : pas d'ordres, rien n'est choisi.
        let d = if vide || ordres && m.cartes.is_empty() { Display::None } else { Display::Flex };
        if n.display != d {
            n.display = d;
        }
    }
    for mut n in &mut aide {
        let d = if vide { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
    // Même panneau : seul le détail de l'ordre change, en place.
    if *avant == m && !vide {
        if let Some((_, d)) = &ordre {
            for mut t in &mut detail {
                if t.0 != *d {
                    t.0.clone_from(d);
                }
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
    let total: usize = m.cartes.iter().map(|k| k.nombre).sum();
    let mordues: usize = m.cartes.iter().map(|k| k.mordues).sum();
    let principal = m.cartes.iter().max_by_key(|k| k.nombre).map(|k| k.symbole).unwrap_or(Symbole::Infanterie);
    commands.entity(racine).with_children(|p| {
        // Un bâtiment, rien de choisi : sa fiche seule.
        if m.cartes.is_empty() {
            if let Some(f) = &m.fiche {
                fiche(p, f, &s.unites);
            }
            return;
        }
        // En-tête.
        p.spawn(Node { column_gap: px(12), align_items: AlignItems::Center, ..default() }).with_children(|e| {
            if let Some(h) = symboles.0.get(&principal) {
                e.spawn((ImageNode::new(h.clone()), Node { width: px(40), height: px(28), ..default() }));
            }
            e.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|n| {
                n.spawn(titre("Sélection", 26.0));
                // La formation choisie (D-01) : un ordre lui sera donné, que son chef décompose.
                if let Some(f) = &m.formation {
                    n.spawn(texte(f.clone(), 19.0, AMI));
                }
                let mut sous = if total > 1 { format!("{total} unités") } else { "1 unité".to_owned() };
                if mordues > 0 {
                    sous.push_str(&format!(" · {mordues} mordue{}", if mordues > 1 { "s" } else { "" }));
                }
                n.spawn(texte(sous, 19.0, DOUX));
            });
            e.spawn(Node { flex_grow: 1.0, ..default() });
            e.spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(3), ..default() }).with_children(|a| {
                for (nom, p) in commandement::munitions(&m.cartes) {
                    jauge(a, &nom, p);
                }
            });
        });
        // Formations à bord des navires choisis (G-06) : ce qu'une navette en débarquera.
        if let Some(noms) = &m.a_bord {
            p.spawn(texte(format!("À bord : {noms}"), 17.0, PAPIER));
        }
        // Santé des personnes : jauges moyennes, états.
        if let Some(sante) = &m.sante {
            p.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: px(14), row_gap: px(3), ..default() }).with_children(
                |g| {
                    for &(nom, pourcent, haute_mauvaise) in &sante.jauges {
                        jauge_sante(g, nom, pourcent, haute_mauvaise);
                    }
                },
            );
            if !sante.etats.is_empty() {
                let t: Vec<String> = sante.etats.iter().map(|(nom, n)| format!("{n} {nom}")).collect();
                p.spawn(texte(t.join(" · "), 17.0, CUIVRE));
            }
        }
        // Ordre en cours.
        if let Some((nom, detail)) = ordre {
            p.spawn((
                Node {
                    padding: UiRect::axes(px(10), px(4)),
                    column_gap: px(10),
                    border: UiRect::left(px(3)),
                    ..default()
                },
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
        // Cartes.
        p.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(8), ..default() }).with_children(
            |g| {
                for k in &m.cartes {
                    let alerte = k.mordues > 0;
                    g.spawn((
                        CarteSel(k.numeros.clone()),
                        RelativeCursorPosition::default(),
                        Node {
                            width: px(184),
                            padding: UiRect::all(px(7)),
                            border: UiRect::all(px(1)),
                            flex_direction: FlexDirection::Column,
                            row_gap: px(3),
                            ..default()
                        },
                        BackgroundColor(CADRE),
                        BorderColor::all(if alerte { CUIVRE } else { TRAIT }),
                    ))
                    .with_children(|c| {
                        c.spawn(Node { column_gap: px(8), align_items: AlignItems::Center, ..default() })
                            .with_children(|l| {
                                if let Some(h) = symboles.0.get(&k.symbole) {
                                    l.spawn((
                                        ImageNode::new(h.clone()),
                                        Node { width: px(30), height: px(21), ..default() },
                                    ));
                                }
                                l.spawn((
                                    Node { flex_grow: 1.0, ..default() },
                                    children![texte(k.nom.clone(), 20.0, PAPIER)],
                                ));
                                if k.nombre > 1 {
                                    l.spawn(titre(&format!("×{}", k.nombre), 22.0));
                                }
                            });
                        let (etat, couleur) = match (&k.etat, k.mordues) {
                            (_, n) if n > 0 => (format!("{n} mordu{}", if n > 1 { "s" } else { "" }), CUIVRE),
                            _ if k.abri.is_some_and(|(_, z)| z > 0) => {
                                let (n, z) = k.abri.unwrap_or_default();
                                (
                                    format!(
                                        "Dans un bâtiment ({n}) · {z} zombie{} entré{0}",
                                        if z > 1 { "s" } else { "" }
                                    ),
                                    CUIVRE,
                                )
                            }
                            _ if k.abri.is_some() => {
                                (format!("Dans un bâtiment ({})", k.abri.unwrap_or_default().0), AMI)
                            }
                            (Etat::EnMarche, _) => ("En marche".to_owned(), AMI),
                            (Etat::Arret, _) => ("À l'arrêt".to_owned(), DOUX),
                            (Etat::Vol(p), _) => ((*p).to_owned(), AMI),
                            (Etat::Impact(t), _) => (format!("En vol · impact dans {t} s"), CUIVRE),
                        };
                        c.spawn(texte(etat, 18.0, couleur));
                        for (nom, p) in &k.armes {
                            jauge(c, nom, *p);
                        }
                        let mut detail = Vec::new();
                        if let Some(cb) = k.carburant {
                            detail.push(format!("carburant {cb} %"));
                        }
                        if let Some(pa) = k.passagers {
                            detail.push(format!("{pa} à bord"));
                        }
                        if !detail.is_empty() {
                            c.spawn(texte(detail.join(" · "), 17.0, DOUX));
                        }
                        // Cargaison en arbre : le véhicule, puis ses lots par ressource.
                        if let Some(lots) = &k.cargaison {
                            c.spawn(texte(
                                if lots.is_empty() { "Cargaison : vide" } else { "Cargaison" },
                                17.0,
                                TOUCHE,
                            ));
                            for (i, (nom, q)) in lots.iter().enumerate() {
                                let branche = if i + 1 == lots.len() { "└" } else { "├" };
                                c.spawn(Node {
                                    column_gap: px(10),
                                    justify_content: JustifyContent::SpaceBetween,
                                    ..default()
                                })
                                .with_children(|l| {
                                    l.spawn(texte(format!("{branche} {nom}"), 17.0, DOUX));
                                    l.spawn(texte(q.clone(), 17.0, PAPIER));
                                });
                            }
                        }
                        c.spawn(Node { column_gap: px(3), flex_wrap: FlexWrap::Wrap, row_gap: px(3), ..default() })
                            .with_children(|mm| {
                                for &mordue in k.membres.iter().take(24) {
                                    mm.spawn((
                                        Node { width: px(9), height: px(9), ..default() },
                                        BackgroundColor(if mordue { CUIVRE } else { AMI }),
                                    ));
                                }
                            });
                    });
                }
            },
        );
        // Le seul véhicule ou aéronef choisi : qui est à bord.
        if let Some(f) = &m.fiche {
            fiche(p, f, &s.unites);
        }
    });
    *avant = m;
}

/// Fiche d'un contenant : qui est dedans, un bouton pour faire sortir chacun, ou tous.
fn fiche(p: &mut ChildSpawnerCommands, f: &commandement::Fiche, unites: &[beta1_common::protocol::UniteVue]) {
    use commandement::Contenant;
    let batiment = f.contenant == Contenant::Batiment;
    let pos = |n: u32| unites.iter().find(|u| u.numero == n).map(|u| u.pos);
    // L'ordre qui fait sortir ces occupants : d'un bâtiment, rejoindre leur place devant la
    // porte (tout autre ordre que tenir les fait sortir) ; d'un véhicule, débarquer.
    let sortir = |numeros: Vec<u32>| -> Option<Vec<(Vec<u32>, Consigne)>> {
        match f.contenant {
            Contenant::Batiment => {
                let but = pos(*numeros.first()?)?;
                Some(vec![(numeros, Consigne::Rejoindre { but })])
            }
            Contenant::Vehicule(_) => Some(vec![(numeros, Consigne::Debarquer)]),
        }
    };
    let (dedans, action, tous) = if batiment {
        ("À l'intérieur", "Sortir", "Tout sortir")
    } else {
        ("À bord", "Débarquer", "Tout débarquer")
    };
    p.spawn(Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() }).with_children(|b| {
        b.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|l| {
            if batiment {
                l.spawn(titre(&f.nom, 26.0));
            }
            let compte = match (f.nombre, batiment) {
                (0, true) => "Personne à l'intérieur".to_owned(),
                (0, false) => "Personne à bord".to_owned(),
                (n, _) => format!("{dedans} : {n}"),
            };
            l.spawn(texte(compte, 19.0, if batiment { DOUX } else { PAPIER }));
            l.spawn(Node { flex_grow: 1.0, ..default() });
            let tout = match f.contenant {
                Contenant::Vehicule(v) => Some(vec![(vec![v], Consigne::Debarquer)]),
                Contenant::Batiment => sortir(f.occupants.iter().map(|o| o.numero).collect()),
            };
            if let Some(o) = tout.filter(|_| f.nombre > 0 && f.tous) {
                bouton_fiche(l, tous, BoutonFiche::Ordres(o, tous));
            }
        });
        if f.zombies > 0 {
            let s = if f.zombies > 1 { "s" } else { "" };
            b.spawn(texte(format!("{} zombie{s} entré{s}", f.zombies), 17.0, CUIVRE));
        }
        match f.bloque {
            Some(pourquoi) if f.nombre > 0 => {
                b.spawn(texte(pourquoi, 17.0, CUIVRE));
            }
            None if f.en_marche && f.nombre > 0 => {
                b.spawn(texte("En marche : ils descendront à l'arrêt", 17.0, DOUX));
            }
            _ => {}
        }
        if f.nombre > 0 && f.occupants.is_empty() {
            b.spawn(texte("Liste en cours…", 17.0, DOUX));
        }
        for o in f.occupants.iter().take(FICHE_LIGNES) {
            b.spawn(Node { column_gap: px(8), align_items: AlignItems::Center, ..default() }).with_children(|l| {
                // L'occupant d'un bâtiment est dans le monde : un clic sur son nom le choisit.
                if batiment {
                    bouton_fiche(l, &o.nom, BoutonFiche::Choisir(o.numero));
                } else {
                    l.spawn(texte(o.nom.clone(), 18.0, PAPIER));
                }
                if !o.etat.is_empty() {
                    l.spawn(texte(o.etat.clone(), 17.0, CUIVRE));
                }
                l.spawn(Node { flex_grow: 1.0, ..default() });
                if let Some(ordres) = sortir(vec![o.numero]).filter(|_| f.bloque.is_none()) {
                    bouton_fiche(l, action, BoutonFiche::Ordres(ordres, action));
                }
            });
        }
        if f.occupants.len() > FICHE_LIGNES {
            b.spawn(texte(format!("… et {} autres", f.occupants.len() - FICHE_LIGNES), 17.0, DOUX));
        }
    });
}

/// Petit bouton de la fiche d'un contenant.
fn bouton_fiche(p: &mut ChildSpawnerCommands, nom: &str, action: BoutonFiche) {
    p.spawn((
        action,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![texte(nom.to_owned(), 17.0, PAPIER)],
    ));
}

/// Clic sur un bouton de la fiche : choisir un occupant, ou en faire sortir.
fn fiche_cliquee(
    connection: Option<NonSend<Connection>>,
    souris: Res<ButtonInput<MouseButton>>,
    mut sel: ResMut<SelectionRes>,
    mut toast: ResMut<Toast>,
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
            sel.selection.0 = std::iter::once(n).collect();
            sel.batiment = None;
        }
        Some(BoutonFiche::Ordres(ordres, nom)) => {
            let Some(c) = &connection else { return };
            let n: usize = ordres.iter().map(|(u, _)| u.len()).sum();
            envoyer(c, ordres, None, &mut toast);
            toast.montrer(format!("{nom} — {}", if n > 1 { format!("{n} unités") } else { "1 unité".to_owned() }));
        }
        None => {}
    }
}

/// Munitions d'une arme : « HK416F ▬▬▬ 76 % », en cuivre sous le seuil.
fn jauge(p: &mut ChildSpawnerCommands, nom: &str, pourcent: u8) {
    let bas = pourcent < commandement::MUNITIONS_BASSES;
    let couleur = if bas { CUIVRE } else { TOUCHE };
    p.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() }).with_children(|l| {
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
fn jauge_sante(p: &mut ChildSpawnerCommands, nom: &str, pourcent: u8, haute_mauvaise: bool) {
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
/// Maj + clic : la sélection se réduit à ce type d'unité.
fn choisir_carte(
    souris: Res<ButtonInput<MouseButton>>,
    clavier: Res<ButtonInput<KeyCode>>,
    mut sel: ResMut<SelectionRes>,
    mut suivi: ResMut<Suivi>,
    cartes: Query<(&CarteSel, &RelativeCursorPosition)>,
) {
    if clavier.just_pressed(KeyCode::Escape) {
        suivi.0 = None;
    }
    if !souris.just_pressed(MouseButton::Left) {
        return;
    }
    if let Some((c, _)) = cartes.iter().find(|(_, r)| r.cursor_over()) {
        if clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
            sel.selection.0 = c.0.iter().copied().collect();
        } else {
            suivi.0 = Some(c.0.clone());
        }
    }
}

/// La caméra suit les unités suivies : son point visé glisse vers leur centre.
#[allow(clippy::too_many_arguments)]
pub(crate) fn suivre(
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    mut suivi: ResMut<Suivi>,
    mut vue: ResMut<VueRes>,
    mut hauteur: ResMut<HauteurVisee>,
    globe: Res<crate::app::GlobeRes>,
    ex: Res<crate::app::Extrapolees>,
    cinema: Option<Res<crate::cinema::Cinema>>,
    temps: Res<Time>,
) {
    let (Some(numeros), Some(v)) = (&suivi.0, &mut vue.0) else {
        if hauteur.0 != 0.0 {
            hauteur.0 = 0.0;
        }
        return;
    };
    if globe.actif() {
        return;
    }
    let s = &state.0;
    let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
    let choix = crate::selection::Selection(numeros.iter().copied().collect());
    // Positions dessinées (extrapolées à chaque image), sinon les dernières reçues.
    let unites: Vec<_> = unites
        .into_iter()
        .map(|u| beta1_common::protocol::UniteVue { pos: ex.position(u.numero).unwrap_or(u.pos), ..u })
        .collect();
    let aeronefs: Vec<_> = aeronefs
        .into_iter()
        .map(|a| beta1_common::protocol::AeronefVue { pos: ex.position(a.numero).unwrap_or(a.pos), ..a })
        .collect();
    // Munitions en vol suivies : à leur position et leur hauteur dessinées.
    let munitions: Vec<(beta1_common::geo::Pos, f32)> = s
        .munitions
        .iter()
        .filter(|m| numeros.contains(&m.numero))
        .map(|m| {
            let h = ex.hauteur(m.numero).unwrap_or(f32::from(m.hauteur) / 10.0);
            (ex.position(m.numero).unwrap_or(m.pos), h)
        })
        .collect();
    // Navires suivis : à leur position dessinée.
    let navires: Vec<beta1_common::geo::Pos> = sel
        .connues
        .navires(&s.navires)
        .iter()
        .filter(|n| numeros.contains(&n.numero))
        .map(|n| ex.position(n.numero).unwrap_or(n.pos))
        .collect();
    let en_mer = commandement::milieu(&navires);
    let en_vol = commandement::milieu(&munitions.iter().map(|m| m.0).collect::<Vec<_>>());
    // À l'impact, la munition disparaît : le suivi s'arrête, la caméra reste sur le point d'impact.
    let Some(but) = commandement::centre(&choix, &unites, &aeronefs).or(en_mer).or(en_vol) else {
        // Plus rien à suivre (perdues, à bord, hors de la sélection).
        suivi.0 = None;
        return;
    };
    // Hauteur des modèles suivis : moyenne des hauteurs de vol et du milieu des unités au sol.
    let hauteurs: Vec<f32> = unites
        .iter()
        .filter(|u| numeros.contains(&u.numero))
        .map(|_| MILIEU_AU_SOL)
        .chain(
            aeronefs
                .iter()
                .filter(|a| numeros.contains(&a.numero))
                .map(|a| ex.hauteur(a.numero).unwrap_or(f32::from(a.hauteur) / 10.0) + MILIEU_AU_SOL),
        )
        .chain(munitions.iter().map(|&(_, h)| h))
        .collect();
    hauteur.0 = hauteurs.iter().sum::<f32>() / hauteurs.len().max(1) as f32;
    // Le point visé est sur les modèles interpolés : ils restent immobiles à l'écran ; en
    // mode cinéma, il glisse vers eux (suivi doux).
    v.centre = match cinema {
        Some(c) if c.actif => crate::cinema::glisser(v.centre, but, temps.delta_secs()),
        _ => but,
    };
    v.recaler();
}

/// Navire d'une navette choisi : reste à désigner la grève, s'il y a des engins pour le vider.
pub(crate) fn transborder(sel: &mut SelectionRes, s: &crate::state::ClientState, navire: u32, toast: &mut Toast) {
    let (navires, c) = (sel.connues.navires(&s.navires), s.catalogue.as_ref());
    let mut engins = commandement::engins(&sel.selection, &navires, c);
    if engins.is_empty() {
        engins = commandement::engins_de(navire, &navires, c);
    }
    sel.abandonner();
    if engins.is_empty() {
        toast.montrer(
            "Navette : aucun engin de débarquement libre près de ce navire. Choisissez des engins, puis clic droit sur lui."
                .to_owned(),
        );
        return;
    }
    // Le navire qui porte ses engins compte pour eux.
    let portes = navires.iter().find(|x| x.numero == navire).map_or(0, |x| usize::from(x.embarcations));
    let n = if engins.contains(&navire) { engins.len() - 1 + portes } else { engins.len() };
    sel.transborder = crate::app::Transbordement::Plage(navire);
    sel.engins = engins;
    let s = if n > 1 { "s" } else { "" };
    toast.montrer(format!("Navette de {n} engin{s} : cliquez sur la grève où débarquer (Échap : annuler)"));
}

/// Ordre Débarquer donné à un navire qu'on a choisi seul. Il met ses engins à l'eau ; s'il n'en a
/// plus à bord, ses unités ne descendent que par une navette : elle commence (rend vrai).
pub(crate) fn debarquer_navire(sel: &mut SelectionRes, s: &crate::state::ClientState, toast: &mut Toast) -> bool {
    let (navires, c) = (sel.connues.navires(&s.navires), s.catalogue.as_ref());
    let seul = commandement::porteur(&sel.selection, &navires, c).filter(|_| sel.selection.0.len() == 1);
    let Some(n) = seul else { return false };
    if navires.iter().any(|x| x.numero == n && x.embarcations > 0) {
        return false;
    }
    transborder(sel, s, n, toast);
    true
}

/// Barre d'ordres : état des boutons, info-bulle, clics.
#[allow(clippy::too_many_arguments)]
fn ordres(
    connection: Option<NonSend<Connection>>,
    state: Res<StateRes>,
    mut sel: ResMut<SelectionRes>,
    souris: Res<ButtonInput<MouseButton>>,
    mut toast: ResMut<Toast>,
    mut patrouillage: ResMut<patrouille::Patrouillage>,
    mut boutons: Query<(&BoutonOrdre, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor)>,
    mut bulle: Query<(&mut Node, &Children), With<Bulle>>,
    mut textes: Query<&mut Text>,
    mut couleurs: Query<(&TexteOrdre, &mut TextColor)>,
    a: Res<Affichage>,
) {
    let s = &state.0;
    let c = s.catalogue.as_ref();
    let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
    // Navires choisis : ils rejoignent, tiennent, débarquent et patrouillent.
    let navires: Vec<u32> =
        sel.connues.navires(&s.navires).iter().map(|n| n.numero).filter(|n| sel.selection.0.contains(n)).collect();
    let flotte = sel.connues.navires(&s.navires);
    let engins = !commandement::engins(&sel.selection, &flotte, c).is_empty();
    let porteur = commandement::porteur(&sel.selection, &flotte, c);
    // Un avion de transport choisi sans engin : le bouton Navette est celui du largage.
    let largage = !engins
        && porteur.is_none()
        && commandement::possible(Ordre::Transborder, &sel.selection, &unites, &aeronefs, c).is_ok();
    // Choisies de loin, sur la carte ou le globe : elles rejoignent et tiennent.
    let proches = unites.iter().map(|u| u.numero).chain(aeronefs.iter().map(|a| a.numero)).chain(navires.clone());
    let lointaines = crate::selection::lointaines(&sel.selection, proches, &s.positions);
    let mut survol = None;
    // La liste des lots couvre la barre : ni survol ni clic au travers.
    let couverte = sel.choisir_lot;
    for (b, r, mut fond, mut bord) in &mut boutons {
        let dessus = r.cursor_over() && !couverte;
        let ok = match b.0 {
            Ordre::Rejoindre | Ordre::Tenir | Ordre::Debarquer | Ordre::Patrouiller if !navires.is_empty() => Ok(()),
            Ordre::Transborder if engins || porteur.is_some() => Ok(()),
            Ordre::Rejoindre | Ordre::Tenir if !lointaines.is_empty() => Ok(()),
            o => commandement::possible(o, &sel.selection, &unites, &aeronefs, c),
        };
        let vise = (sel.viser == Some(b.0))
            || (sel.decontaminer && b.0 == Ordre::Decontaminer)
            || (sel.transborder != crate::app::Transbordement::Non && b.0 == Ordre::Transborder)
            || (patrouillage.actif && patrouillage.pose == patrouille::Pose::Circuit && b.0 == Ordre::Patrouiller)
            || (patrouillage.actif && patrouillage.pose == patrouille::Pose::Frappe && b.0 == Ordre::Frapper)
            || (patrouillage.actif && patrouillage.pose == patrouille::Pose::Largage && b.0 == Ordre::Larguer)
            || (sel.largage || patrouillage.actif && patrouillage.pose == patrouille::Pose::Navette)
                && b.0 == Ordre::Transborder
            || (patrouillage.actif && patrouillage.pose == patrouille::Pose::Feu && b.0 == Ordre::MissionDeFeu);
        let (f, t) = match (&ok, vise, dessus) {
            (_, true, _) => (AMI_FOND, AMI),
            (Ok(()), _, true) => (ACTIF, PAPIER),
            (Ok(()), _, false) => (CADRE, TRAIT),
            (Err(_), _, _) => (PANNEAU, TRAIT),
        };
        if fond.0 != f {
            fond.0 = f;
        }
        *bord = BorderColor::all(t);
        let couleur = if ok.is_ok() { PAPIER } else { ETEINT };
        for (t, mut c) in &mut couleurs {
            if t.0 == b.0 && c.0 != couleur {
                c.0 = couleur;
            }
        }
        if dessus {
            survol = Some((b.0, ok));
        }
    }
    if let Ok((mut n, enfants)) = bulle.single_mut() {
        let voulu = match (survol, *a) {
            (Some((o, Err(pourquoi))), Affichage::Commandement) => Some(format!("{} — {pourquoi}", o.nom())),
            (Some((Ordre::Rejoindre, Ok(()))), Affichage::Commandement) => {
                Some("Rejoindre — clic droit sur le sol, ou ce bouton puis un clic sur le sol.".to_owned())
            }
            (Some((Ordre::Embarquer, Ok(()))), Affichage::Commandement) => {
                Some("Embarquer — clic droit sur un véhicule ou un aéronef à l'arrêt ; un hélicoptère se pose sur le pont d'un PHA d'un clic droit sur lui.".to_owned())
            }
            (Some((Ordre::Charger, Ok(()))), Affichage::Commandement) => Some(
                "Charger — choisir un lot dans un dépôt, puis un clic sur la destination : un dépôt, une unité à ravitailler ou le sol."
                    .to_owned(),
            ),
            (Some((Ordre::Ravitailler, Ok(()))), Affichage::Commandement) => Some(
                "Ravitailler — choisir un dépôt, puis un clic sur une unité : les véhicules à fret tiennent son groupe ravitaillé, sans fin."
                    .to_owned(),
            ),
            (Some((Ordre::Approvisionner, Ok(()))), Affichage::Commandement) => Some(
                "Approvisionner — clic droit sur un chantier (ou ce bouton, puis un clic) : les véhicules à fret y portent ce qui manque aux chantiers de la zone, depuis le dépôt le plus proche qui l'a, jusqu'à ce que plus rien n'y manque."
                    .to_owned(),
            ),
            (Some((Ordre::Frapper, Ok(()))), Affichage::Commandement) => Some(
                "Frapper — clic sur le premier point visé et glisser jusqu'au dernier : toutes les bombes, réparties sur l'axe ; puis l'avion rentre."
                    .to_owned(),
            ),
            (Some((Ordre::MissionDeFeu, Ok(()))), Affichage::Commandement) => Some(
                "Mission de feu — clic au centre de la zone et glisser jusqu'à son rayon ; molette : coups par pièce. Les pièces à portée se mettent en batterie et tirent, puis tiennent."
                    .to_owned(),
            ),
            (Some((Ordre::Larguer, Ok(()))), Affichage::Commandement) => Some(
                "Larguer — clic sur le début de l'axe et glisser dans son sens : toute la cargaison en plateformes sous voile, une tous les 60 m ; puis l'avion rentre."
                    .to_owned(),
            ),
            (Some((Ordre::Decontaminer, Ok(()))), Affichage::Commandement) => Some(
                "Décontaminer — clic au centre de la zone : les fantassins y ramassent les corps et les mettent en tas au centre, à charger ensuite. Pèse sur le moral ; hors des équipes sanitaires, rend malade."
                    .to_owned(),
            ),
            (Some((Ordre::Transborder, Ok(()))), Affichage::Commandement) if largage => Some(
                "Navette de largage — choisir un dépôt, tout son stock ou quelques ressources, puis tracer l'axe : l'avion charge, largue, rentre et recommence jusqu'à épuisement ou un autre ordre."
                    .to_owned(),
            ),
            (Some((Ordre::Transborder, Ok(()))), Affichage::Commandement) => Some(
                "Navette — un navire choisi : ce bouton, puis un clic sur la grève ; ses engins se mettent à l'eau, y débarquent ses formations entières, dans l'ordre de l'organigramme, puis ses stocks, et reviennent jusqu'à l'avoir vidé. Des engins choisis : clic droit sur le navire à vider, puis un clic sur la grève."
                    .to_owned(),
            ),
            (Some((Ordre::Patrouiller, Ok(()))), Affichage::Commandement) => Some(
                "Patrouiller — clic au centre et glisser : rayon et axe ; R : cercle ou huit ; jusqu'à la réserve de carburant."
                    .to_owned(),
            ),
            _ => None,
        };
        let d = if voulu.is_some() { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
        if let (Some(v), Some(&e)) = (voulu, enfants.first())
            && let Ok(mut t) = textes.get_mut(e)
            && t.0 != v
        {
            t.0 = v;
        }
    }
    if !souris.just_pressed(MouseButton::Left) {
        return;
    }
    let Some((o, Ok(()))) = survol else { return };
    match o {
        Ordre::Rejoindre | Ordre::Embarquer => {
            sel.abandonner();
            sel.viser = Some(o);
        }
        Ordre::Approvisionner => {
            sel.abandonner();
            sel.viser = Some(o);
            toast.montrer("Approvisionner : clic sur un chantier (Échap : annuler)".to_owned());
        }
        Ordre::Decontaminer => decontaminer(&mut sel, &mut toast),
        Ordre::Transborder if largage => chargement::ouvrir_largage(&mut sel, &mut toast),
        // Un navire choisi : c'est lui que ses engins vident, reste la grève.
        Ordre::Transborder if let Some(n) = porteur => transborder(&mut sel, s, n, &mut toast),
        Ordre::Transborder => {
            sel.abandonner();
            sel.transborder = crate::app::Transbordement::Navire;
            toast.montrer("Navette : cliquez sur le navire à vider (Échap : annuler)".to_owned());
        }
        Ordre::Charger => chargement::ouvrir(&mut sel, &mut toast),
        Ordre::Ravitailler => chargement::ouvrir_ravitailler(&mut sel, &mut toast),
        Ordre::Patrouiller => patrouillage.commencer(&mut toast),
        Ordre::Frapper => patrouillage.commencer_frappe(&mut toast),
        Ordre::Larguer => patrouillage.commencer_largage(&mut toast),
        Ordre::MissionDeFeu => patrouillage.commencer_feu(&mut toast),
        Ordre::Tenir | Ordre::Debarquer => {
            let Some(connection) = connection else { return };
            if s.status != ConnectionStatus::Connected {
                return;
            }
            if o == Ordre::Debarquer && debarquer_navire(&mut sel, s, &mut toast) {
                return;
            }
            let ordres = if o == Ordre::Tenir {
                vec![(sel.selection.numeros(), Consigne::Tenir)]
            } else {
                let mut n = sel.selection.contenants(&unites, &aeronefs);
                n.extend(navires.iter().copied());
                n.sort_unstable();
                vec![(n, Consigne::Debarquer)]
            };
            envoyer(&connection, ordres, formation_choisie(s, &sel), &mut toast);
        }
    }
}

fn toast(
    temps: Res<Time>,
    mut t: ResMut<Toast>,
    mut noeud: Query<&mut Node, With<ToastNode>>,
    mut texte: Query<&mut Text, With<ToastTexte>>,
) {
    let maintenant = temps.elapsed_secs();
    if t.nouveau {
        t.nouveau = false;
        t.jusqu_a = maintenant + 3.0;
        for mut x in &mut texte {
            x.0.clone_from(&t.texte);
        }
    }
    let d = if maintenant < t.jusqu_a { Display::Flex } else { Display::None };
    for mut n in &mut noeud {
        if n.display != d {
            n.display = d;
        }
    }
}

/// Essai `LBDF_CHARGER=dx,dy[,1]` : une fois la sélection faite et les dépôts reçus, ses
/// véhicules à fret chargent le premier lot du dépôt le plus proche et le déposent au
/// sol à ce décalage (m) de leur centre (en navette avec `,1`). `LBDF_RAVITAILLER=1` :
/// ils tiennent ravitaillé, depuis ce dépôt, le groupe de l'unité la plus proche.
fn essai_charger(
    connection: Option<&Connection>,
    state: &StateRes,
    sel: &SelectionRes,
    toast: &mut Toast,
    fait: &mut bool,
) {
    let d: Vec<f32> =
        std::env::var("LBDF_CHARGER").unwrap_or_default().split(',').filter_map(|x| x.trim().parse().ok()).collect();
    let ravitailler = std::env::var("LBDF_RAVITAILLER").is_ok();
    if d.len() < 2 && !ravitailler {
        *fait = true;
        return;
    }
    let s = &state.0;
    let fret = commandement::vehicules_fret(&sel.selection, &s.unites, s.catalogue.as_ref());
    let Some(c) = commandement::centre(&sel.selection, &s.unites, &s.aeronefs) else { return };
    let depot =
        s.depots.iter().filter(|d| !d.stocks.is_empty()).min_by(|a, b| a.pos.distance(c).total_cmp(&b.pos.distance(c)));
    let (Some(connection), Some(depot), false) = (connection, depot, fret.is_empty()) else { return };
    *fait = true;
    let consigne = if ravitailler {
        // L'unité la plus proche du centre qui n'est pas un des véhicules envoyés.
        let proche = s
            .unites
            .iter()
            .filter(|u| !fret.contains(&u.numero))
            .min_by(|a, b| a.pos.distance(c).total_cmp(&b.pos.distance(c)));
        let Some(u) = proche else { return };
        Consigne::Ravitailler { unite: u.numero, depot: depot.numero }
    } else {
        Consigne::Charger {
            depot: depot.numero,
            ressource: depot.stocks[0].0,
            quantite: 0.0,
            vers: beta1_common::protocol::Destination::Point(c.offset([d[0], d[1]])),
            navette: d.get(2).is_some_and(|n| *n > 0.0),
        }
    };
    envoyer(connection, vec![(fret, consigne)], None, toast);
}

/// Essais : `LBDF_AFFICHAGE=construction|logistique` ouvre cet affichage ;
/// `LBDF_SELECTION=n` choisit les n unités les plus proches du point visé, dès
/// qu'il y en a (`tout` : toutes celles qu'on voit), et `LBDF_ECHELON=k` k échelons
/// au-dessus (D-01) ; `LBDF_REJOINDRE=dx,dy`
/// l'envoie ensuite à ce décalage (m) de son centre. Une fois chacun.
fn essai(
    connection: Option<NonSend<Connection>>,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    mut sel: ResMut<SelectionRes>,
    mut a: ResMut<Affichage>,
    mut toast: ResMut<Toast>,
    mut fait: Local<(bool, bool, bool)>,
) {
    if fait.1 && !fait.2 {
        essai_charger(connection.as_deref(), &state, &sel, &mut toast, &mut fait.2);
    }
    if !fait.0 {
        fait.0 = true;
        match std::env::var("LBDF_AFFICHAGE").as_deref() {
            Ok("construction") => *a = Affichage::Construction,
            Ok("logistique") => *a = Affichage::Logistique,
            Ok("dissuasion") => *a = Affichage::Dissuasion,
            _ => {}
        }
    }
    if fait.1 {
        return;
    }
    let Ok(n) = std::env::var("LBDF_SELECTION") else {
        fait.1 = true;
        return;
    };
    let (Some(v), false) = (&vue.0, state.0.unites.is_empty()) else { return };
    let mut proches: Vec<(f32, u32)> = state.0.unites.iter().map(|u| (u.pos.distance(v.centre), u.numero)).collect();
    proches.sort_by(|x, y| x.0.total_cmp(&y.0));
    let combien = n.parse().unwrap_or(proches.len());
    sel.selection.0 = proches.into_iter().take(combien).map(|(_, k)| k).collect();
    // `LBDF_ECHELON=k` : puis k échelons au-dessus (D-01), comme k appuis sur E.
    let echelons: usize = std::env::var("LBDF_ECHELON").ok().and_then(|k| k.parse().ok()).unwrap_or(0);
    for _ in 0..echelons {
        if let Some(f) = state.0.organigramme.superieure(&sel.selection.0) {
            sel.selection.0 = state.0.organigramme.unites(f);
        }
    }
    fait.1 = true;
    let d: Vec<f32> =
        std::env::var("LBDF_REJOINDRE").unwrap_or_default().split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if let ([dx, dy], Some(connection), Some(c)) =
        (d.as_slice(), connection, commandement::centre(&sel.selection, &state.0.unites, &state.0.aeronefs))
    {
        let formation = formation_choisie(&state.0, &sel);
        envoyer(
            &connection,
            vec![(sel.selection.numeros(), Consigne::Rejoindre { but: c.offset([*dx, *dy]) })],
            formation,
            &mut toast,
        );
    }
}
