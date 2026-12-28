//! La météo de tout le ciel (A-11) : la couche basse de chaque endroit autour de la vue, jusqu'à [`PORTEE`], tirée de la
//! météo du territoire que le serveur envoie. Le moteur volumétrique la lit en texture : on voit d'où l'on est le temps
//! qu'il fait au loin.

use bevy::prelude::*;

use beta1_common::geo::{Pos, TILE_SIZE};
use beta1_common::geodesie::Geo;
use beta1_common::protocol::{CarteMeteo, MeteoLocale};

use super::{CLAIR, Couche, SUIVI, seuil};
use crate::volumes::{NUAGES, demi_flottant};

/// Côté d'une maille (tiles) : un peu moins que la maille de la météo reçue.
const MAILLE: i32 = 11;
/// Mailles d'un côté.
const COTE: i32 = NUAGES as i32;
/// Distance de la vue au bord du champ (m).
pub(super) const PORTEE: f32 = (COTE / 2 * MAILLE) as f32 * TILE_SIZE;
/// Un degré de latitude (m).
const DEGRE: f64 = 111_200.0;
/// Hauteur du sommet d'un orage au-dessus du sol (m) ; la même dans `volumes.wesl`.
pub(super) const SOMMET_ORAGE: f32 = 11_500.0;

/// Le champ autour de la vue : par maille, seuil du bruit, base et sommet au-dessus du sol (m), force de l'orage (0 à 1).
#[derive(Debug, Default)]
pub(crate) struct Champ {
    /// Territoire et maille du centre, tick de la météo du territoire, météo du lieu quand il n'y en a pas.
    cle: Option<(u8, IVec2, Option<u64>, Option<MeteoLocale>)>,
    montre: Vec<Vec4>,
    voulu: Vec<Vec4>,
    /// Ce qui est montré n'est pas encore dans la texture.
    change: bool,
}

/// Maille d'un lieu.
fn maille(p: Pos) -> IVec2 {
    IVec2::new(p.tile.ix.div_euclid(MAILLE), p.tile.iy.div_euclid(MAILLE))
}

/// Milieu de la maille de rang `k`, depuis le lieu `centre` (m).
fn ecart(centre: Pos, k: usize) -> Vec2 {
    let (i, j) = (k as i32 % COTE, k as i32 / COTE);
    let m = maille(centre) + IVec2::new(i, j) - COTE / 2;
    let coin = (m * MAILLE - IVec2::new(centre.tile.ix, centre.tile.iy)).as_vec2() * TILE_SIZE;
    coin + MAILLE as f32 * TILE_SIZE / 2.0 - Vec2::from(centre.local)
}

/// Météo de `carte` à `ecart` m (repère de la grille) d'un lieu `g`, où l'est et le nord sont `(est, nord)` ; hors du
/// territoire, celle de son bord.
fn au_loin(carte: &CarteMeteo, g: Geo, (est, nord): ([f32; 2], [f32; 2]), ecart: Vec2) -> Option<MeteoLocale> {
    let bornes = |debut: i32, n: u16| {
        let debut = f64::from(debut) / 1000.0;
        (debut + 1e-6, debut + f64::from(carte.pas) * f64::from(n - 1) / 1000.0 - 1e-6)
    };
    let ((sud, nord_), (ouest, est_)) = (bornes(carte.sud, carte.lignes), bornes(carte.ouest, carte.colonnes));
    let lat = g.lat + f64::from(ecart.dot(nord.into())) / DEGRE;
    let lon = g.lon + f64::from(ecart.dot(est.into())) / (DEGRE * lat.to_radians().cos().max(0.1));
    carte.au_point(Geo { lat: lat.clamp(sud, nord_), lon: lon.clamp(ouest, est_) })
}

/// Ce que la texture porte pour une météo.
fn valeur(m: &MeteoLocale) -> Vec4 {
    let c = Couche::de(m, 0.0);
    Vec4::new(seuil(c.couverture), c.base, c.sommet, crate::ciel::orage(m).map_or(0.0, |f| 0.3 + 0.7 * f))
}

/// Orage posé pour un essai (`LBDF_CELLULE=x,y,rayon`, en km dans la grille du territoire) : le reste du ciel est clair.
fn cellule_d_essai() -> Option<[f32; 3]> {
    let v = std::env::var("LBDF_CELLULE").ok()?;
    let v: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
    v.try_into().ok()
}

