//! Fumée des grands incendies et pyrocumulus (C-07, E-01), en volume, dans le moteur des nuages ([`crate::volumes`]).
//!
//! De près, la fumée reste celle des planches animées ([`crate::feux`]) ; au-delà d'un kilomètre et demi, un incendie
//! d'un hectare et plus a sa colonne, qui monte, penche sous le vent et traîne derrière lui. Plus il est grand, plus
//! elle monte ; au-dessus de la hauteur où l'air se condense (d'après l'humidité), sa tête blanchit et bouillonne :
//! c'est le pyrocumulus.
//!
//! Le client ne simule pas la fumée, il la retrouve : le shader remonte le vent depuis chaque point jusqu'à la **carte
//! des feux**, refaite ici chaque seconde depuis ce qui brûle ([`crate::fumee`]). Elle dit, par maille de
//! 250 m, la part en feu et la hauteur que la fumée a eu le temps d'atteindre : une colonne monte avec son feu et se
//! dissipe après lui ; celle d'un incendie déjà ancien quand on y arrive est entière tout de suite. La même colonne fait
//! de l'ombre au sol, de près comme de loin.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;

use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use beta1_common::geodesie::geo_de;
use beta1_common::protocol::{CASES_TILE, RAYON_FEUX};
use beta1_common::tempete::{Comptes, MAILLES};

use crate::app::{GlobeRes, VueRes};
use crate::fumee::Foyers;
use crate::nombres::lisse;
use crate::options::Graphismes;
use crate::relief::{VISIBLE, part_de_carte};
use crate::state::StateRes;
use crate::terrain::Terrain;
use crate::volumes::{FeuxVolumes, Volumes, demi_flottant};
use crate::vue::Vue;

/// Côté de la carte des feux (mailles, puis tiles) : elle déborde de la portée des feux reçus.
const COTE: usize = crate::volumes::FEUX as usize;
const TILES: i32 = (COTE / MAILLES) as i32;
/// Côté d'une maille (m), et ses cases.
const MAILLE: f32 = TILE_SIZE / MAILLES as f32;
const CASES: f32 = CASES_TILE as f32 / (MAILLES * MAILLES) as f32;
/// Temps entre deux cartes (s).
const PERIODE: f32 = 1.0;
/// Part en feu alentour sous laquelle il n'y a pas de colonne : un feu ramassé d'un tiers d'hectare.
const SEUIL: f32 = 0.008;
/// Cases brûlées d'une tile qui disent un incendie déjà ancien : le cinquième d'un hectare.
const ANCIEN: u32 = 500;
/// Vitesse de la fumée qui monte, et qui retombe faute de feu (m/s).
const MONTEE: f32 = 12.0;
const DESCENTE: f32 = 6.0;
/// Temps que la fumée met à suivre un feu qui prend, puis qui s'éteint (s).
const PRISE: f32 = 30.0;
const DISSIPATION: f32 = 120.0;
/// Hauteur de la colonne d'un feu qui couvre tout, alentour (m) ; exposant de la part en feu.
const HAUTEUR: f32 = 4500.0;
const EXPOSANT: f32 = 0.45;
/// Ce que la condensation ajoute à ce qui dépasse sa hauteur : la vapeur qui se condense chauffe l'air.
const CONDENSATION: f32 = 0.5;
/// Longueur de la traîne (m), par un vent de [`VENT_TRAINE`] m/s et plus.
const TRAINE: f32 = 2750.0;
const VENT_TRAINE: f32 = 8.0;
/// Temps que la fumée met à suivre un vent qui tourne (s).
const SUIVI: f32 = 20.0;
/// Part de la lumière du sol que retire l'ombre d'une fumée épaisse, par ciel clair.
const OMBRE: f32 = 0.55;
/// Le bruit de la fumée se répète à cette distance (m) : multiple de ses périodes dans `volumes.wesl` (3 000, 2 000,
/// 1 500, 1 000 et 250 m).
const REPETITION: i64 = 6000;

/// La fumée au-dessus d'une maille.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Fumee {
    /// Part de la maille en feu (0 à 1), qui suit le feu avec retard.
    part: f32,
    /// La même, alentour (≈ 500 m) : les colonnes voisines se fondent en montant.
    autour: f32,
    /// Hauteur atteinte au-dessus du sol (m).
    haut: f32,
}

/// D'où montent les fumées et jusqu'où.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Etendue {
    centre: Pos,
    /// Du centre à la maille la plus loin (m).
    rayon: f32,
    /// Hauteur de la plus haute au-dessus du sol (m).
    haut: f32,
    /// Altitudes du sol le plus bas et le plus haut (m).
    sols: [f32; 2],
}

