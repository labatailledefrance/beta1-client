//! La fenêtre du contenu (D-03, D-05, A-09) : la même pour des soldats, un véhicule, un navire, un bâtiment, un dépôt ou une
//! usine. Elle se déplace par sa barre de titre, qui dit ce qu'on regarde, se redimensionne par son coin et se ferme ; sa
//! place et sa taille sont gardées d'une partie à l'autre. Dedans, des tuiles : le modèle, qui tourne sous la souris, le nom
//! et la quantité. Ce qu'elle montre est dans [`crate::contenu`], la file d'une usine dans [`super::production`].
//!
//! Elle s'ouvre au clic sur un bâtiment, un dépôt ou une usine qui a un contenu, ou par le bouton « Contenu » ; elle suit
//! ensuite ce qui est choisi, jusqu'à ce qu'on la ferme.

use beta1_common::affichage::Affichage as DuMod;
use beta1_common::catalogue::{Catalogue, IdRessource};
use beta1_common::protocol::Sorte;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::cargaison::{Deplies, arbre};
use super::gabarit::Gabarit;
use super::renvois::mener;
use super::selection::{BoutonFiche, bouton_fiche};
use super::{Affichage, BANDEAU, BARRE, defilement, panneau, production};
use crate::apercus::{Sujet, vignette};
use crate::app::SelectionRes;
use crate::cargaison::{Chose, Geste, Tuile};
use crate::carte_lieux::{CarteLieux, Survole};
use crate::charte::*;
use crate::contenu::{self, Page, Partie, Quoi};
use crate::edifice::{Edifice, Monde};
use crate::options::elements::Element;
use crate::renvois::de_la_chose;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Préférence qui garde sa place et sa taille.
const CLE: &str = "fenetre";
/// Largeur et hauteur au moins (px).
const MIN: Vec2 = Vec2::new(340.0, 220.0);
/// Marge gardée entre elle et le bord de l'écran (px).
const BORD: f32 = 6.0;
/// Côté du coin qui la redimensionne (px).
const COIN: f32 = 18.0;
/// Largeur d'une tuile, et de son modèle (px).
pub(super) const TUILE: f32 = 148.0;
const VIGNETTE: f32 = 84.0;

/// La fenêtre : ce qu'elle montre, où elle est et sa taille (px d'interface).
#[derive(Resource, Debug, Clone, PartialEq)]
pub(crate) struct Fenetre {
    pub(crate) ouverte: Option<Quoi>,
    place: Vec2,
    taille: Vec2,
}

impl Default for Fenetre {
    fn default() -> Self {
        Fenetre { ouverte: None, place: Vec2::new(640.0, 90.0), taille: Vec2::new(500.0, 480.0) }
    }
}

impl Fenetre {
    /// Depuis les préférences ; illisible : où elle est d'abord.
    fn lire(texte: &str) -> Fenetre {
        let v: Vec<f32> =
            texte.split_whitespace().filter_map(|x| x.parse().ok()).filter(|x: &f32| x.is_finite()).collect();
        match v[..] {
            [x, y, l, h] => Fenetre { ouverte: None, place: Vec2::new(x, y), taille: Vec2::new(l, h) },
            _ => Fenetre::default(),
        }
    }

    fn ecrire(&self) -> String {
        let (p, t) = (self.place.round(), self.taille.round());
        format!("{} {} {} {}", p.x, p.y, t.x, t.y)
    }

    /// Sa place et sa taille, tout entière entre le bandeau et la barre d'un écran de `ecran` px.
    fn cadre(&self, ecran: Vec2) -> (Vec2, Vec2) {
        let haut = Vec2::new(BORD, BANDEAU + BORD);
        let bas = Vec2::new(ecran.x - BORD, ecran.y - BARRE - BORD);
        let taille = self.taille.max(MIN).min((bas - haut).max(Vec2::ONE));
        (self.place.min(bas - taille).max(haut).round(), taille.round())
    }
}

