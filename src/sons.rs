//! Sons : bruitages du champ de bataille et ambiance, depuis la publication
//! d'assets (`sons/`, produits par `beta1-assets`).
//!
//! L'oreille du joueur est la caméra. Chaque son a une distance de référence
//! sous laquelle il est à plein volume ; au-delà, il décroît en 1/d (pression
//! acoustique : −6 dB par doublement de la distance) et se tait sous
//! [`SEUIL`]. Le son arrive avec le retard de sa propagation (340 m/s) : une
//! bombe à 3 km s'entend presque 9 s après l'éclair.
//!
//! - Ponctuels : tirs (fusil ou mitrailleuse selon le tireur), explosions,
//!   cris des zombies proches ; [`VOIX`] à la fois au plus, les plus proches d'abord.
//! - En boucle : rotors des hélicoptères (au régime de leurs rotors), réacteurs
//!   des avions, moteurs des véhicules en marche, les plus proches de chaque sorte ;
//!   vent selon la météo, vagues près de la mer.
//!
//! M coupe ou remet le son. Sur la carte et le globe, seul le vent reste.
//!
//! Bevy décode un son avec un `unwrap()` : un fichier corrompu ferait tomber le
//! client. Chaque fichier reçu est donc vérifié ([`valide`]) avant d'être confié
//! au décodeur ; un fichier refusé est ignoré (pas de son).

use std::collections::HashMap;
use std::sync::Arc;

use beta1_common::geo::Pos;
use beta1_common::protocol::{ETAT_CHASSE, PhaseVol, U_EN_MARCHE};
use bevy::audio::{AudioPlayer, AudioSink, AudioSinkPlayback, AudioSource, PlaybackSettings, Volume};
use bevy::prelude::*;

use crate::app::{CameraPrincipale, DonneesRes, Extrapolees, GlobeRes, StateRes, VueRes};
use crate::reseau::Requetes;
use crate::terrain::Terrain;

/// Fichiers lus dans `sons/` de la publication d'assets.
pub const FICHIERS: [&str; 23] = [
    "fusil_0.wav",
    "fusil_1.wav",
    "fusil_2.wav",
    "mitrailleuse_0.wav",
    "mitrailleuse_1.wav",
    "canon25.wav",
    "canon120.wav",
    "explosion_0.wav",
    "explosion_1.wav",
    "zombie_0.wav",
    "zombie_1.wav",
    "zombie_2.wav",
    "zombie_3.wav",
    "zombie_4.wav",
    "zombie_5.wav",
    "zombie_6.wav",
    "zombie_7.wav",
    "zombie_8.wav",
    "zombie_9.wav",
    "moteur.wav",
    "reacteur.wav",
    "rotor.wav",
    "vent.ogg",
];
/// Vagues, à part : le tableau ci-dessus garde les rangs des sons de bataille.
const VAGUES: &str = "vagues.ogg";

const FUSILS: [usize; 3] = [0, 1, 2];
const MITRAILLEUSES: [usize; 2] = [3, 4];
const CANON_25: usize = 5;
const CANON_120: usize = 6;
const EXPLOSION: usize = 7;
const EXPLOSION_LOURDE: usize = 8;
const ZOMBIES: std::ops::Range<usize> = 9..19;
const MOTEUR: usize = 19;
const REACTEUR: usize = 20;
const ROTOR: usize = 21;
const VENT: usize = 22;
const RANG_VAGUES: usize = FICHIERS.len();

/// Volume sous lequel un son n'est pas joué.
pub const SEUIL: f32 = 0.02;
/// Voix ponctuelles en même temps au plus.
const VOIX: usize = 16;
/// Nouveaux sons ponctuels par image au plus.
const PAR_IMAGE: usize = 6;
/// Vitesse du son (m/s).
const SON: f32 = 340.0;
/// Taille maximale d'un fichier son (octets) : bien au-delà des sons du jeu.
const TAILLE_MAX: usize = 8 << 20;

/// Une sorte de son : distance de référence (m) et gain à pleine voix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Portee {
    pub reference: f32,
    pub gain: f32,
}

const TIR: Portee = Portee { reference: 60.0, gain: 0.7 };
const BOUM: Portee = Portee { reference: 350.0, gain: 1.0 };
/// Départ d'un coup de canon : plus fort qu'un fusil, moins qu'une bombe.
const CANON: Portee = Portee { reference: 200.0, gain: 0.9 };
const CRI: Portee = Portee { reference: 12.0, gain: 0.6 };
const MOTEURS: Portee = Portee { reference: 30.0, gain: 0.5 };
const ROTORS: Portee = Portee { reference: 150.0, gain: 0.8 };
const REACTEURS: Portee = Portee { reference: 500.0, gain: 0.9 };

