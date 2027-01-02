//! Houle (A-11, E-01) : la surface de la mer monte et descend sous une somme de vagues que donnent la
//! hauteur et le vent de la météo locale, plus fortes au large qu'à l'abri. Le shader (`houle.wesl`) en dessine la surface,
//! le processeur y fait flotter les navires : l'un et l'autre lisent les mêmes nombres, ceux de [`Houle::tampon`].
//!
//! Une vague de longueur donnée a toujours la même place : seule son amplitude suit la météo. Son nombre de crêtes sur
//! 1 000 m est entier, comme celui des petites vagues d'`eau.wesl` : rien ne saute d'une tile à l'autre, ni quand l'origine
//! du rendu se recale.
//!
//! Ici, la logique pure ; le système qui l'avance à chaque image est dans [`abri`].
//!
//! Analogie : un égaliseur dont les fréquences sont fixes, et dont la météo pousse les curseurs.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use crate::extrapolation::PESANTEUR;

mod abri;

use crate::nombres::lisse;
pub(crate) use abri::{HoulePlugin, agiter};

/// Longueurs (m) des vagues, des plus longues aux plus courtes.
const LONGUEURS: [f32; 4] = [150.0, 95.0, 58.0, 34.0];
/// Directions de chaque longueur, tout autour.
const DIRECTIONS: usize = 12;
/// Vagues dessinées ensemble au plus : quatre directions autour du vent, par longueur.
const ONDES: usize = 16;
/// La mer se répète tous les tant de mètres : le côté d'une tile.
const MOTIF: f32 = beta1_common::geo::TILE_SIZE;
/// Demi-ouverture (rad) de l'éventail des vagues autour du vent.
const EVENTAIL: f32 = PI / 3.0;
/// Longueur (m) des vagues les plus fortes d'une mer de 1 m ; elle grandit comme la racine de leur hauteur.
const DOMINANTE: f32 = 60.0;
/// Étalement des longueurs autour d'elle (écart de leur logarithme).
const ETALEMENT: f32 = 0.45;
/// Sous cette hauteur (m), la mer est plate.
const PLATE: f32 = 0.1;
/// Une vague a la crête plus pointue que le creux : part de sa hauteur, à la crête.
const CRETE: f32 = 0.3;
/// Temps (s) que met la mer à suivre la météo.
const INERTIE: f32 = 8.0;
/// Vent de fond (m/s), vers l'est : la houle de l'Atlantique, quand il ne souffle pas.
const FOND: Vec2 = Vec2::new(1.0, 0.0);
/// Part de la vitesse des vagues que garde le mode épilepsie, comme celles d'`eau.wesl`.
const LENTEUR: f32 = 0.4;

/// Pas (m) de la carte de l'agitation, une division du côté d'une tile, et nœuds par côté.
pub(crate) const PAS: f32 = 20.0;
pub(crate) const COTE: usize = 288;
/// Distances (m) de ce qui n'est pas la pleine mer où les vagues commencent, puis sont entières.
const ABRI: [f32; 2] = [40.0, 320.0];
/// Distances (m) de l'œil où la surface cesse de monter et descendre : au-delà, le relief est trop lâche pour la suivre.
pub(crate) const EFFACEE: [f32; 2] = [1500.0, 2200.0];

/// Largeur (m) d'une coque qui roule la moitié de la pente d'une vague : plus large, elle est plus lente à la suivre.
const LARGE: f32 = 14.0;
/// Pente (m par m) d'un navire au plus.
const PENTE_MAX: f32 = 0.35;

/// Une vague : `a cos(n · p − phase)`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Onde {
    /// Nombre d'onde (rad par m), dans le sens où elle va.
    n: Vec2,
    /// Amplitude (m).
    a: f32,
    phase: f32,
}

/// Tirage de 0 à 1 de la vague `k`.
fn tirage(k: usize) -> f32 {
    (k as f32 * 0.618_034 + 0.137).fract()
}

