//! Réseau du client, en threads. Le WebSocket vit dans un thread qui alterne envois et lectures
//! (lecture bornée à quelques millisecondes) ; chaque requête HTTP part dans
//! un thread (l'appelant borne déjà les requêtes en vol). Les réponses
//! remplissent des queues que l'application Bevy vide à chaque frame.
//!
//! Serveur : `LBDF_SERVEUR` (défaut `https://srv.labatailledefrance.fr`) pour
//! les données ; WebSocket `/ws` sur le même hôte, ou `LBDF_WS`. Essais :
//! `LBDF_ASSETS=dossier` lit la publication d'assets sur le disque.
//!
//! TLS (H-06, 2026-12-12) : certificats vérifiés par le magasin du système
//! (`rustls-platform-verifier`), en HTTPS comme en WSS, sans option pour en ignorer un ;
//! seules les variables d'essai joignent encore un serveur en clair. Un serveur
//! personnalisé est une source non fiable (F-03) : réponses bornées en taille, puis
//! décodées par les lecteurs stricts de beta1-common.

use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy::log::debug;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::cache;
use crate::disque;
use crate::repli::{self, Repli};
use crate::state::Rupture;

/// Serveur par défaut.
const SERVEUR: &str = "https://srv.labatailledefrance.fr";

/// Racine HTTP du serveur de données, une fois choisie.
static BASE: OnceLock<String> = OnceLock::new();

/// Racine HTTP du serveur de données, sans `/` final.
pub(crate) fn base() -> &'static str {
    BASE.get_or_init(|| {
        // `LBDF_OFFICIEL` (essais) : le serveur du menu, à la place du serveur officiel.
        std::env::var("LBDF_SERVEUR")
            .or_else(|_| std::env::var("LBDF_OFFICIEL"))
            .unwrap_or_else(|_| SERVEUR.to_owned())
            .trim_end_matches('/')
            .to_owned()
    })
}

/// Événement réseau.
pub enum NetEvent {
    /// Message binaire reçu.
    Message(Vec<u8>),
    /// Connexion fermée, ou jamais ouverte.
    Closed(Fin),
}

/// Comment une connexion a fini.
pub struct Fin {
    pub rupture: Rupture,
    /// Ce qu'en dit le réseau, pour le journal.
    pub cause: String,
    /// Temps passé depuis son ouverture ; `None` si elle ne s'est pas ouverte.
    pub duree: Option<Duration>,
}

impl Fin {
    fn coupure(cause: &str, e: &tungstenite::Error) -> Fin {
        Fin { rupture: Rupture::Coupure, cause: format!("{cause} : {e}"), duree: None }
    }

    /// L'erreur d'une lecture : la fin d'une fermeture en règle, ou une coupure.
    fn de_lecture(e: &tungstenite::Error) -> Fin {
        match e {
            tungstenite::Error::ConnectionClosed => Fin::du_serveur("fermée par le serveur"),
            e => Fin::coupure("erreur de lecture", e),
        }
    }

    fn du_serveur(cause: &str) -> Fin {
        Fin { rupture: Rupture::Serveur, cause: cause.to_owned(), duree: None }
    }
}

/// Connexion au serveur.
pub struct Connection {
    recus: Receiver<NetEvent>,
    envois: Sender<Vec<u8>>,
    ouverte: Arc<AtomicBool>,
}

/// Lecture bornée sur le flux TCP sous-jacent : le thread peut envoyer entre deux lectures.
fn borner(ws: &WebSocket<MaybeTlsStream<std::net::TcpStream>>) {
    let d = Some(Duration::from_millis(5));
    let _ = match ws.get_ref() {
        MaybeTlsStream::Plain(s) => s.set_read_timeout(d),
        MaybeTlsStream::Rustls(s) => s.get_ref().set_read_timeout(d),
        _ => Ok(()),
    };
}

/// Configuration TLS du WebSocket : le magasin de certificats du système.
fn tls() -> Result<Arc<rustls::ClientConfig>, String> {
    static C: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    C.get_or_init(|| {
        use rustls_platform_verifier::ConfigVerifierExt;
        rustls::ClientConfig::with_platform_verifier().map(Arc::new).map_err(|e| format!("TLS : {e}"))
    })
    .clone()
}

