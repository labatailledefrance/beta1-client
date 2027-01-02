//! Menu d'options (Bevy UI) : graphismes et effets du rendu, un réglage à la fois, volumes du son par
//! catégorie, accessibilité ([`crate::accessibilite`], C-08) et touches du clavier
//! réattribuables (clic sur une case, puis la touche voulue). Ouvert par le bouton
//! « Options » du bandeau ou par Échap quand rien n'est en cours (sinon Échap annule
//! d'abord ce qui l'est), et par le menu principal. En partie, il propose « Quitter vers le
//! menu » et le téléchargement d'un département ([`super::telechargement`]) ; au menu,
//! « Vider le cache ». Le même panneau montre les crédits, ouverts par le menu principal
//! seulement (F-04) : le projet, ses données, les œuvres tierces de `ATTRIBUTIONS.md`, page
//! par page, sur un seul écran. Les réglages s'appliquent tout de suite et sont gardés dans
//! les préférences (fichiers `graphismes`, `sons`, `accessibilite` et `touches`), au jeu
//! comme dans l'éditeur. La logique pure est dans [`crate::options`]
//! et [`crate::accessibilite`].

use bevy::ecs::system::SystemParam;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::{ButtonState, InputSystems};
use bevy::light::DirectionalLightShadowMap;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode};

use super::patrouille::Patrouillage;
use super::{Bloque, Suivi};
use crate::accessibilite::{Accessibilite, CAMERA, ECHELLE};
use crate::chargement::jeu_ouvert;
use crate::charte::*;
use crate::cinema::Cinema;
use crate::commandement::Ordre;
use crate::credits::{self, Oeuvre};
use crate::lancement::{Mode, ServeurRes};
use crate::options::effets::Effet;
use crate::options::elements::{Element, Elements};
use crate::options::reglages::{self, Regler, ReglerTouche};
use crate::options::{
    ARBRES, Action, CARTES_OMBRES, Graphismes, PAR_ACTION, PAS_ECHELLE, PAS_NUIT, RELIEF, Touches, VOLUME_PAS, Volumes,
    attribuable,
};
use crate::polices::Polices;
use crate::prechargement::{Prechargement, PrechargementPlugin};
use crate::reseau::Requetes;

mod elements;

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

impl Credits {
    /// Pages de la liste, une au moins.
    fn pages(&self) -> usize {
        self.oeuvres.as_ref().map_or(1, |o| o.len().div_ceil(PAR_PAGE).max(1))
    }
}

#[derive(Clone, Copy)]
struct ReqCredits;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Onglet {
    #[default]
    Graphismes,
    Effets,
    Son,
    /// Échelle et présence de chaque élément de l'écran de jeu ([`elements`]).
    Interface,
    Accessibilite,
    Touches,
    /// En partie seulement ([`super::telechargement`]).
    Donnees,
    Credits,
}

/// Un curseur de volume du menu « Son ».
#[derive(Clone, Copy, PartialEq, Eq)]
enum Curseur {
    General,
    Effets,
    Ambiance,
    Interface,
    Alertes,
}

impl Curseur {
    const TOUS: [Curseur; 5] =
        [Curseur::General, Curseur::Effets, Curseur::Ambiance, Curseur::Interface, Curseur::Alertes];

    fn nom(self) -> &'static str {
        match self {
            Curseur::General => "Volume général",
            Curseur::Effets => "Effets",
            Curseur::Ambiance => "Ambiance",
            Curseur::Interface => "Interface",
            Curseur::Alertes => "Alertes",
        }
    }

    fn note(self, v: &Volumes) -> &'static str {
        match self {
            Curseur::General if v.general == 0 => "son coupé",
            Curseur::General => "à zéro : tout le son coupé",
            Curseur::Effets => "tirs, explosions, zombies, moteurs",
            Curseur::Ambiance => "vent, mer, pluie, oiseaux, incendies, musique",
            Curseur::Interface => "clics, ordres donnés, discussion",
            Curseur::Alertes => "nouvelles alertes, votes, signaux des joueurs",
        }
    }

    fn valeur(self, v: &mut Volumes) -> &mut u8 {
        match self {
            Curseur::General => &mut v.general,
            Curseur::Effets => &mut v.effets,
            Curseur::Ambiance => &mut v.ambiance,
            Curseur::Interface => &mut v.interface,
            Curseur::Alertes => &mut v.alertes,
        }
    }

    fn changer(self, v: &mut Volumes, sens: i32) {
        let x = self.valeur(v);
        *x = (i32::from(*x) + sens * i32::from(VOLUME_PAS)).clamp(0, 100) as u8;
    }
}

/// Un réglage du menu « Accessibilité ».
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReglageAcces {
    Dyslexie,
    Daltonisme,
    Echelle,
    Contraste,
    Camera,
    Epilepsie,
}

impl ReglageAcces {
    const TOUS: [ReglageAcces; 6] = [
        ReglageAcces::Dyslexie,
        ReglageAcces::Daltonisme,
        ReglageAcces::Echelle,
        ReglageAcces::Contraste,
        ReglageAcces::Camera,
        ReglageAcces::Epilepsie,
    ];

