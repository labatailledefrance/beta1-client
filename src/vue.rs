//! Caméra du client : point visé au sol, échelle, inclinaison, cap, origine du
//! rendu, et vue envoyée au serveur.
//!
//! La caméra est en perspective et tourne autour d'un point visé au sol (une
//! orbite, comme dans P-26). Le zoom se règle en **mètres par pixel** au centre
//! de l'écran ; la distance de la caméra s'en déduit avec la hauteur de la
//! fenêtre. De près, on voit le sol en biais ; de loin (au-delà de 6 km), la
//! caméra est d'aplomb et le nord en haut : la carte d'état-major (C-02). Sous
//! l'orbite la plus basse, l'œil ne descend plus : il lève le regard vers le ciel.
//!
//! Le rendu travaille en mètres relatifs à une **origine** (une tile) proche de
//! la caméra : des f32 précis au millimètre. Au-delà de 5 km, l'origine est
//! recalée sur la tile visée (C-01), comme on renumérote un sous-réseau quand
//! il déborde. Repère du rendu : x vers l'est, y vers le nord de la grille,
//! z vers le haut.

use crate::nombres::lisse;
use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use beta1_common::protocol::{ClientMessage, RAYON_MAX};

/// Échelle de départ (m par pixel).
pub const ECHELLE_DEPART: f32 = 0.5;
/// Échelles extrêmes (m par pixel) : de tout près (2,5 mm : l'œil à 3,7 m du point visé
/// dans une fenêtre de 1 080 pixels de haut, un fantassin sur les deux tiers de l'écran)
/// au globe entier (20 km).
pub const ECHELLE_MIN: f32 = 0.0025;
/// Voir [`ECHELLE_MIN`].
pub const ECHELLE_MAX: f32 = 20_000.0;
/// Hauteur minimale de l'œil au-dessus du relief (m) : de tout près, une pente ne le cache pas.
pub const OEIL_SOL: f32 = 1.0;
/// Déplacement de la caméra au-delà duquel on renvoie la vue au serveur (m).
pub const RENVOI: f32 = 25.0;
/// Distance de l'origine au-delà de laquelle on la recale (m).
pub const RECALAGE: f32 = 5000.0;
/// Champ vertical de la caméra (radians) : 40°, comme P-26.
pub const FOV: f32 = 40.0 * std::f32::consts::PI / 180.0;
/// Cap de départ : la caméra au sud du point visé, qui regarde le nord.
pub const CAP_NORD: f32 = -std::f32::consts::FRAC_PI_2;
/// Distance (m) à partir de laquelle le nord est toujours en haut, comme sur une carte.
pub const NORD_EN_HAUT: f32 = 7000.0;
/// Inclinaison de départ (radians au-dessus de l'horizon).
pub const INCLINAISON_DEPART: f32 = 0.9;
/// Inclinaison d'aplomb (un peu moins que π/2 : `looking_at` garde un haut défini).
pub const APLOMB: f32 = 1.5607;
/// Orbite la plus basse (radians au-dessus de l'horizon) : en deçà, l'œil reste où il est et
/// le regard se lève (on lève la tête).
pub const ORBITE_MIN: f32 = 0.2;
/// Regard levé au plus (radians) : le centre de l'écran à 52° au-dessus de l'horizon, le haut
/// de l'écran à 72° (champ de 40°).
pub const REGARD_MAX: f32 = 1.1;
/// Ce que suit un rayon vers le sol ([`Vue::contact`]) : altitudes du plus haut sommet et du point le plus bas, portée
/// d'un rayon qui ne descend pas, altitude de l'œil d'où le relief ne cache plus rien (m), et nombre de pas au plus.
const SOMMET: f32 = 4900.0;
const FOND: f32 = -100.0;
const HORIZON: f32 = 20_000.0;
const VUE_DE_HAUT: f32 = 12_000.0;
const PAS_DU_RAYON: usize = 1000;

/// Caméra.
#[derive(Debug, Clone, PartialEq)]
pub struct Vue {
    /// Point visé au sol (centre de l'écran).
    pub centre: Pos,
    /// Mètres par pixel au centre de l'écran.
    pub echelle: f32,
    /// Origine des coordonnées du rendu.
    pub origine: TileId,
    /// Cap de la caméra vue du point visé (radians, 0 : la caméra est à l'est).
    pub cap: f32,
    /// Inclinaison voulue de près (radians au-dessus de l'horizon) ; sous [`ORBITE_MIN`], de
    /// combien le regard se lève (voir [`Vue::regard`]).
    pub inclinaison: f32,
}