/// Les vagues d'une mer de `hauteur` m (hauteur significative) sous ce `vent` (m/s, sens où va l'air), au temps `t` (s).
fn ondes(hauteur: f32, vent: Vec2, t: f64) -> Vec<Onde> {
    if hauteur < PLATE {
        return Vec::new();
    }
    let cap = vent.y.atan2(vent.x);
    let dominante = DOMINANTE * hauteur.sqrt();
    let forces = LONGUEURS.map(|l| (-((l / dominante).ln() / ETALEMENT).powi(2) / 2.0).exp());
    let total: f32 = forces.iter().sum();
    // Énergie de la mer : la hauteur significative vaut quatre fois l'écart type de la surface.
    let energie = hauteur * hauteur / 16.0;
    let mut v = Vec::with_capacity(ONDES);
    for (i, (longueur, force)) in LONGUEURS.into_iter().zip(forces).enumerate() {
        for d in 0..DIRECTIONS {
            // D'une longueur à l'autre, les directions ne s'alignent pas.
            let angle = (d as f32 + 0.37 * i as f32) / DIRECTIONS as f32 * TAU;
            let ecart = (angle - cap + PI).rem_euclid(TAU) - PI;
            if ecart.abs() >= EVENTAIL {
                continue;
            }
            // Quatre directions à la fois dans l'éventail : leurs parts font toujours 2.
            let part = (1.5 * ecart).cos().powi(2) / 2.0;
            let n = (Vec2::from_angle(angle) * MOTIF / longueur).round() * TAU / MOTIF;
            // Vitesse d'une vague en eau profonde.
            let tours = f64::from((PESANTEUR * n.length()).sqrt()) * t / std::f64::consts::TAU;
            let phase = (tours.fract() as f32 + tirage(DIRECTIONS * i + d)) * TAU;
            v.push(Onde { n, a: (2.0 * energie * force / total * part).sqrt(), phase });
        }
    }
    v
}

/// Carte de l'agitation autour de la caméra : 0 contre une côte, un quai ou une île, 1 en pleine mer. Un nœud tous les
/// [`PAS`] m, ligne 0 au sud.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Agitation(Vec<u8>);

impl Default for Agitation {
    fn default() -> Agitation {
        Agitation(vec![0; COTE * COTE])
    }
}

impl Agitation {
    /// D'après les nœuds en pleine mer, ligne par ligne ; hors de la carte, on ne sait pas : rien n'y abrite.
    pub(crate) fn new(mer: &[bool]) -> Agitation {
        let mut d: Vec<f32> = mer.iter().map(|m| if *m { f32::INFINITY } else { 0.0 }).collect();
        // Distance à l'abri le plus proche, en nœuds : un passage vers le nord-est, un autre vers le sud-ouest.
        let diagonale = std::f32::consts::SQRT_2;
        let mut passer = |k: usize, voisins: [Option<usize>; 2], coins: [Option<usize>; 2]| {
            let droit = voisins.into_iter().flatten().map(|v| d[v] + 1.0);
            let biais = coins.into_iter().flatten().map(|v| d[v] + diagonale);
            d[k] = droit.chain(biais).fold(d[k], f32::min);
        };
        let n = COTE;
        for k in 0..n * n {
            let (i, j) = (k % n, k / n);
            let bas = |oui: bool, v: usize| (j > 0 && oui).then(|| k - v);
            passer(k, [(i > 0).then(|| k - 1), bas(true, n)], [bas(i > 0, n + 1), bas(i + 1 < n, n - 1)]);
        }
        for k in (0..n * n).rev() {
            let (i, j) = (k % n, k / n);
            let haut = |oui: bool, v: usize| (j + 1 < n && oui).then(|| k + v);
            passer(k, [(i + 1 < n).then(|| k + 1), haut(true, n)], [haut(i + 1 < n, n + 1), haut(i > 0, n - 1)]);
        }
        Agitation(d.into_iter().map(|d| (255.0 * lisse(ABRI[0], ABRI[1], d * PAS)).round() as u8).collect())
    }

    /// Ses octets, quatre par mot, pour le shader.
    pub(crate) fn mots(&self) -> Vec<u32> {
        self.0.as_chunks::<4>().0.iter().map(|m| u32::from_le_bytes(*m)).collect()
    }

