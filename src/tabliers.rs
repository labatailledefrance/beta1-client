//! Tabliers en logique pure : le dessus des ponts du génie (A-08) et des plaques au sol bâties, pistes sommaires (B-07),
//! emplacements d'avion et zones de poser. Ce qui passe dessus est porté au-dessus de l'eau, ou de la terre ; sous une
//! plaque, le sol est aplani.

use beta1_common::emprise::Emprise;
use beta1_common::geo::Pos;

/// Largeur de terre mise à niveau autour d'une plaque (m) : au moins la diagonale d'une pièce du relief façonné, qui sinon
/// remonterait au-dessus de son bord.
const BERME: f32 = 1.5;
/// Au-delà, un talus à 45° remonte jusqu'au sol, sur cette largeur au plus (m).
const TALUS: f32 = 3.0;
/// Ce que le sol peut dépasser de la base d'une plaque (m) : moins que son épaisseur, et un sol plat n'est pas à reprendre.
const JEU: f32 = 0.02;

/// Le dessus d'un pont, d'un tronçon de piste ou d'une autre plaque : un plan le long de son axe, et une rampe à chaque bout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tablier {
    /// Son emprise.
    pub emprise: Emprise,
    /// Altitude de sa base au centre (m), et ce qu'elle monte par mètre vers l'avant.
    pub base: f32,
    pub pente: f32,
    /// Hauteur du tablier au-dessus de sa base (m).
    pub hauteur: f32,
    /// Longueur de ses rampes (m) ; 0 : aucune.
    pub rampe: f32,
    /// Une plaque posée au sol, que ses bâtisseurs ont aplani dessous : aucune bosse ne la traverse. Un pont, lui, passe
    /// au-dessus de ce qu'il y a.
    pub au_sol: bool,
}

impl Tablier {
    /// Altitude du dessus en `p` (m) ; `None` à côté.
    pub fn altitude(&self, p: Pos) -> Option<f32> {
        let [long, travers] = self.emprise.repere(p);
        let au_bout = self.emprise.demi[0] - long.abs();
        if au_bout < 0.0 || travers.abs() > self.emprise.demi[1] {
            return None;
        }
        let monte = if au_bout < self.rampe { au_bout / self.rampe } else { 1.0 };
        Some(self.base + self.pente * long + self.hauteur * monte)
    }

    /// Jusqu'où le sol peut monter en `p` (m) : sous une plaque et sa berme, à [`JEU`] de sa base ; autour, le talus. `None` plus loin, et pour un pont.
    pub fn plafond(&self, p: Pos) -> Option<f32> {
        if !self.au_sol {
            return None;
        }
        let ([long, travers], [l, w]) = (self.emprise.repere(p), self.emprise.demi);
        let talus = ((long.abs() - l).max(travers.abs() - w) - BERME).max(0.0);
        (talus <= TALUS).then(|| self.base + self.pente * long.clamp(-l, l) + JEU + talus)
    }

    /// Plan sous lequel passe en `p` un relief trop lâche pour une berme (m) : la base de la plaque, prolongée à `marge` m
    /// autour d'elle. `None` plus loin, et pour un pont.
    pub fn plan(&self, p: Pos, marge: f32) -> Option<f32> {
        let ([long, travers], [l, w]) = (self.emprise.repere(p), self.emprise.demi);
        let dessous = self.au_sol && long.abs() <= l + marge && travers.abs() <= w + marge;
        dessous.then_some(self.base + self.pente * long + JEU)
    }

    /// Demi-étendue (m) de ce que [`plafond`](Self::plafond) couvre, le long de x et de y.
    pub fn etendue(&self) -> [f32; 2] {
        let ([ax, ay], [l, w]) = (self.emprise.axe.map(f32::abs), self.emprise.demi.map(|d| d + BERME + TALUS));
        [ax * l + ay * w, ay * l + ax * w]
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::geo::TileId;

    use super::*;

    #[test]
    fn le_sol_s_arrete_sous_une_plaque_et_remonte_autour() {
        let ici = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };
        let emprise = Emprise::new(ici, 0, 60.0, 30.0);
        let t = Tablier { emprise, base: 10.0, pente: 0.02, hauteur: 0.06, rampe: 0.0, au_sol: true };
        let plafond = |x: f32, y: f32| t.plafond(ici.offset([x, y]));
        let pres = |p: Option<f32>, z: f32| assert!((p.unwrap() - z).abs() < 1e-3, "{p:?} pour {z}");
        pres(plafond(0.0, 0.0), 10.0 + JEU);
        pres(plafond(20.0, 15.0 + BERME), 10.4 + JEU);
        pres(plafond(-30.0 - BERME - 2.0, 0.0), 9.4 + JEU + 2.0);
        assert_eq!(plafond(0.0, 15.0 + BERME + TALUS + 0.1), None);
        assert_eq!(t.etendue(), [34.5, 19.5]);
    }
}
