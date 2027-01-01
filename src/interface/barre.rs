//! Menus de la barre des affichages (D-04) : **Filtres** (couches et catégories de lieux, C-02), **Encyclopédie**
//! ([`super::encyclopedie`]), **Prévisions** (météo, marées et lune, [`super::previsions`]), **Organigramme**
//! ([`super::organigramme`]), **Territoires** (métropole et outre-mer : la caméra y vole) et **Production**
//! ([`super::production`]). Un menu s'ouvre au-dessus de
//! son bouton, un seul à la fois ; il se ferme par le même bouton, Échap ou un clic ailleurs.
//!
//! Le contenu de Filtres et de Territoires vient des autres modules, qui le posent dans [`Contenu`] : les
//! territoires de `app`, les couches de [`crate::calques`], les lieux de [`crate::carte_lieux`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::defilement::{self, MARGE};
use super::gabarit::{Gabarit, SurBarre};
use super::{A_DROITE, Affichage, BARRE, Encombre, panneau};
use crate::charte::{interieur, titre};
use crate::options::elements::Element;

/// Un menu de la barre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuBarre {
    Organigramme,
    Encyclopedie,
    Previsions,
    Territoires,
    Filtres,
    Production,
}

impl MenuBarre {
    /// Tous.
    pub(super) const TOUS: [MenuBarre; 6] = [
        MenuBarre::Organigramme,
        MenuBarre::Encyclopedie,
        MenuBarre::Previsions,
        MenuBarre::Territoires,
        MenuBarre::Filtres,
        MenuBarre::Production,
    ];

    /// L'élément dont le joueur règle l'échelle, et garde ou ôte le bouton.
    pub(super) fn element(self) -> Element {
        match self {
            MenuBarre::Organigramme => Element::Organigramme,
            MenuBarre::Encyclopedie => Element::Encyclopedie,
            MenuBarre::Previsions => Element::Previsions,
            MenuBarre::Territoires => Element::Territoires,
            MenuBarre::Filtres => Element::Filtres,
            MenuBarre::Production => Element::Production,
        }
    }

    /// Sa largeur (px).
    pub(super) fn largeur(self) -> f32 {
        self.cadre().1
    }

    /// Son titre et sa largeur (px).
    fn cadre(self) -> (&'static str, f32) {
        match self {
            MenuBarre::Organigramme => ("Organigramme", super::organigramme::LARGEUR),
            MenuBarre::Encyclopedie => ("Encyclopédie", super::encyclopedie::LARGEUR),
            MenuBarre::Previsions => ("Prévisions", super::previsions::LARGEUR),
            MenuBarre::Territoires => ("Territoires", 280.0),
            MenuBarre::Filtres => ("Filtres", 440.0),
            MenuBarre::Production => ("Production", super::production::LARGEUR),
        }
    }
}

/// Menu ouvert ; `None` : aucun.
#[derive(Resource, Default)]
pub struct MenuOuvert(pub Option<MenuBarre>);

/// Où les autres modules posent le contenu d'un menu.
#[derive(Component)]
pub struct Contenu(pub MenuBarre);
/// Un choix qui ferme son menu (un territoire).
#[derive(Component)]
pub struct FermeLeMenu;
/// Bouton d'un menu, dans la barre.
#[derive(Component)]
pub(super) struct BoutonMenu(pub(super) MenuBarre);
/// Panneau d'un menu.
#[derive(Component)]
pub(super) struct PanneauMenu(pub(super) MenuBarre);

/// Panneaux des menus, sauf l'Encyclopédie (à la création de l'interface), fermés et vides.
pub(super) fn poser(commands: &mut Commands) {
    for m in MenuBarre::TOUS.into_iter().filter(|m| *m != MenuBarre::Encyclopedie) {
        let (nom, largeur) = m.cadre();
        let noeud = Node {
            position_type: PositionType::Absolute,
            right: px(MARGE),
            bottom: px(BARRE + MARGE),
            width: px(largeur),
            display: Display::None,
            ..default()
        };
        // Par-dessus les panneaux et la minicarte ; la liste des alertes s'arrête au-dessus.
        let e = panneau(commands, noeud, (PanneauMenu(m), m.element(), SurBarre, Encombre, GlobalZIndex(8)));
        commands.entity(e).with_children(|p| {
            p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 6.0)).with_children(|i| {
                i.spawn(titre(nom, 22.0));
                let colonne = Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() };
                defilement::poser(i, e, colonne, Contenu(m));
            });
        });
    }
}

/// Ce que fait le joueur : le bouton d'un menu (ou sa touche), ou ce qui ferme (Échap, un clic
/// ailleurs, un choix fait).
#[derive(Clone, Copy)]
enum Geste {
    Bouton(MenuBarre),
    Fermer,
}