    fn nom(self) -> &'static str {
        match self {
            ReglageAcces::Dyslexie => "Police pour la dyslexie",
            ReglageAcces::Daltonisme => "Daltonisme",
            ReglageAcces::Echelle => "Échelle de l'interface",
            ReglageAcces::Contraste => "Contraste élevé",
            ReglageAcces::Camera => "Vitesse de la caméra",
            ReglageAcces::Epilepsie => "Mode épilepsie",
        }
    }

    fn valeur(self, a: &Accessibilite) -> String {
        let oui = |b: bool| if b { "Oui" } else { "Non" }.to_owned();
        match self {
            ReglageAcces::Dyslexie => oui(a.dyslexie),
            ReglageAcces::Daltonisme => a.daltonisme.nom().to_owned(),
            ReglageAcces::Echelle => format!("{} %", a.echelle),
            ReglageAcces::Contraste => oui(a.contraste),
            ReglageAcces::Camera => format!("{} %", a.camera),
            ReglageAcces::Epilepsie => oui(a.epilepsie),
        }
    }

    fn note(self, a: &Accessibilite, dyslexie_absente: bool) -> &'static str {
        match self {
            ReglageAcces::Dyslexie if a.dyslexie && dyslexie_absente => "police absente des données de ce serveur",
            ReglageAcces::Dyslexie => "OpenDyslexic dans tous les textes",
            ReglageAcces::Daltonisme if a.daltonisme == crate::accessibilite::Daltonisme::Aucun => {
                "filtre plein écran et couleurs de la carte"
            }
            ReglageAcces::Daltonisme => "filtre plein écran ; carte : vue contrôle, alertes, calques, lieux",
            ReglageAcces::Echelle if a.facteur_interface() > crate::accessibilite::echelle_ui() + 0.001 => {
                "limitée par la taille de la fenêtre"
            }
            ReglageAcces::Echelle => "panneaux, menus, étiquettes de la carte",
            ReglageAcces::Contraste => "panneaux opaques, texte sur fond uni, contours",
            ReglageAcces::Camera => "au plus : clavier, molette, vols",
            ReglageAcces::Epilepsie => "tirs, explosions et feux sans éclair",
        }
    }

    fn changer(self, a: &mut Accessibilite, sens: i32) {
        match self {
            ReglageAcces::Dyslexie => a.dyslexie = !a.dyslexie,
            ReglageAcces::Daltonisme => a.daltonisme = a.daltonisme.autre(sens),
            ReglageAcces::Echelle => a.echelle = (i32::from(a.echelle) + sens * i32::from(ECHELLE.2)).max(0) as u16,
            ReglageAcces::Contraste => a.contraste = !a.contraste,
            ReglageAcces::Camera => a.camera = (i32::from(a.camera) + sens * i32::from(CAMERA.2)).max(0) as u8,
            ReglageAcces::Epilepsie => a.epilepsie = !a.epilepsie,
        }
        *a = a.borne();
    }
}

/// Une ligne à curseur du menu : un réglage graphique, un effet, un volume, l'échelle d'un élément de l'interface, un
/// réglage d'accessibilité.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ligne {
    Graphisme(Reglage),
    Effet(Effet),
    Son(Curseur),
    Element(Element),
    Acces(ReglageAcces),
}

/// Un réglage graphique du menu.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reglage {
    Echelle,
    Matieres,
    Pixel,
    TaillePixel,
    Nuages,
    Fumees,
    Nuit,
    Ombres,
    CarteOmbres,
    Cascades,
    Relief,
    Finesse,
    Lointain,
    Batiments,
    Detail,
    Arbres,
    Mobilier,
    Modeles,
    Textures,
    Vsync,
    PleinEcran,
}

impl Reglage {
    const TOUS: [Reglage; 21] = [
        Reglage::Echelle,
        Reglage::Matieres,
        Reglage::Pixel,
        Reglage::TaillePixel,
        Reglage::Nuages,
        Reglage::Fumees,
        Reglage::Nuit,
        Reglage::Ombres,
        Reglage::CarteOmbres,
        Reglage::Cascades,
        Reglage::Relief,
        Reglage::Finesse,
        Reglage::Lointain,
        Reglage::Batiments,
        Reglage::Detail,
        Reglage::Arbres,
        Reglage::Mobilier,
        Reglage::Modeles,
        Reglage::Textures,
        Reglage::Vsync,
        Reglage::PleinEcran,
    ];

