//! Journal du client sur le disque : `journal.txt`, à côté de l'exécutable comme `cache/`, pour comprendre après coup
//! une coupure ou un arrêt chez un joueur. Sans dossier où écrire, le jeu tourne sans lui.
//!
//! Une image n'attend jamais le disque : elle pose ses lignes dans une file bornée, qu'un thread écrit ; file pleine,
//! la ligne est perdue et comptée. Plein, le fichier devient `journal.precedent.txt`, et un neuf commence : deux
//! fichiers de [`TAILLE_MAX`] au plus. Il ne recommence pas à chaque lancement : le client se relance pour changer de
//! serveur ou revenir au menu, et le journal de la partie finie serait perdu au moment où il sert.
//!
//! Le joueur peut donner ce fichier tel quel : les adresses IP y sont masquées, son dossier personnel aussi ; ni pseudo
//! ni discussion ne vont au journal.

use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

use bevy::log::tracing::field::{Field, Visit};
use bevy::log::tracing::{Event, Subscriber};
use bevy::log::tracing_subscriber::Layer;
use bevy::log::tracing_subscriber::fmt::format::Writer;
use bevy::log::tracing_subscriber::fmt::time::{FormatTime, SystemTime};
use bevy::log::tracing_subscriber::layer::Context;
use bevy::log::{BoxedLayer, Level};
use bevy::prelude::App;

use crate::dossiers;

const NOM: &str = "journal.txt";
const PRECEDENT: &str = "journal.precedent.txt";
/// Taille au plus d'un fichier (octets).
const TAILLE_MAX: u64 = 2 << 20;
/// Lignes en attente du disque au plus.
const FILE: usize = 4096;
/// Attente au plus du disque quand le client se ferme.
const ADIEU: Duration = Duration::from_millis(500);
/// Ce qui remplace une adresse IP.
const MASQUE: &str = "<ip>";

static ENVOIS: OnceLock<SyncSender<Envoi>> = OnceLock::new();
static PERDUES: AtomicU64 = AtomicU64::new(0);

enum Envoi {
    Ligne(String),
    /// Tout ce qui précède est écrit : le dire.
    Vider(SyncSender<()>),
}

/// Ce que le journal du client ajoute à celui de Bevy, qui va à la sortie d'erreur : le fichier.
pub(crate) fn couche(_: &mut App) -> Option<BoxedLayer> {
    let pres = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_owned()));
    let fichier = Fichier::ouvrir([pres, dossiers::cache()].into_iter().flatten())?;
    let (envois, recus) = sync_channel(FILE);
    std::thread::Builder::new().name("journal".into()).spawn(move || ecrire(&recus, fichier)).ok()?;
    ENVOIS.set(envois).ok()?;
    noter_paniques();
    let (version, systeme) = (env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    poser(format!("---- La Bataille de France {version}, {systeme}, processus {}\n", std::process::id()));
    Some(Box::new(Couche))
}

/// Attend que le disque ait tout ce qui a été noté, sans s'y attarder : à la sortie du client.
pub(crate) fn vider() {
    let Some(envois) = ENVOIS.get() else { return };
    let (fait, attente) = sync_channel(1);
    if envois.try_send(Envoi::Vider(fait)).is_ok() {
        let _ = attente.recv_timeout(ADIEU);
    }
}

fn poser(ligne: String) {
    if let Some(envois) = ENVOIS.get()
        && envois.try_send(Envoi::Ligne(ligne)).is_err()
    {
        PERDUES.fetch_add(1, Ordering::Relaxed);
    }
}

/// Une panique se note aussi, avant que le client s'arrête.
fn noter_paniques() {
    let suite = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let ou = p.location().map(ToString::to_string).unwrap_or_default();
        let fil = std::thread::current().name().unwrap_or("sans nom").to_owned();
        let quoi = sans_citation(p.payload_as_str().unwrap_or("sans message"));
        poser(format!("{}PANIQUE {ou}, thread {fil} : {quoi}\n", heure()));
        vider();
        suite(p);
    }));
}

/// Message d'une panique, sans le texte que la bibliothèque standard y cite quand il est mal découpé : ce peut être celui
/// d'un joueur.
fn sans_citation(message: &str) -> &str {
    let decoupe = message.contains("byte index") || message.contains("when slicing");
    if decoupe { message.split('`').next().unwrap_or_default() } else { message }
}

/// L'heure UTC, puis une espace.
fn heure() -> String {
    let mut h = String::new();
    let _ = SystemTime.format_time(&mut Writer::new(&mut h));
    h.push(' ');
    h
}

struct Couche;

impl<S: Subscriber> Layer<S> for Couche {
    fn on_event(&self, e: &Event<'_>, _: Context<'_, S>) {
        // Jamais plus bavard que le jeu d'un joueur, quoi que demande `RUST_LOG` : les bibliothèques y citent des trames.
        if *e.metadata().level() > Level::INFO {
            return;
        }
        let mut champs = Champs::default();
        e.record(&mut champs);
        let cible = champs.cible.as_deref().unwrap_or(e.metadata().target());
        let Champs { message, autres, .. } = &champs;
        poser(format!("{}{:5} {cible}: {message}{autres}\n", heure(), e.metadata().level()));
    }
}

