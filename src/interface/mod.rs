//! Interface du jeu (Bevy UI) : bandeau du haut (heure, météo, serveur),
//! barre des affichages en bas (Commandement F1, Construction F2, Logistique
//! F3, Dissuasion F5 ; à droite, le journal des alertes F4, l'encyclopédie F7
//! ([`encyclopedie`]) et deux menus, Territoires et Filtres F6 : [`barre`]),
//! panneaux de l'affichage courant, confirmation des ordres,
//! retours dans le monde ([`monde`]). La logique pure est dans
//! [`crate::commandement`].
//!
//! Les autres modules ne touchent ni au toast ni au suivi de la caméra : ils envoient une
//! [`Annonce`](crate::annonces::Annonce) ou un [`ChangerSuivi`], que l'interface applique.

pub mod acces;
pub mod alertes;
pub mod barre;
mod cargaison;
pub(crate) mod chargement;
mod construction;
mod coupe;
mod defilement;
pub(crate) mod dissuasion;
mod encyclopedie;
mod fret;
mod logistique;
pub mod menu;
mod monde;
pub mod options;
mod organigramme;
pub(crate) mod parcours;
pub mod patrouille;
mod plans;
mod previsions;
mod production;
mod recherche;
pub(crate) mod saisie;
mod selection;
mod telechargement;
mod transports;
mod traversees;
use selection::*;

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::input::InputSystems;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::ui::{ComputedStackIndex, RelativeCursorPosition, UiSystems};

use beta1_common::protocol::{Consigne, Largage, NavireVue, NiveauLiaison, TICKS_PER_SECOND};

use crate::accostages::Accostages;
use crate::annonces::{Annonce, Annoncer};
use crate::app::{SelectionRes, StateRes, VueRes, jeu_ouvert};
use crate::charte::*;
use crate::commandement::{self, Carte, Etat, Ordre, OrdreEnCours};
use crate::options::{Action, Touches};
use crate::reseau::Connection;
use crate::state::{ConnectionStatus, ordre};
use crate::symboles::Symbole;
use crate::transport::ALarguer;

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
fn bouton_barre(nom: &str, action: Action, touche: &str) -> impl Bundle {
    (cadre_barre(), children![titre(nom, 24.0), options::touche_action(action, touche)])
}