/// Volume d'un son de portée `p` à `d` m de l'oreille ; 0 sous [`SEUIL`].
pub fn volume(p: Portee, d: f32) -> f32 {
    let v = p.gain * p.reference / d.max(p.reference);
    if v < SEUIL { 0.0 } else { v }
}

/// Le fichier est-il un son que le décodeur lira sans paniquer ? WAV : RIFF/WAVE,
/// bloc `fmt ` en PCM 16 bits mono ou stéréo, bloc `data` dans le fichier ;
/// OGG : signature et en-tête Vorbis. Taille bornée.
pub fn valide(nom: &str, o: &[u8]) -> bool {
    if o.len() > TAILLE_MAX {
        return false;
    }
    if nom.ends_with(".ogg") {
        return o.len() > 64 && &o[..4] == b"OggS" && o.windows(7).take(64).any(|w| w == b"\x01vorbis");
    }
    if o.len() < 12 || &o[..4] != b"RIFF" || &o[8..12] != b"WAVE" {
        return false;
    }
    let u16_ = |i: usize| u16::from_le_bytes([o[i], o[i + 1]]);
    let u32_ = |i: usize| u32::from_le_bytes([o[i], o[i + 1], o[i + 2], o[i + 3]]) as usize;
    let (mut i, mut fmt, mut data) = (12, false, false);
    while i + 8 <= o.len() {
        let taille = u32_(i + 4);
        let Some(fin) = (i + 8).checked_add(taille).filter(|&f| f <= o.len()) else { return false };
        match &o[i..i + 4] {
            b"fmt " => {
                fmt = taille >= 16 && u16_(i + 8) == 1 && matches!(u16_(i + 10), 1 | 2) && u16_(i + 22) == 16;
                if !fmt {
                    return false;
                }
            }
            b"data" => data = fmt && taille > 0,
            _ => {}
        }
        i = fin + (taille & 1);
    }
    fmt && data
}

/// Les `n` candidats les plus forts (volume, objet), sans les muets.
pub fn plus_forts<T>(mut c: Vec<(f32, T)>, n: usize) -> Vec<(f32, T)> {
    c.retain(|(v, _)| *v > 0.0);
    c.sort_by(|a, b| b.0.total_cmp(&a.0));
    c.truncate(n);
    c
}

pub struct SonsPlugin;

impl Plugin for SonsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SonsRes>()
            .insert_non_send(Requetes::<ReqSon>::new())
            .add_systems(Update, (charger, couper, ponctuels, boucles));
    }
}

#[derive(Clone, Copy)]
struct ReqSon(usize);

/// Sorte d'un bruit en boucle : chacune a son fichier et ses voix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Boucle {
    Rotor(u32),
    Reacteur(u32),
    Moteur(u32),
    Vent,
    Vagues,
}

/// Un son ponctuel en attente de sa propagation : instant (s), fichier, volume, vitesse de lecture.
struct Attente {
    t: f32,
    rang: usize,
    volume: f32,
    vitesse: f32,
}

#[derive(Resource, Default)]
struct SonsRes {
    demande: bool,
    sons: Vec<Option<Handle<AudioSource>>>,
    muet: bool,
    /// Dernier tick dont les tirs et les explosions ont été joués.
    vu: u64,
    attente: Vec<Attente>,
    /// Voix ponctuelles en cours.
    voix: Vec<Entity>,
    boucles: HashMap<Boucle, Entity>,
    /// Prochain cri de zombie (s) et tirage pseudo-aléatoire (pas de déterminisme ici).
    prochain_cri: f32,
    alea: u64,
}

impl SonsRes {
    fn son(&self, rang: usize) -> Option<Handle<AudioSource>> {
        self.sons.get(rang).cloned().flatten()
    }

    fn tirer(&mut self) -> u64 {
        // xorshift64 : variété des sons, sans exigence de qualité.
        let mut x = self.alea.max(1);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.alea = x;
        x
    }
}

