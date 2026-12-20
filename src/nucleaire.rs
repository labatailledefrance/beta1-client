//! P-27 : rendu d'une explosion nucléaire aérienne (G-05), entièrement tiré des lois de
//! `beta1_common::nucleaire` et de l'âge de l'explosion : le client ne simule rien.
//!
//! - **Double éclair et exposition** : l'œil s'adapte à la source la plus brillante. À
//!   l'éclair, l'exposition de toute la scène chute d'un coup (à 13 km au second maximum, à
//!   environ 1 %) : seules la boule de feu, son halo et les faces qu'elle éclaire restent
//!   visibles, comme sur les photographies rapides des essais ; puis elle remonte lentement
//!   (quelques secondes) à mesure que la boule se refroidit. Premier éclair, creux, second
//!   maximum se lisent ainsi. De nuit (soleil absent), l'éclair porte bien plus loin.
//! - **Lumière** : une lumière ponctuelle au centre de la boule de feu, de la puissance rayonnée
//!   et de la couleur de sa température : tout le paysage porte son ombre.
//! - **Volume** : boule de feu, tore, colonne, jupe de poussière, nuage de condensation
//!   (`crate::volumes`), et la couche nuageuse de la météo.
//! - **Arbres** : table du souffle par distance pour `arbres.wesl` (pliés, puis ramenés par la
//!   phase négative ; abattus au-delà du seuil).
//! - **Son** (`crate::grondement`) : rien avant l'arrivée du choc à la caméra (le son voyage avec
//!   lui), puis claquement, coup sourd, rugissement du vent et roulement des échos.
//! - **Mode épilepsie** : ni chute d'exposition (un noir soudain puis le retour compte aussi
//!   comme un éclair, WCAG 2.3.1), ni halo ; la lumière monte en une seconde et reste bornée à
//!   trois fois celle du soleil.
//!
//! Les explosions viennent du serveur ([`beta1_common::protocol::ServerMessage::Nucleaire`] : toutes celles de la
//! partie, chacune à son tick), qui simule le feu qu'elles allument.
//!
//! Plusieurs explosions à la fois (une salve de M51) : le moteur volumétrique, la lumière et le
//! souffle sur les arbres sont ceux d'**une** explosion, la plus proche de la vue parmi celles
//! de moins d'une minute, sinon parmi toutes ([`dessinee`]).
//!
//! Essais (locaux, sans le serveur) :
//! - `LBDF_P27=kt,x,y[,hauteur m[,délai s]]` : une explosion locale au point (x, y) en km
//!   Lambert-93, `délai` secondes après le chargement ;
//! - `LBDF_P27_TEMPS=facteur` : temps de l'explosion accéléré ou ralenti ;
//! - `LBDF_P27_AGES=a,b,c…` et `LBDF_P27_INTERVALLE=s` : l'âge fixé à `a`, puis `b`… toutes
//!   les `s` secondes (captures) ;
//! - `LBDF_P27_OMBRES=0` : lumière de la boule sans ombres ; `LBDF_P27_NUAGES=1` : couche
//!   nuageuse volumétrique (pas encore en jeu : météo v2, A-11) ;
//! - `LBDF_P27_FEUX=fichier.bin` : carte des feux allumés et du relief autour du point zéro,
//!   écrite par `p27_allumage --raster` (en attendant que le serveur l'envoie) ;
//! - `LBDF_P27_CAMERA=sol` : caméra au sol pilotée par les commandes du jeu : l'œil au point
//!   visé (déplacements du jeu), le regard au cap de l'orbite, la hauteur du regard selon
//!   l'inclinaison de l'orbite (de −10° à +60°), l'œil d'autant plus haut que le zoom est loin ;
//! - `LBDF_P27_CAMERA=x,y,hauteur,cap,site` : caméra d'essai libre (la caméra du jeu regarde
//!   toujours un point du sol, jamais vers le haut) : œil en (x, y) km Lambert-93, à `hauteur` m
//!   au-dessus du relief, regard au cap `cap` (degrés, 0 = nord, sens horaire), `site` degrés
//!   au-dessus de l'horizon.

use crate::interface::Annoncer;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use beta1_common::geo::{Pos, TileId};
use beta1_common::nucleaire::Explosion;

use crate::app::{CameraPrincipale, StateRes, VueRes};
use crate::terrain::Terrain;
use crate::volumes::Volumes;

/// Âge (s) au-delà duquel une explosion n'est plus dessinée (le nuage s'est dissipé).
const VIE: f32 = 3600.0;
/// Part des arbres abattus selon la surpression de crête (psi) : G&D table 5.149 et fig. 5.146
/// (dégâts sévères, 90 % abattus, vers 3,3 psi pour les conifères et 2,0 psi pour les feuillus
/// en feuilles ; modérés, 30 %, vers 2,25 et 1,6 psi). Sans l'essence dans le shader : une
/// moyenne (à remplacer par le seuil de chaque essence, au catalogue).
pub(crate) fn part_abattue(psi: f32) -> f32 {
    0.9 * smoothstep(1.6, 3.6, psi)
}
/// Vent de crête (m/s) au-delà duquel le choc soulève la poussière du sol.
const SEUIL_POUSSIERE: f32 = 25.0;
/// Distance au sol de la table du souffle (m).
const TABLE: f32 = 20_000.0;

/// Carte des feux allumés et du relief autour d'un point zéro (`p27_allumage --raster`).
pub struct CarteFeux {
    /// Côté (mailles) et demi-côté (m).
    pub n: usize,
    pub demi: f32,
    /// Point zéro (km Lambert-93).
    pub x: f64,
    pub y: f64,
    /// Par maille, du sud au nord, d'ouest en est : part allumée, altitude (m).
    pub mailles: Vec<[f32; 2]>,
}

/// Côté (mailles) et demi-côté (m) de la carte des feux recalculée par le client.
const MAILLES_FEUX: usize = 256;
const DEMI_FEUX: f32 = 16_000.0;
/// Écart type (log) du seuil d'allumage d'une case à l'autre (comme le serveur).
const SIGMA_FEUX: f32 = 0.4;
/// Niveau de la carte de fond lu (pixel de 128 m, préchargé partout).
const NIVEAU_CARTE: u32 = 5;

