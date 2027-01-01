//! Listes qui défilent : un panneau qui monte de la barre du bas s'arrête sous le bandeau ; plus
//! longue que la place, sa liste défile, à la molette ou en tirant l'ascenseur qui paraît à sa
//! droite (petit écran, grande échelle de l'interface, C-08).

use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::gabarit::Gabarit;
use crate::charte::{TOUCHE, TRAIT};
use crate::options::elements::Element;

/// Marge entre un panneau et la barre du bas (px).
pub(super) const MARGE: f32 = 12.0;
/// Défilement par cran de molette (px).
const CRAN: f32 = 84.0;
/// Largeur de l'ascenseur, et hauteur minimale de son curseur (px).
const ASCENSEUR: f32 = 8.0;
const CURSEUR: f32 = 16.0;
/// Écart entre la liste et l'ascenseur, et largeur qu'une liste laisse ainsi à sa droite (px).
const ECART: f32 = 4.0;
pub(super) const PRISE: f32 = ASCENSEUR + ECART;

/// Ce qui borne une liste : la hauteur du nœud `cadre`, posé où le dit sa racine (son `bottom`, sinon la barre du bas) ;
/// `reserve` px restent libres au-dessus ou au-dessous de lui.
#[derive(Debug, Clone, Copy)]
pub(super) struct Borne {
    pub cadre: Entity,
    pub reserve: f32,
}

impl Borne {
    /// Rien d'autre que le panneau.
    pub fn seul(cadre: Entity) -> Borne {
        Borne { cadre, reserve: 0.0 }
    }
}

/// Une liste qui défile : à la molette quand le curseur est sur `souris`. Sans borne, sa hauteur
/// vient de la mise en page.
#[derive(Component)]
pub(super) struct Defile {
    souris: Entity,
    borne: Option<Borne>,
    rail: Entity,
    curseur: Entity,
    /// Dans le menu des options : seule elle défile quand il est ouvert, et seulement alors.
    options: bool,
}

/// Pose dans `p`, à l'intérieur de `panneau`, posé sur la barre du bas, une liste qui défile
/// (`noeud` : sa disposition).
pub(super) fn poser(p: &mut ChildSpawnerCommands, panneau: Entity, noeud: Node, extra: impl Bundle) {
    poser_dans(p, panneau, Borne::seul(panneau), noeud, extra);
}

/// La même, dans un panneau que borne autre chose (une colonne de panneaux, de quoi garder libre) ; rend la liste.
pub(super) fn poser_dans(
    p: &mut ChildSpawnerCommands,
    souris: Entity,
    borne: Borne,
    noeud: Node,
    extra: impl Bundle,
) -> Entity {
    enveloppe(p, (Some(souris), Some(borne), false), Node::default(), noeud, extra)
}

/// Une liste qui prend la hauteur que son parent, une colonne, lui laisse.
pub(super) fn poser_libre(p: &mut ChildSpawnerCommands, noeud: Node, extra: impl Bundle) {
    let cadre = Node { flex_grow: 1.0, flex_basis: px(0), min_height: px(0), ..default() };
    enveloppe(p, (None, None, false), cadre, noeud, extra);
}

/// La liste du menu des options : sa hauteur, moindre quand son parent, une colonne, n'a pas la place.
pub(super) fn poser_options(p: &mut ChildSpawnerCommands, noeud: Node, extra: impl Bundle) {
    enveloppe(p, (None, None, true), Node { min_height: px(0), ..default() }, noeud, extra);
}

