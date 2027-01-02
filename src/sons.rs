//! Sons : bruitages du champ de bataille et ambiance, depuis la publication
//! d'assets (`sons/`, produits par `beta1-assets`).
//!
//! L'oreille du joueur est la caméra. Chaque son a une distance de référence
//! sous laquelle il est à plein volume ; au-delà, il décroît en 1/d (pression
//! acoustique : −6 dB par doublement de la distance) et se tait sous
//! [`SEUIL`]. En stéréo, il vient de son côté ([`cote`]). Le son arrive avec le retard de sa propagation (340 m/s) : une
//! bombe à 3 km s'entend presque 9 s après l'éclair.
//!
//! - Ponctuels : tirs (le son de l'arme, proche ou lointain), explosions (selon leur
//!   souffle), sifflement des obus qui arrivent, effondrements, cris des zombies proches ; ordre donné et sa réponse
//!   ([`radio`]), nouvelle alerte, vote ouvert, clic sur l'interface ; [`VOIX`] à la fois au plus, les plus
//!   proches d'abord.
//! - En boucle : rotors des hélicoptères (au régime de leurs rotors), réacteurs des
//!   avions (postcombustion à la montée) et turbopropulseurs, moteurs des véhicules en
//!   marche (chenillés, camions, autres) et des navires, les plus proches de chaque
//!   sorte ; rumeur et course des zombies proches ; incendies, lances et largages d'eau, chantiers, rues désertes
//!   ([`alentours`]) ; vent selon la météo, pluie, oiseaux, ressac et houle ([`rivage`]) ; musique au menu principal. Les bruits de
//!   fond n'ont pas de raccord audible ([`crate::ambiance`]).
//!
//! Sons nommés : ceux d'une arme, d'une munition ou d'un moteur sont dans les données du jeu
//! ([`beta1_common::affichage::bruits`]), les autres ici ([`son_explosion`]…). Demandés à leur premier
//! usage (`sons/<nom>.wav`, provisoires de `beta1-assets` en attendant les vrais). Aucun, pas
//! encore reçu ou absent de la publication : le son générique de [`FICHIERS`], ou rien.
//!
//! Volumes par catégorie (onglet « Son » des options, [`crate::options::Volumes`]) : le
//! général, puis les effets (bataille, machines, zombies), l'ambiance (vent, mer, pluie,
//! oiseaux, incendies, musique), l'interface et les alertes ; le général à zéro coupe tout
//! le son. Sur la carte et le globe, seul le vent reste.
//!
//! Bevy décode un son avec un `unwrap()` : un fichier corrompu ferait tomber le
//! client. Chaque fichier reçu est donc vérifié ([`valide`]) avant d'être confié
//! au décodeur ; un fichier refusé est ignoré (pas de son).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use beta1_common::affichage::bruits::Occasion;
use beta1_common::affichage::signes::Signe;
use beta1_common::affichage::{Affichage, GenreModele};
use beta1_common::geo::Pos;
use beta1_common::protocol::{ETAT_CHASSE, EtatVote, PhaseVol, U_EN_MARCHE};
use bevy::audio::{
    AddAudioSource, AudioPlayer, AudioSink, AudioSinkPlayback, AudioSource, PlaybackSettings, SpatialAudioSink, Volume,
};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use crate::ambiance::{Nappe, Vent};
use crate::app::{CameraPrincipale, Extrapolees, GlobeRes, VueRes};
use crate::etapes::EtapeImage;
use crate::options::{Canal, Volumes};
use crate::reseau::Requetes;
use crate::terrain::{Effondrement, Terrain};

mod alentours;
mod cote;
mod radio;
mod rivage;

use crate::donnees::DonneesRes;
use crate::grondement::SON;
use crate::lancement::ServeurRes;
use crate::state::StateRes;
use alentours::Lances;
use cote::{Ecoute, ecouter};

/// Fichiers lus dans `sons/` de la publication d'assets.
pub const FICHIERS: [&str; 22] = [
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
];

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

/// Une parole plus vieille ne sonne pas (s) : le joueur vient d'arriver.
const FRAICHE: u64 = 3;
/// Un geste du joueur a pris : il s'entend, une fois par image et par sorte.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retour {
    /// Un clic a choisi quelque chose dans le monde, sans donner d'ordre.
    Choix,
    /// Un ordre est parti (`interface::envoyer`) : il passe à la radio ([`radio`]).
    Ordre,
}

/// Distance (m) au-delà de laquelle un tir s'entend lointain, puis une explosion.
const LOINTAIN_TIR: f32 = 300.0;
const LOINTAIN_EXPLOSION: f32 = 1500.0;
/// Distance (m) à laquelle un zombie compte dans la rumeur de la foule.
const RUMEUR: f32 = 90.0;
/// Un obus siffle dans ses dernières secondes de vol, s'il tombe à moins de cette distance (m).
const SIFFLEMENT: (f32, f32) = (3.0, 900.0);

/// Volume sous lequel un son n'est pas joué.
pub const SEUIL: f32 = 0.02;
/// Voix ponctuelles en même temps au plus.
const VOIX: usize = 16;
/// Nouveaux sons ponctuels par image au plus.
const PAR_IMAGE: usize = 6;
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
/// Un immeuble qui s'effondre.
const FRACAS: Portee = Portee { reference: 120.0, gain: 0.9 };
const CRI: Portee = Portee { reference: 12.0, gain: 0.6 };
const MOTEURS: Portee = Portee { reference: 30.0, gain: 0.5 };
const ROTORS: Portee = Portee { reference: 150.0, gain: 0.8 };
const REACTEURS: Portee = Portee { reference: 500.0, gain: 0.9 };
const NAVIRES: Portee = Portee { reference: 120.0, gain: 0.3 };
const TRAINS: Portee = Portee { reference: 100.0, gain: 0.35 };