/// Fumées des incendies autour de la vue.
#[derive(Resource, Debug)]
pub(crate) struct Panaches {
    /// Tile du coin sud-ouest de la carte.
    coin: TileId,
    /// Mailles de la carte, par lignes, du sud au nord.
    mailles: Vec<Fumee>,
    /// Tiles dont le feu est déjà connu.
    connues: BTreeSet<TileId>,
    etendue: Option<Etendue>,
    /// Hauteur au-dessus du sol où l'air se condense (m).
    base: f32,
    /// Vent qui penche les colonnes (m/s, repère du rendu), et chemin de leurs volutes (m, à [`REPETITION`] près).
    vent: Vec2,
    defile: Vec3,
    /// Part de la lumière du sol que retire leur ombre, le jour (0 à 1).
    ombre: f32,
    /// Temps depuis la dernière carte (s).
    depuis: f32,
}

impl Default for Panaches {
    fn default() -> Self {
        Panaches {
            coin: TileId { ix: 0, iy: 0 },
            mailles: vec![Fumee::default(); COTE * COTE],
            connues: BTreeSet::new(),
            etendue: None,
            base: 0.0,
            vent: Vec2::ZERO,
            defile: Vec3::ZERO,
            ombre: 0.0,
            depuis: PERIODE,
        }
    }
}

/// Hauteur (m) de la colonne d'un feu qui couvre cette part des alentours, quand l'air se condense à `base` m.
fn hauteur(autour: f32, base: f32) -> f32 {
    let h = HAUTEUR * autour.clamp(0.0, 1.0).powf(EXPOSANT);
    h + CONDENSATION * (h - base).max(0.0)
}

/// Hauteur (m) où se condense l'air du sol soulevé, à cette humidité (%) : environ 125 m par degré d'écart au point de
/// rosée, lui-même d'un degré par 5 % qui manquent.
fn condensation(humidite: u8) -> f32 {
    (25.0 * (100.0 - f32::from(humidite.min(100)))).max(400.0)
}

/// Ce que l'ombre d'une fumée retire de la lumière du sol, de jour, sous cette nébulosité (%) et vue de `distance` m :
/// un ciel bouché n'a presque plus d'ombres, la carte jamais (C-02).
fn ombre(nuages: u8, distance: f32) -> f32 {
    let couvert = f32::from(nuages.min(100)) / 100.0;
    OMBRE * (1.0 - 0.8 * couvert * couvert) * (1.0 - part_de_carte(distance))
}

/// Moyenne de chaque maille et de ses voisines à deux rangs, les plus proches pesant le plus.
fn floutees(v: &[f32]) -> Vec<f32> {
    const POIDS: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
    let passe = |v: &[f32], dx: usize, dy: usize| -> Vec<f32> {
        let voisine = |i: usize, j: usize, k: usize| {
            let (x, y) = ((i + k * dx).checked_sub(2 * dx)?, (j + k * dy).checked_sub(2 * dy)?);
            (x < COTE && y < COTE).then(|| v[y * COTE + x] * POIDS[k])
        };
        (0..COTE * COTE).map(|c| (0..5).filter_map(|k| voisine(c % COTE, c / COTE, k)).sum()).collect()
    };
    passe(&passe(v, 1, 0), 0, 1)
}

impl Panaches {
    /// Des colonnes à dessiner ? La fumée des planches s'efface alors au loin.
    pub fn actifs(&self) -> bool {
        self.etendue.is_some()
    }

    /// Maille de la carte de la maille `k` de la tile `t`, si elle y est.
    fn maille(&self, t: TileId, k: usize) -> Option<usize> {
        let (x, y) = (t.ix - self.coin.ix, t.iy - self.coin.iy);
        let dedans = (0..TILES).contains(&x) && (0..TILES).contains(&y);
        dedans.then(|| (y as usize * MAILLES + k / MAILLES) * COTE + x as usize * MAILLES + k % MAILLES)
    }

