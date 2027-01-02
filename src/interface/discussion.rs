//! Discussion des joueurs et signaux posés sur la carte (H-03), en haut à gauche : Entrée ouvre le champ, Entrée envoie,
//! Échap ferme. La touche « Signaler un lieu » pose un signal sous le curseur, avec un mot si l'on veut : tous le voient une
//! minute, de la vue de près au globe, et un clic sur sa ligne y mène. La logique pure est dans [`crate::discussion`].
//!
//! Comme la recherche ([`super::recherche`]), le champ prend le clavier : ce qu'on y tape ne donne ni ordre ni mouvement de
//! caméra.

use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::geo::Pos;
use beta1_common::protocol::{MAX_TEXTE, Parole};

use super::alertes::{Aller, Vers};
use super::gabarit::Gabarit;
use super::{Affichage, BANDEAU, Bloque, SourisSurInterface, SousBandeau, options};
use crate::annonces::{Annonce, Annoncer};
use crate::app::{GlobeRes, VueRes, point_sous};
use crate::charte::*;
use crate::discussion::{Debit, LUE, Pseudo, message, suite};
use crate::etiquettes::{ETIQUETTES, Noeuds, Regard, SorteEtiquettes};
use crate::options::elements::Element;
use crate::options::{Action, Touches};
use crate::reseau::Connection;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Largeur du champ, et des lignes au plus (px).
const LARGEUR: f32 = 440.0;
/// Bord gauche ; celui de l'affichage Dissuasion, dont le panneau est en haut à gauche (px).
const GAUCHE: f32 = 16.0;
const GAUCHE_DISSUASION: f32 = 424.0;
/// Lignes montrées au plus, le champ fermé puis ouvert.
const FERMEE: usize = 6;
const OUVERTE: usize = 14;
/// Le champ fermé, sous les panneaux ; ouvert, dessus.
const DESSOUS: i32 = -2;
const DESSUS: i32 = 9;
/// Lettres d'un signal montrées sur la carte : la discussion le dit en entier.
const SUR_LA_CARTE: usize = 60;
/// Rayon de l'anneau d'un signal (px), et jusqu'où s'étend celui qui en part, à chaque période (s).
const ANNEAU: f32 = 9.0;
const ONDE: f32 = 30.0;
const PERIODE: f32 = 1.5;

/// Ce qu'on écrit.
#[derive(Resource, Default)]
pub(super) struct Saisie {
    /// Le champ a le clavier.
    ouverte: bool,
    /// Gardé si le champ perd le clavier : on finira plus tard.
    texte: String,
    /// Lieu signalé, si c'est un signal.
    lieu: Option<Pos>,
    debit: Debit,
}

impl Saisie {
    /// Le joueur écrit.
    pub(super) fn ouverte(&self) -> bool {
        self.ouverte
    }

    /// Ouvre le champ, pour signaler `lieu` ou pour discuter.
    fn ouvrir(&mut self, lieu: Option<Pos>) {
        if lieu.is_some() || self.lieu.is_some() {
            self.texte.clear();
        }
        self.lieu = lieu;
        self.ouverte = true;
    }

    /// Ferme le champ, et oublie ce qui y était.
    fn fermer(&mut self) {
        self.texte.clear();
        self.lieu = None;
        self.ouverte = false;
    }

    fn taper(&mut self, c: &str) {
        let place = MAX_TEXTE.saturating_sub(self.texte.chars().count());
        self.texte.extend(c.chars().filter(|x| !x.is_control()).take(place));
    }

    /// Dit ce qui est écrit, à l'instant `maintenant` (s) ; ce qui ne part pas reste dans le champ.
    fn dire(&mut self, pseudo: &Pseudo, connection: Option<&Connection>, maintenant: f32, toast: &mut impl Annoncer) {
        let Some(m) = message(pseudo, &self.texte, self.lieu) else {
            self.fermer();
            return;
        };
        if !self.debit.prendre(maintenant) {
            toast.montrer("Trop de messages d'affilée : attendez un instant".to_owned());
        } else if connection.is_some_and(|c| c.send(&m.encode())) {
            self.fermer();
        } else {
            toast.montrer("Message non envoyé : pas de connexion".to_owned());
        }
    }
}

/// Le tout, la liste, le champ et son texte.
#[derive(Component)]
pub(super) struct Causerie;
#[derive(Component)]
pub(super) struct ListeParoles;
#[derive(Component)]
pub(super) struct ChampParole;
#[derive(Component)]
pub(super) struct TexteParole;

/// Ligne d'un signal : un clic y mène.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) struct LigneSignal(pub(super) Pos);

