//! Fenêtre de l'encyclopédie (D-04), ouverte par son bouton de la barre des affichages ou sa
//! touche (F7) : les rubriques en onglets, les entrées de la rubrique à gauche, la fiche de
//! l'entrée choisie à droite, avec son modèle qui tourne. Un nom précédé de « › » mène à sa
//! fiche ; « Retour » en revient. Alt + clic, partout ailleurs, y ouvre la fiche de ce qui est sous la souris
//! ([`crate::renvois`]). Le contenu des fiches est dans [`crate::encyclopedie`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::barre::{MenuBarre, MenuOuvert, PanneauMenu};
use super::defilement::{self, MARGE};
use super::renvois::Renvoi;
use super::{BARRE, SousBandeau, SurBarre, Toast, panneau};
use crate::apercus::grande_vue;
use crate::app::{SelectionRes, StateRes};
use crate::charte::*;
use crate::encyclopedie::{Entree, Fiche, Image, Livre, Rubrique, Section};
use crate::renvois::Consulter;

/// Largeurs de la fenêtre, de la liste des entrées et de la grande vue (px).
pub(super) const LARGEUR: f32 = 1040.0;
const LISTE: f32 = 260.0;
const VUE: f32 = 416.0;

/// Page ouverte ; gardée quand la fenêtre se ferme.
#[derive(Resource)]
pub(super) struct Page {
    rubrique: Rubrique,
    /// Entrée choisie ; `None` : la première de la rubrique.
    pub(super) entree: Option<Entree>,
    /// D'où l'on vient, par les liens des fiches.
    avant: Vec<Entree>,
}

impl Default for Page {
    fn default() -> Self {
        Page { rubrique: Rubrique::Unites, entree: None, avant: Vec::new() }
    }
}

/// Ce que fait un clic dans la fenêtre.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) enum Aller {
    /// Ouvrir une rubrique, à sa première entrée.
    Rubrique(Rubrique),
    /// Ouvrir une entrée de la liste.
    Entree(Entree),
    /// Suivre un lien d'une fiche.
    Lien(Entree),
    /// Revenir d'un lien.
    Retour,
}

impl Page {
    fn aller(&mut self, a: Aller) {
        match a {
            Aller::Rubrique(r) => *self = Page { rubrique: r, entree: None, avant: Vec::new() },
            Aller::Entree(e) => *self = Page { rubrique: e.rubrique, entree: Some(e), avant: Vec::new() },
            Aller::Lien(e) => {
                self.avant.extend(self.entree);
                (self.rubrique, self.entree) = (e.rubrique, Some(e));
            }
            Aller::Retour => {
                if let Some(e) = self.avant.pop() {
                    (self.rubrique, self.entree) = (e.rubrique, Some(e));
                }
            }
        }
    }
}

/// Liste des entrées de la rubrique.
#[derive(Component)]
pub(super) struct ListeEntrees;
/// Fiche de l'entrée choisie.
#[derive(Component)]
pub(super) struct ContenuFiche;

/// Fenêtre (à la création de l'interface), fermée.
pub(super) fn poser(commands: &mut Commands) {
    let noeud = Node {
        position_type: PositionType::Absolute,
        right: px(MARGE),
        // Du bandeau à la barre : chacune des deux colonnes défile.
        top: px(super::BANDEAU + MARGE),
        bottom: px(BARRE + MARGE),
        width: px(LARGEUR),
        display: Display::None,
        ..default()
    };
    let menu = MenuBarre::Encyclopedie;
    let e = panneau(commands, noeud, (PanneauMenu(menu), menu.element(), SousBandeau(0.0), SurBarre, GlobalZIndex(8)));
    // Longue à lire : opaque, rien du jeu ne passe sous le texte.
    commands.entity(e).insert(BackgroundColor(ENCRE)).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 8.0)).with_children(|i| {
            i.spawn(Node { justify_content: JustifyContent::SpaceBetween, ..default() }).with_children(|t| {
                t.spawn(titre("Encyclopédie", 24.0));
                t.spawn(bouton(Aller::Retour, "Retour", 18.0));
            });
            i.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: px(5), row_gap: px(5), ..default() }).with_children(
                |o| {
                    for r in Rubrique::TOUTES {
                        o.spawn(bouton(Aller::Rubrique(r), r.nom(), 18.0));
                    }
                },
            );
            let corps = Node { flex_grow: 1.0, flex_basis: px(0), min_height: px(0), column_gap: px(12), ..default() };
            i.spawn(corps).with_children(|c| {
                let colonne = || Node { flex_direction: FlexDirection::Column, ..default() };
                c.spawn(Node { width: px(LISTE), flex_shrink: 0.0, ..colonne() }).with_children(|g| {
                    defilement::poser_libre(g, Node { row_gap: px(2), ..colonne() }, ListeEntrees);
                });
                c.spawn(Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(0), ..colonne() }).with_children(|d| {
                    defilement::poser_libre(d, Node { row_gap: px(10), ..colonne() }, ContenuFiche);
                });
            });
        });
    });
}

