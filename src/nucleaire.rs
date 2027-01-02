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
//!   phase négative ; abattus selon la tenue de leur essence, en attendant ceux que donne le serveur,
//!   [`crate::arbres`]).
//! - **Son** (`crate::grondement`) : rien avant l'arrivée du choc à la caméra (le son voyage avec
//!   lui), puis claquement, coup sourd, rugissement du vent et roulement des échos.
//! - **Mode épilepsie** : ni chute d'exposition (un noir soudain puis le retour compte aussi
//!   comme un éclair, WCAG 2.3.1), ni halo ; la lumière monte en une seconde et reste bornée à
//!   trois fois celle du soleil.
//!
//! Les explosions viennent du serveur ([`beta1_common::protocol::ServerMessage::Nucleaire`] : toutes celles de la
//! partie, chacune à son tick), qui simule le feu qu'elles allument.
//!
//! Plusieurs explosions à la fois (une salve de M51) : chacune a sa boule de feu, son champignon et son
//! grondement. La lumière et l'éblouissement sont ceux de la plus éclatante vue d'ici ; les effets au
//! sol (jupe de poussière, fumées, souffle sur les arbres), ceux de la plus proche de la vue parmi
//! celles de moins d'une minute, sinon parmi toutes ([`dessinees`]).
//!
//! Essais (locaux, sans le serveur) :
//! - `LBDF_P27=kt,x,y[,hauteur m[,délai s]]` : une explosion locale au point (x, y) en km
//!   Lambert-93, `délai` secondes après le chargement ;
//! - `LBDF_P27_TEMPS=facteur` : temps de l'explosion accéléré ou ralenti ;
//! - `LBDF_P27_AGES=a,b,c…` et `LBDF_P27_INTERVALLE=s` : l'âge fixé à `a`, puis `b`… toutes
//!   les `s` secondes (captures) ;
//! - `LBDF_P27_OMBRES=0` : lumière de la boule sans ombres ;
//! - `LBDF_P27_FEUX=fichier.bin` : carte des feux allumés et du relief autour du point zéro,
//!   écrite par `p27_allumage --raster` (en attendant que le serveur l'envoie) ;
//! - `LBDF_P27_CAMERA=sol` : caméra au sol pilotée par les commandes du jeu : l'œil au point
//!   visé (déplacements du jeu), le regard au cap de l'orbite, la hauteur du regard selon
//!   l'inclinaison de l'orbite (de −10° à +60°), l'œil d'autant plus haut que le zoom est loin ;
//! - `LBDF_P27_CAMERA=x,y,hauteur,cap,site` : caméra d'essai libre (la caméra du jeu regarde
//!   toujours un point du sol, jamais vers le haut) : œil en (x, y) km Lambert-93, à `hauteur` m
//!   au-dessus du relief, regard au cap `cap` (degrés, 0 = nord, sens horaire), `site` degrés
//!   au-dessus de l'horizon.

use crate::annonces::Annoncer;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::{Pos, TileId};
use beta1_common::nucleaire::{self, Explosion};

use crate::app::{CameraPrincipale, VueRes};
use crate::nombres::lisse;
use crate::rendu::Souffle;
use crate::state::StateRes;
use crate::terrain::Terrain;
use crate::volumes::{NUEES, Nuee, Volumes, demi_flottant};

/// Âge (s) au-delà duquel une explosion n'est plus dessinée (le nuage s'est dissipé).
const VIE: f32 = 3600.0;
/// Âge où le nuage a fini de monter (s) : le vent de cette hauteur le déporte.
const STABILISE: f32 = 900.0;
/// Temps (s) de ce vent que la tête parcourt au plus : elle penche, puis reste au-dessus de sa ville. Emportée sans fin,
/// elle finirait à soixante kilomètres de là.
const DERIVE: f32 = 300.0;
/// Part du vent que la tête prend au début.
const PRISE: f32 = 0.6;
/// La météo reçue est celle du centre de la vue : à moins de cette distance (m) d'une explosion, c'est aussi la sienne.
const MEME_VENT: f32 = 10_000.0;
/// Ce qui reste d'un champignon vu de dessus, quand on vise ce qu'il cache.
const VOILE: f32 = 0.015;
/// Surpression de crête (psi) que porte la table du souffle, au plus : bien plus qu'il n'en faut pour
/// abattre tous les arbres (`arbres.wesl`).
const PSI_MAX: f32 = 32.0;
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
/// Niveau de la carte de fond lu (pixel de 128 m, préchargé partout).
const NIVEAU_CARTE: u32 = 5;