/// Menu ouvert après un geste.
fn apres(ouvert: Option<MenuBarre>, geste: Geste) -> Option<MenuBarre> {
    match geste {
        Geste::Bouton(m) if ouvert != Some(m) => Some(m),
        _ => None,
    }
}

/// Bouton d'un menu, sa touche, Échap, clic ailleurs ou choix fait : ouvre ou ferme un menu.
pub(super) fn basculer(
    clavier: Res<ButtonInput<KeyCode>>,
    touches: Res<crate::options::Touches>,
    souris: Res<ButtonInput<MouseButton>>,
    boutons: Query<(&BoutonMenu, &RelativeCursorPosition)>,
    panneaux: Query<(&PanneauMenu, &RelativeCursorPosition)>,
    choix: Query<&RelativeCursorPosition, With<FermeLeMenu>>,
    mut ouvert: ResMut<MenuOuvert>,
) {
    // Alt + clic consulte l'encyclopédie : il n'ouvre ni ne ferme rien.
    let clic = souris.just_pressed(MouseButton::Left) && !crate::renvois::alt(&clavier);
    let bouton = boutons.iter().find(|(_, r)| clic && r.cursor_over).map(|(b, _)| b.0);
    let touche = A_DROITE.iter().find(|x| touches.juste(x.3, &clavier)).and_then(|x| x.0);
    let geste = if let Some(m) = touche.or(bouton) {
        Geste::Bouton(m)
    } else {
        let dedans = panneaux.iter().any(|(p, r)| ouvert.0 == Some(p.0) && r.cursor_over);
        let fait = choix.iter().any(RelativeCursorPosition::cursor_over);
        if !clavier.just_pressed(KeyCode::Escape) && (!clic || (dedans && !fait)) {
            return;
        }
        Geste::Fermer
    };
    let voulu = apres(ouvert.0, geste);
    if ouvert.0 != voulu {
        ouvert.0 = voulu;
    }
}

/// Place d'un menu large de `largeur` dont le bouton finit à `bord`, sur un écran large de `ecran`
/// (px) : (largeur, écart au bord droit). Bord droit sur bord droit, mais tout entier à l'écran.
fn place(ecran: f32, bord: f32, largeur: f32) -> (f32, f32) {
    let largeur = largeur.min(ecran - 2.0 * MARGE).max(0.0);
    (largeur, (ecran - bord).min(ecran - largeur - MARGE).max(0.0).round())
}

