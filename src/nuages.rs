//! Nuages de la météo (A-11, E-01) : les bas sont une couche en volume, que [`crate::volumes`] dessine à la hauteur du
//! plafond et qui fait de l'ombre au sol ; les moyens et les hauts restent peints sur le dôme du ciel
//! ([`crate::ciel_rendu`]). Le réglage coupé, ou vus de trop haut, ils sont tous sur le dôme.
//!
//! La couche est partout celle du temps qu'il y fait ([`champ`]), jusqu'à plus de trois cents kilomètres.
//!
//! Elle suit la météo du centre de la vue en quelques secondes, jamais d'un coup, et glisse avec le vent de sa
//! hauteur. Elle est accrochée au sol, pas à l'origine du rendu, qui se recale. Vue de dessus, elle s'ouvre autour du
//! point visé : elle ne cache pas ce qu'on commande.

use bevy::prelude::*;

mod champ;

use beta1_common::geo::Pos;
use beta1_common::geodesie::geo_de;
use beta1_common::protocol::MeteoLocale;

use champ::Champ;

use crate::app::{GlobeRes, VueRes};
use crate::options::Graphismes;
use crate::relief::{VISIBLE, part_de_carte};
use crate::state::StateRes;
use crate::terrain::Terrain;
use crate::volumes::{NuagesVolumes, Volumes};
use crate::vue::Vue;

/// Base d'une couche trop claire pour faire un plafond (m au-dessus du sol).
const BASE: f32 = 1000.0;
/// Plus bas, c'est du brouillard, que la visibilité montre déjà (m).
const BASE_MIN: f32 = 150.0;
/// Un plafond plus haut est celui des nuages moyens, peints sur le dôme (m).
const BASE_MAX: f32 = 2500.0;
/// Épaisseur de la couche (m) : quelques nuages, ciel bouché.
const EPAISSEUR: [f32; 2] = [400.0, 1500.0];
/// Temps que la couche met à suivre la météo et le relief (s).
const SUIVI: f32 = 5.0;
/// La vue a sauté de plus que cela depuis l'image d'avant : la couche s'y pose d'un coup (m).
const SAUT: f32 = 20_000.0;
/// Couverture sous laquelle il n'y a rien à dessiner.
const CLAIR: f32 = 0.02;
/// Le bruit des nuages se répète à cette distance (m) : multiple de ses périodes dans `volumes.wesl` (33 000, 11 000,
/// 9 000, 1 500 et 500 m) et du côté d'une tile.
const REPETITION: i64 = 99_000;
/// Part de la lumière du sol que retire l'ombre d'un nuage, par une journée claire.
const OMBRE: f32 = 0.5;
/// Seuil du bruit au-dessus duquel il y a un nuage, par dixième de couverture : la part du ciel vraiment bouchée est
/// alors la couverture (mesuré sur le bruit de [`crate::volumes`], essai `la_couverture_est_celle_de_la_meteo`).
const SEUILS: [f32; 11] = [0.9, 0.435, 0.362, 0.313, 0.271, 0.232, 0.195, 0.162, 0.119, 0.087, 0.0];

/// La couche de nuages bas, en altitudes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Couche {
    /// Part du ciel bouchée (0 à 1).
    pub couverture: f32,
    /// Bas et haut (m).
    pub base: f32,
    pub sommet: f32,
}

impl Couche {
    /// La couche de la météo `m`, au-dessus d'un sol à `sol` m d'altitude.
    pub fn de(m: &MeteoLocale, sol: f32) -> Couche {
        let couverture = f32::from(m.etages[0].min(100)) / 100.0;
        let base = m.plafond_m().filter(|p| *p <= BASE_MAX).unwrap_or(BASE).max(BASE_MIN);
        Couche { couverture, base: sol + base, sommet: sol + base + epaisseur(couverture) }
    }

    /// Rapprochée de `voulue`, de la part `k` de leur écart.
    fn vers(self, voulue: Couche, k: f32) -> Couche {
        let m = |a: f32, b: f32| a + (b - a) * k;
        Couche {
            couverture: m(self.couverture, voulue.couverture),
            base: m(self.base, voulue.base),
            sommet: m(self.sommet, voulue.sommet),
        }
    }
}

/// Épaisseur (m) d'une couche qui bouche cette part du ciel.
pub(crate) fn epaisseur(couverture: f32) -> f32 {
    EPAISSEUR[0] + (EPAISSEUR[1] - EPAISSEUR[0]) * couverture
}

/// Seuil du bruit pour cette couverture.
pub(crate) fn seuil(couverture: f32) -> f32 {
    let x = couverture.clamp(0.0, 1.0) * (SEUILS.len() - 1) as f32;
    let k = (x as usize).min(SEUILS.len() - 2);
    SEUILS[k] + (SEUILS[k + 1] - SEUILS[k]) * (x - k as f32)
}