/// Ce que dit un événement.
#[derive(Default)]
struct Champs {
    message: String,
    autres: String,
    /// Module d'un événement de la crate `log`, que la passerelle range parmi les champs.
    cible: Option<String>,
}

impl Visit for Champs {
    fn record_str(&mut self, champ: &Field, v: &str) {
        match champ.name() {
            "log.target" => self.cible = Some(v.to_owned()),
            _ => self.record_debug(champ, &format_args!("{v}")),
        }
    }

    fn record_debug(&mut self, champ: &Field, v: &dyn std::fmt::Debug) {
        let _ = match champ.name() {
            "message" => write!(self.message, "{v:?}"),
            n if n.starts_with("log.") => Ok(()),
            n => write!(self.autres, " {n}={v:?}"),
        };
    }
}

/// Écrit ce qui arrive, par paquets, jusqu'à la fin du client.
fn ecrire(recus: &Receiver<Envoi>, mut fichier: Fichier) {
    let maison = ["HOME", "USERPROFILE"].iter().find_map(|v| std::env::var(v).ok()).unwrap_or_default();
    while let Ok(premier) = recus.recv() {
        let mut lignes = String::new();
        let mut attentes = Vec::new();
        for e in std::iter::once(premier).chain(recus.try_iter().take(FILE)) {
            match e {
                Envoi::Ligne(l) => lignes.push_str(&masquer(&l, &maison)),
                Envoi::Vider(fait) => attentes.push(fait),
            }
        }
        let perdues = PERDUES.swap(0, Ordering::Relaxed);
        if perdues > 0 {
            let _ = writeln!(lignes, "… {perdues} lignes perdues");
        }
        fichier.ajouter(&lignes);
        for fait in attentes {
            let _ = fait.try_send(());
        }
    }
}

/// Le fichier du journal, borné.
struct Fichier {
    dossier: PathBuf,
    /// `None` : le disque n'en veut plus.
    ouvert: Option<File>,
    taille: u64,
    max: u64,
}

impl Fichier {
    /// Dans le premier de ces dossiers où l'on peut écrire.
    fn ouvrir(mut dossiers: impl Iterator<Item = PathBuf>) -> Option<Fichier> {
        dossiers.find_map(|dossier| {
            std::fs::create_dir_all(&dossier).ok()?;
            let ouvert = OpenOptions::new().create(true).append(true).open(dossier.join(NOM)).ok()?;
            let taille = ouvert.metadata().map_or(0, |m| m.len());
            Some(Fichier { dossier, ouvert: Some(ouvert), taille, max: TAILLE_MAX })
        })
    }

    fn ajouter(&mut self, lignes: &str) {
        let n = lignes.len() as u64;
        if self.taille > 0 && self.taille + n > self.max {
            self.tourner();
        }
        if self.ouvert.as_mut().is_some_and(|f| f.write_all(lignes.as_bytes()).is_err()) {
            self.ouvert = None;
        }
        self.taille += n;
    }

    /// Le fichier plein devient le précédent ; un neuf commence, même si le plein n'a pas pu être gardé.
    fn tourner(&mut self) {
        // Fermé d'abord : Windows ne renomme pas toujours un fichier ouvert.
        self.ouvert = None;
        let chemin = self.dossier.join(NOM);
        let _ = std::fs::rename(&chemin, self.dossier.join(PRECEDENT));
        let _ = File::create(&chemin);
        self.ouvert = OpenOptions::new().append(true).open(&chemin).ok();
        self.taille = 0;
    }
}

/// `ligne`, sans adresse IP ni dossier personnel (`maison`).
fn masquer(ligne: &str, maison: &str) -> String {
    let mut ligne = ligne.to_owned();
    // Une racine (« / », « C:\ ») n'est le dossier de personne.
    if maison.len() > 3 {
        // Un chemin cité par `{:?}` y double ses barres obliques inverses.
        ligne = ligne.replace(maison, "~").replace(&maison.replace('\\', "\\\\"), "~");
    }
    let du_mot = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | ':');
    let mut sortie = String::with_capacity(ligne.len());
    let mut reste = ligne.as_str();
    while !reste.is_empty() {
        let fin = reste.find(|c: char| !du_mot(c)).unwrap_or(reste.len());
        let (mot, suite) = reste.split_at(fin);
        sortie.push_str(&masquer_mot(mot));
        let hors = suite.find(du_mot).unwrap_or(suite.len());
        sortie.push_str(&suite[..hors]);
        reste = &suite[hors..];
    }
    sortie
}

