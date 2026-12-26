//! Coupe du remblai sous une construction en main (CONSTRUCTIONS.md) : le terrain, la terre à mettre dessus, puis
//! l'élément, dans le sens où il en faut le plus ; et la même chose en mots.

use bevy::prelude::*;

use beta1_common::catalogue::TypeConstruction;

use crate::charte::{CUIVRE, DOUX, PAPIER, TRAIT_CLAIR, texte};
use crate::constructions::Placement;
use crate::nombres::nombre;

/// Colonnes de la coupe.
const COLONNES: usize = 24;
/// Hauteur de la coupe (px).
const HAUTEUR: f32 = 72.0;
/// Terrain montré sous le point le plus bas, et élément montré au plus, en parts de la plus grande hauteur de terre.
const SOUS_SOL: f32 = 0.4;
const DESSUS: f32 = 1.5;

/// Ce que montre la coupe.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Coupe {
    /// Terre sous chacun de ses deux bouts (m, au décimètre).
    terre: [f32; 2],
    /// Hauteur de l'élément (m).
    hauteur: f32,
    /// Le long de l'élément ; sinon, en travers.
    en_long: bool,
}

impl Coupe {
    /// Coupe de l'élément du type `t` posé en `p` ; `None` : il ne lui faut pas de terre, ou presque pas.
    pub(super) fn de(t: &TypeConstruction, p: &Placement) -> Option<Coupe> {
        // Coins : avant droit, avant gauche, arrière gauche, arrière droit.
        let [ad, ag, rg, rd] = p.sols.map(|s| (p.base - s).max(0.0));
        let bout = |a: f32, b: f32| ((a + b) * 5.0).round() / 10.0;
        let (long, travers) = ([bout(rg, rd), bout(ag, ad)], [bout(ag, rg), bout(ad, rd)]);
        let ecart = |x: [f32; 2]| (x[0] - x[1]).abs();
        let en_long = ecart(long) >= ecart(travers);
        let terre = if en_long { long } else { travers };
        (p.remblai > 0.0 && terre != [0.0; 2]).then_some(Coupe { terre, hauteur: t.hauteur, en_long })
    }

    /// Hauteurs (px) de l'élément, de la terre et du terrain dans la colonne `k`, de haut en bas.
    fn colonne(&self, k: usize) -> [f32; 3] {
        let haut = self.terre[0].max(self.terre[1]);
        let element = self.hauteur.min(haut * DESSUS);
        let echelle = HAUTEUR / (element + haut * (1.0 + SOUS_SOL));
        let x = (k as f32 + 0.5) / COLONNES as f32;
        let terre = self.terre[0] + (self.terre[1] - self.terre[0]) * x;
        [element, terre, haut * (1.0 + SOUS_SOL) - terre].map(|m| m * echelle)
    }

    /// La même chose en mots.
    fn legende(&self) -> String {
        let sens = if self.en_long { "en long" } else { "en travers" };
        let bout = |x: f32| if x > 0.0 { format!("{} m de terre", nombre(x)) } else { "rien".to_owned() };
        format!("Coupe {sens} : {} d'un côté, {} de l'autre", bout(self.terre[0]), bout(self.terre[1]))
    }
}

/// Ajoute la coupe à la fiche.
pub(super) fn poser(i: &mut ChildSpawnerCommands, c: &Coupe) {
    i.spawn(texte(c.legende(), 18.0, DOUX));
    i.spawn(Node { width: percent(100), height: px(HAUTEUR), ..default() }).with_children(|r| {
        for k in 0..COLONNES {
            r.spawn(Node { flex_grow: 1.0, flex_direction: FlexDirection::Column, ..default() }).with_children(|c1| {
                for (h, couleur) in c.colonne(k).into_iter().zip([PAPIER, CUIVRE, TRAIT_CLAIR]) {
                    c1.spawn((Node { width: percent(100), height: px(h), ..default() }, BackgroundColor(couleur)));
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constructions::Accroche;
    use beta1_common::geo::{Pos, TileId};

    fn placement(sols: [f32; 4], remblai: f32) -> Placement {
        let pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0; 2] };
        let accroche = Accroche::Libre;
        Placement { genre: 0, pos, cap: 0, niveau: 0, accroche, base: 10.0, pente: 0.0, sols, remblai, refus: None }
    }

    #[test]
    fn la_coupe_suit_la_plus_forte_pente() {
        let c = crate::constructions::tests::catalogue();
        let t = &c.constructions()[0];
        // Le sol descend vers l'arrière, d'un mètre : la terre est à l'arrière.
        let a = Coupe::de(t, &placement([10.0, 10.0, 9.0, 9.0], 5.0)).unwrap();
        assert!(a.en_long && a.terre == [1.0, 0.0], "{a:?}");
        assert!(a.legende().starts_with("Coupe en long : 1 m de terre d'un côté, rien"), "{}", a.legende());
        // Vers la droite : en travers.
        let b = Coupe::de(t, &placement([9.0, 10.0, 10.0, 9.0], 5.0)).unwrap();
        assert!(!b.en_long && b.terre == [0.0, 1.0], "{b:?}");
        // Chaque colonne remplit toute la hauteur ; la terre diminue vers le haut de la pente.
        for k in 0..COLONNES {
            assert!((a.colonne(k).iter().sum::<f32>() - HAUTEUR).abs() < 1e-3, "colonne {k}");
        }
        assert!(a.colonne(0)[1] > a.colonne(COLONNES - 1)[1]);
        // À plat, rien à montrer.
        assert_eq!(Coupe::de(t, &placement([10.0; 4], 0.0)), None);
    }
}