fn bouton(a: Aller, nom: &str, taille: f32) -> impl Bundle {
    (
        a,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(8), px(1)), border: UiRect::all(px(1)), flex_shrink: 0.0, ..default() },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![texte(nom.to_owned(), taille, PAPIER)],
    )
}

/// Alt + clic : ouvre la fenêtre à la fiche demandée ; déjà ouverte, « Retour » revient à celle qu'on lisait.
pub(super) fn consulter(
    mut demandes: MessageReader<Consulter>,
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    (mut page, mut ouvert): (ResMut<Page>, ResMut<MenuOuvert>),
    mut toast: ResMut<Toast>,
) {
    let Some(Consulter(demandee)) = demandes.read().last().copied() else { return };
    let (Some(c), Some(textes)) = (&state.0.catalogue, &sel.textes) else { return };
    let livre = Livre { c, affichage: state.0.affichage.as_ref(), textes };
    let Some(e) = demandee.filter(|e| livre.fiche(*e).is_some()) else {
        toast.montrer("Pas de fiche dans l'encyclopédie.".to_owned());
        return;
    };
    let lue = ouvert.0 == Some(MenuBarre::Encyclopedie);
    if !lue {
        page.aller(Aller::Entree(e));
        ouvert.0 = Some(MenuBarre::Encyclopedie);
    } else if page.entree != Some(e) {
        page.aller(Aller::Lien(e));
    }
}

/// Clics dans la fenêtre, et allure de ses boutons.
pub(super) fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    mut page: ResMut<Page>,
    mut boutons: Query<(&Aller, &RelativeCursorPosition, &mut Node, &mut BackgroundColor, &mut BorderColor)>,
) {
    let mut clic = None;
    for (a, r, mut n, mut fond, mut bord) in &mut boutons {
        if r.cursor_over && souris.just_pressed(MouseButton::Left) {
            clic = Some(*a);
        }
        let choisi = match a {
            Aller::Rubrique(x) => page.rubrique == *x,
            Aller::Entree(x) => page.entree == Some(*x),
            Aller::Lien(_) | Aller::Retour => false,
        };
        let (f, t) = match (choisi, r.cursor_over) {
            (true, _) => (AMI_FOND, AMI),
            (false, true) => (ACTIF, PAPIER),
            (false, false) => (CADRE, TRAIT),
        };
        fond.set_if_neq(BackgroundColor(f));
        bord.set_if_neq(BorderColor::all(t));
        if *a == Aller::Retour {
            let d = if page.avant.is_empty() { Display::None } else { Display::Flex };
            if n.display != d {
                n.display = d;
            }
        }
    }
    if let Some(a) = clic {
        page.aller(a);
    }
}