    fn nom(self) -> &'static str {
        match self {
            Reglage::Echelle => "Résolution du monde",
            Reglage::Matieres => "Matières des surfaces",
            Reglage::Finesse => "Finesse du relief",
            Reglage::Pixel => "Passe pixel art",
            Reglage::TaillePixel => "Taille du pixel",
            Reglage::Nuages => "Nuages en volume",
            Reglage::Fumees => "Fumée des incendies en volume",
            Reglage::Nuit => "Clarté de la nuit",
            Reglage::Ombres => "Ombres",
            Reglage::CarteOmbres => "Carte d'ombres",
            Reglage::Cascades => "Cascades d'ombres",
            Reglage::Relief => "Distance du relief",
            Reglage::Lointain => "Relief lointain",
            Reglage::Batiments => "Bâtiments jusqu'à",
            Reglage::Detail => "Détail des bâtiments",
            Reglage::Arbres => "Distance des arbres",
            Reglage::Mobilier => "Mobilier des rues",
            Reglage::Modeles => "Détail des modèles",
            Reglage::Textures => "Textures des modèles",
            Reglage::Vsync => "Synchronisation verticale",
            Reglage::PleinEcran => "Plein écran",
        }
    }

    /// Valeur affichée.
    fn valeur(self, g: &Graphismes) -> String {
        let oui = |b: bool| if b { "Oui" } else { "Non" }.to_owned();
        let km = |x: f32| format!("{} km", x.to_string().replace('.', ","));
        match self {
            Reglage::Echelle => format!("{} %", g.echelle),
            Reglage::Matieres => if g.matieres { "Détaillées" } else { "Unies" }.to_owned(),
            Reglage::Finesse => ["Grossière", "Moyenne", "Fine"][usize::from(g.finesse.min(2))].to_owned(),
            Reglage::Pixel => oui(g.pixel),
            Reglage::TaillePixel => format!("{} px", g.taille_pixel),
            Reglage::Nuages => oui(g.nuages),
            Reglage::Fumees => oui(g.fumees),
            Reglage::Nuit => format!("{} %", g.nuit),
            Reglage::Ombres => oui(g.ombres),
            Reglage::CarteOmbres => format!("{} px", g.carte_ombres),
            Reglage::Cascades => g.cascades.to_string(),
            Reglage::Relief => km(g.relief),
            Reglage::Lointain => oui(g.lointain),
            Reglage::Batiments => km(g.batiments_km()),
            Reglage::Detail if g.detail == 0 => oui(false),
            Reglage::Detail => format!("{} m", g.detail_m()),
            Reglage::Arbres => km(g.arbres),
            Reglage::Mobilier if g.mobilier == 0 => oui(false),
            Reglage::Mobilier => format!("{} m", g.mobilier_m()),
            Reglage::Modeles => ["Simplifiés", "Réduits", "Détaillés"][usize::from(g.modeles.min(2))].to_owned(),
            Reglage::Textures => ["Quart", "Moitié", "Entières"][usize::from(g.textures.min(2))].to_owned(),
            Reglage::Vsync => oui(g.vsync),
            Reglage::PleinEcran => oui(g.plein_ecran),
        }
    }

    /// Note à côté du réglage : ce qui le coupe, ou ce qu'il coûte.
    fn note(self, g: &Graphismes) -> &'static str {
        match self {
            Reglage::Echelle if g.echelle < 100 && g.echelle_du_monde() == 100 => {
                "sans effet avec nuages, fumée, occlusion ou halo"
            }
            Reglage::Echelle => "moins : bien plus rapide, plus gros pixels ; textes nets",
            Reglage::Matieres => "unies : sans texture, bien plus rapide ; au prochain lancement",
            Reglage::Finesse => "moins : plus rapide, sol moins juste sous les unités",
            Reglage::Pixel if !crate::pixel::active() => "coupée par LBDF_PIXEL",
            Reglage::TaillePixel if !g.pixel => "sans effet : passe coupée",
            Reglage::TaillePixel => "plus gros : plus rétro, moins lisible",
            Reglage::Nuages if !g.nuages => "peints sur le ciel, sans ombre au sol",
            Reglage::Fumees if !g.fumees => "de près seulement",
            Reglage::Nuit => "à l'écran : les unités n'y voient pas mieux",
            Reglage::CarteOmbres | Reglage::Cascades if !g.ombres => "sans effet : ombres coupées",
            Reglage::CarteOmbres => "plus grande : plus nettes, plus coûteuses",
            Reglage::Cascades => "plus : plus nettes de loin",
            Reglage::Relief if g.lointain => "au-delà : le relief lointain",
            Reglage::Relief => "au-delà : la carte",
            Reglage::Lointain => "montagnes et côtes jusqu'à 128 km, par temps clair",
            Reglage::Batiments => "au plus la distance du relief",
            Reglage::Detail => "au-delà : façades simplifiées",
            Reglage::Mobilier => "lampadaires, bancs, feux, panneaux",
            Reglage::Modeles => "véhicules, soldats, zombies, arbres ; constructions au prochain lancement",
            Reglage::Textures => "moins : moins de mémoire graphique ; au prochain lancement",
            Reglage::Vsync if crate::mesure::active() => "coupée par LBDF_MESURE",
            _ => "",
        }
    }

    /// Change le réglage d'un cran (`sens` : -1 ou +1).
    fn changer(self, g: &mut Graphismes, sens: i32) {
        let pas = |v: f32, (_, _, p): (f32, f32, f32)| v + p * sens as f32;
        match self {
            Reglage::Echelle => g.echelle = (i32::from(g.echelle) + sens * i32::from(PAS_ECHELLE)).clamp(0, 100) as u8,
            Reglage::Matieres => g.matieres = !g.matieres,
            Reglage::Finesse => g.finesse = (i32::from(g.finesse) + sens).clamp(0, 2) as u8,
            Reglage::Pixel => g.pixel = !g.pixel,
            Reglage::TaillePixel => g.taille_pixel = (i32::from(g.taille_pixel) + sens).max(1) as u8,
            Reglage::Nuages => g.nuages = !g.nuages,
            Reglage::Fumees => g.fumees = !g.fumees,
            Reglage::Nuit => g.nuit = (i32::from(g.nuit) + sens * i32::from(PAS_NUIT)).clamp(0, 100) as u8,
            Reglage::Ombres => g.ombres = !g.ombres,
            Reglage::CarteOmbres => {
                let rang = |t: usize| CARTES_OMBRES.iter().position(|&c| c == t);
                let k = rang(g.carte_ombres).or(rang(Graphismes::default().carte_ombres)).unwrap_or(0) as i32;
                g.carte_ombres = CARTES_OMBRES[(k + sens).clamp(0, CARTES_OMBRES.len() as i32 - 1) as usize];
            }
            Reglage::Cascades => g.cascades = (i32::from(g.cascades) + sens).clamp(1, 4) as u8,
            Reglage::Relief => g.relief = pas(g.relief, RELIEF),
            Reglage::Lointain => g.lointain = !g.lointain,
            Reglage::Batiments => g.batiments = (i32::from(g.batiments) + sens).clamp(1, 3) as u8,
            Reglage::Detail => g.detail = (i32::from(g.detail) + sens).clamp(0, 3) as u8,
            Reglage::Arbres => g.arbres = pas(g.arbres, ARBRES),
            Reglage::Mobilier => g.mobilier = (i32::from(g.mobilier) + sens).clamp(0, 3) as u8,
            Reglage::Modeles => g.modeles = (i32::from(g.modeles) + sens).clamp(0, 2) as u8,
            Reglage::Textures => g.textures = (i32::from(g.textures) + sens).clamp(0, 2) as u8,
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
    Moins(Ligne),
    Plus(Ligne),
    /// Case d'un élément de l'interface : le montre ou le cache.
    Montrer(Element),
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
/// Onglets : hors de ce qui défile.
#[derive(Component)]
struct OngletsMenu;
#[derive(Component)]
pub(super) struct ContenuMenu;
#[derive(Component)]
struct MessageMenu;
#[derive(Component)]
struct TitreMenu;
#[derive(Component)]
pub(super) struct BoutonsMenu;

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
        crate::options::publier(reglages::brancher::<Graphismes>(app));
        crate::accessibilite::publier(reglages::brancher::<Accessibilite>(app));
        reglages::brancher::<Volumes>(app);
        reglages::brancher_touches(app);
        app.insert_resource(UiScale(1.0))
            .init_resource::<Menu>()
            .add_systems(Update, (appliquer, super::acces::appliquer))
            .add_systems(PostUpdate, super::acces::contraster.before(bevy::ui::UiSystems::Prepare));
        if self.jeu {
            reglages::brancher::<Elements>(app);
            // Les clics du menu après ceux du jeu (qui ne tournent pas menu ouvert) : un clic
            // qui ferme le menu ne retombe pas sur un bouton du jeu dessous. Avant les polices.
            app.add_plugins(PrechargementPlugin)
                .init_resource::<Credits>()
                .insert_non_send(Requetes::<ReqCredits>::new())
                .add_systems(Startup, (poser, essai))
                .add_systems(
                    PreUpdate,
                    echap
                        .after(InputSystems)
                        .before(reglages::Application)
                        .run_if(jeu_ouvert.or_eager(crate::lancement::au_menu)),
                )
                .add_systems(Update, charger_credits)
                .add_systems(
                    PostUpdate,
                    (cliquer, elements::tirer, super::telechargement::cliquer, capturer, dessiner, etiquettes)
                        .chain()
                        .before(crate::charte::apply_font),
                );
        }
    }
}

