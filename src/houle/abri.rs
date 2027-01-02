//! Houle de la mer dessinée (A-11) : à chaque image, ses vagues selon la météo locale, et la carte de ce qui les abrite
//! autour de la caméra, tirée du relief ; l'une et l'autre pour [`Houle`] et les matériaux de la mer.

use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use super::{Agitation, COTE, Houle, PAS};
use crate::accessibilite::Accessibilite;
use crate::app::{CameraPrincipale, VueRes};
use crate::effets;
use crate::options::Graphismes;
use crate::options::effets::Effet;
use crate::state::StateRes;
use crate::terrain::{PleineMer, Terrain};

/// Nœuds de la carte par côté d'une tile, et nœuds du relief entre deux.
const PAR_TILE: i32 = (TILE_SIZE / PAS) as i32;
const SAUT: usize = (PAS / crate::relief::PAS) as usize;
/// La carte se refait quand la caméra s'éloigne de son milieu de plus de tant de nœuds.
const ECART: i32 = 10;
const _: () = assert!((COTE / 2) as f32 * PAS - ECART as f32 * PAS > super::EFFACEE[1]);
/// Tiles que touche la carte, par côté, au plus.
const TILES: usize = COTE.div_ceil(PAR_TILE as usize) + 1;

/// La carte en service : son nœud du milieu (compté depuis l'origine des tiles), et les tiles qu'elle a lues.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Releve {
    milieu: [i32; 2],
    lues: [u8; TILES * TILES],
}

/// Le nœud au sud-ouest de `p`.
fn noeud(p: Pos) -> [i32; 2] {
    let en = |tile: i32, local: f32| tile * PAR_TILE + ((local + TILE_SIZE / 2.0) / PAS).floor() as i32;
    [en(p.tile.ix, p.local[0]), en(p.tile.iy, p.local[1])]
}

/// Où est le nœud `n`.
fn place(n: [i32; 2]) -> Pos {
    let local = n.map(|x| x.rem_euclid(PAR_TILE) as f32 * PAS - TILE_SIZE / 2.0);
    Pos { tile: TileId { ix: n[0].div_euclid(PAR_TILE), iy: n[1].div_euclid(PAR_TILE) }, local }
}

/// Premier nœud de la carte de milieu `milieu`.
fn premier(milieu: [i32; 2]) -> [i32; 2] {
    milieu.map(|x| x - COTE as i32 / 2)
}

/// Tiles que touche la carte de milieu `milieu`, ligne par ligne depuis le sud-ouest.
fn tiles(milieu: [i32; 2]) -> [TileId; TILES * TILES] {
    let t = place(premier(milieu)).tile;
    std::array::from_fn(|k| TileId { ix: t.ix + (k % TILES) as i32, iy: t.iy + (k / TILES) as i32 })
}

/// La carte de milieu `milieu`, d'après la pleine mer des tiles qu'elle touche.
fn relever(milieu: [i32; 2], mers: [PleineMer; TILES * TILES]) -> Agitation {
    let debut = premier(milieu).map(|x| x.rem_euclid(PAR_TILE) as usize);
    let par_tile = PAR_TILE as usize;
    let mer = (0..COTE * COTE).map(|k| {
        let [x, y] = [debut[0] + k % COTE, debut[1] + k / COTE];
        mers[y / par_tile * TILES + x / par_tile].en(x % par_tile * SAUT, y % par_tile * SAUT)
    });
    Agitation::new(&mer.collect::<Vec<_>>())
}

