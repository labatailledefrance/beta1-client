//! Listes qui défilent : une liste posée dans un panneau qui monte de la barre du bas s'arrête
//! sous le bandeau ; plus longue, la molette la fait défiler (petit écran, grande échelle de
//! l'interface, C-08).

use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::{BARRE, Bandeau};
use crate::charte::{AMI, texte};

/// Marge entre un panneau et la barre du bas (px).
pub(super) const MARGE: f32 = 12.0;
/// Défilement par cran de molette (px).
const CRAN: f32 = 84.0;

/// Une liste qui défile, dans `panneau` ; `suite` dit qu'elle continue.
#[derive(Component)]
pub(super) struct Defile {
    panneau: Entity,
    suite: Entity,
}

/// Pose dans `p`, à l'intérieur de `panneau`, une liste qui défile (`noeud` : sa disposition).
pub(super) fn poser(p: &mut ChildSpawnerCommands, panneau: Entity, mut noeud: Node, extra: impl Bundle) {
    noeud.overflow = Overflow::scroll_y();
    let liste = p.spawn((noeud, extra)).id();
    let cachee = Node { display: Display::None, ..default() };
    let suite = p.spawn((texte("Molette : la suite de la liste", 17.0, AMI), cachee)).id();
    p.commands().entity(liste).insert(Defile { panneau, suite });
}

/// Hauteur laissée à une liste (px d'interface) : de `haut`, sous le bandeau, à la barre du bas,
/// moins `reste`, ce que son panneau montre d'autre.
fn hauteur_permise(ecran: f32, haut: f32, reste: f32) -> f32 {
    (ecran - haut - BARRE - MARGE - reste).max(0.0).floor()
}

/// Défilement après la molette : de `avant`, `delta` px vers le haut, sans dépasser `fin`.
fn defiler(avant: f32, delta: f32, fin: f32) -> f32 {
    (avant - delta).clamp(0.0, fin.max(0.0))
}

/// Tient chaque liste entre le bandeau et la barre du bas, et la fait défiler à la molette quand
/// elle est plus longue. Mesuré sur la mise en page de l'image d'avant.
pub(super) fn ranger(
    fenetres: Query<&Window>,
    molette: Res<AccumulatedMouseScroll>,
    bandeau: Query<&ComputedNode, With<Bandeau>>,
    panneaux: Query<(&ComputedNode, &RelativeCursorPosition)>,
    mut listes: Query<(&Defile, &ComputedNode, &mut Node, &mut ScrollPosition)>,
    mut suites: Query<&mut Node, Without<Defile>>,
) {
    let (Ok(f), Ok(b)) = (fenetres.single(), bandeau.single()) else { return };
    let k = crate::accessibilite::echelle_ui();
    let delta = match molette.unit {
        MouseScrollUnit::Line => molette.delta.y * CRAN,
        MouseScrollUnit::Pixel => molette.delta.y / k,
    };
    for (d, l, mut noeud, mut defilement) in &mut listes {
        let Ok((p, souris)) = panneaux.get(d.panneau) else { continue };
        let inv = l.inverse_scale_factor();
        let haut = hauteur_permise(f.height() / k, super::dessous(b), (p.size().y - l.size().y) * inv);
        if noeud.max_height != px(haut) {
            noeud.max_height = px(haut);
        }
        // Rien au-delà de ce qui se voit (ou panneau fermé) : en haut.
        let fin = ((l.content_size().y - l.size().y) * inv).max(0.0);
        let y = defiler(defilement.y, if souris.cursor_over { delta } else { 0.0 }, fin);
        if defilement.y != y {
            defilement.y = y;
        }
        let voulu = if fin >= 1.0 { Display::Flex } else { Display::None };
        if let Ok(mut n) = suites.get_mut(d.suite)
            && n.display != voulu
        {
            n.display = voulu;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_liste_tient_sous_le_bandeau_et_defile() {
        // 1280 × 720, bandeau d'une rangée, 80 px de titre et d'aide : du bandeau à la barre.
        let h = hauteur_permise(720.0, 48.0, 80.0);
        assert_eq!(h, 720.0 - 48.0 - 80.0 - BARRE - MARGE);
        // Écran trop petit pour quoi que ce soit : rien, jamais une hauteur négative.
        assert_eq!(hauteur_permise(100.0, 48.0, 80.0), 0.0);
        // Vers le bas (molette négative), jusqu'à la fin ; vers le haut, jusqu'au début.
        assert_eq!(defiler(0.0, -CRAN, 100.0), CRAN);
        assert_eq!(defiler(CRAN, -CRAN, 100.0), 100.0);
        assert_eq!(defiler(50.0, CRAN, 100.0), 0.0);
        // La liste raccourcit : le défilement suit.
        assert_eq!(defiler(100.0, 0.0, 30.0), 30.0);
        assert_eq!(defiler(100.0, 0.0, 0.0), 0.0);
    }
}
