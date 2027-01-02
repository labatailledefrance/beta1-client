//! Sommets des constructions que les zombies escaladent (A-05) : entassés au pied d'un mur, ils
//! montent dessus. Le serveur n'envoie que leur place au sol ; ici, celui qui est sur une case que
//! la construction ferme est dessiné à son sommet, et sur une pente au bord ; au-dessus d'un fossé, au ras
//! du sol.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;

use beta1_common::assise::au_plus_haut;
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};

use super::{Vue, vues};
use crate::app::VueRes;
use crate::state::StateRes;

/// Constructions retenues autour du centre de la vue (m) : les zombies sont montrés à moins de 1 km.
const RAYON: f32 = 1300.0;
/// Déplacement de la vue au-delà duquel on les relève à nouveau (m).
const PAS: f32 = 200.0;
/// Largeur de la pente au bord d'une construction (m).
const PENTE: f32 = 0.6;
/// Un zombie arrêté est contre une construction à moins de cela (m).
const CONTRE: f32 = 1.2;
/// Hauteur d'une construction qu'il griffe des deux mains (m) : plus basse, il l'enjambe.
const MUR: f32 = 1.5;

/// Constructions bâties qui arrêtent les zombies autour de la vue, par case de 2 m qu'elles ferment.
#[derive(Resource, Default)]
pub(crate) struct Sommets {
    /// Version des constructions et centre de la vue du dernier relevé.
    faits: Option<(u64, Pos)>,
    /// (emprise, hauteur du sommet au-dessus de la base).
    piles: Vec<(Emprise, f32)>,
    cases: HashMap<(TileId, usize), Vec<usize>>,
}

impl Sommets {
    fn relever(&mut self, piles: impl Iterator<Item = (Emprise, f32)>) {
        self.piles = piles.collect();
        self.cases.clear();
        for (k, (e, _)) in self.piles.iter().enumerate() {
            for case in e.cases() {
                self.cases.entry(case).or_default().push(k);
            }
        }
    }

    /// Hauteur (m) d'un zombie en `p` au-dessus du sol : celle de la plus haute construction sous lui.
    pub(crate) fn hauteur(&self, p: Pos, altitude: impl Fn(Pos) -> Option<f32>) -> f32 {
        let case = (p.tile, crate::feux::case(p.local) as usize);
        let (Some(l), Some(sol)) = (self.cases.get(&case), altitude(p)) else { return 0.0 };
        l.iter()
            .filter_map(|&k| {
                let (e, haut) = &self.piles[k];
                let (base, _) = au_plus_haut(e, &altitude)?;
                Some((base + haut - sol) * (1.0 - e.distance(p) / PENTE).max(0.0))
            })
            .fold(0.0, f32::max)
    }

    /// Un zombie en `p` est au pied d'un mur, ou sur la pente à son bord : arrêté, il en est contre ; en mouvement, il y
    /// monte ou en descend.
    pub(crate) fn au_mur(&self, p: Pos, arrete: bool) -> bool {
        if self.piles.is_empty() {
            return false;
        }
        let (portee, voisines) = if arrete { (CONTRE, -1..=1) } else { (PENTE, 0..=0) };
        let bord = |q: Pos| {
            let l = self.cases.get(&(q.tile, crate::feux::case(q.local) as usize));
            l.into_iter().flatten().any(|&k| {
                let (e, haut) = &self.piles[k];
                *haut >= MUR && (f32::EPSILON..portee).contains(&e.distance(p))
            })
        };
        voisines.clone().any(|i| voisines.clone().any(|j| bord(p.offset([2.0 * i as f32, 2.0 * j as f32]))))
    }
}

/// Relève les constructions quand elles changent ou que la vue se déplace.
pub(crate) fn relever(state: Res<StateRes>, vue: Res<VueRes>, mut s: ResMut<Sommets>) {
    let (Some(v), Some(c)) = (&vue.0, &state.0.catalogue) else { return };
    let version = state.0.version_constructions;
    if s.faits.is_some_and(|(x, centre)| x == version && centre.distance(v.centre) < PAS) {
        return;
    }
    s.faits = Some((version, v.centre));
    let pile = |x: Vue| {
        let t = c.constructions().get(usize::from(x.genre))?;
        let arrete = t.ferme_le_passage() && t.obstacle.traversee.is_none();
        let haut = match t.terrassement {
            // Il passe sur ceux qui ont comblé le fossé, au ras du sol ; un talus est déjà dans le relief.
            Some(f) if f.creuse => 0.0,
            Some(_) => return None,
            None => t.hauteur * f32::from(x.niveau + 1),
        };
        (x.batie() && arrete).then(|| (Emprise::de(t, x.pos, x.cap), haut))
    };
    s.relever(vues(&state.0, v.centre, RAYON).into_iter().filter_map(pile));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_zombie_monte_sur_le_mur() {
        let ici = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [1.0, 1.0] };
        // Un mur de 4 × 1 m, et un étage sur sa moitié est ; le sol monte de 10 cm par mètre vers l'est.
        let mut s = Sommets::default();
        let etage = Emprise::new(ici.offset([1.0, 0.0]), 0, 2.0, 1.0);
        s.relever([(Emprise::new(ici, 0, 4.0, 1.0), 1.0), (etage, 2.0)].into_iter());
        let sol = |p: Pos| Some(10.0 + 0.1 * (p.local[0] - 1.0));
        let h = |x: f32, y: f32| s.hauteur(ici.offset([x, y]), sol);
        // La base est au plus haut des coins : 20 cm au-dessus du sol du centre.
        assert!((h(-0.5, 0.0) - 1.25).abs() < 1e-3, "{}", h(-0.5, 0.0));
        assert!((h(1.0, 0.0) - 2.1).abs() < 1e-3, "{}", h(1.0, 0.0));
        // Au bord, dans la case fermée : à mi-pente ; plus loin, au sol.
        assert!((h(-1.5, 0.8) - 1.35 * 0.5).abs() < 1e-3, "{}", h(-1.5, 0.8));
        assert_eq!((h(-1.5, 3.0), h(10.0, 0.0)), (0.0, 0.0));
    }

    #[test]
    fn il_griffe_un_mur_pas_un_muret() {
        let ici = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [1.0, 1.0] };
        let mut s = Sommets::default();
        let mur = |haut| [(Emprise::new(ici, 0, 4.0, 1.0), haut)].into_iter();
        s.relever(mur(2.0));
        let au_mur = |s: &Sommets, y: f32, arrete| s.au_mur(ici.offset([0.0, y]), arrete);
        // Le bord du mur est à 50 cm de son axe.
        assert!(au_mur(&s, 1.5, true) && !au_mur(&s, 1.5, false), "à un mètre : à l'arrêt, il est contre");
        assert!(au_mur(&s, 0.8, true) && au_mur(&s, 0.8, false), "sur la pente, il monte");
        assert!(!au_mur(&s, 0.0, true) && !au_mur(&s, 0.0, false), "en haut, il est debout");
        assert!(!au_mur(&s, 3.0, true));
        s.relever(mur(1.0));
        assert!(!au_mur(&s, 1.5, true), "un muret s'enjambe");
    }
}