impl CarteFeux {
    /// Allumage recalculé par le client (C-07) depuis la carte de fond préchargée (une classe par
    /// pixel de 128 m) : par maille, la part de végétation allumée attendue selon la fluence, le
    /// seuil du couvert (bois, lande), l'humidité et la visibilité ; et l'altitude.
    pub fn recalculer(
        lois: &Explosion,
        pied: Pos,
        meteo: &beta1_common::protocol::MeteoLocale,
        tuile: impl Fn(TileId) -> Option<std::sync::Arc<beta1_common::carte::Tuile>>,
    ) -> Option<CarteFeux> {
        use beta1_common::carte::{BOIS, H, N, PRE};
        let (n, demi) = (MAILLES_FEUX, DEMI_FEUX);
        let visibilite = meteo.visibilite();
        let humide = 1.0 + 1.5 * (f32::from(meteo.humidite) / 100.0 - 0.4).max(0.0);
        // Seuils (cal/cm²) à 100 et 300 kt (G&D table 7.40) : forêt mélangée, lande.
        let seuil = |s100: f32, s300: f32| s100 * (lois.kt / 100.0).powf((s300 / s100).ln() / 3f32.ln()) * humide;
        let (s_bois, s_lande) = (seuil(7.5, 8.6), seuil(6.7, 7.6));
        let cote = (1i32 << NIVEAU_CARTE) as f32 * 1000.0;
        let px = cote / N as f32;
        let mut tuiles: std::collections::BTreeMap<TileId, Option<std::sync::Arc<beta1_common::carte::Tuile>>> =
            Default::default();
        let mut vues = 0;
        let mut mailles = Vec::with_capacity(n * n);
        for j in 0..n {
            for i in 0..n {
                let dx = ((i as f32 + 0.5) / n as f32 * 2.0 - 1.0) * demi;
                let dy = ((j as f32 + 0.5) / n as f32 * 2.0 - 1.0) * demi;
                let p = pied.offset([dx, dy]).normalized();
                let (x0, y0) = beta1_common::carte::coin(p.tile.ix, p.tile.iy, NIVEAU_CARTE);
                let t = tuiles.entry(TileId { ix: x0, iy: y0 }).or_insert_with(|| tuile(p.tile)).clone();
                let Some(t) = t else {
                    mailles.push([0.0, 0.0]);
                    continue;
                };
                vues += 1;
                // Position dans la tuile (m depuis son coin sud-ouest).
                let ex = (p.tile.ix - x0) as f32 * 1000.0 + p.local[0] + 500.0;
                let ny = (p.tile.iy - y0) as f32 * 1000.0 + p.local[1] + 500.0;
                let (pi, pj) = (((ex / px) as usize).min(N - 1), ((ny / px) as usize).min(N - 1));
                let classe = t.classe[(N - 1 - pj) * N + pi];
                // Altitude : grille d'une valeur tous les cinq pixels, ligne 0 au sud (dm).
                let (ax, ay) = ((ex / px / 5.0).clamp(0.0, (H - 1) as f32), (ny / px / 5.0).clamp(0.0, (H - 1) as f32));
                let (ai, aj) = ((ax as usize).min(H - 2), (ay as usize).min(H - 2));
                let (fx, fy) = (ax - ai as f32, ay - aj as f32);
                let a = |i: usize, j: usize| f32::from(t.alt[j * H + i]) / 10.0;
                let alt = (a(ai, aj) * (1.0 - fx) + a(ai + 1, aj) * fx) * (1.0 - fy)
                    + (a(ai, aj + 1) * (1.0 - fx) + a(ai + 1, aj + 1) * fx) * fy;
                let (s, part) = match classe {
                    BOIS => (s_bois, 0.85),
                    PRE => (s_lande, 0.3),
                    _ => (1.0, 0.0),
                };
                let mut feu = 0.0;
                if part > 0.0 {
                    let q = lois.fluence(lois.oblique(dx.hypot(dy)), visibilite) / beta1_common::nucleaire::CAL_CM2;
                    feu = part * normale((q.max(1e-6).ln() - s.ln()) / SIGMA_FEUX);
                }
                mailles.push([feu, alt]);
            }
        }
        if vues == 0 {
            return None;
        }
        let x = f64::from(pied.tile.ix) + (f64::from(pied.local[0]) + 500.0) / 1000.0;
        let y = f64::from(pied.tile.iy) + (f64::from(pied.local[1]) + 500.0) / 1000.0;
        Some(CarteFeux { n, demi, x, y, mailles })
    }

    fn lire(chemin: &str) -> Option<CarteFeux> {
        let b = std::fs::read(chemin).ok()?;
        if b.get(..4)? != b"P27F" {
            return None;
        }
        let u32_ = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap_or_default());
        let f32_ = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().unwrap_or_default());
        let f64_ = |o: usize| f64::from_le_bytes(b[o..o + 8].try_into().unwrap_or_default());
        let n = u32_(4) as usize;
        let (demi, x, y) = (f32_(8), f64_(12), f64_(20));
        if b.len() < 28 + n * n * 8 {
            return None;
        }
        let mailles = (0..n * n).map(|k| [f32_(28 + 8 * k), f32_(32 + 8 * k)]).collect();
        Some(CarteFeux { n, demi, x, y, mailles })
    }
}

/// Loi normale centrée réduite (fonction de répartition).
fn normale(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs() / std::f32::consts::SQRT_2);
    let y = 1.0
        - (((((1.061_405_4 * t - 1.453_152_1) * t) + 1.421_413_8) * t - 0.284_496_74) * t + 0.254_829_6)
            * t
            * (-(x * x) / 2.0).exp();
    if x >= 0.0 { 0.5 * (1.0 + y) } else { 0.5 * (1.0 - y) }
}

/// Une explosion à dessiner.
pub struct Detonation {
    pub lois: Explosion,
    pub pied: Pos,
    /// Instant de l'explosion (horloge de l'explosion, s).
    pub debut: f64,
    /// Distance au sol (m) où le choc ne soulève plus de poussière.
    poussiere: f32,
    /// Feux allumés et relief autour du point zéro, s'ils sont connus.
    pub feux: Option<std::sync::Arc<CarteFeux>>,
    /// Tick de l'explosion, si elle vient du serveur : son début suit l'heure du serveur.
    pub tick: Option<u64>,
}