/// Ouvre le WebSocket : `wss://` vérifié par le magasin du système ; `ws://`, en clair,
/// pour les seuls essais locaux (`LBDF_WS`).
fn ouvrir(url: &str) -> Result<WebSocket<MaybeTlsStream<TcpStream>>, String> {
    use tungstenite::client::IntoClientRequest;
    joignable(url)?;
    let req = url.into_client_request().map_err(|e| e.to_string())?;
    let chiffre = req.uri().scheme_str() == Some("wss");
    let hote = req.uri().host().ok_or("URL sans hôte")?.trim_start_matches('[').trim_end_matches(']').to_owned();
    let port = req.uri().port_u16().unwrap_or(if chiffre { 443 } else { 80 });
    let tcp = TcpStream::connect((hote.as_str(), port)).map_err(|e| e.to_string())?;
    let connecteur = if chiffre { tungstenite::Connector::Rustls(tls()?) } else { tungstenite::Connector::Plain };
    tungstenite::client_tls_with_config(req, tcp, None, Some(connecteur)).map(|(ws, _)| ws).map_err(|e| e.to_string())
}

fn attente(e: &tungstenite::Error) -> bool {
    matches!(e, tungstenite::Error::Io(io) if matches!(io.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
}

impl Connection {
    /// Ouvre la connexion dans un thread ; `hello` est envoyé dès l'ouverture.
    pub fn open(url: &str, hello: Vec<u8>) -> Result<Connection, String> {
        let (tx_recus, recus) = channel();
        let (envois, rx_envois) = channel::<Vec<u8>>();
        let ouverte = Arc::new(AtomicBool::new(false));
        let (url, o) = (url.to_owned(), ouverte.clone());
        std::thread::Builder::new()
            .name("websocket".into())
            .spawn(move || {
                let mut ws = match ouvrir(&url) {
                    Ok(ws) => ws,
                    Err(e) => {
                        let cause = format!("{url} ne s'ouvre pas : {e}");
                        let _ = tx_recus.send(NetEvent::Closed(Fin { rupture: Rupture::Coupure, cause, duree: None }));
                        return;
                    }
                };
                borner(&ws);
                let ouverte = Instant::now();
                if let Err(e) = ws.send(Message::Binary(hello.into())) {
                    let _ = tx_recus.send(NetEvent::Closed(Fin::coupure("erreur d'envoi du handshake", &e)));
                    return;
                }
                o.store(true, Ordering::Relaxed);
                let fin = 'boucle: loop {
                    while let Ok(b) = rx_envois.try_recv() {
                        if let Err(e) = ws.send(Message::Binary(b.into()))
                            && !attente(&e)
                        {
                            break 'boucle Fin::coupure("erreur d'envoi", &e);
                        }
                    }
                    match ws.read() {
                        Ok(Message::Binary(b)) => {
                            if tx_recus.send(NetEvent::Message(b.to_vec())).is_err() {
                                // Le client se ferme : plus personne n'écoute.
                                return;
                            }
                        }
                        Ok(Message::Close(c)) => {
                            let code = c.map_or_else(|| "sans code".to_owned(), |c| format!("code {}", c.code));
                            break Fin::du_serveur(&format!("fermée par le serveur, {code}"));
                        }
                        Ok(_) => {}
                        Err(e) if attente(&e) => {
                            // Pong en attente (réponse automatique aux pings) : vidé ici.
                            let _ = ws.flush();
                        }
                        Err(e) => break Fin::de_lecture(&e),
                    }
                };
                o.store(false, Ordering::Relaxed);
                let _ = tx_recus.send(NetEvent::Closed(Fin { duree: Some(ouverte.elapsed()), ..fin }));
            })
            .map_err(|e| e.to_string())?;
        Ok(Connection { recus, envois, ouverte })
    }

    /// Connexion ouverte, sans réseau (essais) : avec elle, de quoi dire ce que le serveur envoie, et de quoi lire ce
    /// que le client lui envoie.
    #[cfg(test)]
    pub(crate) fn d_essai() -> (Connection, Sender<NetEvent>, Receiver<Vec<u8>>) {
        let (du_serveur, recus) = channel();
        let (envois, du_client) = channel();
        (Connection { recus, envois, ouverte: Arc::new(AtomicBool::new(true)) }, du_serveur, du_client)
    }

    /// Événements reçus depuis le dernier appel.
    pub fn drain(&self) -> Vec<NetEvent> {
        self.recus.try_iter().collect()
    }

    /// Envoie un message, si la connexion est ouverte (sinon il est perdu : la vue se renverra).
    pub fn send(&self, b: &[u8]) -> bool {
        self.ouverte.load(Ordering::Relaxed) && self.envois.send(b.to_vec()).is_ok()
    }
}

/// URL du WebSocket : `LBDF_WS`, sinon `/ws` sur l'hôte de `LBDF_SERVEUR`.
pub fn server_url() -> String {
    std::env::var("LBDF_WS").unwrap_or_else(|_| ws_de(base()))
}

/// `/ws` sur l'hôte du serveur de données `base` : chiffré (`wss://`) si `base` l'est.
fn ws_de(base: &str) -> String {
    match base.split_once("://") {
        Some(("https", hote)) => format!("wss://{hote}/ws"),
        Some((_, hote)) => format!("ws://{hote}/ws"),
        None => format!("ws://{base}/ws"),
    }
}

/// Échec d'une requête HTTP.
#[derive(Debug, Clone)]
pub enum Echec {
    /// Le serveur de données limite le débit (429, ou 503) : réessayer après la pause.
    Sature,
    /// Autre échec (réseau, statut, corps) : définitif pour cette ressource.
    Autre(String),
}

impl std::fmt::Display for Echec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Echec::Sature => f.write_str("serveur de données saturé"),
            Echec::Autre(e) => f.write_str(e),
        }
    }
}