fn charger(
    donnees: Res<DonneesRes>,
    requetes: NonSend<Requetes<ReqSon>>,
    mut s: ResMut<SonsRes>,
    mut sources: ResMut<Assets<AudioSource>>,
) {
    if !s.demande
        && let Some(p) = &donnees.0.publications
    {
        for (k, nom) in FICHIERS.iter().chain([&VAGUES]).enumerate() {
            requetes.get_essentiel(ReqSon(k), &p.url_assets(&format!("sons/{nom}")));
        }
        s.sons = vec![None; FICHIERS.len() + 1];
        s.demande = true;
        s.alea = 0x9E37_79B9_7F4A_7C15;
    }
    for (ReqSon(k), r) in requetes.drain() {
        let nom = FICHIERS.get(k).copied().unwrap_or(VAGUES);
        match r {
            Ok(rep) if valide(nom, &rep.octets) => {
                s.sons[k] = Some(sources.add(AudioSource { bytes: Arc::from(rep.octets) }));
            }
            Ok(_) => warn!("sons/{nom} refusé (format inattendu) : pas de son"),
            Err(e) => warn!("sons/{nom} absent ({e:?}) : pas de son"),
        }
    }
}

/// M : coupe ou remet le son.
fn couper(clavier: Res<ButtonInput<KeyCode>>, touches: Res<crate::options::Touches>, mut s: ResMut<SonsRes>) {
    if touches.juste(crate::options::Action::Son, &clavier) {
        s.muet = !s.muet;
        info!("son {}", if s.muet { "coupé" } else { "remis" });
    }
}

/// Oreille : la caméra du rendu, si on est au sol (ni carte lointaine ni globe).
fn oreille(cameras: &Query<&Transform, (With<Camera3d>, With<CameraPrincipale>)>, globe: &GlobeRes) -> Option<Vec3> {
    if globe.actif() {
        return None;
    }
    cameras.single().ok().map(|t| t.translation)
}

/// Tirs, explosions et cris : mis en attente selon leur distance, joués à l'heure.
#[allow(clippy::too_many_arguments)]
fn ponctuels(
    mut commands: Commands,
    mut s: ResMut<SonsRes>,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    temps: Res<Time>,
    cameras: Query<&Transform, (With<Camera3d>, With<CameraPrincipale>)>,
) {
    let s = &mut *s;
    let maintenant = temps.elapsed_secs();
    s.voix.retain(|e| commands.get_entity(*e).is_ok());
    let (Some(v), Some(oeil)) = (&vue.0, oreille(&cameras, &globe)) else {
        s.vu = state.0.tick_unites;
        s.attente.clear();
        return;
    };
    let distance = |p: Pos| crate::app::sol(v, Some(&terrain), p).distance(oeil);
    let etat = &state.0;
    // Nouveaux tirs et explosions depuis le dernier tick joué.
    let mut nouveaux: Vec<(f32, (usize, f32))> = Vec::new();
    if s.vu > 0 {
        for (t, recu) in etat.tirs.iter().filter(|(_, r)| *r > s.vu) {
            let d = distance(t.de);
            let h = (*recu ^ u64::from(t.de.local[0].to_bits())) as usize;
            let arme = etat.catalogue.as_ref().and_then(|c| c.armes().get(usize::from(t.arme)));
            let (rang, portee) = match classe(arme) {
                Classe::Fusil => (FUSILS[h % 3], TIR),
                Classe::Mitrailleuse => (MITRAILLEUSES[h % 2], TIR),
                Classe::Canon => (CANON_25, CANON),
                Classe::CanonLourd => (CANON_120, CANON),
            };
            nouveaux.push((volume(portee, d), (rang, d)));
        }
        for (x, _) in etat.explosions.iter().filter(|(_, r)| *r > s.vu) {
            let d = distance(x.pos);
            let rang = if x.incendiaire || x.rayon >= 30 { EXPLOSION_LOURDE } else { EXPLOSION };
            nouveaux.push((volume(BOUM, d), (rang, d)));
        }
    }
    s.vu = etat.tick_unites;
    // Cris : un zombie proche de temps en temps, plus souvent s'ils chassent.
    if maintenant >= s.prochain_cri {
        let proches: Vec<(f32, bool)> = etat
            .zombies
            .positions_etats(0.0)
            .map(|(p, e)| (distance(p), e == ETAT_CHASSE))
            .filter(|(d, _)| volume(CRI, *d) > 0.0)
            .collect();
        let chasse = proches.iter().any(|(_, c)| *c);
        let tirage = s.tirer();
        if let Some(&(d, _)) = proches.get(tirage as usize % proches.len().max(1)) {
            let rang = ZOMBIES.start + (tirage >> 16) as usize % ZOMBIES.len();
            nouveaux.push((volume(CRI, d), (rang, d)));
        }
        let pause = if chasse { 0.6 } else { 2.0 } / (proches.len() as f32).sqrt().max(1.0);
        s.prochain_cri = maintenant + pause * (0.5 + (tirage >> 40) as f32 / (1u64 << 24) as f32);
    }
    for (vol, (rang, d)) in plus_forts(nouveaux, PAR_IMAGE) {
        let vitesse = 0.94 + (s.tirer() % 1000) as f32 / 1000.0 * 0.12;
        s.attente.push(Attente { t: maintenant + d / SON, rang, volume: vol, vitesse });
    }
    // Ceux dont le son est arrivé : joués s'il reste des voix.
    let (prets, reste): (Vec<Attente>, Vec<Attente>) = s.attente.drain(..).partition(|a| a.t <= maintenant);
    s.attente = reste;
    for a in prets {
        if s.muet || s.voix.len() >= VOIX {
            continue;
        }
        let Some(h) = s.son(a.rang) else { continue };
        let e = commands
            .spawn((
                AudioPlayer(h),
                PlaybackSettings { volume: Volume::Linear(a.volume), speed: a.vitesse, ..PlaybackSettings::DESPAWN },
            ))
            .id();
        s.voix.push(e);
    }
}

