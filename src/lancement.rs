//! Lancement du client et serveurs (F-04, H-01, H-06 ; 2026-12-12) : le menu principal sur
//! les données du serveur officiel, ou une partie rejointe directement, sans menu (variables
//! d'essai `LBDF_SERVEUR` et `LBDF_WS`, relance vers un serveur personnalisé), ou l'éditeur
//! de scénario (`--editeur`, F-03). Changer de serveur de données, ou passer du jeu à
//! l'éditeur, relance le client dans une nouvelle fenêtre : un processus par serveur de
//! données et par mode, rien de l'un ne reste en mémoire pour l'autre.
//!
//! Aussi : adresses saisies dans le menu (HTTPS partout), état d'un serveur lu par
//! `GET /etat` sans rejoindre la partie, nom du dossier de cache d'un serveur. Logique
//! pure, testée en natif ; les requêtes sont dans `reseau`, le disque dans `disque`.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use bevy::prelude::*;
use serde::Deserialize;

/// Argument de la ligne de commande qui ouvre l'éditeur.
pub const ARGUMENT: &str = "--editeur";

/// Ce que lance l'application : le jeu, ou l'éditeur de scénario ([`crate::editeur`]).
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Le jeu : interface, ordres, unités et zombies du serveur.
    #[default]
    Jeu,
    /// L'éditeur de scénario : le monde (relief, bâtiments, arbres, carte, globe) et la
    /// caméra, sans l'interface du jeu ni ce que le serveur simule (zombies, unités,
    /// sons) ; ni écran d'ouverture ni introduction. L'éditeur pose ses propres modèles
    /// entre [`EtapeImage::Dessin`] et [`EtapeImage::Modeles`].
    Editeur,
}

/// Condition des systèmes du jeu seul (ordres, sélection, vue envoyée au serveur).
pub(crate) fn en_jeu(m: Res<Mode>) -> bool {
    *m == Mode::Jeu
}

/// Le serveur de ce processus (F-04, H-01, H-06) : un seul pour toute sa vie ; en changer
/// relance le client.
#[derive(Resource)]
pub(crate) struct ServeurRes {
    /// Menu principal ou partie rejointe directement.
    pub(crate) lancement: Lancement,
    /// Adresse du serveur de données (`hôte[:port]`).
    pub(crate) adresse: String,
    /// État lu par `GET /etat`, et latence (ms) ; `None` tant qu'il n'est pas revenu.
    pub(crate) etat: Option<Result<(Etat, u32), String>>,
    /// Partie ouverte (WebSocket) : dès le lancement direct, ou sur Jouer au menu.
    pub(crate) partie: bool,
    sonde: Mutex<Receiver<ReponseSonde>>,
}

impl ServeurRes {
    /// Le serveur de données à cette `adresse`, dont l'état arrivera par `sonde`.
    pub(crate) fn new(lancement: Lancement, adresse: String, sonde: Receiver<ReponseSonde>) -> Self {
        let partie = !lancement.menu();
        ServeurRes { lancement, adresse, etat: None, partie, sonde: Mutex::new(sonde) }
    }

    /// Le menu principal est affiché : aucune partie ouverte.
    pub(crate) fn au_menu(&self) -> bool {
        self.lancement.menu() && !self.partie
    }

    /// Scénario du serveur, d'après son état (vide s'il n'est pas connu).
    pub(crate) fn scenario(&self) -> &str {
        self.etat.as_ref().and_then(|e| e.as_ref().ok()).map_or("", |(e, _)| e.scenario.as_str())
    }
}

/// L'état du serveur (`GET /etat`) revient : le scénario qu'il joue, ses joueurs, sa latence.
pub(crate) fn recevoir_etat(mut serveur: ResMut<ServeurRes>) {
    let recu = serveur.sonde.lock().ok().and_then(|r| r.try_recv().ok());
    let Some((_, r)) = recu else { return };
    match &r {
        Ok((e, ms)) => {
            info!("serveur {} : scénario « {} », {} joueurs, {ms} ms", serveur.adresse, e.scenario, e.joueurs)
        }
        Err(e) => warn!("serveur {} : état illisible ({e})", serveur.adresse),
    }
    serveur.etat = Some(r);
}

