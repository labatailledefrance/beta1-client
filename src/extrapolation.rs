//! Unités et aéronefs interpolés entre deux états du serveur.
//!
//! Le serveur envoie les unités à 10 Hz ; le ping et la gigue espacent les
//! réceptions. Comme le tampon d'un lecteur vidéo, on affiche le monde avec
//! [`RETARD`] de retard sur l'horloge du serveur ([`HorlogeServeur`]) : il y a
//! presque toujours deux états reçus de part et d'autre de l'instant affiché,
//! entre lesquels la position, le cap et la hauteur sont interpolés. Le
//! mouvement est lisse, virages compris, et rien n'est deviné. Si un état
//! tarde, on prolonge le dernier mouvement ([`ESTIME_MAX`] au plus) ; un écart
//! trop grand entre deux états (déploiement, débarquement) est un saut.
//!
//! Ce qui vole a de plus un cap et une allure sans marches ([`Suiveur`]) : le cap reçu, au 256e de tour, le ferait virer
//! par saccades.

use std::collections::{BTreeMap, VecDeque};

use beta1_common::geo::{Pos, cap_radians};
use beta1_common::protocol::{AeronefVue, MunitionVue, NavireVue, PlateformeVue, TICKS_PER_SECOND, TrainVue, UniteVue};

use crate::vol::Suiveur;

/// Retard de l'affichage sur l'horloge du serveur (s) : un état et demi.
pub const RETARD: f32 = 0.15;
/// Prolongement au plus du dernier mouvement quand un état tarde (s).
pub const ESTIME_MAX: f32 = 0.25;
/// Pesanteur (m/s²), pour tout ce que le client fait bouger ; `eau.wesl` l'écrit en toutes lettres.
pub const PESANTEUR: f32 = 9.81;
/// Vitesse au-delà de laquelle l'écart n'est pas un déplacement (téléportation, déploiement) (m/s).
pub const VITESSE_MAX: f32 = 30.0;
/// Vitesse au-delà de laquelle l'écart d'un aéronef n'est pas un vol (m/s) :
/// au-dessus d'un avion de combat (Rafale : 250 m/s en croisière, Mach 1,8 au plus).
pub const VITESSE_MAX_AERONEF: f32 = 700.0;
/// Vitesse au-delà de laquelle l'écart d'un attelage n'est pas une marche sur la voie (m/s) : au-dessus d'un train
/// à grande vitesse.
pub const VITESSE_MAX_TRAIN: f32 = 100.0;
/// États gardés par unité.
const GARDES: usize = 4;
/// Au-dessus de cette vitesse (m/s), ce qui vole va où il regarde : sa route, plus fine que son cap reçu, le donne, si elle
/// n'en est pas à plus de cela (rad).
const DANS_L_AXE: (f32, f32) = (15.0, 0.035);
/// Vivacité du cap et de l'allure dessinés de ce qui vole (rad/s).
const VIVACITE_CAP: f32 = 6.0;
const VIVACITE_ALLURE: f32 = 3.0;

/// Horloge du serveur vue du client : décalage entre l'heure locale et celle des
/// ticks. Comme NTP, on retient le plus petit décalage observé (le paquet le moins
/// retardé) et on le laisse remonter lentement (dérive des horloges, route plus
/// longue) : la gigue du réseau ne fait pas bouger l'instant affiché.
///
/// En `f64` : la partie dure des mois, et en `f32` une date n'est plus juste qu'au dixième de seconde en deux semaines.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HorlogeServeur {
    decalage: Option<f64>,
}

/// Remontée du décalage vers une réception plus tardive, par état reçu.
const REMONTEE: f64 = 0.02;

impl HorlogeServeur {
    /// Un état du `tick` reçu à l'heure locale `local` (s).
    pub fn recevoir(&mut self, local: f32, tick: u64) {
        let d = f64::from(local) - secondes(tick);
        self.decalage = Some(match self.decalage {
            Some(x) if d >= x => x + (d - x) * REMONTEE,
            _ => d,
        });
    }

    /// Heure du serveur (s, celle des ticks) à l'heure locale `local`.
    pub fn maintenant(&self, local: f32) -> Option<f64> {
        self.decalage.map(|x| f64::from(local) - x)
    }