/// Bouton de la barre des affichages, vide. Barre trop étroite (petit écran, grande échelle de
/// l'interface) : les boutons se resserrent et leur touche est rognée, aucun ne sort de l'écran.
fn cadre_barre() -> impl Bundle {
    (
        RelativeCursorPosition::default(),
        Node {
            height: px(42),
            min_width: px(0),
            overflow: Overflow::clip_x(),
            padding: UiRect::axes(px(11), px(0)),
            column_gap: px(8),
            align_items: AlignItems::Center,
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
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

impl Annoncer for Toast {
    fn montrer(&mut self, texte: String) {
        Toast::montrer(self, texte);
    }
}

impl Annoncer for ResMut<'_, Toast> {
    fn montrer(&mut self, texte: String) {
        Toast::montrer(self, texte);
    }
}

/// Unités que la caméra suivra désormais (`None` : plus aucune) : les autres modules
/// l'envoient, l'interface seule écrit le [`Suivi`].
#[derive(Message)]
pub struct ChangerSuivi(pub Option<Vec<u32>>);

/// Annonces reçues : au toast.
fn annoncer(mut annonces: MessageReader<Annonce>, mut toast: ResMut<Toast>) {
    for a in annonces.read() {
        toast.montrer(a.0.clone());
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
/// Monte du bas de l'écran hors des panneaux d'un affichage (la minicarte, un menu) : les listes de la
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

/// Interface : celle du jeu (`jeu`), ou rien que le curseur sur les panneaux pour l'éditeur,
/// qui a la sienne ([`InterfaceExterne`]).
pub struct InterfacePlugin {
    pub jeu: bool,
}

/// Interface de l'éditeur de scénario, qui l'annonce ([`Occuper`]).
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct InterfaceExterne {
    /// Le curseur y est : compté dans [`SourisSurInterface`] (ni clic ni glisser au monde).
    pub souris: bool,
    /// Elle prend le clavier (champ de saisie) : ni déplacement de la caméra ni touches 1 à 6.
    pub clavier: bool,
}

/// L'interface de l'éditeur prend la souris ou le clavier, ou les rend : à l'image suivante.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Occuper(pub InterfaceExterne);

fn occuper(mut lus: MessageReader<Occuper>, mut externe: ResMut<InterfaceExterne>) {
    if let Some(x) = lus.read().last() {
        *externe = x.0;
    }
}

impl Plugin for InterfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Annonce>()
            .add_message::<ChangerSuivi>()
            .init_resource::<saisie::SaisieOrdre>()
            .add_message::<saisie::Saisir>()
            // Les commandes du jeu des autres modules ne passent que menu fermé.
            .configure_sets(Update, crate::app::CommandesDuJeu.run_if(options::menu_ferme))
            .init_resource::<Affichage>()
            .init_resource::<SourisSurInterface>()
            .init_resource::<InterfaceExterne>()
            .add_message::<Occuper>()
            .add_systems(PreUpdate, occuper)
            .init_resource::<Toast>()
            .init_resource::<Suivi>()
            .init_resource::<HauteurVisee>()
            .init_resource::<patrouille::Patrouillage>()
            .init_resource::<parcours::Trace>()
            .init_resource::<alertes::Journal>()
            .init_resource::<alertes::Place>()
            .init_resource::<barre::MenuOuvert>()
            .init_resource::<encyclopedie::Page>()
            .init_resource::<production::Deplie>()
            .init_resource::<organigramme::Arbre>()
            .init_resource::<recherche::Recherche>()
            .init_resource::<transports::Volet>()
            .init_resource::<cargaison::Deplies>()
            .init_resource::<Symboles>()
            .add_systems(PreUpdate, couvrir.after(UiSystems::Focus));
        if !self.jeu {
            app.add_systems(Update, souris_sur_interface);
            return;
        }
        // Avant toute touche du jeu, Échap compris.
        app.add_systems(PreUpdate, recherche::clavier.after(InputSystems).before(options::echap).run_if(jeu_ouvert))
            .add_systems(
                Update,
                (
                    (recherche::cliquer.run_if(options::menu_ferme), recherche::demander, recherche::montrer).chain(),
                    (transports::cliquer.run_if(options::menu_ferme), transports::demander, transports::montrer)
                        .chain(),
                )
                    .chain()
                    .before(logistique::liste)
                    .run_if(jeu_ouvert),
            );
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
                (
                    barre::basculer.run_if(jeu_ouvert).run_if(options::menu_ferme),
                    barre::montrer,
                    encyclopedie::cliquer.run_if(jeu_ouvert).run_if(options::menu_ferme),
                    encyclopedie::montrer,
                    previsions::montrer,
                    organigramme::cliquer.run_if(jeu_ouvert).run_if(options::menu_ferme),
                    organigramme::montrer,
                    onglets,
                    bascules,
                )
                    .chain(),
                bandeau,
                selection,
                (cargaison::deplier, choisir_carte, fiche_cliquee)
                    .chain()
                    .run_if(jeu_ouvert)
                    .run_if(options::menu_ferme),
                ordres.run_if(jeu_ouvert).run_if(options::menu_ferme),
                patrouille::poser.run_if(jeu_ouvert).run_if(options::menu_ferme),
                (construction::choisir, construction::outils).chain().run_if(jeu_ouvert).run_if(options::menu_ferme),
                construction::fiche,
                construction::etiquette,
                construction::liste_chantiers,
                (logistique::reconstruire, logistique::liste, production::cliquer, production::liste)
                    .chain()
                    .run_if(jeu_ouvert)
                    .run_if(options::menu_ferme),
                (chargement::choisir, fret::cliquer, fret::montrer)
                    .chain()
                    .run_if(jeu_ouvert)
                    .run_if(options::menu_ferme),
                (
                    sous_bandeau,
                    defilement::ranger.run_if(jeu_ouvert).run_if(options::menu_ferme),
                    alertes::ranger.run_if(jeu_ouvert),
                    alertes::liste.run_if(jeu_ouvert).run_if(options::menu_ferme),
                    alertes::journal.run_if(jeu_ouvert),
                    alertes::dire_perdu,
                )
                    .chain(),
                logistique::dessiner,
                (annoncer, toast).chain(),
                monde::dessiner.after(crate::app::EtapeImage::Barres),
                (monde::apercu_patrouille, parcours::dessiner, traversees::dessiner).chain(),
                essai,
            )
                .chain(),
        );
    }
}

/// Ordre Décontaminer : attend un clic au centre de la zone.
pub(crate) fn decontaminer(saisie: &mut saisie::SaisieOrdre, toast: &mut impl Annoncer) {
    saisie.abandonner();
    saisie.decontaminer = true;
    toast.montrer("Décontaminer : clic au centre de la zone (Échap : annuler)".to_owned());
}

/// Ordre `o`, qui attend un clic dans le monde, et ce qu'il faut y cliquer si ce n'est pas comme un clic droit.
pub(crate) fn viser(saisie: &mut saisie::SaisieOrdre, o: Ordre, toast: &mut impl Annoncer) {
    saisie.abandonner();
    saisie.viser = Some(o);
    let quoi = match o {
        Ordre::Approvisionner => "clic sur un chantier",
        Ordre::Securiser => "clic dans la commune",
        _ => return,
    };
    toast.montrer(format!("{} : {quoi} (Échap : annuler)", o.nom()));
}

