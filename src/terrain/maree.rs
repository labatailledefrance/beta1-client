//! Marée (A-11, G-02) : prévisible, elle se calcule au client comme au serveur, sans rien au protocole. La mer se dessine à
//! son niveau ([`crate::mer`]), plate, le même pour toute la vue : celui de la côte la plus proche du point visé.

use beta1_common::geo::{Pos, TileId};
use beta1_common::marees::{Arguments, Marees};
use bevy::prelude::*;

use super::Terrain;
use crate::app::VueRes;
use crate::relief::MER;
use crate::state::StateRes;

/// La mer dessinée ne descend pas plus près (m) du fond des tiles qui n'ont pas de relief : il se découvrirait.
const MARGE: f32 = 0.1;
/// De combien (m) la marée change avant que le niveau dessiné la suive : quelques secondes.
const PAS: f32 = 0.002;

/// Où la marée se lit : la tile du point visé, et la tile côtière la plus proche d'elle, s'il y en a une.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Cote {
    vise: TileId,
    port: Option<TileId>,
}

/// Le niveau de la mer suit la marée de la côte la plus proche ; loin de toute côte, il garde le dernier.
pub(super) fn maree(etat: Res<StateRes>, vue: Res<VueRes>, mut terrain: ResMut<Terrain>) {
    let (Some(v), Some(ms)) = (&vue.0, etat.0.heure(0.0)) else { return };
    let vise = v.centre.tile;
    let Some(marees) = terrain.marees() else { return };
    let cote = terrain
        .cote
        .filter(|c| c.vise == vise)
        .unwrap_or_else(|| Cote { vise, port: marees.cote(Pos { tile: vise, local: [0.0; 2] }).map(|c| c.tile) });
    let hauteur = cote.port.and_then(|t| marees.hauteur(t, &Arguments::new(ms)));
    terrain.cote = Some(cote);
    if let Some(h) = hauteur.map(|h| (h as f32).max(MER + MARGE))
        && (h - terrain.niveau_mer).abs() > PAS
    {
        terrain.niveau_mer = h;
    }
}

impl Terrain {
    /// Niveau de la mer dessinée (m, système d'altitude du relief) ; 0 tant qu'on ne connaît pas la marée.
    pub(crate) fn niveau_mer(&self) -> f32 {
        self.niveau_mer
    }

    /// Marées de la publication, une fois lues et corrigées par le catalogue ; `None` avant, ou sans.
    pub fn marees(&self) -> Option<&Marees> {
        self.marees.as_ref()?.as_ref().filter(|_| super::decodage::marees_pretes(self))
    }

    /// Prochaine pleine ou basse mer de la tile `t` après `ms` (heure UTC), dans les 13 h : (heure,
    /// hauteur dans le système du relief en m, pleine mer) ; `None` hors des tiles côtières.
    pub fn prochaine_maree(&self, t: TileId, ms: i64) -> Option<(i64, f64, bool)> {
        let m = self.marees.as_ref()?.as_ref()?;
        m.extremes(t, ms, ms + 13 * 3_600_000).into_iter().find(|e| e.0 > ms)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use beta1_common::marees::Constantes;

    use bevy::ecs::system::RunSystemOnce;

    use super::super::essais::{centre, tile_en};
    use super::*;

    /// Marées d'une tile : la seule onde M2, de 2 m, autour de 0,5 m.
    pub fn marees(tile: TileId) -> Marees {
        let m2 = beta1_common::marees::onde_par_nom("M2").unwrap() as u8;
        let c = Constantes { tile, niveau_moyen: 50, plus_haute: 210, plus_basse: -210, ondes: vec![(2000, 0)] };
        Marees::new(vec![m2], vec![c]).unwrap()
    }

    #[test]
    fn prochaine_pleine_ou_basse_mer() {
        let ms = 1_796_817_600_000;
        let mut t = Terrain::default();
        assert_eq!(t.prochaine_maree(tile_en(146), ms), None, "marées pas encore lues");
        t.marees = Some(Some(marees(tile_en(146))));
        assert_eq!(t.prochaine_maree(tile_en(147), ms), None, "tile hors des marées");
        // Deux étales qui se suivent : une pleine et une basse mer, à un peu plus de 6 h.
        let (h1, z1, pleine1) = t.prochaine_maree(tile_en(146), ms).unwrap();
        let (h2, z2, pleine2) = t.prochaine_maree(tile_en(146), h1 + 60_000).unwrap();
        assert!(ms < h1 && pleine1 != pleine2);
        assert!((360..390).contains(&((h2 - h1) / 60_000)), "{} min", (h2 - h1) / 60_000);
        assert!((z1 - z2).abs() > 3.0 && (z1 + z2 - 1.0).abs() < 0.1, "{z1} et {z2}");
    }

    #[test]
    fn la_mer_suit_la_maree_de_la_cote_la_plus_proche() {
        let mut w = World::new();
        let mut t = Terrain::default();
        assert_eq!(t.niveau_mer(), 0.0, "sans marée");
        t.marees = Some(Some(marees(tile_en(146))));
        t.marees_surchargees = true;
        w.insert_resource(t);
        w.init_resource::<StateRes>();
        w.insert_resource(VueRes(Some(crate::vue::Vue::new(centre(tile_en(150))))));
        // Un jour entier, heure par heure : elle monte et descend de 2 m autour de 0,5 m, jamais sous le fond.
        let mut niveaux = Vec::new();
        for h in 0..24 {
            w.resource_mut::<StateRes>().0.horloge = Some((0, 1_796_817_600_000 + h * 3_600_000));
            w.run_system_once(maree).unwrap();
            niveaux.push(w.resource::<Terrain>().niveau_mer());
        }
        let (bas, haut) = niveaux.iter().fold((f32::MAX, f32::MIN), |(b, h), z| (b.min(*z), h.max(*z)));
        assert!((-1.7..-1.0).contains(&bas) && (2.0..2.7).contains(&haut), "{niveaux:?}");
        // Loin de toute côte, le dernier niveau reste.
        w.insert_resource(VueRes(Some(crate::vue::Vue::new(centre(tile_en(300))))));
        w.run_system_once(maree).unwrap();
        assert_eq!(w.resource::<Terrain>().niveau_mer(), niveaux[23]);
    }
}