/// Repli commun à toutes les requêtes : la limite de l'ingress vaut pour toute l'adresse IP.
static REPLI: Mutex<Option<Repli>> = Mutex::new(None);

fn repli<T>(f: impl FnOnce(&mut Repli) -> T) -> T {
    let mut g = REPLI.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Repli::default))
}

/// Horloge des requêtes (s).
fn maintenant() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Aléa du repli (pas besoin de qualité cryptographique).
fn alea() -> f64 {
    let n = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    (crate::batiments::hacher(u64::from(n)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Pas de requête nouvelle pendant une pause du repli.
pub fn en_pause() -> bool {
    repli(|r| r.en_pause(maintenant()))
}

/// Le lien ne suit plus : une requête de tiles à la fois.
static MENAGER: AtomicBool = AtomicBool::new(false);

/// Ménage le lien, ou non : le serveur mesure le retard de ses états et le dit (H-05). Les tiles passent par un autre
/// chemin, qui prend sa part du même lien ; sans cela, elles retarderaient les états.
pub fn menager(oui: bool) {
    MENAGER.store(oui, Ordering::Relaxed);
}

/// Faut-il ménager le lien ? Rien d'autre que ce que l'on regarde ne doit alors y passer.
pub fn a_menager() -> bool {
    MENAGER.load(Ordering::Relaxed)
}

/// Requêtes de tiles permises en vol, sur `au_plus` : une seule quand il faut ménager le lien, jamais aucune, le
/// terrain continue d'arriver.
pub fn permises(au_plus: usize) -> usize {
    if a_menager() { au_plus.min(1) } else { au_plus }
}

/// Secondes avant la reprise des requêtes (0 hors pause).
pub fn reprise_dans() -> f64 {
    repli(|r| r.reste(maintenant()))
}

/// Essais au plus d'une requête indispensable refusée par la limite de débit.
const ESSAIS: u32 = 12;

/// File des fichiers nombreux ([`Requetes::get_en_file`]) : le serveur n'en sert que seize à la fois à une adresse, carte
/// et relief compris, et refuse les autres. Des centaines de demandes d'un coup s'y épuiseraient en nouveaux essais.
static FILE: File = File::new(8);

/// Places d'une file d'attente.
struct File {
    libres: Mutex<usize>,
    reveil: Condvar,
}

impl File {
    const fn new(places: usize) -> File {
        File { libres: Mutex::new(places), reveil: Condvar::new() }
    }

    /// Attend une place, tenue jusqu'à ce que ce qu'elle rend soit lâché.
    fn entrer(&self) -> Place<'_> {
        let libres = self.libres.lock().unwrap_or_else(|e| e.into_inner());
        let mut libres = self.reveil.wait_while(libres, |n| *n == 0).unwrap_or_else(|e| e.into_inner());
        *libres -= 1;
        Place(self)
    }
}

struct Place<'a>(&'a File);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        *self.0.libres.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.0.reveil.notify_one();
    }
}

/// Corps d'une réponse, et décalage de son premier octet dans le fichier (0
/// si le serveur a rendu le fichier entier au lieu de la plage demandée).
pub struct Reponse {
    pub debut: u64,
    pub octets: Vec<u8>,
}

impl Reponse {
    /// Les octets `[a, b[` du fichier, si la réponse les contient.
    pub fn plage(&self, a: u64, b: u64) -> Option<&[u8]> {
        let (i, j) = (a.checked_sub(self.debut)? as usize, b.checked_sub(self.debut)? as usize);
        self.octets.get(i..j)
    }
}