/// Nom d'une consigne, dans la confirmation d'un ordre.
fn nom_consigne(c: &Consigne) -> &'static str {
    match c {
        Consigne::Tenir => "Tenir",
        Consigne::Rejoindre { .. } => "Rejoindre",
        Consigne::Embarquer { .. } => "Embarquer",
        Consigne::Rembarquer { .. } => "Rembarquer",
        Consigne::Reprendre { .. } => "Reprendre des stocks",
        Consigne::Debarquer => "Débarquer",
        Consigne::Entrer { .. } => "Entrer",
        Consigne::Poster { .. } => "Se poster",
        Consigne::Patrouiller(_) => "Patrouiller",
        Consigne::Parcourir(p) if p.boucle => "Patrouiller",
        Consigne::Parcourir(_) => "Points de passage",
        Consigne::Frapper { .. } => "Frapper",
        Consigne::Construire { .. } => "Construire",
        Consigne::Batir { .. } => "Bâtir",
        Consigne::Demonter { .. } => "Démonter",
        Consigne::Charger { navette: false, .. } => "Charger",
        Consigne::Charger { navette: true, .. } => "Navette",
        Consigne::Fret(l) if l.navette => "Navette de fret",
        Consigne::Fret(_) => "Fret",
        Consigne::Ravitailler { .. } => "Ravitailler",
        Consigne::Approvisionner { .. } => "Approvisionner",
        Consigne::Decontaminer { .. } => "Décontaminer",
        Consigne::TraiterCorps { .. } => "Traiter les corps",
        Consigne::MissionDeFeu { .. } => "Mission de feu",
        Consigne::Larguer { quoi: Largage::Fret, .. } => "Larguer",
        Consigne::Larguer { quoi: Largage::Passagers, .. } => "Larguer les parachutistes",
        Consigne::Detacher => "Détacher",
        Consigne::Rattacher { .. } => "Rattacher",
        Consigne::Transborder { .. } => "Navette",
        Consigne::NavetteLargage { .. } => "Navette de largage",
        Consigne::Armer { .. } => "Armement",
        Consigne::Emballer { .. } => "Emballer",
        Consigne::Deballer { .. } => "Déballer",
        Consigne::Transvaser { .. } => "Transvaser",
        Consigne::Depanner { .. } => "Dépanner",
        Consigne::RemettreEnRoute { .. } => "Remettre en route",
        Consigne::Deteler => "Dételer",
        Consigne::Eteindre { .. } => "Éteindre le feu",
        Consigne::Installer { .. } => "Installer les colons",
        Consigne::ChercherColons { .. } => "Chercher des colons",
        Consigne::Mobiliser { .. } => "Mobiliser des colons",
        Consigne::Produire { recette: Some(_), .. } => "Produire",
        Consigne::Produire { recette: None, .. } => "Arrêter la production",
        Consigne::Instruire { .. } => "S'instruire",
        Consigne::Securiser { .. } => "Sécuriser",
    }
}

/// Formation dont la sélection est exactement l'ensemble des unités (D-01), et son nom.
pub(crate) fn formation_choisie(s: &crate::state::ClientState, sel: &SelectionRes) -> Option<(u32, String)> {
    let f = s.organigramme.choisie(&sel.selection.0)?;
    let textes = sel.textes.clone().unwrap_or_default();
    Some((f, s.nom_de_formation(&textes, f, true)))
}

/// Envoie des ordres et confirme le premier en haut de l'écran. Si la sélection est toute
/// une formation (`formation`) et que les ordres n'ont qu'une consigne pour tous, un seul
/// ordre part, à la formation : son chef le décompose sur le serveur (D-01).
pub fn envoyer(
    connection: &Connection,
    ordres: Vec<(Vec<u32>, Consigne)>,
    formation: Option<(u32, String)>,
    toast: &mut impl Annoncer,
) {
    let ordres: Vec<_> = ordres.into_iter().filter(|(n, c)| !n.is_empty() || c.sans_unite()).collect();
    if let (Some((f, nom_f)), Some((_, c0))) = (formation, ordres.first())
        && ordres.iter().all(|(n, c)| c == c0 && !n.is_empty())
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
        toast.montrer(match n {
            0 => format!("Ordre : {nom}"),
            1 => format!("Ordre : {nom} — 1 unité"),
            _ => format!("Ordre : {nom} — {n} unités"),
        });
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
        Symbole::Train,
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
    poser_bandeau(&mut commands);
    poser_barre(&mut commands);
    poser_commandement(&mut commands);
    construction::poser(&mut commands);
    logistique::poser(&mut commands);
    chargement::poser(&mut commands);
    fret::poser(&mut commands);
    dissuasion::poser(&mut commands);
    alertes::poser(&mut commands);
    barre::poser(&mut commands);
    encyclopedie::poser(&mut commands);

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

/// Bandeau du haut : heure, marée, météo, totaux de la partie, état du serveur ; ce qui n'y tient pas passe à la rangée suivante, à droite.
fn poser_bandeau(commands: &mut Commands) {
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
}

/// Barre des affichages, en bas : un onglet par affichage, journal des alertes, encyclopédie, menus.
fn poser_barre(commands: &mut Commands) {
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
            // À droite : le journal des alertes et les menus, qui s'ouvrent par-dessus. Chaque
            // territoire a sa touche, montrée dans le menu.
            b.spawn(Node { flex_grow: 1.0, ..default() });
            let organigramme = bouton_barre("Organigramme", Action::Organigramme, "F9");
            b.spawn((barre::BoutonMenu(barre::MenuBarre::Organigramme), organigramme));
            b.spawn((alertes::BoutonJournal, bouton_barre("Journal", Action::JournalAlertes, "F4")));
            let encyclopedie = bouton_barre("Encyclopédie", Action::Encyclopedie, "F7");
            b.spawn((barre::BoutonMenu(barre::MenuBarre::Encyclopedie), encyclopedie));
            let previsions = bouton_barre("Prévisions", Action::Previsions, "F8");
            b.spawn((barre::BoutonMenu(barre::MenuBarre::Previsions), previsions));
            let territoires = (cadre_barre(), children![titre("Territoires", 24.0)]);
            b.spawn((barre::BoutonMenu(barre::MenuBarre::Territoires), territoires));
            let filtres = bouton_barre("Filtres", Action::Filtres, "F6");
            b.spawn((barre::BoutonMenu(barre::MenuBarre::Filtres), filtres));
        });
}