    /// Âge (s) de l'état du `tick` à l'heure locale `local`.
    pub fn age(&self, local: f32, tick: u64) -> f32 {
        self.maintenant(local).map_or(0.0, |m| (m - secondes(tick)) as f32)
    }
}

/// Heure du serveur (s) à ce tick.
pub fn secondes(tick: u64) -> f64 {
    tick as f64 / TICKS_PER_SECOND as f64
}

/// Un état reçu : instant (s du serveur), position, cap (rad), hauteur (m).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Etat {
    t: f64,
    pos: Pos,
    cap: f32,
    hauteur: f32,
}

/// Mouvement récent d'une unité, tiré des états gardés (le premier et le
/// dernier) : plus stable que la dérivée de l'affichage, que le cap arrondi
/// au 256e de tour ferait trembler.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Mouvement {
    /// Vitesse horizontale (m/s).
    pub vitesse: f32,
    /// Vitesse verticale (m/s, positive en montée).
    pub vz: f32,
    /// Taux de virage (rad/s, positif vers la gauche).
    pub virage: f32,
    /// Accélération dans l'axe (m/s², négative quand il freine) de ce qui vole ; 0 pour le reste.
    pub pousse: f32,
}

/// Ce qui est affiché d'une unité.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Affiche {
    pos: Pos,
    cap: f32,
    hauteur: f32,
}

/// Où en était chaque unité à la dernière image : pour les essais (`LBDF_MESURE`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bilan {
    /// Entre deux états reçus : le cas normal.
    pub interpolees: u32,
    /// Au-delà du dernier état, mouvement prolongé.
    pub prolongees: u32,
    /// Au-delà du prolongement permis : immobiles en attendant un état.
    pub figees: u32,
}

/// Le cap et la vitesse dessinés de ce qui vole.
#[derive(Debug, Clone, Copy)]
struct Souple {
    cap: Suiveur,
    vitesse: Suiveur,
}

/// Un attelage d'un train : le numéro du train, son rang depuis la tête.
pub type Attelage = (u32, u8);

/// Unités suivies, par numéro ; ou les attelages des trains.
#[derive(Debug)]
pub struct Extrapolation<K = u32> {
    etats: BTreeMap<K, VecDeque<Etat>>,
    affiches: BTreeMap<K, Affiche>,
    tick: Option<u64>,
    vitesse_max: f32,
    /// Cap (rad) et vitesse (m/s) de ce qui vole, suivis d'une image à l'autre ; rien pour le reste.
    souples: Option<BTreeMap<K, Souple>>,
    /// Heure affichée à la dernière image (s du serveur).
    affichee: f64,
    bilan: Bilan,
}

/// Pour les unités au sol.
impl<K> Default for Extrapolation<K> {
    fn default() -> Self {
        Extrapolation {
            etats: BTreeMap::new(),
            affiches: BTreeMap::new(),
            tick: None,
            vitesse_max: VITESSE_MAX,
            souples: None,
            affichee: 0.0,
            bilan: Bilan::default(),
        }
    }
}