/// Le panneau, sa barre de titre, son nom, son bouton, son coin.
#[derive(Component)]
pub(super) struct PanneauFenetre;
#[derive(Component)]
pub(super) struct BarreTitre;
#[derive(Component)]
pub(super) struct TitreFenetre;
#[derive(Component)]
pub(super) struct FermerFenetre;
#[derive(Component)]
pub(super) struct CoinFenetre;
/// Combien y sont, et combien de places.
#[derive(Component)]
pub(super) struct PlacesFenetre;
/// Ce qui défile dedans.
#[derive(Component)]
pub(super) struct CorpsFenetre;

/// Ce que le joueur tire : la fenêtre, ou son coin ; et l'écart de la souris à ce qu'il tire.
#[derive(Debug, Clone, Copy)]
pub(super) enum Prise {
    Place(Vec2),
    Taille(Vec2),
}

/// Pose la fenêtre, fermée.
pub(super) fn poser(commands: &mut Commands) {
    let noeud = Node { position_type: PositionType::Absolute, display: Display::None, ..default() };
    let e = panneau(commands, noeud, (PanneauFenetre, Element::Listes, GlobalZIndex(7)));
    commands.entity(e).with_children(|p| {
        let corps = Node {
            width: percent(100),
            height: percent(100),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(8)),
            row_gap: px(6),
            ..default()
        };
        p.spawn(corps).with_children(|i| {
            let barre = Node {
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                column_gap: px(10),
                padding: UiRect::axes(px(8), px(3)),
                border: UiRect::bottom(px(1)),
                flex_shrink: 0.0,
                ..default()
            };
            i.spawn((
                BarreTitre,
                RelativeCursorPosition::default(),
                barre,
                BackgroundColor(ACTIF),
                BorderColor::all(TRAIT),
            ))
            .with_children(|t| {
                let nom = Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(0), ..default() };
                t.spawn(nom).with_child((TitreFenetre, titre("", 21.0)));
                t.spawn((
                    FermerFenetre,
                    RelativeCursorPosition::default(),
                    Node { padding: UiRect::axes(px(10), px(2)), border: UiRect::all(px(1)), ..default() },
                    BackgroundColor(CADRE),
                    BorderColor::all(TRAIT),
                    children![texte("Fermer", 17.0, PAPIER)],
                ));
            });
            i.spawn((PlacesFenetre, texte("", 17.0, DOUX)));
            let liste = Node { flex_direction: FlexDirection::Column, row_gap: px(8), ..default() };
            defilement::poser_libre(i, liste, CorpsFenetre);
        });
        // Le coin, par-dessus : deux traits, qu'on tire.
        let coin = Node {
            position_type: PositionType::Absolute,
            right: px(0),
            bottom: px(0),
            width: px(COIN),
            height: px(COIN),
            border: UiRect { right: px(4), bottom: px(4), ..default() },
            ..default()
        };
        p.spawn((CoinFenetre, RelativeCursorPosition::default(), coin, BorderColor::all(TOUCHE)));
    });
}

/// Place et taille gardées d'une partie à l'autre.
pub(super) fn retrouver(mut f: ResMut<Fenetre>) {
    if let Some(t) = crate::dossiers::lire_pref(CLE) {
        *f = Fenetre { ouverte: f.ouverte, ..Fenetre::lire(&t) };
    }
}