    /// Pose la carte autour de la tile `centre`, sans perdre les fumées qui y restent.
    fn recentrer(&mut self, centre: TileId) {
        let coin = TileId { ix: centre.ix - TILES / 2, iy: centre.iy - TILES / 2 };
        if coin == self.coin {
            return;
        }
        let ancien = std::mem::replace(&mut self.coin, coin);
        let mailles = std::mem::replace(&mut self.mailles, vec![Fumee::default(); COTE * COTE]);
        for (c, f) in mailles.into_iter().enumerate().filter(|(_, f)| *f != Fumee::default()) {
            let (i, j) = (c % COTE, c / COTE);
            let t = TileId { ix: ancien.ix + (i / MAILLES) as i32, iy: ancien.iy + (j / MAILLES) as i32 };
            if let Some(ici) = self.maille(t, j % MAILLES * MAILLES + i % MAILLES) {
                self.mailles[ici] = f;
            }
        }
    }

    /// Fait vivre les fumées pendant `dt` s : `feux`, les cases en feu de chaque tile et si son incendie est ancien.
    fn avancer(&mut self, feux: &BTreeMap<TileId, (Comptes, bool)>, dt: f32) {
        let (mut voulues, mut entieres) = (vec![0.0f32; COTE * COTE], vec![0.0f32; COTE * COTE]);
        // On arrive sur un incendie ancien : tout ce qui y brûle a sa colonne, sans marche d'une tile à l'autre.
        let arrivee = self.connues.is_empty() && feux.values().any(|(_, ancien)| *ancien);
        for (t, (cases, ancien)) in feux {
            let decouvert = (*ancien || arrivee) && !self.connues.contains(t);
            for (k, n) in cases.iter().enumerate().filter(|(_, n)| **n > 0) {
                if let Some(c) = self.maille(*t, k) {
                    voulues[c] = (*n as f32 / CASES).min(1.0);
                    entieres[c] = if decouvert { 1.0 } else { 0.0 };
                }
            }
        }
        self.connues = feux.keys().copied().collect();
        for ((f, voulue), entiere) in self.mailles.iter_mut().zip(&voulues).zip(&entieres) {
            let retard = if *voulue > f.part { PRISE } else { DISSIPATION };
            let k = if *entiere > 0.0 { 1.0 } else { 1.0 - (-dt / retard).exp() };
            f.part += (voulue - f.part) * k;
            if *voulue <= 0.0 && f.part < SEUIL / 4.0 {
                f.part = 0.0;
            }
        }
        let autour = floutees(&self.mailles.iter().map(|f| f.part).collect::<Vec<_>>());
        for ((f, autour), entiere) in self.mailles.iter_mut().zip(autour).zip(floutees(&entieres)) {
            f.autour = if autour > SEUIL { autour } else { 0.0 };
            let voulu = hauteur(f.autour, self.base);
            let ecart = voulu - f.haut;
            f.haut = if entiere > 0.0 { voulu } else { f.haut + ecart.clamp(-DESCENTE * dt, MONTEE * dt) };
        }
    }

    /// Centre de la maille `c` de la carte.
    fn centre(&self, c: usize) -> Pos {
        let m = |k: usize| (k as f32 + 0.5) * MAILLE - TILE_SIZE / 2.0;
        Pos { tile: self.coin, local: [m(c % COTE), m(c / COTE)] }.normalized()
    }

    /// La carte en image pour le shader (part en feu, part alentour, hauteur atteinte, altitude du sol, en
    /// demi-flottants), autour de `vue` ; note jusqu'où vont les fumées. Au bord des feux reçus, elles s'estompent.
    fn image(&mut self, vue: Pos, sol: impl Fn(Pos) -> Option<f32>) -> Vec<u8> {
        let centres: Vec<Pos> = (0..COTE * COTE).map(|c| self.centre(c)).collect();
        let altitudes: Vec<Option<f32>> = centres.iter().map(|p| sol(*p)).collect();
        let connues = || altitudes.iter().flatten();
        let moyenne = connues().sum::<f32>() / connues().count().max(1) as f32;
        let bord = |p: Pos| 1.0 - lisse(0.75 * RAYON_FEUX, RAYON_FEUX, vue.distance(p));
        let mut fument: Vec<(Pos, f32, f32)> = Vec::new();
        let mut octets = Vec::with_capacity(COTE * COTE * 8);
        for ((f, p), alt) in self.mailles.iter().zip(&centres).zip(&altitudes) {
            let (b, alt) = (if f.autour > 0.0 { bord(*p) } else { 0.0 }, alt.unwrap_or(moyenne));
            if f.autour * b > SEUIL {
                fument.push((*p, f.haut, alt));
            }
            for x in [f.part * b, f.autour * b, f.haut, alt] {
                octets.extend_from_slice(&demi_flottant(x).to_le_bytes());
            }
        }
        self.etendue = fument.first().map(|(premiere, ..)| {
            let n = fument.len() as f32;
            let ecarts = fument.iter().map(|(p, ..)| Vec2::from(premiere.vector_to(*p)));
            let centre = premiere.offset((ecarts.sum::<Vec2>() / n).into());
            let borne = |f: fn(f32, f32) -> f32, x: fn(&(Pos, f32, f32)) -> f32| fument.iter().map(x).reduce(f);
            Etendue {
                centre,
                rayon: fument.iter().map(|(p, ..)| centre.distance(*p)).fold(0.0, f32::max),
                haut: borne(f32::max, |x| x.1).unwrap_or(0.0),
                sols: [borne(f32::min, |x| x.2).unwrap_or(0.0), borne(f32::max, |x| x.2).unwrap_or(0.0)],
            }
        });
        octets
    }