impl Vue {
    /// Caméra centrée sur `centre`.
    pub fn new(centre: Pos) -> Vue {
        Vue { centre, echelle: ECHELLE_DEPART, origine: centre.tile, cap: CAP_NORD, inclinaison: INCLINAISON_DEPART }
    }

    /// Coordonnées de rendu (m depuis le centre de la tile d'origine).
    pub fn monde(&self, p: Pos) -> [f32; 2] {
        Pos { tile: self.origine, local: [0.0, 0.0] }.vector_to(p)
    }

    /// Où est l'origine du rendu dans un motif accroché au sol qui se répète tous les `periode` m (multiple du côté
    /// d'une tile) : ajouté à un point du rendu, il ne change pas quand elle se recale.
    pub fn origine_modulo(&self, periode: i64) -> [f32; 2] {
        [self.origine.ix, self.origine.iy].map(|i| (i64::from(i) * TILE_SIZE as i64).rem_euclid(periode) as f32)
    }

    /// Position d'un point du rendu (inverse de [`monde`](Self::monde)).
    pub fn position(&self, m: [f32; 2]) -> Pos {
        Pos { tile: self.origine, local: [0.0, 0.0] }.offset(m)
    }

    /// Distance de la caméra au point visé (m) pour une fenêtre de `hauteur` pixels.
    pub fn distance(&self, hauteur: f32) -> f32 {
        self.echelle * hauteur.max(1.0) / (2.0 * (FOV / 2.0).tan())
    }

    /// Échelle (m par pixel) qui place la caméra à `distance` m.
    pub fn echelle_de(distance: f32, hauteur: f32) -> f32 {
        distance * 2.0 * (FOV / 2.0).tan() / hauteur.max(1.0)
    }

    /// Cap et inclinaison effectifs à `distance` m : d'aplomb au-delà de 6 km,
    /// nord en haut au-delà de 7 km (carte d'état-major).
    pub fn angles(&self, distance: f32) -> (f32, f32) {
        let i = self.inclinaison.max(ORBITE_MIN);
        let p = i + (APLOMB - i) * lisse(1200.0, 6000.0, distance);
        let mut d = (CAP_NORD - self.cap) % std::f32::consts::TAU;
        if d > std::f32::consts::PI {
            d -= std::f32::consts::TAU;
        } else if d < -std::f32::consts::PI {
            d += std::f32::consts::TAU;
        }
        (self.cap + d * lisse(2500.0, NORD_EN_HAUT, distance), p)
    }

    /// Regard levé (radians) au-dessus de la visée vers le point, à `distance` m : ce que
    /// l'inclinaison voulue descend sous [`ORBITE_MIN`], de près (il s'efface avant 6 km, comme
    /// l'inclinaison).
    pub fn regard(&self, distance: f32) -> f32 {
        (ORBITE_MIN - self.inclinaison).max(0.0) * (1.0 - lisse(1200.0, 6000.0, distance))
    }

    /// Œil de la caméra dans le repère du rendu, pour un point visé à l'altitude `z`.
    pub fn oeil(&self, distance: f32, z: f32) -> [f32; 3] {
        let (cap, p) = self.angles(distance);
        let c = self.monde(self.centre);
        let (sc, cc) = cap.sin_cos();
        let (sp, cp) = p.sin_cos();
        [c[0] + cc * cp * distance, c[1] + sc * cp * distance, z + sp * distance]
    }

    /// Déplace la caméra de `pixels` (x vers la droite, y vers le haut de
    /// l'écran), dans le sens de l'écran.
    pub fn deplacer(&mut self, pixels: [f32; 2], distance: f32) {
        let (cap, _) = self.angles(distance);
        // Devant (vers le haut de l'écran) : de la caméra vers le point visé ; droite : devant tourné de -90°.
        let (s, c) = cap.sin_cos();
        let (devant, droite) = ([-c, -s], [-s, c]);
        let d = [
            (droite[0] * pixels[0] + devant[0] * pixels[1]) * self.echelle,
            (droite[1] * pixels[0] + devant[1] * pixels[1]) * self.echelle,
        ];
        self.centre = self.centre.offset(d);
    }

    /// Tourne la caméra autour du point visé (radians).
    pub fn orbiter(&mut self, cap: f32, inclinaison: f32) {
        self.cap = (self.cap + cap) % std::f32::consts::TAU;
        self.inclinaison = (self.inclinaison + inclinaison).clamp(ORBITE_MIN - REGARD_MAX, APLOMB);
    }