/// Son d'un tir, d'après son arme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Classe {
    Fusil,
    Mitrailleuse,
    /// Canon à obus explosifs (25, 40 mm).
    Canon,
    /// Gros calibre (120 mm), au rayon d'effet de 8 m et plus.
    CanonLourd,
}

/// Classe d'une arme : canon (une de ses munitions éclate), gros calibre (8 m de rayon
/// d'effet et plus), tir en rafales (mitrailleuse), sinon fusil. Le son est celui de
/// l'arme, quel que soit l'obus tiré (explosif ou flèche). Arme inconnue : fusil.
pub fn classe(arme: Option<&beta1_common::catalogue::TypeArme>) -> Classe {
    let rayon = arme.map_or(0.0, crate::state::rayon_max);
    match arme {
        // Artillerie (tir indirect) : le plus gros calibre.
        Some(a) if a.indirect.is_some() => Classe::CanonLourd,
        Some(_) if rayon >= 8.0 => Classe::CanonLourd,
        Some(_) if rayon > 0.0 => Classe::Canon,
        Some(a) if a.rafale[1] > 1 => Classe::Mitrailleuse,
        _ => Classe::Fusil,
    }
}

/// Bruits en boucle : voulus à cette image (sorte → volume, vitesse), lancés,
/// réglés ou arrêtés.
#[allow(clippy::too_many_arguments)]
fn boucles(
    mut commands: Commands,
    mut s: ResMut<SonsRes>,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    ex: Res<Extrapolees>,
    vehicules: Res<crate::vehicules::VehiculesRes>,
    cameras: Query<&Transform, (With<Camera3d>, With<CameraPrincipale>)>,
    mut sinks: Query<&mut AudioSink>,
) {
    let s = &mut *s;
    let etat = &state.0;
    let mut voulues: Vec<(Boucle, f32, f32)> = Vec::new();
    // Vent : selon sa force, plus fort en altitude ; partout, même sur le globe.
    let vent = etat.meteo.vent_ms();
    let force = (vent[0].hypot(vent[1]) / 15.0).clamp(0.0, 1.0);
    let hauteur = cameras.single().map_or(0.0, |t| t.translation.z);
    let haut = (hauteur / 2000.0).clamp(0.0, 1.0);
    voulues.push((Boucle::Vent, 0.06 + 0.3 * force + 0.15 * haut, 0.9 + 0.2 * force));
    if let (Some(v), Some(oeil)) = (&vue.0, oreille(&cameras, &globe)) {
        let ici = |p: Pos, h: f32| crate::app::sol(v, Some(&terrain), p) + Vec3::Z * h;
        // Vagues : part de la mer autour du point visé, atténuée par la hauteur de l'œil.
        let autour = (0..8).map(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            v.centre.offset([400.0 * a.cos(), 400.0 * a.sin()])
        });
        let mer = autour.chain([v.centre]).filter(|p| terrain.altitude(*p).is_some_and(|h| h <= 0.5)).count();
        let vagues =
            mer as f32 / 9.0 * volume(Portee { reference: 300.0, gain: 0.5 }, oeil.distance(ici(v.centre, 0.0)));
        voulues.push((Boucle::Vagues, vagues, 1.0));
        // Aéronefs : rotor au régime, réacteur des avions, petit moteur des drones.
        let (mut rotors, mut reacteurs, mut moteurs) = (Vec::new(), Vec::new(), Vec::new());
        for a in &etat.aeronefs {
            let Some(p) = ex.position(a.numero) else { continue };
            let d = oeil.distance(ici(p, ex.hauteur(a.numero).unwrap_or(0.0)));
            let ty = etat.catalogue.as_ref().and_then(|c| c.aeronefs().get(usize::from(a.genre)));
            if ty.is_some_and(|t| t.voilure_fixe.is_some()) {
                if a.phase != PhaseVol::Pose {
                    reacteurs.push((volume(REACTEURS, d), (Boucle::Reacteur(a.numero), 1.0)));
                }
            } else if ty.is_some_and(|t| t.id.contains("spyranger") || t.id.contains("drone")) {
                if a.phase != PhaseVol::Pose {
                    moteurs.push((0.5 * volume(MOTEURS, d), (Boucle::Moteur(a.numero), 1.8)));
                }
            } else {
                let regime = vehicules.regime(a.numero).unwrap_or(if a.phase == PhaseVol::Pose { 0.0 } else { 1.0 });
                if regime > 0.05 {
                    rotors.push((volume(ROTORS, d) * regime, (Boucle::Rotor(a.numero), 0.55 + 0.45 * regime)));
                }
            }
        }
        // Véhicules en marche ; les chenillés plus graves.
        for u in etat.unites.iter().filter(|u| u.vehicule.is_some() && u.drapeaux & U_EN_MARCHE != 0) {
            let p = ex.position(u.numero).unwrap_or(u.pos);
            let d = oeil.distance(ici(p, 0.0));
            let chenille = etat.catalogue.as_ref().is_some_and(|c| {
                c.unites()
                    .get(usize::from(u.genre))
                    .and_then(|t| c.itineraires().get(t.itineraire.0 as usize))
                    .is_some_and(|i| i.chenille)
            });
            moteurs.push((volume(MOTEURS, d), (Boucle::Moteur(u.numero), if chenille { 0.8 } else { 1.0 })));
        }
        for (liste, n) in [(rotors, 4), (reacteurs, 2), (moteurs, 6)] {
            voulues.extend(plus_forts(liste, n).into_iter().map(|(vol, (b, vit))| (b, vol, vit)));
        }
    }
    // Arrêt de celles qui ne sont plus voulues.
    s.boucles.retain(|b, e| {
        let garde = voulues.iter().any(|(v, vol, _)| v == b && *vol > 0.0);
        if !garde {
            commands.entity(*e).despawn();
        }
        garde
    });
    let muet = s.muet;
    for (b, vol, vitesse) in voulues {
        if vol <= 0.0 {
            continue;
        }
        let vol = if muet { 0.0 } else { vol };
        match s.boucles.get(&b) {
            Some(e) => {
                if let Ok(mut sink) = sinks.get_mut(*e) {
                    sink.set_volume(Volume::Linear(vol));
                    sink.set_speed(vitesse);
                }
            }
            None => {
                let rang = match b {
                    Boucle::Rotor(_) => ROTOR,
                    Boucle::Reacteur(_) => REACTEUR,
                    Boucle::Moteur(_) => MOTEUR,
                    Boucle::Vent => VENT,
                    Boucle::Vagues => RANG_VAGUES,
                };
                let Some(h) = s.son(rang) else { continue };
                // Départ décalé dans la boucle : deux rotors ne battent pas ensemble.
                let depart = std::time::Duration::from_millis(s.tirer() % 3000);
                let e = commands
                    .spawn((
                        AudioPlayer(h),
                        PlaybackSettings {
                            volume: Volume::Linear(vol),
                            speed: vitesse,
                            start_position: Some(depart),
                            ..PlaybackSettings::LOOP
                        },
                    ))
                    .id();
                s.boucles.insert(b, e);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_en_un_sur_d() {
        assert_eq!(volume(TIR, 10.0), TIR.gain);
        assert!((volume(TIR, 120.0) - TIR.gain / 2.0).abs() < 1e-6);
        // Coupé sous le seuil : un tir à 5 km ne s'entend pas, une bombe à 5 km si.
        assert_eq!(volume(TIR, 5000.0), 0.0);
        assert!(volume(BOUM, 5000.0) > SEUIL);
        assert_eq!(volume(CRI, 500.0), 0.0);
    }

    #[test]
    fn plus_forts_d_abord() {
        let c = vec![(0.1, 'a'), (0.0, 'b'), (0.9, 'c'), (0.5, 'd')];
        assert_eq!(plus_forts(c, 2), [(0.9, 'c'), (0.5, 'd')]);
    }

    /// WAV PCM 16 bits mono de `n` échantillons.
    fn wav(n: u32) -> Vec<u8> {
        let mut o = b"RIFF".to_vec();
        o.extend((36 + 2 * n).to_le_bytes());
        o.extend(b"WAVEfmt ");
        o.extend(16u32.to_le_bytes());
        o.extend(1u16.to_le_bytes());
        o.extend(1u16.to_le_bytes());
        o.extend(44_100u32.to_le_bytes());
        o.extend(88_200u32.to_le_bytes());
        o.extend(2u16.to_le_bytes());
        o.extend(16u16.to_le_bytes());
        o.extend(b"data");
        o.extend((2 * n).to_le_bytes());
        o.extend(vec![0u8; 2 * n as usize]);
        o
    }

    #[test]
    fn fichiers_valides_ou_refuses() {
        let bon = wav(100);
        assert!(valide("a.wav", &bon));
        // Tronqué : le bloc data déborde.
        assert!(!valide("a.wav", &bon[..bon.len() - 10]));
        // Pas du PCM 16 bits.
        let mut flottant = bon.clone();
        flottant[20] = 3;
        assert!(!valide("a.wav", &flottant));
        // Taille de bloc démesurée (débordement).
        let mut enorme = bon.clone();
        enorme[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(!valide("a.wav", &enorme));
        assert!(!valide("a.wav", b"RIFF"));
        assert!(!valide("a.ogg", &bon));
        let mut ogg = b"OggS".to_vec();
        ogg.extend([0u8; 24]);
        ogg.extend(b"\x01vorbis");
        ogg.extend([0u8; 64]);
        assert!(valide("a.ogg", &ogg));
    }

    #[test]
    fn son_selon_l_arme() {
        let arme = |rafale: [u16; 2], rayon_effet: f32| beta1_common::catalogue::TypeArme {
            id: "x".into(),
            munitions: vec![beta1_common::catalogue::MunitionArme {
                ressource: beta1_common::catalogue::IdRessource(0),
                rayon_effet,
                efficacite: 1.0,
                obus: None,
                incendiaire: false,
            }],
            portee: 100.0,
            portee_errants: 50.0,
            intervalle: 0.1,
            rafale,
            pause: [1.0, 1.0],
            chargeur: 10,
            rechargement: 1.0,
            reaction: [0.5, 0.5],
            touche_pres: 0.5,
            distance_touche: 50.0,
            touche_plancher: 0.0,
            facteur_mouvement: 0.5,
            portee_bruit: 100.0,
            tourelle: false,
            indirect: None,
            groupe_min: 1,
        };
        assert_eq!(classe(None), Classe::Fusil);
        assert_eq!(classe(Some(&arme([1, 1], 0.0))), Classe::Fusil);
        assert_eq!(classe(Some(&arme([3, 8], 0.0))), Classe::Mitrailleuse);
        assert_eq!(classe(Some(&arme([2, 4], 3.0))), Classe::Canon);
        assert_eq!(classe(Some(&arme([1, 1], 10.0))), Classe::CanonLourd);
        assert_eq!((FICHIERS[CANON_25], FICHIERS[CANON_120]), ("canon25.wav", "canon120.wav"));
    }

    #[test]
    fn rangs_des_fichiers() {
        assert_eq!(FICHIERS[MOTEUR], "moteur.wav");
        assert_eq!(FICHIERS[REACTEUR], "reacteur.wav");
        assert_eq!(FICHIERS[ROTOR], "rotor.wav");
        assert_eq!(FICHIERS[VENT], "vent.ogg");
        assert_eq!(FICHIERS[EXPLOSION_LOURDE], "explosion_1.wav");
        assert!(ZOMBIES.clone().all(|k| FICHIERS[k].starts_with("zombie_")));
        assert!(MITRAILLEUSES.iter().all(|&k| FICHIERS[k].starts_with("mitrailleuse_")));
    }
}