/// Liste et fiche, refaites quand elles changent, fenêtre ouverte seulement.
#[allow(clippy::type_complexity)]
pub(super) fn montrer(
    mut commands: Commands,
    ouvert: Res<MenuOuvert>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    mut page: ResMut<Page>,
    mut listes: ParamSet<(
        Query<(Entity, &mut ScrollPosition), With<ListeEntrees>>,
        Query<(Entity, &mut ScrollPosition), With<ContenuFiche>>,
    )>,
    (mut liste, mut fiche): (Local<Option<Vec<(Entree, String)>>>, Local<Option<Fiche>>),
) {
    let (Some(MenuBarre::Encyclopedie), Some(c), Some(textes)) = (ouvert.0, &state.0.catalogue, &sel.textes) else {
        return;
    };
    if !(page.is_changed() || ouvert.is_changed() || state.is_changed()) {
        return;
    }
    let livre = Livre { c, affichage: state.0.affichage.as_ref(), textes };
    // La liste ne change qu'avec la rubrique, ou le serveur.
    if liste
        .as_ref()
        .and_then(|l| l.first())
        .is_none_or(|(e, nom)| e.rubrique != page.rubrique || livre.nom(*e) != *nom)
    {
        let voulue = livre.entrees(page.rubrique);
        if let Ok((e, mut haut)) = listes.p0().single_mut() {
            haut.y = 0.0;
            commands.entity(e).despawn_children().with_children(|l| {
                for (e, nom) in &voulue {
                    l.spawn((bouton(Aller::Entree(*e), nom, 17.0), Renvoi(*e)));
                }
            });
        }
        *liste = Some(voulue);
    }
    if page.entree.is_none()
        && let Some(premiere) = liste.as_ref().and_then(|l| l.first())
    {
        page.entree = Some(premiere.0);
    }
    let voulue = page.entree.and_then(|e| livre.fiche(e));
    if *fiche == voulue {
        return;
    }
    if let Ok((e, mut haut)) = listes.p1().single_mut() {
        haut.y = 0.0;
        commands.entity(e).despawn_children().with_children(|p| match &voulue {
            Some(f) => ecrire(p, f),
            None => {
                p.spawn(texte("Rien dans cette rubrique.", 18.0, DOUX));
            }
        });
    }
    *fiche = voulue;
}

/// Écrit une fiche : son nom, son image et sa description côte à côte, ses sections sur deux
/// colonnes.
fn ecrire(p: &mut ChildSpawnerCommands, f: &Fiche) {
    p.spawn(titre(&f.nom, 28.0));
    let rangee = || Node { flex_wrap: FlexWrap::Wrap, column_gap: px(14), row_gap: px(10), ..default() };
    p.spawn(rangee()).with_children(|r| {
        match &f.image {
            Some(Image::Modele(s)) => {
                r.spawn(grande_vue(s.clone(), VUE));
            }
            Some(Image::Icone(categorie, id)) => {
                r.spawn(crate::icones::noeud(categorie, id, 96.0));
            }
            None => {}
        }
        if let Some(d) = &f.description {
            // Sous l'image quand il ne reste pas assez de largeur à côté.
            let cote = Node { flex_grow: 1.0, flex_basis: px(210), min_width: px(0), ..default() };
            r.spawn(cote).with_child(texte(d.clone(), 18.0, PAPIER));
        }
    });
    p.spawn(rangee()).with_children(|r| {
        for s in &f.sections {
            section(r, s);
        }
    });
}