/// Volume d'un son de portée `p` à `d` m de l'oreille ; 0 sous [`SEUIL`].
pub fn volume(p: Portee, d: f32) -> f32 {
    let v = p.gain * p.reference / d.max(p.reference);
    if v < SEUIL { 0.0 } else { v }
}

/// Le fichier est-il un son que le décodeur lira sans paniquer ? WAV : RIFF/WAVE,
/// bloc `fmt ` en PCM 16 bits mono ou stéréo, bloc `data` dans le fichier. Taille bornée.
pub fn valide(o: &[u8]) -> bool {
    if o.len() > TAILLE_MAX || o.len() < 12 || &o[..4] != b"RIFF" || &o[8..12] != b"WAVE" {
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
        cote::tendre(app);
        app.add_audio_source::<Vent>()
            .add_audio_source::<Nappe>()
            .init_resource::<SonsRes>()
            .add_message::<Retour>()
            .insert_non_send(Requetes::<ReqSon>::new())
            .insert_non_send(Requetes::<ReqNomme>::new())
            // D'où l'on écoute : la vue et la caméra de la même image, dans le même repère. Aucun n'attend les entités
            // de l'autre : pas de point de synchronisation entre eux.
            .add_systems(Update, (charger, ponctuels, boucles).chain_ignore_deferred().in_set(EtapeImage::Scene));
    }
}

#[derive(Clone, Copy)]
struct ReqSon(usize);

/// Requête d'un son nommé : son rang dans `SonsRes::noms`.
#[derive(Clone, Copy)]
struct ReqNomme(usize);

/// Sorte d'un bruit en boucle : chacune a son fichier et ses voix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Boucle {
    Rotor(u32),
    Reacteur(u32),
    Moteur(u32),
    Navire(u32),
    Train(u32),
    Vent,
    Vagues,
    Houle,
    Pluie,
    Oiseaux,
    Foule,
    Course,
    Incendie,
    Lance,
    Largage,
    Chantier(u32),
    Engin(u32),
    Ville,
    Musique,
}

impl Boucle {
    /// Bruit de fond sans rythme : joué par morceaux enchaînés ([`Nappe`]), sans raccord audible.
    /// Un moteur ou un rotor, lui, a sa période dans son fichier.
    fn nappe(self) -> bool {
        use Boucle::*;
        matches!(self, Vagues | Houle | Pluie | Oiseaux | Foule | Incendie | Lance | Largage | Ville | Navire(_))
    }

    /// Catégorie du son, pour son volume.
    fn canal(self) -> Canal {
        use Boucle::*;
        match self {
            Vent | Vagues | Houle | Pluie | Oiseaux | Incendie | Ville | Musique => Canal::Ambiance,
            Rotor(_) | Reacteur(_) | Moteur(_) | Navire(_) | Train(_) | Engin(_) | Chantier(_) => Canal::Effets,
            Foule | Course | Lance | Largage => Canal::Effets,
        }
    }
}

/// Un bruit en boucle voulu à cette image.
#[derive(Debug, Clone, Copy)]
struct Voulue<'a> {
    boucle: Boucle,
    volume: f32,
    /// Vitesse de lecture.
    vitesse: f32,
    /// Son nommé ; à défaut, le son générique de la sorte.
    nom: Option<&'a str>,
    /// De quel côté il vient ([`Ecoute::cote`]) ; `None` : de partout.
    cote: Option<f32>,
}

impl<'a> Voulue<'a> {
    /// Un bruit de fond, qui vient de partout.
    fn fond(boucle: Boucle, volume: f32, nom: &'a str) -> Voulue<'a> {
        Voulue { boucle, volume, vitesse: 1.0, nom: Some(nom), cote: None }
    }
}

/// Un son ponctuel en attente de sa propagation : instant (s), sons nommés (le premier reçu
/// est joué), à défaut le fichier générique, volume, vitesse de lecture, catégorie, côté d'où il vient.
struct Attente {
    t: f32,
    noms: Vec<String>,
    rang: Option<usize>,
    volume: f32,
    vitesse: f32,
    canal: Canal,
    cote: Option<f32>,
}

/// Un son ponctuel à mettre en attente : sons nommés, fichier générique, d'où il vient.
type Nouveau = (Vec<String>, Option<usize>, Ecoute);

/// Un son nommé : demandé, reçu, ou absent de la publication.
enum Nomme {
    Demande,
    Recu(Handle<AudioSource>),
    Absent,
}

#[derive(Resource, Default)]
struct SonsRes {
    demande: bool,
    sons: Vec<Option<Handle<AudioSource>>>,
    /// Sons nommés : état, et noms dans l'ordre des requêtes ; à demander.
    nommes: HashMap<String, Nomme>,
    noms: Vec<String>,
    a_demander: Vec<String>,
    /// Dernier tick dont les tirs et les explosions ont été joués.
    vu: u64,
    attente: Vec<Attente>,
    /// Voix ponctuelles en cours.
    voix: Vec<Entity>,
    boucles: HashMap<Boucle, Entity>,
    /// Nappes décodées, avec le fichier dont elles viennent ; `None` : trop court.
    nappes: HashMap<Boucle, (AssetId<AudioSource>, Option<Handle<Nappe>>)>,
    /// Prochain cri de zombie (s) et tirage pseudo-aléatoire (pas de déterminisme ici).
    prochain_cri: f32,
    alea: u64,
    /// Munitions en vol à l'image d'avant ; obus qui ont déjà sifflé ; dernière alerte annoncée.
    lancees: HashSet<u32>,
    siffles: HashSet<u32>,
    radio: radio::Radio,
    alerte: Option<u64>,
    /// Dernier vote ouvert annoncé.
    vote: Option<u32>,
    /// Dernière parole reçue.
    parole: Option<u32>,
    /// Zombies proches et ceux qui chassent, au dernier état reçu (tick).
    rumeur: (u64, [usize; 2]),
    lances: Lances,
}

impl SonsRes {
    fn son(&self, rang: usize) -> Option<Handle<AudioSource>> {
        self.sons.get(rang).cloned().flatten()
    }

