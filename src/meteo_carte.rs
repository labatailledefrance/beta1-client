//! Couche « Météo » (A-11, C-02) : le temps qu'il fait sur tout le territoire, en signes sur la carte.
//!
//! Un signe tous les quelques kilomètres, ancré au sol : une **flèche** va où va le vent, d'autant plus longue qu'il est
//! fort (un rond : pas de vent) ; dessous, des **traits penchés** pour la pluie, des **croix** pour la neige, des
//! **traits couchés** pour la brume et le brouillard, d'un à trois selon la force. En mer, dessus, une à trois **vagues**
//! selon leur hauteur. Tout se lit à la forme, sans la couleur (C-08).

use bevy::prelude::*;

use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use beta1_common::geodesie::geo_de;
use beta1_common::protocol::{CarteMeteo, MeteoLocale, NEIGE_FORTE, PLUIE_FORTE};

use crate::app::{GlobeRes, VueRes, sol};
use crate::calques::{Calques, Couche};
use crate::charte::PAPIER;
use crate::state::StateRes;

/// Signes de la météo.
pub struct MeteoCartePlugin;

impl Plugin for MeteoCartePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            dessiner.in_set(crate::etapes::EtapeImage::Scene).run_if(crate::chargement::jeu_ouvert),
        );
    }
}

/// Écart entre deux signes, au moins (pixels).
const ECART: f32 = 90.0;
/// Sous cette vitesse, pas de vent (m/s).
const CALME: f32 = 1.0;
/// Longueur d'une flèche (pixels) : pour un vent nul, par m/s, au plus.
const FLECHE: (f32, f32, f32) = (12.0, 1.4, 44.0);
/// Précipitation la plus faible qui se dessine (mm/h).
const TRACE: f32 = 0.1;
/// Visibilité sous laquelle il y a de la brume, puis du brouillard (m).
const BRUME: [f32; 2] = [5_000.0, 1_000.0];

/// Hauteur des vagues (m) à partir de laquelle la mer est peu agitée, agitée, puis forte (échelle de Douglas).
const MER: [f32; 3] = [0.5, 1.25, 2.5];

/// Ce qui tombe, ou ce qui bouche la vue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ciel {
    Pluie,
    Neige,
    Brume,
}

/// Un signe : vent dans la grille de la carte (m/s), ce qu'il y a dessous, d'un à trois traits, et dessus, d'une à trois
/// vagues.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Signe {
    vent: Vec2,
    ciel: Option<(Ciel, u8)>,
    mer: u8,
}

/// Force d'une précipitation, d'un à trois : le premier seuil est [`TRACE`], le dernier `forte`.
fn force(x: f32, forte: f32) -> u8 {
    [TRACE, forte / 3.0, forte].iter().filter(|s| x >= **s).count() as u8
}

/// Le signe d'une météo, là où l'est et le nord sont `(est, nord)` dans la grille de la carte.
fn signe(m: &MeteoLocale, (est, nord): ([f32; 2], [f32; 2])) -> Signe {
    let [e, n] = m.vent_ms();
    let vent = Vec2::from(est) * e + Vec2::from(nord) * n;
    let (pluie, neige) = (force(m.pluie_mmh(), PLUIE_FORTE), force(m.neige_mmh(), NEIGE_FORTE));
    let brume = BRUME.iter().filter(|s| m.visibilite() < **s).count() as u8;
    let ciel = match (neige, pluie, brume) {
        (0, 0, 0) => None,
        // Un trait couché ne se lirait pas : deux pour la brume, trois pour le brouillard.
        (0, 0, b) => Some((Ciel::Brume, b + 1)),
        (0, p, _) => Some((Ciel::Pluie, p)),
        (n, ..) => Some((Ciel::Neige, n)),
    };
    Signe { vent, ciel, mer: MER.iter().filter(|s| m.vagues_m() >= **s).count() as u8 }
}

/// Tiles entre deux signes à l'échelle `echelle` (m par pixel) : une puissance de deux, pour que les signes restent où
/// ils sont quand on zoome.
fn pas(echelle: f32) -> i32 {
    let voulu = (ECART * echelle / TILE_SIZE).clamp(1.0, 512.0);
    (voulu.ceil() as u32).next_power_of_two() as i32
}

/// Tiles d'un signe à moins de `demi` tiles de `centre`, dans son territoire, tous les `pas`.
fn places(centre: TileId, pas: i32, demi: i32) -> impl Iterator<Item = TileId> {
    let bornes = move |c: i32| (c - demi).div_euclid(pas)..=(c + demi).div_euclid(pas);
    let (zone, x, y) = (centre.zone(), centre.zone_ix(), centre.iy);
    bornes(y).flat_map(move |j| bornes(x).filter_map(move |i| TileId::from_zone(zone, i * pas, j * pas)))
}