    /// Multiplie l'échelle par `facteur` (> 1 : on s'éloigne), dans les bornes.
    pub fn zoomer(&mut self, facteur: f32) {
        if facteur.is_finite() && facteur > 0.0 {
            self.echelle = (self.echelle * facteur).clamp(ECHELLE_MIN, ECHELLE_MAX);
        }
    }

    /// Saute à `centre` (autre territoire), à l'échelle `echelle` bornée.
    pub fn aller(&mut self, centre: Pos, echelle: f32) {
        self.centre = centre;
        self.origine = centre.tile;
        self.echelle = ECHELLE_DEPART;
        self.zoomer(echelle / ECHELLE_DEPART);
    }

    /// Point du sol plat (z = 0) sous un rayon du rendu ; `None` s'il ne descend pas.
    pub fn sol(&self, origine: [f32; 3], direction: [f32; 3]) -> Option<Pos> {
        if direction[2] > -1e-4 {
            return None;
        }
        let t = origine[2] / -direction[2];
        Some(self.position([origine[0] + direction[0] * t, origine[1] + direction[1] * t]))
    }

    /// Point du sol que rencontre d'abord un rayon du rendu (sa direction de longueur 1), sur un relief dont on donne
    /// l'altitude, prise à 0 m là où elle n'est pas connue. Le rayon est suivi depuis l'œil, pour qu'une colline cache ce
    /// qui est derrière elle : par pas courts près de l'œil et du sol, longs ailleurs, [`PAS_DU_RAYON`] au plus.
    pub fn contact(&self, o: [f32; 3], d: [f32; 3], altitude: impl Fn(Pos) -> Option<f32>) -> Option<Pos> {
        let point = |t: f32| self.position([o[0] + d[0] * t, o[1] + d[1] * t]);
        let hauteur = |t: f32| o[2] + d[2] * t - altitude(point(t)).unwrap_or(0.0);
        let descend = d[2] <= -1e-4;
        if o[2] < VUE_DE_HAUT {
            // Rien au-dessus du plus haut sommet, ni au-dessous du point le plus bas.
            let a = |z: f32| (o[2] - z) / -d[2];
            let (mut t, fin) = if descend { (a(SOMMET).max(0.0), a(FOND)) } else { (0.0, HORIZON) };
            // Dernier endroit où le rayon était au-dessus du sol : un œil dans le relief commence par en sortir.
            let mut dehors = None;
            for k in 0..PAS_DU_RAYON {
                let h = hauteur(t);
                match dehors {
                    _ if h > 0.0 => dehors = Some(t),
                    Some(dessus) => {
                        let (mut dessus, mut dessous) = (dessus, t);
                        for _ in 0..20 {
                            let milieu = (dessus + dessous) / 2.0;
                            if hauteur(milieu) > 0.0 { dessus = milieu } else { dessous = milieu }
                        }
                        return Some(point(dessous));
                    }
                    None => {}
                }
                if t >= fin {
                    break;
                }
                // Près du sol, environ un pixel, pour ne pas sauter le bord d'une falaise ; un rayon rasant allonge le pas.
                let court = (t / 1000.0).max(0.25) * (1.0 + k as f32 / 50.0);
                t = (t + court.max(h / 2.0)).min(fin);
            }
        }
        // De très haut, aucune colline n'en cache une autre : un plan à l'altitude du sol trouvé, quatre fois.
        let mut p = self.sol(o, d)?;
        for _ in 0..4 {
            p = self.sol([o[0], o[1], o[2] - altitude(p).unwrap_or(0.0)], d)?;
        }
        Some(p)
    }

    /// Zone de projection de la caméra.
    pub fn zone(&self) -> u8 {
        self.centre.tile.zone()
    }

    /// Recale l'origine si la caméra s'en est trop éloignée ; rend vrai s'il l'a fait.
    pub fn recaler(&mut self) -> bool {
        let m = self.monde(self.centre);
        if m[0].abs().max(m[1].abs()) > RECALAGE {
            self.origine = self.centre.tile;
            return true;
        }
        false
    }
}

/// Dernière vue envoyée au serveur : son centre.
#[derive(Debug, Default)]
pub struct VueEnvoyee(Option<Pos>);

impl VueEnvoyee {
    /// Vue à envoyer au serveur, si la caméra a assez bougé depuis la dernière.
    pub fn message(&mut self, v: &Vue) -> Option<ClientMessage> {
        if self.0.is_some_and(|e| e.distance(v.centre) < RENVOI) {
            return None;
        }
        self.0 = Some(v.centre);
        Some(ClientMessage::vue(v.centre, RAYON_MAX))
    }