impl Detonation {
    pub fn new(lois: Explosion, pied: Pos, debut: f64) -> Detonation {
        // Recherche dichotomique : le vent de crête décroît avec la distance.
        let (mut a, mut b) = (0.0f32, 30_000.0f32);
        for _ in 0..40 {
            let m = 0.5 * (a + b);
            if lois.vent_crete(m) > SEUIL_POUSSIERE { a = m } else { b = m }
        }
        // Prototype : la carte de `LBDF_P27_FEUX`, si elle est faite pour ce point zéro.
        let feux = std::env::var("LBDF_P27_FEUX").ok().and_then(|c| CarteFeux::lire(&c)).filter(|c| {
            let centre = Pos {
                tile: TileId { ix: c.x.floor() as i32, iy: c.y.floor() as i32 },
                local: [((c.x - c.x.floor()) * 1000.0 - 500.0) as f32, ((c.y - c.y.floor()) * 1000.0 - 500.0) as f32],
            };
            centre.distance(pied) < 200.0
        });
        if feux.is_some() {
            info!("P-27 : carte des feux chargée");
        }
        Detonation { lois, pied, debut, poussiere: a, feux: feux.map(std::sync::Arc::new), tick: None }
    }
}

/// Explosions de l'essai et horloge.
#[derive(Resource)]
pub struct Nucleaire {
    pub horloge: f64,
    pub facteur: f32,
    pub detonations: Vec<Detonation>,
    /// Explosion demandée par `LBDF_P27`, posée après le chargement.
    attente: Option<(Explosion, Pos, f64)>,
    /// Âges imposés (captures) et leur intervalle (s).
    ages: Vec<f32>,
    intervalle: f32,
    /// Âge de l'image précédente (premier éclair : une image blanche).
    age_avant: f32,
    /// Lumière de la boule de feu.
    lumiere: Option<Entity>,
    /// Défilement des nuages (m).
    defile: Vec2,
    /// Explosion dont le grondement est joué (son début).
    entendue: Option<f64>,
    /// Exposition de la scène (1 : normale ; l'œil adapté à la boule de feu : bien moins).
    exposition: f32,
    /// Carte du relief et des feux posée : début de l'explosion, horloge de la dernière mise à jour.
    carte: Option<(f64, f64)>,
    /// Reprojection : images faites, matrice monde → clip et position de la caméra de la précédente.
    images: u64,
    clip_avant: Option<(Mat4, Vec3)>,
    /// Explosions du serveur déjà posées.
    recues: usize,
    /// Centre de la vue : l'explosion dessinée est la plus proche.
    centre: Option<Pos>,
    /// Change à chaque début d'explosion déplacé (recalage sur le serveur, reprise) : les
    /// heures d'arrivée du front gardées par le terrain sont à refaire.
    pub calage: u64,
}

impl Default for Nucleaire {
    fn default() -> Self {
        let env = |n: &str| std::env::var(n).ok();
        let attente = env("LBDF_P27").and_then(|v| {
            let n: Vec<f64> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if n.len() < 3 {
                return None;
            }
            let kt = n[0] as f32;
            let hauteur = n.get(3).map_or(if kt > 200.0 { 1500.0 } else { 1000.0 }, |h| *h as f32);
            let local = |k: f64| ((k - k.floor()) * 1000.0 - 500.0) as f32;
            let pied = Pos {
                tile: TileId { ix: n[1].floor() as i32, iy: n[2].floor() as i32 },
                local: [local(n[1]), local(n[2])],
            };
            Some((Explosion::new(kt, hauteur), pied, n.get(4).copied().unwrap_or(5.0)))
        });
        let ages = env("LBDF_P27_AGES")
            .map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
            .unwrap_or_default();
        Nucleaire {
            horloge: 0.0,
            facteur: env("LBDF_P27_TEMPS").and_then(|v| v.parse().ok()).unwrap_or(1.0),
            detonations: Vec::new(),
            attente,
            ages,
            intervalle: env("LBDF_P27_INTERVALLE").and_then(|v| v.parse().ok()).unwrap_or(8.0),
            age_avant: -1.0,
            lumiere: None,
            defile: Vec2::ZERO,
            entendue: None,
            exposition: 1.0,
            carte: None,
            images: 0,
            clip_avant: None,
            recues: 0,
            centre: None,
            calage: 0,
        }
    }
}

pub struct NucleairePlugin;

impl Plugin for NucleairePlugin {
    fn build(&self, app: &mut App) {
        // La caméra d'essai avant le ciel : le dôme se pose autour d'elle.
        bevy::audio::AddAudioSource::add_audio_source::<crate::grondement::Grondement>(app);
        app.init_resource::<Nucleaire>().add_systems(
            Update,
            (
                camera_essai.after(crate::app::placer_camera).before(crate::ciel_rendu::appliquer),
                (declencher, animer)
                    .chain()
                    .after(camera_essai)
                    .after(crate::app::placer_camera)
                    .after(crate::app::EtapeImage::Modeles),
            ),
        );
    }
}

/// L'explosion dessinée (volume, lumière, souffle) : parmi celles qui ont eu lieu et vivent
/// encore, la plus proche de la vue parmi celles de moins d'une minute, sinon parmi toutes.
fn dessinee(detonations: &[Detonation], horloge: f64, centre: Option<Pos>) -> Option<&Detonation> {
    let vivantes = detonations.iter().filter(|d| {
        let age = horloge - d.debut;
        (0.0..f64::from(VIE)).contains(&age)
    });
    let loin = |d: &&Detonation| centre.map_or(0.0, |c| c.distance(d.pied));
    let jeunes = vivantes.clone().filter(|d| horloge - d.debut < 60.0);
    jeunes.min_by(|a, b| loin(a).total_cmp(&loin(b))).or_else(|| vivantes.min_by(|a, b| loin(a).total_cmp(&loin(b))))
}

