//! Actions en cours (D-04) : leur nom, ce qu'en dit le panneau de sélection, et la place que
//! leurs barres prennent à l'écran. Les barres elles-mêmes sont dans [`crate::avancement`].

use std::collections::BTreeSet;

use bevy::prelude::*;

use beta1_common::protocol::{ActionVue, GenreAction};

/// Écart laissé entre une barre et ce qui s'en écarte (px d'interface).
const ECART: f32 = 2.0;

/// Nom d'une action.
pub fn nom(g: GenreAction) -> &'static str {
    match g {
        GenreAction::Chargement => "Chargement",
        GenreAction::Dechargement => "Déchargement",
        GenreAction::Carburant => "Carburant",
        GenreAction::Munitions => "Munitions",
        GenreAction::MiseEnBatterie => "Mise en batterie",
        GenreAction::MissionDeFeu => "Mission de feu",
        GenreAction::Soins => "Opération",
        GenreAction::Decontamination => "Décontamination",
        GenreAction::Incineration => "Incinération",
        GenreAction::Inhumation => "Mise en terre",
        GenreAction::Largage => "Largage",
        GenreAction::Emballage => "Emballage",
        GenreAction::Deballage => "Déballage",
        GenreAction::Attelage => "Attelage",
        GenreAction::Reparation => "Réparation",
    }
}

/// Se fait sans ordre, l'unité tient sa position pendant ce temps : le plein, les munitions,
/// les soins, la réparation en atelier.
fn sans_ordre(g: GenreAction) -> bool {
    matches!(g, GenreAction::Carburant | GenreAction::Munitions | GenreAction::Soins | GenreAction::Reparation)
}

/// Ce que font sur ordre les unités `choisies`, sans but où aller : le nom de leur travail et son
/// détail (part faite, à leur moyenne ; combien y sont, si ce n'est pas toutes). `None` : aucune
/// ne travaille, elles tiennent.
pub fn travail(choisies: &BTreeSet<u32>, actions: &[ActionVue]) -> Option<(&'static str, String)> {
    let faites: Vec<&ActionVue> =
        actions.iter().filter(|a| !sans_ordre(a.genre) && choisies.contains(&a.numero)).collect();
    let premiere = faites.first()?;
    if faites.iter().any(|a| a.genre != premiere.genre) {
        return Some(("Divers", "travaux différents".to_owned()));
    }
    let (n, total) = (faites.len(), choisies.len());
    let part = faites.iter().map(|a| usize::from(a.part)).sum::<usize>() / n;
    let combien = if n < total { format!("{n} sur {total}") } else { "en cours".to_owned() };
    Some((nom(premiere.genre), format!("{combien} · {part} %")))
}

/// Place des barres affichées (px d'interface), envoyée à chaque image une fois qu'elles sont
/// placées : ce qui se dessine dans le monde s'en écarte.
#[derive(Message)]
pub struct BarresPlacees(pub Vec<Rect>);

/// Coin haut gauche d'un nœud de `taille` qui se poserait en `coin` : remonté au-dessus des
/// barres qu'il couvrirait.
pub fn degager(barres: &[Rect], mut coin: Vec2, taille: Vec2) -> Vec2 {
    // Il ne fait que monter : chaque barre le pousse une fois au plus.
    for _ in barres {
        let place = Rect::from_corners(coin, coin + taille);
        let Some(b) = barres.iter().find(|b| !b.intersect(place).is_empty()) else { break };
        coin.y = b.min.y - ECART - taille.y;
    }
    coin
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(numero: u32, genre: GenreAction, part: u8) -> ActionVue {
        ActionVue { numero, genre, part }
    }

    #[test]
    fn un_travail_sur_ordre_n_est_pas_tenir() {
        use GenreAction::{Carburant, Chargement, Deballage, Emballage, Munitions, Soins};
        let deux = BTreeSet::from([1, 2]);
        assert_eq!(travail(&deux, &[]), None);
        // Fait sans ordre, ou par une autre unité : elles tiennent.
        assert_eq!(travail(&deux, &[action(1, Carburant, 10), action(2, Munitions, 10), action(1, Soins, 5)]), None);
        assert_eq!(travail(&deux, &[action(3, Chargement, 10)]), None);
        // Toutes au même travail, puis une seule.
        let v = [action(1, Emballage, 20), action(2, Emballage, 41)];
        assert_eq!(travail(&deux, &v), Some(("Emballage", "en cours · 30 %".to_owned())));
        let v = [action(1, Carburant, 90), action(2, Deballage, 41)];
        assert_eq!(travail(&deux, &v), Some(("Déballage", "1 sur 2 · 41 %".to_owned())));
        let v = [action(1, Chargement, 90), action(2, Deballage, 41)];
        assert_eq!(travail(&deux, &v).map(|t| t.0), Some("Divers"));
    }

    #[test]
    fn le_symbole_monte_au_dessus_des_barres() {
        let (barre, taille) = (|y: f32| Rect::new(100.0, y, 200.0, y + 34.0), Vec2::new(40.0, 28.0));
        let coin = Vec2::new(130.0, 300.0);
        // Rien dessous, ou à côté : il ne bouge pas.
        assert_eq!(degager(&[], coin, taille), coin);
        assert_eq!(degager(&[barre(328.0), barre(200.0)], coin, taille), coin);
        assert_eq!(degager(&[barre(300.0)], Vec2::new(200.0, 300.0), taille), Vec2::new(200.0, 300.0));
        // Deux barres empilées : au-dessus des deux, dans un ordre ou dans l'autre.
        for barres in [[barre(310.0), barre(276.0)], [barre(276.0), barre(310.0)]] {
            assert_eq!(degager(&barres, coin, taille), Vec2::new(130.0, 246.0));
        }
    }
}