impl Champ {
    /// Suit la vue, posée en `centre` (`g`), et la météo : `carte`, celle du territoire et son tick, ou à défaut `ici`.
    pub fn suivre(&mut self, (centre, g): (Pos, Geo), carte: Option<&(u64, CarteMeteo)>, ici: &MeteoLocale, dt: f32) {
        let carte = carte.filter(|(_, c)| c.au_point(g).is_some());
        let zone = centre.tile.zone();
        let cle = (zone, maille(centre), carte.map(|c| c.0), carte.is_none().then_some(*ici));
        if self.cle != Some(cle) {
            let repere = crate::ciel::repere(zone, g);
            let meteo = |k| carte.and_then(|(_, c)| au_loin(c, g, repere, ecart(centre, k))).unwrap_or(*ici);
            let n = (COTE * COTE) as usize;
            self.voulu = (0..n).map(|k| valeur(&meteo(k))).collect();
            if let Some([x, y, rayon]) = cellule_d_essai() {
                let vue = Vec2::new(centre.tile.zone_ix() as f32, centre.tile.iy as f32);
                for (k, q) in self.voulu.iter_mut().enumerate() {
                    let d = (vue + ecart(centre, k) / 1000.0).distance(Vec2::new(x, y));
                    let orage = (1.5 - d / rayon).clamp(0.0, 1.0);
                    *q = Vec4::new(seuil(0.7 * orage), 1000.0, 2000.0, orage);
                }
            }
            // Les mailles déjà montrées restent où elles sont ; les autres, au bord, arrivent telles quelles.
            let avant = self.cle.filter(|a| a.0 == zone).map(|a| a.1);
            self.montre = (0..n)
                .map(|k| {
                    let garde = avant.and_then(|a| {
                        let m = maille(centre) - a + IVec2::new(k as i32 % COTE, k as i32 / COTE);
                        let dedans = m.min_element() >= 0 && m.max_element() < COTE;
                        dedans.then(|| self.montre[(m.y * COTE + m.x) as usize])
                    });
                    garde.unwrap_or(self.voulu[k])
                })
                .collect();
            (self.cle, self.change) = (Some(cle), true);
        } else if self.montre != self.voulu {
            let part = 1.0 - (-dt / SUIVI).exp();
            for (m, v) in self.montre.iter_mut().zip(&self.voulu) {
                *m = if m.distance(*v) < 1.0 && (m.x - v.x).abs() < 0.003 { *v } else { m.lerp(*v, part) };
            }
            self.change = true;
        }
    }

    /// Plus de champ : le prochain se pose d'un coup.
    pub fn oublier(&mut self) {
        *self = Champ::default();
    }

    /// Bas et haut de tous ses nuages au-dessus du sol (m) ; `None` : aucun.
    pub fn bornes(&self) -> Option<(f32, f32)> {
        let clair = seuil(CLAIR);
        self.montre.iter().filter(|q| q.x < clair).fold(None, |b: Option<(f32, f32)>, q| {
            let haut = if q.w > 0.0 { SOMMET_ORAGE } else { q.z };
            Some(b.map_or((q.y, haut), |(bas, h)| (bas.min(q.y), h.max(haut))))
        })
    }

    /// Milieu du champ depuis `centre` (m).
    pub fn milieu(centre: Pos) -> Vec2 {
        ecart(centre, (COTE / 2 * COTE + COTE / 2) as usize) - MAILLE as f32 * TILE_SIZE / 2.0
    }