/// La liste et son ascenseur, côte à côte. La place de l'ascenseur est toujours prise : quand il
/// paraît, la liste ne change pas de largeur.
fn enveloppe(
    p: &mut ChildSpawnerCommands,
    (souris, borne, options): (Option<Entity>, Option<Borne>, bool),
    cadre: Node,
    mut noeud: Node,
    extra: impl Bundle,
) -> Entity {
    noeud.overflow = Overflow::scroll_y();
    noeud.flex_grow = 1.0;
    noeud.flex_basis = px(0);
    noeud.min_width = px(0);
    let mut e = p.spawn((RelativeCursorPosition::default(), Node { column_gap: px(ECART), ..cadre }));
    let souris = souris.unwrap_or(e.id());
    let mut liste = Entity::PLACEHOLDER;
    e.with_children(|c| {
        liste = c.spawn((noeud, extra)).id();
        let curseur = Node { position_type: PositionType::Absolute, width: percent(100), ..default() };
        let curseur = c.commands().spawn((curseur, BackgroundColor(TOUCHE))).id();
        let rail = c
            .spawn((
                RelativeCursorPosition::default(),
                Node { width: px(ASCENSEUR), flex_shrink: 0.0, ..default() },
                BackgroundColor(TRAIT),
                Visibility::Hidden,
            ))
            .add_child(curseur)
            .id();
        c.commands().entity(liste).insert(Defile { souris, borne, rail, curseur, options });
    });
    liste
}

/// Hauteur laissée à une liste (px d'interface) : de `haut`, sous le bandeau, au `bas` de son
/// cadre, moins `reste`, ce que ce cadre montre d'autre.
fn hauteur_permise(ecran: f32, haut: f32, bas: f32, reste: f32) -> f32 {
    (ecran - haut - bas - reste).max(0.0).floor()
}

/// Défilement après la molette : de `avant`, `delta` px vers le haut, sans dépasser `fin`.
fn defiler(avant: f32, delta: f32, fin: f32) -> f32 {
    (avant - delta).clamp(0.0, fin.max(0.0))
}

/// Curseur de l'ascenseur : haut et hauteur, en part du rail, pour une liste de `contenu` px dont
/// `vu` se voient (sur un rail de même hauteur), défilée de `y`.
fn ascenseur(vu: f32, contenu: f32, y: f32) -> (f32, f32) {
    let hauteur = (vu / contenu.max(1.0)).max(CURSEUR / vu.max(1.0)).min(1.0);
    let fin = (contenu - vu).max(1.0);
    ((y / fin).clamp(0.0, 1.0) * (1.0 - hauteur), hauteur)
}

/// Défilement qui met le milieu du curseur de l'ascenseur à la part `ou` du rail.
fn tirer(vu: f32, contenu: f32, ou: f32) -> f32 {
    let (_, hauteur) = ascenseur(vu, contenu, 0.0);
    ((ou - hauteur * 0.5) / (1.0 - hauteur).max(0.01)).clamp(0.0, 1.0) * (contenu - vu).max(0.0)
}