/// Condition des clics du jeu : ni le menu ni l'écran des tutoriels ne le couvre (`cursor_over` ne voit pas ce qui recouvre
/// un nœud : sans elle, un clic dans le menu irait aussi au bouton du jeu dessous).
pub fn menu_ferme(m: Res<Menu>, tutoriels: Option<Res<super::tutoriels::lecture::Lecture>>) -> bool {
    !m.ouvert && !tutoriels.is_some_and(|t| t.ouvert)
}

/// Le menu est ouvert.
pub fn menu_ouvert(m: Res<Menu>) -> bool {
    m.ouvert
}

/// Touche d'une commande, dans le style des touches de l'interface, qui suit les réglages.
pub fn touche_action(a: Action, t: &str) -> impl Bundle {
    (
        Node { padding: UiRect::axes(px(4), px(0)), ..default() },
        BackgroundColor(TOUCHE),
        children![(Text::new(t), Style::Texte(16.0), TextColor(ENCRE), EtiquetteAction(a))],
    )
}

/// Action de la touche d'un ordre (Rejoindre, Embarquer ou Se poser : le clic droit).
pub fn action_ordre(o: Ordre) -> Option<Action> {
    match o {
        Ordre::Rejoindre | Ordre::Embarquer | Ordre::Approvisionner | Ordre::Transborder => None,
        Ordre::Decoller | Ordre::SePoser => None,
        Ordre::Tenir => Some(Action::Tenir),
        Ordre::Monter => Some(Action::Monter),
        Ordre::Debarquer => Some(Action::Debarquer),
        Ordre::Patrouiller => Some(Action::Patrouiller),
        Ordre::Frapper => Some(Action::Frapper),
        Ordre::MissionDeFeu => Some(Action::MissionDeFeu),
        Ordre::Larguer => Some(Action::Larguer),
        Ordre::Charger => Some(Action::Charger),
        Ordre::Decharger => Some(Action::Decharger),
        Ordre::Ravitailler => Some(Action::Ravitailler),
        Ordre::Decontaminer => Some(Action::Decontaminer),
        Ordre::Securiser => Some(Action::Securiser),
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

/// Applique les réglages graphiques quand ils changent (la passe pixel art lit le sien) : distances,
/// ombres, fenêtre (au jeu seulement : l'éditeur garde la sienne).
fn appliquer(
    g: Res<Graphismes>,
    mode: Res<Mode>,
    carte_ombres: Option<ResMut<DirectionalLightShadowMap>>,
    mut fenetres: Query<&mut Window, With<PrimaryWindow>>,
    mut fait: Local<bool>,
) {
    if *fait && !g.is_changed() {
        return;
    }
    *fait = true;
    crate::options::publier(&g);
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
/// (ordre en saisie, élément à poser, patrouille, parcours, suivi, combat filmé, menu de la barre, fenêtre du contenu : Échap les annule
/// d'abord).
#[allow(clippy::too_many_arguments)]
pub(super) fn echap(
    clavier: Res<ButtonInput<KeyCode>>,
    mut menu: ResMut<Menu>,
    mut touches: MessageWriter<ReglerTouche>,
    saisie: Res<crate::interface::saisie::SaisieOrdre>,
    pose: Res<crate::constructions::Pose>,
    (patrouillage, trace): (Res<Patrouillage>, Res<super::parcours::Trace>),
    (suivi, cinema): (Res<Suivi>, Res<Cinema>),
    (barre, fenetre, affichage): (Res<super::barre::MenuOuvert>, Res<super::fenetre::Fenetre>, Res<super::Affichage>),
    ciblage: Option<Res<super::dissuasion::Ciblage>>,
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
        let en_cours = saisie.en_saisie()
            || saisie.choisir_lot
            || saisie.fret.is_some()
            || fenetre.ouverte.is_some()
            || saisie.choisir_depot
            // Gardé en main sous un autre affichage, un outil ne fait rien, et Échap ne l'ôte pas.
            || (*affichage == super::Affichage::Construction && pose.outil != crate::constructions::Outil::Aucun)
            || ciblage.is_some_and(|c| c.actif())
            || patrouillage.actif
            || trace.en_cours()
            || suivi.0.is_some()
            || cinema.combat
            || barre.0.is_some();
        if !en_cours {
            ouvrir(&mut menu, &mut touches);
        }
    }
}

/// Ouvre les options (graphismes), depuis le menu principal.
pub fn ouvrir_options(menu: &mut Menu, touches: &mut MessageWriter<ReglerTouche>) {
    ouvrir(menu, touches);
    menu.onglet = Onglet::Graphismes;
}

/// Ouvre les crédits, depuis le menu principal : un seul écran, sans onglets.
pub fn ouvrir_credits(menu: &mut Menu, touches: &mut MessageWriter<ReglerTouche>) {
    ouvrir(menu, touches);
    menu.onglet = Onglet::Credits;
    menu.page = 0;
}

fn ouvrir(menu: &mut Menu, touches: &mut MessageWriter<ReglerTouche>) {
    menu.ouvert = true;
    menu.capture = None;
    menu.message = String::new();
    touches.write(ReglerTouche::Bloquer(true));
}

fn fermer(menu: &mut Menu, touches: &mut MessageWriter<ReglerTouche>) {
    menu.ouvert = false;
    menu.capture = None;
    menu.message = String::new();
    touches.write(ReglerTouche::Bloquer(false));
}

/// Ce que le menu change : chaque réglage s'applique et s'enregistre chez lui.
#[derive(SystemParam)]
struct Reglages<'w> {
    graphismes: Res<'w, Graphismes>,
    volumes: Res<'w, Volumes>,
    acces: Res<'w, Accessibilite>,
    elements: elements::ReglagesElements<'w>,
    regler_graphismes: MessageWriter<'w, Regler<Graphismes>>,
    regler_volumes: MessageWriter<'w, Regler<Volumes>>,
    regler_acces: MessageWriter<'w, Regler<Accessibilite>>,
    touches: MessageWriter<'w, ReglerTouche>,
}

impl Reglages<'_> {
    /// Change la ligne d'un cran.
    fn changer(&mut self, l: Ligne, sens: i32) {
        match l {
            Ligne::Graphisme(r) => {
                let mut g = *self.graphismes;
                r.changer(&mut g, sens);
                self.regler_graphismes.write(Regler(g));
            }
            Ligne::Effet(e) => {
                let mut g = *self.graphismes;
                g.effets.mettre(e, !g.effets.a(e));
                self.regler_graphismes.write(Regler(g));
            }
            Ligne::Son(c) => {
                let mut v = *self.volumes;
                c.changer(&mut v, sens);
                self.regler_volumes.write(Regler(v));
            }
            Ligne::Element(e) => self.elements.changer(e, sens),
            Ligne::Acces(r) => {
                let mut a = *self.acces;
                r.changer(&mut a, sens);
                self.regler_acces.write(Regler(a));
            }
        }
    }

    /// Remet par défaut les réglages de l'onglet.
    fn par_defaut(&mut self, onglet: Onglet) {
        match onglet {
            Onglet::Graphismes => {
                let effets = self.graphismes.effets;
                self.regler_graphismes.write(Regler(Graphismes { effets, ..Graphismes::default() }));
            }
            Onglet::Effets => {
                let effets = Graphismes::default().effets;
                self.regler_graphismes.write(Regler(Graphismes { effets, ..*self.graphismes }));
            }
            Onglet::Son => {
                self.regler_volumes.write(Regler(Volumes::default()));
            }
            Onglet::Interface => self.elements.retablir(),
            Onglet::Accessibilite => {
                self.regler_acces.write(Regler(Accessibilite::default()));
            }
            Onglet::Touches => {
                self.touches.write(ReglerTouche::ParDefaut);
            }
            Onglet::Donnees | Onglet::Credits => {}
        }
    }
}

