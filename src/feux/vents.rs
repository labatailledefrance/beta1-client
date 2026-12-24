//! Vents des **tempêtes de feu** (A-06, G-05) à l'écran : ils couchent les flammes et poussent la fumée
//! vers le cœur de l'incendie. Mêmes lois que le serveur ([`beta1_common::tempete`]), depuis les seules
//! cases en feu reçues : pour l'œil, la propagation reste au serveur.
//!
//! Chaque élément du feu porte le vent de sa maille de 250 m, ajouté par le shader au vent réel. Le
//! calcul se fait en tâche de fond, quand le feu a changé, et s'arrondit : une tile n'est refaite que si
//! son vent a changé pour de bon.

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::geo::TileId;
use beta1_common::tempete::{Comptes, MAILLES, Tempete, compter, maille};
use bevy::mesh::{MeshVertexAttribute, VertexFormat};
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};

use super::case;
use crate::state::ClientState;

/// Vent que les tempêtes ajoutent dans chaque maille d'une tile (m/s, est puis nord).
pub(super) type Champ = [[f32; 2]; MAILLES * MAILLES];
/// Aucune tempête.
pub(super) const CALME: Champ = [[0.0; 2]; MAILLES * MAILLES];

/// Vent ajouté à celui du ciel, par sommet (`feu.wesl`).
pub(super) const ATTRIBUT_VENT: MeshVertexAttribute =
    MeshVertexAttribute::new("Vent_Tempete", 0x4c42_4446_0001, VertexFormat::Float32x2);

/// Temps au moins entre deux calculs (s) : une tempête se lève en minutes.
const PERIODE: f32 = 5.0;

/// Vent en `p` (repère de la tile).
pub(super) fn en(champ: &Champ, p: [f32; 2]) -> [f32; 2] {
    champ[maille(case(p))]
}

/// Vents des tempêtes en cours, par tile.
#[derive(Default)]
pub(super) struct Vents {
    champs: BTreeMap<TileId, Champ>,
    calcul: Option<Task<BTreeMap<TileId, Champ>>>,
    /// Feux du dernier calcul ([`ClientState::version_feux`]), et temps du prochain au plus tôt (s).
    vus: u64,
    prochain: f32,
}

impl Vents {
    /// Vent des tempêtes sur la tile `t`.
    pub fn champ(&self, t: TileId) -> Champ {
        self.champs.get(&t).copied().unwrap_or(CALME)
    }

    /// Range le calcul fini ; en lance un si le feu a changé. `maintenant` : temps du jeu (s).
    pub fn suivre(&mut self, s: &ClientState, maintenant: f32) {
        if let Some(calcul) = &mut self.calcul {
            let Some(champs) = block_on(future::poll_once(calcul)) else { return };
            self.champs = champs;
            self.calcul = None;
        }
        if self.vus == s.version_feux || maintenant < self.prochain {
            return;
        }
        let Some(regles) = s.catalogue.as_ref().and_then(|c| c.feu()) else { return };
        self.vus = s.version_feux;
        self.prochain = maintenant + PERIODE;
        let comptes: BTreeMap<TileId, Comptes> =
            s.feux.iter().filter(|(_, f)| !f.en_feu.is_empty()).map(|(t, f)| (*t, compter(&f.en_feu))).collect();
        let tempete = Tempete::new(regles, &comptes);
        if tempete.foyers.is_empty() {
            self.champs.clear();
            return;
        }
        let tiles: BTreeSet<TileId> = comptes.keys().chain(s.feux_bati.keys()).copied().collect();
        let calcul =
            async move { tiles.into_iter().map(|t| (t, arrondi(tempete.champ(t)))).collect::<BTreeMap<_, _>>() };
        self.calcul = Some(AsyncComputeTaskPool::get().spawn(calcul));
    }
}

/// Au m/s près : l'œil n'en voit pas plus.
fn arrondi(champ: Champ) -> Champ {
    champ.map(|v| v.map(f32::round))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::contenu;
    use crate::state::sans_feu;
    use beta1_common::catalogue::{Catalogue, Contenu, ReglesFeu};
    use beta1_common::protocol::{FeuTile, Plages};
    use bevy::tasks::TaskPool;

    /// Suit les feux de `s` jusqu'au bout du calcul lancé à `maintenant`.
    fn suivre(v: &mut Vents, s: &ClientState, maintenant: f32) {
        v.suivre(s, maintenant);
        while v.calcul.is_some() {
            std::thread::yield_now();
            v.suivre(s, maintenant);
        }
    }

    #[test]
    fn une_tempete_couche_les_flammes_vers_son_coeur() {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let feu = ReglesFeu { eau_batiment: 10.0, densite: 0.3, surface: 500_000.0, aspiration: 0.02, vent_max: 25.0 };
        let mut s = ClientState {
            catalogue: Some(Catalogue::new(Contenu { feu: Some(feu), ..contenu() }).unwrap()),
            ..ClientState::default()
        };
        let brule = |en_feu: Plages| {
            let tiles = (0..3).flat_map(|x| (0..3).map(move |y| TileId { ix: 100 + x, iy: 6800 + y }));
            tiles.map(|t| (t, FeuTile { en_feu: en_feu.clone(), ..sans_feu(t) })).collect::<BTreeMap<_, _>>()
        };
        // Neuf tiles entières : à l'ouest, le vent va vers l'est, plus fort au bord qu'au cœur.
        s.feux = brule(Plages(vec![(0, 250_000)]));
        s.version_feux = 1;
        let mut v = Vents::default();
        suivre(&mut v, &s, 10.0);
        let (ouest, coeur) = (TileId { ix: 100, iy: 6801 }, TileId { ix: 101, iy: 6801 });
        let bord = en(&v.champ(ouest), [-400.0, 0.0]);
        assert!(bord[0] > 3.0 && bord[0] > en(&v.champ(coeur), [-100.0, 0.0])[0], "{bord:?}");
        assert_eq!(bord.map(f32::round), bord, "au m/s près");
        assert_eq!(v.champ(TileId { ix: 0, iy: 0 }), CALME);
        // Le feu baisse : rien avant la période, puis plus de tempête.
        s.feux = brule(Plages(vec![(0, 500)]));
        s.version_feux = 2;
        suivre(&mut v, &s, 12.0);
        assert_ne!(v.champ(ouest), CALME);
        suivre(&mut v, &s, 16.0);
        assert_eq!(v.champ(ouest), CALME);
    }
}