/// Tient chaque liste entre le bandeau et le bas de son cadre, et la fait défiler, à la molette ou
/// à l'ascenseur, quand elle est plus longue. Mesuré sur la mise en page de l'image d'avant.
#[allow(clippy::too_many_arguments)]
pub(super) fn ranger(
    g: Res<Gabarit>,
    molette: Res<AccumulatedMouseScroll>,
    (bouton, menu): (Res<ButtonInput<MouseButton>>, Res<super::options::Menu>),
    (parents, elements): (Query<&ChildOf>, Query<&Element>),
    cadres: Query<&ComputedNode>,
    curseurs: Query<&RelativeCursorPosition>,
    mut listes: Query<(Entity, &Defile, &ComputedNode, &mut Node, &mut ScrollPosition)>,
    mut rails: Query<&mut Visibility>,
    mut noeuds: Query<&mut Node, Without<Defile>>,
    mut tire: Local<Option<Entity>>,
) {
    let k = crate::accessibilite::echelle_ui();
    let delta = match molette.unit {
        MouseScrollUnit::Line => molette.delta.y * CRAN,
        MouseScrollUnit::Pixel => molette.delta.y / k,
    };
    if !bouton.pressed(MouseButton::Left) {
        *tire = None;
    }
    for (e, d, l, mut noeud, mut defilement) in &mut listes {
        if d.options != menu.ouvert {
            continue;
        }
        let inv = l.inverse_scale_factor();
        if let Some((b, c)) = d.borne.and_then(|x| Some((x, cadres.get(x.cadre).ok()?)))
            && let Ok(&x) = elements.get(parents.root_ancestor(b.cadre))
        {
            let bas = match noeuds.get(parents.root_ancestor(b.cadre)).map(|n| n.bottom) {
                Ok(Val::Px(y)) => y,
                _ => g.bas(x),
            };
            let reste = (c.size().y - l.size().y) * inv;
            let haut = px(hauteur_permise(g.ecran(x).y, g.haut(x), bas + b.reserve, reste));
            if noeud.max_height != haut {
                noeud.max_height = haut;
            }
        }
        // Rien au-delà de ce qui se voit (ou panneau fermé) : en haut.
        let (vu, contenu) = (l.size().y * inv, l.content_size().y * inv);
        let fin = (contenu - vu).max(0.0);
        let deborde = fin >= 1.0;
        let rail = curseurs.get(d.rail).ok().filter(|_| deborde);
        if bouton.just_pressed(MouseButton::Left) && rail.is_some_and(|r| r.cursor_over) {
            *tire = Some(e);
        }
        let ou = rail.filter(|_| *tire == Some(e)).and_then(|r| r.normalized);
        let y = match ou {
            Some(p) => tirer(vu, contenu, p.y + 0.5),
            None => {
                let dessus = curseurs.get(d.souris).is_ok_and(|r| r.cursor_over);
                defiler(defilement.y, if dessus { delta } else { 0.0 }, fin)
            }
        };
        if defilement.y != y {
            defilement.y = y;
        }
        if let Ok(mut v) = rails.get_mut(d.rail) {
            v.set_if_neq(if deborde { Visibility::Inherited } else { Visibility::Hidden });
        }
        let (haut, hauteur) = ascenseur(vu, contenu, y);
        if let Ok(mut n) = noeuds.get_mut(d.curseur)
            && deborde
            && (n.top, n.height) != (percent(haut * 100.0), percent(hauteur * 100.0))
        {
            (n.top, n.height) = (percent(haut * 100.0), percent(hauteur * 100.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_liste_tient_sous_le_bandeau_et_defile() {
        // 1280 × 720, bandeau d'une rangée, 80 px de titre et d'aide : du bandeau à la barre.
        let bas = 64.0;
        assert_eq!(hauteur_permise(720.0, 48.0, bas, 80.0), 528.0);
        // Écran trop petit pour quoi que ce soit : rien, jamais une hauteur négative.
        assert_eq!(hauteur_permise(100.0, 48.0, bas, 80.0), 0.0);
        // Vers le bas (molette négative), jusqu'à la fin ; vers le haut, jusqu'au début.
        assert_eq!(defiler(0.0, -CRAN, 100.0), CRAN);
        assert_eq!(defiler(CRAN, -CRAN, 100.0), 100.0);
        assert_eq!(defiler(50.0, CRAN, 100.0), 0.0);
        // La liste raccourcit : le défilement suit.
        assert_eq!(defiler(100.0, 0.0, 30.0), 30.0);
        assert_eq!(defiler(100.0, 0.0, 0.0), 0.0);
    }

    #[test]
    fn l_ascenseur_dit_ou_l_on_est_et_se_tire() {
        // 400 px vus sur 1 000 : deux cinquièmes du rail, du haut au bas.
        assert_eq!(ascenseur(400.0, 1000.0, 0.0), (0.0, 0.4));
        assert_eq!(ascenseur(400.0, 1000.0, 600.0), (0.6, 0.4));
        // Liste très longue : le curseur garde une hauteur qui se voit et s'attrape.
        assert_eq!(ascenseur(400.0, 100_000.0, 0.0).1, CURSEUR / 400.0);
        // Tiré à une place, il y est.
        for y in [0.0, 150.0, 600.0] {
            let (haut, hauteur) = ascenseur(400.0, 1000.0, y);
            assert!((tirer(400.0, 1000.0, haut + hauteur * 0.5) - y).abs() < 0.01);
        }
        assert_eq!(tirer(400.0, 1000.0, -3.0), 0.0);
        assert_eq!(tirer(400.0, 1000.0, 3.0), 600.0);
    }
}
