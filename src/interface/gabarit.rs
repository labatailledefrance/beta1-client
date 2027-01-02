//! Gabarit de l'écran de jeu : l'échelle et la présence de chaque élément ([`Element`], onglet « Interface utilisateur » des
//! options), et la place que chacun laisse aux autres.
//!
//! Un élément se dessine à l'échelle générale fois la sienne. Ses nœuds gardent leurs cotes : c'est l'écran qui leur paraît
//! plus petit ou plus grand. Trois mesures se croisent donc ici :
//! - les pixels de la fenêtre ;
//! - les px **généraux** : pixels de la fenêtre divisés par l'échelle générale ([`crate::accessibilite::echelle_ui`]) ;
//! - les px **d'un élément** : px généraux divisés par son facteur ([`Gabarit::facteur`]), ceux de ses nœuds.
//!
//! Qui se pose à côté d'un autre le demande au [`Gabarit`] ([`Gabarit::haut`], [`Gabarit::bas`], [`Gabarit::a_cote`]), ou
//! porte [`SousBandeau`], [`SurBarre`] ou [`ACote`]. Un agrandissement qui ferait sortir un élément de l'écran, ou couvrir
//! son voisin, s'arrête avant ; réduire passe toujours.
//!
//! Un élément caché garde sa mise en page, mais ne se voit pas, ne prend pas les clics, et ses voisins ne lui laissent pas de
//! place. Trois exceptions, pour que personne ne s'enferme : le bandeau reparaît sans connexion ou quand les données du
//! monde sont en erreur ; la discussion, tant que le joueur y écrit ; un panneau sans bouton s'ouvre à sa touche
//! ([`Masquage::Bouton`]). Le menu d'options, l'écran de chargement et le menu principal n'ont pas d'élément : ils ne se
//! règlent ni ne se cachent.

use bevy::app::Propagate;
use bevy::prelude::*;
use bevy::reflect::GetPath;
use bevy::ui::ComputedUiRenderTargetInfo;

use super::barre::{BoutonMenu, MenuBarre, MenuOuvert};
use super::defilement::MARGE;
use super::{Affichage, BANDEAU, BARRE, Bandeau, GAUCHE, MINICARTE, Onglet, alertes, discussion, ordres};
use crate::calques::{Calques, Couche};
use crate::donnees::DonneesRes;
use crate::options::elements::{COMPTE, Element, Elements, Masquage};
use crate::state::{ConnectionStatus, StateRes};

/// Rangé sous le bandeau, plus bas encore de tant (px) : suit sa hauteur.
#[derive(Component)]
pub(super) struct SousBandeau(pub(super) f32);
/// Posé sur la barre du bas : suit sa hauteur.
#[derive(Component)]
pub struct SurBarre;
/// Posé à droite de la sélection : suit sa largeur.
#[derive(Component)]
pub(super) struct ACote;

/// Hauteur d'écran qu'un élément agrandi garde au moins (px) : assez pour un titre et une liste qui défile.
const HAUTEUR_MIN: f32 = 450.0;
/// Une échelle bornée par l'écran l'est à ce pas près.
const FINESSE: f32 = 20.0;
/// Bord gauche de ce qui se pose à la place de la sélection, cachée (px).
const BORD: f32 = 16.0;
/// Largeurs de ce qui se partage l'écran (px) : le catalogue et la fiche des constructions, les dépôts, la dissuasion, les
/// alertes, le journal, la moitié des votes, la discussion.
const CONSTRUCTION: f32 = 1008.0;
const LOGISTIQUE: f32 = 616.0;
const DISSUASION: f32 = 412.0;
const ALERTES: f32 = 380.0;
const JOURNAL: f32 = 460.0;
const VOTES: f32 = 260.0;
const DISCUSSION: f32 = 456.0;
/// Largeur d'une liste posée à côté de la sélection (px).
const LISTE: f32 = 520.0;
/// Largeur en dessous de laquelle le bandeau, la barre et l'aide perdent leurs textes (px).
const LISIBLE: (f32, f32, f32) = (1000.0, 1280.0, 1100.0);