/// Les nuages montrés.
#[derive(Resource, Debug, Default)]
pub(crate) struct Nuages {
    /// La couche basse, quand elle est en volume.
    couche: Option<Couche>,
    /// Centre de la vue à l'image d'avant, et l'altitude de son sol (m).
    lieu: Option<(Pos, f32)>,
    /// Chemin fait avec le vent (m, repère du rendu), à [`REPETITION`] près.
    derive: Vec2,
    /// Le temps qu'il fait tout autour.
    champ: Champ,
}

impl Nuages {
    /// Part du ciel (0 à 1) que le dôme bouche : tous les nuages, ou seulement les moyens et les hauts quand les bas sont
    /// en volume.
    pub fn sur_le_dome(&self, m: &MeteoLocale) -> f32 {
        let part = |x: u8| f32::from(x.min(100)) / 100.0;
        let [_, moyens, hauts] = m.etages.map(part);
        if self.couche.is_some() { 1.0 - (1.0 - moyens) * (1.0 - hauts) } else { part(m.nuages) }
    }

    /// Pose la couche dans les réglages `u` du moteur volumétrique, pour la vue `v` ; `jour` : part du jour (0 à 1).
    pub fn poser(&self, u: &mut Volumes, v: &Vue, jour: f32) {
        // Le point visé, même sans nuage : les fumées et les champignons s'ouvrent aussi autour de lui.
        let [x, y] = v.monde(v.centre);
        let sol = self.lieu.map_or(0.0, |(_, sol)| sol);
        let distance = u.camera.xyz().distance(Vec3::new(x, y, sol));
        u.foyer = Vec4::new(x, y, distance.max(1.0), 0.0);
        let (Some(c), Some((bas, haut))) = (self.couche, self.champ.bornes()) else { return };
        u.couche = Vec4::new(0.0, sol + bas, sol + haut, 1.0);
        u.champ = (Vec2::new(x, y) + Champ::milieu(v.centre)).extend(champ::PORTEE).extend(sol);
        u.defile = self.decalage(v).extend(u.defile.z).extend(0.0);
        // Sous un ciel bouché, plus de soleil à cacher : tout est déjà à l'ombre.
        let ombre = OMBRE * jour * (1.0 - c.couverture * c.couverture);
        // La carte, elle, est toujours au clair (C-02).
        u.foyer.w = ombre * (1.0 - part_de_carte(distance));
    }

    /// Les endroits sous l'orage autour du lieu `centre`, et sa force (0 à 1).
    pub fn orages(&self, centre: Pos) -> impl Iterator<Item = (Pos, f32)> + '_ {
        self.champ.orages(centre)
    }

    /// Ce qui passe du repère du rendu à celui du bruit (m, dans [0, [`REPETITION`][) : le bruit tient au sol.
    fn decalage(&self, v: &Vue) -> Vec2 {
        (Vec2::from(v.origine_modulo(REPETITION)) - self.derive).map(|x| x.rem_euclid(REPETITION as f32))
    }
}