    /// Fait tourner les colonnes vers le vent `voulu` (m/s, repère du rendu) et monter leurs volutes.
    fn pousser(&mut self, voulu: Vec2, dt: f32) {
        let k = if self.etendue.is_some() { 1.0 - (-dt / SUIVI).exp() } else { 1.0 };
        self.vent += (voulu - self.vent) * k;
        self.defile += self.vent.extend(MONTEE / 2.0) * dt;
        self.defile = self.defile.map(|x| x.rem_euclid(REPETITION as f32));
    }

    /// Pose les fumées dans les réglages `u` du moteur volumétrique, pour la vue `v`. Une explosion nucléaire a sa
    /// propre carte des feux, plus large, et sa propre fumée ([`crate::nucleaire`]) : jamais les deux.
    pub fn poser(&self, u: &mut Volumes, v: &Vue) {
        let Some(e) = self.etendue.filter(|_| u.relief.y < 0.5) else { return };
        let monde = |p: Pos| Vec2::from(v.monde(p));
        let demi = COTE as f32 * MAILLE / 2.0;
        let coin = monde(Pos { tile: self.coin, local: [-TILE_SIZE / 2.0; 2] });
        let force = self.vent.length();
        let traine = (TRAINE * (force / VENT_TRAINE).min(1.0)).max(1.0);
        u.feux = (coin + demi).extend(demi).extend(traine);
        // Le cylindre où tout tient : les colonnes penchées, leur traîne et leurs volutes.
        let chemin = self.vent * e.haut / MONTEE + self.vent.normalize_or_zero() * traine;
        let rayon = e.rayon + chemin.length() / 2.0 + MAILLE + 200.0 + 0.2 * e.haut;
        let sommet = e.sols[1] + 1.15 * e.haut + 100.0;
        u.panache = (monde(e.centre) + chemin / 2.0).extend(rayon).extend(sommet);
        let origine = Vec2::from(v.origine_modulo(REPETITION)).extend(0.0);
        u.volutes = (origine - self.defile).map(|x| x.rem_euclid(REPETITION as f32)).extend(self.base);
        u.vent_feux = self.vent.extend(MONTEE).extend(e.sols[0]);
        u.defile.z = self.ombre * u.soleil.w;
    }
}