/// Ce que l'écran et la partie imposent, hors des réglages.
#[derive(Debug, Clone, Copy)]
struct Ecran {
    /// Sa taille (px généraux).
    taille: Vec2,
    /// Hauteur mesurée du bandeau (ses px).
    bandeau: f32,
    /// Éléments montrés même décochés, un bit chacun.
    forces: u32,
    /// Éléments que les calques éteignent, un bit chacun.
    eteints: u32,
}

impl Default for Ecran {
    fn default() -> Ecran {
        Ecran { taille: Vec2::new(1920.0, 1080.0), bandeau: BANDEAU, forces: 0, eteints: 0 }
    }
}

/// Échelle, présence et place des éléments, à cette image.
#[derive(Resource, Debug, Clone, PartialEq)]
pub(crate) struct Gabarit {
    facteurs: [f32; COMPTE],
    montres: u32,
    boutons: u32,
    ecran: Vec2,
    bandeau: f32,
}

impl Default for Gabarit {
    fn default() -> Gabarit {
        Gabarit::calculer(&Elements::default(), Ecran::default())
    }
}

impl Gabarit {
    fn calculer(r: &Elements, e: Ecran) -> Gabarit {
        let (mut montres, mut boutons) = (0, 0);
        for x in Element::TOUS {
            let montre = match x.masquage() {
                Masquage::Bloc => r.coche(x) || e.forces & x.bit() != 0,
                Masquage::Calque => e.eteints & x.bit() == 0,
                Masquage::Bouton | Masquage::Jamais => true,
            };
            montres |= if montre { x.bit() } else { 0 };
            boutons |= if r.coche(x) { x.bit() } else { 0 };
        }
        let mut g =
            Gabarit { facteurs: [1.0; COMPTE], montres, boutons, ecran: e.taille, bandeau: e.bandeau.max(BANDEAU) };
        g.borner(r);
        g
    }

    /// Facteur d'un élément : l'échelle voulue, ou `place` si elle est moindre ; jamais moins que 1 à cause de l'écran.
    fn tenir(&mut self, r: &Elements, e: Element, place: f32) {
        let voulue = f32::from(r.echelle(e)) / 100.0;
        self.facteurs[e as usize] = voulue.min(((place * FINESSE).floor() / FINESSE).max(1.0));
    }