/// Dans les essais, seule cette machine se joint : celui qui fait tourner l'application entière irait sinon sur la
/// partie officielle. Sans effet dans le jeu.
fn joignable(url: &str) -> Result<(), String> {
    let hote = url.split_once("://").map_or(url, |(_, reste)| reste);
    if cfg!(test) && !hote.starts_with("127.0.0.1:") {
        return Err(format!("les essais ne joignent aucun serveur ({url})"));
    }
    Ok(())
}

/// Client HTTP, commun à toutes les requêtes, pour joindre `url`.
fn agent(url: &str) -> Result<&'static ureq::Agent, String> {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    joignable(url)?;
    Ok(A.get_or_init(|| {
        let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            // Un lien lent mais vivant finit toujours ; muet, il est coupé en une demi-minute.
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(1800)))
            .build()
            .into()
    }))
}

/// Taille au plus d'une réponse (octets) : la plus grosse publication (planches d'effets)
/// fait moins de 64 Mio.
const MAX_REPONSE: u64 = 256 << 20;

/// Délai au plus d'une sonde de l'état d'un serveur.
const DELAI_SONDE: Duration = Duration::from_secs(6);

/// Résultat d'une sonde : l'état du serveur et la latence (ms).
pub type Sonde = Result<(crate::lancement::Etat, u32), String>;

/// Sonde l'état d'un serveur (`GET /etat`, H-01), dans un thread : l'état et la latence
/// (ms) arrivent dans `sortie`, sous la clé `cle`.
pub fn sonder<K: Send + 'static>(cle: K, url: String, sortie: Sender<(K, Sonde)>) {
    let _ = std::thread::Builder::new().name("sonde".into()).spawn(move || {
        let debut = std::time::Instant::now();
        let r = (|| {
            let mut rep = agent(&url)?
                .get(&url)
                .config()
                .timeout_global(Some(DELAI_SONDE))
                .build()
                .call()
                .map_err(|e| format!("injoignable : {e}"))?;
            let statut = rep.status().as_u16();
            if statut != 200 {
                return Err(format!("HTTP {statut}"));
            }
            let octets = rep
                .body_mut()
                .with_config()
                .limit(crate::lancement::MAX_ETAT as u64)
                .read_to_vec()
                .map_err(|e| e.to_string())?;
            let latence = debut.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
            crate::lancement::Etat::lire(&octets).map(|e| (e, latence))
        })();
        let _ = sortie.send((cle, r));
    });
}

/// Lit une URL d'un autre serveur que celui des données (`GET /catalogue` du menu), dans un
/// thread, bornée à `max` octets : la réponse arrive dans `sortie`.
pub fn obtenir(url: String, max: u64, sortie: Sender<Result<Vec<u8>, String>>) {
    let _ = std::thread::Builder::new().name("obtenir".into()).spawn(move || {
        let r = (|| {
            let mut rep = agent(&url)?.get(&url).call().map_err(|e| format!("injoignable : {e}"))?;
            let statut = rep.status().as_u16();
            if statut != 200 {
                return Err(format!("HTTP {statut}"));
            }
            rep.body_mut().with_config().limit(max).read_to_vec().map_err(|e| e.to_string())
        })();
        let _ = sortie.send(r);
    });
}

/// Requête bloquante (dans un thread) au serveur de données ; `Err(Sature)` sur un refus de
/// la limite de débit.
fn chercher(chemin: &str, plage: Option<(u64, u64)>) -> Result<Reponse, Echec> {
    requete(&format!("{}{chemin}", base()), plage, MAX_REPONSE)
}

/// `GET url`, les octets `[a, b[` seulement avec `plage`, corps de `max` octets au plus.
fn requete(url: &str, plage: Option<(u64, u64)>, max: u64) -> Result<Reponse, Echec> {
    let mut req = agent(url).map_err(Echec::Autre)?.get(url);
    if let Some((a, b)) = plage {
        req = req.header("Range", &format!("bytes={a}-{}", b.saturating_sub(1)));
    }
    let mut r = req.call().map_err(|e| Echec::Autre(format!("réseau ({url}) : {e}")))?;
    let statut = r.status().as_u16();
    if matches!(statut, 429 | 503) {
        let apres = r.headers().get("Retry-After").and_then(|v| v.to_str().ok()).and_then(repli::retry_after);
        let d = repli(|x| x.sature(maintenant(), apres, alea()));
        debug!("HTTP {statut} : pause de {d:.1} s");
        return Err(Echec::Sature);
    }
    if !(200..300).contains(&statut) {
        return Err(Echec::Autre(format!("HTTP {statut} : {url}")));
    }
    let debut = if statut == 206 { plage.map_or(0, |p| p.0) } else { 0 };
    let octets = r
        .body_mut()
        .with_config()
        .limit(max)
        .read_to_vec()
        .map_err(|e| Echec::Autre(format!("lecture ({url}) : {e}")))?;
    repli(|x| x.reussi(maintenant()));
    Ok(Reponse { debut, octets })
}