/// L'explosion qui souffle maintenant ([`dessinee`]) et son âge (s).
fn soufflante(n: &Nucleaire) -> Option<(&Detonation, f32)> {
    let d = dessinee(&n.detonations, n.horloge, n.centre)?;
    Some((d, (n.horloge - d.debut) as f32))
}

/// Un arbre en `p`, d'orientation `rotation`, est-il abattu à cette heure ? Sens de sa chute
/// (unitaire, repère de la carte), comme `arbres.wesl` le dessine.
pub(crate) fn abattu(n: &Nucleaire, p: Pos, rotation: f32) -> Option<[f32; 2]> {
    let (d, age) = soufflante(n)?;
    let v = d.pied.vector_to(p);
    let r = v[0].hypot(v[1]);
    if r < 0.6 * d.lois.hauteur || r >= TABLE || age < d.lois.arrivee(r) + 1.0 {
        return None;
    }
    let psi = d.lois.surpression(r) / beta1_common::nucleaire::PSI;
    (crate::arbres::alea_souffle(rotation) < part_abattue(psi)).then(|| [v[0] / r.max(1.0), v[1] / r.max(1.0)])
}

/// Clé du souffle pour les caches (flammes des arbres) : change toutes les 2 s pendant la
/// première minute d'une explosion.
pub(crate) fn cle_souffle(n: &Nucleaire) -> u32 {
    soufflante(n).map_or(0, |(_, age)| n.detonations.len() as u32 * 1000 + (age.min(60.0) / 2.0) as u32 + 1)
}

/// Nuages volumétriques de la météo voulus (`LBDF_P27_NUAGES=0` les coupe) ?
pub fn nuages_volumetriques() -> bool {
    static N: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("LBDF_P27_NUAGES").is_ok_and(|v| v == "1"))
}

#[allow(clippy::too_many_arguments)]
fn declencher(
    temps: Res<Time>,
    state: Res<StateRes>,
    chargement: Res<crate::app::ChargementRes>,
    vue: Res<VueRes>,
    mut toast: MessageWriter<crate::interface::Annonce>,
    carte_res: Res<crate::app::CarteRes>,
    (ex, jeu): (Res<crate::app::Extrapolees>, Res<crate::app::TempsDuJeu>),
    mut n: ResMut<Nucleaire>,
) {
    // Carte des feux recalculée par le client, sauf si `LBDF_P27_FEUX` en donne une.
    let carte_feux = |d: &mut Detonation| {
        if d.feux.is_none() {
            let decodees = std::cell::RefCell::new(std::collections::BTreeMap::new());
            let tuile = |t: TileId| {
                let (x, y) = beta1_common::carte::coin(t.ix, t.iy, NIVEAU_CARTE);
                decodees
                    .borrow_mut()
                    .entry((x, y))
                    .or_insert_with(|| {
                        crate::app::tuile_prechargee(&carte_res, NIVEAU_CARTE, t).map(std::sync::Arc::new)
                    })
                    .clone()
            };
            d.feux = CarteFeux::recalculer(&d.lois, d.pied, &state.0.meteo, tuile).map(std::sync::Arc::new);
            info!(
                "P-27 : carte des feux recalculée : {}",
                if d.feux.is_some() { "oui" } else { "carte de fond absente" }
            );
        }
    };
    let n = &mut *n;
    n.horloge += f64::from(temps.delta_secs() * n.facteur * state.0.vitesse_du_temps());
    if !chargement.0.ferme {
        return;
    }
    if let Some((lois, pied, delai)) = n.attente.take() {
        info!("P-27 : {} kt à {} m, dans {delai} s", lois.kt, lois.hauteur);
        let debut = n.horloge + delai;
        n.detonations.push(Detonation::new(lois, pied, debut));
    }
    // Explosions du serveur : chacune à son tick (passée ou à venir), sur l'horloge de l'explosion.
    if state.0.nucleaires.len() < n.recues {
        n.recues = 0;
    }
    if let Some(tick) = state.0.tick {
        for e in &state.0.nucleaires[n.recues..] {
            let dans = (e.tick as f64 - tick as f64) / f64::from(beta1_common::protocol::TICKS_PER_SECOND);
            info!("P-27 : explosion du serveur, {} kt à {} m, dans {dans:.0} s", e.kt, e.hauteur);
            if dans > 1.0 {
                let m = dans.round() as u64;
                toast.montrer(format!("Explosion nucléaire dans {} min {:02} s", m / 60, m % 60));
            }
            let debut = n.horloge + dans * f64::from(n.facteur);
            let mut d = Detonation::new(Explosion::new(e.kt, e.hauteur), e.pos, debut);
            d.tick = Some(e.tick);
            carte_feux(&mut d);
            n.detonations.push(d);
        }
        n.recues = state.0.nucleaires.len();
    }
    // Explosions du serveur calées sur son heure (sans la gigue du réseau) : l'éclair tombe au
    // tick où le serveur allume le feu et abat les bâtiments. Pas au ralenti ni en accéléré
    // (F7, F8) : l'explosion s'y découple exprès de l'état du serveur.
    if n.facteur == 1.0
        && let Some(serveur) = ex.heure_serveur(jeu.0)
    {
        let h = n.horloge;
        let mut cale = false;
        for d in &mut n.detonations {
            let Some(tick) = d.tick else { continue };
            let voulu = h - (f64::from(serveur) - tick as f64 / f64::from(beta1_common::protocol::TICKS_PER_SECOND));
            if (d.debut - voulu).abs() > 0.25 {
                info!("P-27 : explosion du tick {tick} recalée de {:.1} s sur l'heure du serveur", voulu - d.debut);
                d.debut = voulu;
                cale = true;
            }
        }
        if cale {
            n.calage += 1;
        }
    }
    n.centre = vue.0.as_ref().map(|v| v.centre);
}

/// Caméra au sol (`LBDF_P27_CAMERA=sol`) ?
fn camera_au_sol() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("LBDF_P27_CAMERA").is_ok_and(|v| v.trim() == "sol"))
}