    /// Facteurs de tous, l'un après l'autre : qui se règle d'abord prend sa place, les suivants ce qu'il en reste.
    fn borner(&mut self, r: &Elements) {
        let (x, haut) = (self.ecran.x, self.ecran.y / HAUTEUR_MIN);
        // Bord droit de ce qui tient à l'écran, et le même quand les alertes y sont.
        let droite = x - MARGE;
        let sans_alertes = droite - ALERTES - MARGE;
        self.tenir(r, Element::Bandeau, haut.min(x / LISIBLE.0));
        self.tenir(r, Element::Barre, haut.min(x / LISIBLE.1));
        self.tenir(r, Element::Aide, haut.min(x / LISIBLE.2));
        self.tenir(r, Element::Annonces, haut.min(x / LISIBLE.0));
        // En bas : la sélection, puis les ordres et les listes à côté d'elle.
        self.tenir(r, Element::Selection, haut.min((droite - LISTE) / GAUCHE));
        let reste =
            droite - if self.montre(Element::Selection) { GAUCHE * self.facteur(Element::Selection) } else { BORD };
        self.tenir(r, Element::Ordres, haut.min(reste / (ordres::largeur(3) + MARGE)));
        self.tenir(r, Element::Listes, haut.min(reste / LISTE));
        self.tenir(r, Element::Armement, haut.min(reste / LISTE));
        self.tenir(r, Element::Echelons, haut.min(reste / MINICARTE));
        self.tenir(r, Element::Boussole, haut.min(reste / MINICARTE));
        // Les panneaux des autres affichages.
        self.tenir(r, Element::Construction, haut.min(sans_alertes / CONSTRUCTION));
        self.tenir(r, Element::Logistique, haut.min(sans_alertes / LOGISTIQUE));
        self.tenir(r, Element::Dissuasion, haut.min((x / 2.0 - VOTES - MARGE) / DISSUASION));
        let panneaux = [(Element::Construction, CONSTRUCTION), (Element::Logistique, LOGISTIQUE)];
        let panneaux = panneaux.map(|(e, large)| large * self.facteur(e)).into_iter().fold(0.0, f32::max);
        // À leur droite et à celle des ordres : la minicarte dans son coin, les alertes.
        let ordres = if self.montre(Element::Ordres) { ordres::largeur(4) + ordres::ECART } else { 0.0 };
        let coin = (reste + MARGE - ordres * self.facteur(Element::Ordres)).min(x - panneaux);
        self.tenir(r, Element::Minicarte, haut.min(coin / (MINICARTE + MARGE)));
        let pris = panneaux.max(droite - reste);
        self.tenir(r, Element::Alertes, haut.min((droite - pris) / (ALERTES + MARGE)));
        self.tenir(r, Element::Journal, haut.min((droite - pris) / (JOURNAL + MARGE)));
        // En haut : la discussion, et les votes entre la dissuasion et les alertes.
        let dissuasion = DISSUASION * self.facteur(Element::Dissuasion);
        self.tenir(r, Element::Discussion, haut.min((sans_alertes - dissuasion) / DISCUSSION));
        let cote = dissuasion.max((ALERTES + MARGE) * self.facteur(Element::Alertes));
        self.tenir(r, Element::Votes, haut.min((x / 2.0 - cote - MARGE) / VOTES));
        for m in MenuBarre::TOUS {
            self.tenir(r, m.element(), haut.min((x - 2.0 * MARGE) / m.largeur()));
        }
        // Dans le monde : posés là où est ce qu'ils disent, ils s'espacent ou se cachent d'eux-mêmes.
        for e in [Element::Bulles, Element::Noms, Element::Etiquettes, Element::Icones, Element::Avancement] {
            self.tenir(r, e, f32::INFINITY);
        }
    }

    /// Facteur d'un élément, en plus de l'échelle générale.
    pub(super) fn facteur(&self, e: Element) -> f32 {
        self.facteurs[e as usize]
    }

    /// Une longueur en px de `de`, en px de `vers` : ce par quoi la multiplier.
    pub(super) fn rapport(&self, de: Element, vers: Element) -> f32 {
        self.facteur(de) / self.facteur(vers)
    }

    /// L'élément se voit.
    pub(super) fn montre(&self, e: Element) -> bool {
        self.montres & e.bit() != 0
    }

    /// Le bouton de ce panneau est dans la barre.
    pub(super) fn bouton(&self, e: Element) -> bool {
        self.boutons & e.bit() != 0
    }

    /// L'écran, en px d'un élément.
    pub(super) fn ecran(&self, e: Element) -> Vec2 {
        self.ecran / self.facteur(e)
    }

    /// Où commence ce qui se range sous le bandeau, en px d'un élément.
    pub(super) fn haut(&self, e: Element) -> f32 {
        let bandeau = if self.montre(Element::Bandeau) { self.bandeau } else { 0.0 };
        au_demi(bandeau * self.rapport(Element::Bandeau, e)) + MARGE
    }

    /// À combien du bas de l'écran se pose ce qui est sur la barre, en px d'un élément.
    pub(super) fn bas(&self, e: Element) -> f32 {
        let barre = if self.montre(Element::Barre) { BARRE } else { 0.0 };
        au_demi(barre * self.rapport(Element::Barre, e)) + MARGE
    }