/// Signes d'une carte autour d'une tile.
fn signes(carte: &CarteMeteo, centre: TileId, pas: i32, demi: i32) -> Vec<(Pos, Signe)> {
    places(centre, pas, demi)
        .filter_map(|tile| {
            let pos = Pos { tile, local: [0.0; 2] };
            let g = geo_de(pos)?;
            Some((pos, signe(&carte.au_point(g)?, crate::ciel::repere(tile.zone(), g))))
        })
        .collect()
}

/// Signes à l'écran, et ce qui les a donnés : tick de la carte, tile du centre au pas près, pas et portée.
#[derive(Default)]
struct Affiches {
    cle: Option<(u64, TileId, i32, i32)>,
    liste: Vec<(Pos, Signe)>,
}

/// Dessine les signes, sur la carte seulement : de près, le ciel se voit.
fn dessiner(
    c: Res<Calques>,
    (vue, globe, state): (Res<VueRes>, Res<GlobeRes>, Res<StateRes>),
    fenetres: Query<&Window>,
    mut affiches: Local<Affiches>,
    mut gizmos: Gizmos,
) {
    let (true, false, Some(v), Ok(f)) = (c.montre(Couche::Meteo), globe.actif(), &vue.0, fenetres.single()) else {
        return;
    };
    let Some((tick, carte)) = state.0.carte_meteo.as_ref().filter(|_| v.distance(f.height()) > crate::relief::VISIBLE)
    else {
        return;
    };
    let pas = pas(v.echelle);
    // Tout l'écran, tourné, et un pas de plus : la liste ne se refait que tous les `pas`.
    let demi = (f.width().hypot(f.height()) / 2.0 * v.echelle / TILE_SIZE) as i32 + pas;
    let t = v.centre.tile;
    let centre = TileId { ix: t.ix - t.zone_ix().rem_euclid(pas), iy: t.iy - t.iy.rem_euclid(pas) };
    let cle = Some((*tick, centre, pas, demi));
    if affiches.cle != cle {
        *affiches = Affiches { cle, liste: signes(carte, centre, pas, demi) };
    }
    let contraste = crate::accessibilite::contraste();
    for (pos, s) in &affiches.liste {
        let p = sol(v, None, *pos);
        let mut trait_ = |a: Vec2, b: Vec2| {
            let (a, b) = (p + (a * v.echelle).extend(0.0), p + (b * v.echelle).extend(0.0));
            if contraste {
                // Doublé de noir, un pixel à côté : lisible sur tous les fonds.
                let ombre = Vec3::new(v.echelle, -v.echelle, 0.0);
                gizmos.line(a + ombre, b + ombre, Color::BLACK);
            }
            gizmos.line(a, b, PAPIER);
        };
        for (a, b) in s.traits() {
            trait_(a, b);
        }
    }
}