/// Clics : bouton « Options » du bandeau, puis tout ce qui se clique dans le menu.
#[allow(clippy::too_many_arguments)]
fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    chargement: Res<crate::chargement::ChargementRes>,
    bouton: Query<&RelativeCursorPosition, With<BoutonOptions>>,
    clics: Query<(&Clic, &RelativeCursorPosition, &InheritedVisibility)>,
    mut menu: ResMut<Menu>,
    credits: Res<Credits>,
    mut reglages: Reglages,
    mut sortie: MessageWriter<AppExit>,
) {
    if !souris.just_pressed(MouseButton::Left) {
        return;
    }
    // Les clics du menu principal passent par son plugin : ici, seulement le menu d'options.
    if !menu.ouvert {
        if chargement.0.ferme && bouton.iter().any(RelativeCursorPosition::cursor_over) {
            ouvrir(&mut menu, &mut reglages.touches);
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
            menu.page = if suivante { (menu.page + 1).min(credits.pages() - 1) } else { menu.page.saturating_sub(1) };
        }
        Clic::Case(a, case) => {
            menu.capture = Some((a, case));
            menu.message = format!(
                "« {} », touche {} : appuyez sur une touche (Retour arrière : vider, Échap : annuler).",
                a.nom(),
                case + 1
            );
        }
        Clic::Moins(l) => reglages.changer(l, -1),
        Clic::Plus(l) => reglages.changer(l, 1),
        Clic::Montrer(e) => reglages.elements.basculer(e),
        Clic::ParDefaut if matches!(menu.onglet, Onglet::Donnees | Onglet::Credits) => {}
        Clic::ParDefaut => {
            reglages.par_defaut(menu.onglet);
            menu.capture = None;
            menu.message = "Réglages par défaut remis.".to_owned();
        }
        Clic::Fermer => fermer(&mut menu, &mut reglages.touches),
        Clic::Quitter => {
            sortie.write(AppExit::Success);
        }
        Clic::QuitterVersMenu => {
            info!("quitter vers le menu");
            crate::app::relancer_et_fermer(&crate::lancement::Relance::vers_menu(None), &mut sortie);
        }
        Clic::ViderCache => {
            let libere = crate::disque::vider();
            menu.message = format!("Cache vidé : {} Mo libérés (sauf les données du menu, en usage).", libere >> 20);
        }
    }
}