/// De l'angle `a` à l'angle `b`, par le plus court chemin.
fn ecart_d_angle(a: f32, b: f32) -> f32 {
    (b - a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// Interpolation d'angle par le plus court chemin.
fn entre_angles(a: f32, b: f32, k: f32) -> f32 {
    a + ecart_d_angle(a, b) * k
}

/// Cap de ce qui vole de `avant` à `ici`, en `dt` s, son cap reçu étant `cap` : sa route si elle est dans l'axe.
fn cap_de_la_route(avant: Pos, ici: Pos, dt: f32, cap: f32) -> f32 {
    let v = avant.vector_to(ici);
    let (vite, axe) = DANS_L_AXE;
    let ecart = ecart_d_angle(cap, v[1].atan2(v[0]));
    if v[0].hypot(v[1]) > vite * dt && ecart.abs() < axe { cap + ecart } else { cap }
}

/// Mouvement moyen sur les états gardés.
fn moyen(file: &VecDeque<Etat>) -> Option<Mouvement> {
    let (a, b) = (file.front()?, file.back()?);
    let dt = (b.t - a.t) as f32;
    if dt <= 0.0 {
        return Some(Mouvement::default());
    }
    let v = a.pos.vector_to(b.pos);
    Some(Mouvement {
        vitesse: v[0].hypot(v[1]) / dt,
        vz: (b.hauteur - a.hauteur) / dt,
        virage: ecart_d_angle(a.cap, b.cap) / dt,
        pousse: 0.0,
    })
}

impl Extrapolation {
    /// Pour les aéronefs : plus vite, et sans marches dans leur cap.
    pub fn aeronefs() -> Extrapolation {
        Extrapolation { vitesse_max: VITESSE_MAX_AERONEF, souples: Some(BTreeMap::new()), ..Default::default() }
    }

    /// Nouvel état des unités au `tick` ; les absentes sont oubliées.
    pub fn recevoir(&mut self, tick: u64, unites: &[UniteVue]) {
        self.recevoir_etats(tick, unites.iter().map(|u| (u.numero, u.pos, cap_radians(u.cap), 0.0)));
    }

    /// Nouvel état des unités et des navires au `tick` (numéros d'une même suite).
    pub fn recevoir_avec_navires(&mut self, tick: u64, unites: &[UniteVue], navires: &[NavireVue]) {
        let u = unites.iter().map(|u| (u.numero, u.pos, cap_radians(u.cap), 0.0));
        let n = navires.iter().map(|n| (n.numero, n.pos, cap_radians(n.cap), 0.0));
        self.recevoir_etats(tick, u.chain(n));
    }

    /// Nouvel état des aéronefs au `tick`, hauteur comprise.
    pub fn recevoir_aeronefs(&mut self, tick: u64, aeronefs: &[AeronefVue]) {
        self.recevoir_vols(tick, aeronefs, &[], &[]);
    }

    /// Nouvel état de tout ce qui est en l'air au `tick` (numéros d'une même suite), hauteur comprise : une bombe se
    /// dessine et se suit comme un aéronef, et ce qui descend sous voile glisse au lieu de tomber par marches.
    pub fn recevoir_vols(
        &mut self,
        tick: u64,
        aeronefs: &[AeronefVue],
        munitions: &[MunitionVue],
        sous_voile: &[PlateformeVue],
    ) {
        let a = aeronefs.iter().map(|a| (a.numero, a.pos, cap_radians(a.cap), f32::from(a.hauteur) / 10.0));
        let m = munitions.iter().map(|m| (m.numero, m.pos, cap_radians(m.cap), f32::from(m.hauteur) / 10.0));
        let v = sous_voile.iter().map(|p| (p.numero, p.pos, cap_radians(p.cap), f32::from(p.hauteur) / 10.0));
        self.recevoir_etats(tick, a.chain(m).chain(v));
    }
}

impl Extrapolation<Attelage> {
    /// Pour les trains : attelage par attelage, chacun suit la voie.
    pub fn trains() -> Self {
        Extrapolation { vitesse_max: VITESSE_MAX_TRAIN, ..Default::default() }
    }

    /// Nouvel état des trains au `tick`.
    pub fn recevoir_trains(&mut self, tick: u64, trains: &[TrainVue]) {
        let attelages = trains.iter().flat_map(|t| (0u8..).zip(&t.attaches).map(move |(k, a)| ((t.numero, k), a.pos)));
        self.recevoir_etats(tick, attelages.map(|(n, p)| (n, p, 0.0, 0.0)));
    }

    /// Milieu affiché du train `numero`, comme [`TrainVue::pos`].
    pub fn milieu(&self, numero: u32) -> Option<Pos> {
        let n = self.affiches.range((numero, 0)..=(numero, u8::MAX)).count().checked_sub(1)? as u8;
        let (a, b) = (self.position((numero, n / 2))?, self.position((numero, n.div_ceil(2)))?);
        let v = a.vector_to(b);
        Some(a.offset([v[0] / 2.0, v[1] / 2.0]))
    }
}

impl<K: Ord + Copy> Extrapolation<K> {
    fn recevoir_etats(&mut self, tick: u64, liste: impl Iterator<Item = (K, Pos, f32, f32)>) {
        if self.tick == Some(tick) {
            return;
        }
        self.tick = Some(tick);
        let t = secondes(tick);
        let mut etats = BTreeMap::new();
        for (numero, pos, cap, hauteur) in liste {
            let mut file = self.etats.remove(&numero).unwrap_or_default();
            // Un écart impossible à parcourir : saut, l'histoire repart de là.
            if let Some(d) = file.back()
                && (d.pos.distance(pos) > self.vitesse_max * ((t - d.t) as f32).max(0.05) || t <= d.t)
            {
                file.clear();
                self.affiches.remove(&numero);
                if let Some(s) = &mut self.souples {
                    s.remove(&numero);
                }
            }
            let cap = match file.back() {
                Some(d) if self.souples.is_some() => cap_de_la_route(d.pos, pos, (t - d.t) as f32, cap),
                _ => cap,
            };
            file.push_back(Etat { t, pos, cap, hauteur });
            while file.len() > GARDES {
                file.pop_front();
            }
            etats.insert(numero, file);
        }
        self.affiches.retain(|n, _| etats.contains_key(n));
        if let Some(s) = &mut self.souples {
            s.retain(|n, _| etats.contains_key(n));
        }
        self.etats = etats;
    }

    /// Le cap et l'allure de ce qui vole rejoignent ceux des états, `dt` s après la dernière image.
    fn assouplir(&mut self, dt: f32) {
        let Some(souples) = &mut self.souples else { return };
        for (n, a) in &mut self.affiches {
            // Un seul état reçu ne dit pas encore son allure.
            let Some(m) = self.etats.get(n).filter(|f| f.len() > 1).and_then(moyen) else { continue };
            let Some(s) = souples.get_mut(n) else {
                let cap = Suiveur { valeur: a.cap, taux: m.virage };
                souples.insert(*n, Souple { cap, vitesse: Suiveur { valeur: m.vitesse, taux: 0.0 } });
                continue;
            };
            s.cap.avancer(ecart_d_angle(s.cap.valeur, a.cap), VIVACITE_CAP, dt);
            s.vitesse.avancer(m.vitesse - s.vitesse.valeur, VIVACITE_ALLURE, dt);
            a.cap = s.cap.valeur;
        }
    }

    /// Calcule l'affichage à l'heure du serveur `maintenant` (s) : `RETARD` plus tôt.
    pub fn avancer(&mut self, maintenant: f64) {
        let tr = maintenant - f64::from(RETARD);
        let mut bilan = Bilan::default();
        for (n, file) in &self.etats {
            let (Some(premier), Some(dernier)) = (file.front(), file.back()) else { continue };
            let a = if tr <= premier.t {
                Affiche { pos: premier.pos, cap: premier.cap, hauteur: premier.hauteur }
            } else if tr >= dernier.t {
                if (tr - dernier.t) as f32 > ESTIME_MAX {
                    bilan.figees += 1;
                } else {
                    bilan.prolongees += 1;
                }
                // Un état tarde : le dernier mouvement est prolongé, un peu.
                match file.iter().rev().nth(1) {
                    Some(avant) if dernier.t > avant.t => {
                        let k = ((tr - dernier.t) as f32).min(ESTIME_MAX) / (dernier.t - avant.t) as f32;
                        let v = avant.pos.vector_to(dernier.pos);
                        Affiche {
                            pos: dernier.pos.offset([v[0] * k, v[1] * k]),
                            cap: dernier.cap,
                            // Jamais sous le sol, s'il était sur le point de le toucher.
                            hauteur: (dernier.hauteur + (dernier.hauteur - avant.hauteur) * k).max(0.0),
                        }
                    }
                    _ => Affiche { pos: dernier.pos, cap: dernier.cap, hauteur: dernier.hauteur },
                }
            } else {
                bilan.interpolees += 1;
                let i = file.iter().position(|e| e.t > tr).unwrap_or(file.len() - 1);
                let (x, y) = (file[i - 1], file[i]);
                let k = ((tr - x.t) / (y.t - x.t)) as f32;
                let v = x.pos.vector_to(y.pos);
                Affiche {
                    pos: x.pos.offset([v[0] * k, v[1] * k]),
                    cap: entre_angles(x.cap, y.cap, k),
                    hauteur: x.hauteur + (y.hauteur - x.hauteur) * k,
                }
            };
            self.affiches.insert(*n, a);
        }
        self.bilan = bilan;
        self.assouplir((tr - self.affichee).clamp(0.0, 1.0) as f32);
        self.affichee = tr;
    }

    /// Bilan de la dernière image.
    pub fn bilan(&self) -> Bilan {
        self.bilan
    }

    /// Unités suivies et leur position affichée.
    pub fn affichees(&self) -> impl Iterator<Item = (K, Pos)> + '_ {
        self.affiches.iter().map(|(n, a)| (*n, a.pos))
    }

    /// Position affichée de l'unité `numero`.
    pub fn position(&self, numero: K) -> Option<Pos> {
        self.affiches.get(&numero).map(|a| a.pos)
    }

    /// Cap affiché (rad, 0 vers l'est).
    pub fn cap(&self, numero: K) -> Option<f32> {
        self.affiches.get(&numero).map(|a| a.cap)
    }

    /// Hauteur affichée au-dessus du sol (m), pour un aéronef.
    pub fn hauteur(&self, numero: K) -> Option<f32> {
        self.affiches.get(&numero).map(|a| a.hauteur)
    }

    /// Mouvement récent de l'unité `numero` ; immobile avec un seul état.
    pub fn mouvement(&self, numero: K) -> Option<Mouvement> {
        let m = moyen(self.etats.get(&numero)?)?;
        let souple = self.souples.as_ref().and_then(|s| s.get(&numero));
        Some(souple.map_or(m, |s| Mouvement {
            vitesse: s.vitesse.valeur,
            virage: s.cap.taux,
            pousse: s.vitesse.taux,
            ..m
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;
    use beta1_common::protocol::SousVoile;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    fn unite(x: f32, cap: u8) -> UniteVue {
        UniteVue {
            numero: 3,
            genre: 0,
            pos: BREST.offset([x, 0.0]),
            cap,
            drapeaux: 0,
            but: None,
            vehicule: None,
            munitions: [None; 4],
            secondee: false,
            tourelle: None,
            sante: None,
            tache: Default::default(),
        }
    }

    fn x(e: &Extrapolation) -> f32 {
        BREST.vector_to(e.position(3).unwrap())[0]
    }

    #[test]
    fn interpole_avec_retard() {
        let mut e = Extrapolation::default();
        // États à 1,5 m/s, tous les 2 ticks (0,1 s) : ticks 100, 102, 104.
        for (k, t) in [100u64, 102, 104].iter().enumerate() {
            e.recevoir(*t, &[unite(0.15 * k as f32, 0)]);
        }
        // À l'heure du serveur 5,2 s (tick 104), on affiche 5,05 s : entre 100 et 102, au milieu.
        e.avancer(5.2);
        assert!((x(&e) - 0.075).abs() < 1e-3, "{}", x(&e));
        // Le pas d'une image à l'autre est régulier : 1,5 m/s × 1/60 s.
        let mut avant = x(&e);
        for k in 1..=6 {
            e.avancer(5.2 + k as f64 / 60.0);
            let d = x(&e) - avant;
            assert!((d - 0.025).abs() < 1e-3, "pas de {d}");
            avant = x(&e);
        }
        // État en retard : prolongé de ESTIME_MAX au plus, puis arrêt.
        e.avancer(10.0);
        assert!((x(&e) - (0.30 + 1.5 * ESTIME_MAX)).abs() < 1e-3, "{}", x(&e));
        // Le même état reçu deux fois ne change rien.
        e.recevoir(104, &[unite(0.30, 0)]);
        e.avancer(10.0);
        assert!((x(&e) - 0.675).abs() < 1e-3);
    }

    /// Une caisse larguée descend d'autant à chaque image, et s'arrête au sol.
    #[test]
    fn sous_voile_la_descente_est_continue() {
        let mut e = Extrapolation::aeronefs();
        // 7 m/s, un état tous les 0,1 s : 2,1 m, 1,4 m, 0,7 m.
        for (k, tick) in [100u64, 102, 104].into_iter().enumerate() {
            let hauteur = 21 - 7 * k as u16;
            let caisse = PlateformeVue { numero: 3, pos: BREST, hauteur, charge: SousVoile::Fret(0), cap: 64 };
            e.recevoir_vols(tick, &[], &[], &[caisse]);
        }
        let debut = 5.0 + f64::from(RETARD);
        let hauteurs: Vec<f32> = (0..=20).map(|k| hauteur_a(&mut e, debut + f64::from(k) / 60.0)).collect();
        assert!((hauteurs[0] - 2.1).abs() < 1e-3 && hauteurs[20] == 0.0, "{hauteurs:?}");
        for pas in hauteurs[..=17].windows(2).map(|h| h[0] - h[1]) {
            assert!((pas - 7.0 / 60.0).abs() < 1e-3, "pas de {pas} : {hauteurs:?}");
        }
        assert!((e.cap(3).unwrap() - std::f32::consts::FRAC_PI_2).abs() < 1e-3);
    }

    fn hauteur_a(e: &mut Extrapolation, maintenant: f64) -> f32 {
        e.avancer(maintenant);
        e.hauteur(3).unwrap()
    }

    #[test]
    fn cap_par_le_plus_court_et_saut() {
        let mut e = Extrapolation::default();
        e.recevoir(10, &[unite(0.0, 250)]);
        e.recevoir(12, &[unite(0.1, 6)]);
        // Au milieu de 250 et 6 (1/256 de tour) : 0, pas 128.
        e.avancer(0.55 + f64::from(RETARD));
        let c = e.cap(3).unwrap().rem_euclid(std::f32::consts::TAU);
        assert!(c < 0.01 || c > std::f32::consts::TAU - 0.01, "{c}");
        // Trop loin pour un déplacement : l'affichage saute.
        e.recevoir(14, &[unite(50.0, 0)]);
        e.avancer(0.7 + f64::from(RETARD));
        assert_eq!(x(&e), 50.0);
        e.recevoir(16, &[]);
        assert_eq!(e.position(3), None);
    }

    #[test]
    fn les_attelages_d_un_train_suivent_la_voie() {
        use beta1_common::protocol::{Assise, Attache};
        // Deux voitures de 20 m vers l'est, à 40 m/s : plus vite qu'une unité au sol.
        let train = |x: f32| TrainVue {
            attaches: [0.0, -20.0, -40.0]
                .map(|d| Attache { pos: BREST.offset([x + d, 0.0]), assise: Assise::Sol })
                .into(),
            ..crate::trains::tests::train(8)
        };
        let mut e = Extrapolation::trains();
        e.recevoir_trains(100, &[train(0.0)]);
        e.recevoir_trains(102, &[train(4.0)]);
        e.avancer(5.05 + f64::from(RETARD));
        let x = |k| BREST.vector_to(e.position((8, k)).unwrap())[0];
        assert!((x(0) - 2.0).abs() < 1e-3 && (x(2) + 38.0).abs() < 1e-3, "{} {}", x(0), x(2));
        assert_eq!(e.position((8, 3)), None);
        assert!((BREST.vector_to(e.milieu(8).unwrap())[0] + 18.0).abs() < 1e-3);
        assert_eq!(e.milieu(9), None);
    }

    #[test]
    fn hauteur_des_aeronefs() {
        let a = |hauteur| AeronefVue { numero: 8, hauteur, ..aeronef() };
        let mut e = Extrapolation::aeronefs();
        e.recevoir_aeronefs(20, &[a(100)]);
        e.recevoir_aeronefs(22, &[a(160)]);
        // Montée de 10 m à 16 m en 0,1 s : au quart, 11,5 m.
        e.avancer(1.025 + f64::from(RETARD));
        assert!((e.hauteur(8).unwrap() - 11.5).abs() < 1e-3);
    }

    fn aeronef() -> AeronefVue {
        AeronefVue {
            numero: 9,
            genre: 0,
            pos: BREST,
            hauteur: 1000,
            cap: 0,
            phase: beta1_common::protocol::PhaseVol::Croisiere,
            carburant: 0,
            passagers: 0,
            but: None,
            patrouille: None,
            emport: 0,
            chargement: 0,
            frappe: None,
            emplacement: None,
            pont: None,
            munitions: 0,
            potentiel: 255,
            perte: 0,
            fret: None,
            charge: None,
        }
    }

    #[test]
    fn avion_rapide_et_virage() {
        let a = |x: f32, cap: u8, hauteur: u16| AeronefVue { pos: BREST.offset([x, 0.0]), hauteur, cap, ..aeronef() };
        // Rafale à 250 m/s, états tous les 0,1 s : interpolé, pas pris pour un saut.
        let mut e = Extrapolation::aeronefs();
        for k in 0..4u16 {
            e.recevoir_aeronefs(40 + 2 * u64::from(k), &[a(25.0 * f32::from(k), 4 * k as u8, 1000 + 20 * k)]);
        }
        e.avancer(2.05 + f64::from(RETARD));
        let x = BREST.vector_to(e.position(9).unwrap())[0];
        assert!((x - 12.5).abs() < 1e-2, "{x}");
        // 12/256 de tour en 0,3 s, 6 m de montée en 0,3 s.
        let m = e.mouvement(9).unwrap();
        assert!((m.vitesse - 250.0).abs() < 0.5, "{m:?}");
        assert!((m.vz - 20.0).abs() < 1e-2, "{m:?}");
        let attendu = 12.0 / 256.0 * std::f32::consts::TAU / 0.3;
        assert!((m.virage - attendu).abs() < 1e-3, "{m:?}");
    }

    #[test]
    fn un_avion_vire_sans_marches() {
        // 200 m/s et 4 degrés par seconde ; cap reçu au 256e de tour, une image toutes les 1/60 s.
        let (v, taux) = (200.0f32, 4f32.to_radians());
        let mut e = Extrapolation::aeronefs();
        let (mut p, mut cap) = (BREST, 0.0f32);
        let (mut avant, mut virages) = (None, Vec::new());
        for k in 0..100u64 {
            let recu = (cap / std::f32::consts::TAU * 256.0).round() as i32 as u8;
            e.recevoir_aeronefs(100 + 2 * k, &[AeronefVue { pos: p, cap: recu, ..aeronef() }]);
            for i in 0..6 {
                e.avancer(secondes(100 + 2 * k) + f64::from(i) / 60.0);
                let ici = e.cap(9).unwrap();
                if k > 20 {
                    virages.push(ecart_d_angle(avant.unwrap(), ici) * 60.0);
                    assert!(e.mouvement(9).unwrap().pousse.abs() < 1.0);
                }
                avant = Some(ici);
            }
            for _ in 0..2 {
                cap += taux / 20.0;
                p = p.offset([v * cap.cos() / 20.0, v * cap.sin() / 20.0]);
            }
        }
        assert!(virages.iter().all(|x| (x - taux).abs() < 0.15 * taux), "{virages:?}");
        assert!((e.mouvement(9).unwrap().virage - taux).abs() < 0.1 * taux);
    }

    #[test]
    fn aussi_fluide_apres_des_mois() {
        // Un an de partie : l'image d'après avance toujours d'un soixantième de seconde.
        let tick = 365 * 86_400 * 20;
        let mut e = Extrapolation::default();
        for k in 0..4u64 {
            e.recevoir(tick + 2 * k, &[unite(0.15 * k as f32, 0)]);
        }
        let (mut avant, t) = (None, secondes(tick) + f64::from(RETARD));
        for k in 0..12 {
            e.avancer(t + f64::from(k) / 60.0);
            let ici = x(&e);
            assert!(avant.is_none_or(|a: f32| (ici - a - 0.025).abs() < 1e-3), "{avant:?} puis {ici}");
            avant = Some(ici);
        }
    }

    #[test]
    fn horloge_sans_gigue() {
        let mut h = HorlogeServeur::default();
        // États tous les 2 ticks (0,1 s), reçus avec 30 à 80 ms de retard selon le paquet.
        let retards = [0.05, 0.03, 0.08, 0.04, 0.03, 0.07, 0.03, 0.06];
        for (k, r) in retards.iter().enumerate() {
            let tick = 1000 + 2 * k as u64;
            let local = 10.0 + 0.1 * k as f32 + r;
            h.recevoir(local, tick);
        }
        // L'âge suit le temps du serveur, à 30 ms près (le retard le plus court), sans la gigue.
        let tick = 1014;
        let depart = 10.0 + 0.7;
        for t in [0.0f32, 0.02, 0.05] {
            let age = h.age(depart + 0.03 + t, tick);
            assert!((age - t).abs() < 0.005, "{age} au lieu de {t}");
        }
    }
}