impl CarteFeux {
    /// Allumage recalculé par le client (C-07) depuis la carte de fond préchargée (une classe par
    /// pixel de 128 m) : par maille, la part de végétation allumée attendue selon la fluence, le
    /// seuil du couvert (bois, lande ; ceux du `catalogue`), le facteur d'humidité et la visibilité (m) que donne le
    /// serveur avec l'explosion ; et l'altitude.
    pub fn recalculer(
        lois: &Explosion,
        pied: Pos,
        catalogue: &Catalogue,
        (humide, visibilite): (f32, f32),
        tuile: impl Fn(TileId) -> Option<std::sync::Arc<beta1_common::carte::Tuile>>,
    ) -> Option<CarteFeux> {
        use beta1_common::allumage::{SIGMA, phi, seuil};
        use beta1_common::carte::{BOIS, H, N, PRE};
        use beta1_common::tile::codes::{VEGETATION, code};
        let (n, demi) = (MAILLES_FEUX, DEMI_FEUX);
        // Médiane (cal/cm²) et part de la maille que couvre sa végétation ; rien ne brûle sans combustible au catalogue.
        let couvert = |vegetation: &str, part: f32| {
            let combustible =
                catalogue.combustible_de(code(VEGETATION, vegetation)).and_then(|c| catalogue.combustible(c));
            combustible.map_or((1.0, 0.0), |c| (seuil(c.seuils_allumage, lois.kt) * humide, part))
        };
        let (bois, lande) = (couvert("Forêt fermée mixte", 0.85), couvert("Lande ligneuse", 0.3));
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
                    BOIS => bois,
                    PRE => lande,
                    _ => (1.0, 0.0),
                };
                let mut feu = 0.0;
                if part > 0.0 {
                    let q = lois.fluence(lois.oblique(dx.hypot(dy)), visibilite) / beta1_common::nucleaire::CAL_CM2;
                    feu = part * phi((q.max(1e-6).ln() - s.ln()) / SIGMA);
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
    /// Son grondement est arrivé à la caméra.
    entendue: bool,
    /// Vent (m/s, repère de la grille) à la hauteur de son nuage, et à quelle distance d'elle (m) il a été relevé.
    vent: Vec2,
    releve: f32,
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
        Detonation {
            lois,
            pied,
            debut,
            poussiere: a,
            feux: feux.map(std::sync::Arc::new),
            tick: None,
            entendue: false,
            vent: Vec2::ZERO,
            releve: f32::INFINITY,
        }
    }

    /// Relève son vent quand la vue, à `distance` m d'elle, n'en a jamais été aussi près : sans cela, déplacer la carte
    /// changerait le vent, et le nuage suivrait la vue.
    fn relever(&mut self, distance: f32, vent: Vec2) {
        if distance <= self.releve.max(MEME_VENT) || self.vent == Vec2::ZERO {
            (self.vent, self.releve) = (vent, distance);
        }
    }

    /// De combien ce vent a déporté sa tête, à l'âge `age` (m).
    fn derive(&self, age: f32) -> Vec2 {
        self.vent * DERIVE * (1.0 - (-PRISE * age / DERIVE).exp())
    }
}

/// Ce qu'on voit de la matière du champignon `q` (0 à 1) : une fois le spectacle passé, il s'efface tout entier quand on
/// vise d'en haut ce qu'il cache (`foyer` : le point visé, puis sa distance à la caméra) ; de très haut, il ne cache
/// presque rien et reste.
fn montree(q: &Nuee, camera: Vec3, foyer: Vec4) -> f32 {
    let distance = foyer.z.max(1.0);
    let rayon = (q.tore.y + q.tore.z) * (1.0 + 0.6 * q.tore.w);
    let ecart = (q.pied.xy() + q.vent.xy()).distance(foyer.xy()).min(q.pied.xy().distance(foyer.xy()));
    let dessous = 1.0 - lisse(0.8, 1.6, ecart / rayon.max(1.0));
    let plongee = lisse(0.4, 0.8, (camera.z - q.pied.z) / distance);
    let grand = lisse(0.08, 0.2, rayon / distance);
    1.0 - (1.0 - VOILE) * dessous * plongee * grand * lisse(150.0, 400.0, q.pied.w)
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
    /// Lumière de la boule de feu.
    lumiere: Option<Entity>,
    /// Exposition de la scène (1 : normale ; l'œil adapté à la boule de feu : bien moins).
    exposition: f32,
    /// Carte du relief et des feux posée : début de l'explosion, horloge de la dernière mise à jour.
    carte: Option<(f64, f64)>,
    /// Reprojection : images faites, matrice monde → clip et position de la caméra de la précédente.
    images: u64,
    clip_avant: Option<(Mat4, Vec3)>,
    /// Explosions du serveur déjà posées.
    recues: usize,
    /// Centre de la vue : les explosions se rangent de la plus proche à la plus lointaine.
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
            lumiere: None,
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

impl Nucleaire {
    /// Âge d'une explosion (s), négatif avant elle ; imposé pour les captures (`LBDF_P27_AGES`).
    fn age(&self, d: &Detonation) -> f32 {
        let age = (self.horloge - d.debut) as f32;
        if self.ages.is_empty() || age < 0.0 {
            return age;
        }
        let k = ((age / self.facteur.max(1e-3)) / self.intervalle) as usize;
        self.ages[k.min(self.ages.len() - 1)]
    }

    /// Règle la passe d'une image : ce qu'elle recalcule, ce qu'elle reprend de l'image d'avant. `clip` : matrice monde
    /// → clip ; `camera` : où est l'œil (repère du rendu).
    fn reprojeter(&mut self, u: &mut Volumes, clip: Mat4, camera: Vec3) {
        // Reprojection : un pixel sur quatre recalculé par image, tout quand l'image change d'un coup
        // (premières images, éclair et boule qui grandit, saut de caméra ou recalage de l'origine).
        let saut = self.clip_avant.is_none_or(|(_, avant)| avant.distance(camera) > 300.0);
        let rapide = u.nuees.iter().filter_map(Nuee::age).any(|age| age < 3.0);
        let tout = self.images < 4 || saut || rapide || std::env::var_os("LBDF_P27_PLEIN").is_some();
        u.clip_avant = self.clip_avant.map_or(clip, |(m, _)| m);
        u.image = Vec4::new(
            (self.images % 2) as f32,
            [0.0, 1.0, 2.0, 3.0][(self.images % 4) as usize],
            if tout { 1.0 } else { 0.0 },
            (self.images % 997) as f32,
        );
        self.images += 1;
        self.clip_avant = Some((clip, camera));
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
                camera_essai.in_set(crate::etapes::EtapeImage::Scene).before(crate::ciel_rendu::appliquer),
                (declencher, animer)
                    .chain()
                    .before(crate::volumes::Reception)
                    .after(camera_essai)
                    .in_set(crate::etapes::EtapeImage::Scene)
                    .after(crate::etapes::EtapeImage::Modeles),
            ),
        );
    }
}