/// Le bâtiment ou la construction qu'on vient d'ouvrir montre son contenu, s'il en a un ; l'usine dont on clique l'icône
/// aussi.
#[allow(clippy::too_many_arguments)]
pub(super) fn suivre(
    (a, sel, state): (Res<Affichage>, Res<SelectionRes>, Res<StateRes>),
    (terrain, lieux, survole): (Res<Terrain>, Res<CarteLieux>, Res<Survole>),
    (souris, clavier): (Res<ButtonInput<MouseButton>>, Res<ButtonInput<KeyCode>>),
    interface: Res<super::SourisSurInterface>,
    mut f: ResMut<Fenetre>,
    mut avant: Local<Option<Edifice>>,
) {
    let clic = souris.just_pressed(MouseButton::Left) && !interface.0 && !crate::renvois::alt(&clavier);
    if clic
        && matches!(*a, Affichage::Commandement | Affichage::Logistique)
        && let Some((k, _)) = survole.lieu()
        && let Some(cle) = lieux.site_du_lieu(&state.0, k)
    {
        f.ouverte = Some(Quoi::Site(cle));
    }
    let edifice = sel.edifice.filter(|_| sel.selection.0.is_empty());
    if *avant == edifice {
        return;
    }
    *avant = edifice;
    let (Some(e), Some(textes)) = (edifice, &state.0.textes) else { return };
    let m = Monde { s: &state.0, terrain: &terrain, lieux: &lieux, textes };
    // Le même site, ouvert par son icône : il y reste.
    let deja = contenu_du_site(m, e).is_some_and(|q| f.ouverte == Some(q));
    if !deja && contenu::a_un_contenu(m, e) {
        f.ouverte = Some(Quoi::Edifice(e));
    }
}

/// Le site qu'est cet édifice.
fn contenu_du_site(m: Monde, e: Edifice) -> Option<Quoi> {
    crate::edifice::site(m, e).map(Quoi::Site)
}

/// Fermer, déplacer, redimensionner.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn tirer(
    (souris, clavier): (Res<ButtonInput<MouseButton>>, Res<ButtonInput<KeyCode>>),
    (menu, saisie): (Res<super::barre::MenuOuvert>, Res<super::saisie::SaisieOrdre>),
    (fenetres, g): (Query<&Window>, Res<Gabarit>),
    mut f: ResMut<Fenetre>,
    mut panneau: Query<&mut Node, With<PanneauFenetre>>,
    (barre, coin): (
        Query<&RelativeCursorPosition, With<BarreTitre>>,
        Query<&RelativeCursorPosition, With<CoinFenetre>>,
    ),
    mut fermer: Query<(&RelativeCursorPosition, &mut BorderColor), With<FermerFenetre>>,
    mut prise: Local<Option<Prise>>,
) {
    // Échap défait d'abord ce qui se fait par-dessus.
    if clavier.just_pressed(KeyCode::Escape) && menu.0.is_none() && !saisie.en_saisie() && f.ouverte.is_some() {
        f.ouverte = None;
    }
    let mut sur_fermer = false;
    for (r, mut bord) in &mut fermer {
        sur_fermer |= r.cursor_over();
        bord.set_if_neq(BorderColor::all(if r.cursor_over() { PAPIER } else { TRAIT }));
    }
    let ecran = g.ecran(Element::Listes);
    let (place, taille) = f.cadre(ecran);
    let echelle = crate::accessibilite::echelle_de(Element::Listes);
    let curseur = fenetres.single().ok().and_then(|w| w.cursor_position()).map(|c| c / echelle);
    if souris.just_pressed(MouseButton::Left) && f.ouverte.is_some() {
        *prise = match curseur {
            _ if sur_fermer => {
                f.ouverte = None;
                None
            }
            Some(c) if coin.iter().any(|r| r.cursor_over()) => Some(Prise::Taille(place + taille - c)),
            Some(c) if barre.iter().any(|r| r.cursor_over()) => Some(Prise::Place(place - c)),
            _ => None,
        };
    }
    if let (Some(p), Some(c)) = (*prise, curseur) {
        let voulue = match p {
            Prise::Place(ecart) => Fenetre { place: c + ecart, taille, ..f.clone() },
            Prise::Taille(ecart) => Fenetre { place, taille: (c + ecart - place).max(MIN), ..f.clone() },
        };
        f.set_if_neq(voulue);
        if !souris.pressed(MouseButton::Left) {
            *prise = None;
            (f.place, f.taille) = f.cadre(ecran);
            crate::dossiers::ecrire_pref(CLE, &f.ecrire());
        }
    }
    let (place, taille) = f.cadre(ecran);
    let voulu = (px(place.x), px(place.y), px(taille.x), px(taille.y));
    for mut n in &mut panneau {
        if (n.left, n.top, n.width, n.height) != voulu {
            (n.left, n.top, n.width, n.height) = voulu;
        }
    }
}

