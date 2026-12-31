//! Cargaison en arbre repliable (D-05), dans les cartes de la sélection et la liste des dépôts : ses lignes, et le clic
//! qui en déplie une. La logique pure est dans [`crate::cargaison`].

use std::collections::BTreeSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::renvois::mener;
use crate::cargaison::{Ligne, Noeud, Porteur};
use crate::charte::*;
use crate::renvois::de_la_chose;

/// Retrait d'un niveau (px) ; place du signe d'une ligne qui se déplie.
const RETRAIT: f32 = 12.0;

/// Ce que le joueur a déplié, gardé d'une sélection à l'autre.
#[derive(Resource, Default)]
pub(super) struct Deplies(BTreeSet<(Porteur, Noeud)>);

impl Deplies {
    /// Déplie ce nœud, ou le replie.
    fn basculer(&mut self, porteur: Porteur, noeud: Noeud) {
        if !self.0.remove(&(porteur, noeud)) {
            self.0.insert((porteur, noeud));
        }
    }

    /// Ce nœud de ce porteur est déplié.
    pub(super) fn ouvert(&self, porteur: Porteur, noeud: Noeud) -> bool {
        self.0.contains(&(porteur, noeud))
    }

    /// Les nœuds dépliés de ce porteur.
    pub(super) fn de(&self, porteur: Porteur) -> impl Fn(Noeud) -> bool + '_ {
        move |noeud| self.ouvert(porteur, noeud)
    }
}

/// Une ligne qui se déplie : à qui elle est, laquelle.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) struct BoutonNoeud(Porteur, Noeud);

/// Lignes qui se déplient, à l'écran. Elles sont dans une carte ou un dépôt qui se cliquent aussi : sur l'une d'elles,
/// le clic n'est pas pour lui.
#[derive(SystemParam)]
pub(super) struct Noeuds<'w, 's>(Query<'w, 's, &'static RelativeCursorPosition, With<BoutonNoeud>>);

impl Noeuds<'_, '_> {
    /// Le curseur est sur l'une d'elles.
    pub(super) fn survoles(&self) -> bool {
        self.0.iter().any(RelativeCursorPosition::cursor_over)
    }
}

/// Un clic déplie une ligne, ou la replie.
pub(super) fn deplier(
    souris: Res<ButtonInput<MouseButton>>,
    mut deplies: ResMut<Deplies>,
    mut noeuds: Query<(&BoutonNoeud, &RelativeCursorPosition, &mut BackgroundColor)>,
) {
    let mut clic = None;
    for (b, r, mut fond) in &mut noeuds {
        let dessus = r.cursor_over();
        fond.set_if_neq(BackgroundColor(if dessus { ACTIF } else { Color::NONE }));
        if dessus && souris.just_pressed(MouseButton::Left) {
            clic = Some(*b);
        }
    }
    if let Some(BoutonNoeud(porteur, noeud)) = clic {
        deplies.basculer(porteur, noeud);
    }
}

/// Ce qui fait d'une ligne un bouton, si elle a quelque chose dessous.
pub(super) fn bouton(porteur: Porteur, l: &Ligne) -> Option<impl Bundle> {
    let (noeud, _) = l.noeud?;
    Some((BoutonNoeud(porteur, noeud), RelativeCursorPosition::default(), BackgroundColor(Color::NONE)))
}

/// Le signe d'une ligne : « + » elle se déplie, « – » elle l'est ; jamais par la seule couleur (C-08).
pub(super) fn signe(l: &Ligne) -> &'static str {
    match l.noeud {
        Some((_, true)) => "–",
        Some((_, false)) => "+",
        None => "",
    }
}

/// Les lignes d'une cargaison, l'une sous l'autre.
pub(super) fn arbre(p: &mut ChildSpawnerCommands, porteur: Porteur, lignes: &[Ligne]) {
    for l in lignes {
        let rangee = Node {
            column_gap: px(10),
            justify_content: JustifyContent::SpaceBetween,
            padding: UiRect::left(px(RETRAIT * f32::from(l.niveau))),
            ..default()
        };
        let mut e = p.spawn(rangee);
        if let Some(b) = bouton(porteur, l) {
            e.insert(b);
        }
        mener(&mut e, l.chose.map(de_la_chose));
        e.with_children(|r| {
            r.spawn(Node { flex_shrink: 1.0, ..default() }).with_children(|n| {
                n.spawn(Node { width: px(RETRAIT), flex_shrink: 0.0, ..default() }).with_child(texte(
                    signe(l),
                    17.0,
                    TOUCHE,
                ));
                n.spawn(texte(l.nom.clone(), 17.0, DOUX));
            });
            r.spawn(texte(l.quantite.clone(), 17.0, PAPIER));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_depot_a_ses_lignes_depliees() {
        let mut d = Deplies::default();
        let (ici, la, n) = (Porteur::Depot(3), Porteur::Depot(4), Noeud::Ressource(2));
        d.basculer(ici, n);
        assert!(d.de(ici)(n) && !d.de(ici)(Noeud::Conteneurs) && !d.de(la)(n));
        d.basculer(ici, n);
        assert!(!d.de(ici)(n), "un second clic replie");
    }
}