    /// Bord gauche de ce qui se pose à côté de la sélection, en px d'un élément.
    pub(super) fn a_cote(&self, e: Element) -> f32 {
        if self.montre(Element::Selection) { au_demi(GAUCHE * self.rapport(Element::Selection, e)) } else { BORD }
    }
}

/// Au demi-pixel : le reste ne se voit pas, et ne refait pas la mise en page.
fn au_demi(x: f32) -> f32 {
    (x * 2.0).round() / 2.0
}

/// Le calque qui tient lieu de case à cet élément ([`Masquage::Calque`]).
pub(super) fn couche(e: Element) -> Option<Couche> {
    match e {
        Element::Minicarte => Some(Couche::Minicarte),
        Element::Avancement => Some(Couche::Avancement),
        _ => None,
    }
}

/// Refait le gabarit de cette image : réglages, calques, fenêtre, bandeau de l'image d'avant ; et le publie pour les
/// couches du monde.
pub(super) fn mesurer(
    (reglages, calques): (Res<Elements>, Res<Calques>),
    (state, donnees, saisie): (Res<StateRes>, Res<DonneesRes>, Res<discussion::Saisie>),
    fenetres: Query<&Window>,
    bandeau: Query<&ComputedNode, With<Bandeau>>,
    mut g: ResMut<Gabarit>,
) {
    let Ok(f) = fenetres.single() else { return };
    let bit = |oui: bool, e: Element| if oui { e.bit() } else { 0 };
    let sans_serveur = state.0.status != ConnectionStatus::Connected || donnees.0.erreur.is_some();
    let ecran = Ecran {
        taille: Vec2::new(f.width(), f.height()) / crate::accessibilite::echelle_ui(),
        bandeau: bandeau.single().map_or(BANDEAU, |b| b.size().y * b.inverse_scale_factor()),
        forces: bit(sans_serveur, Element::Bandeau) | bit(saisie.ouverte(), Element::Discussion),
        eteints: Element::TOUS
            .into_iter()
            .map(|e| bit(couche(e).is_some_and(|c| !calques.montre(c)), e))
            .fold(0, |tous, b| tous | b),
    };
    if g.set_if_neq(Gabarit::calculer(&reglages, ecran)) {
        crate::options::elements::publier(&g.facteurs, g.montres);
    }
}

/// Donne à chaque racine l'échelle de son élément. Bevy refait la cible de toute racine à chaque image, à l'échelle générale :
/// elle est multipliée ici, avant de descendre aux enfants.
pub(super) fn echelonner(
    g: Res<Gabarit>,
    mut racines: Query<(&Element, &mut Propagate<ComputedUiRenderTargetInfo>), Without<ChildOf>>,
) {
    for (e, mut cible) in &mut racines {
        let f = g.facteur(*e);
        // Le champ est privé à Bevy : la réflexion y mène.
        if f != 1.0
            && let Ok(k) = cible.0.path_mut::<f32>("scale_factor")
        {
            *k *= f;
        }
    }
}

/// Cache les racines des éléments cachés, et ce qu'elles portent, sans toucher à ce que leurs modules y écrivent ; et rend
/// celles qui reviennent. Après la visibilité de Bevy, qui ne redescend que ce qui change.
pub(super) fn masquer(
    g: Res<Gabarit>,
    mut racines: Query<(Entity, &Element, &mut Visibility), Without<ChildOf>>,
    enfants: Query<&Children>,
    mut vues: Query<&mut InheritedVisibility>,
) {
    for (racine, e, mut v) in &mut racines {
        let vue = vues.get(racine).is_ok_and(|x| x.get());
        if g.montre(*e) {
            if !vue && *v != Visibility::Hidden {
                v.set_changed();
            }
        } else if vue {
            for n in std::iter::once(racine).chain(enfants.iter_descendants(racine)) {
                if let Ok(mut x) = vues.get_mut(n) {
                    x.set_if_neq(InheritedVisibility::HIDDEN);
                }
            }
        }
    }
}