    /// Agitation au point `q`, en pas depuis le premier nœud ; 0 hors de la carte.
    fn en(&self, q: Vec2) -> f32 {
        let i = q.floor();
        if i.min_element() < 0.0 || i.max_element() >= (COTE - 1) as f32 {
            return 0.0;
        }
        let (f, k) = (q - i, i.x as usize + COTE * i.y as usize);
        let ligne = |k: usize| f32::from(self.0[k]) * (1.0 - f.x) + f32::from(self.0[k + 1]) * f.x;
        (ligne(k) * (1.0 - f.y) + ligne(k + COTE) * f.y) / 255.0
    }
}

/// Ce que la mer fait à ce qui y flotte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Flottement {
    /// De combien il monte (m).
    pub monte: f32,
    /// Son tangage et son roulis, dans le repère du rendu.
    pub penche: Quat,
}

impl Flottement {
    /// Mer plate.
    pub(crate) const PLAT: Flottement = Flottement { monte: 0.0, penche: Quat::IDENTITY };

    /// Où va le point `p`, posé pour la part `part` sur ce qui flotte autour de `milieu`, et son inclinaison.
    pub(crate) fn emporter(&self, milieu: Vec3, p: Vec3, part: f32) -> (Vec3, Quat) {
        let penche = Quat::IDENTITY.slerp(self.penche, part);
        (milieu + Vec3::Z * self.monte * part + penche * (p - milieu), penche)
    }
}

/// La mer autour de la caméra, à cette image.
#[derive(Resource, Debug, Default)]
pub(crate) struct Houle {
    /// Niveau de la mer (m), que donne la marée.
    niveau: f32,
    /// Hauteur des vagues (m) et vent (m/s), qui suivent ceux de la météo.
    hauteur: f32,
    vent: Vec2,
    /// Temps des vagues (s), ralenti par le mode épilepsie.
    temps: f64,
    ondes: Vec<Onde>,
    agitation: Agitation,
    /// Premier nœud de la carte et œil de la caméra (m, repère du rendu).
    coin: Vec2,
    oeil: Vec3,
}

/// sin x / x.
fn sinus_cardinal(x: f32) -> f32 {
    if x.abs() < 1e-2 { 1.0 - x * x / 6.0 } else { x.sin() / x }
}

/// Part de la pente d'une vague que prend une planche de demi-longueur `x` rad : 1 si elle est courte.
fn bascule(x: f32) -> f32 {
    if x.abs() < 0.1 { 1.0 - x * x / 10.0 } else { 3.0 * (x.sin() - x * x.cos()) / x.powi(3) }
}

impl Houle {
    /// Avance de `dt` s vers une mer de `vagues` m sous ce `vent` ; `epilepsie` : elle est ralentie.
    pub(crate) fn avancer(&mut self, vagues: f32, vent: Vec2, dt: f32, epilepsie: bool) {
        let k = 1.0 - (-dt / INERTIE).exp();
        self.hauteur += (vagues - self.hauteur) * k;
        self.vent += (vent + FOND - self.vent) * k;
        self.temps += f64::from(dt * if epilepsie { LENTEUR } else { 1.0 });
        self.ondes = ondes(self.hauteur, self.vent, self.temps);
    }

    /// Mer plate, tout de suite.
    pub(crate) fn calmer(&mut self) {
        self.hauteur = 0.0;
        self.ondes.clear();
    }

    /// Le niveau que donne la marée (m) ; rend s'il a changé.
    pub(crate) fn mettre_a_niveau(&mut self, niveau: f32) -> bool {
        std::mem::replace(&mut self.niveau, niveau) != niveau
    }

    /// Où sont la carte de l'agitation et l'œil, dans le repère du rendu de cette image.
    pub(crate) fn placer(&mut self, coin: Vec2, oeil: Vec3) {
        (self.coin, self.oeil) = (coin, oeil);
    }