type Reponses<K> = Arc<Mutex<VecDeque<(K, Result<Reponse, Echec>)>>>;

/// Essais : `LBDF_ASSETS=dossier` (sortie de `assets convertir`, beta1-assets)
/// remplace les fichiers de la publication d'assets (`/assets/<id>/<chemin>`),
/// sans réseau ni cache ; `None` sans la variable ou pour une autre URL.
fn asset_local(url: &str) -> Option<Result<Reponse, Echec>> {
    asset_dans(std::path::Path::new(&std::env::var_os("LBDF_ASSETS")?), url)
}

/// Le fichier de l'URL d'asset `url` dans `dossier` ; un chemin qui en sortirait est refusé.
fn asset_dans(dossier: &std::path::Path, url: &str) -> Option<Result<Reponse, Echec>> {
    let relatif = url.strip_prefix("/assets/")?.split_once('/')?.1;
    // Ni `..`, ni séparateur ou lecteur de Windows (`a\..\b`, `C:`) : rien hors du dossier.
    if relatif.split('/').any(|s| s.is_empty() || s == "." || s == ".." || s.contains(['\\', ':'])) {
        return Some(Err(Echec::Autre(format!("LBDF_ASSETS : chemin refusé : {relatif}"))));
    }
    let chemin = dossier.join(relatif);
    Some(
        std::fs::read(&chemin)
            .map(|octets| Reponse { debut: 0, octets })
            .map_err(|e| Echec::Autre(format!("LBDF_ASSETS : {} : {e}", chemin.display()))),
    )
}

/// Les octets `[a, b[` de `url`, du cache ou du serveur (requête bloquante, dans un thread) ; gardés en
/// cache tels quels (index d'un paquet).
pub fn lire_plage(url: &str, a: u64, b: u64) -> Result<Reponse, Echec> {
    let entree = cache::morceau(url, a, b);
    if let Some(octets) = entree.as_ref().and_then(disque::lire) {
        return Ok(Reponse { debut: a, octets });
    }
    let r = chercher(url, Some((a, b)));
    if let (Some(e), Ok(rep)) = (entree, &r)
        && let Some(o) = rep.plage(a, (rep.debut + rep.octets.len() as u64).min(b))
    {
        disque::ecrire(e, o);
    }
    r
}

/// La plage `[a, b[` de `url` qui couvre les morceaux `(décalage, taille)` (requête bloquante, dans un
/// thread) : si tous sont en cache, pas de requête ; sinon la plage entière, et chaque morceau est gardé.
pub fn lire_morceaux(url: &str, (a, b): (u64, u64), morceaux: &[(u64, u64)]) -> Result<Reponse, Echec> {
    let entrees: Option<Vec<_>> = morceaux.iter().map(|&(o, l)| cache::morceau(url, o, o + l)).collect();
    if let Some(entrees) = &entrees {
        let mut octets = vec![0; (b - a) as usize];
        let tous = entrees.iter().zip(morceaux).all(|(e, &(o, l))| {
            match (disque::lire(e), octets.get_mut((o - a) as usize..(o + l - a) as usize)) {
                (Some(v), Some(dest)) if v.len() == dest.len() => {
                    dest.copy_from_slice(&v);
                    true
                }
                _ => false,
            }
        });
        if tous {
            return Ok(Reponse { debut: a, octets });
        }
    }
    let r = chercher(url, Some((a, b)));
    if let (Some(entrees), Ok(rep)) = (entrees, &r) {
        for (e, &(o, l)) in entrees.into_iter().zip(morceaux) {
            if let Some(v) = rep.plage(o, o + l) {
                disque::ecrire(e, v);
            }
        }
    }
    r
}

