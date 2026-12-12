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
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bevy::log::{debug, warn};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::cache;
use crate::disque;
use crate::repli::{self, Repli};

/// Serveur par défaut.
const SERVEUR: &str = "https://srv.labatailledefrance.fr";

/// Racine HTTP du serveur de données, sans `/` final.
pub(crate) fn base() -> &'static str {
    static B: OnceLock<String> = OnceLock::new();
    B.get_or_init(|| {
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
    /// Connexion fermée.
    Closed,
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
                        warn!("WebSocket {url} : {e}");
                        let _ = tx_recus.send(NetEvent::Closed);
                        return;
                    }
                };
                borner(&ws);
                if ws.send(Message::Binary(hello.into())).is_err() {
                    let _ = tx_recus.send(NetEvent::Closed);
                    return;
                }
                o.store(true, Ordering::Relaxed);
                'boucle: loop {
                    while let Ok(b) = rx_envois.try_recv() {
                        if let Err(e) = ws.send(Message::Binary(b.into()))
                            && !attente(&e)
                        {
                            break 'boucle;
                        }
                    }
                    match ws.read() {
                        Ok(Message::Binary(b)) => {
                            if tx_recus.send(NetEvent::Message(b.to_vec())).is_err() {
                                break;
                            }
                        }
                        Ok(Message::Close(_)) => break,
                        Ok(_) => {}
                        Err(e) if attente(&e) => {
                            // Pong en attente (réponse automatique aux pings) : vidé ici.
                            let _ = ws.flush();
                        }
                        Err(e) => {
                            debug!("WebSocket : {e}");
                            break;
                        }
                    }
                }
                o.store(false, Ordering::Relaxed);
                let _ = tx_recus.send(NetEvent::Closed);
            })
            .map_err(|e| e.to_string())?;
        Ok(Connection { recus, envois, ouverte })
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
    if let Ok(u) = std::env::var("LBDF_WS") {
        return u;
    }
    let b = base();
    match b.split_once("://") {
        Some(("https", hote)) => format!("wss://{hote}/ws"),
        Some((_, hote)) => format!("ws://{hote}/ws"),
        None => format!("ws://{b}/ws"),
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

/// Secondes avant la reprise des requêtes (0 hors pause).
pub fn reprise_dans() -> f64 {
    repli(|r| r.reste(maintenant()))
}

/// Essais au plus d'une requête indispensable refusée par la limite de débit.
const ESSAIS: u32 = 12;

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

fn agent() -> &'static ureq::Agent {
    static A: OnceLock<ureq::Agent> = OnceLock::new();
    A.get_or_init(|| {
        let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .into()
    })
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
            let mut rep = agent()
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
            let mut rep = agent().get(&url).call().map_err(|e| format!("injoignable : {e}"))?;
            let statut = rep.status().as_u16();
            if statut != 200 {
                return Err(format!("HTTP {statut}"));
            }
            rep.body_mut().with_config().limit(max).read_to_vec().map_err(|e| e.to_string())
        })();
        let _ = sortie.send(r);
    });
}

/// Requête bloquante (dans un thread) ; `Err(Sature)` sur un refus de la limite de débit.
fn chercher(chemin: &str, plage: Option<(u64, u64)>) -> Result<Reponse, Echec> {
    let url = format!("{}{chemin}", base());
    let mut req = agent().get(&url);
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
        .limit(MAX_REPONSE)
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
    let dossier = std::env::var_os("LBDF_ASSETS")?;
    let relatif = url.strip_prefix("/assets/")?.split_once('/')?.1;
    if relatif.split('/').any(|s| s.is_empty() || s == "." || s == "..") {
        return Some(Err(Echec::Autre(format!("LBDF_ASSETS : chemin refusé : {relatif}"))));
    }
    let chemin = std::path::Path::new(&dossier).join(relatif);
    Some(
        std::fs::read(&chemin)
            .map(|octets| Reponse { debut: 0, octets })
            .map_err(|e| Echec::Autre(format!("LBDF_ASSETS : {} : {e}", chemin.display()))),
    )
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
        lancer(&self.reponses, move || {
            if let Some(r) = asset_local(&url) {
                return (cle, r);
            }
            let entree = cache::fichier(&url);
            if let Some(octets) = entree.as_ref().and_then(disque::lire) {
                return (cle, Ok(Reponse { debut: 0, octets }));
            }
            let mut r = Err(Echec::Sature);
            for _ in 0..ESSAIS {
                std::thread::sleep(Duration::from_secs_f64(reprise_dans().min(60.0)));
                r = chercher(&url, None);
                if !matches!(r, Err(Echec::Sature)) {
                    break;
                }
            }
            if let (Some(e), Ok(rep)) = (entree, &r)
                && rep.debut == 0
            {
                disque::ecrire(e, &rep.octets);
            }
            (cle, r)
        });
    }

    /// `GET url` pour les octets `[a, b[`, gardés en cache tels quels (index d'un paquet).
    pub fn get_plage(&self, cle: K, url: &str, a: u64, b: u64) {
        let url = url.to_owned();
        lancer(&self.reponses, move || {
            let entree = cache::morceau(&url, a, b);
            if let Some(octets) = entree.as_ref().and_then(disque::lire) {
                return (cle, Ok(Reponse { debut: a, octets }));
            }
            let r = chercher(&url, Some((a, b)));
            if let (Some(e), Ok(rep)) = (entree, &r)
                && let Some(o) = rep.plage(a, (rep.debut + rep.octets.len() as u64).min(b))
            {
                disque::ecrire(e, o);
            }
            (cle, r)
        });
    }

    /// `GET url` pour la plage `[a, b[` qui couvre les morceaux `(décalage,
    /// taille)` : si tous sont en cache, pas de requête ; sinon la plage
    /// entière, et chaque morceau est gardé.
    pub fn get_morceaux(&self, cle: K, url: &str, a: u64, b: u64, morceaux: Vec<(u64, u64)>) {
        let url = url.to_owned();
        lancer(&self.reponses, move || {
            let entrees: Option<Vec<_>> = morceaux.iter().map(|&(o, l)| cache::morceau(&url, o, o + l)).collect();
            if let Some(entrees) = &entrees {
                let mut octets = vec![0; (b - a) as usize];
                let tous = entrees.iter().zip(&morceaux).all(|(e, &(o, l))| {
                    match (disque::lire(e), octets.get_mut((o - a) as usize..(o + l - a) as usize)) {
                        (Some(v), Some(dest)) if v.len() == dest.len() => {
                            dest.copy_from_slice(&v);
                            true
                        }
                        _ => false,
                    }
                });
                if tous {
                    return (cle, Ok(Reponse { debut: a, octets }));
                }
            }
            let r = chercher(&url, Some((a, b)));
            if let (Some(entrees), Ok(rep)) = (entrees, &r) {
                for (e, (o, l)) in entrees.into_iter().zip(morceaux) {
                    if let Some(v) = rep.plage(o, o + l) {
                        disque::ecrire(e, v);
                    }
                }
            }
            (cle, r)
        });
    }

    /// Réponses reçues depuis le dernier appel.
    pub fn drain(&self) -> Vec<(K, Result<Reponse, Echec>)> {
        self.reponses.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect()
    }
}