/// Montre ce qu'on regarde, refait quand il change ; l'avancement d'une usine se met à jour à part
/// ([`production::avancer`]).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn montrer(
    mut commands: Commands,
    (f, state, sel, deplies): (Res<Fenetre>, Res<StateRes>, Res<SelectionRes>, Res<Deplies>),
    (terrain, lieux): (Res<Terrain>, Res<CarteLieux>),
    mut panneau: Query<&mut Node, With<PanneauFenetre>>,
    mut textes: Query<(&mut Text, Has<TitreFenetre>), Or<(With<TitreFenetre>, With<PlacesFenetre>)>>,
    corps: Query<Entity, With<CorpsFenetre>>,
    mut faite: Local<Option<(Quoi, Page)>>,
) {
    let (Ok(mut noeud), Ok(e)) = (panneau.single_mut(), corps.single()) else { return };
    let page = f.ouverte.zip(state.0.textes.as_ref()).and_then(|(quoi, t)| {
        let m = Monde { s: &state.0, terrain: &terrain, lieux: &lieux, textes: t };
        let mut p = contenu::page(m, &sel, quoi, &|porteur, n| deplies.ouvert(porteur, n))?;
        p.site = p.site.map(production::sans_avancement);
        Some((quoi, p))
    });
    let voulu = if page.is_some() { Display::Flex } else { Display::None };
    if noeud.display != voulu {
        noeud.display = voulu;
    }
    if page.is_none() || *faite == page {
        return;
    }
    *faite = page;
    let Some((_, page)) = &*faite else { return };
    for (mut t, est_titre) in &mut textes {
        let dit = if est_titre { &page.titre } else { &page.places };
        if t.0 != *dit {
            t.0.clone_from(dit);
        }
    }
    let du_jeu = state.0.catalogue.as_ref().map(|c| (c, state.0.affichage.as_ref()));
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        if let Some(s) = &page.site {
            production::file(l, s, du_jeu);
        }
        for p in &page.parties {
            partie(l, p, du_jeu);
        }
        if page.parties.is_empty() && page.site.is_none() {
            l.spawn(texte("Vide.", 18.0, DOUX));
        }
        if let Some(s) = &page.site {
            production::recettes(l, s, du_jeu);
        }
    });
}

/// De quoi trouver le modèle d'une chose.
pub(super) type DuJeu<'a> = Option<(&'a Catalogue, Option<&'a DuMod>)>;

fn partie(l: &mut ChildSpawnerCommands, p: &Partie, du_jeu: DuJeu) {
    let tete = Node { justify_content: JustifyContent::SpaceBetween, align_items: AlignItems::Center, ..default() };
    l.spawn(tete).with_children(|t| {
        t.spawn(titre(&p.titre, 19.0));
        if let Some((nom, g)) = &p.tous {
            bouton_fiche(t, nom, action(nom, g));
        }
    });
    for (t, mal) in &p.notes {
        l.spawn(texte(t.clone(), 17.0, if *mal { CUIVRE } else { DOUX }));
    }
    if !p.tuiles.is_empty() {
        l.spawn(grille()).with_children(|g| {
            for t in &p.tuiles {
                let mut e = g.spawn(cadre_de_tuile(if t.alerte { CUIVRE } else { TRAIT }));
                mener(&mut e, t.chose.map(de_la_chose));
                e.with_children(|c| tuile(c, t, du_jeu));
            }
        });
    }
    arbre(l, p.porteur, &p.arbre);
}

/// Des tuiles côte à côte, autant par rangée que la largeur en prend.
pub(super) fn grille() -> Node {
    Node { flex_wrap: FlexWrap::Wrap, column_gap: px(6), row_gap: px(6), ..default() }
}

