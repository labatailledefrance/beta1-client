//! Brouillard de guerre (A-01) : une tile inactive est montrée avec ses constructions, sans ses
//! zombies, légèrement grisée. Ce qu'on y voit est vrai, mais on n'y voit pas tout : personne n'est
//! assez près pour dire combien ils sont.
//!
//! Comme le voyant « dernière valeur connue » d'une supervision : le tableau reste affiché, terni,
//! tant que la sonde ne répond pas. Le serveur dit quelles tiles sont actives autour de la vue
//! ([`ActivesVues`]) ; la passe pixel art ([`crate::pixel`]) lit [`Brouillard`] et ternit les autres,
//! sans bord net.
//!
//! La mer et l'étranger, sans zombie, restent clairs. Le voile s'efface en prenant de la hauteur : sur
//! la carte, la couche des densités dit déjà où ils sont.

use bevy::prelude::*;

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{ActivesVues, COTE_ACTIVES};

use crate::app::{GlobeRes, VueRes};
use crate::calques::{Calques, Couche};
use crate::nombres::lisse;
use crate::population::couche::CouchesPopulation;
use crate::relief::VISIBLE;
use crate::state::StateRes;
use crate::vue::Vue;

/// Distance (m) de la caméra au point visé où le voile commence à s'effacer ; il n'en reste rien à
/// [`VISIBLE`].
const EFFACE: f32 = 4000.0;

/// Ce que la passe pixel art ternit.
#[derive(Resource, Debug, Clone, Default)]
pub struct Brouillard {
    /// Coin sud-ouest du carré de tiles (m, repère du rendu), force du voile (0..1).
    pub voile: Vec4,
    /// Tiles ternies, un bit chacune, d'ouest en est puis du sud au nord.
    pub grisees: [UVec4; 8],
    /// Les tiles actives dont vient `grisees`.
    actives: Option<ActivesVues>,
}

pub struct BrouillardPlugin;

impl Plugin for BrouillardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Brouillard>().add_systems(Update, voiler.in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Tiles sous le brouillard, dans l'ordre du masque reçu : inactives, et `de_france`.
fn grisees(v: &ActivesVues, de_france: impl Fn(TileId) -> bool) -> [UVec4; 8] {
    let mut masque = [UVec4::ZERO; 8];
    for k in 0..COTE_ACTIVES * COTE_ACTIVES {
        let (x, y) = (k % COTE_ACTIVES, k / COTE_ACTIVES);
        let t = TileId { ix: v.coin.ix.wrapping_add(x), iy: v.coin.iy.wrapping_add(y) };
        if !v.active(t) && de_france(t) {
            let k = k as usize;
            masque[k / 128][k / 32 % 4] |= 1 << (k % 32);
        }
    }
    masque
}

/// Coin sud-ouest du carré dans le repère du rendu, et force du voile, à `distance` m du point visé ;
/// aucune si la vue est sortie du carré (elle vient de sauter, le serveur va répondre).
fn voile(vue: &Vue, v: &ActivesVues, distance: f32) -> Vec4 {
    let ecart = [vue.centre.tile.ix.wrapping_sub(v.coin.ix), vue.centre.tile.iy.wrapping_sub(v.coin.iy)];
    if !ecart.iter().all(|e| (0..COTE_ACTIVES).contains(e)) {
        return Vec4::ZERO;
    }
    let [x, y] = vue.monde(Pos { tile: v.coin, local: [-500.0; 2] });
    Vec4::new(x, y, 1.0 - lisse(EFFACE, VISIBLE, distance), 0.0)
}

/// Tient à jour les tiles à ternir et la force du voile.
fn voiler(
    (calques, state, globe): (Res<Calques>, Res<StateRes>, Res<GlobeRes>),
    (vue, population): (Res<VueRes>, Res<CouchesPopulation>),
    fenetres: Query<&Window>,
    mut b: ResMut<Brouillard>,
) {
    let (true, false, Some(v), Some(vue), Some(pop), Ok(f)) = (
        calques.montre(Couche::Brouillard),
        globe.actif(),
        &state.0.actives,
        &vue.0,
        &population.population,
        fenetres.single(),
    ) else {
        b.voile = Vec4::ZERO;
        return;
    };
    // Le masque ne change qu'avec les tiles actives.
    if b.actives.as_ref() != Some(v) {
        b.grisees = grisees(v, |t| pop.de_france(t));
        b.actives = Some(*v);
    }
    b.voile = voile(vue, v, vue.distance(f.height()));
}

#[cfg(test)]
mod tests {
    use super::*;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [120.0, -40.0] };

    fn tile(dx: i32, dy: i32) -> TileId {
        TileId { ix: BREST.tile.ix + dx, iy: BREST.tile.iy + dy }
    }

    /// Le bit que lit le shader (`grisee` de `pixel.wesl`) pour la tile `t`.
    fn bit(m: &[UVec4; 8], v: &ActivesVues, t: TileId) -> bool {
        let k = ((t.iy - v.coin.iy) * COTE_ACTIVES + t.ix - v.coin.ix) as usize;
        m[k / 128][k / 32 % 4] >> (k % 32) & 1 == 1
    }

    #[test]
    fn inactives_de_france_grisees() {
        let v = ActivesVues::autour(BREST.tile, |t| t == tile(0, 0) || t == tile(5, -9));
        // La mer à l'ouest.
        let m = grisees(&v, |t| t.ix >= tile(-3, 0).ix);
        for (t, grise) in [
            (tile(0, 0), false),
            (tile(1, 0), true),
            (tile(5, -9), false),
            (tile(5, -8), true),
            (tile(-3, 2), true),
            (tile(-4, 2), false),
            (tile(15, 15), true),
        ] {
            assert_eq!(bit(&m, &v, t), grise, "{t:?}");
        }
    }

    #[test]
    fn le_voile_s_efface_en_montant() {
        let mut vue = Vue::new(BREST);
        let v = ActivesVues::autour(BREST.tile, |_| false);
        let pres = voile(&vue, &v, 300.0);
        // Coin du carré : 16 tiles à l'ouest et au sud du centre de celle de la vue, plus une demie.
        assert_eq!(pres, Vec4::new(-16_500.0, -16_500.0, 1.0, 0.0));
        let z = |d| voile(&vue, &v, d).z;
        assert!(z(6000.0) > 0.0 && z(6000.0) < 1.0 && z(VISIBLE) == 0.0);
        vue.centre = Pos { tile: tile(40, 0), ..BREST };
        assert_eq!(voile(&vue, &v, 300.0), Vec4::ZERO, "la vue a sauté");
    }
}
