//! WebSocket du navigateur. Les callbacks JavaScript remplissent une queue que
//! l'application Bevy vide à chaque frame (tout se passe sur le main thread).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use bevy::log::debug;
use js_sys::{ArrayBuffer, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::{Closure, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{BinaryType, MessageEvent, WebSocket};

use crate::cache;
use crate::opfs;
use crate::repli::{self, Repli};

/// Événement réseau.
pub enum NetEvent {
    /// Message binaire reçu.
    Message(Vec<u8>),
    /// Connexion fermée.
    Closed,
}

/// Callbacks JavaScript, gardés vivants tant que la connexion existe.
struct Callbacks {
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_close: Closure<dyn FnMut(JsValue)>,
    _on_open: Closure<dyn FnMut(JsValue)>,
}

/// Connexion au serveur.
pub struct Connection {
    _ws: WebSocket,
    queue: Rc<RefCell<VecDeque<NetEvent>>>,
    _callbacks: Callbacks,
}

impl Connection {
    /// Ouvre la connexion ; `hello` est envoyé dès l'ouverture.
    pub fn open(url: &str, hello: Vec<u8>) -> Result<Connection, JsValue> {
        let ws = WebSocket::new(url)?;
        ws.set_binary_type(BinaryType::Arraybuffer);
        let queue = Rc::new(RefCell::new(VecDeque::new()));

        let q = queue.clone();
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
            if let Ok(b) = e.data().dyn_into::<ArrayBuffer>() {
                q.borrow_mut().push_back(NetEvent::Message(Uint8Array::new(&b).to_vec()));
            }
        });
        let q = queue.clone();
        let on_close = Closure::<dyn FnMut(JsValue)>::new(move |_| q.borrow_mut().push_back(NetEvent::Closed));
        let w = ws.clone();
        let on_open = Closure::<dyn FnMut(JsValue)>::new(move |_| {
            let _ = w.send_with_u8_array(&hello);
        });
        ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        ws.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        ws.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        Ok(Connection {
            _ws: ws,
            queue,
            _callbacks: Callbacks { _on_message: on_message, _on_close: on_close, _on_open: on_open },
        })
    }

    /// Événements reçus depuis le dernier appel.
    pub fn drain(&self) -> Vec<NetEvent> {
        self.queue.borrow_mut().drain(..).collect()
    }

    /// Envoie un message, si la connexion est ouverte (sinon il est perdu : la vue se renverra).
    pub fn send(&self, b: &[u8]) -> bool {
        self._ws.ready_state() == WebSocket::OPEN && self._ws.send_with_u8_array(b).is_ok()
    }
}

/// URL du serveur : `?server=ws://…` dans l'URL de la page, sinon `/ws` sur
/// le même hôte (wss derrière l'ingress).
pub fn server_url() -> String {
    let Some(location) = web_sys::window().map(|w| w.location()) else { return "ws://127.0.0.1:7425".to_owned() };
    if let Some(s) = location.search().ok().and_then(|q| web_sys::UrlSearchParams::new_with_str(&q).ok()?.get("server"))
    {
        return s;
    }
    let scheme = if location.protocol().ok().as_deref() == Some("https:") { "wss" } else { "ws" };
    format!("{scheme}://{}/ws", location.host().unwrap_or_default())
}

type Reponses<K> = Rc<RefCell<VecDeque<(K, Result<Reponse, Echec>)>>>;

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

thread_local! {
    /// Repli commun à toutes les requêtes : la limite de l'ingress vaut pour toute l'adresse IP.
    static REPLI: RefCell<Repli> = RefCell::default();
}

/// Horloge des requêtes (s).
fn maintenant() -> f64 {
    js_sys::Date::now() / 1000.0
}

/// Pas de requête nouvelle pendant une pause du repli.
pub fn en_pause() -> bool {
    REPLI.with_borrow(|r| r.en_pause(maintenant()))
}

/// Secondes avant la reprise des requêtes (0 hors pause).
pub fn reprise_dans() -> f64 {
    REPLI.with_borrow(|r| r.reste(maintenant()))
}

/// Attend `s` secondes (minuterie du navigateur).
async fn dormir(s: f64) {
    let ms = (s * 1000.0).ceil().clamp(0.0, 60_000.0) as i32;
    let p = js_sys::Promise::new(&mut |ok, _| {
        if let Some(w) = web_sys::window() {
            let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&ok, ms);
        }
    });
    let _ = JsFuture::from(p).await;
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

/// Requêtes HTTP GET vers le même hôte (`fetch` du navigateur), réponses en
/// octets (texte ou binaire, à l'appelant de lire), entières ou par plage.
/// Chaque requête est une tâche `async` du navigateur : rien ne reste en
/// mémoire après la réponse. Comme pour le WebSocket, les réponses
/// remplissent une queue vidée à chaque frame.
pub struct Requetes<K> {
    reponses: Reponses<K>,
}

async fn chercher(url: String, plage: Option<(u64, u64)>) -> Result<Reponse, Echec> {
    chercher_brut(url, plage).await.map_err(Echec::Autre)?
}