/// Un mot, ou [`MASQUE`] à la place de l'adresse qu'il est, ou qu'il contient entre deux `:`.
fn masquer_mot(mot: &str) -> String {
    let nu = mot.trim_end_matches('.');
    let v6 = |s: &str| s.parse::<Ipv6Addr>().is_ok();
    if v6(nu) || nu.strip_suffix(':').is_some_and(v6) || nu.parse::<SocketAddrV4>().is_ok() {
        return MASQUE.to_owned();
    }
    let v4 = |s: &str| s.trim_matches('.').parse::<Ipv4Addr>().is_ok();
    mot.split(':').map(|s| if v4(s) { MASQUE } else { s }).collect::<Vec<_>>().join(":")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    struct Dossier(PathBuf);

    impl Dossier {
        fn neuf(nom: &str) -> Dossier {
            let d = std::env::temp_dir().join(format!("lbdf-journal-{}-{nom}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dossier(d)
        }

        fn lire(&self, nom: &str) -> Option<String> {
            std::fs::read_to_string(self.0.join(nom)).ok()
        }
    }

    impl Drop for Dossier {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn ouvrir(d: &Path) -> Fichier {
        Fichier::ouvrir(std::iter::once(d.to_owned())).unwrap()
    }

    #[test]
    fn le_fichier_plein_devient_le_precedent() {
        let d = Dossier::neuf("rotation");
        let mut f = Fichier { max: 10, ..ouvrir(&d.0) };
        f.ajouter("un\n");
        f.ajouter("deux\n");
        assert_eq!((d.lire(NOM).as_deref(), d.lire(PRECEDENT)), (Some("un\ndeux\n"), None));
        f.ajouter("trois\n");
        assert_eq!((d.lire(NOM).as_deref(), d.lire(PRECEDENT).as_deref()), (Some("trois\n"), Some("un\ndeux\n")));
        f.ajouter("quatre\n");
        assert_eq!((d.lire(NOM).as_deref(), d.lire(PRECEDENT).as_deref()), (Some("quatre\n"), Some("trois\n")));
        // Un client relancé écrit à la suite.
        drop(f);
        ouvrir(&d.0).ajouter("cinq\n");
        assert_eq!(d.lire(NOM).as_deref(), Some("quatre\ncinq\n"));
    }

    #[test]
    fn un_dossier_ou_l_on_ne_peut_pas_ecrire_passe_au_suivant() {
        let d = Dossier::neuf("repli");
        // Un fichier à la place du dossier : personne n'y écrit, pas même l'administrateur.
        let ferme = d.0.join("ferme");
        std::fs::write(&ferme, b"").unwrap();
        let bon = d.0.join("bon");
        Fichier::ouvrir([ferme.clone(), bon].into_iter()).unwrap().ajouter("ici\n");
        assert_eq!(d.lire("bon/journal.txt").as_deref(), Some("ici\n"));
        assert!(Fichier::ouvrir(std::iter::once(ferme)).is_none(), "sans dossier, pas de journal");
    }

    #[test]
    fn ce_qui_est_note_est_ecrit_avant_la_fin() {
        let d = Dossier::neuf("thread");
        let (envois, recus) = sync_channel(FILE);
        let fichier = ouvrir(&d.0);
        let fil = std::thread::spawn(move || ecrire(&recus, fichier));
        envois.send(Envoi::Ligne("WebSocket : 192.0.2.7:443 perdu\n".into())).unwrap();
        let (fait, attente) = sync_channel(1);
        envois.send(Envoi::Vider(fait)).unwrap();
        attente.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(d.lire(NOM).as_deref(), Some("WebSocket : <ip> perdu\n"));
        drop(envois);
        fil.join().unwrap();
    }

    #[test]
    fn ni_adresse_ni_dossier_personnel() {
        let m = |s: &str| masquer(s, "/home/marin");
        assert_eq!(m("serveur 192.0.2.7 : arrêt"), "serveur <ip> : arrêt");
        assert_eq!(m("wss://192.0.2.7:8443/ws, (192.0.2.7)."), "wss://<ip>/ws, (<ip>).");
        assert_eq!(m("hôte:192.0.2.7:443"), "hôte:<ip>:443");
        assert_eq!(m("https://[2001:db8::1]:443/ et fe80::1%eth0"), "https://[<ip>]:443/ et <ip>%eth0");
        assert_eq!(m("::ffff:192.0.2.7 refuse"), "<ip> refuse");
        assert_eq!(m("cache : /home/marin/jeu/cache"), "cache : ~/jeu/cache");
        let w = masquer(r#"C:\Users\marin\jeu, "C:\\Users\\marin\\jeu""#, r"C:\Users\marin");
        assert_eq!(w, r#"~\jeu, "~\\jeu""#);
        // Ni les versions, ni les heures, ni les modules, ni les noms d'hôte.
        for intact in [
            "2027-01-01T12:34:56.789012Z  INFO beta1_client::app::liaison: serveur srv.labatailledefrance.fr : 0.62.1\n",
            "bevy_render::renderer: pilote 595.58.03, 12:34:56, état … « officiel »",
        ] {
            assert_eq!(m(intact), intact);
        }
        assert_eq!(masquer("/a/b", "/"), "/a/b");
    }

    #[test]
    fn une_panique_ne_cite_pas_le_texte_d_un_joueur() {
        let m = "byte index 2 is not a char boundary; it is inside 'é' (bytes 1..3) of `hé là`";
        assert!(!sans_citation(m).contains("là"));
        assert_eq!(sans_citation("resource `X` does not exist"), "resource `X` does not exist");
    }
}