/// Affichage Commandement : panneaux de la sélection et des ordres, bulle d'aide des ordres, aide.
fn poser_commandement(commands: &mut Commands) {
    let sel = panneau(
        commands,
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
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 0.0)).with_children(|i| {
            let colonne = Node { flex_direction: FlexDirection::Column, row_gap: px(8), ..default() };
            defilement::poser(i, sel, colonne, ContenuSelection);
        });
    });
    let ord = panneau(
        commands,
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
        children![texte("Clic : choisir une unité · Maj + glisser : plusieurs · clic droit : y aller · Maj + clic droit : points de passage", 18.0, DOUX)],
    ));
}

/// Où commence ce qui se range sous le bandeau `b` (px d'interface).
fn dessous(b: &ComputedNode) -> f32 {
    ((b.size().y * b.inverse_scale_factor()).max(BANDEAU) * 2.0).round() / 2.0 + 12.0
}

/// Range sous le bandeau ce qui doit l'être, à sa hauteur mesurée (image d'avant) : une
/// rangée, ou deux quand la police ou l'échelle de l'interface élargit ses textes.
fn sous_bandeau(bandeau: Query<&ComputedNode, With<Bandeau>>, mut sous: Query<&mut Node, With<SousBandeau>>) {
    let Ok(b) = bandeau.single() else { return };
    let top = px(dessous(b));
    for mut n in &mut sous {
        if n.top != top {
            n.top = top;
        }
    }
}