/// Condition : le menu principal est affiché.
pub(crate) fn au_menu(s: Res<ServeurRes>) -> bool {
    s.au_menu()
}

/// Condition : une partie est ouverte (ou en ouverture), pas le menu.
pub(crate) fn hors_menu(s: Res<ServeurRes>) -> bool {
    !s.au_menu()
}

/// Réponse de la sonde de `GET /etat` : l'état et la latence (ms).
pub(crate) type ReponseSonde = ((), Sonde);

/// Délai au plus d'une sonde de l'état d'un serveur.
const DELAI_SONDE: Duration = Duration::from_secs(6);

/// Hôte de la partie officielle (H-01).
pub const OFFICIEL: &str = "srv.labatailledefrance.fr";
/// Variable de la relance vers le menu : sa valeur est le message à y montrer (vide : aucun).
pub const RETOUR_MENU: &str = "LBDF_RETOUR_MENU";
/// Variable de la relance dans une partie dont la connexion s'est perdue : sa valeur est la vue à reprendre.
pub const REPRISE: &str = "LBDF_REPRISE";
/// Valeur de [`REPRISE`] sans vue à reprendre : celle que donne le serveur.
const SANS_VUE: &str = "depart";
/// Taille au plus d'une réponse de `GET /etat` (octets).
pub const MAX_ETAT: usize = 4096;

/// Comment le client s'ouvre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lancement {
    /// Le menu principal, sur les données du serveur officiel. `ouverture` : l'écran des
    /// sources de données d'abord (pas au retour d'une partie) ; `message` : pourquoi on y
    /// revient (déconnexion).
    Menu { ouverture: bool, message: Option<String> },
    /// Une partie rejointe directement, sans menu : `LBDF_SERVEUR` ou `LBDF_WS`.
    Direct,
    /// La même, rejointe après une coupure : sans écran des sources ni introduction, à la vue quittée (comme
    /// `LBDF_DEPART`).
    Reprise(String),
}

impl Lancement {
    /// D'après les variables d'environnement (`var` : leur lecture).
    pub fn de(var: impl Fn(&str) -> Option<String>) -> Lancement {
        if var("LBDF_SERVEUR").is_some() || var("LBDF_WS").is_some() {
            return var(REPRISE).map_or(Lancement::Direct, Lancement::Reprise);
        }
        match var(RETOUR_MENU) {
            Some(m) => Lancement::Menu { ouverture: false, message: Some(m).filter(|m| !m.trim().is_empty()) },
            None => Lancement::Menu { ouverture: true, message: None },
        }
    }

    /// Le menu principal.
    pub fn menu(&self) -> bool {
        matches!(self, Lancement::Menu { .. })
    }
}

/// Relance : variables à poser, à retirer (les autres restent), et le mode du client relancé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relance {
    pub poser: Vec<(&'static str, String)>,
    pub retirer: Vec<&'static str>,
    /// L'éditeur de scénario (`--editeur`), sinon le jeu.
    pub editeur: bool,
}

impl Relance {
    /// Vers un serveur personnalisé (adresse déjà lue par [`lire_adresse`]) : une partie
    /// rejointe directement, en HTTPS.
    pub fn vers_serveur(adresse: &str) -> Relance {
        Relance {
            poser: vec![("LBDF_SERVEUR", format!("https://{adresse}"))],
            retirer: vec!["LBDF_WS", RETOUR_MENU, REPRISE],
            editeur: false,
        }
    }

    /// Vers l'éditeur de scénario, sur le contenu d'un serveur personnalisé (adresse lue par
    /// [`lire_adresse`]), ou sur celui du serveur de ce processus (`None`).
    pub fn vers_editeur(adresse: Option<&str>) -> Relance {
        let r = match adresse {
            Some(a) => Relance::vers_serveur(a),
            None => Relance { poser: Vec::new(), retirer: vec![RETOUR_MENU, REPRISE], editeur: false },
        };
        Relance { editeur: true, ..r }
    }

    /// Vers le menu principal, sans l'écran des sources, avec un message éventuel.
    pub fn vers_menu(message: Option<&str>) -> Relance {
        Relance {
            poser: vec![(RETOUR_MENU, message.unwrap_or_default().to_owned())],
            retirer: vec!["LBDF_SERVEUR", "LBDF_WS", REPRISE],
            editeur: false,
        }
    }