    /// Connexion perdue : la vue est à renvoyer.
    pub fn oublier(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    fn proche(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn deplacement_et_echelle() {
        let mut v = Vue::new(BREST);
        // De loin, nord en haut : 100 px à droite = vers l'est.
        v.deplacer([100.0, -40.0], 50_000.0);
        assert!(proche(v.monde(v.centre), [50.0, -20.0]), "{:?}", v.monde(v.centre));
        v.zoomer(1e9);
        assert_eq!(v.echelle, ECHELLE_MAX);
        v.zoomer(0.0);
        assert_eq!(v.echelle, ECHELLE_MAX);
        v.zoomer(1e-9);
        assert_eq!(v.echelle, ECHELLE_MIN);
    }

    #[test]
    fn deplacement_selon_le_cap() {
        let mut v = Vue::new(BREST);
        // Caméra à l'ouest du point visé (cap π), de près : le haut de l'écran est l'est.
        v.cap = std::f32::consts::PI;
        v.deplacer([0.0, 10.0], 100.0);
        assert!(proche(v.monde(v.centre), [5.0, 0.0]), "{:?}", v.monde(v.centre));
    }

    #[test]
    fn distance_et_angles() {
        let v = Vue::new(BREST);
        let d = v.distance(900.0);
        assert!((Vue::echelle_de(d, 900.0) - v.echelle).abs() < 1e-6);
        // De près : l'inclinaison voulue ; de loin : d'aplomb, nord en haut.
        assert_eq!(v.angles(500.0), (CAP_NORD, INCLINAISON_DEPART));
        let mut w = v.clone();
        w.cap = 0.3;
        let (cap, p) = w.angles(10_000.0);
        assert!((cap - CAP_NORD).abs() < 1e-5 && (p - APLOMB).abs() < 1e-6);
        // L'œil d'aplomb est au-dessus du point visé (à 1 % près : l'aplomb n'est pas tout à fait π/2), au sud.
        let o = w.oeil(10_000.0, 0.0);
        assert!(o[0].abs() < 1.0 && (-110.0..0.0).contains(&o[1]) && (o[2] - 10_000.0).abs() < 1.0, "{o:?}");
    }

    #[test]
    fn sous_l_orbite_la_plus_basse_le_regard_se_leve() {
        let mut v = Vue::new(BREST);
        v.inclinaison = ORBITE_MIN + 0.1;
        assert_eq!(v.regard(500.0), 0.0);
        // On continue d'incliner : l'orbite reste au plus bas, le regard monte.
        v.orbiter(0.0, -0.5);
        assert_eq!(v.angles(500.0).1, ORBITE_MIN);
        assert!((v.regard(500.0) - 0.4).abs() < 1e-6, "{}", v.regard(500.0));
        let o = v.oeil(500.0, 0.0);
        v.orbiter(0.0, -10.0);
        assert!((v.regard(500.0) - REGARD_MAX).abs() < 1e-6);
        assert_eq!(v.oeil(500.0, 0.0), o, "l'œil ne bouge plus");
        // De loin, d'aplomb : plus de regard levé.
        assert_eq!(v.regard(10_000.0), 0.0);
        assert!((v.angles(10_000.0).1 - APLOMB).abs() < 1e-6);
        // Et on redescend le regard avant de remonter l'orbite.
        v.orbiter(0.0, REGARD_MAX + 0.3);
        assert_eq!(v.regard(500.0), 0.0);
        assert!((v.angles(500.0).1 - (ORBITE_MIN + 0.3)).abs() < 1e-5);
    }

    #[test]
    fn sol_sous_un_rayon() {
        let v = Vue::new(BREST);
        assert_eq!(v.sol([10.0, 20.0, 100.0], [0.0, 0.0, -1.0]), Some(BREST.offset([10.0, 20.0])));
        let p = v.sol([0.0, 0.0, 100.0], [0.6, 0.0, -0.8]);
        assert!(p.is_some_and(|p| (p.distance(BREST) - 75.0).abs() < 1e-3));
        assert_eq!(v.sol([0.0, 0.0, 100.0], [1.0, 0.0, 0.0]), None);
    }

    #[test]
    fn vue_renvoyee_seulement_quand_elle_bouge() {
        let (mut v, mut envoyee) = (Vue::new(BREST), VueEnvoyee::default());
        assert_eq!(envoyee.message(&v), Some(ClientMessage::Vue { centre: BREST, rayon: RAYON_MAX }));
        assert_eq!(envoyee.message(&v), None);
        v.deplacer([10.0, 0.0], 1e5);
        assert_eq!(envoyee.message(&v), None, "5 m : pas de renvoi");
        v.deplacer([50.0, 0.0], 1e5);
        assert!(envoyee.message(&v).is_some(), "30 m : renvoi");
        assert_eq!(envoyee.message(&v), None);
        envoyee.oublier();
        assert!(envoyee.message(&v).is_some(), "nouvelle connexion : renvoi");
    }

    #[test]
    fn saut_vers_un_autre_territoire() {
        let (mut v, mut envoyee) = (Vue::new(BREST), VueEnvoyee::default());
        let _ = envoyee.message(&v);
        let reunion = Pos { tile: TileId::from_zone(3, 340, 7660).unwrap_or(BREST.tile), local: [0.0, 0.0] };
        v.aller(reunion, 1e9);
        assert_eq!((v.zone(), v.origine, v.echelle), (3, reunion.tile, ECHELLE_MAX));
        assert_eq!(v.monde(v.centre), [0.0, 0.0]);
        assert!(envoyee.message(&v).is_some(), "vue renvoyée après le saut");
    }

    #[test]
    fn recalage_au_dela_de_5_km() {
        let mut v = Vue::new(BREST);
        v.echelle = 10.0;
        v.deplacer([400.0, 0.0], 1e5);
        assert!(!v.recaler(), "4 km : on garde l'origine");
        v.deplacer([200.0, 0.0], 1e5);
        assert!(v.recaler());
        assert_eq!(v.origine, TileId { ix: 152, iy: 6839 });
        assert!(v.monde(v.centre)[0].abs() < 500.0);
    }

    /// Un rayon part de `o` vers `but` ; rend où il touche ce relief (m du rendu).
    fn touche(o: [f32; 3], but: [f32; 3], relief: impl Fn([f32; 2]) -> Option<f32>) -> Option<[f32; 2]> {
        let v = Vue::new(Pos { tile: BREST.tile, local: [0.0, 0.0] });
        let e: [f32; 3] = std::array::from_fn(|k| but[k] - o[k]);
        let l = e.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.contact(o, e.map(|x| x / l), |p| relief(v.monde(p))).map(|p| v.monde(p))
    }

    fn pres(a: Option<[f32; 2]>, b: [f32; 2], marge: f32) {
        assert!(a.is_some_and(|a| (a[0] - b[0]).hypot(a[1] - b[1]) < marge), "{a:?} au lieu de {b:?}");
    }

    #[test]
    fn le_plateau_cache_le_creux_de_derriere() {
        // Un plateau à 176 m jusqu'à x = 50, puis une falaise et un creux à 0 m.
        let falaise = |m: [f32; 2]| Some(if m[0] < 50.0 { 176.0 } else { 0.0 });
        for recul in [20.0, 200.0, 1500.0] {
            let o = [-recul, 0.0, 176.0 + recul * 0.9];
            pres(touche(o, [0.0, 3.0, 176.0], falaise), [0.0, 3.0], 0.05);
            pres(touche(o, [45.0, 0.0, 176.0], falaise), [45.0, 0.0], 0.05);
        }
        // Par-dessus le bord, c'est bien le creux.
        pres(touche([-20.0, 0.0, 300.0], [200.0, 0.0, 0.0], falaise), [200.0, 0.0], 0.05);
        // D'en bas, la paroi, même d'un regard qui monte.
        pres(touche([300.0, 0.0, 20.0], [50.0, 0.0, 100.0], falaise), [50.0, 0.0], 0.1);
    }

    #[test]
    fn un_sol_plat_ou_pas_encore_la() {
        for z in [Some(0.0), None, Some(120.0), Some(-3.0)] {
            let sol = z.unwrap_or(0.0);
            for (oeil, loin) in [(2.0, 30.0), (80.0, 100.0), (900.0, 9000.0), (11_000.0, 2000.0)] {
                pres(touche([0.0, 0.0, sol + oeil], [loin, 5.0, sol], |_| z), [loin, 5.0], 0.02 + loin * 1e-3);
            }
            // De très haut, comme sur la carte.
            pres(touche([0.0, 0.0, 5e5], [3000.0, 0.0, sol], |_| z), [3000.0, 0.0], 1.0);
            assert_eq!(touche([0.0, 0.0, sol + 10.0], [100.0, 0.0, sol + 20.0], |_| z), None, "le ciel");
        }
    }

    #[test]
    fn un_rayon_rasant_reste_borne() {
        let appels = std::cell::Cell::new(0);
        touche([0.0, 0.0, 2.0], [15_000.0, 0.0, 0.0], |_| {
            appels.set(appels.get() + 1);
            Some(0.0)
        });
        assert!(appels.get() <= PAS_DU_RAYON + 30, "{}", appels.get());
    }
}