/// Direction du regard de la caméra au sol (repère du rendu) : à l'opposé de l'œil du jeu
/// autour du point visé ; hauteur selon l'inclinaison de l'orbite (0,2 à π/2 → −10° à +60°).
fn regard(v: &crate::vue::Vue) -> Vec3 {
    let site = ((v.inclinaison - 0.2) / (crate::vue::APLOMB - 0.2) * 70.0 - 10.0).to_radians();
    let (s, c) = v.cap.sin_cos();
    Vec3::new(-c * site.cos(), -s * site.cos(), site.sin())
}

/// Caméra d'essai libre (`LBDF_P27_CAMERA`), posée après celle du jeu.
fn camera_essai(
    vue: Res<VueRes>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<CameraPrincipale>>,
) {
    if camera_au_sol() {
        let Some(v) = &vue.0 else { return };
        let h = fenetres.single().map_or(720.0, |f| f.height());
        let xy = v.monde(v.centre);
        let z = terrain.altitude(v.centre).unwrap_or(0.0) + 2.0 + 0.05 * v.distance(h);
        for (mut t, mut p) in &mut cameras {
            *t = Transform::from_xyz(xy[0], xy[1], z).looking_to(regard(v), Vec3::Z);
            if let Projection::Perspective(pp) = &mut *p {
                pp.near = 0.5;
                pp.far = pp.far.max(80_000.0);
            }
        }
        return;
    }
    static C: std::sync::OnceLock<Option<[f64; 5]>> = std::sync::OnceLock::new();
    let Some(c) = C.get_or_init(|| {
        let n: Vec<f64> =
            std::env::var("LBDF_P27_CAMERA").ok()?.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        (n.len() == 5).then(|| [n[0], n[1], n[2], n[3], n[4]])
    }) else {
        return;
    };
    let Some(v) = &vue.0 else { return };
    let local = |k: f64| ((k - k.floor()) * 1000.0 - 500.0) as f32;
    let p =
        Pos { tile: TileId { ix: c[0].floor() as i32, iy: c[1].floor() as i32 }, local: [local(c[0]), local(c[1])] };
    let xy = v.monde(p);
    let z = terrain.altitude(p).unwrap_or(0.0) + c[2] as f32;
    let (cap, site) = ((c[3] as f32).to_radians(), (c[4] as f32).to_radians());
    let dir = Vec3::new(cap.sin() * site.cos(), cap.cos() * site.cos(), site.sin());
    for (mut t, _) in &mut cameras {
        *t = Transform::from_xyz(xy[0], xy[1], z).looking_to(dir, Vec3::Z);
    }
}

/// La caméra en `de` voit-elle le point `vers` (repère du rendu) par-dessus le relief ?
fn ligne_de_vue(v: &crate::vue::Vue, terrain: &Terrain, de: Vec3, vers: Vec3) -> bool {
    (1..48).all(|k| {
        let p = de.lerp(vers, k as f32 / 48.0);
        terrain.altitude(v.position([p.x, p.y])).is_none_or(|h| h <= p.z)
    })
}

/// Demi-flottant (f16) d'un `f32` : arrondi par troncature, petits nombres ramenés à zéro
/// (altitudes de quelques centaines de mètres, parts de 0 à 1).
fn demi_flottant(x: f32) -> u16 {
    let b = x.to_bits();
    let signe = ((b >> 16) & 0x8000) as u16;
    let e = ((b >> 23) & 0xff) as i32 - 127 + 15;
    if e <= 0 {
        return signe;
    }
    if e >= 31 {
        return signe | 0x7c00;
    }
    signe | ((e as u16) << 10) | ((b & 0x7f_ffff) >> 13) as u16
}

/// Efficacité lumineuse d'un corps noir à `k` kelvins (lm/W), approchée.
fn efficacite(k: f32) -> f32 {
    if k < 700.0 {
        return 0.0;
    }
    (93.0 * (-1.6 * (6600.0 / k - 1.0)).exp()).min(95.0)
}