/// Une section : son titre, puis une ligne par nom et valeur.
fn section(p: &mut ChildSpawnerCommands, s: &Section) {
    let colonne = Node {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        flex_basis: px(280),
        min_width: px(0),
        row_gap: px(2),
        ..default()
    };
    p.spawn(colonne).with_children(|c| {
        c.spawn(texte(s.titre, 19.0, CUIVRE));
        for l in &s.lignes {
            let noeud = Node {
                justify_content: JustifyContent::SpaceBetween,
                column_gap: px(12),
                padding: UiRect::axes(px(4), px(0)),
                border: UiRect::all(px(1)),
                ..default()
            };
            // Un lien a un signe et un cadre au survol, pas la seule couleur (C-08).
            let (nom, couleur) = match l.lien {
                Some(_) => (format!("› {}", l.nom), AMI),
                None => (l.nom.clone(), DOUX),
            };
            // Le nom garde sa largeur, sauf s'il prend presque toute la ligne : c'est la valeur qui passe à la suite.
            let au_nom = Node { flex_shrink: 0.0, max_width: percent(60), ..default() };
            let mut ligne =
                c.spawn((noeud, children![(texte(nom, 17.0, couleur), au_nom), texte(l.valeur.clone(), 17.0, PAPIER)]));
            if let Some(e) = l.lien {
                let cadre = (BackgroundColor(CADRE), BorderColor::all(TRAIT));
                ligne.insert((Aller::Lien(e), Renvoi(e), cadre));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::app::essai::dans_un_fil;
    use crate::interface::essai::vraie_partie;

    /// Ce que le livre dit de l'entrée `e` et n'aurait pas dû dire : ni titre ni ligne vides, et des liens qui mènent à une
    /// fiche.
    fn defauts(livre: &Livre, e: Entree, nom: &str) -> Vec<String> {
        let Some(f) = livre.fiche(e) else { return vec![format!("{e:?} « {nom} » : pas de fiche")] };
        let mut d = Vec::new();
        if f.nom.is_empty() || f.nom != nom {
            d.push(format!("{e:?} « {nom} » : sa fiche s'appelle « {} »", f.nom));
        }
        for s in &f.sections {
            if s.lignes.is_empty() {
                d.push(format!("« {nom} » : section « {} » vide", s.titre));
            }
            for l in &s.lignes {
                if l.nom.is_empty() {
                    d.push(format!("« {nom} », {} : ligne sans nom, « {} »", s.titre, l.valeur));
                }
                if l.lien.is_some_and(|x| livre.fiche(x).is_none()) {
                    d.push(format!("« {nom} », {} : « {} » ne mène nulle part", s.titre, l.nom));
                }
            }
        }
        d
    }

    /// Tout le livre du vrai jeu : ce que chaque fiche dit, puis chaque page à l'écran.
    #[test]
    fn chaque_page_du_vrai_jeu_s_ouvre() {
        dans_un_fil(|| {
            let Some(mut b) = vraie_partie("officiel") else { return };
            let (etat, choix) = (&b.monde().resource::<StateRes>().0, b.monde().resource::<SelectionRes>());
            let (c, textes) = (etat.catalogue.as_ref().unwrap(), choix.textes.as_ref().unwrap());
            let livre = Livre { c, affichage: etat.affichage.as_ref(), textes };
            let entrees: Vec<_> = Rubrique::TOUTES.into_iter().flat_map(|r| livre.entrees(r)).collect();
            let rubriques: BTreeSet<_> = entrees.iter().map(|(e, _)| e.rubrique.nom()).collect();
            assert!(rubriques.len() >= Rubrique::TOUTES.len() - 1, "{rubriques:?}");
            let defauts: Vec<String> = entrees.iter().flat_map(|(e, nom)| defauts(&livre, *e, nom)).collect();
            assert!(defauts.is_empty(), "{defauts:#?}");

            b.app.world_mut().resource_mut::<MenuOuvert>().0 = Some(MenuBarre::Encyclopedie);
            b.images(2, "encyclopédie");
            for (e, nom) in entrees {
                b.app.world_mut().resource_mut::<Page>().aller(Aller::Entree(e));
                b.images(2, &nom);
                let w = b.app.world_mut();
                let mut fiches = w.query_filtered::<&Children, With<ContenuFiche>>();
                let titre = fiches.single(w).ok().and_then(|x| w.get::<Text>(*x.first()?));
                assert_eq!(titre.map(|t| t.0.clone()), Some(nom.to_uppercase()), "{e:?}");
            }
            b.dessiner(2, "encyclopédie");
        });
    }

    #[test]
    fn retour_remonte_les_liens() {
        let e = |rubrique, rang| Entree { rubrique, rang };
        let mut p = Page::default();
        p.aller(Aller::Entree(e(Rubrique::Unites, 3)));
        p.aller(Aller::Lien(e(Rubrique::Armes, 1)));
        p.aller(Aller::Lien(e(Rubrique::Ressources, 7)));
        assert_eq!((p.rubrique, p.entree), (Rubrique::Ressources, Some(e(Rubrique::Ressources, 7))));
        p.aller(Aller::Retour);
        assert_eq!((p.rubrique, p.entree), (Rubrique::Armes, Some(e(Rubrique::Armes, 1))));
        p.aller(Aller::Retour);
        assert_eq!(p.entree, Some(e(Rubrique::Unites, 3)));
        // Rien avant : on reste.
        p.aller(Aller::Retour);
        assert_eq!(p.entree, Some(e(Rubrique::Unites, 3)));
        // Une rubrique s'ouvre à sa première entrée, sans retour.
        p.aller(Aller::Lien(e(Rubrique::Armes, 1)));
        p.aller(Aller::Rubrique(Rubrique::Lieux));
        assert_eq!((p.rubrique, p.entree, p.avant.len()), (Rubrique::Lieux, None, 0));
    }
}