pub(super) fn poser(commands: &mut Commands) {
    let colonne = || Node {
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::FlexStart,
        row_gap: px(3),
        ..default()
    };
    let racine = Node {
        position_type: PositionType::Absolute,
        left: px(GAUCHE),
        top: px(BANDEAU + 12.0),
        width: px(LARGEUR),
        ..colonne()
    };
    commands.spawn((Causerie, Element::Discussion, SousBandeau(0.0), racine, GlobalZIndex(DESSOUS))).with_children(
        |c| {
            c.spawn((ListeParoles, colonne()));
            c.spawn((
                ChampParole,
                Bloque,
                RelativeCursorPosition::default(),
                Node {
                    width: percent(100),
                    padding: UiRect::axes(px(8), px(4)),
                    border: UiRect::all(px(1)),
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(ENCRE),
                BorderColor::all(AMI),
                children![(TexteParole, texte("", 18.0, PAPIER))],
            ));
            let aide = Node { padding: UiRect::axes(px(6), px(2)), column_gap: px(6), ..default() };
            c.spawn((aide, BackgroundColor(PANNEAU))).with_children(|a| {
                a.spawn(touche("Entrée"));
                a.spawn(texte("discuter", 16.0, DOUX));
                a.spawn(options::touche_action(Action::Signaler, "Q"));
                a.spawn(texte("signaler un lieu", 16.0, DOUX));
            });
        },
    );
}

/// Ce que vise le curseur.
#[derive(SystemParam)]
pub(super) struct Vise<'w, 's> {
    interface: Res<'w, SourisSurInterface>,
    vue: Res<'w, VueRes>,
    globe: Res<'w, GlobeRes>,
    terrain: Res<'w, Terrain>,
    fenetres: Query<'w, 's, &'static Window>,
    cameras: Query<'w, 's, (&'static Camera, &'static GlobalTransform)>,
}

impl Vise<'_, '_> {
    /// Le lieu sous le curseur ; `None` : il est sur un panneau, ou dans le ciel.
    fn lieu(&self) -> Option<Pos> {
        let c = self.fenetres.single().ok()?.cursor_position().filter(|_| !self.interface.0)?;
        point_sous(c, self.vue.0.as_ref()?, &self.globe, &self.terrain, &self.cameras)
    }
}

/// Ouvre le champ ; tant qu'il l'est, le clavier y va : les touches qu'il prend ne sont plus pressées pour le reste du jeu. Il
/// le rend quand le menu s'ouvre.
pub(super) fn clavier(
    mut lues: MessageReader<KeyboardInput>,
    mut pressees: ResMut<ButtonInput<KeyCode>>,
    (touches, menu, pseudo, temps): (Res<Touches>, Res<options::Menu>, Res<Pseudo>, Res<Time<Real>>),
    vise: Vise,
    connection: Option<NonSend<Connection>>,
    mut saisie: ResMut<Saisie>,
    mut toast: MessageWriter<Annonce>,
) {
    if menu.ouvert || !saisie.ouverte {
        lues.clear();
        if menu.ouvert {
            saisie.ouverte = false;
        } else if touches.juste(Action::Signaler, &pressees) {
            match vise.lieu() {
                Some(p) => saisie.ouvrir(Some(p)),
                None => toast.montrer("Signaler : mettez d'abord le curseur sur le lieu".to_owned()),
            }
        } else if pressees.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
            saisie.ouvrir(None);
        }
        return;
    }
    for e in lues.read().filter(|e| e.state == ButtonState::Pressed) {
        if !saisie.ouverte {
            break;
        }
        // Une touche tenue ne se répète que pour effacer : celle qui a ouvert le champ l'est peut-être encore.
        match (e.key_code, &e.logical_key) {
            (KeyCode::Backspace, _) | (_, Key::Backspace) => {
                saisie.texte.pop();
            }
            (KeyCode::Escape, _) => saisie.fermer(),
            (KeyCode::Enter | KeyCode::NumpadEnter, _) if !e.repeat => {
                saisie.dire(&pseudo, connection.as_deref(), temps.elapsed_secs(), &mut toast);
            }
            (_, Key::Space) if !e.repeat => saisie.taper(" "),
            (_, Key::Character(c)) if !e.repeat => saisie.taper(c),
            (KeyCode::Enter | KeyCode::NumpadEnter, _) | (_, Key::Space | Key::Character(_)) => {}
            // Les autres (F1 à F12, flèches) gardent leur rôle.
            _ => continue,
        }
        pressees.reset(e.key_code);
    }
}