/// Un clic ne va qu'au panneau du dessus : le curseur n'est plus sur ce que ce panneau couvre
/// (boutons et panneaux dessinés avant lui, hors de sa propre arborescence). Bevy dit seulement
/// si le curseur est dans le cadre d'un nœud, pas si un autre le cache.
#[allow(clippy::type_complexity)]
fn couvrir(
    mut noeuds: Query<(
        Entity,
        &ComputedStackIndex,
        &InheritedVisibility,
        &Node,
        Has<Bloque>,
        &mut RelativeCursorPosition,
    )>,
    parents: Query<&ChildOf>,
) {
    let dessus = noeuds
        .iter()
        .filter(|(_, _, v, n, bloque, r)| *bloque && r.cursor_over && v.get() && n.display != Display::None)
        .max_by_key(|x| x.1.0)
        .map(|x| (x.1.0, parents.root_ancestor(x.0)));
    let Some((rang, racine)) = dessus else { return };
    for (e, i, _, _, _, mut r) in &mut noeuds {
        if r.cursor_over && i.0 < rang && parents.root_ancestor(e) != racine {
            r.cursor_over = false;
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

/// Allure des bascules de la barre : journal des alertes et menus, ouverts ou non.
#[allow(clippy::type_complexity)]
fn bascules(
    journal: Res<alertes::Journal>,
    menu: Res<barre::MenuOuvert>,
    mut boutons: Query<
        (Option<&barre::BoutonMenu>, &mut Node, &mut BackgroundColor, &mut BorderColor),
        Or<(With<alertes::BoutonJournal>, With<barre::BoutonMenu>)>,
    >,
) {
    if !journal.is_changed() && !menu.is_changed() {
        return;
    }
    for (m, mut n, mut f, mut b) in &mut boutons {
        let ouvert = m.map_or(journal.ouvert, |m| menu.0 == Some(m.0));
        allure(ouvert, &mut n, &mut f, &mut b);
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
        *annuaire = Annuaire(Some((m, v.centre.tile)), terrain.prochaine_maree(v.centre.tile, m * 60_000));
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
    // La météo, et la vue des zombies quand la nuit ou le temps la réduit (A-11).
    let mut ciel = if s.horloge.is_some() { crate::ciel::resume(&s.meteo) } else { String::new() };
    if let (Some(ms), Some(v), Some(c)) = (s.heure(0.0), &vue.0, &s.catalogue)
        && let Some(d) = beta1_common::geodesie::geo_de(v.centre)
            .and_then(|g| crate::ciel::vue_des_zombies(ms, g, &s.meteo, c.zombies()))
    {
        ciel.push_str(&format!(" · les zombies voient à {}", crate::commandement::distance(d)));
    }
    for mut t in &mut meteo {
        maj(&mut t, ciel.clone());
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
            if let Some(l) = liaison_en_clair(s.liaison) {
                v.push_str(&format!(" · {l}"));
            }
            if reprise > 0 {
                v.push_str(&format!(" · données saturées, reprise dans {reprise} s"));
            }
            if let Some(e) = &donnees.0.erreur {
                v.push_str(&format!(" · {e}"));
            }
            (v, if ralenti || s.liaison >= NiveauLiaison::ProcheRalenti { KO } else { DOUX })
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

/// Ce que le joueur lit quand son lien ne suit plus (H-05), et ce qui ralentit alors ; rien tant qu'il suit.
fn liaison_en_clair(niveau: NiveauLiaison) -> Option<&'static str> {
    Some(match niveau {
        NiveauLiaison::Libre => return None,
        NiveauLiaison::LointainRalenti => "liaison lente : la carte se met à jour moins souvent",
        NiveauLiaison::TilesUneAUne => "liaison lente : la carte et le terrain arrivent moins vite",
        NiveauLiaison::ProcheRalenti => "liaison saturée : tout arrive moins souvent, sauf vos ordres et les alertes",
        NiveauLiaison::Engorgee => "liaison engorgée : un état par seconde, vos ordres et les alertes d'abord",
    })
}

/// Largeur d'un bouton d'ordre (px) : le plus long nom (« Approvisionner ») y tient, en
/// OpenDyslexic aussi.
const LARGEUR_ORDRE: f32 = 148.0;
/// Largeur du panneau des ordres (px) : quatre boutons, leurs écarts, ses marges et ses filets.
const LARGEUR_ORDRES: f32 = 4.0 * LARGEUR_ORDRE + 3.0 * 8.0 + 32.0;

/// Où sont les unités `numeros` sur la carte et le globe, dans le territoire de la première.
fn positions_de(positions: &[beta1_common::protocol::PositionVue], numeros: &[u32]) -> Vec<beta1_common::geo::Pos> {
    let mut v: Vec<_> = positions.iter().filter(|p| numeros.contains(&p.numero)).map(|p| p.pos()).collect();
    if let Some(zone) = v.first().map(|p| p.tile.zone()) {
        v.retain(|p| p.tile.zone() == zone);
    }
    v
}

/// La caméra suit les unités suivies : son point visé glisse vers leur centre.
#[allow(clippy::too_many_arguments)]
pub(crate) fn suivre(
    mut changements: MessageReader<ChangerSuivi>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    mut suivi: ResMut<Suivi>,
    (vue, mut viser): (Res<VueRes>, MessageWriter<crate::app::Viser>),
    mut hauteur: ResMut<HauteurVisee>,
    globe: Res<crate::app::GlobeRes>,
    ex: Res<crate::app::Extrapolees>,
    cinema: Option<Res<crate::cinema::Cinema>>,
    temps: Res<Time>,
) {
    // Changements envoyés par la caméra, la minicarte, le cinéma : avant de suivre.
    for c in changements.read() {
        suivi.0.clone_from(&c.0);
    }
    let (Some(numeros), Some(v)) = (&suivi.0, &vue.0) else {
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
    // Navires et trains suivis : à leur position dessinée.
    let navires: Vec<beta1_common::geo::Pos> = sel
        .connues
        .navires(&s.navires)
        .iter()
        .filter(|n| numeros.contains(&n.numero))
        .map(|n| ex.position(n.numero).unwrap_or(n.pos))
        .chain(
            s.trains.iter().filter(|t| numeros.contains(&t.numero)).map(|t| ex.position(t.numero).unwrap_or(t.pos())),
        )
        .collect();
    let en_mer = commandement::milieu(&navires);
    let en_vol = commandement::milieu(&munitions.iter().map(|m| m.0).collect::<Vec<_>>());
    // Suivies d'une alerte lointaine : la caméra va d'abord où elles sont, et les voit.
    let de_loin = || commandement::milieu(&positions_de(&s.positions, numeros));
    // À l'impact, la munition disparaît : le suivi s'arrête, la caméra reste sur le point d'impact.
    let Some(but) = commandement::centre(&choix, &unites, &aeronefs).or(en_mer).or(en_vol).or_else(de_loin) else {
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
    viser.write(crate::app::Viser::centre(match cinema {
        Some(c) if c.actif => crate::cinema::glisser(v.centre, but, temps.delta_secs()),
        _ => but,
    }));
}

/// Bouton Navette. Un avion de transport choisi (`largage`) : la liste de ce qu'il largue. Un navire choisi (`porteur`), ou
/// celui où sont posés les hélicoptères choisis : c'est lui qu'on vide, reste à dire où. Sinon, un clic le désigne.
fn navette(
    sel: &SelectionRes,
    saisie: &mut saisie::SaisieOrdre,
    s: &crate::state::ClientState,
    (porteur, largage): (Option<u32>, bool),
    toast: &mut impl Annoncer,
) {
    if largage {
        return chargement::ouvrir_largage(saisie, toast);
    }
    let (aeronefs, flotte) = (sel.connues.aeronefs(&s.aeronefs), sel.connues.navires(&s.navires));
    let c = s.catalogue.as_ref();
    let helicos = commandement::navires::heliporteurs(&sel.selection, &aeronefs, c);
    let seuls = commandement::navires::engins(&sel.selection, &flotte, c).is_empty();
    let sous_eux = || commandement::navires::navire_sous(&helicos, &aeronefs).filter(|_| seuls);
    if let Some(n) = porteur.or_else(sous_eux) {
        return transborder(sel, saisie, s, n, toast);
    }
    saisie.abandonner();
    saisie.transborder = saisie::Transbordement::Navire;
    toast.montrer("Navette : cliquez sur le navire à vider (Échap : annuler)".to_owned());
}

/// Navire d'une navette choisi : reste à désigner la grève, ou la zone de dépose, s'il y a des engins ou des hélicoptères
/// pour le vider.
pub(crate) fn transborder(
    sel: &SelectionRes,
    saisie: &mut saisie::SaisieOrdre,
    s: &crate::state::ClientState,
    navire: u32,
    toast: &mut impl Annoncer,
) {
    let (navires, c) = (sel.connues.navires(&s.navires), s.catalogue.as_ref());
    let aeronefs = sel.connues.aeronefs(&s.aeronefs);
    let (engins, helicos) = commandement::navires::passeurs(navire, &sel.selection, (&navires, &aeronefs), c);
    // Des hélicoptères choisis seuls, vers un navire sans pont : ses engins ne partent pas à leur place.
    let sans_pont = helicos.is_empty()
        && !commandement::navires::heliporteurs(&sel.selection, &aeronefs, c).is_empty()
        && commandement::navires::engins(&sel.selection, &navires, c).is_empty();
    saisie.abandonner();
    if sans_pont || engins.is_empty() && helicos.is_empty() {
        toast.montrer(if sans_pont {
            "Héliportage : ce navire n'a pas de pont d'envol.".to_owned()
        } else {
            "Navette : aucun engin de débarquement libre près de ce navire. Choisissez des engins, puis clic droit sur lui."
                .to_owned()
        });
        return;
    }
    // Le navire qui porte ses engins compte pour eux.
    let portes = navires.iter().find(|x| x.numero == navire).map_or(0, |x| usize::from(x.embarcations));
    let n = if engins.contains(&navire) { engins.len() - 1 + portes } else { engins.len() };
    saisie.transborder = saisie::Transbordement::Plage(navire);
    let h = helicos.len();
    saisie.engins = engins.into_iter().chain(helicos).collect();
    let s = |n: usize| if n > 1 { "s" } else { "" };
    let (engins, helicos) = (format!("{n} engin{}", s(n)), format!("{h} hélicoptère{}", s(h)));
    toast.montrer(match (n, h) {
        (_, 0) => format!("Navette de {engins} : cliquez sur la grève où débarquer (Échap : annuler)"),
        (0, _) => format!("Héliportage par {helicos} : cliquez sur le point à terre où déposer (Échap : annuler)"),
        _ => format!("Navette de {engins} et {helicos} : cliquez sur la grève où débarquer (Échap : annuler)"),
    });
}

/// Navire où montent les unités choisies, à terre loin de tout port : reste à désigner la grève où des engins de
/// débarquement viendront les prendre, ou le point à terre où ce seront des hélicoptères (G-06).
pub(crate) fn rembarquer(
    sel: &SelectionRes,
    saisie: &mut saisie::SaisieOrdre,
    s: &crate::state::ClientState,
    navire: u32,
    toast: &mut impl Annoncer,
) {
    let (navires, aeronefs) = (sel.connues.navires(&s.navires), sel.connues.aeronefs(&s.aeronefs));
    let (engins, helicos) =
        commandement::navires::passeurs(navire, &sel.selection, (&navires, &aeronefs), s.catalogue.as_ref());
    saisie.abandonner();
    let ou = match (engins.is_empty(), helicos.is_empty()) {
        (true, true) => {
            toast.montrer("Rembarquer : aucun engin de débarquement libre près de ce navire.".to_owned());
            return;
        }
        (false, true) => "la grève où les engins",
        (true, false) => "le point à terre où les hélicoptères",
        (false, false) => "la grève où les engins et les hélicoptères",
    };
    saisie.transborder = saisie::Transbordement::Greve(navire);
    saisie.engins = engins.into_iter().chain(helicos).collect();
    toast.montrer(format!("Rembarquer : cliquez sur {ou} viendront les prendre (Échap : annuler)"));
}

/// Ordre Débarquer donné à un navire qu'on a choisi seul. À quai, il met à terre ceux qu'il porte ; ailleurs, il met
/// ses engins à l'eau ; s'il n'en a plus à bord, ses unités ne descendent que par une navette : elle commence (rend
/// vrai).
pub(crate) fn debarquer_navire(
    sel: &SelectionRes,
    saisie: &mut saisie::SaisieOrdre,
    (s, accostages): (&crate::state::ClientState, &Accostages),
    toast: &mut impl Annoncer,
) -> bool {
    let Some(n) = navire_a_debarquer(sel, s, accostages) else { return false };
    transborder(sel, saisie, s, n, toast);
    true
}

/// Navire choisi seul, sans embarcations à lui ni personne à mettre à quai, dont l'ordre Débarquer se fait par une navette
/// d'engins ([`transborder`]).
pub(crate) fn navire_a_debarquer(
    sel: &SelectionRes,
    s: &crate::state::ClientState,
    accostages: &Accostages,
) -> Option<u32> {
    let (navires, c) = (sel.connues.navires(&s.navires), s.catalogue.as_ref());
    let n = commandement::navires::porteur(&sel.selection, &navires, c).filter(|_| sel.selection.0.len() == 1)?;
    let ailleurs = |x: &NavireVue| x.embarcations == 0 && !(x.unites > 0 && accostages.a_quai(n));
    navires.iter().any(|x| x.numero == n && ailleurs(x)).then_some(n)
}

/// Barre d'ordres : état des boutons, info-bulle, clics.
#[allow(clippy::too_many_arguments)]
fn ordres(
    connection: Option<NonSend<Connection>>,
    (state, accostages): (Res<StateRes>, Res<Accostages>),
    (sel, mut saisie): (Res<SelectionRes>, ResMut<saisie::SaisieOrdre>),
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
    // Navires choisis : ils rejoignent, tiennent, débarquent et patrouillent ; les trains, sans patrouiller.
    let navires: Vec<u32> =
        sel.connues.navires(&s.navires).iter().map(|n| n.numero).filter(|n| sel.selection.0.contains(n)).collect();
    let (flotte, trains) = (sel.connues.navires(&s.navires), s.trains_parmi(&sel.selection.0));
    let engins = !commandement::navires::engins(&sel.selection, &flotte, c).is_empty();
    let porteur = commandement::navires::porteur(&sel.selection, &flotte, c);
    // Un avion de transport choisi sans engin : le bouton Navette est celui du largage.
    let largage = !engins
        && porteur.is_none()
        && aeronefs.iter().any(|a| sel.selection.0.contains(&a.numero) && commandement::largueur(c, a.genre));
    // Choisies de loin, sur la carte ou le globe, ou en haute mer : elles rejoignent et tiennent.
    let proches = unites.iter().map(|u| u.numero).chain(aeronefs.iter().map(|a| a.numero)).chain(navires.clone());
    let proches = proches.chain(trains.iter().copied());
    let lointaines = crate::selection::lointaines(&sel.selection, proches, &s.de_loin());
    let mut survol = None;
    // La liste des lots couvre la barre : ni survol ni clic au travers.
    let couverte = saisie.choisir_lot || saisie.fret.is_some();
    let cargo = !crate::fret::cargos(s, &sel.selection.0).is_empty();
    let vient = |n: &NavireVue| accostages.envoie_les_prendre(n.numero, &sel.selection, (&flotte, &aeronefs), c);
    let on_y_monte = || accostages.ouverts().next().is_some() || flotte.iter().any(vient);
    let a_quai = unites.iter().any(|u| sel.selection.0.contains(&u.numero)) && on_y_monte();
    let en_soute = crate::transport::a_portee(s, &sel.selection, &unites);
    let canon = c.is_some_and(|c| !crate::soutes::canons(c, &flotte, &sel.selection.0).is_empty());
    for (b, r, mut fond, mut bord) in &mut boutons {
        let dessus = r.cursor_over() && !couverte;
        let ok = match b.0 {
            Ordre::Rejoindre | Ordre::Tenir | Ordre::Debarquer | Ordre::Patrouiller if !navires.is_empty() => Ok(()),
            Ordre::Rejoindre | Ordre::Tenir | Ordre::Debarquer if !trains.is_empty() => Ok(()),
            Ordre::Transborder if engins || porteur.is_some() => Ok(()),
            Ordre::Charger if cargo => Ok(()),
            Ordre::Embarquer if a_quai || en_soute => Ok(()),
            Ordre::MissionDeFeu if canon => Ok(()),
            Ordre::Rejoindre | Ordre::Tenir | Ordre::Securiser if !lointaines.is_empty() => Ok(()),
            o => commandement::possible(o, &sel.selection, &unites, &aeronefs, c),
        };
        let vise = (saisie.viser == Some(b.0))
            || (saisie.decontaminer && b.0 == Ordre::Decontaminer)
            || (saisie.transvaser && b.0 == Ordre::Charger)
            || (saisie.transborder != crate::interface::saisie::Transbordement::Non && b.0 == Ordre::Transborder)
            || (patrouillage.actif && patrouillage.pose == patrouille::Pose::Circuit && b.0 == Ordre::Patrouiller)
            || (patrouillage.actif && patrouillage.pose == patrouille::Pose::Frappe && b.0 == Ordre::Frapper)
            || (patrouillage.actif && patrouillage.pose == patrouille::Pose::Largage && b.0 == Ordre::Larguer)
            || (saisie.largage || patrouillage.actif && patrouillage.pose == patrouille::Pose::Navette)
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
        let voulu = survol.filter(|_| *a == Affichage::Commandement).map(|(o, ok)| bulle_ordre(o, ok, largage));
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
        Ordre::Rejoindre | Ordre::Embarquer | Ordre::Approvisionner | Ordre::Securiser => {
            viser(&mut saisie, o, &mut toast);
        }
        Ordre::Decontaminer => decontaminer(&mut saisie, &mut toast),
        Ordre::Transborder => navette(&sel, &mut saisie, s, (porteur, largage), &mut toast),
        Ordre::Charger if cargo => fret::ouvrir(&mut saisie, s, &sel, &mut toast),
        Ordre::Charger => chargement::ouvrir(&mut saisie, &mut toast),
        Ordre::Ravitailler => chargement::ouvrir_ravitailler(&mut saisie, &mut toast),
        Ordre::Patrouiller => patrouillage.commencer(&mut toast),
        Ordre::Frapper => patrouillage.commencer_frappe(&mut toast),
        Ordre::Larguer => patrouillage.commencer_largage(&ALarguer::de(s, &sel), &mut toast),
        Ordre::MissionDeFeu => patrouillage.commencer_feu(&mut toast),
        Ordre::Tenir | Ordre::Debarquer => {
            let Some(connection) = connection else { return };
            if s.status != ConnectionStatus::Connected {
                return;
            }
            if o == Ordre::Debarquer && debarquer_navire(&sel, &mut saisie, (s, &accostages), &mut toast) {
                return;
            }
            let ordres = if o == Ordre::Tenir {
                vec![(sel.selection.numeros(), Consigne::Tenir)]
            } else {
                let mut n = sel.selection.contenants(&unites, &aeronefs);
                n.extend(navires.iter().chain(&trains).copied());
                n.sort_unstable();
                vec![(n, Consigne::Debarquer)]
            };
            envoyer(&connection, ordres, formation_choisie(s, &sel), &mut toast);
        }
    }
}

/// Bulle d'aide d'un bouton d'ordre survolé : pourquoi il est refusé, ou comment le donner.
/// `largage` : un avion de transport choisi, dont la navette est celle du largage.
fn bulle_ordre(o: Ordre, ok: Result<(), &str>, largage: bool) -> String {
    let texte = ok.err().unwrap_or_else(|| crate::encyclopedie::aide_ordre(o, largage));
    // La navette de largage a son nom (sa barre d'ordres dit « Navette »).
    let nom = if largage && o == Ordre::Transborder { "Navette de largage" } else { o.nom() };
    format!("{nom} — {texte}")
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
    toast: &mut impl Annoncer,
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
    (sel, mut choisir): (Res<SelectionRes>, MessageWriter<crate::app::Choisir>),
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
    // Choisies ici, puis envoyées à la sélection : l'ordre d'essai part avec elles.
    let mut choisie = SelectionRes { textes: sel.textes.clone(), ..default() };
    choisie.selection.0 = proches.into_iter().take(combien).map(|(_, k)| k).collect();
    // `LBDF_ECHELON=k` : puis k échelons au-dessus (D-01), comme k appuis sur E.
    let echelons: usize = std::env::var("LBDF_ECHELON").ok().and_then(|k| k.parse().ok()).unwrap_or(0);
    for _ in 0..echelons {
        if let Some(f) = state.0.organigramme.superieure(&choisie.selection.0) {
            choisie.selection.0 = state.0.organigramme.unites(f);
        }
    }
    choisir.write(crate::app::Choisir { unites: choisie.selection.0.clone(), oublier_batiment: false });
    fait.1 = true;
    let d: Vec<f32> =
        std::env::var("LBDF_REJOINDRE").unwrap_or_default().split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if let ([dx, dy], Some(connection), Some(c)) =
        (d.as_slice(), connection, commandement::centre(&choisie.selection, &state.0.unites, &state.0.aeronefs))
    {
        let formation = formation_choisie(&state.0, &choisie);
        envoyer(
            &connection,
            vec![(choisie.selection.numeros(), Consigne::Rejoindre { but: c.offset([*dx, *dy]) })],
            formation,
            &mut toast,
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    /// Un nœud sous le curseur, au rang `rang` de la pile.
    fn noeud(rang: u32) -> impl Bundle {
        let r = RelativeCursorPosition { cursor_over: true, normalized: None };
        (Node::default(), InheritedVisibility::VISIBLE, ComputedStackIndex(rang), r)
    }

    #[test]
    fn un_clic_ne_traverse_pas_un_panneau() {
        let mut w = World::new();
        // Un bandeau et son bouton ; par-dessus, un panneau et sa ligne ; plus haut, une bulle.
        let bandeau = w.spawn((noeud(1), Bloque)).id();
        let options = w.spawn((noeud(2), ChildOf(bandeau))).id();
        let panneau = w.spawn((noeud(5), Bloque)).id();
        let ligne = w.spawn((noeud(6), ChildOf(panneau))).id();
        // Dans la même arborescence, dessiné avant : pas couvert.
        let colonne = w.spawn(noeud(4)).id();
        w.entity_mut(panneau).insert(ChildOf(colonne));
        let bulle = w.spawn(noeud(9)).id();
        // Caché : il ne couvre rien.
        let menu = w.spawn((noeud(12), Bloque)).id();
        w.entity_mut(menu).insert(InheritedVisibility::HIDDEN);
        w.run_system_once(couvrir).unwrap();
        let sur = |e| w.get::<RelativeCursorPosition>(e).unwrap().cursor_over;
        assert_eq!([bandeau, options].map(sur), [false, false]);
        assert_eq!([colonne, panneau, ligne, bulle].map(sur), [true; 4]);
    }

    #[test]
    fn sans_panneau_dessus_les_boutons_repondent() {
        let mut w = World::new();
        let bandeau = w.spawn((noeud(1), Bloque)).id();
        let options = w.spawn((noeud(2), ChildOf(bandeau))).id();
        // Un panneau fermé (sans affichage) ne couvre rien.
        let ferme = w.spawn((noeud(5), Bloque)).id();
        w.get_mut::<Node>(ferme).unwrap().display = Display::None;
        w.run_system_once(couvrir).unwrap();
        assert!([bandeau, options].iter().all(|e| w.get::<RelativeCursorPosition>(*e).unwrap().cursor_over));
    }
}