/// Requête ; `Ok(Err(Sature))` sur un refus de la limite de débit (repli mis à jour).
async fn chercher_brut(url: String, plage: Option<(u64, u64)>) -> Result<Result<Reponse, Echec>, String> {
    let window = web_sys::window().ok_or("pas de fenêtre")?;
    let init = web_sys::RequestInit::new();
    if let Some((a, b)) = plage {
        let h = web_sys::Headers::new().map_err(|e| format!("{e:?}"))?;
        h.set("Range", &format!("bytes={a}-{}", b.saturating_sub(1))).map_err(|e| format!("{e:?}"))?;
        init.set_headers(&h);
    }
    let requete = web_sys::Request::new_with_str_and_init(&url, &init).map_err(|e| format!("{e:?}"))?;
    let r = JsFuture::from(window.fetch_with_request(&requete)).await.map_err(|e| format!("réseau ({url}) : {e:?}"))?;
    let r: web_sys::Response = r.dyn_into().map_err(|_| "réponse invalide")?;
    if matches!(r.status(), 429 | 503) {
        let apres = r.headers().get("Retry-After").ok().flatten().as_deref().and_then(repli::retry_after);
        let d = REPLI.with_borrow_mut(|x| x.sature(maintenant(), apres, js_sys::Math::random()));
        debug!("HTTP {} : pause de {d:.1} s", r.status());
        return Ok(Err(Echec::Sature));
    }
    if !r.ok() {
        // L'adresse en clair : l'écran de chargement dit quel fichier manque.
        return Err(format!("HTTP {} : {url}", r.status()));
    }
    // 206 : la plage demandée ; 200 : le fichier entier (serveur sans plages).
    let debut = if r.status() == 206 { plage.map_or(0, |p| p.0) } else { 0 };
    let corps = JsFuture::from(r.array_buffer().map_err(|e| format!("{e:?}"))?)
        .await
        .map_err(|e| format!("lecture : {e:?}"))?;
    let octets = corps.dyn_into::<ArrayBuffer>().map(|b| Uint8Array::new(&b).to_vec()).map_err(|_| "corps invalide")?;
    REPLI.with_borrow_mut(|x| x.reussi(maintenant()));
    Ok(Ok(Reponse { debut, octets }))
}

impl<K: Copy + 'static> Requetes<K> {
    pub fn new() -> Self {
        Requetes { reponses: Rc::default() }
    }

    /// Lance `GET url` pour un fichier indispensable : lu dans le cache s'il
    /// est immuable et déjà là ; refusé par la limite de débit, il attend la
    /// fin de la pause et réessaie ([`ESSAIS`] fois au plus).
    pub fn get_essentiel(&self, cle: K, url: &str) {
        let (q, url) = (self.reponses.clone(), url.to_owned());
        wasm_bindgen_futures::spawn_local(async move {
            let entree = cache::fichier(&url);
            if let Some(e) = &entree
                && let Some(octets) = opfs::lire(e).await
            {
                q.borrow_mut().push_back((cle, Ok(Reponse { debut: 0, octets })));
                return;
            }
            let mut r = Err(Echec::Sature);
            for _ in 0..ESSAIS {
                dormir(reprise_dans()).await;
                r = chercher(url.clone(), None).await;
                if !matches!(r, Err(Echec::Sature)) {
                    break;
                }
            }
            if let (Some(e), Ok(rep)) = (entree, &r)
                && rep.debut == 0
            {
                opfs::ecrire(e, &rep.octets);
            }
            q.borrow_mut().push_back((cle, r));
        });
    }

    /// Lance `GET url` pour les octets `[a, b[` (en-tête `Range`), gardés en
    /// cache tels quels (index d'un paquet).
    pub fn get_plage(&self, cle: K, url: &str, a: u64, b: u64) {
        let (q, url) = (self.reponses.clone(), url.to_owned());
        wasm_bindgen_futures::spawn_local(async move {
            let entree = cache::morceau(&url, a, b);
            if let Some(e) = &entree
                && let Some(octets) = opfs::lire(e).await
            {
                q.borrow_mut().push_back((cle, Ok(Reponse { debut: a, octets })));
                return;
            }
            let r = chercher(url, Some((a, b))).await;
            if let (Some(e), Ok(rep)) = (entree, &r)
                && let Some(o) = rep.plage(a, (rep.debut + rep.octets.len() as u64).min(b))
            {
                opfs::ecrire(e, o);
            }
            q.borrow_mut().push_back((cle, r));
        });
    }

    /// Lance `GET url` pour la plage `[a, b[` qui couvre les morceaux
    /// `(décalage, taille)` (tiles d'un paquet) : si tous sont en cache, pas de
    /// requête ; sinon la plage entière, et chaque morceau est gardé.
    pub fn get_morceaux(&self, cle: K, url: &str, a: u64, b: u64, morceaux: Vec<(u64, u64)>) {
        let (q, url) = (self.reponses.clone(), url.to_owned());
        wasm_bindgen_futures::spawn_local(async move {
            let entrees: Option<Vec<_>> = morceaux.iter().map(|&(o, l)| cache::morceau(&url, o, o + l)).collect();
            if let Some(entrees) = &entrees {
                // Plage reconstituée : seuls les morceaux comptent, les trous restent à zéro.
                let mut octets = vec![0; (b - a) as usize];
                let mut tous = true;
                for (e, &(o, l)) in entrees.iter().zip(&morceaux) {
                    match (opfs::lire(e).await, octets.get_mut((o - a) as usize..(o + l - a) as usize)) {
                        (Some(v), Some(dest)) if v.len() == dest.len() => dest.copy_from_slice(&v),
                        _ => {
                            tous = false;
                            break;
                        }
                    }
                }
                if tous {
                    q.borrow_mut().push_back((cle, Ok(Reponse { debut: a, octets })));
                    return;
                }
            }
            let r = chercher(url, Some((a, b))).await;
            if let (Some(entrees), Ok(rep)) = (entrees, &r) {
                for (e, (o, l)) in entrees.into_iter().zip(morceaux) {
                    if let Some(v) = rep.plage(o, o + l) {
                        opfs::ecrire(e, v);
                    }
                }
            }
            q.borrow_mut().push_back((cle, r));
        });
    }

    /// Réponses reçues depuis le dernier appel.
    pub fn drain(&self) -> Vec<(K, Result<Reponse, Echec>)> {
        self.reponses.borrow_mut().drain(..).collect()
    }
}