/// Clic sur la ligne d'un signal : la vue y va ; ailleurs qu'au champ, il rend le clavier et garde ce qui y est écrit.
pub(super) fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    mut saisie: ResMut<Saisie>,
    mut aller: Aller,
    champ: Query<&RelativeCursorPosition, With<ChampParole>>,
    mut lignes: Query<(&LigneSignal, &RelativeCursorPosition, &mut BackgroundColor)>,
) {
    let mut vise = None;
    for (l, r, mut fond) in &mut lignes {
        let dessus = r.cursor_over();
        fond.set_if_neq(BackgroundColor(if dessus { ACTIF } else { PANNEAU }));
        if dessus {
            vise = Some(l.0);
        }
    }
    if !souris.just_pressed(MouseButton::Left) {
        return;
    }
    if let Some(p) = vise {
        aller.vers(Vers::Lieu(p));
    } else if saisie.ouverte && !champ.iter().any(|r| r.cursor_over()) {
        saisie.ouverte = false;
    }
}

/// Une ligne de la discussion.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Dite {
    numero: u32,
    auteur: String,
    couleur: Color,
    /// Ce qui suit le pseudo.
    suite: String,
    lieu: Option<Pos>,
}

impl From<&Parole> for Dite {
    fn from(p: &Parole) -> Dite {
        Dite { numero: p.numero, auteur: p.auteur.clone(), couleur: couleur(p), suite: suite(p), lieu: p.lieu }
    }
}

/// Couleur du pseudo de qui parle : la sienne ; l'administrateur n'en a pas.
fn couleur(p: &Parole) -> Color {
    if p.couleur == 0 { PAPIER } else { crate::joueurs::couleur(p.couleur) }
}

/// Les lignes à montrer : les dernières, ou celles qu'on vient de dire si le champ est fermé.
fn lignes(d: &crate::discussion::Discussion, tick: u64, ouverte: bool) -> Vec<Dite> {
    let (secondes, combien) = if ouverte { (u64::MAX / 1_000, OUVERTE) } else { (LUE, FERMEE) };
    let dites: Vec<&Parole> = d.recentes(tick, secondes).collect();
    dites[dites.len().saturating_sub(combien)..].iter().map(|p| Dite::from(*p)).collect()
}

/// Montre les paroles et le champ ; la liste est refaite quand elle change.
#[allow(clippy::type_complexity)]
pub(super) fn montrer(
    (state, saisie, a, g): (Res<StateRes>, Res<Saisie>, Res<Affichage>, Res<Gabarit>),
    mut commands: Commands,
    mut racine: Query<(&mut Node, &mut GlobalZIndex), With<Causerie>>,
    mut champ: Query<&mut Node, (With<ChampParole>, Without<Causerie>)>,
    mut ecrit: Query<&mut Text, With<TexteParole>>,
    liste: Query<Entity, With<ListeParoles>>,
    mut faites: Local<Vec<Dite>>,
) {
    let (Ok((mut n, mut z)), Ok(mut champ), Ok(mut ecrit), Ok(e)) =
        (racine.single_mut(), champ.single_mut(), ecrit.single_mut(), liste.single())
    else {
        return;
    };
    let dissuasion = g.rapport(Element::Dissuasion, Element::Discussion);
    let gauche = px(if *a == Affichage::Dissuasion { (GAUCHE_DISSUASION * dissuasion).round() } else { GAUCHE });
    if n.left != gauche {
        n.left = gauche;
    }
    z.set_if_neq(GlobalZIndex(if saisie.ouverte { DESSUS } else { DESSOUS }));
    let display = if saisie.ouverte { Display::Flex } else { Display::None };
    if champ.display != display {
        champ.display = display;
    }
    let quoi = if saisie.lieu.is_some() { "Signaler ce lieu (un mot si vous voulez) : " } else { "Dire à tous : " };
    ecrit.set_if_neq(Text(format!("{quoi}{}_", saisie.texte)));
    let voulues = lignes(&state.0.discussion, state.0.tick.unwrap_or_default(), saisie.ouverte);
    if *faites == voulues {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        for d in &voulues {
            let cadre = Node { max_width: px(LARGEUR), padding: UiRect::axes(px(6), px(1)), ..default() };
            let couleur = if d.lieu.is_some() { alerte() } else { PAPIER };
            let suite = (TextSpan::new(d.suite.clone()), Style::Texte(18.0), TextColor(couleur));
            let mut x = l.spawn((cadre, BackgroundColor(PANNEAU)));
            x.with_children(|c| {
                c.spawn(texte(d.auteur.clone(), 18.0, d.couleur)).with_child(suite);
            });
            if let Some(p) = d.lieu {
                x.insert((LigneSignal(p), Bloque, RelativeCursorPosition::default()));
            }
        }
    });
    *faites = voulues;
}

/// Étiquettes des signaux.
#[derive(Default)]
pub(super) struct Signaux;

impl SorteEtiquettes for Signaux {
    const DESSOUS: bool = false;
}