/// Touche attendue : la première pressée va à la case choisie ; une autre action qui l'avait la perd.
fn capturer(
    mut lues: MessageReader<KeyboardInput>,
    mut menu: ResMut<Menu>,
    touches: Res<Touches>,
    mut regler: MessageWriter<ReglerTouche>,
) {
    let pressees: Vec<KeyCode> =
        lues.read().filter(|e| e.state == ButtonState::Pressed && !e.repeat).map(|e| e.key_code).collect();
    let Some((a, case)) = menu.capture else { return };
    let Some(&k) = pressees.iter().find(|&&k| k != KeyCode::Escape) else { return };
    if k == KeyCode::Backspace {
        regler.write(ReglerTouche::Effacer(a, case));
        menu.message = format!("« {} » : case {} vidée.", a.nom(), case + 1);
    } else if attribuable(k) {
        let nom = touches.etiquette(k);
        regler.write(ReglerTouche::Donner(a, case, k));
        menu.message = match touches.clone().donner(a, case, k) {
            Some(b) => format!("« {nom} » va à « {} » ; « {} » ne l'a plus.", a.nom(), b.nom()),
            None => format!("« {nom} » va à « {} ».", a.nom()),
        };
    } else {
        menu.message = "Cette touche est réservée : choisissez-en une autre.".to_owned();
        return;
    }
    menu.capture = None;
}