    /// Mailles sous l'orage, autour du lieu `centre` : leur milieu, et sa force (0 à 1).
    pub fn orages(&self, centre: Pos) -> impl Iterator<Item = (Pos, f32)> + '_ {
        let forts = self.voulu.iter().enumerate().filter(|(_, q)| q.w > 0.0);
        forts.map(move |(k, q)| (centre.offset(ecart(centre, k).into()), q.w))
    }

    /// La texture, si elle a changé depuis la dernière fois.
    pub fn image(&mut self) -> Option<Vec<u8>> {
        std::mem::take(&mut self.change).then(|| {
            self.montre.iter().flat_map(|q| q.to_array()).flat_map(|x| demi_flottant(x).to_le_bytes()).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::geo::TileId;
    use beta1_common::geodesie::geo_de;

    use super::*;

    const BORDEAUX: Pos = Pos { tile: TileId { ix: 417, iy: 6421 }, local: [120.0, -80.0] };
    const DEUX_SEVRES: Pos = Pos { tile: TileId { ix: 430, iy: 6590 }, local: [0.0; 2] };

    /// La métropole au beau temps, sauf un orage au nord du 46e parallèle.
    fn carte() -> CarteMeteo {
        let beau = MeteoLocale { etages: [0; 3], ..MeteoLocale::CALME };
        let orage = MeteoLocale { etages: [90, 0, 0], pluie: 200, temperature: 20, plafond: 50, ..MeteoLocale::CALME };
        let points = (0..43 * 64).map(|k| if k / 64 >= 20 { orage } else { beau }).collect();
        CarteMeteo { sud: 41_000, ouest: -5_750, pas: 250, lignes: 43, colonnes: 64, points }
    }

    fn vu(champ: &mut Champ, p: Pos, carte: Option<&(u64, CarteMeteo)>) {
        champ.suivre((p, geo_de(p).unwrap()), carte, &MeteoLocale { etages: [0; 3], ..MeteoLocale::CALME }, 1.0);
    }

    fn rang(centre: Pos, lieu: Pos) -> usize {
        let m = maille(lieu) - maille(centre) + COTE / 2;
        (m.y * COTE + m.x) as usize
    }

    #[test]
    fn l_orage_du_nord_se_voit_depuis_le_beau_temps() {
        let (mut c, carte) = (Champ::default(), (1, carte()));
        vu(&mut c, BORDEAUX, Some(&carte));
        let (ici, la_bas) = (c.montre[rang(BORDEAUX, BORDEAUX)], c.montre[rang(BORDEAUX, DEUX_SEVRES)]);
        assert!(ici.x > 0.8 && ici.w == 0.0, "{ici}");
        assert!(la_bas.x < 0.1 && la_bas.w > 0.5, "{la_bas}");
        assert_eq!(c.bornes().map(|b| b.1), Some(SOMMET_ORAGE));
        assert!(c.orages(BORDEAUX).all(|(p, _)| p.distance(BORDEAUX) > 80_000.0));
        assert!(c.orages(BORDEAUX).any(|(p, _)| p.distance(DEUX_SEVRES) < 9_000.0));
    }

    #[test]
    fn le_champ_reste_en_place_quand_la_vue_avance() {
        let (mut c, carte) = (Champ::default(), (1, carte()));
        vu(&mut c, BORDEAUX, Some(&carte));
        let avant = c.montre[rang(BORDEAUX, DEUX_SEVRES)];
        let plus_loin = BORDEAUX.offset([23_000.0, 31_000.0]);
        vu(&mut c, plus_loin, Some(&carte));
        assert_eq!(c.montre[rang(plus_loin, DEUX_SEVRES)], avant);
        // Le milieu de la texture tombe au même endroit du sol, à la maille près.
        let milieu = |p: Pos| p.offset(Champ::milieu(p).into());
        let d = milieu(BORDEAUX).distance(milieu(plus_loin));
        let voulu = (maille(plus_loin) - maille(BORDEAUX)).as_vec2().length() * MAILLE as f32 * TILE_SIZE;
        assert!((d - voulu).abs() < 1.0, "{d} pour {voulu}");
        assert!(Champ::milieu(BORDEAUX).length() <= MAILLE as f32 * TILE_SIZE * 1.5);
    }

    #[test]
    fn une_nouvelle_meteo_arrive_en_douceur_et_la_texture_suit() {
        let mut c = Champ::default();
        vu(&mut c, BORDEAUX, None);
        assert!(c.bornes().is_none(), "sans carte, le temps d'ici : clair");
        assert_eq!(c.image().map(|i| i.len()), Some((COTE * COTE * 8) as usize));
        assert!(c.image().is_none(), "rien de neuf");
        let carte = (7, carte());
        vu(&mut c, BORDEAUX, Some(&carte));
        let k = rang(BORDEAUX, DEUX_SEVRES);
        assert!(c.montre[k].x > 0.8, "pas d'un coup");
        for _ in 0..80 {
            vu(&mut c, BORDEAUX, Some(&carte));
        }
        assert_eq!(c.montre[k], c.voulu[k]);
        assert!(c.image().is_some());
    }
}