impl Signe {
    /// Ses traits, en pixels autour de son point, le nord de la carte en haut.
    fn traits(&self) -> Vec<(Vec2, Vec2)> {
        let mut v = Vec::with_capacity(9);
        let force = self.vent.length();
        if force < CALME {
            let coin = |k: u32| Vec2::from_angle(std::f32::consts::FRAC_PI_3 * k as f32) * 3.0;
            v.extend((0..6).map(|k| (coin(k), coin(k + 1))));
        } else {
            let (d, (base, par_ms, max)) = (self.vent / force, FLECHE);
            let pointe = d * (base + par_ms * force).min(max) / 2.0;
            v.push((-pointe, pointe));
            let barbe = |angle: f32| pointe - Vec2::from_angle(angle).rotate(d) * 7.0;
            v.extend([(pointe, barbe(0.5)), (pointe, barbe(-0.5))]);
        }
        // Au-dessus de la plus longue des flèches : une vague, deux crêtes.
        for k in 0..self.mer {
            let p = |i: u8| Vec2::new(f32::from(i) * 4.0 - 8.0, 28.0 + f32::from(k) * 6.0 + f32::from(i % 2) * 3.0);
            v.extend((0..4).map(|i| (p(i), p(i + 1))));
        }
        let Some((ciel, n)) = self.ciel else { return v };
        for k in 0..n {
            let rang = f32::from(k) - f32::from(n - 1) / 2.0;
            // Sous la plus longue des flèches.
            let c = Vec2::new(rang * 8.0, -30.0);
            match ciel {
                Ciel::Pluie => v.push((c + Vec2::new(2.0, 5.0), c - Vec2::new(2.0, 5.0))),
                Ciel::Neige => {
                    v.push((c + Vec2::splat(3.0), c - Vec2::splat(3.0)));
                    v.push((c + Vec2::new(3.0, -3.0), c - Vec2::new(3.0, -3.0)));
                }
                Ciel::Brume => {
                    let c = Vec2::new(0.0, -30.0 - rang * 4.0);
                    v.push((c - Vec2::new(8.0, 0.0), c + Vec2::new(8.0, 0.0)));
                }
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORD_EN_HAUT: ([f32; 2], [f32; 2]) = ([1.0, 0.0], [0.0, 1.0]);

    #[test]
    fn un_signe_dit_le_vent_et_le_ciel() {
        let m = MeteoLocale { vent: [10, 0], ..MeteoLocale::CALME };
        assert_eq!(signe(&m, NORD_EN_HAUT), Signe { vent: Vec2::new(5.0, 0.0), ciel: None, mer: 0 });
        // Le nord géographique à gauche de la carte : un vent vers l'est monte.
        assert_eq!(signe(&m, ([0.0, 1.0], [-1.0, 0.0])).vent, Vec2::new(0.0, 5.0));
        let ciel = |m: MeteoLocale| signe(&m, NORD_EN_HAUT).ciel;
        let pluies = [1, 20, 40, 200].map(|pluie| ciel(MeteoLocale { pluie, ..m }));
        assert_eq!(pluies, [1, 2, 3, 3].map(|n| Some((Ciel::Pluie, n))));
        assert_eq!(ciel(MeteoLocale { neige: 10, pluie: 40, ..m }), Some((Ciel::Neige, 3)));
        assert_eq!(ciel(MeteoLocale { humidite: 100, ..m }), Some((Ciel::Brume, 3)));
        assert_eq!(ciel(MeteoLocale { humidite: 95, ..m }), Some((Ciel::Brume, 2)));
        let mer = [4, 5, 13, 25, 90].map(|vagues| signe(&MeteoLocale { vagues, ..m }, NORD_EN_HAUT).mer);
        assert_eq!(mer, [0, 1, 2, 3, 3]);
    }

    #[test]
    fn une_fleche_va_ou_va_le_vent() {
        let s = |v: f32| Signe { vent: Vec2::new(0.0, v), ciel: None, mer: 0 }.traits();
        assert_eq!(s(0.0).len(), 6, "un rond");
        let (queue, pointe) = s(10.0)[0];
        assert_eq!((queue, pointe), (Vec2::new(0.0, -13.0), Vec2::new(0.0, 13.0)));
        // Ses barbes partent de la pointe, vers l'arrière.
        assert!(s(10.0)[1..].iter().all(|(a, b)| *a == pointe && b.y < pointe.y));
        assert!(s(20.0)[0].1.y > pointe.y && s(200.0)[0].1.y == FLECHE.2 / 2.0);
        let pluie = Signe { vent: Vec2::ZERO, ciel: Some((Ciel::Pluie, 3)), mer: 0 }.traits();
        assert_eq!(pluie.len(), 9);
        // Les vagues sont au-dessus de la plus longue des flèches, la pluie dessous.
        let forte = Signe { vent: Vec2::new(0.0, 200.0), ciel: Some((Ciel::Pluie, 1)), mer: 3 }.traits();
        assert_eq!(forte.len(), 3 + 12 + 1);
        assert!(forte[3..15].iter().all(|(a, b)| a.y.min(b.y) > FLECHE.2 / 2.0));
    }

    #[test]
    fn les_signes_restent_en_place_quand_on_zoome() {
        assert_eq!([0.5, 20.0, 40.0, 1e9].map(pas), [1, 2, 4, 512]);
        let brest = TileId { ix: 146, iy: 6837 };
        let ici = |pas, demi| places(brest, pas, demi).collect::<Vec<_>>();
        let (fins, larges) = (ici(4, 48), ici(8, 40));
        assert!(!larges.is_empty() && larges.iter().all(|t| fins.contains(t)));
        // Au bord du territoire, pas d'autre territoire.
        let bord = TileId { ix: 2, iy: 6837 };
        assert!(places(bord, 4, 40).all(|t| t.zone() == bord.zone()));
    }

    #[test]
    fn signes_d_une_carte() {
        let calme = MeteoLocale::CALME;
        let carte =
            CarteMeteo { sud: 41_000, ouest: -5_750, pas: 250, lignes: 43, colonnes: 64, points: vec![calme; 43 * 64] };
        let brest = TileId { ix: 146, iy: 6837 };
        let v = signes(&carte, brest, 8, 40);
        assert_eq!(v.len(), places(brest, 8, 40).count());
        assert!(v.iter().all(|(_, s)| s.ciel.is_none() && (s.vent.length() - 1.118).abs() < 0.01));
        // Une autre carte que celle du territoire : rien.
        let antilles =
            CarteMeteo { sud: 14_250, ouest: -63_250, lignes: 2, colonnes: 2, points: vec![calme; 4], ..carte };
        assert!(signes(&antilles, brest, 8, 40).is_empty());
    }
}