    /// Une nouvelle carte de l'agitation.
    pub(crate) fn abriter(&mut self, agitation: Agitation) {
        self.agitation = agitation;
    }

    /// Altitude de la mer au repos, et de combien elle monte ou descend au plus autour d'elle (m) : 0 si elle est plate.
    pub(crate) fn tranche(&self) -> [f32; 2] {
        [self.niveau, if self.agitee() { self.hauteur } else { 0.0 }]
    }

    /// Altitude (m) que la mer ne dépasse nulle part. Les crêtes de seize vagues ensemble font au plus √2 fois leur hauteur
    /// significative (Cauchy-Schwarz), et leur pointe ([`CRETE`]) moins de 0,6 fois ; puis le ressac (`mer_sommets.wesl`).
    pub(crate) fn sommet(&self) -> f32 {
        let [niveau, hauteur] = self.tranche();
        niveau + 2.0 * hauteur + 0.05
    }

    /// La surface bouge-t-elle ?
    pub(crate) fn agitee(&self) -> bool {
        !self.ondes.is_empty()
    }

    /// Ce que lit `houle.wesl` : premier nœud de la carte, nombre de vagues, hauteur de la mer ; réglages de leur forme ;
    /// niveau de la mer ; puis les vagues (nombre d'onde, amplitude, phase).
    pub(crate) fn tampon(&self) -> Vec<[f32; 4]> {
        let h = self.hauteur.max(PLATE);
        let mut v = vec![
            [self.coin.x, self.coin.y, self.ondes.len() as f32, self.hauteur],
            [CRETE / h, h * h / 16.0, EFFACEE[0], EFFACEE[1]],
            [self.niveau, 0.0, 0.0, 0.0],
        ];
        v.extend(self.ondes.iter().map(|o| [o.n.x, o.n.y, o.a, o.phase]));
        v.resize(3 + ONDES, [0.0; 4]);
        v
    }

    /// Part des vagues qui se voit au point `p` (repère du rendu), à cette distance de l'œil et de la côte.
    fn part(&self, p: Vec2) -> f32 {
        let vue = 1.0 - lisse(EFFACEE[0], EFFACEE[1], self.oeil.distance(p.extend(self.niveau)));
        if vue <= 0.0 { 0.0 } else { vue * self.agitation.en((p - self.coin) / PAS) }
    }

    /// De combien la surface dessinée monte ou descend (m) au point `p` (repère du rendu) : 0 à terre.
    pub(crate) fn hauteur(&self, p: Vec2) -> f32 {
        let part = if self.agitee() { self.part(p) } else { 0.0 };
        if part <= 0.0 {
            return 0.0;
        }
        let h: f32 = self.ondes.iter().map(|o| o.a * (o.n.dot(p) - o.phase).cos()).sum();
        let pointe = CRETE / self.hauteur * (h * h - self.hauteur * self.hauteur / 16.0);
        part * (h + pointe)
    }