/// Un fichier entier, du cache ou du serveur, avec plusieurs essais (requête bloquante, dans un thread) ; `file` : celle où
/// attendre avant de le demander.
fn essentiel(url: &str, file: Option<&File>) -> Result<Reponse, Echec> {
    if let Some(r) = asset_local(url) {
        return r;
    }
    let entree = cache::fichier(url);
    if let Some(octets) = entree.as_ref().and_then(disque::lire) {
        return Ok(Reponse { debut: 0, octets });
    }
    let _place = file.map(File::entrer);
    let mut r = Err(Echec::Sature);
    for _ in 0..ESSAIS {
        std::thread::sleep(Duration::from_secs_f64(reprise_dans().min(60.0)));
        r = chercher(url, None);
        if !matches!(r, Err(Echec::Sature)) {
            break;
        }
    }
    if let (Some(e), Ok(rep)) = (entree, &r)
        && rep.debut == 0
    {
        disque::ecrire(e, &rep.octets);
    }
    r
}

/// Requêtes HTTP GET vers le serveur de données, réponses en octets, entières
/// ou par plage ; une queue vidée à chaque frame.
pub struct Requetes<K> {
    reponses: Reponses<K>,
}

fn lancer<K: Send + 'static>(q: &Reponses<K>, f: impl FnOnce() -> (K, Result<Reponse, Echec>) + Send + 'static) {
    let q = q.clone();
    std::thread::spawn(move || {
        let r = f();
        q.lock().unwrap_or_else(|e| e.into_inner()).push_back(r);
    });
}