/// Couleur (linéaire) d'un corps noir, approximation de Tanner Helland (comme le shader).
fn corps_noir(k: f32) -> [f32; 3] {
    let t = k.clamp(1000.0, 40_000.0) / 100.0;
    let sat = |x: f32| x.clamp(0.0, 1.0);
    let (r, g) = if t <= 66.0 {
        (1.0, sat(0.390_081_6 * t.ln() - 0.631_841_4))
    } else {
        (sat(1.292_936_2 * (t - 60.0).powf(-0.133_204_76)), sat(1.129_890_9 * (t - 60.0).powf(-0.075_514_85)))
    };
    let b = if t >= 66.0 {
        1.0
    } else if t <= 19.0 {
        0.0
    } else {
        sat(0.543_206_8 * (t - 10.0).ln() - 1.196_254_1)
    };
    [r.powf(2.2), g.powf(2.2), b.powf(2.2)]
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn animer(
    mut commands: Commands,
    temps: Res<Time>,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    terrain: Res<Terrain>,
    mut n: ResMut<Nucleaire>,
    mut cameras: Query<(Entity, &Transform, &Projection, Option<&mut Volumes>), With<CameraPrincipale>>,
    mut lumieres: Query<(&mut PointLight, &mut Transform), Without<CameraPrincipale>>,
    mut mats: ResMut<Assets<crate::rendu::MatArbre>>,
    relief: Option<Res<crate::volumes::ReliefVolumes>>,
    mut images: ResMut<Assets<Image>>,
    (mut grondements, volumes_son): (
        ResMut<Assets<crate::grondement::Grondement>>,
        Option<Res<crate::options::Volumes>>,
    ),
) {
    let n = &mut *n;
    let Some(v) = &vue.0 else { return };
    let Ok((cam, ct, proj, vol)) = cameras.single_mut() else { return };
    let s = &state.0;
    let m = s.meteo;
    let epilepsie = crate::accessibilite::epilepsie();
    // Éclairage du ciel de l'heure (mêmes couleurs que le ciel et les nuages du dôme).
    let heure = s.heure(0.0).map(|h| {
        std::env::var("LBDF_HEURE")
            .ok()
            .and_then(|x| x.parse::<f64>().ok())
            .map_or(h, |x| h - h.rem_euclid(86_400_000) + (x * 3_600_000.0) as i64)
    });
    let Some(g) = beta1_common::geodesie::geo_de(v.centre) else { return };
    let zone = v.centre.tile.zone();
    let e = heure.map(|h| crate::ciel::eclairage(h, zone, g, &m));

    // Matrice clip → monde.
    let clip_de_vue = proj.get_clip_from_view();
    let monde_de_clip = ct.to_matrix() * clip_de_vue.inverse();
    let clip_de_monde = clip_de_vue * ct.to_matrix().inverse();
    let mut u = Volumes {
        monde_de_clip,
        camera: ct.translation.extend((temps.elapsed_secs_wrapped()).rem_euclid(1000.0)),
        horizon: Vec4::new(0.6, 0.65, 0.7, crate::volumes::facteur() as f32),
        pied: Vec4::new(0.0, 0.0, 0.0, -1.0),
        eclair: Vec4::new(1.0, 0.0, 0.0, 0.0),
        ..default()
    };
    let mut exposition_voulue = 1.0f32;
    let lux_soleil = e.map_or(10_000.0, |e| e.lux);
    if let Some(e) = &e {
        u.soleil = Vec3::from(e.soleil).extend(e.jour.max(0.02));
        u.lumiere = Vec3::from(e.nuages_couleur).extend(0.0);
        u.ciel = Vec3::from(e.zenith).lerp(Vec3::from(e.horizon), 0.5).extend(3.0 / e.visibilite.max(500.0));
        u.horizon = Vec3::from(e.horizon).extend(u.horizon.w);
    }
    // Couche nuageuse de la météo (provisoire, avant le format v2 : base et sommet supposés).
    let (est, nord) = crate::ciel::repere(zone, g);
    let [ve, vn] = m.vent_ms();
    let vent = Vec2::new(ve * est[0] + vn * nord[0], ve * est[1] + vn * nord[1]);
    n.defile += vent * 2.0 * temps.delta_secs();
    n.defile = n.defile.map(|x| x.rem_euclid(9000.0 * 128.0));
    if nuages_volumetriques() {
        let couverture = f32::from(m.nuages) / 100.0;
        u.couche = Vec4::new(couverture, 900.0, 2300.0, 1.0);
        u.defile = (-n.defile).extend(0.0).extend(0.0);
    }

    // L'explosion dessinée.
    let det = dessinee(&n.detonations, n.horloge, n.centre);
    let mut souffle = crate::rendu::Souffle::default();
    let mut lumiere = None;
    if let Some(d) = det {
        let mut age = (n.horloge - d.debut) as f32;
        if !n.ages.is_empty() && age >= 0.0 {
            let k = ((age / n.facteur.max(1e-3)) / n.intervalle) as usize;
            age = n.ages[k.min(n.ages.len() - 1)];
        }
        if age >= 0.0 {
            let l = &d.lois;
            let xy = v.monde(d.pied);
            let sol = terrain.altitude(d.pied).unwrap_or(0.0);
            let pied = Vec3::new(xy[0], xy[1], sol);
            let nuage = l.nuage(age);
            let rb = l.rayon_boule(age);
            let kelvins = l.temperature(age);
            let eclat = crate::accessibilite::eclat(age, epilepsie);
            // Passage de la boule au tore, roulement (intégré seconde par seconde).
            let tore = smoothstep(4.0, 30.0, age);
            let mut roule = 0.0f32;
            let mut tt = 0.0f32;
            while tt < age {
                let pas = (age - tt).min(1.0);
                let a = l.nuage(tt);
                let b = l.nuage(tt + pas);
                roule += (b.centre - a.centre).max(0.0) / a.epaisseur.max(1.0) * 1.2;
                tt += pas;
            }
            // Jupe de poussière : avec le front tant qu'il soulève le sol, puis elle retombe.
            let front = l.front_au_sol(age);
            let jupe = front.min(d.poussiere);
            let passage = l.arrivee(d.poussiere);
            let poussiere = if age < passage { 1.0 } else { (-(age - passage) / 120.0).exp() }
                * smoothstep(0.0, 0.5, front / 200.0);
            // Nuage de condensation : par air humide, derrière le front, une ou deux secondes.
            let humidite = f32::from(m.humidite) / 100.0;
            let front_libre = l.front_libre(age);
            let tc = l.t_max() * 1.5;
            let condensation = ((humidite - 0.5) / 0.4).clamp(0.0, 1.0)
                * smoothstep(tc, tc * 2.0, age)
                * (1.0 - smoothstep(tc * 4.0, tc * 9.0, age));
            u.pied = pied.extend(age);
            // Grondement : à l'arrivée du choc à la caméra (distance au sol), une fois par explosion.
            let d_cam = Vec2::new(ct.translation.x - pied.x, ct.translation.y - pied.y).length();
            if n.entendue != Some(d.debut) && age >= l.arrivee(d_cam) && age < l.arrivee(d_cam) + 5.0 {
                n.entendue = Some(d.debut);
                let gain = crate::grondement::gain(d_cam)
                    * volumes_son.as_deref().copied().unwrap_or_default().gain(crate::options::Canal::Effets);
                let h = grondements.add(crate::grondement::Grondement {
                    kt: l.kt,
                    hauteur: l.hauteur,
                    distance: d_cam,
                    graine: d.debut.to_bits(),
                });
                commands.spawn((
                    AudioPlayer(h),
                    PlaybackSettings { volume: bevy::audio::Volume::Linear(gain), ..PlaybackSettings::DESPAWN },
                ));
                info!("P-27 : grondement à {:.1} km, {:.0} s après l'éclair", d_cam / 1000.0, age);
            }
            // Carte du relief et des feux : posée au début, refaite toutes les 2 s (tiles arrivées).
            let demi = d.feux.as_ref().map_or(16_000.0, |c| c.demi);
            let refaire = match n.carte {
                Some((debut, quand)) => debut != d.debut || n.horloge - quand > 2.0,
                None => true,
            };
            if refaire && let Some(mut img) = relief.as_ref().and_then(|r| images.get_mut(&r.0)) {
                let cote = crate::volumes::RELIEF as usize;
                let mut octets = Vec::with_capacity(cote * cote * 8);
                // Feux floutés (≈ 500 m) : les panaches voisins se fondent en une masse.
                let flou = d.feux.as_ref().map(|c| {
                    let part = |i: i64, j: i64| -> f32 {
                        let (i, j) = (i.clamp(0, c.n as i64 - 1) as usize, j.clamp(0, c.n as i64 - 1) as usize);
                        c.mailles[j * c.n + i][0]
                    };
                    let r = (500.0 / (2.0 * c.demi / c.n as f32)).ceil() as i64;
                    let mut f = vec![0.0f32; c.n * c.n];
                    for j in 0..c.n as i64 {
                        for i in 0..c.n as i64 {
                            let mut s = 0.0;
                            for dj in -r..=r {
                                for di in -r..=r {
                                    s += part(i + di, j + dj);
                                }
                            }
                            f[j as usize * c.n + i as usize] = s / ((2 * r + 1) * (2 * r + 1)) as f32;
                        }
                    }
                    f
                });
                for j in 0..cote {
                    for i in 0..cote {
                        let dx = ((i as f32 + 0.5) / cote as f32 * 2.0 - 1.0) * demi;
                        let dy = ((j as f32 + 0.5) / cote as f32 * 2.0 - 1.0) * demi;
                        let (feu, alt, floue) = match (&d.feux, &flou) {
                            (Some(c), Some(f)) => {
                                let ci = (((dx + c.demi) / (2.0 * c.demi)) * c.n as f32) as usize;
                                let cj = (((dy + c.demi) / (2.0 * c.demi)) * c.n as f32) as usize;
                                let k = cj.min(c.n - 1) * c.n + ci.min(c.n - 1);
                                let alt = terrain.altitude(d.pied.offset([dx, dy])).unwrap_or(c.mailles[k][1]);
                                (c.mailles[k][0], alt, f[k])
                            }
                            _ => (0.0, terrain.altitude(d.pied.offset([dx, dy])).unwrap_or(sol), 0.0),
                        };
                        for x in [alt, feu, floue, 0.0] {
                            octets.extend_from_slice(&demi_flottant(x).to_le_bytes());
                        }
                    }
                }
                img.data = Some(octets);
                n.carte = Some((d.debut, n.horloge));
            }
            let visibilite = e.map_or(20_000.0, |e| e.visibilite);
            // Fumée de l'éclair : là où la fluence dépasse environ 4 cal/cm².
            let mut r_eclair = 0.0f32;
            while r_eclair < 30_000.0
                && l.fluence(l.oblique(r_eclair), visibilite) / beta1_common::nucleaire::CAL_CM2 > 4.0
            {
                r_eclair += 100.0;
            }
            u.relief = Vec4::new(demi, if d.feux.is_some() { 1.0 } else { 0.0 }, r_eclair, 0.0);
            // Vent en altitude, avant le format v2 : celui du sol × 5 (profil du vent et courant d'altitude).
            u.vent_haut = (vent * 5.0).extend(0.0).extend(0.0);
            u.boule = Vec4::new(nuage.centre.min(l.hauteur + 0.3 * age * age), rb, kelvins, eclat);
            u.tore = Vec4::new(nuage.centre, nuage.rayon, nuage.epaisseur, nuage.etalement);
            u.colonne = Vec4::new(nuage.colonne, nuage.rayon_colonne, jupe, 80.0 + 0.06 * jupe);
            u.condensation = Vec4::new(front_libre, 0.12 * front_libre, condensation * 0.9, l.hauteur);
            u.roule = Vec4::new(roule, tore, poussiere, 1.0);
            u.boule.x = if age < 30.0 { l.hauteur + (nuage.centre - l.hauteur) } else { nuage.centre };

            // Éclairement à la caméra (lux) : puissance rayonnée × efficacité lumineuse.
            let centre = pied + Vec3::Z * u.boule.x;
            let dist = ct.translation.distance(centre).max(1.0);
            let flux = l.puissance_max() * l.puissance(age) * efficacite(kelvins);
            let eclairement = flux / (4.0 * std::f32::consts::PI * dist * dist);
            let reference = lux_soleil.max(50.0);
            let rapport = eclairement / reference;
            // 1 vers cent mille fois le soleil (au plus près, ou de nuit).
            let relatif = ((1.0 + rapport).log10() / 5.0).clamp(0.0, 1.0);
            // Part de la boule que voit la caméra : dans le cadre (marge comprise) et non cachée
            // par le relief (centre, haut et bas de la boule). Tout est refait à chaque image :
            // la caméra peut bouger pendant l'explosion.
            let c = clip_de_monde * centre.extend(1.0);
            let dans_cadre = if c.w > 0.0 {
                let ndc = c.xy() / c.w;
                1.0 - smoothstep(0.95, 1.35, ndc.x.abs().max(ndc.y.abs()))
            } else {
                0.0
            };
            let degagee = if dans_cadre > 0.0 {
                [0.0f32, 0.8, -0.8]
                    .iter()
                    .filter(|&&k| ligne_de_vue(v, &terrain, ct.translation, centre + Vec3::Z * k * rb))
                    .count() as f32
                    / 3.0
            } else {
                0.0
            };
            let vu = dans_cadre * degagee;
            // L'œil s'adapte à ce qu'il regarde : la boule (1 % de la scène à 850 fois le soleil),
            // ou, dos à elle, le paysage qu'elle éclaire (faces éclairées claires, ombres noires).
            let adapte_dos = 1.0 + 3.0 * (1.0 + rapport).log10();
            if !epilepsie {
                let face = 1.0 / (1.0 + rapport / 10.0);
                // Dos à la boule : l'œil se cale sur le sol qu'elle éclaire, en rasant (sinus de sa
                // hauteur vue d'ici) : sol éclairé à pleine luminosité, faces tournées vers elle
                // blanches, ombres noires.
                let sinus = ((centre.z - ct.translation.z) / dist).max(0.15);
                let dos = (1.0 / (1.0 + adapte_dos * sinus)).min(1.0);
                exposition_voulue = dos + (face - dos) * vu;
            }
            // Halo autour de la boule à l'écran, si elle est devant la caméra et dégagée.
            let halo = if c.w > 0.0 && !epilepsie {
                let ndc = c.xy() / c.w;
                u.eclair.z = ndc.x * 0.5 + 0.5;
                u.eclair.w = 0.5 - ndc.y * 0.5;
                0.9 * relatif * degagee
            } else {
                0.0
            };
            u.eclair.y = halo;
            n.age_avant = age;

            // Lumière ponctuelle, avec l'adaptation de l'œil : l'éclairement à la caméra est
            // ramené de `rapport` fois le soleil à 1 + 3 log10(1 + rapport) fois (850 fois à 13 km
            // au second maximum : environ 10 fois) ; la répartition dans la scène est gardée.
            // Mode épilepsie : trois fois le soleil au plus.
            let adapte = if epilepsie { (1.0 + rapport).min(3.0) } else { 1.0 + 3.0 * (1.0 + rapport).log10() };
            let lm = flux * eclat * (adapte / (1.0 + rapport)).min(1.0);
            if rapport > 0.02 {
                lumiere = Some((centre, lm, corps_noir(kelvins), rb, age < 20.0));
            }
            if std::env::var_os("LBDF_P27_JOURNAL").is_some() {
                info!(
                    "P-27 journal : âge {age:.2} s, distance {dist:.0} m, soleil {lux_soleil:.0} lx, éclairement {eclairement:.3e} lx \
                     (×{rapport:.0}), lumière {lm:.3e} lm, exposition voulue {exposition_voulue:.3}, actuelle {:.3}, vu {vu:.2}",
                    n.exposition
                );
            }

            // Table du souffle pour les arbres.
            souffle.pied = Vec4::new(pied.x, pied.y, age, 1.0);
            souffle.reglage = Vec4::new(TABLE, l.duree_negative(), 0.0, 0.0);
            for (k, ligne) in souffle.table.iter_mut().enumerate() {
                let r = (k as f32 / 63.0).powi(2) * TABLE;
                // Sous l'explosion, le souffle vient d'en haut : les arbres restent debout.
                let psi = l.surpression(r) / beta1_common::nucleaire::PSI;
                let abattus = if r < 0.6 * l.hauteur { 0.0 } else { part_abattue(psi) };
                // Vent de retour de la phase négative (acoustique linéaire), en partie entière.
                let retour =
                    (l.sous_pression(r) / (beta1_common::nucleaire::RHO0 * beta1_common::nucleaire::C0)).floor();
                *ligne = Vec4::new(l.arrivee(r), l.vent_crete(r), l.duree_positive(r), retour + abattus.min(0.999));
            }
        }
    }
    // Adaptation : l'exposition tombe d'un coup, remonte en quelques secondes.
    let dt = temps.delta_secs() * n.facteur.max(0.0);
    n.exposition = if exposition_voulue < n.exposition {
        exposition_voulue
    } else {
        n.exposition + (exposition_voulue - n.exposition) * (1.0 - (-dt / 1.5).exp())
    };
    u.eclair.x = n.exposition;
    // Reprojection : un pixel sur quatre recalculé par image, tout quand l'image change d'un coup
    // (premières images, éclair et boule qui grandit, saut de caméra ou recalage de l'origine).
    let saut = n.clip_avant.is_none_or(|(_, avant)| avant.distance(ct.translation) > 300.0);
    let rapide = u.pied.w >= 0.0 && u.pied.w < 3.0;
    let tout = n.images < 4 || saut || rapide || std::env::var_os("LBDF_P27_PLEIN").is_some();
    u.clip_avant = n.clip_avant.map_or(clip_de_monde, |(m, _)| m);
    u.image = Vec4::new(
        (n.images % 2) as f32,
        [0.0, 1.0, 2.0, 3.0][(n.images % 4) as usize],
        if tout { 1.0 } else { 0.0 },
        (n.images % 997) as f32,
    );
    n.images += 1;
    n.clip_avant = Some((clip_de_monde, ct.translation));
    u.lumiere.w = if u.pied.w >= 0.0 || (nuages_volumetriques() && u.couche.x > 0.01) { 1.0 } else { 0.0 };
    match vol {
        Some(mut vv) => *vv = u,
        None => {
            commands.entity(cam).insert(u);
        }
    }
    if let Some(h) = &terrain.mat_arbres
        && let Some(mut mat) = mats.get_mut(h)
        && (mat.extension.souffle.pied != souffle.pied || souffle.pied.w > 0.5)
    {
        mat.extension.souffle = souffle;
    }

    // Lumière de la boule de feu.
    match (lumiere, n.lumiere) {
        (Some((p, lm, couleur, rayon, ombres)), Some(ent)) => {
            if let Ok((mut pl, mut t)) = lumieres.get_mut(ent) {
                let ombres = ombres && std::env::var("LBDF_P27_OMBRES").map_or(true, |v| v != "0");
                if pl.shadow_maps_enabled != ombres {
                    pl.shadow_maps_enabled = ombres;
                }
                pl.intensity = lm;
                pl.color = Color::linear_rgb(couleur[0], couleur[1], couleur[2]);
                pl.radius = rayon;
                t.translation = p;
            }
        }
        (Some((p, lm, couleur, rayon, _)), None) => {
            let ombres = std::env::var("LBDF_P27_OMBRES").map_or(true, |v| v != "0");
            let e = commands
                .spawn((
                    PointLight {
                        color: Color::linear_rgb(couleur[0], couleur[1], couleur[2]),
                        intensity: lm,
                        range: 80_000.0,
                        radius: rayon,
                        shadow_maps_enabled: ombres,
                        shadow_map_near_z: 50.0,
                        shadow_depth_bias: 2.0,
                        shadow_normal_bias: 4.0,
                        ..default()
                    },
                    Transform::from_translation(p),
                    NotShadowCaster,
                ))
                .id();
            n.lumiere = Some(e);
        }
        (None, Some(ent)) => {
            commands.entity(ent).despawn();
            n.lumiere = None;
        }
        (None, None) => {}
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn efficacite_et_couleur() {
        assert!((efficacite(6600.0) - 93.0).abs() < 1.0);
        assert!(efficacite(2000.0) < 3.0);
        assert_eq!(efficacite(500.0), 0.0);
        let c = corps_noir(1800.0);
        assert!(c[0] > c[1] && c[1] > c[2], "rouge-orangé à 1 800 K");
    }
}