    /// Dans la partie que ce processus vient de perdre, sur le serveur de données `base`, à la vue `vue` ; un
    /// `LBDF_WS` d'essai reste.
    pub fn vers_reprise(base: &str, vue: Option<&str>) -> Relance {
        Relance {
            poser: vec![("LBDF_SERVEUR", base.to_owned()), (REPRISE, vue.unwrap_or(SANS_VUE).to_owned())],
            retirer: vec![RETOUR_MENU],
            editeur: false,
        }
    }
}

/// Relance le client (même exécutable) avec les variables de `r`, en éditeur de scénario
/// (`--editeur`, le fichier demandé par le sélecteur) ou en jeu ; le client courant se
/// ferme ensuite.
pub fn relancer(r: &Relance) -> std::io::Result<()> {
    // L'exécutable d'un essai est celui de tous les essais : il ne se relance pas.
    if cfg!(test) {
        return Err(std::io::Error::other("le client ne se relance pas dans les essais"));
    }
    let mut c = std::process::Command::new(std::env::current_exe()?);
    if r.editeur {
        c.arg(ARGUMENT);
    }
    for v in &r.retirer {
        c.env_remove(v);
    }
    for (k, v) in &r.poser {
        c.env(k, v);
    }
    c.spawn().map(|_| ())
}

/// Adresse d'un serveur saisie dans le menu : un nom d'hôte (lettres, chiffres, `.`, `-`),
/// éventuellement suivi de `:port` ; `https://` peut la précéder, tout autre schéma est
/// refusé (HTTPS partout). Rendue en minuscules, sans schéma ni `/` final.
pub fn lire_adresse(s: &str) -> Result<String, &'static str> {
    let s = s.trim();
    if s.is_empty() {
        return Err("Adresse vide.");
    }
    let reste = match s.split_once("://") {
        Some((schema, reste)) if schema.eq_ignore_ascii_case("https") => reste,
        Some(_) => return Err("HTTPS obligatoire : le serveur se joint en https://."),
        None => s,
    };
    let reste = reste.trim_end_matches('/').to_ascii_lowercase();
    let (hote, port) = match reste.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (reste.as_str(), None),
    };
    if !hote_valide(hote) {
        return Err("Adresse invalide : un nom d'hôte, éventuellement suivi de :port.");
    }
    match port {
        Some(p) if !p.is_empty() && p.len() <= 5 && p.bytes().all(|o| o.is_ascii_digit()) => match p.parse::<u16>() {
            Ok(n) if n > 0 => Ok(format!("{hote}:{n}")),
            _ => Err("Port invalide : de 1 à 65535."),
        },
        Some(_) => Err("Port invalide : de 1 à 65535."),
        None => Ok(hote.to_owned()),
    }
}

/// Nom d'hôte : lettres, chiffres, `.` et `-`, ni vide ni trop long, sans `..`, ni `.` ni
/// `-` au bout ; c'est aussi ce qui le rend sûr comme nom de dossier.
fn hote_valide(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.bytes().all(|o| o.is_ascii_lowercase() || o.is_ascii_digit() || o == b'.' || o == b'-')
        && !h.contains("..")
        && !b".-".contains(&h.as_bytes()[0])
        && !b".-".contains(&h.as_bytes()[h.len() - 1])
}

/// Adresse (`hôte[:port]`) d'une URL de serveur (`https://hôte[:port]/…` ; `http://` des
/// essais compris) ; `None` si l'hôte n'est pas un nom d'hôte valide.
pub fn adresse_de(url: &str) -> Option<String> {
    let reste = url.split_once("://").map_or(url, |x| x.1);
    let hote_port = reste.split('/').next()?.to_ascii_lowercase();
    let (hote, port) = match hote_port.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (hote_port.as_str(), None),
    };
    if !hote_valide(hote) {
        return None;
    }
    match port {
        Some(p) => p.parse::<u16>().ok().filter(|n| *n > 0).map(|n| format!("{hote}:{n}")),
        None => Some(hote.to_owned()),
    }
}