/// Ce que dit un signal sur la carte.
fn abrege(p: &Parole) -> String {
    let dit = if p.texte.is_empty() { p.auteur.clone() } else { format!("{} : {}", p.auteur, p.texte) };
    if dit.chars().count() <= SUR_LA_CARTE {
        return dit;
    }
    let debut: String = dit.chars().take(SUR_LA_CARTE - 1).collect();
    format!("{}…", debut.trim_end())
}

/// Montre les signaux de la dernière minute, et celui qu'on écrit : ce qu'ils disent, et l'anneau qui dit où, dont part une
/// onde.
pub(super) fn dessiner(
    (state, saisie, temps): (Res<StateRes>, Res<Saisie>, Res<Time>),
    (vue, globe, regard): (Res<VueRes>, Res<GlobeRes>, Regard),
    mut noeuds: Noeuds<Signaux>,
    mut gizmos: Gizmos,
) {
    let (Some(v), Some(taille)) = (&vue.0, regard.taille(Element::Etiquettes)) else { return };
    let s = &state.0;
    let recus = s.discussion.signaux(s.tick.unwrap_or_default());
    let mut signaux: Vec<(Pos, (String, Color))> = recus.map(|(p, lieu)| (lieu, (abrege(p), couleur(p)))).collect();
    signaux.drain(..signaux.len().saturating_sub(ETIQUETTES - 1));
    signaux.extend(saisie.lieu.filter(|_| saisie.ouverte).map(|p| (p, ("Signaler ce lieu".to_owned(), PAPIER))));
    let onde = (temps.elapsed_secs() / PERIODE).fract();
    let mut etiquettes = Vec::new();
    for (lieu, dit) in signaux {
        let ou = regard.point(lieu).and_then(|p| Some((p, regard.place(p, Element::Etiquettes)?)));
        let Some((p, place)) = ou else { continue };
        if place.cmplt(Vec2::ZERO).any() || place.cmpgt(taille).any() {
            continue;
        }
        etiquettes.push((place - Vec2::Y * (ANNEAU + 3.0), dit));
        // Le globe n'a pas de sol où tracer : l'étiquette dit où.
        if !globe.actif() {
            for (rayon, couleur) in
                [(ANNEAU, alerte()), (ANNEAU + (ONDE - ANNEAU) * onde, alerte().with_alpha(1.0 - onde))]
            {
                gizmos.circle(Isometry3d::from_translation(p), rayon * v.echelle, couleur);
            }
        }
    }
    noeuds.poser(&etiquettes, Clone::clone);
}

#[cfg(test)]
mod tests {
    use beta1_common::geo::TileId;

    use super::*;
    use crate::discussion::Discussion;

    const ICI: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0; 2] };

    fn parole(numero: u32, tick: u64, texte: &str) -> Parole {
        Parole { numero, tick, auteur: "Marin".into(), couleur: 1, texte: texte.into(), lieu: None }
    }

    #[test]
    fn fermee_les_dernieres_passent_ouverte_elles_restent() {
        let mut d = Discussion::default();
        d.recevoir((0..20).map(|n| parole(n, u64::from(n) * 20, "bonjour")).collect());
        let numeros = |tick, ouverte| lignes(&d, tick, ouverte).iter().map(|l| l.numero).collect::<Vec<_>>();
        assert_eq!(numeros(380, false), (14..20).collect::<Vec<_>>());
        assert_eq!(numeros(380 + 17 * 20, false), [17, 18, 19]);
        assert_eq!(numeros(1_000_000, false), [] as [u32; 0]);
        assert_eq!(numeros(1_000_000, true), (6..20).collect::<Vec<_>>());
    }

    #[test]
    fn un_brouillon_se_garde_pas_celui_d_un_signal() {
        let mut s = Saisie::default();
        s.ouvrir(None);
        s.taper("à deux\n");
        s.ouverte = false;
        s.ouvrir(None);
        assert_eq!(s.texte, "à deux");
        s.ouvrir(Some(ICI));
        assert_eq!((s.texte.as_str(), s.lieu), ("", Some(ICI)));
        s.taper("ici");
        s.ouvrir(None);
        assert_eq!((s.texte.as_str(), s.lieu), ("", None));
        s.taper(&"é".repeat(300));
        assert_eq!(s.texte.chars().count(), MAX_TEXTE);
    }

    #[test]
    fn un_signal_trop_long_s_abrege_sur_la_carte() {
        assert_eq!(abrege(&parole(1, 0, "")), "Marin");
        assert_eq!(abrege(&parole(1, 0, "un pont coupé")), "Marin : un pont coupé");
        let long = abrege(&parole(1, 0, &"mot ".repeat(40)));
        assert!(long.chars().count() <= SUR_LA_CARTE && long.ends_with('…'), "{long}");
    }
}