/// Fait avancer les vagues, et suit la caméra (juste après elle).
pub(crate) fn agiter(
    (vue, state, terrain, temps): (Res<VueRes>, Res<StateRes>, Res<Terrain>, Res<Time>),
    (graphismes, acces): (Res<Graphismes>, Res<Accessibilite>),
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut houle: ResMut<Houle>,
    mut tampons: ResMut<Assets<ShaderBuffer>>,
    mut releve: Local<Option<Releve>>,
) {
    let (Some(v), Ok(oeil)) = (&vue.0, cameras.single()) else { return };
    let etait = houle.agitee();
    let maree = houle.mettre_a_niveau(terrain.niveau_mer());
    if graphismes.effets.a(Effet::Houle) {
        let m = &state.0.meteo;
        houle.avancer(m.vagues_m(), m.vent_ms().into(), temps.delta_secs(), acces.epilepsie);
    } else {
        houle.calmer();
    }
    if houle.agitee() {
        let oeil = oeil.translation;
        let ici = noeud(v.position([oeil.x, oeil.y]));
        let garde = releve.filter(|r| (0..2).all(|k| (r.milieu[k] - ici[k]).abs() <= ECART));
        let milieu = garde.map_or(ici, |r| r.milieu);
        let mers = tiles(milieu).map(|t| terrain.pleine_mer(t));
        let nouveau = Some(Releve { milieu, lues: mers.map(PleineMer::genre) });
        if *releve != nouveau {
            *releve = nouveau;
            let carte = relever(milieu, mers);
            let _ = tampons.insert(effets::agitation().id(), ShaderBuffer::from(carte.mots()));
            houle.abriter(carte);
        }
        houle.placer(v.monde(place(premier(milieu))).into(), oeil);
    } else if !etait && !maree {
        return;
    }
    let _ = tampons.insert(effets::houle().id(), ShaderBuffer::from(houle.tampon()));
}

/// Les tampons des matériaux de la mer, et la mer d'abord plate.
pub(crate) struct HoulePlugin;

impl Plugin for HoulePlugin {
    fn build(&self, app: &mut App) {
        let plate = Houle::default();
        // Ils existent avant le premier matériau, qui les attendrait.
        let mut tampons = app.world_mut().resource_mut::<Assets<ShaderBuffer>>();
        let _ = tampons.insert(effets::houle().id(), ShaderBuffer::from(plate.tampon()));
        let _ = tampons.insert(effets::agitation().id(), ShaderBuffer::from(Agitation::default().mots()));
        app.insert_resource(plate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;
    use crate::vue::Vue;

    #[test]
    fn les_noeuds_suivent_les_tiles() {
        for p in
            [BREST, Pos { tile: BREST.tile, local: [-500.0, 499.9] }, Pos { tile: BREST.tile, local: [499.0, 0.0] }]
        {
            let q = place(noeud(p));
            let d = q.vector_to(p);
            assert!(d.iter().all(|x| (0.0..PAS).contains(x)), "{p:?} {q:?}");
            assert_eq!(noeud(q), noeud(p));
        }
        let t = tiles(noeud(BREST));
        assert!(t.contains(&BREST.tile));
        // La carte tient dans ces tiles, où qu'elle commence dans la première.
        for k in 0..PAR_TILE {
            let milieu = noeud(BREST).map(|x| x + k);
            let fin = place(premier(milieu).map(|x| x + COTE as i32 - 1)).tile;
            assert!(tiles(milieu).contains(&fin), "{k}");
        }
    }

    #[test]
    fn la_carte_lit_la_pleine_mer_du_relief() {
        // La mer partout, sauf une île au milieu de la tile de Brest, et une tile pas encore reçue au nord.
        let cote = crate::relief::COTE;
        let mut alt = vec![crate::relief::MER; cote * cote];
        alt[125 * cote + 125] = 12.0;
        let ile = crate::relief::Sol { alt, couleurs: Vec::new() };
        let milieu = noeud(Pos { tile: BREST.tile, local: [0.0, 0.0] });
        let mers = tiles(milieu).map(|t| match (t.ix - BREST.tile.ix, t.iy - BREST.tile.iy) {
            (0, 0) => PleineMer::Selon(&ile),
            (0, 1) => PleineMer::Inconnue,
            _ => PleineMer::Partout,
        });
        let mut h = Houle::default();
        h.avancer(3.0, Vec2::X * 8.0, 200.0, false);
        h.abriter(relever(milieu, mers));
        let v = Vue::new(BREST);
        h.placer(v.monde(place(premier(milieu))).into(), Vec3::Z * 100.0);
        // La plus forte vague autour d'un point, en m depuis le centre de la tile.
        let force =
            |x: f32, y: f32| (0..60).map(|k| h.hauteur(Vec2::new(x, y + k as f32 * 0.5)).abs()).fold(0.0, f32::max);
        assert_eq!((force(0.0, -10.0), force(200.0, 700.0)), (0.0, 0.0), "l'île, et la tile inconnue");
        assert!(force(-1000.0, 0.0) > 0.3 && force(0.0, -1000.0) > 0.3);
    }
}