/// Montre le menu ouvert au-dessus de son bouton ; l'aide des clics, qui se lisait au travers, s'efface, comme sous
/// un autre affichage que le sien, qui a la sienne. Un bouton ôté de la barre y revient à l'image suivante : d'ici là, le
/// menu reste où il était.
pub(super) fn montrer(
    (ouvert, affichage, g): (Res<MenuOuvert>, Res<Affichage>, Res<Gabarit>),
    boutons: Query<(&BoutonMenu, &ComputedNode, &UiGlobalTransform)>,
    mut panneaux: Query<(&PanneauMenu, &mut Node)>,
    mut aide: Query<&mut Visibility, With<super::Aide>>,
) {
    let aider = ouvert.0.is_none() && *affichage == Affichage::Commandement;
    for mut v in &mut aide {
        v.set_if_neq(if aider { Visibility::Inherited } else { Visibility::Hidden });
    }
    for (p, mut n) in &mut panneaux {
        let d = if ouvert.0 == Some(p.0) { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
        let Some((_, b, t)) = boutons.iter().find(|(x, b, _)| x.0 == p.0 && !b.is_empty()) else { continue };
        let e = p.0.element();
        let bord = (t.translation.x + b.size().x / 2.0) * b.inverse_scale_factor() * g.rapport(Element::Barre, e);
        let (largeur, droite) = place(g.ecran(e).x, bord, p.0.largeur());
        if (n.width, n.right) != (px(largeur), px(droite)) {
            (n.width, n.right) = (px(largeur), px(droite));
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use MenuBarre::{Filtres, Territoires};

    /// Menu ouvert après un clic, le curseur sur les nœuds `sur`, `avant` ouvert.
    fn clic(avant: MenuBarre, sur: impl FnOnce(&mut World)) -> Option<MenuBarre> {
        let mut w = World::new();
        w.init_resource::<ButtonInput<KeyCode>>();
        w.init_resource::<ButtonInput<MouseButton>>();
        w.insert_resource(crate::options::Touches::lire(""));
        w.insert_resource(MenuOuvert(Some(avant)));
        w.resource_mut::<ButtonInput<MouseButton>>().press(MouseButton::Left);
        sur(&mut w);
        w.run_system_once(basculer).unwrap();
        w.resource::<MenuOuvert>().0
    }

    #[test]
    fn un_clic_dans_un_menu_ne_le_ferme_que_sur_un_territoire() {
        let dessus = || RelativeCursorPosition { cursor_over: true, normalized: None };
        // Un filtre : le menu reste ouvert, on en règle plusieurs.
        let v = clic(Filtres, |w| {
            w.spawn((PanneauMenu(Filtres), dessus()));
        });
        assert_eq!(v, Some(Filtres));
        // Un territoire : on y va, le menu se ferme.
        let v = clic(Territoires, |w| {
            w.spawn((PanneauMenu(Territoires), dessus()));
            w.spawn((FermeLeMenu, dessus()));
        });
        assert_eq!(v, None);
        // Ailleurs, puis sur le bouton de l'autre menu.
        assert_eq!(clic(Filtres, |_| {}), None);
        let v = clic(Filtres, |w| {
            w.spawn((BoutonMenu(Territoires), dessus()));
        });
        assert_eq!(v, Some(Territoires));
    }

    /// Menu ouvert après avoir pressé la touche `k`, aucun ne l'étant.
    fn touche(k: KeyCode) -> Option<MenuBarre> {
        let mut w = World::new();
        w.init_resource::<ButtonInput<KeyCode>>();
        w.init_resource::<ButtonInput<MouseButton>>();
        w.insert_resource(crate::options::Touches::default());
        w.init_resource::<MenuOuvert>();
        w.resource_mut::<ButtonInput<KeyCode>>().press(k);
        w.run_system_once(basculer).unwrap();
        w.resource::<MenuOuvert>().0
    }

    #[test]
    fn la_barre_est_dans_l_ordre_de_ses_touches() {
        use KeyCode::{F1, F2, F3, F4, F5, F6, F7, F8, F9, F10};
        let gauche = Affichage::TOUS.map(|x| (x.2, x.3));
        let droite = A_DROITE.map(|x| (x.2, x.3));
        let boutons = gauche.into_iter().chain(droite);
        let mut lus = 0;
        for ((etiquette, action), k) in boutons.zip([F1, F2, F3, F4, F5, F6, F7, F8, F9, F10]) {
            assert_eq!(action.defaut(), [Some(k), None], "{etiquette}");
            assert_eq!(etiquette, format!("{k:?}"));
            lus += 1;
        }
        assert_eq!(lus, 10);
        // Au bout de la barre, la production et les tutoriels.
        assert_eq!(crate::options::Action::Tutoriels.defaut(), [Some(KeyCode::F11), None]);
        for (menu, nom, _, action) in A_DROITE {
            assert_eq!(action.defaut()[0].and_then(touche), menu, "{nom}");
        }
    }

    #[test]
    fn l_aide_s_efface_sous_un_menu_et_hors_du_commandement() {
        let mut w = World::new();
        w.init_resource::<Gabarit>();
        let aide = w.spawn((super::super::Aide, Visibility::Inherited)).id();
        let cas = [
            (Some(Filtres), Affichage::Commandement, Visibility::Hidden),
            (None, Affichage::Commandement, Visibility::Inherited),
            (None, Affichage::Construction, Visibility::Hidden),
        ];
        for (menu, affichage, attendue) in cas {
            w.insert_resource(MenuOuvert(menu));
            w.insert_resource(affichage);
            w.run_system_once(montrer).unwrap();
            assert_eq!(w.get::<Visibility>(aide), Some(&attendue));
        }
    }

    #[test]
    fn un_menu_tient_a_l_ecran() {
        // Sous son bouton, bord droit sur bord droit.
        assert_eq!(place(1920.0, 1800.0, 440.0), (440.0, 120.0));
        // Trop large pour s'y aligner : décalé vers la droite.
        assert_eq!(place(1280.0, 1000.0, 1040.0), (1040.0, 228.0));
        // Écran étroit (grande échelle) : resserré.
        assert_eq!(place(853.0, 700.0, 1040.0), (829.0, 12.0));
    }

    #[test]
    fn un_seul_menu_a_la_fois() {
        assert_eq!(apres(None, Geste::Bouton(Filtres)), Some(Filtres));
        // Le même bouton le ferme, l'autre le remplace.
        assert_eq!(apres(Some(Filtres), Geste::Bouton(Filtres)), None);
        assert_eq!(apres(Some(Filtres), Geste::Bouton(Territoires)), Some(Territoires));
        assert_eq!(apres(Some(Territoires), Geste::Fermer), None);
        assert_eq!(apres(None, Geste::Fermer), None);
    }
}