    /// Le son nommé, s'il est reçu ; sinon il est demandé (une fois).
    fn nomme(&mut self, nom: &str) -> Option<Handle<AudioSource>> {
        match self.nommes.get(nom) {
            Some(Nomme::Recu(h)) => Some(h.clone()),
            Some(_) => None,
            None => {
                self.nommes.insert(nom.to_owned(), Nomme::Demande);
                self.a_demander.push(nom.to_owned());
                None
            }
        }
    }

    /// Le premier son reçu parmi `noms`, à défaut le fichier générique.
    fn choisir(&mut self, noms: &[String], rang: Option<usize>) -> Option<Handle<AudioSource>> {
        noms.iter().find_map(|n| self.nomme(n)).or_else(|| rang.and_then(|r| self.son(r)))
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
    nommes: NonSend<Requetes<ReqNomme>>,
    mut s: ResMut<SonsRes>,
    mut sources: ResMut<Assets<AudioSource>>,
) {
    let Some(p) = &donnees.0.publications else { return };
    if !s.demande {
        for (k, nom) in FICHIERS.iter().enumerate() {
            requetes.get_en_file(ReqSon(k), &p.url_assets(&format!("sons/{nom}")));
        }
        s.sons = vec![None; FICHIERS.len()];
        s.demande = true;
        s.alea = 0x9E37_79B9_7F4A_7C15;
        // Reçus avant le premier ordre.
        for nom in radio::bruits() {
            s.nomme(&nom);
        }
    }
    for nom in std::mem::take(&mut s.a_demander) {
        if nom_sur(&nom) {
            nommes.get_en_file(ReqNomme(s.noms.len()), &p.url_assets(&format!("sons/{nom}.wav")));
            s.noms.push(nom);
        } else {
            s.nommes.insert(nom, Nomme::Absent);
        }
    }
    for (ReqSon(k), r) in requetes.drain() {
        let nom = FICHIERS[k];
        match r {
            Ok(rep) if valide(&rep.octets) => {
                s.sons[k] = Some(sources.add(AudioSource { bytes: Arc::from(rep.octets) }));
            }
            Ok(_) => warn!("sons/{nom} refusé (format inattendu) : pas de son"),
            Err(e) => warn!("sons/{nom} absent ({e:?}) : pas de son"),
        }
    }
    for (ReqNomme(k), r) in nommes.drain() {
        let Some(nom) = s.noms.get(k).cloned() else { continue };
        let etat = match r {
            Ok(rep) if valide(&rep.octets) => Nomme::Recu(sources.add(AudioSource { bytes: Arc::from(rep.octets) })),
            Ok(_) => {
                warn!("sons/{nom}.wav refusé (format inattendu) : son générique");
                Nomme::Absent
            }
            // Publication d'avant les sons nommés : le son générique, sans bruit au journal.
            Err(_) => Nomme::Absent,
        };
        s.nommes.insert(nom, etat);
    }
}

/// Nom de son sûr dans une URL : `[a-z0-9-]`, 1 à 64 caractères.
fn nom_sur(nom: &str) -> bool {
    !nom.is_empty() && nom.len() <= 64 && nom.bytes().all(|o| o.is_ascii_lowercase() || o.is_ascii_digit() || o == b'-')
}

/// La caméra du jeu, qui entend.
type Cameras<'w, 's> = Query<'w, 's, (Entity, &'static Transform), (With<Camera3d>, With<CameraPrincipale>)>;

/// La caméra, si elle entend ce qui se passe au sol : pas depuis le globe.
fn oreille(cameras: &Cameras, globe: &GlobeRes) -> Option<(Entity, Transform)> {
    cameras.single().ok().filter(|_| !globe.actif()).map(|(e, t)| (e, *t))
}

/// Sons d'un tir de l'arme `arme` (identifiant du catalogue), du préféré au moins bon : de loin, son tir lointain, puis
/// son tir. Vide : le son générique de sa classe.
fn sons_du_tir(affichage: Option<&Affichage>, arme: &str, loin: bool) -> Vec<String> {
    let bruit = |o| affichage.and_then(|a| a.bruit(o, arme));
    let lointain = loin.then(|| bruit(Occasion::TirLointain)).flatten();
    lointain.into_iter().chain(bruit(Occasion::Tir)).map(str::to_owned).collect()
}

/// Son d'une explosion, selon son souffle (m) : grenade, obus, roquette, bombe ; une bombe
/// incendiaire est une bombe. De loin, sa version lointaine d'abord.
pub fn son_explosion(rayon: u16, incendiaire: bool, loin: bool) -> Vec<String> {
    let genre = match rayon {
        _ if incendiaire => "bombe",
        0..20 => "grenade",
        20..56 => "obus",
        56..76 => "roquette",
        _ => "bombe",
    };
    let proche = format!("explosion-{genre}");
    if loin { vec![format!("{proche}-lointaine"), proche] } else { vec![proche] }
}

/// Sons de l'interface depuis l'image d'avant : `clic` sur un panneau ou un bouton, `retours` des gestes dans le monde
/// (choix, ordre donné) ou réponse à un ordre, parole d'un joueur, nouvelle alerte, vote ouvert, signal ; mis en attente à
/// l'instant `maintenant` (s).
fn interface(s: &mut SonsRes, etat: &crate::state::ClientState, (clic, retours): (bool, &[Retour]), maintenant: f32) {
    let mut sons = Vec::new();
    if clic {
        sons.push(("interface-clic", Canal::Interface));
    }
    if retours.contains(&Retour::Choix) {
        sons.push(("interface-clic", Canal::Interface));
    }
    let tirage = s.tirer();
    let radio = s.radio.dire(maintenant, retours.contains(&Retour::Ordre), tirage);
    let derniere = etat.alertes.iter().map(|a| a.depuis).max();
    if derniere > s.alerte && s.alerte.is_some() {
        sons.push(("interface-alerte", Canal::Alertes));
    }
    // Celles d'avant l'arrivée du joueur ne sonnent pas.
    s.alerte = s.alerte.max(derniere).or(Some(0));
    let ouvert = etat.votes.iter().filter(|v| v.etat == EtatVote::EnCours).map(|v| v.numero).max();
    if ouvert > s.vote {
        sons.push(("interface-vote", Canal::Alertes));
    }
    // Une autre partie reprend ses votes au début.
    s.vote = if etat.votes.is_empty() { None } else { s.vote.max(ouvert) };
    // Dites avant l'arrivée du joueur, elles ne sonnent pas non plus.
    let tick = etat.tick.unwrap_or_default();
    let dites = etat.discussion.recentes(tick, FRAICHE).filter(|p| s.parole.is_none_or(|n| p.numero > n));
    let (paroles, signaux) = dites.fold((0, 0), |(p, s), x| if x.lieu.is_some() { (p, s + 1) } else { (p + 1, s) });
    if paroles > 0 {
        sons.push(("interface-clic", Canal::Interface));
    }
    if signaux > 0 {
        sons.push(("interface-vote", Canal::Alertes));
    }
    s.parole = etat.discussion.0.last().map(|p| p.numero);
    let sons = sons.into_iter().map(|(n, canal)| (vec![n.to_owned()], 0.5, canal));
    for (noms, volume, canal) in sons.chain(radio.map(|r| (r, radio::VOLUME, Canal::Interface))) {
        s.choisir(&noms, None);
        s.attente.push(Attente { t: maintenant, noms, rang: None, volume, vitesse: 1.0, canal, cote: None });
    }
}

/// Tirs, explosions, sifflements, cris et sons de l'interface : mis en attente selon leur
/// distance, joués à l'heure.
#[allow(clippy::too_many_arguments)]
fn ponctuels(
    mut commands: Commands,
    mut s: ResMut<SonsRes>,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    temps: Res<Time>,
    souris: Res<ButtonInput<MouseButton>>,
    survols: Query<&RelativeCursorPosition>,
    cameras: Cameras,
    volumes: Res<Volumes>,
    (mut effondrements, mut retours): (MessageReader<Effondrement>, MessageReader<Retour>),
) {
    let s = &mut *s;
    let maintenant = temps.elapsed_secs();
    s.voix.retain(|e| commands.get_entity(*e).is_ok());
    let etat = &state.0;
    let affichage = etat.affichage.as_ref();
    s.lances.fermer(maintenant);
    let clic = souris.just_pressed(MouseButton::Left) && survols.iter().any(|r| r.cursor_over());
    let retours: Vec<Retour> = retours.read().copied().collect();
    interface(s, etat, (clic, &retours), maintenant);
    let (Some(v), Some((camera, oeil))) = (&vue.0, oreille(&cameras, &globe)) else {
        s.vu = etat.tick_unites;
        s.attente.retain(|a| a.rang.is_none());
        jouer(&mut commands, s, maintenant, &volumes, None);
        return;
    };
    let ici = |p: Pos, h: f32| ecouter(&oeil, crate::app::sol(v, Some(&terrain), p) + Vec3::Z * h);
    // Nouveaux tirs et explosions depuis le dernier tick joué.
    let mut nouveaux: Vec<(f32, Nouveau)> = Vec::new();
    if s.vu > 0 {
        for (t, recu) in etat.tirs.iter().filter(|(_, r)| *r > s.vu) {
            let e = ici(t.de, f32::from(t.hauteur));
            let h = (*recu ^ u64::from(t.de.local[0].to_bits())) as usize;
            let arme = etat.catalogue.as_ref().and_then(|c| c.armes().get(usize::from(t.arme)));
            // Un jet d'eau ne claque pas comme un coup de feu : il coule.
            if let Some(a) = arme.filter(|a| a.lance()) {
                s.lances.ouvrir(t, a, maintenant);
                continue;
            }
            let (rang, portee) = match classe(arme) {
                Classe::Fusil => (FUSILS[h % 3], TIR),
                Classe::Mitrailleuse => (MITRAILLEUSES[h % 2], TIR),
                Classe::Canon => (CANON_25, CANON),
                Classe::CanonLourd => (CANON_120, CANON),
            };
            let noms = arme.map(|a| sons_du_tir(affichage, &a.id, e.distance > LOINTAIN_TIR)).unwrap_or_default();
            nouveaux.push((volume(portee, e.distance), (noms, Some(rang), e)));
        }
        for (x, _) in etat.explosions.iter().filter(|(_, r)| *r > s.vu) {
            let e = ici(x.pos, 0.0);
            let rang = if x.incendiaire || x.rayon >= 30 { EXPLOSION_LOURDE } else { EXPLOSION };
            let noms = son_explosion(x.rayon, x.incendiaire, e.distance > LOINTAIN_EXPLOSION);
            nouveaux.push((volume(BOUM, e.distance), (noms, Some(rang), e)));
        }
        for m in etat.munitions.iter().filter(|m| !s.lancees.contains(&m.numero)) {
            // Une bombe tombe sans bruit ; une munition tirée du sol a le tir de son arme ; l'eau d'un largage, qui tombe
            // longtemps, a sa boucle.
            let bombe = etat.catalogue.as_ref().and_then(|c| c.bombes().get(usize::from(m.bombe)));
            let bruit = bruit_de_munition(etat, m.bombe, Occasion::Depart);
            if let Some(nom) = bruit.filter(|_| bombe.is_some_and(|b| b.eau.is_none())) {
                let e = ici(m.pos, f32::from(m.hauteur) / 10.0);
                nouveaux.push((volume(CANON, e.distance), (vec![nom.to_owned()], None, e)));
            }
        }
    }
    s.vu = etat.tick_unites;
    // Obus qui arrivent : un sifflement, une fois, s'ils tombent près de l'oreille.
    let presents: HashSet<u32> = etat.munitions.iter().map(|m| m.numero).collect();
    s.siffles.retain(|n| presents.contains(n));
    s.lancees.clone_from(&presents);
    for m in &etat.munitions {
        let Some(nom) = bruit_de_munition(etat, m.bombe, Occasion::Arrivee) else { continue };
        let reste = f32::from(m.reste) / beta1_common::protocol::TICKS_PER_SECOND as f32;
        if reste <= SIFFLEMENT.0 && !s.siffles.contains(&m.numero) {
            let e = ici(m.but, 0.0);
            if e.distance < SIFFLEMENT.1 {
                s.siffles.insert(m.numero);
                let vol = volume(Portee { reference: 150.0, gain: 0.6 }, e.distance);
                // Tout de suite : il précède l'obus.
                nouveaux.push((vol, (vec![nom.to_owned()], None, Ecoute { distance: 0.0, ..e })));
            }
        }
    }
    // Bâtiments qui s'effondrent, plus fort s'ils sont grands.
    for b in effondrements.read() {
        let e = ici(b.centre, 0.0);
        let vol = volume(FRACAS, e.distance) * (b.rayon * b.hauteur / 200.0).clamp(0.3, 1.0);
        nouveaux.push((vol, (vec!["effondrement".to_owned()], None, e)));
    }
    // Cris : un zombie proche de temps en temps, plus souvent s'ils chassent.
    if maintenant >= s.prochain_cri {
        let proches: Vec<(Ecoute, bool)> = etat
            .zombies
            .positions_etats(0.0)
            .map(|(p, e)| (ici(p, 0.0), e == ETAT_CHASSE))
            .filter(|(e, _)| volume(CRI, e.distance) > 0.0)
            .collect();
        let chasse = proches.iter().any(|(_, c)| *c);
        let tirage = s.tirer();
        if let Some(&(e, _)) = proches.get(tirage as usize % proches.len().max(1)) {
            let rang = ZOMBIES.start + (tirage >> 16) as usize % ZOMBIES.len();
            nouveaux.push((volume(CRI, e.distance), (Vec::new(), Some(rang), e)));
        }
        let pause = if chasse { 0.6 } else { 2.0 } / (proches.len() as f32).sqrt().max(1.0);
        s.prochain_cri = maintenant + pause * (0.5 + (tirage >> 40) as f32 / (1u64 << 24) as f32);
    }
    for (volume, (noms, rang, e)) in plus_forts(nouveaux, PAR_IMAGE) {
        // Demandés dès maintenant : reçus, souvent, avant l'arrivée du son.
        s.choisir(&noms, None);
        let vitesse = 0.94 + (s.tirer() % 1000) as f32 / 1000.0 * 0.12;
        let (t, cote) = (maintenant + e.distance / SON, Some(e.cote));
        s.attente.push(Attente { t, noms, rang, volume, vitesse, canal: Canal::Effets, cote });
    }
    jouer(&mut commands, s, maintenant, &volumes, Some(camera));
}

/// Le bruit d'une munition en vol, de rang `bombe` au catalogue, à cette occasion.
fn bruit_de_munition(etat: &crate::state::ClientState, bombe: u16, occasion: Occasion) -> Option<&str> {
    let b = etat.catalogue.as_ref()?.bombes().get(usize::from(bombe))?;
    etat.affichage.as_ref()?.bruit(occasion, &b.id)
}

/// Joue les sons ponctuels arrivés, s'il reste des voix, au volume de leur catégorie, du côté de `camera` d'où ils viennent.
fn jouer(commands: &mut Commands, s: &mut SonsRes, maintenant: f32, volumes: &Volumes, camera: Option<Entity>) {
    let (prets, reste): (Vec<Attente>, Vec<Attente>) = s.attente.drain(..).partition(|a| a.t <= maintenant);
    s.attente = reste;
    for mut a in prets {
        a.volume *= volumes.gain(a.canal);
        if a.volume < SEUIL || s.voix.len() >= VOIX {
            continue;
        }
        let Some(h) = s.choisir(&a.noms, a.rang) else { continue };
        let reglages = PlaybackSettings { speed: a.vitesse, ..PlaybackSettings::DESPAWN };
        s.voix.push(cote::lancer(commands, camera, (AudioPlayer(h), a.volume, a.cote), reglages));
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

/// Bruits candidats d'une sorte.
type Candidats<'a> = Vec<Voulue<'a>>;

/// Un bruit entendu en `e`, d'autant plus fort que `part` est grande.
fn situe(boucle: Boucle, (portee, e, part): (Portee, Ecoute, f32), vitesse: f32, nom: Option<&str>) -> Voulue<'_> {
    Voulue { boucle, volume: volume(portee, e.distance) * part, vitesse, nom, cote: Some(e.cote) }
}

/// Aéronefs : rotors au `regime` de leur modèle, moteurs des avions en vol, petits moteurs des drones en vol ; chacun
/// a le bruit que lui donnent les données du jeu, à la montée aussi, sinon celui de sa famille ; `ecoute` : ce qu'on
/// entend d'une position et d'une hauteur (m).
fn aeronefs<'a>(
    etat: &'a crate::state::ClientState,
    ex: &Extrapolees,
    regime: impl Fn(u32) -> Option<f32>,
    ecoute: impl Fn(Pos, f32) -> Ecoute,
) -> [Candidats<'a>; 3] {
    let [mut rotors, mut reacteurs, mut moteurs] = [const { Vec::new() }; 3];
    for a in &etat.aeronefs {
        let Some(p) = ex.position(a.numero) else { continue };
        let e = ecoute(p, ex.hauteur(a.numero).unwrap_or(0.0));
        let ty = etat.catalogue.as_ref().and_then(|c| c.aeronefs().get(usize::from(a.genre)));
        let en_vol = a.phase != PhaseVol::Pose;
        let connu = etat.affichage.as_ref().zip(ty);
        let bruit = |o| connu.and_then(|(x, t)| x.bruit(o, &t.id));
        let nom = (a.phase == PhaseVol::Montee).then_some(Occasion::Montee).and_then(bruit);
        let nom = nom.or_else(|| bruit(Occasion::Vol));
        match ty {
            _ if connu.is_some_and(|(x, t)| x.signe(GenreModele::Aeronef, &t.id) == Some(Signe::Drone)) => {
                if en_vol {
                    // À défaut du sien, un moteur de voiture lu plus vite.
                    let vitesse = if nom.is_some() { 1.0 } else { 1.8 };
                    moteurs.push(situe(Boucle::Moteur(a.numero), (MOTEURS, e, 0.5), vitesse, nom));
                }
            }
            Some(t) if t.voilure_fixe.is_some() => {
                if en_vol {
                    reacteurs.push(situe(Boucle::Reacteur(a.numero), (REACTEURS, e, 1.0), 1.0, nom));
                }
            }
            _ => {
                let regime = regime(a.numero).unwrap_or(if en_vol { 1.0 } else { 0.0 });
                if regime > 0.05 {
                    rotors.push(situe(Boucle::Rotor(a.numero), (ROTORS, e, regime), 0.55 + 0.45 * regime, nom));
                }
            }
        }
    }
    [rotors, reacteurs, moteurs]
}

/// Moteurs des véhicules en marche, au bruit de leur classe d'itinéraire ; `ecoute` : ce qu'on entend d'une position.
fn vehicules_en_marche<'a>(
    etat: &'a crate::state::ClientState,
    ex: &Extrapolees,
    ecoute: impl Fn(Pos) -> Ecoute,
) -> Candidats<'a> {
    let en_marche = etat.unites.iter().filter(|u| u.vehicule.is_some() && u.drapeaux & U_EN_MARCHE != 0);
    let moteur = |u: &beta1_common::protocol::UniteVue| {
        let e = ecoute(ex.position(u.numero).unwrap_or(u.pos));
        let itineraire = etat.catalogue.as_ref().and_then(|c| {
            c.unites().get(usize::from(u.genre)).and_then(|t| c.itineraires().get(t.itineraire.0 as usize))
        });
        let vitesse = if itineraire.is_some_and(|i| i.chenille) { 0.8 } else { 1.0 };
        let nom = itineraire.and_then(|i| etat.affichage.as_ref()?.bruit(Occasion::Route, &i.id));
        situe(Boucle::Moteur(u.numero), (MOTEURS, e, 1.0), vitesse, nom)
    };
    en_marche.map(moteur).collect()
}

/// Moteurs des navires et des trains qui font route ; `ecoute` : ce qu'on entend d'une position.
fn navires_et_trains(
    etat: &crate::state::ClientState,
    ex: &Extrapolees,
    ecoute: impl Fn(Pos) -> Ecoute,
) -> (Candidats<'static>, Candidats<'static>) {
    let ici = |n: u32, p: Pos| ecoute(ex.position(n).unwrap_or(p));
    let navires = etat.navires.iter().filter(|n| !n.echoue && ex.mouvement(n.numero).is_some_and(|m| m.vitesse > 0.3));
    let navires = navires.map(|n| {
        let e = ici(n.numero, n.pos);
        situe(Boucle::Navire(n.numero), (NAVIRES, e, 1.0), 1.0, Some("moteur-navire"))
    });
    let trains = etat.trains.iter().filter(|t| t.vitesse > 0);
    let trains = trains.map(|t| {
        let e = ici(t.numero, t.pos());
        situe(Boucle::Train(t.numero), (TRAINS, e, 1.0), 1.0, Some("moteur-train"))
    });
    (navires.collect(), trains.collect())
}

/// Bruits en boucle voulus à cette image, vus de la caméra posée en `oeil` ; `regime` : celui des rotors d'un aéronef.
fn voulues<'a>(
    (etat, ex, lances): (&'a crate::state::ClientState, &Extrapolees, &Lances),
    vue: Option<&crate::vue::Vue>,
    terrain: &Terrain,
    (hauteur, oeil, [proches, chasseurs]): (f32, Option<Transform>, [usize; 2]),
    regime: impl Fn(u32) -> Option<f32>,
) -> Vec<Voulue<'a>> {
    // Vent : selon sa force, plus fort en altitude ; partout, même sur le globe.
    let vent = etat.meteo.vent_ms();
    let force = (vent[0].hypot(vent[1]) / 15.0).clamp(0.0, 1.0);
    let haut = (hauteur / 2000.0).clamp(0.0, 1.0);
    let volume_du_vent = 0.05 + 0.3 * force + 0.05 * haut;
    let mut voulues = vec![Voulue {
        boucle: Boucle::Vent,
        volume: volume_du_vent,
        vitesse: 0.9 + 0.2 * force,
        nom: None,
        cote: None,
    }];
    let (Some(v), Some(oeil)) = (vue, oeil) else { return voulues };
    let ici = |p: Pos, h: f32| ecouter(&oeil, crate::app::sol(v, Some(terrain), p) + Vec3::Z * h);
    let rivage = rivage::chercher(v.centre, |p| terrain.en_mer(p));
    voulues.extend(rivage::voulues(&rivage, v.centre, etat.meteo.vagues_m(), |p| ici(p, 0.0)));
    // Pluie, selon son intensité ; oiseaux, par temps calme, près du sol, sur la terre.
    let pluie = etat.meteo.pluie_mmh();
    let bas = 1.0 - (hauteur / 600.0).clamp(0.0, 1.0);
    if pluie > 0.0 {
        voulues.push(Voulue::fond(Boucle::Pluie, (0.05 + pluie / 25.0).min(0.25) * (0.4 + 0.6 * bas), "pluie"));
    } else if force < 0.5 && rivage.part < 0.55 {
        voulues.push(Voulue::fond(Boucle::Oiseaux, 0.05 * bas, "oiseaux"));
    }
    voulues.extend(alentours::voulues(etat, lances, (v, terrain), &ici, bas));
    // Zombies proches : la rumeur de la foule, et la course de ceux qui chassent.
    if proches > 3 {
        voulues.push(Voulue::fond(Boucle::Foule, 0.5 * (proches as f32 / 40.0).min(1.0), "zombies-foule"));
    }
    if chasseurs > 2 {
        voulues.push(Voulue::fond(Boucle::Course, 0.45 * (chasseurs as f32 / 20.0).min(1.0), "zombies-course"));
    }
    let [rotors, reacteurs, mut moteurs] = aeronefs(etat, ex, regime, ici);
    moteurs.extend(vehicules_en_marche(etat, ex, |p| ici(p, 0.0)));
    let (navires, trains) = navires_et_trains(etat, ex, |p| ici(p, 0.0));
    for (liste, n) in [(rotors, 4), (reacteurs, 2), (moteurs, 6), (navires, 2), (trains, 2)] {
        let liste = liste.into_iter().map(|x| (x.volume, x)).collect();
        voulues.extend(plus_forts(liste, n).into_iter().map(|(_, x)| x));
    }
    voulues
}