/// Bouton du menu.
pub(super) fn bouton(clic: impl Component, libelle: String, largeur: f32, actif: bool) -> impl Bundle {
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

/// Essai (`LBDF_OPTIONS=graphismes`, `effets`, `son`, `interface`, `accessibilite`, `touches`, `donnees` ou `credits`) :
/// le menu ouvert dès le lancement, sur cet onglet.
fn essai(mut menu: ResMut<Menu>, mut touches: MessageWriter<ReglerTouche>) {
    let onglet = match std::env::var("LBDF_OPTIONS").as_deref() {
        Ok("graphismes") => Onglet::Graphismes,
        Ok("effets") => Onglet::Effets,
        Ok("son") => Onglet::Son,
        Ok("interface") => Onglet::Interface,
        Ok("accessibilite") => Onglet::Accessibilite,
        Ok("touches") => Onglet::Touches,
        Ok("donnees") => Onglet::Donnees,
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
            r.spawn(cartouche(Node { width: px(1060), max_height: percent(100), ..default() }))
                .insert(BackgroundColor(ENCRE))
                .with_children(|c| {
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
                        // Larges comme leur nom ; en OpenDyslexic, sur deux rangées.
                        let rangee = Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(6), ..default() };
                        i.spawn((OngletsMenu, Node { flex_shrink: 0.0, ..rangee }));
                        let lignes = Node { flex_direction: FlexDirection::Column, row_gap: px(7), ..default() };
                        super::defilement::poser_options(i, lignes, ContenuMenu);
                        i.spawn((MessageMenu, texte("", 18.0, AMI)));
                        i.spawn((
                            BoutonsMenu,
                            Node { column_gap: px(10), align_items: AlignItems::Center, flex_shrink: 0.0, ..default() },
                        ));
                    });
                });
        });
}

/// Message et titre du menu.
type TexteMenu = Or<(With<MessageMenu>, With<TitreMenu>)>;