/// Le cadre d'une tuile. Son modèle tourne quand le curseur est dessus.
pub(super) fn cadre_de_tuile(bord: Color) -> impl Bundle {
    (
        RelativeCursorPosition::default(),
        Node {
            width: px(TUILE),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            padding: UiRect::all(px(5)),
            border: UiRect::all(px(1)),
            row_gap: px(2),
            ..default()
        },
        BackgroundColor(CADRE),
        BorderColor::all(bord),
    )
}

/// Le modèle d'une chose ; à défaut, l'icône d'une ressource.
pub(super) fn image(c: &mut ChildSpawnerCommands, chose: Option<Chose>, du_jeu: DuJeu) {
    let Some((chose, (k, a))) = chose.zip(du_jeu) else { return };
    let sujet = match chose {
        Chose::Ressource(r) => Sujet::ressource(k, a, IdRessource(r)),
        Chose::Type(Sorte::Unite, g) => Sujet::unite(k, a, g),
        Chose::Type(Sorte::Aeronef, g) => Sujet::aeronef(k, a, g),
        Chose::Type(Sorte::Navire, g) => Sujet::navire(k, a, g),
        Chose::Type(Sorte::Train, g) => Sujet::train(k, g),
        Chose::Arme(g) => Sujet::arme(k, a, g),
    };
    match (sujet, chose) {
        (Some(s), _) => {
            c.spawn(vignette(s, VIGNETTE));
        }
        (None, Chose::Ressource(r)) => {
            if let Some(t) = k.ressource(IdRessource(r)) {
                c.spawn(crate::icones::noeud("ressources", &t.id, 32.0));
            }
        }
        _ => {}
    }
}

fn tuile(c: &mut ChildSpawnerCommands, t: &Tuile, du_jeu: DuJeu) {
    image(c, t.chose, du_jeu);
    c.spawn(texte(t.quantite.clone(), 19.0, if t.alerte { CUIVRE } else { PAPIER }));
    c.spawn(texte(t.nom.clone(), 16.0, PAPIER));
    if !t.detail.is_empty() {
        c.spawn(texte(t.detail.clone(), 15.0, if t.alerte { CUIVRE } else { DOUX }));
    }
    if !t.gestes.is_empty() {
        c.spawn(Node { justify_content: JustifyContent::Center, ..grille() }).with_children(|g| {
            for (nom, geste) in &t.gestes {
                bouton_fiche(g, nom, action(nom, geste));
            }
        });
    }
}

/// Ce que fait le bouton d'une tuile.
fn action(nom: &'static str, g: &Geste) -> BoutonFiche {
    match g {
        Geste::Ordres(v) => BoutonFiche::Ordres(v.clone(), nom),
        Geste::Choisir(v) => BoutonFiche::Choisir(v.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_fenetre_reste_entre_le_bandeau_et_la_barre() {
        let ecran = Vec2::new(1280.0, 720.0);
        let f =
            |x: f32, y: f32, l: f32, h: f32| Fenetre { ouverte: None, place: Vec2::new(x, y), taille: Vec2::new(l, h) };
        let (place, taille) = f(-50.0, 0.0, 100.0, 100.0).cadre(ecran);
        assert_eq!((place, taille), (Vec2::new(BORD, BANDEAU + BORD), MIN));
        let (place, taille) = f(5_000.0, 5_000.0, 500.0, 400.0).cadre(ecran);
        assert_eq!(place + taille, Vec2::new(1280.0 - BORD, 720.0 - BARRE - BORD));
        let (place, taille) = f(0.0, 0.0, 9_000.0, 9_000.0).cadre(ecran);
        assert!(place.y >= BANDEAU && place.y + taille.y <= 720.0 - BARRE && place.x + taille.x <= 1280.0);
    }

    #[test]
    fn elle_garde_sa_place() {
        let f = Fenetre { ouverte: None, place: Vec2::new(12.0, 80.0), taille: Vec2::new(600.0, 420.0) };
        assert_eq!(Fenetre::lire(&f.ecrire()), f);
        assert_eq!(Fenetre::lire("12 80"), Fenetre::default());
        assert_eq!(Fenetre::lire("12 NaN 80 3 x"), Fenetre::default());
    }
}