/// Fait suivre à la couche la météo du centre de la vue, son sol et le vent.
pub(crate) fn suivre(
    (etat, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    graphismes: Option<Res<Graphismes>>,
    temps: Res<Time>,
    fenetres: Query<&Window>,
    mut nuages: ResMut<Nuages>,
    (texture, mut images): (Option<Res<NuagesVolumes>>, ResMut<Assets<Image>>),
) {
    let Some(v) = &vue.0 else { return };
    let voulus = graphismes.as_deref().copied().unwrap_or_default().nuages;
    let distance = v.distance(fenetres.single().map_or(720.0, |f| f.height()));
    let Some(g) = geo_de(v.centre).filter(|_| voulus && !globe.actif() && distance <= VISIBLE) else {
        (nuages.couche, nuages.lieu) = (None, None);
        nuages.champ.oublier();
        return;
    };
    let m = etat.0.meteo;
    let avant = nuages.lieu.filter(|(p, _)| p.distance(v.centre) <= SAUT);
    // Tile pas encore là : le sol d'à côté.
    let sol = terrain.altitude(v.centre).or(avant.map(|a| a.1)).unwrap_or(0.0).max(0.0);
    let voulue = Couche::de(&m, sol);
    let dt = temps.delta_secs();
    let suivie = nuages.couche.filter(|_| avant.is_some());
    nuages.couche = Some(suivie.map_or(voulue, |c| c.vers(voulue, 1.0 - (-dt / SUIVI).exp())));
    nuages.lieu = Some((v.centre, sol));
    nuages.champ.suivre((v.centre, g), etat.0.carte_meteo.as_ref(), &m, dt);
    if let Some(donnees) = nuages.champ.image()
        && let Some(mut image) = texture.and_then(|t| images.get_mut(&t.0))
    {
        image.data = Some(donnees);
    }
    let (est, nord) = crate::ciel::repere(v.centre.tile.zone(), g);
    let [e, n] = m.vent_a(voulue.base - sol);
    let vent = Vec2::from(est) * e + Vec2::from(nord) * n;
    nuages.derive = (nuages.derive + vent * dt).map(|x| x.rem_euclid(REPETITION as f32));
}

/// Suit les nuages de la météo, avant le ciel et le moteur volumétrique qui les dessinent.
pub struct NuagesPlugin;

impl Plugin for NuagesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Nuages>().add_systems(Update, suivre.in_set(crate::etapes::EtapeImage::Scene));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::{TILE_SIZE, TileId};

    fn meteo(etages: [u8; 3], plafond: u8) -> MeteoLocale {
        MeteoLocale { etages, plafond, ..MeteoLocale::CALME }
    }

    #[test]
    fn la_couche_est_au_plafond() {
        let calme = MeteoLocale::CALME.plafond;
        // Stratus à 400 m, au-dessus d'un sol à 100 m.
        let c = Couche::de(&meteo([90, 0, 0], 20), 100.0);
        assert_eq!((c.couverture, c.base), (0.9, 500.0));
        assert!((c.sommet - c.base - epaisseur(0.9)).abs() < 0.01);
        // Quelques cumulus sans plafond ; un plafond de nuages moyens n'est pas le leur ; un brouillard reste au sol.
        assert_eq!(Couche::de(&meteo([30, 0, 0], calme), 0.0).base, BASE);
        assert_eq!(Couche::de(&meteo([30, 90, 0], 140), 0.0).base, BASE);
        assert_eq!(Couche::de(&meteo([100, 0, 0], 1), 0.0).base, BASE_MIN);
    }

    #[test]
    fn le_dome_garde_ce_qui_n_est_pas_en_volume() {
        let m = MeteoLocale { nuages: 95, ..meteo([90, 50, 0], 20) };
        let mut n = Nuages::default();
        assert_eq!(n.sur_le_dome(&m), 0.95);
        n.couche = Some(Couche::de(&m, 0.0));
        assert_eq!(n.sur_le_dome(&m), 0.5);
    }

    #[test]
    fn plus_de_nuages_plus_bas_le_seuil() {
        assert!(SEUILS.windows(2).all(|s| s[0] > s[1]));
        assert_eq!((seuil(0.0), seuil(0.5), seuil(1.0), seuil(2.0)), (0.9, 0.232, 0.0, 0.0));
        assert!((seuil(0.55) - (0.232 + 0.195) / 2.0).abs() < 1e-5);
    }

    #[test]
    fn les_nuages_tiennent_au_sol_quand_l_origine_se_recale() {
        let n = Nuages { derive: Vec2::new(1234.0, -567.0), ..Nuages::default() };
        let p = Pos { tile: TileId { ix: 152, iy: 6839 }, local: [120.0, -30.0] };
        let bruit = |origine: TileId| {
            let mut v = Vue::new(p);
            v.origine = origine;
            (Vec2::from(v.monde(p)) + n.decalage(&v)).map(|x| x.rem_euclid(REPETITION as f32))
        };
        assert!(bruit(p.tile).distance(bruit(TileId { ix: 147, iy: 6845 })) < 0.05);
        assert_eq!([33_000, 11_000, 9000, 1500, 500, TILE_SIZE as i64].map(|periode| REPETITION % periode), [0; 6]);
    }

    #[test]
    fn rien_a_dessiner_par_ciel_clair_ni_d_ombre_par_ciel_bouche() {
        let p = Pos { tile: TileId { ix: 152, iy: 6839 }, local: [0.0, 0.0] };
        let mut u = Volumes::default();
        Nuages::default().poser(&mut u, &Vue::new(p), 1.0);
        assert!(u.couche.w == 0.0 && u.foyer.z >= 1.0, "le point visé est connu même sans nuage");
        let poses = |basse: u8, jour: f32| {
            let m = meteo([basse, 0, 0], 50);
            let mut n = Nuages { couche: Some(Couche::de(&m, 0.0)), ..Nuages::default() };
            n.champ.suivre((p, geo_de(p).unwrap()), None, &m, 1.0);
            let mut u = Volumes::default();
            n.poser(&mut u, &Vue::new(p), jour);
            (u.couche.w, u.foyer.w)
        };
        assert_eq!(poses(0, 1.0), (0.0, 0.0));
        assert_eq!(poses(100, 1.0), (1.0, 0.0));
        assert!(poses(40, 1.0).1 > 0.3 && poses(40, 0.0) == (1.0, 0.0));
    }
}