/// Les explosions à dessiner, au plus [`NUEES`] : celles qui ont eu lieu et vivent encore, celles de moins
/// d'une minute d'abord, puis de la plus proche de la vue à la plus lointaine.
fn dessinees(detonations: &[Detonation], horloge: f64, centre: Option<Pos>) -> Vec<&Detonation> {
    let age = |d: &Detonation| horloge - d.debut;
    let mut vivantes: Vec<(bool, f32, &Detonation)> = detonations
        .iter()
        .filter(|d| (0.0..f64::from(VIE)).contains(&age(d)))
        .map(|d| (age(d) >= 60.0, centre.map_or(0.0, |c| c.distance(d.pied)), d))
        .collect();
    vivantes.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    vivantes.truncate(NUEES);
    vivantes.into_iter().map(|v| v.2).collect()
}

#[allow(clippy::too_many_arguments)]
fn declencher(
    temps: Res<Time>,
    state: Res<StateRes>,
    chargement: Res<crate::chargement::ChargementRes>,
    vue: Res<VueRes>,
    mut toast: MessageWriter<crate::annonces::Annonce>,
    carte_res: Res<crate::carte::tuiles::CarteRes>,
    (ex, jeu): (Res<crate::app::Extrapolees>, Res<crate::state::TempsDuJeu>),
    mut n: ResMut<Nucleaire>,
) {
    // Carte des feux recalculée par le client, sauf si `LBDF_P27_FEUX` en donne une.
    let carte_feux = |d: &mut Detonation, air: (f32, f32)| {
        if let (None, Some(catalogue)) = (&d.feux, &state.0.catalogue) {
            let decodees = std::cell::RefCell::new(std::collections::BTreeMap::new());
            let tuile = |t: TileId| {
                let (x, y) = beta1_common::carte::coin(t.ix, t.iy, NIVEAU_CARTE);
                decodees
                    .borrow_mut()
                    .entry((x, y))
                    .or_insert_with(|| {
                        crate::carte::tuiles::tuile_prechargee(&carte_res, NIVEAU_CARTE, t).map(std::sync::Arc::new)
                    })
                    .clone()
            };
            d.feux = CarteFeux::recalculer(&d.lois, d.pied, catalogue, air, tuile).map(std::sync::Arc::new);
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
            // L'air de l'explosion, pas celui d'où l'on regarde : les mêmes feux que le serveur.
            carte_feux(&mut d, (e.humide, e.visibilite));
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
            let voulu = h - (serveur - crate::horloge::secondes(tick));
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

/// Part de la boule qui est dans le cadre (marge comprise), d'après son centre en coordonnées de clip.
fn cadrage(clip: Vec4) -> f32 {
    if clip.w <= 0.0 {
        return 0.0;
    }
    let ndc = clip.xy() / clip.w;
    1.0 - lisse(0.95, 1.35, ndc.x.abs().max(ndc.y.abs()))
}

/// Exposition de l'œil, qui s'adapte à ce qu'il regarde : la boule (1 % de la scène à 850 fois le soleil), ou, dos à
/// elle, le paysage qu'elle éclaire (faces éclairées claires, ombres noires). `rapport` : éclairement de la boule sur
/// celui du soleil ; `sinus` de sa hauteur vue d'ici ; `vu` : part de la boule que l'on voit.
fn exposition(rapport: f32, sinus: f32, vu: f32) -> f32 {
    let face = 1.0 / (1.0 + rapport / 10.0);
    // Dos à la boule : l'œil se cale sur le sol qu'elle éclaire, en rasant : sol éclairé à pleine luminosité, faces
    // tournées vers elle blanches, ombres noires.
    let dos = (1.0 / (1.0 + (1.0 + 3.0 * (1.0 + rapport).log10()) * sinus.max(0.15))).min(1.0);
    dos + (face - dos) * vu
}

/// Part de la boule que le relief ne cache pas à la caméra : son centre, son haut et son bas.
fn degagement(v: &crate::vue::Vue, terrain: &Terrain, camera: Vec3, centre: Vec3, rayon: f32) -> f32 {
    let vus = [0.0f32, 0.8, -0.8].iter().filter(|&&k| ligne_de_vue(v, terrain, camera, centre + Vec3::Z * k * rayon));
    vus.count() as f32 / 3.0
}

/// Forme de l'explosion à l'âge `age` (s) : boule, tore, colonne, jupe de poussière, nuage de condensation ;
/// `pied` : son point zéro (repère du rendu), `humidite` de 0 à 1, `eclat` : ce que le mode épilepsie en laisse.
fn former(d: &Detonation, age: f32, pied: Vec3, humidite: f32, eclat: f32) -> Nuee {
    let l = &d.lois;
    let nuage = l.nuage(age);
    // Passage de la boule au tore, roulement (intégré à pas croissants, jusqu'à ce que le nuage ne monte plus).
    let tore = lisse(4.0, 30.0, age);
    let mut roule = 0.0f32;
    let (mut t, fin) = (0.0f32, age.min(STABILISE));
    while t < fin {
        let pas = (fin - t).min((t / 20.0).max(1.0));
        let (a, b) = (l.nuage(t), l.nuage(t + pas));
        roule += (b.centre - a.centre).max(0.0) / a.epaisseur.max(1.0) * 1.2;
        t += pas;
    }
    // Jupe de poussière : avec le front tant qu'il soulève le sol, puis elle retombe.
    let front = l.front_au_sol(age);
    let jupe = front.min(d.poussiere);
    let passage = l.arrivee(d.poussiere);
    let retombee = if age < passage { 1.0 } else { (-(age - passage) / 120.0).exp() };
    let poussiere = retombee * lisse(0.0, 0.5, front / 200.0);
    // Nuage de condensation : par air humide, derrière le front, une ou deux secondes.
    let front_libre = l.front_libre(age);
    let tc = l.t_max() * 1.5;
    let condensation =
        ((humidite - 0.5) / 0.4).clamp(0.0, 1.0) * lisse(tc, tc * 2.0, age) * (1.0 - lisse(tc * 4.0, tc * 9.0, age));
    Nuee {
        pied: pied.extend(age),
        boule: Vec4::new(nuage.centre, l.rayon_boule(age), l.temperature(age), eclat),
        tore: Vec4::new(nuage.centre, nuage.rayon, nuage.epaisseur, nuage.etalement),
        colonne: Vec4::new(nuage.colonne, nuage.rayon_colonne, jupe, 80.0 + 0.06 * jupe),
        condensation: Vec4::new(front_libre, 0.12 * front_libre, condensation * 0.9, l.hauteur),
        roule: Vec4::new(roule, tore, poussiere, 1.0),
        vent: d.derive(age).extend(1.0).extend(0.0),
    }
}

/// Rayon (m) où l'éclair fait fumer le sol : là où la fluence dépasse environ 4 cal/cm².
fn rayon_fumant(l: &Explosion, visibilite: f32) -> f32 {
    let mut r = 0.0f32;
    while r < 30_000.0 && l.fluence(l.oblique(r), visibilite) / beta1_common::nucleaire::CAL_CM2 > 4.0 {
        r += 100.0;
    }
    r
}

/// Fait entendre les explosions dont le choc arrive à la caméra (distance au sol), une fois chacune.
fn entendre(
    commands: &mut Commands,
    grondements: &mut Assets<crate::grondement::Grondement>,
    n: &mut Nucleaire,
    v: &crate::vue::Vue,
    camera: Vec3,
    volume: f32,
) {
    let ages: Vec<f32> = n.detonations.iter().map(|d| n.age(d)).collect();
    for (d, age) in n.detonations.iter_mut().zip(ages) {
        if d.entendue || !(0.0..VIE).contains(&age) {
            continue;
        }
        let distance = camera.xy().distance(Vec2::from(v.monde(d.pied)));
        let arrivee = d.lois.arrivee(distance);
        if (arrivee..arrivee + 5.0).contains(&age) {
            d.entendue = true;
            gronder(commands, grondements, d, distance, volume);
        }
    }
}

/// Fait entendre le grondement d'une explosion à `distance` (m) d'elle, au sol.
fn gronder(
    commands: &mut Commands,
    grondements: &mut Assets<crate::grondement::Grondement>,
    d: &Detonation,
    distance: f32,
    volume: f32,
) {
    let son = grondements.add(crate::grondement::Grondement {
        kt: d.lois.kt,
        hauteur: d.lois.hauteur,
        distance,
        graine: d.debut.to_bits(),
    });
    let gain = crate::grondement::gain(distance) * volume;
    commands.spawn((
        AudioPlayer(son),
        PlaybackSettings { volume: bevy::audio::Volume::Linear(gain), ..PlaybackSettings::DESPAWN },
    ));
    info!("P-27 : grondement à {:.1} km", distance / 1000.0);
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

/// Une boule de feu, vue de la caméra.
struct Boule {
    centre: Vec3,
    /// Rayon (m), température (K), éclat que lui laisse le mode épilepsie, âge (s).
    rayon: f32,
    kelvins: f32,
    eclat: f32,
    age: f32,
    /// Distance à la caméra (m).
    distance: f32,
    /// Lumière visible qu'elle rayonne (lm), et ce qui en arrive à la caméra (lux).
    flux: f32,
    eclairement: f32,
}

impl Boule {
    fn new(l: &Explosion, q: &Nuee, camera: Vec3) -> Boule {
        let (age, kelvins) = (q.pied.w, q.boule.z);
        let centre = q.pied.truncate() + Vec3::Z * q.boule.x;
        let distance = camera.distance(centre).max(1.0);
        // Puissance rayonnée × efficacité lumineuse.
        let flux = l.puissance_max() * l.puissance(age) * efficacite(kelvins);
        let eclairement = flux / (4.0 * std::f32::consts::PI * distance * distance);
        Boule { centre, rayon: q.boule.y, kelvins, eclat: q.boule.w, age, distance, flux, eclairement }
    }
}

/// Ce qu'une boule de feu fait à l'œil et au paysage.
struct Eblouissement {
    /// Exposition que l'œil veut (1 : normale).
    exposition: f32,
    /// Halo autour de la boule : force (0 à 1), position à l'écran (uv).
    halo: Vec3,
    /// Sa lumière, si elle compte à côté de celle du jour.
    lumiere: Option<LumiereBoule>,
}

/// L'éblouissement de la boule `b` pour la caméra en `camera`, de matrice monde → clip `clip`, sous un soleil de
/// `lux_soleil`. Tout est refait à chaque image : la caméra peut bouger pendant l'explosion.
fn eblouir(
    b: &Boule,
    v: &crate::vue::Vue,
    terrain: &Terrain,
    (camera, clip): (Vec3, Mat4),
    lux_soleil: f32,
    epilepsie: bool,
) -> Eblouissement {
    let rapport = b.eclairement / lux_soleil.max(50.0);
    // Part de la boule que voit la caméra : dans le cadre (marge comprise) et non cachée
    // par le relief (centre, haut et bas de la boule).
    let c = clip * b.centre.extend(1.0);
    let dans_cadre = cadrage(c);
    let degagee = if dans_cadre > 0.0 { degagement(v, terrain, camera, b.centre, b.rayon) } else { 0.0 };
    let vu = dans_cadre * degagee;
    let mut x = Eblouissement { exposition: 1.0, halo: Vec3::ZERO, lumiere: None };
    if !epilepsie {
        x.exposition = exposition(rapport, (b.centre.z - camera.z) / b.distance, vu);
        // Halo autour de la boule à l'écran, si elle est devant la caméra et dégagée ; entier vers cent
        // mille fois le soleil (au plus près, ou de nuit).
        if c.w > 0.0 {
            let ndc = c.xy() / c.w;
            let relatif = ((1.0 + rapport).log10() / 5.0).clamp(0.0, 1.0);
            x.halo = Vec3::new(0.9 * relatif * degagee, ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        }
    }
    // Lumière ponctuelle, avec l'adaptation de l'œil : l'éclairement à la caméra est
    // ramené de `rapport` fois le soleil à 1 + 3 log10(1 + rapport) fois (850 fois à 13 km
    // au second maximum : environ 10 fois) ; la répartition dans la scène est gardée.
    // Mode épilepsie : trois fois le soleil au plus.
    let adapte = if epilepsie { (1.0 + rapport).min(3.0) } else { 1.0 + 3.0 * (1.0 + rapport).log10() };
    let lm = b.flux * b.eclat * (adapte / (1.0 + rapport)).min(1.0);
    if rapport > 0.02 {
        x.lumiere = Some((b.centre, lm, corps_noir(b.kelvins), b.rayon, b.age < 20.0));
    }
    if std::env::var_os("LBDF_P27_JOURNAL").is_some() {
        info!(
            "P-27 journal : âge {:.2} s, distance {:.0} m, soleil {lux_soleil:.0} lx, éclairement {:.3e} lx \
             (×{rapport:.0}), lumière {lm:.3e} lm, exposition voulue {:.3}, vu {vu:.2}",
            b.age, b.distance, b.eclairement, x.exposition
        );
    }
    x
}

/// Ce qui fait la lumière du ciel, avec l'heure et la météo, et ce qui y monte.
type DuCiel<'w> = (
    Res<'w, crate::nuages::Nuages>,
    Res<'w, crate::ciel_rendu::HeureImposee>,
    Res<'w, crate::orages::Foudre>,
    Res<'w, crate::panaches::Panaches>,
);

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn animer(
    mut commands: Commands,
    (temps, acces): (Res<Time>, Res<crate::accessibilite::Accessibilite>),
    state: Res<StateRes>,
    vue: Res<VueRes>,
    terrain: Res<Terrain>,
    mut n: ResMut<Nucleaire>,
    cameras: Query<(&Transform, &Projection), With<CameraPrincipale>>,
    mut dessiner: MessageWriter<crate::volumes::Dessiner>,
    mut lumieres: Query<(&mut PointLight, &mut Transform), Without<CameraPrincipale>>,
    mut mats: ResMut<Assets<crate::rendu::MatArbre>>,
    relief: Option<Res<crate::volumes::ReliefVolumes>>,
    mut images: ResMut<Assets<Image>>,
    (nuages, imposee, foudre, panaches): DuCiel,
    (mut grondements, volumes_son): (
        ResMut<Assets<crate::grondement::Grondement>>,
        Option<Res<crate::options::Volumes>>,
    ),
) {
    let n = &mut *n;
    let Some(v) = &vue.0 else { return };
    let Ok((ct, proj)) = cameras.single() else { return };
    let s = &state.0;
    let m = s.meteo;
    // Éclairage du ciel de l'heure (mêmes couleurs que le ciel et les nuages du dôme).
    let Some(g) = beta1_common::geodesie::geo_de(v.centre) else { return };
    let zone = v.centre.tile.zone();
    let e = crate::ciel_rendu::eclairage(s, v.centre, &imposee, &foudre);

    let (mut u, clip_de_monde) = Volumes::du_ciel(ct, proj, temps.elapsed_secs_wrapped(), e.as_ref());
    let lux_soleil = e.map_or(10_000.0, |e| e.lux);
    nuages.poser(&mut u, v, e.as_ref().map_or(0.0, |e| e.jour));
    foudre.poser(&mut u, v);

    let camera = ct.translation;
    let volume = volumes_son.as_deref().copied().unwrap_or_default().gain(crate::options::Canal::Effets);
    entendre(&mut commands, &mut grondements, n, v, camera, volume);
    // Le vent là où leur nuage se stabilise.
    let (est, nord) = crate::ciel::repere(zone, g);
    for d in &mut n.detonations {
        let [ve, vn] = m.vent_a(d.lois.nuage(STABILISE).centre);
        d.relever(v.centre.distance(d.pied), Vec2::from(est) * ve + Vec2::from(nord) * vn);
    }
    // Les explosions dessinées, et la plus éclatante vue d'ici.
    let dets = dessinees(&n.detonations, n.horloge, n.centre);
    let mut boule: Option<Boule> = None;
    for (d, q) in dets.iter().zip(&mut u.nuees) {
        let age = n.age(d);
        let pied = Vec2::from(v.monde(d.pied)).extend(terrain.altitude(d.pied).unwrap_or(0.0));
        let eclat = crate::accessibilite::eclat(age, acces.epilepsie);
        *q = former(d, age, pied, f32::from(m.humidite) / 100.0, eclat);
        q.vent.z = montree(q, camera, u.foyer);
        let b = Boule::new(&d.lois, q, camera);
        if boule.as_ref().is_none_or(|x| x.eclairement < b.eclairement) {
            boule = Some(b);
        }
    }
    let mut souffle = Souffle::default();
    if let Some(d) = dets.first() {
        let (l, pied) = (&d.lois, u.nuees[0].pied);
        // Carte du relief et des feux : posée au début, refaite toutes les 2 s (tiles arrivées).
        let demi = d.feux.as_ref().map_or(16_000.0, |c| c.demi);
        let refaire = n.carte.is_none_or(|(debut, quand)| debut != d.debut || n.horloge - quand > 2.0);
        if refaire && let Some(mut img) = relief.as_ref().and_then(|r| images.get_mut(&r.0)) {
            img.data = Some(carte_du_relief(d, demi, pied.z, &terrain));
            n.carte = Some((d.debut, n.horloge));
        }
        let visibilite = e.map_or(20_000.0, |e| e.visibilite);
        u.relief = Vec4::new(demi, if d.feux.is_some() { 1.0 } else { 0.0 }, rayon_fumant(l, visibilite), 0.0);
        u.vent_haut = d.vent.extend(0.0).extend(0.0);
        souffle = souffle_sur_les_arbres(l, pied.truncate(), pied.w);
    }
    let vue_de = boule.map(|b| eblouir(&b, v, &terrain, (camera, clip_de_monde), lux_soleil, acces.epilepsie));
    let (exposition_voulue, halo) = vue_de.as_ref().map_or((1.0, Vec3::ZERO), |x| (x.exposition, x.halo));
    let lumiere = vue_de.and_then(|x| x.lumiere);
    // Adaptation : l'exposition tombe d'un coup, remonte en quelques secondes.
    let dt = temps.delta_secs() * n.facteur.max(0.0);
    n.exposition = if exposition_voulue < n.exposition {
        exposition_voulue
    } else {
        n.exposition + (exposition_voulue - n.exposition) * (1.0 - (-dt / 1.5).exp())
    };
    u.eclair = Vec4::new(n.exposition, halo.x, halo.y, halo.z);
    n.reprojeter(&mut u, clip_de_monde, camera);
    panaches.poser(&mut u, v);
    u.allumer();
    dessiner.write(crate::volumes::Dessiner(u));
    if let Some(h) = &terrain.mat_arbres
        && let Some(mut mat) = mats.get_mut(h)
        && (mat.extension.souffle.pied != souffle.pied || souffle.pied.w > 0.5)
    {
        mat.extension.souffle = souffle;
    }

    eclairer(&mut commands, &mut lumieres, &mut n.lumiere, lumiere);
}

/// Lumière de la boule de feu : où elle est, sa puissance (lm), sa couleur, son rayon (m), et si elle porte des ombres.
type LumiereBoule = (Vec3, f32, [f32; 3], f32, bool);

/// Pose, suit ou retire la lumière de la boule de feu.
fn eclairer(
    commands: &mut Commands,
    lumieres: &mut Query<(&mut PointLight, &mut Transform), Without<CameraPrincipale>>,
    posee: &mut Option<Entity>,
    voulue: Option<LumiereBoule>,
) {
    let Some((p, lm, [r, g, b], rayon, ombres)) = voulue else {
        if let Some(e) = posee.take() {
            commands.entity(e).despawn();
        }
        return;
    };
    let permises = std::env::var("LBDF_P27_OMBRES").map_or(true, |v| v != "0");
    let couleur = Color::linear_rgb(r, g, b);
    let Some(e) = *posee else {
        let lumiere = PointLight {
            color: couleur,
            intensity: lm,
            range: 80_000.0,
            radius: rayon,
            shadow_maps_enabled: permises,
            shadow_map_near_z: 50.0,
            shadow_depth_bias: 2.0,
            shadow_normal_bias: 4.0,
            ..default()
        };
        *posee = Some(commands.spawn((lumiere, Transform::from_translation(p), NotShadowCaster)).id());
        return;
    };
    if let Ok((mut pl, mut t)) = lumieres.get_mut(e) {
        if pl.shadow_maps_enabled != (ombres && permises) {
            pl.shadow_maps_enabled = ombres && permises;
        }
        (pl.intensity, pl.color, pl.radius) = (lm, couleur, rayon);
        t.translation = p;
    }
}

/// Image du relief et des feux à moins de `demi` m du point zéro, pour les volumes : altitude (`sol` où elle est
/// inconnue), part allumée, part allumée floutée, en demi-flottants.
fn carte_du_relief(d: &Detonation, demi: f32, sol: f32, terrain: &Terrain) -> Vec<u8> {
    let cote = crate::volumes::RELIEF as usize;
    let feux = d.feux.as_deref().map(|c| (c, floutee(c)));
    let mut octets = Vec::with_capacity(cote * cote * 8);
    for j in 0..cote {
        for i in 0..cote {
            let dx = ((i as f32 + 0.5) / cote as f32 * 2.0 - 1.0) * demi;
            let dy = ((j as f32 + 0.5) / cote as f32 * 2.0 - 1.0) * demi;
            let altitude = terrain.altitude(d.pied.offset([dx, dy]));
            let (feu, alt, floue) = match &feux {
                Some((c, f)) => {
                    let ci = (((dx + c.demi) / (2.0 * c.demi)) * c.n as f32) as usize;
                    let cj = (((dy + c.demi) / (2.0 * c.demi)) * c.n as f32) as usize;
                    let k = cj.min(c.n - 1) * c.n + ci.min(c.n - 1);
                    (c.mailles[k][0], altitude.unwrap_or(c.mailles[k][1]), f[k])
                }
                None => (0.0, altitude.unwrap_or(sol), 0.0),
            };
            for x in [alt, feu, floue, 0.0] {
                octets.extend_from_slice(&demi_flottant(x).to_le_bytes());
            }
        }
    }
    octets
}

/// Part allumée de chaque maille, floutée sur 500 m environ : les panaches voisins se fondent en une masse.
fn floutee(c: &CarteFeux) -> Vec<f32> {
    let cote = c.n as i64;
    let part = |i: i64, j: i64| c.mailles[(j.clamp(0, cote - 1) * cote + i.clamp(0, cote - 1)) as usize][0];
    let r = (500.0 / (2.0 * c.demi / c.n as f32)).ceil() as i64;
    let autour = |i: i64, j: i64| -> f32 {
        (-r..=r).flat_map(|dj| (-r..=r).map(move |di| (di, dj))).map(|(di, dj)| part(i + di, j + dj)).sum()
    };
    let total = ((2 * r + 1) * (2 * r + 1)) as f32;
    (0..cote * cote).map(|k| autour(k % cote, k / cote) / total).collect()
}

/// Table du souffle pour `arbres.wesl` : explosion de lois `l`, d'`age` secondes, de point zéro `pied`
/// (repère du rendu).
fn souffle_sur_les_arbres(l: &Explosion, pied: Vec3, age: f32) -> Souffle {
    // Sous l'explosion, le souffle vient d'en haut : les arbres restent debout.
    let debout = beta1_common::arbres::PART_DEBOUT * l.hauteur;
    let ligne = |k: usize| {
        let r = (k as f32 / 63.0).powi(2) * TABLE;
        // Vent de retour de la phase négative (acoustique linéaire), en partie entière ; surpression de
        // crête en partie décimale.
        let retour = (l.sous_pression(r) / (nucleaire::RHO0 * nucleaire::C0)).floor();
        let crete = (l.surpression(r) / nucleaire::PSI / PSI_MAX).min(0.999);
        Vec4::new(l.arrivee(r), l.vent_crete(r), l.duree_positive(r), retour + crete)
    };
    Souffle {
        pied: Vec4::new(pied.x, pied.y, age, 1.0),
        reglage: Vec4::new(TABLE, l.duree_negative(), debout, PSI_MAX),
        table: std::array::from_fn(ligne),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les feux de la carte suivent les seuils du catalogue et l'air que donne le serveur avec l'explosion, par les lois
    /// du commun.
    #[test]
    fn les_feux_suivent_le_catalogue_et_l_air_de_l_explosion() {
        use beta1_common::allumage::{SIGMA, phi, seuil};
        use beta1_common::carte::{BOIS, PRE, Tuile};
        use beta1_common::catalogue::TypeCombustible;
        use beta1_common::tile::codes::{VEGETATION, code};
        let pied = Pos { tile: TileId { ix: 150, iy: 6840 }, local: [0.0; 2] };
        let lois = Explosion::new(1.0, 220.0);
        let combustible = |vegetation: &str, seuils_allumage| TypeCombustible {
            id: format!("vegetation-{}", code(VEGETATION, vegetation)),
            vegetation: code(VEGETATION, vegetation),
            vitesse: 1.0,
            duree: 60.0,
            facteur_vent: 0.3,
            humidite_extinction: 90.0,
            seuils_allumage,
        };
        // Part allumée au point zéro, couvert de la classe `classe`.
        let feu = |combustibles: Vec<TypeCombustible>, classe: u8, air: (f32, f32)| {
            let contenu = crate::commandement::tests::contenu();
            let c = Catalogue::new(beta1_common::catalogue::Contenu { combustibles, ..contenu }).unwrap();
            let mut t = Tuile::vide();
            t.classe.fill(classe);
            let t = std::sync::Arc::new(t);
            let x = CarteFeux::recalculer(&lois, pied, &c, air, |_| Some(t.clone())).unwrap();
            // La maille au nord-est du point zéro.
            x.mailles[x.n / 2 * x.n + x.n / 2][0]
        };
        let d = DEMI_FEUX / MAILLES_FEUX as f32;
        let attendu = |seuils, (humide, visibilite): (f32, f32), part: f32| {
            let q = lois.fluence(lois.oblique(d.hypot(d)), visibilite) / nucleaire::CAL_CM2;
            part * phi((q.ln() - (seuil(seuils, lois.kt) * humide).ln()) / SIGMA)
        };
        let (foret, lande) = ([60.0, 70.0], [90.0, 95.0]);
        let tous = || vec![combustible("Forêt fermée mixte", foret), combustible("Lande ligneuse", lande)];
        for air in [(1.0, 20_000.0), (1.8, 2_000.0)] {
            assert!((feu(tous(), BOIS, air) - attendu(foret, air, 0.85)).abs() < 1e-4, "{air:?}");
            assert!((feu(tous(), PRE, air) - attendu(lande, air, 0.3)).abs() < 1e-4, "{air:?}");
        }
        assert!(feu(tous(), BOIS, (1.0, 20_000.0)) > feu(tous(), BOIS, (1.8, 2_000.0)));
        assert_eq!(feu(Vec::new(), BOIS, (1.0, 20_000.0)), 0.0, "pas de combustible : rien ne brûle");
    }

    #[test]
    fn table_du_souffle_des_arbres() {
        let l = Explosion::new(300.0, 1500.0);
        let s = souffle_sur_les_arbres(&l, Vec3::new(10.0, 20.0, 5.0), 3.0);
        assert_eq!((s.pied, s.reglage.x), (Vec4::new(10.0, 20.0, 3.0, 1.0), TABLE));
        assert!((s.reglage.z - 900.0).abs() < 0.01, "debout sous 0,6 fois la hauteur : {}", s.reglage.z);
        // Chaque ligne rend la surpression et le vent de retour de sa distance, comme `arbres.wesl` les lit.
        for (k, ligne) in s.table.iter().enumerate().skip(20) {
            let r = (k as f32 / 63.0).powi(2) * TABLE;
            let psi = ligne.w.fract() * s.reglage.w;
            assert!((psi - l.surpression(r) / nucleaire::PSI).abs() < 0.01, "à {r} m : {psi}");
            assert!(ligne.x > 0.0 && ligne.z > 0.0 && ligne.w >= 0.0);
        }
    }

    /// Une salve : chaque tête a son champignon ; la première de la liste est celle qui a les effets au sol.
    #[test]
    fn une_salve_se_dessine_en_entier() {
        let en = |ix: i32| Pos { tile: TileId { ix, iy: 6800 }, local: [0.0; 2] };
        let tir = |ix, debut| Detonation::new(Explosion::new(100.0, 1000.0), en(ix), debut);
        let salve: Vec<Detonation> = (0..12).map(|k| tir(100 + 3 * k, 0.0)).collect();
        let rang = |d: &[Detonation], horloge| -> Vec<i32> {
            dessinees(d, horloge, Some(en(130))).iter().map(|d| d.pied.tile.ix).collect()
        };
        assert_eq!(rang(&salve, 10.0), [130, 127, 133, 124, 121, 118, 115, 112, 109, 106]);
        // Une plus récente passe devant ; pas encore tirée, ou dissipée, on ne la voit pas.
        let suite = [tir(130, 0.0), tir(100, 90.0), tir(131, 200.0), tir(129, -4000.0)];
        assert_eq!(rang(&suite, 100.0), [100, 130]);
        assert_eq!(rang(&suite, 170.0), [130, 100]);
    }

    /// Les pas croissants du roulement rendent presque ce que donnent des pas d'une seconde.
    #[test]
    fn le_tore_roule_puis_s_arrete() {
        let d =
            Detonation::new(Explosion::new(100.0, 1000.0), Pos { tile: TileId { ix: 0, iy: 0 }, local: [0.0; 2] }, 0.0);
        let roule = |age: f32| former(&d, age, Vec3::ZERO, 0.5, 1.0).roule.x;
        let fin = |age: usize| -> f32 {
            let n = |t: usize| d.lois.nuage(t as f32);
            (0..age).map(|t| (n(t + 1).centre - n(t).centre).max(0.0) / n(t).epaisseur.max(1.0) * 1.2).sum()
        };
        for age in [10, 60, 300, 800] {
            let (a, b) = (roule(age as f32), fin(age));
            assert!((a - b).abs() < 0.05 * b, "à {age} s : {a} pour {b}");
        }
        assert_eq!(roule(STABILISE), roule(3000.0));
        assert_eq!(former(&d, 30.0, Vec3::new(1.0, 2.0, 3.0), 0.5, 1.0).pied, Vec4::new(1.0, 2.0, 3.0, 30.0));
    }

    #[test]
    fn le_champignon_reste_au_dessus_de_sa_ville_ou_que_l_on_regarde() {
        let brest = Pos { tile: TileId { ix: 147, iy: 6838 }, local: [0.0; 2] };
        let mut d = Detonation::new(Explosion::new(300.0, 1500.0), brest, 0.0);
        // Pas encore vue de près : le vent d'où l'on est, faute de mieux ; puis le sien, que la suite ne change plus.
        d.relever(300_000.0, Vec2::new(0.0, 40.0));
        d.relever(3_000.0, Vec2::new(25.0, 0.0));
        let pres = d.derive(600.0);
        for loin in [15_000.0, 80_000.0, 400_000.0] {
            d.relever(loin, Vec2::new(-30.0, 10.0));
        }
        assert_eq!(d.derive(600.0), pres);
        // La tête penche, de plus en plus lentement, et ne va jamais loin.
        let derives = [1.0, 60.0, 600.0, VIE].map(|age| d.derive(age).x);
        assert!((derives[0] - 15.0).abs() < 0.5 && derives.is_sorted(), "{derives:?}");
        assert!(derives[3] <= 25.0 * DERIVE);
    }

    #[test]
    fn vu_de_dessus_le_champignon_s_efface_d_un_bloc() {
        let d = Detonation::new(
            Explosion::new(300.0, 1500.0),
            Pos { tile: TileId { ix: 147, iy: 6838 }, local: [0.0; 2] },
            0.0,
        );
        let vu = |age: f32, camera: [f32; 3], vise: [f32; 2]| {
            let (camera, vise) = (Vec3::from(camera), Vec2::from(vise));
            let foyer = vise.extend(camera.distance(vise.extend(0.0))).extend(0.0);
            montree(&former(&d, age, Vec3::ZERO, 0.5, 1.0), camera, foyer)
        };
        let haut = 18_000.0;
        assert!(vu(2000.0, [0.0, 0.0, haut], [0.0; 2]) < 0.02, "d'aplomb au-dessus de la ville");
        assert_eq!(vu(20.0, [0.0, 0.0, haut], [0.0; 2]), 1.0, "le spectacle d'abord");
        assert_eq!(vu(2000.0, [60_000.0, 0.0, haut], [60_000.0, 0.0]), 1.0, "la vue est ailleurs");
        assert_eq!(vu(2000.0, [0.0, 0.0, 400_000.0], [0.0; 2]), 1.0, "de très haut, il ne cache rien");
        assert_eq!(vu(2000.0, [-20_000.0, 0.0, 2_000.0], [0.0; 2]), 1.0, "de côté");
    }

    #[test]
    fn efficacite_et_couleur() {
        assert!((efficacite(6600.0) - 93.0).abs() < 1.0);
        assert!(efficacite(2000.0) < 3.0);
        assert_eq!(efficacite(500.0), 0.0);
        let c = corps_noir(1800.0);
        assert!(c[0] > c[1] && c[1] > c[2], "rouge-orangé à 1 800 K");
    }
}