/// URL de `GET /etat` d'après celle du WebSocket : `wss://h/ws` → `https://h/etat`,
/// `ws://h:p/ws` → `http://h:p/etat` (essais locaux, `LBDF_WS`).
pub fn url_etat(ws: &str) -> Option<String> {
    let (schema, reste) = ws.split_once("://")?;
    let hote = reste.split('/').next().filter(|h| !h.is_empty())?;
    let schema = match schema {
        "wss" => "https",
        "ws" => "http",
        _ => return None,
    };
    Some(format!("{schema}://{hote}/etat"))
}

/// État d'un serveur, lu par `GET /etat` (H-01) : format stable d'une version à l'autre.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Etat {
    /// Format de la réponse.
    pub format: u32,
    /// Les 8 premiers octets du fingerprint du protocole du serveur, en hexadécimal.
    pub empreinte: String,
    /// Version du serveur.
    #[serde(default)]
    pub serveur: String,
    /// Scénario joué.
    #[serde(default)]
    pub scenario: String,
    /// Joueurs connectés.
    #[serde(default)]
    pub joueurs: u32,
    /// Joueurs au plus ; absent : sans limite.
    #[serde(default)]
    pub joueurs_max: Option<u32>,
}

impl Etat {
    /// Depuis la réponse ; refusée au-delà de [`MAX_ETAT`] octets.
    pub fn lire(octets: &[u8]) -> Result<Etat, String> {
        if octets.len() > MAX_ETAT {
            return Err("réponse trop longue".to_owned());
        }
        serde_json::from_slice(octets).map_err(|e| format!("réponse illisible : {e}"))
    }

    /// Le serveur parle le protocole de ce client.
    pub fn compatible(&self) -> bool {
        self.empreinte.eq_ignore_ascii_case(&empreinte_locale())
    }

    /// Il n'y a plus de place : il refuserait ce client.
    pub fn plein(&self) -> bool {
        self.joueurs_max.is_some_and(|max| self.joueurs >= max)
    }

    /// Ses joueurs en mots : « 3 joueurs », ou « 3 / 200 joueurs » s'il a une limite.
    pub fn en_joueurs(&self) -> String {
        let s = if self.joueurs_max.unwrap_or(self.joueurs) > 1 { "s" } else { "" };
        match self.joueurs_max {
            Some(max) => format!("{} / {max} joueur{s}", self.joueurs),
            None => format!("{} joueur{s}", self.joueurs),
        }
    }
}

/// Les 8 premiers octets du fingerprint du protocole de ce client, en hexadécimal.
pub fn empreinte_locale() -> String {
    beta1_common::protocol::FINGERPRINT[..8].iter().map(|o| format!("{o:02x}")).collect()
}

/// Nom du dossier de cache d'un serveur (H-06) : `<hôte>[_port]-<scénario>-<publication
/// des tiles>` ; le port après un `_` (Windows refuse `:`). Le scénario garde ses lettres
/// minuscules, chiffres et `-` (inconnu : `inconnu`) ; `None` si l'adresse ou
/// l'identifiant de la publication ne conviennent pas à un nom de dossier.
pub fn dossier_cache(adresse: &str, scenario: &str, tiles: &str) -> Option<String> {
    let (hote, port) = match adresse.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (adresse, None),
    };
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|o| o.is_ascii_digit()));
    let tiles_ok = !tiles.is_empty()
        && tiles.len() <= 64
        && tiles.bytes().all(|o| o.is_ascii_lowercase() || o.is_ascii_digit() || o == b'-');
    if !hote_valide(hote) || !port_ok || !tiles_ok {
        return None;
    }
    let mut sc: String = scenario
        .to_ascii_lowercase()
        .chars()
        .take(40)
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' { c } else { '-' })
        .collect();
    if sc.trim_matches('-').is_empty() {
        sc = "inconnu".to_owned();
    }
    let hote = port.map_or_else(|| hote.to_owned(), |p| format!("{hote}_{p}"));
    Some(format!("{hote}-{sc}-{tiles}"))
}

/// Clés des textes de l'introduction d'un scénario, dans l'ordre (G-06) : ceux du scénario
/// (`introduction-<scénario>-1`…), sinon ceux du mod (`introduction-1`…).
pub fn textes_introduction<'a>(scenario: &str, texte: impl Fn(&str) -> Option<&'a str>) -> Vec<String> {
    let propres =
        crate::introduction::textes(|k| texte(&k.replacen("introduction-", &format!("introduction-{scenario}-"), 1)));
    if !scenario.is_empty() && !propres.is_empty() {
        return propres;
    }
    crate::introduction::textes(texte)
}