impl<K: Copy + Send + 'static> Requetes<K> {
    pub fn new() -> Self {
        Requetes { reponses: Arc::default() }
    }

    /// `GET url` pour un fichier indispensable : lu dans le cache s'il est
    /// immuable et déjà là ; refusé par la limite de débit, il attend la fin
    /// de la pause et réessaie ([`ESSAIS`] fois au plus).
    pub fn get_essentiel(&self, cle: K, url: &str) {
        let url = url.to_owned();
        lancer(&self.reponses, move || (cle, essentiel(&url, None)));
    }

    /// Comme [`Self::get_essentiel`], pour un fichier parmi beaucoup d'autres (modèles, sons, icônes) : ce qui n'est pas
    /// dans le cache attend son tour dans la file.
    pub fn get_en_file(&self, cle: K, url: &str) {
        let url = url.to_owned();
        lancer(&self.reponses, move || (cle, essentiel(&url, Some(&FILE))));
    }

    /// `GET url` pour les octets `[a, b[` ([`lire_plage`]), dans un thread.
    pub fn get_plage(&self, cle: K, url: &str, a: u64, b: u64) {
        let url = url.to_owned();
        lancer(&self.reponses, move || (cle, lire_plage(&url, a, b)));
    }

    /// `GET url` pour une plage de morceaux ([`lire_morceaux`]), dans un thread.
    pub fn get_morceaux(&self, cle: K, url: &str, a: u64, b: u64, morceaux: Vec<(u64, u64)>) {
        let url = url.to_owned();
        lancer(&self.reponses, move || (cle, lire_morceaux(&url, (a, b), &morceaux)));
    }

    /// Réponses reçues depuis le dernier appel.
    pub fn drain(&self) -> Vec<(K, Result<Reponse, Echec>)> {
        self.reponses.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    /// Dans cet essai, le serveur de données est à `url`. Avant toute requête, et une fois par processus : `cargo
    /// nextest` en donne un à chaque essai.
    pub(crate) fn servir_depuis(url: &str) {
        assert_eq!(BASE.get_or_init(|| url.to_owned()), url, "un essai de ce processus a déjà choisi son serveur");
    }

    /// La requête HTTP reçue par `s`, jusqu'à la fin de ses en-têtes.
    pub(crate) fn recue(s: &mut TcpStream) -> String {
        let (mut requete, mut b) = (Vec::new(), [0u8; 1024]);
        while !requete.windows(4).any(|w| w == b"\r\n\r\n") {
            match s.read(&mut b) {
                Ok(0) | Err(_) => break,
                Ok(n) => requete.extend_from_slice(&b[..n]),
            }
        }
        String::from_utf8_lossy(&requete).into_owned()
    }

    /// Vingt demandes pour trois places : jamais plus de trois à la fois, et toutes passent.
    #[test]
    fn une_file_ne_deborde_pas() {
        use std::sync::atomic::AtomicUsize;
        let (file, dedans, pire, passees) =
            (File::new(3), AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..20 {
                s.spawn(|| {
                    let _place = file.entrer();
                    pire.fetch_max(dedans.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(2));
                    dedans.fetch_sub(1, Ordering::SeqCst);
                    passees.fetch_add(1, Ordering::SeqCst);
                });
            }
        });
        assert!(pire.into_inner() <= 3);
        assert_eq!((passees.into_inner(), *file.libres.lock().unwrap()), (20, 3));
    }

    #[test]
    fn websocket_sur_l_hote_des_donnees() {
        assert_eq!(ws_de("https://srv.labatailledefrance.fr"), "wss://srv.labatailledefrance.fr/ws");
        assert_eq!(ws_de("https://exemple.fr:8443"), "wss://exemple.fr:8443/ws");
        // En clair : seuls les essais locaux (`LBDF_SERVEUR=http://127.0.0.1:8000`).
        assert_eq!(ws_de("http://127.0.0.1:8000"), "ws://127.0.0.1:8000/ws");
        assert_eq!(ws_de("127.0.0.1:8000"), "ws://127.0.0.1:8000/ws");
    }

    #[test]
    fn un_essai_ne_joint_que_cette_machine() {
        assert!(joignable("http://127.0.0.1:8000/tiles").is_ok());
        for url in [SERVEUR, "wss://srv.labatailledefrance.fr/ws", "https://127.0.0.1.exemple.fr/", "exemple.fr"] {
            assert!(joignable(url).is_err(), "{url}");
        }
        assert!(matches!(requete(SERVEUR, None, 1000), Err(Echec::Autre(_))));
        assert!(ouvrir("wss://srv.labatailledefrance.fr/ws").is_err());
    }

    /// Comment finit la connexion à un serveur qui accueille le client, puis fait `adieu`.
    fn fin(adieu: impl FnOnce(WebSocket<TcpStream>) + Send + 'static) -> Fin {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/ws", l.local_addr().unwrap());
        let serveur = std::thread::spawn(move || {
            let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
            assert_eq!(ws.read().unwrap(), Message::Binary(vec![1, 2].into()));
            adieu(ws);
        });
        let c = Connection::open(&url, vec![1, 2]).unwrap();
        let e = c.recus.recv_timeout(Duration::from_secs(20)).unwrap();
        serveur.join().unwrap();
        match e {
            NetEvent::Closed(f) => f,
            NetEvent::Message(m) => panic!("message inattendu : {m:?}"),
        }
    }

    #[test]
    fn le_serveur_ferme_ou_le_reseau_coupe() {
        let f = fin(|mut ws| {
            ws.close(None).unwrap();
            // Jusqu'à la réponse du client.
            while ws.read().is_ok() {}
        });
        assert!(f.rupture == Rupture::Serveur && f.duree.is_some(), "{}", f.cause);
        let f = fin(drop);
        assert!(f.rupture == Rupture::Coupure && f.duree.is_some(), "{}", f.cause);
        // Personne n'écoute.
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let c = Connection::open(&format!("ws://{port}/ws"), Vec::new()).unwrap();
        let e = c.recus.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(matches!(e, NetEvent::Closed(Fin { rupture: Rupture::Coupure, duree: None, .. })));
    }

    #[test]
    fn plage_dans_la_reponse() {
        let r = Reponse { debut: 100, octets: (0..10).collect() };
        assert_eq!(r.plage(100, 103), Some(&[0, 1, 2][..]));
        assert_eq!(r.plage(107, 110), Some(&[7, 8, 9][..]));
        assert_eq!(r.plage(99, 101), None, "commence avant la réponse");
        assert_eq!(r.plage(108, 111), None, "finit après");
        // Fichier entier rendu au lieu de la plage : les octets sont à leur place.
        let entier = Reponse { debut: 0, octets: (0..200).map(|x| x as u8).collect() };
        assert_eq!(entier.plage(100, 102), Some(&[100, 101][..]));
    }

    #[test]
    fn assets_locaux_sans_sortir_du_dossier() {
        let d = std::env::temp_dir().join(format!("lbdf-assets-{}", std::process::id()));
        std::fs::create_dir_all(d.join("polices")).unwrap();
        std::fs::write(d.join("polices/a.ttf"), b"police").unwrap();
        let lu = asset_dans(&d, "/assets/e6191330/polices/a.ttf").unwrap().unwrap();
        assert_eq!((lu.debut, lu.octets.as_slice()), (0, &b"police"[..]));
        assert!(asset_dans(&d, "/tiles/abc/index.bin").is_none(), "pas un asset : le réseau");
        assert!(matches!(asset_dans(&d, "/assets/e6191330/polices/b.ttf"), Some(Err(_))), "absent");
        for url in [
            "/assets/e/../secret",
            "/assets/e/polices/../../secret",
            "/assets/e/./a.ttf",
            "/assets/e//a.ttf",
            "/assets/e/polices\\..\\..\\secret",
            "/assets/e/C:/secret",
        ] {
            let r = asset_dans(&d, url);
            assert!(matches!(&r, Some(Err(Echec::Autre(e))) if e.contains("refusé")), "{url}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Serveur HTTP d'un essai : rend `reponse` à la première requête ; le fil rend la requête reçue.
    fn serveur(reponse: &[u8]) -> (String, std::thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let reponse = reponse.to_vec();
        let fil = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let requete = recue(&mut s);
            let _ = s.write_all(&reponse);
            requete
        });
        (url, fil)
    }

    pub(crate) fn reponse(statut: &str, entetes: &str, corps: &[u8]) -> Vec<u8> {
        let mut v =
            format!("HTTP/1.1 {statut}\r\n{entetes}Content-Length: {}\r\nConnection: close\r\n\r\n", corps.len())
                .into_bytes();
        v.extend_from_slice(corps);
        v
    }

    /// Requêtes au serveur de données, dans un seul essai : la limite de débit est commune
    /// au processus (`REPLI`).
    #[test]
    fn requetes_http() {
        // Fichier entier.
        let (url, fil) = serveur(&reponse("200 OK", "", b"tile"));
        let r = requete(&format!("{url}/tiles/abc/index.bin"), None, 1000).unwrap();
        assert_eq!((r.debut, r.octets.as_slice()), (0, &b"tile"[..]));
        let req = fil.join().unwrap();
        assert!(req.starts_with("GET /tiles/abc/index.bin "), "{req}");
        assert!(!req.to_ascii_lowercase().contains("range:"), "{req}");

        // Plage : `Range` inclusif ; la réponse 206 commence au début demandé.
        let (url, fil) = serveur(&reponse("206 Partial Content", "Content-Range: bytes 10-13/100\r\n", b"abcd"));
        let r = requete(&format!("{url}/p"), Some((10, 14)), 1000).unwrap();
        assert_eq!(r.plage(10, 14), Some(&b"abcd"[..]));
        assert!(fil.join().unwrap().to_ascii_lowercase().contains("range: bytes=10-13"));

        // Plage demandée, fichier entier rendu (200) : les octets partent de 0.
        let (url, fil) = serveur(&reponse("200 OK", "", b"0123456789abcdef"));
        let r = requete(&format!("{url}/p"), Some((10, 14)), 1000).unwrap();
        assert_eq!(r.plage(10, 14), Some(&b"abcd"[..]));
        fil.join().unwrap();

        // Statut d'erreur : définitif.
        let (url, fil) = serveur(&reponse("404 Not Found", "", b""));
        assert!(matches!(requete(&format!("{url}/p"), None, 1000), Err(Echec::Autre(e)) if e.contains("404")));
        fil.join().unwrap();

        // Corps plus gros que la borne (serveur personnalisé, source non fiable) : refusé.
        let (url, fil) = serveur(&reponse("200 OK", "", &[7; 2000]));
        assert!(matches!(requete(&format!("{url}/p"), None, 1000), Err(Echec::Autre(e)) if e.starts_with("lecture")));
        fil.join().unwrap();
        let (url, fil) = serveur(&reponse("200 OK", "", &[7; 1000]));
        assert_eq!(requete(&format!("{url}/p"), None, 1000).map(|r| r.octets.len()).ok(), Some(1000), "à la borne");
        fil.join().unwrap();

        // Limite de débit (429, puis 503) : saturé, pause commune jusqu'à la reprise.
        let (url, fil) = serveur(&reponse("429 Too Many Requests", "Retry-After: 2\r\n", b""));
        assert!(matches!(requete(&format!("{url}/p"), None, 1000), Err(Echec::Sature)));
        fil.join().unwrap();
        assert!(en_pause() && reprise_dans() > 1.0, "{}", reprise_dans());
        let (url, fil) = serveur(&reponse("503 Service Unavailable", "", b""));
        assert!(matches!(requete(&format!("{url}/p"), None, 1000), Err(Echec::Sature)));
        fil.join().unwrap();

        // Une réponse d'une requête déjà en vol ne raccourcit pas la pause.
        let (url, fil) = serveur(&reponse("200 OK", "", b"ok"));
        assert!(requete(&format!("{url}/p"), None, 1000).is_ok());
        fil.join().unwrap();
        assert!(en_pause());

        // Serveur injoignable : définitif.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let ferme = format!("http://{}/p", l.local_addr().unwrap());
        drop(l);
        assert!(matches!(requete(&ferme, None, 1000), Err(Echec::Autre(_))));
    }
}
