//! Marée sur l'estran des tiles côtières (A-11, G-02) : prévisible, elle se calcule au client
//! comme au serveur, sans rien au protocole.

use beta1_common::geo::TileId;
use beta1_common::marees::{Arguments, Marees};
use beta1_common::tile::passage;
use bevy::prelude::*;

use super::{Terrain, Tuile, maillage::image_classes};
use crate::app::StateRes;
use crate::rendu::{MatSol, SolExt};
use crate::sol;

/// Une minute de jeu, en millisecondes.
const MINUTE: i64 = 60_000;

/// Les marées sont connues (prêtes ou absentes) ; prêtes, elles attendent les surcharges du
/// catalogue (reçu au handshake) pour que l'estran suive la même plus haute mer qu'au serveur.
pub(super) fn pretes(t: &Terrain) -> bool {
    match &t.marees {
        None => false,
        Some(None) => true,
        Some(Some(_)) => t.marees_surchargees || t.au_menu,
    }
}

/// Classes du sol d'une tile côtière sous une marée : les `couvertes` premières cases de
/// l'estran sont dans l'eau (classe « mer »), une case de mer découverte est de la grève
/// (classe « sable ») ; les autres gardent leur classe.
fn classes_sous_maree(base: &[u8], estran: &[(u32, i32)], couvertes: usize) -> Vec<u8> {
    let mut cl = base.to_vec();
    for (j, &(k, _)) in estran.iter().enumerate() {
        let Some(c) = cl.get_mut(k as usize) else { continue };
        if j < couvertes {
            *c = sol::classe::MER;
        } else if *c == sol::classe::MER {
            *c = sol::classe::SABLE;
        }
    }
    cl
}

/// Marée sur les tiles côtières posées : surcharges du catalogue appliquées une fois, puis,
/// chaque minute de jeu (et sur une tile qui vient d'être posée), l'estran couvert ou
/// découvert redessiné là où il change.
pub(super) fn maree(
    etat: Res<StateRes>,
    serveur: Option<Res<crate::app::ServeurRes>>,
    mut terrain: ResMut<Terrain>,
    mut images: ResMut<Assets<Image>>,
    mut mats_sol: ResMut<Assets<MatSol>>,
) {
    let t = &mut *terrain;
    t.au_menu = serveur.is_some_and(|s| s.au_menu());
    if !t.marees_surchargees
        && let Some(Some(m)) = &mut t.marees
        && let Some(c) = &etat.0.catalogue
    {
        for s in c.surcharges_marees() {
            m.surcharger(s.source, &s.tiles);
        }
        t.marees_surchargees = true;
    }
    let (Some(Some(marees)), Some(ms)) = (&t.marees, etat.0.heure(0.0)) else { return };
    let minute = ms.div_euclid(MINUTE);
    let nouvelle = t.minute_maree != Some(minute);
    t.minute_maree = Some(minute);
    let a = Arguments::new(minute * MINUTE);
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { estran, maree: Some((base, affichees)), mat_sol: Some((mat, image)), .. } = tuile else {
            continue;
        };
        if !nouvelle && *affichees != usize::MAX {
            continue;
        }
        let Some(h) = marees.hauteur(*id, &a) else { continue };
        // Bord de l'eau dessiné au niveau de la marée (`sol.wesl`).
        let niveau = SolExt::niveau(h as f32);
        if let Some(mut m) = mats_sol.get_mut(mat.id())
            && m.extension.reglage.w != niveau
        {
            m.extension.reglage.w = niveau;
        }
        let n = passage::couvertes(estran, (h * 100.0).round() as i32);
        if n == *affichees {
            continue;
        }
        *affichees = n;
        let _ = images.insert(image.id(), image_classes(classes_sous_maree(base, estran, n)));
        // Le matériau est repréparé avec la nouvelle image.
        let _ = mats_sol.get_mut(mat.id());
    }
}

impl Terrain {
    /// Marées de la publication, une fois lues et corrigées par le catalogue ; `None` avant, ou sans.
    pub fn marees(&self) -> Option<&Marees> {
        self.marees.as_ref()?.as_ref().filter(|_| pretes(self))
    }

    /// Prochaine pleine ou basse mer de la tile `t` après `ms` (heure UTC), dans les 13 h : (heure,
    /// hauteur dans le système du relief en m, pleine mer) ; `None` hors des tiles côtières.
    pub fn prochaine_maree(&self, t: TileId, ms: i64) -> Option<(i64, f64, bool)> {
        let m = self.marees.as_ref()?.as_ref()?;
        m.extremes(t, ms, ms + 13 * 3_600_000).into_iter().find(|e| e.0 > ms)
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::marees::Constantes;

    use super::super::essais::tile_en;
    use super::*;

    #[test]
    fn estran_couvert_puis_decouvert() {
        use sol::classe::{MER, PRAIRIE, SABLE};
        // Case 0 : grève de la BD TOPO ; 1 : mer peu profonde ; 2 : pré bas ; 3 : mer profonde, hors estran.
        let base = [SABLE, MER, PRAIRIE, MER];
        let estran = [(1, -150), (0, 50), (2, 180)];
        assert_eq!(classes_sous_maree(&base, &estran, 0), vec![SABLE, SABLE, PRAIRIE, MER], "basse mer");
        assert_eq!(classes_sous_maree(&base, &estran, 2), vec![MER, MER, PRAIRIE, MER], "mi-marée");
        assert_eq!(classes_sous_maree(&base, &estran, 3), vec![MER, MER, MER, MER], "pleine mer");
    }

    /// Marées d'une tile : la seule onde M2, de 2 m, autour de 0,5 m.
    fn marees(tile: TileId) -> Marees {
        let m2 = beta1_common::marees::onde_par_nom("M2").unwrap() as u8;
        let c = Constantes { tile, niveau_moyen: 50, plus_haute: 210, plus_basse: -210, ondes: vec![(2000, 0)] };
        Marees::new(vec![m2], vec![c]).unwrap()
    }

    #[test]
    fn tiles_en_attente_des_marees() {
        let mut t = Terrain::default();
        assert!(!pretes(&t), "marées pas encore lues");
        t.marees = Some(None);
        assert!(pretes(&t), "publication sans marées");
        t.marees = Some(Some(marees(tile_en(146))));
        assert!(!pretes(&t), "surcharges du catalogue attendues");
        t.au_menu = true;
        assert!(pretes(&t), "au menu, pas de catalogue");
        (t.au_menu, t.marees_surchargees) = (false, true);
        assert!(pretes(&t));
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
}