/// Résultat d'une sonde : l'état du serveur et la latence (ms).
pub type Sonde = Result<(Etat, u32), String>;

/// Sonde l'état d'un serveur (`GET /etat`, H-01), dans un thread : l'état et la latence
/// (ms) arrivent dans `sortie`, sous la clé `cle`.
pub fn sonder<K: Send + 'static>(cle: K, url: String, sortie: Sender<(K, Sonde)>) {
    let _ = std::thread::Builder::new().name("sonde".into()).spawn(move || {
        let debut = std::time::Instant::now();
        let r = (|| {
            let mut rep = crate::reseau::agent(&url)?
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
            let octets =
                rep.body_mut().with_config().limit(MAX_ETAT as u64).read_to_vec().map_err(|e| e.to_string())?;
            let latence = debut.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
            Etat::lire(&octets).map(|e| (e, latence))
        })();
        let _ = sortie.send((cle, r));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(v: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| v.iter().find(|x| x.0 == k).map(|x| x.1.to_owned())
    }

    #[test]
    fn lancement_selon_les_variables() {
        assert_eq!(Lancement::de(env(&[])), Lancement::Menu { ouverture: true, message: None });
        assert_eq!(Lancement::de(env(&[("LBDF_SERVEUR", "http://127.0.0.1:8000")])), Lancement::Direct);
        assert_eq!(Lancement::de(env(&[("LBDF_WS", "ws://127.0.0.1:7425")])), Lancement::Direct);
        assert_eq!(Lancement::de(env(&[(RETOUR_MENU, "")])), Lancement::Menu { ouverture: false, message: None });
        assert_eq!(
            Lancement::de(env(&[(RETOUR_MENU, "Nouvelle version du jeu")])),
            Lancement::Menu { ouverture: false, message: Some("Nouvelle version du jeu".into()) }
        );
        let r = Relance::vers_serveur("bataille.exemple.fr:8443");
        assert_eq!(r.poser, [("LBDF_SERVEUR", "https://bataille.exemple.fr:8443".to_owned())]);
        assert!(r.retirer.contains(&"LBDF_WS") && r.retirer.contains(&RETOUR_MENU));
        assert!(Relance::vers_menu(None).retirer.contains(&"LBDF_SERVEUR") && !Relance::vers_menu(None).editeur);
        let e = Relance::vers_editeur(Some("bataille.exemple.fr"));
        assert!(e.editeur && e.poser == [("LBDF_SERVEUR", "https://bataille.exemple.fr".to_owned())]);
        let e = Relance::vers_editeur(None);
        assert!(e.editeur && e.poser.is_empty() && e.retirer == [RETOUR_MENU, REPRISE]);
    }

    #[test]
    fn une_partie_perdue_se_rejoint_a_la_meme_vue() {
        let r = Relance::vers_reprise("https://bataille.exemple.fr", Some("145.5,6836.2,2.5,45,90"));
        let suivant = |r: &Relance| Lancement::de(|k| r.poser.iter().find(|x| x.0 == k).map(|x| x.1.clone()));
        assert_eq!(suivant(&r), Lancement::Reprise("145.5,6836.2,2.5,45,90".into()));
        assert!(!suivant(&r).menu() && r.retirer == [RETOUR_MENU]);
        assert!(matches!(suivant(&Relance::vers_reprise("https://a.fr", None)), Lancement::Reprise(_)));
        // La reprise ne passe pas à la partie suivante, ni au menu.
        for r in [Relance::vers_menu(None), Relance::vers_serveur("a.fr"), Relance::vers_editeur(None)] {
            assert!(r.retirer.contains(&REPRISE));
        }
    }

    #[test]
    fn adresses_en_https_seulement() {
        assert_eq!(lire_adresse(" Bataille.Exemple.fr "), Ok("bataille.exemple.fr".into()));
        assert_eq!(lire_adresse("https://bataille.exemple.fr:8443/"), Ok("bataille.exemple.fr:8443".into()));
        assert!(lire_adresse("http://bataille.exemple.fr").unwrap_err().contains("HTTPS"));
        assert!(lire_adresse("ftp://x.fr").unwrap_err().contains("HTTPS"));
        assert!(lire_adresse("").is_err());
        for faux in ["a..b", "-a.fr", "a.fr.", "a/b", "a b", "é.fr", "x.fr:0", "x.fr:70000", "x.fr:", "../x"] {
            assert!(lire_adresse(faux).is_err(), "{faux}");
        }
        assert_eq!(adresse_de("https://srv.labatailledefrance.fr/ws"), Some("srv.labatailledefrance.fr".into()));
        assert_eq!(adresse_de("http://127.0.0.1:8000"), Some("127.0.0.1:8000".into()));
        assert_eq!(adresse_de("https://a/../b"), Some("a".into()));
        assert_eq!(adresse_de("https://a b/"), None);
    }

    #[test]
    fn etat_d_un_serveur() {
        assert_eq!(
            url_etat("wss://srv.labatailledefrance.fr/ws"),
            Some("https://srv.labatailledefrance.fr/etat".into())
        );
        assert_eq!(url_etat("ws://127.0.0.1:7425"), Some("http://127.0.0.1:7425/etat".into()));
        assert_eq!(url_etat("file:///etc"), None);
        let e = Etat::lire(
            format!(
                r#"{{"format":1,"empreinte":"{}","serveur":"0.40.0","scenario":"roscanvel","joueurs":3,"autre":1}}"#,
                empreinte_locale()
            )
            .as_bytes(),
        )
        .unwrap();
        assert!(e.compatible() && e.joueurs == 3 && e.scenario == "roscanvel");
        assert_eq!((e.plein(), e.en_joueurs()), (false, "3 joueurs".to_owned()), "sans limite");
        let place = |json: &str| {
            let e = Etat::lire(json.as_bytes()).unwrap();
            (e.plein(), e.en_joueurs())
        };
        assert_eq!(
            place(r#"{"format":1,"empreinte":"","joueurs":3,"joueurs_max":4}"#),
            (false, "3 / 4 joueurs".to_owned())
        );
        assert_eq!(
            place(r#"{"format":1,"empreinte":"","joueurs":4,"joueurs_max":4}"#),
            (true, "4 / 4 joueurs".to_owned())
        );
        assert_eq!(
            place(r#"{"format":1,"empreinte":"","joueurs":1,"joueurs_max":null}"#),
            (false, "1 joueur".to_owned())
        );
        let e = Etat::lire(br#"{"format":1,"empreinte":"0000000000000000"}"#).unwrap();
        assert!(!e.compatible() && e.scenario.is_empty());
        assert!(Etat::lire(b"<html>").is_err());
        assert!(Etat::lire(&vec![b' '; MAX_ETAT + 1]).is_err());
    }

    #[test]
    fn dossiers_de_cache() {
        let id = "50f2498c00c3d952";
        assert_eq!(
            dossier_cache("srv.labatailledefrance.fr", "roscanvel", id).as_deref(),
            Some("srv.labatailledefrance.fr-roscanvel-50f2498c00c3d952")
        );
        assert_eq!(dossier_cache("127.0.0.1:8000", "", id).as_deref(), Some("127.0.0.1_8000-inconnu-50f2498c00c3d952"));
        assert_eq!(
            dossier_cache("a.fr", "Mon Scénario/../x", id).as_deref(),
            Some("a.fr-mon-sc-nario----x-50f2498c00c3d952")
        );
        assert_eq!(dossier_cache("../a", "x", id), None);
        assert_eq!(dossier_cache("a.fr", "x", "../x"), None);
        assert_eq!(dossier_cache("a.fr", "x", ""), None);
    }

    #[test]
    fn introduction_du_scenario_sinon_du_mod() {
        let textes = [("introduction-1", "mod 1"), ("introduction-2", "mod 2"), ("introduction-roscanvel-1", "R1")];
        let t = |k: &str| textes.iter().find(|x| x.0 == k).map(|x| x.1);
        assert_eq!(textes_introduction("roscanvel", t), ["R1"]);
        assert_eq!(textes_introduction("officiel", t), ["mod 1", "mod 2"]);
        assert_eq!(textes_introduction("", t), ["mod 1", "mod 2"]);
    }
}