/// Range ce qui se pose sous le bandeau, sur la barre ou à côté de la sélection.
#[allow(clippy::type_complexity)]
pub(super) fn placer(
    g: Res<Gabarit>,
    mut poses: Query<
        (&Element, &mut Node, Option<&SousBandeau>, Has<SurBarre>, Has<ACote>),
        Or<(With<SousBandeau>, With<SurBarre>, With<ACote>)>,
    >,
) {
    for (&e, mut n, sous, sur_barre, a_cote) in &mut poses {
        let top = sous.map_or(n.top, |plus| px(g.haut(e) + plus.0));
        let bottom = if sur_barre { px(g.bas(e)) } else { n.bottom };
        let left = if a_cote { px(a_gauche(g.a_cote(e), g.ecran(e).x, n.width)) } else { n.left };
        if (n.top, n.bottom, n.left) != (top, bottom, left) {
            (n.top, n.bottom, n.left) = (top, bottom, left);
        }
    }
}

/// Bord gauche d'un panneau large de `largeur` : `voulu`, ou moins s'il sortait de l'écran.
fn a_gauche(voulu: f32, ecran: f32, largeur: Val) -> f32 {
    let Val::Px(l) = largeur else { return voulu };
    voulu.min(ecran - MARGE - l).max(MARGE)
}