/// Montre ou cache le menu, et refait son contenu quand l'état ou les réglages changent.
#[allow(clippy::too_many_arguments)]
fn dessiner(
    mut commands: Commands,
    menu: Res<Menu>,
    (touches, graphismes, credits): (Res<Touches>, Res<Graphismes>, Res<Credits>),
    (volumes, acces, polices): (Res<Volumes>, Res<Accessibilite>, Option<Res<Polices>>),
    mut racine: Query<&mut Node, With<RacineMenu>>,
    mut contenu: Query<(Entity, &mut ScrollPosition), With<ContenuMenu>>,
    (boutons, onglets): (Query<Entity, With<BoutonsMenu>>, Query<Entity, With<OngletsMenu>>),
    mut montre: Local<Option<(Onglet, usize)>>,
    mut textes: Query<(&mut Text, Has<TitreMenu>), TexteMenu>,
    serveur: Res<ServeurRes>,
    (prechargement, ici, elements): (Res<Prechargement>, super::telechargement::Ici, elements::Etat),
) {
    let polices_changees = polices.as_ref().is_some_and(|p| p.is_changed());
    if !(menu.is_changed()
        || touches.is_changed()
        || graphismes.is_changed()
        || credits.is_changed()
        || volumes.is_changed()
        || acces.is_changed()
        || (menu.onglet == Onglet::Donnees && prechargement.is_changed())
        || (menu.onglet == Onglet::Interface && elements.change())
        || polices_changees)
    {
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
    // Fermé, il ne garde rien : Bevy parcourt à chaque image les éléments cachés aussi.
    for e in contenu.iter().map(|c| c.0).chain(&boutons).chain(&onglets) {
        commands.entity(e).despawn_children();
    }
    if !menu.ouvert {
        return;
    }
    // Boutons du bas : selon qu'on est en partie, au menu principal, ou dans les crédits.
    if let Ok(b) = boutons.single() {
        commands.entity(b).with_children(|b| boutons_du_bas(b, menu.onglet, serveur.au_menu()));
    }
    // Les crédits n'ont pas d'onglets (ils ne s'ouvrent que du menu principal).
    if let Ok(o) = onglets.single()
        && !credits_seuls
    {
        commands.entity(o).with_children(|o| choix_de_l_onglet(o, menu.onglet, serveur.au_menu()));
    }
    let Ok((c, mut defilement)) = contenu.single_mut() else { return };
    // Une autre page se lit du haut.
    if montre.replace((menu.onglet, menu.page)) != Some((menu.onglet, menu.page)) {
        defilement.y = 0.0;
    }
    commands.entity(c).with_children(|c| match menu.onglet {
        Onglet::Graphismes => graphismes_(c, &graphismes),
        Onglet::Effets => effets_(c, &graphismes, acces.epilepsie),
        Onglet::Son => son_(c, &volumes),
        Onglet::Interface => elements::onglet(c, &elements),
        Onglet::Accessibilite => {
            acces_(c, &acces, polices.as_ref().is_some_and(|p| p.dyslexie_absente));
        }
        Onglet::Touches => touches_(c, &touches, menu.capture),
        Onglet::Donnees => super::telechargement::onglet(c, &prechargement, &ici),
        Onglet::Credits => credits_(c, &credits, menu.page),
    });
}

/// Boutons du bas, l'onglet `actuel` ouvert ; `au_menu` : pas encore en partie.
fn boutons_du_bas(b: &mut ChildSpawnerCommands, actuel: Onglet, au_menu: bool) {
    if !matches!(actuel, Onglet::Donnees | Onglet::Credits) {
        let mot = if actuel == Onglet::Interface { "Rétablir" } else { "Par défaut" };
        b.spawn(bouton(Clic::ParDefaut, mot.to_owned(), 0.0, false));
    }
    b.spawn(bouton(Clic::Fermer, "Fermer (Échap)".to_owned(), 0.0, false));
    b.spawn(Node { flex_grow: 1.0, ..default() });
    if au_menu {
        if actuel != Onglet::Credits {
            b.spawn(bouton(Clic::ViderCache, "Vider le cache".to_owned(), 0.0, false));
        }
    } else {
        b.spawn(bouton(Clic::QuitterVersMenu, "Quitter vers le menu".to_owned(), 0.0, false));
        b.spawn(bouton(Clic::Quitter, "Quitter le jeu".to_owned(), 0.0, false));
    }
}

/// Les onglets, `actuel` en évidence.
fn choix_de_l_onglet(o: &mut ChildSpawnerCommands, actuel: Onglet, au_menu: bool) {
    for (onglet, nom) in [
        (Onglet::Graphismes, "Graphismes"),
        (Onglet::Effets, "Effets"),
        (Onglet::Son, "Son"),
        (Onglet::Interface, "Interface utilisateur"),
        (Onglet::Accessibilite, "Accessibilité"),
        (Onglet::Touches, "Touches"),
        (Onglet::Donnees, "Données"),
    ] {
        if onglet == Onglet::Donnees && au_menu {
            continue;
        }
        o.spawn(bouton(Clic::Onglet(onglet), nom.to_owned(), 0.0, actuel == onglet));
    }
}

/// Demande `ATTRIBUTIONS.md` à la première ouverture de l'onglet Crédits.
fn charger_credits(
    menu: Res<Menu>,
    donnees: Res<crate::donnees::DonneesRes>,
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
    let pages = credits.pages();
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

/// Une ligne à curseur : nom, ‹, valeur, ›, note.
fn ligne(c: &mut ChildSpawnerCommands, nom: &str, valeur: String, note: &str, l: Ligne) {
    c.spawn(Node { column_gap: px(10), align_items: AlignItems::Center, ..default() }).with_children(|n| {
        n.spawn((Node { width: px(300), ..default() }, children![texte(nom, 19.0, PAPIER)]));
        n.spawn(bouton(Clic::Moins(l), "‹".to_owned(), 36.0, false));
        n.spawn((
            Node { width: px(130), justify_content: JustifyContent::Center, ..default() },
            children![texte(valeur, 19.0, PAPIER)],
        ));
        n.spawn(bouton(Clic::Plus(l), "›".to_owned(), 36.0, false));
        n.spawn(texte(note, 17.0, DOUX));
    });
}

/// Onglet Graphismes : un réglage par ligne, appliqué tout de suite.
fn graphismes_(c: &mut ChildSpawnerCommands, g: &Graphismes) {
    c.spawn(texte("Chaque réglage s'applique tout de suite.", 18.0, DOUX));
    for r in Reglage::TOUS {
        ligne(c, r.nom(), r.valeur(g), r.note(g), Ligne::Graphisme(r));
    }
}

/// Onglet Effets : un effet du rendu par ligne, allumé ou éteint.
fn effets_(c: &mut ChildSpawnerCommands, g: &Graphismes, epilepsie: bool) {
    c.spawn(texte("Si le jeu ralentit, éteignez d'abord les effets qui coûtent le plus.", 18.0, DOUX));
    for e in Effet::TOUS {
        let valeur = if g.effets.a(e) { "Oui" } else { "Non" }.to_owned();
        ligne(c, e.nom(), valeur, e.note(g.ombres, epilepsie), Ligne::Effet(e));
    }
}

/// Onglet Son : le volume général, puis un curseur par catégorie.
fn son_(c: &mut ChildSpawnerCommands, v: &Volumes) {
    c.spawn(texte("Chaque catégorie suit le volume général.", 18.0, DOUX));
    for k in Curseur::TOUS {
        let mut x = *v;
        let valeur = format!("{} %", *k.valeur(&mut x));
        ligne(c, k.nom(), valeur, k.note(v), Ligne::Son(k));
    }
}

/// Onglet Accessibilité : un réglage par ligne, au jeu comme dans l'éditeur.
fn acces_(c: &mut ChildSpawnerCommands, a: &Accessibilite, dyslexie_absente: bool) {
    c.spawn(texte("Ces réglages valent aussi dans l'éditeur de scénario.", 18.0, DOUX));
    for r in ReglageAcces::TOUS {
        ligne(c, r.nom(), r.valeur(a), r.note(a, dyslexie_absente), Ligne::Acces(r));
    }
}

/// Onglet Touches : deux colonnes d'actions, deux cases chacune.
fn touches_(c: &mut ChildSpawnerCommands, t: &Touches, capture: Option<(Action, usize)>) {
    c.spawn(texte("Cliquez sur une case, puis appuyez sur une touche.", 18.0, DOUX));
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
                                        (false, None) => String::new(),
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

#[cfg(test)]
mod essai;