/// Zombies à moins de [`RUMEUR`] m de l'œil, et parmi eux ceux qui chassent. L'altitude ne se lit que pour ceux qui sont
/// assez près à plat : ils sont des milliers.
fn rumeur(etat: &crate::state::ClientState, v: &crate::vue::Vue, terrain: &Terrain, oeil: Transform) -> [usize; 2] {
    let pres = |p: Pos| {
        let a_plat = Vec2::from(v.monde(p)).distance(oeil.translation.truncate());
        a_plat < RUMEUR && ecouter(&oeil, crate::app::sol(v, Some(terrain), p)).distance < RUMEUR
    };
    let proches = etat.zombies.positions_etats(0.0).filter(|(p, _)| pres(*p));
    proches.fold([0, 0], |[tous, chasseurs], (_, e)| [tous + 1, chasseurs + usize::from(e == ETAT_CHASSE)])
}

/// Bruits situés en cours, et leur place contre la caméra.
type Situes<'w, 's> = Query<'w, 's, (&'static mut SpatialAudioSink, &'static mut Transform), Without<CameraPrincipale>>;

/// Bruits en boucle : voulus à cette image, lancés, réglés ou arrêtés.
#[allow(clippy::too_many_arguments)]
fn boucles(
    mut commands: Commands,
    mut s: ResMut<SonsRes>,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    ex: Res<Extrapolees>,
    serveur: Res<ServeurRes>,
    vehicules: Res<crate::vehicules::VehiculesRes>,
    cameras: Cameras,
    (mut sinks, mut situes): (Query<&mut AudioSink>, Situes),
    volumes: Res<Volumes>,
    sources: Res<Assets<AudioSource>>,
    mut vents: ResMut<Assets<Vent>>,
    mut nappes: ResMut<Assets<Nappe>>,
) {
    let s = &mut *s;
    let hauteur = cameras.single().map_or(0.0, |(_, t)| t.translation.z);
    let (camera, oeil) = oreille(&cameras, &globe).unzip();
    let regime = |n| vehicules.regime(n);
    // Les zombies ne se recomptent qu'à chaque état reçu : la rumeur n'en change pas plus vite.
    if let (Some(v), Some(oeil)) = (&vue.0, oeil)
        && s.rumeur.0 != state.0.zombies.tick
    {
        s.rumeur = (state.0.zombies.tick, rumeur(&state.0, v, &terrain, oeil));
    }
    let oreille = (hauteur, oeil, s.rumeur.1);
    let mut voulues = voulues((&state.0, &ex, &s.lances), vue.0.as_ref(), &terrain, oreille, regime);
    // Musique : au menu principal seulement.
    if serveur.au_menu() {
        voulues.push(Voulue::fond(Boucle::Musique, 0.35, "musique-menu"));
    }
    // Arrêt de celles qui ne sont plus voulues.
    s.boucles.retain(|b, e| {
        let garde = voulues.iter().any(|v| v.boucle == *b && v.volume > 0.0);
        if !garde {
            commands.entity(*e).despawn();
        }
        garde
    });
    for Voulue { boucle: b, volume: vol, vitesse, nom, cote } in voulues {
        if vol <= 0.0 {
            continue;
        }
        let vol = vol * volumes.gain(b.canal());
        match s.boucles.get(&b) {
            Some(e) => {
                if let Ok(mut sink) = sinks.get_mut(*e) {
                    sink.set_volume(Volume::Linear(vol));
                    sink.set_speed(vitesse);
                } else if let Ok((mut sink, mut place)) = situes.get_mut(*e) {
                    sink.set_volume(cote::de_face(vol));
                    sink.set_speed(vitesse);
                    *place = cote::place(cote.unwrap_or(0.0));
                }
            }
            None => {
                let rang = match b {
                    Boucle::Rotor(_) => Some(ROTOR),
                    Boucle::Reacteur(_) => Some(REACTEUR),
                    Boucle::Moteur(_) => Some(MOTEUR),
                    _ => None,
                };
                let reglages = PlaybackSettings { speed: vitesse, ..default() };
                if b == Boucle::Vent {
                    let vent = vents.add(Vent { graine: s.tirer() });
                    s.boucles.insert(b, cote::lancer(&mut commands, camera, (AudioPlayer(vent), vol, cote), reglages));
                    continue;
                }
                let noms: Vec<String> = nom.into_iter().map(str::to_owned).collect();
                let Some(h) = s.choisir(&noms, rang) else { continue };
                if b.nappe() {
                    // Décodée une fois ; trop courte, elle reste une boucle.
                    let decodee = match s.nappes.get(&b) {
                        Some((source, n)) if *source == h.id() => n.clone(),
                        _ => {
                            let Some(source) = sources.get(&h) else { continue };
                            let n = Nappe::new(source, s.tirer()).map(|n| nappes.add(n));
                            s.nappes.insert(b, (h.id(), n.clone()));
                            n
                        }
                    };
                    if let Some(n) = decodee {
                        s.boucles.insert(b, cote::lancer(&mut commands, camera, (AudioPlayer(n), vol, cote), reglages));
                        continue;
                    }
                }
                // Départ décalé dans la boucle : deux rotors ne battent pas ensemble.
                let depart = std::time::Duration::from_millis(s.tirer() % 3000);
                let mode = bevy::audio::PlaybackMode::Loop;
                let reglages = PlaybackSettings { mode, start_position: Some(depart), ..reglages };
                s.boucles.insert(b, cote::lancer(&mut commands, camera, (AudioPlayer(h), vol, cote), reglages));
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Ce que des gestes font entendre à cette image, une fois chacun, quel que soit leur nombre.
    #[test]
    fn un_geste_s_entend_une_fois_par_image() {
        let entendus = |retours: &[Retour]| -> Vec<String> {
            let mut s = SonsRes::default();
            interface(&mut s, &crate::state::ClientState::default(), (false, retours), 1.0);
            s.attente.iter().map(|a| a.noms.last().cloned().unwrap_or_default()).collect()
        };
        assert!(entendus(&[]).is_empty());
        assert_eq!(entendus(&[Retour::Choix, Retour::Choix]), ["interface-clic"]);
        assert_eq!(entendus(&[Retour::Ordre, Retour::Ordre]), ["interface-ordre"]);
        assert_eq!(entendus(&[Retour::Ordre, Retour::Choix]), ["interface-clic", "interface-ordre"]);
    }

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
    fn sons_des_objets() {
        use beta1_common::affichage::bruits::Bruit;
        let bruit = |occasion, id: &str, son: &str| Bruit { occasion, id: id.into(), son: son.into() };
        let bruits = vec![
            bruit(Occasion::Tir, "canon-155", "depart-155"),
            bruit(Occasion::Tir, "minimi", "tir-minimi"),
            bruit(Occasion::TirLointain, "minimi", "tir-minimi-lointain"),
        ];
        let contenu = crate::batiments::tests::affichage().contenu().clone();
        let a = Affichage::new(beta1_common::affichage::Contenu { bruits, ..contenu }).unwrap_or_else(|_| panic!());
        assert_eq!(sons_du_tir(Some(&a), "minimi", false), ["tir-minimi"]);
        assert_eq!(sons_du_tir(Some(&a), "minimi", true), ["tir-minimi-lointain", "tir-minimi"]);
        assert_eq!(sons_du_tir(Some(&a), "canon-155", true), ["depart-155"], "le même de loin");
        // Rien pour elle, ou affichage pas encore reçu : le son générique de sa classe.
        assert!(sons_du_tir(Some(&a), "canon-25", true).is_empty() && sons_du_tir(None, "minimi", true).is_empty());
        assert_eq!(son_explosion(50, false, false), ["explosion-obus"]);
        assert_eq!(son_explosion(30, true, true), ["explosion-bombe-lointaine", "explosion-bombe"]);
        assert_eq!(son_explosion(60, false, false), ["explosion-roquette"]);
        assert_eq!(son_explosion(5, false, false), ["explosion-grenade"]);
        assert!(nom_sur("tir-hk416f") && !nom_sur("../x") && !nom_sur(""));
    }

    #[test]
    fn plus_forts_d_abord() {
        let c = vec![(0.1, 'a'), (0.0, 'b'), (0.9, 'c'), (0.5, 'd')];
        assert_eq!(plus_forts(c, 2), [(0.9, 'c'), (0.5, 'd')]);
    }

    /// WAV PCM 16 bits mono de `n` échantillons.
    pub(crate) fn wav(n: u32) -> Vec<u8> {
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
        assert!(valide(&bon));
        // Tronqué : le bloc data déborde.
        assert!(!valide(&bon[..bon.len() - 10]));
        // Pas du PCM 16 bits.
        let mut flottant = bon.clone();
        flottant[20] = 3;
        assert!(!valide(&flottant));
        // Taille de bloc démesurée (débordement).
        let mut enorme = bon.clone();
        enorme[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(!valide(&enorme));
        assert!(!valide(b"RIFF"));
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
                extinction: None,
                vitesse: 900.0,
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
            servie: None,
            tuyaux: 0.0,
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
        assert_eq!(FICHIERS[EXPLOSION_LOURDE], "explosion_1.wav");
        assert!(ZOMBIES.clone().all(|k| FICHIERS[k].starts_with("zombie_")));
        assert!(MITRAILLEUSES.iter().all(|&k| FICHIERS[k].starts_with("mitrailleuse_")));
    }
}
