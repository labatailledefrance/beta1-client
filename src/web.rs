//! WebSocket du navigateur. Les callbacks JavaScript remplissent une queue que
//! l'application Bevy vide à chaque frame (tout se passe sur le main thread).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use js_sys::{ArrayBuffer, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::{Closure, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{BinaryType, MessageEvent, WebSocket};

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

type Reponses<K> = Rc<RefCell<VecDeque<(K, Result<Reponse, String>)>>>;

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

async fn chercher(url: String, plage: Option<(u64, u64)>) -> Result<Reponse, String> {
    let window = web_sys::window().ok_or("pas de fenêtre")?;
    let init = web_sys::RequestInit::new();
    if let Some((a, b)) = plage {
        let h = web_sys::Headers::new().map_err(|e| format!("{e:?}"))?;
        h.set("Range", &format!("bytes={a}-{}", b.saturating_sub(1))).map_err(|e| format!("{e:?}"))?;
        init.set_headers(&h);
    }
    let requete = web_sys::Request::new_with_str_and_init(&url, &init).map_err(|e| format!("{e:?}"))?;
    let r = JsFuture::from(window.fetch_with_request(&requete)).await.map_err(|e| format!("réseau : {e:?}"))?;
    let r: web_sys::Response = r.dyn_into().map_err(|_| "réponse invalide")?;
    if !r.ok() {
        return Err(format!("HTTP {}", r.status()));
    }
    // 206 : la plage demandée ; 200 : le fichier entier (serveur sans plages).
    let debut = if r.status() == 206 { plage.map_or(0, |p| p.0) } else { 0 };
    let corps = JsFuture::from(r.array_buffer().map_err(|e| format!("{e:?}"))?)
        .await
        .map_err(|e| format!("lecture : {e:?}"))?;
    let octets = corps.dyn_into::<ArrayBuffer>().map(|b| Uint8Array::new(&b).to_vec()).map_err(|_| "corps invalide")?;
    Ok(Reponse { debut, octets })
}

impl<K: Copy + 'static> Requetes<K> {
    pub fn new() -> Self {
        Requetes { reponses: Rc::default() }
    }

    /// Lance `GET url` ; la réponse (octets, ou erreur) arrive avec la clé `cle`.
    pub fn get(&self, cle: K, url: &str) {
        self.lancer(cle, url, None);
    }

    /// Lance `GET url` pour les octets `[a, b[` (en-tête `Range`).
    pub fn get_plage(&self, cle: K, url: &str, a: u64, b: u64) {
        self.lancer(cle, url, Some((a, b)));
    }

    fn lancer(&self, cle: K, url: &str, plage: Option<(u64, u64)>) {
        let (q, url) = (self.reponses.clone(), url.to_owned());
        wasm_bindgen_futures::spawn_local(async move {
            let r = chercher(url, plage).await;
            q.borrow_mut().push_back((cle, r));
        });
    }

    /// Réponses reçues depuis le dernier appel.
    pub fn drain(&self) -> Vec<(K, Result<Reponse, String>)> {
        self.reponses.borrow_mut().drain(..).collect()
    }
}