    /// Ce que la mer fait à une coque de cette longueur et de cette largeur (m), de milieu `p` (repère du rendu) et de ce
    /// cap (rad) : la moyenne des vagues sous elle, exacte. Un grand navire en couvre plusieurs, qui s'y annulent ; un
    /// large est trop lent à rouler pour les suivre.
    pub(crate) fn flotter(&self, p: Vec2, cap: f32, [longueur, largeur]: [f32; 2]) -> Flottement {
        let part = if self.agitee() { self.part(p) } else { 0.0 };
        if part <= 0.0 {
            return Flottement::PLAT;
        }
        let (avant, gauche) = (Vec2::from_angle(cap), Vec2::from_angle(cap).perp());
        let (mut monte, mut pente) = (0.0, Vec2::ZERO);
        for o in &self.ondes {
            let (s, c) = (o.n.dot(p) - o.phase).sin_cos();
            let (long, travers) = (o.n.dot(avant), o.n.dot(gauche));
            let (u, w) = (long * longueur / 2.0, travers * largeur / 2.0);
            monte += o.a * c * sinus_cardinal(u) * sinus_cardinal(w);
            pente -=
                o.a * s * Vec2::new(long * bascule(u) * sinus_cardinal(w), travers * sinus_cardinal(u) * bascule(w));
        }
        pente.y /= 1.0 + (largeur / LARGE).powi(2);
        let pente = (part * pente).clamp_length_max(PENTE_MAX);
        let normale = (-(avant * pente.x + gauche * pente.y)).extend(1.0).normalize();
        Flottement { monte: part * monte, penche: Quat::from_rotation_arc(Vec3::Z, normale) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une mer de `vagues` m partout, établie, l'œil au-dessus de l'origine.
    fn mer(vagues: f32) -> Houle {
        let mut h = Houle::default();
        h.avancer(vagues, Vec2::new(8.0, 3.0), 200.0, false);
        h.abriter(Agitation::new(&vec![true; COTE * COTE]));
        h.placer(Vec2::splat(-(COTE as f32) * PAS / 2.0), Vec3::new(0.0, 0.0, 50.0));
        h
    }

    /// Des points de la mer, un tous les 10 m, sur toute une tile.
    fn points() -> impl Iterator<Item = Vec2> {
        (0..10_000).map(|k| Vec2::new((k % 100) as f32 * 10.0 - 500.0, (k / 100) as f32 * 10.0 - 500.0))
    }

    #[test]
    fn la_mer_a_la_hauteur_de_la_meteo() {
        for vagues in [0.5, 2.0, 6.0] {
            let h = mer(vagues);
            assert!(h.ondes.len() <= ONDES, "{}", h.ondes.len());
            let z: Vec<f32> = points().map(|p| h.hauteur(p)).collect();
            let moyenne = z.iter().sum::<f32>() / z.len() as f32;
            let ecart = (z.iter().map(|z| (z - moyenne).powi(2)).sum::<f32>() / z.len() as f32).sqrt();
            assert!((4.0 * ecart / vagues - 1.0).abs() < 0.25, "{vagues} m : {}", 4.0 * ecart);
            assert!(moyenne.abs() < 0.1 * vagues, "{moyenne}");
            let (creux, crete) = (z.iter().copied().fold(0.0, f32::min), z.iter().copied().fold(0.0, f32::max));
            assert!(crete <= h.sommet(), "{crete} dépasse {}", h.sommet());
            assert!(crete > -creux, "des crêtes plus hautes que les creux ne sont profonds : {crete} {creux}");
        }
        assert!(!mer(0.05).agitee());
        assert_eq!(mer(0.05).hauteur(Vec2::ZERO), 0.0);
    }

    #[test]
    fn rien_ne_saute_quand_le_vent_tourne_ou_que_l_origine_change() {
        // L'énergie reste la même à tout cap du vent, et chaque vague garde sa place.
        for k in 0..360 {
            let v = ondes(2.0, Vec2::from_angle((k as f32).to_radians()) * 9.0, 100.0);
            let energie: f32 = v.iter().map(|o| o.a * o.a / 2.0).sum();
            assert!((energie - 0.25).abs() < 1e-3 && v.len() <= ONDES, "{k}° : {energie}, {}", v.len());
        }
        let mut h = mer(3.0);
        let p = Vec2::new(123.0, -45.0);
        let avant = h.hauteur(p);
        // L'origine recule de trois tiles vers l'ouest et avance d'une vers le nord.
        let saut = Vec2::new(3000.0, -1000.0);
        h.placer(h.coin + saut, h.oeil + saut.extend(0.0));
        assert!((h.hauteur(p + saut) - avant).abs() < 0.02, "{avant} {}", h.hauteur(p + saut));
    }

    #[test]
    fn la_mer_est_plate_contre_la_cote_et_loin_de_l_oeil() {
        let mut h = mer(4.0);
        // La terre à l'ouest de l'origine.
        let mer = |k: usize| (k % COTE) as f32 * PAS + h.coin.x > 0.0;
        h.abriter(Agitation::new(&(0..COTE * COTE).map(mer).collect::<Vec<_>>()));
        let force =
            |x: f32| (0..200).map(|k| h.hauteur(Vec2::new(x, k as f32 * 9.0 - 900.0)).abs()).fold(0.0, f32::max);
        assert_eq!((force(-300.0), force(0.0), force(30.0)), (0.0, 0.0, 0.0));
        assert!(force(400.0) > 1.0 && force(150.0) < force(400.0), "{} {}", force(150.0), force(400.0));
        assert_eq!(h.hauteur(Vec2::new(EFFACEE[1] + 10.0, 0.0)), 0.0);
        assert_eq!(h.flotter(Vec2::new(-50.0, 0.0), 0.0, [100.0, 15.0]), Flottement::PLAT);
        // Les mots du shader : quatre nœuds chacun, le premier dans l'octet de poids faible.
        let (mots, octets) = (h.agitation.mots(), &h.agitation.0);
        assert_eq!(mots.len() * 4, octets.len());
        assert!((0..octets.len()).all(|k| (mots[k / 4] >> (8 * (k % 4)) & 255) as u8 == octets[k]));
    }

    #[test]
    fn un_canot_danse_un_porte_avions_a_peine() {
        let h = mer(4.0);
        // Plus grand tangage, plus grand roulis (rad) et plus grande montée (m) d'une coque, où qu'elle soit.
        let bouge = |coque: [f32; 2]| {
            points().step_by(7).fold([0.0f32; 3], |[t, r, m], p| {
                let f = h.flotter(p, 0.5, coque);
                let (avant, gauche) = (Vec2::from_angle(0.5).extend(0.0), Vec2::from_angle(0.5).perp().extend(0.0));
                [t.max((f.penche * avant).z.abs()), r.max((f.penche * gauche).z.abs()), m.max(f.monte.abs())]
            })
        };
        let (canot, fregate, porte_avions) = (bouge([9.0, 3.0]), bouge([142.0, 20.0]), bouge([261.0, 64.0]));
        for k in 0..3 {
            assert!(canot[k] > fregate[k] && fregate[k] > porte_avions[k], "{canot:?} {fregate:?} {porte_avions:?}");
        }
        assert!(canot[0] > 0.08 && porte_avions[0] < 0.02 && porte_avions[1] < 0.01, "{canot:?} {porte_avions:?}");
        // Un canot suit la surface sous lui.
        for p in points().step_by(97) {
            let (f, z) = (h.flotter(p, 1.0, [4.0, 2.0]), h.hauteur(p));
            assert!((f.monte - z).abs() < 1.2, "{} {z}", f.monte);
        }
    }

    #[test]
    fn ce_qui_est_sur_le_pont_suit_le_navire() {
        let f = Flottement { monte: 1.0, penche: Quat::from_rotation_y(-0.1) };
        let (milieu, avion) = (Vec3::new(10.0, 0.0, -3.0), Vec3::new(60.0, 0.0, 12.0));
        let (p, penche) = f.emporter(milieu, avion, 1.0);
        assert!(p.z > avion.z + 5.0 && penche.angle_between(f.penche) < 1e-3, "la proue se lève : {p}");
        assert!(((p - milieu - Vec3::Z).length() - (avion - milieu).length()).abs() < 1e-3);
        let (p, penche) = f.emporter(milieu, avion, 0.0);
        assert!(p.distance(avion) < 1e-4 && penche.angle_between(Quat::IDENTITY) < 1e-3, "il a décollé : {p}");
    }

    /// Les petites vagues du shader vont à la vitesse de celles d'ici : il écrit la pesanteur en toutes lettres.
    #[test]
    fn le_shader_de_l_eau_a_la_meme_pesanteur() {
        assert!(include_str!("shaders/eau.wesl").contains(&format!("sqrt({PESANTEUR} * l)")));
    }

    #[test]
    fn le_mode_epilepsie_ralentit_les_vagues() {
        let ecoule = |epilepsie| {
            let mut h = Houle::default();
            h.avancer(2.0, Vec2::X, 10.0, epilepsie);
            h.temps
        };
        assert!((ecoule(true) / ecoule(false) - f64::from(LENTEUR)).abs() < 1e-6);
    }
}