/// Boutons de la barre : ceux des panneaux que le joueur garde, et celui d'un panneau ouvert, pour le fermer. Le
/// Commandement y est toujours : on revient à lui.
#[allow(clippy::type_complexity)]
pub(super) fn boutons(
    g: Res<Gabarit>,
    (affichage, menu, journal): (Res<Affichage>, Res<MenuOuvert>, Res<alertes::Journal>),
    mut boutons: Query<
        (&mut Node, Option<&Onglet>, Option<&BoutonMenu>),
        Or<(With<Onglet>, With<BoutonMenu>, With<alertes::BoutonJournal>)>,
    >,
) {
    for (mut n, onglet, m) in &mut boutons {
        let (e, ouvert) = match (onglet, m) {
            (Some(o), _) => (o.0.element(), o.0 == *affichage),
            (_, Some(m)) => (Some(m.0.element()), menu.0 == Some(m.0)),
            _ => (Some(Element::Journal), journal.ouvert),
        };
        let la = ouvert || e.is_none_or(|e| g.bouton(e));
        let display = if la { Display::Flex } else { Display::None };
        if n.display != display {
            n.display = display;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le gabarit d'un écran de `x` par `y`, une fois `regle` passé.
    fn gabarit(x: f32, y: f32, regle: impl FnOnce(&mut Elements)) -> Gabarit {
        let mut r = Elements::default();
        regle(&mut r);
        Gabarit::calculer(&r, Ecran { taille: Vec2::new(x, y), ..default() })
    }

    #[test]
    fn par_defaut_rien_ne_bouge() {
        for (x, y) in [(1280.0, 720.0), (1600.0, 900.0), (1920.0, 1080.0), (3440.0, 1440.0)] {
            let g = gabarit(x, y, |_| {});
            for e in Element::TOUS {
                assert_eq!((g.facteur(e), g.montre(e), g.bouton(e)), (1.0, true, true), "{e:?}");
                assert_eq!((g.haut(e), g.bas(e)), (BANDEAU + 12.0, BARRE + 12.0), "{e:?}");
                assert_eq!((g.a_cote(e), g.ecran(e)), (GAUCHE, Vec2::new(x, y)), "{e:?}");
            }
        }
    }

    #[test]
    fn un_voisin_suit_l_echelle_et_l_absence() {
        let g = gabarit(3440.0, 1440.0, |r| {
            r.regler(Element::Barre, 200);
            r.regler(Element::Selection, 150);
            r.regler(Element::Minicarte, 50);
        });
        assert_eq!(g.bas(Element::Selection), (BARRE * 2.0 / 1.5 * 2.0).round() / 2.0 + MARGE);
        assert_eq!(g.bas(Element::Minicarte), BARRE * 4.0 + MARGE, "ses px sont deux fois plus petits");
        assert_eq!(g.a_cote(Element::Ordres), GAUCHE * 1.5);
        let g = gabarit(1920.0, 1080.0, |r| {
            for e in [Element::Barre, Element::Bandeau, Element::Selection] {
                r.cocher(e, false);
            }
        });
        assert_eq!((g.bas(Element::Ordres), g.haut(Element::Alertes), g.a_cote(Element::Ordres)), (MARGE, MARGE, BORD));
    }

    #[test]
    fn agrandir_s_arrete_au_bord_et_reduire_passe_toujours() {
        for (x, y) in [(1024.0, 576.0), (1280.0, 720.0), (1600.0, 900.0), (1920.0, 1080.0), (3840.0, 2160.0)] {
            let tous = |p: i32| gabarit(x, y, |r| Element::TOUS.into_iter().for_each(|e| r.regler(e, p)));
            let (petit, grand) = (tous(50), tous(200));
            for e in Element::TOUS {
                assert_eq!(petit.facteur(e), 0.5, "{e:?} à {x}");
                assert!((1.0..=2.0).contains(&grand.facteur(e)), "{e:?} à {x} : {}", grand.facteur(e));
            }
            // Agrandie, la sélection laisse trois colonnes aux ordres, dès que l'écran les a.
            let ordres = grand.ecran(Element::Ordres).x - grand.a_cote(Element::Ordres) - MARGE;
            assert!(ordres >= ordres::largeur(3) - 1.0 || x < 1100.0, "{ordres} à {x}");
        }
        // Grand écran : rien ne borne.
        let g = gabarit(5120.0, 2160.0, |r| r.regler(Element::Construction, 200));
        assert_eq!(g.facteur(Element::Construction), 2.0);
    }

    #[test]
    fn personne_ne_s_enferme() {
        let mut r = Elements::default();
        for e in Element::TOUS {
            r.cocher(e, false);
        }
        let g = Gabarit::calculer(&r, Ecran::default());
        for e in [Element::Votes, Element::Listes, Element::Construction, Element::Encyclopedie, Element::Journal] {
            assert!(g.montre(e), "{e:?} s'ouvre encore");
        }
        assert!(!g.bouton(Element::Encyclopedie) && !g.montre(Element::Bandeau) && !g.montre(Element::Discussion));
        // Sans connexion, le bandeau le dit ; le champ ouvert, la discussion se voit.
        let forces = Element::Bandeau.bit() | Element::Discussion.bit();
        let g = Gabarit::calculer(&r, Ecran { forces, ..default() });
        assert!(g.montre(Element::Bandeau) && g.montre(Element::Discussion) && !g.montre(Element::Alertes));
        // Un calque éteint ne se rallume pas par la case.
        let eteints = Element::Minicarte.bit();
        assert!(!Gabarit::calculer(&Elements::default(), Ecran { eteints, ..default() }).montre(Element::Minicarte));
    }

    #[test]
    fn un_calque_par_element_qui_en_depend() {
        for e in Element::TOUS {
            assert_eq!(couche(e).is_some(), e.masquage() == Masquage::Calque, "{e:?}");
        }
    }

    #[test]
    fn un_panneau_a_cote_reste_a_l_ecran() {
        assert_eq!(a_gauche(628.0, 1920.0, px(520)), 628.0);
        assert_eq!(a_gauche(628.0, 1024.0, px(520)), 492.0);
        assert_eq!(a_gauche(628.0, 400.0, px(520)), MARGE);
        assert_eq!(a_gauche(628.0, 1024.0, auto()), 628.0);
    }
}