/// Suit les feux reçus autour de la vue, le vent et l'humidité ; refait la carte chaque seconde.
pub(crate) fn suivre(
    (etat, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    graphismes: Option<Res<Graphismes>>,
    (temps, foyers): (Res<Time>, Res<Foyers>),
    fenetres: Query<&Window>,
    carte: Option<Res<FeuxVolumes>>,
    mut images: ResMut<Assets<Image>>,
    mut panaches: ResMut<Panaches>,
) {
    let (Some(v), Some(carte)) = (&vue.0, carte) else { return };
    let s = &etat.0;
    let voulues = graphismes.as_deref().copied().unwrap_or_default().fumees;
    let distance = v.distance(fenetres.single().map_or(720.0, |f| f.height()));
    let lieu = geo_de(v.centre).filter(|_| voulues && !globe.actif() && distance <= VISIBLE);
    let brule = panaches.actifs() || !foyers.comptes.is_empty();
    let Some(g) = lieu.filter(|_| brule) else {
        if panaches.actifs() {
            *panaches = Panaches::default();
        }
        return;
    };
    panaches.ombre = ombre(s.meteo.nuages, distance);
    let dt = temps.delta_secs();
    let (est, nord) = crate::ciel::repere(v.centre.tile.zone(), g);
    let [e, n] = s.meteo.vent_a(panaches.etendue.map_or(1000.0, |e| e.haut / 2.0));
    panaches.pousser(Vec2::from(est) * e + Vec2::from(nord) * n, dt);
    panaches.depuis += dt;
    if panaches.depuis < PERIODE {
        return;
    }
    let ecoule = std::mem::take(&mut panaches.depuis).min(10.0 * PERIODE);
    let ancien = |t: &TileId| s.feux.get(t).is_some_and(|f| f.brulees.len() > ANCIEN);
    let feux: BTreeMap<_, _> = foyers.comptes.iter().map(|(t, n)| (*t, (*n, ancien(t)))).collect();
    if feux.is_empty() && !panaches.actifs() {
        return;
    }
    panaches.base = condensation(s.meteo.humidite);
    panaches.recentrer(v.centre.tile);
    panaches.avancer(&feux, ecoule);
    let octets = panaches.image(v.centre, |p| terrain.altitude(p));
    if panaches.actifs()
        && let Some(mut image) = images.get_mut(&carte.0)
    {
        image.data = Some(octets);
    }
}

/// Suit les fumées des incendies, que [`crate::nucleaire`] pose avec les nuages dans le moteur volumétrique.
pub struct PanachesPlugin;

impl Plugin for PanachesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Panaches>()
            .add_systems(Update, suivre.in_set(crate::etapes::EtapeImage::Scene).after(crate::fumee::suivre));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: TileId = TileId { ix: 152, iy: 6839 };

    /// Des fumées autour de `T`, dont chaque maille de la tile brûle pour `part`.
    fn incendie(part: f32, ancien: bool) -> (Panaches, BTreeMap<TileId, (Comptes, bool)>) {
        let mut p = Panaches { base: 2000.0, ..Panaches::default() };
        p.recentrer(T);
        (p, BTreeMap::from([(T, ([(part * CASES) as u32; MAILLES * MAILLES], ancien))]))
    }

    /// Hauteur au milieu de la tile `T`.
    fn milieu(p: &Panaches) -> Fumee {
        p.mailles[p.maille(T, MAILLES + 1).unwrap()]
    }

    #[test]
    fn un_grand_feu_monte_plus_haut_et_l_air_humide_le_condense() {
        // Un hectare ramassé : le sixième de sa maille, qui pèse un septième des alentours.
        assert!((400.0..900.0).contains(&hauteur(0.16 / 7.0, f32::MAX)));
        assert!((1500.0..2600.0).contains(&hauteur(0.2, f32::MAX)), "une dizaine d'hectares");
        assert_eq!(hauteur(1.0, f32::MAX), HAUTEUR);
        // Au-dessus de la condensation, la tête pousse encore.
        assert_eq!(hauteur(1.0, 2500.0), HAUTEUR + 1000.0);
        assert_eq!((condensation(40), condensation(80), condensation(100)), (1500.0, 500.0, 400.0));
    }

    #[test]
    fn la_colonne_monte_avec_son_feu_et_se_dissipe_apres_lui() {
        let (mut p, feux) = incendie(0.4, false);
        p.avancer(&feux, 1.0);
        assert!(milieu(&p).haut <= MONTEE && milieu(&p).part < 0.05, "{:?}", milieu(&p));
        for _ in 0..300 {
            p.avancer(&feux, 1.0);
        }
        let plein = milieu(&p);
        assert!((plein.haut - hauteur(plein.autour, 2000.0)).abs() < 1.0 && plein.haut > 2000.0, "{plein:?}");
        // Éteint, il fume encore ; vingt minutes après, plus rien.
        p.avancer(&BTreeMap::new(), 1.0);
        assert!(milieu(&p).part > 0.3);
        for _ in 0..1200 {
            p.avancer(&BTreeMap::new(), 1.0);
        }
        assert_eq!(milieu(&p), Fumee::default());
    }

    #[test]
    fn un_incendie_ancien_a_sa_colonne_entiere_des_qu_on_arrive() {
        let (mut p, feux) = incendie(0.4, true);
        p.avancer(&feux, 1.0);
        let f = milieu(&p);
        assert!(f.part == 0.4 && f.haut == hauteur(f.autour, 2000.0), "{f:?}");
    }

    #[test]
    fn un_petit_feu_n_a_pas_de_colonne() {
        let mut p = Panaches::default();
        p.recentrer(T);
        let mut cases = [0; MAILLES * MAILLES];
        // Le quart d'un hectare.
        cases[5] = 625;
        p.avancer(&BTreeMap::from([(T, (cases, true))]), 1.0);
        p.image(Pos { tile: T, local: [0.0; 2] }, |_| Some(10.0));
        assert!(!p.actifs());
    }

    #[test]
    fn la_carte_suit_la_vue_sans_perdre_les_fumees() {
        let (mut p, feux) = incendie(0.4, true);
        p.avancer(&feux, 1.0);
        let avant = milieu(&p);
        let voisine = TileId { ix: T.ix + 3, iy: T.iy - 2 };
        p.recentrer(voisine);
        assert_eq!(milieu(&p), avant);
        assert!(p.connues.contains(&T));
        // Hors de la carte, oubliées.
        p.recentrer(TileId { ix: T.ix + 40, ..T });
        assert!(p.maille(T, 0).is_none() && p.mailles.iter().all(|f| *f == Fumee::default()));
    }

    #[test]
    fn tout_tient_dans_le_cylindre_et_jamais_avec_le_champignon() {
        let (mut p, feux) = incendie(0.4, true);
        p.avancer(&feux, 1.0);
        p.pousser(Vec2::new(10.0, 0.0), 1.0);
        let vue = Pos { tile: T, local: [200.0, 0.0] };
        let octets = p.image(vue, |q| Some(if q.tile == T { 50.0 } else { 10.0 }));
        assert_eq!(octets.len(), COTE * COTE * 8);
        let mut u = Volumes::default();
        p.poser(&mut u, &Vue::new(vue));
        let e = p.etendue.unwrap();
        assert!(e.centre.distance(Pos { tile: T, local: [0.0; 2] }) < 1.0 && e.sols == [10.0, 50.0], "{e:?}");
        assert_eq!((u.feux.z, u.feux.w, u.vent_feux.z), (8000.0, TRAINE, MONTEE));
        // La carte est calée sur les tiles : la tile de la vue est juste au nord-est de son milieu.
        assert_eq!(u.feux.xy(), Vec2::from(Vue::new(vue).monde(Pos { tile: T, local: [-500.0; 2] })));
        // Le bout de la traîne, sous le vent, et le côté au vent sont dedans.
        let ou = Vec2::from(Vue::new(vue).monde(e.centre));
        for x in [-e.rayon, 10.0 * e.haut / MONTEE + TRAINE] {
            assert!(u.panache.xy().distance(ou + Vec2::new(x, 0.0)) < u.panache.z, "{x} : {:?}", u.panache);
        }
        assert!(u.panache.w > 50.0 + e.haut);
        let mut u = Volumes { relief: Vec4::new(16_000.0, 1.0, 0.0, 0.0), ..Volumes::default() };
        p.poser(&mut u, &Vue::new(vue));
        assert_eq!(u.feux, Vec4::ZERO);
    }

    #[test]
    fn la_fumee_fait_de_l_ombre_le_jour_mais_pas_sur_la_carte() {
        assert_eq!((ombre(0, 500.0), ombre(0, VISIBLE)), (OMBRE, 0.0));
        assert!(ombre(100, 500.0) < 0.3 * OMBRE);
        let (mut p, feux) = incendie(0.4, true);
        p.ombre = ombre(0, 500.0);
        let vue = Pos { tile: T, local: [0.0; 2] };
        let posee = |p: &Panaches, jour: f32| {
            let mut u = Volumes { soleil: Vec4::new(0.0, 0.0, 1.0, jour), ..Volumes::default() };
            p.poser(&mut u, &Vue::new(vue));
            u.defile.z
        };
        assert_eq!(posee(&p, 1.0), 0.0, "sans fumée");
        p.avancer(&feux, 1.0);
        p.image(vue, |_| Some(0.0));
        assert_eq!(posee(&p, 1.0), OMBRE);
        assert!(posee(&p, 0.02) < 0.02, "la nuit");
    }

    #[test]
    fn les_volutes_tiennent_au_sol_quand_l_origine_se_recale() {
        let (mut p, feux) = incendie(0.4, true);
        p.avancer(&feux, 1.0);
        let ici = Pos { tile: T, local: [120.0, -30.0] };
        p.image(ici, |_| Some(0.0));
        let bruit = |origine: TileId| {
            let mut v = Vue::new(ici);
            v.origine = origine;
            let mut u = Volumes::default();
            p.poser(&mut u, &v);
            (Vec2::from(v.monde(ici)) + u.volutes.xy()).map(|x| x.rem_euclid(REPETITION as f32))
        };
        assert!(bruit(T).distance(bruit(TileId { ix: 147, iy: 6845 })) < 0.05);
        assert!([2000, 1500, 1000, 250].iter().all(|p| REPETITION % p == 0));
    }
}
