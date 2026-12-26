//! Préchargement d'un département (C-04, H-06) : toutes ses tiles téléchargées d'avance dans le cache du
//! disque. Il s'affiche ensuite sans attendre, comme une région déjà visitée.
//!
//! Un seul fil, une requête à la fois, qui passe après tout le reste : il s'arrête pendant une pause de la
//! limite de débit et tant que le serveur demande de ménager le lien, et ne prend jamais plus de
//! [`DEBIT`] : le serveur a mille joueurs à servir. D'abord les index des paquets, qui disent ce que pèse
//! le département et ce qu'il en manque ; puis les plages qui manquent. Interrompu, il reprend où il en
//! était : ce qui est au cache n'est pas redemandé.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use beta1_common::tile;
use bevy::prelude::*;

use crate::annonces::{Annonce, Annoncer};
use crate::plages::{self, Plage};
use crate::reseau::{self, Echec};
use crate::{cache, departements, disque};

/// Débit au plus (octets par seconde).
const DEBIT: f64 = 4.0e6;
/// Attente avant de regarder à nouveau si le lien est libre.
const PATIENCE: Duration = Duration::from_millis(500);
/// Essais d'une requête qui échoue ; un refus de la limite de débit n'en est pas un.
const ESSAIS: u32 = 3;

/// Où en est un téléchargement.
#[derive(Debug, Clone, PartialEq)]
pub enum Etat {
    /// Les index se lisent : combien, sur combien.
    Mesure { lus: usize, sur: usize },
    /// Les tiles arrivent : octets au cache, sur combien.
    Tiles { faits: u64, sur: u64 },
    /// Tout est là (octets).
    Fini(u64),
    /// Arrêté par le joueur.
    Arrete,
    /// Abandonné : pourquoi.
    Echec(String),
}

impl Etat {
    /// Le fil travaille encore.
    pub fn en_cours(&self) -> bool {
        matches!(self, Etat::Mesure { .. } | Etat::Tiles { .. })
    }

    /// Part faite, de 0 à 1.
    pub fn part(&self) -> f32 {
        match *self {
            Etat::Tiles { faits, sur } => faits as f32 / sur.max(1) as f32,
            Etat::Fini(_) => 1.0,
            _ => 0.0,
        }
    }
}

/// Ce que le fil et le jeu se partagent.
struct Partage {
    arret: AtomicBool,
    etat: Mutex<Etat>,
}

impl Partage {
    fn dire(&self, e: Etat) {
        *self.etat.lock().unwrap_or_else(|x| x.into_inner()) = e;
    }

    fn arrete(&self) -> bool {
        self.arret.load(Ordering::Relaxed)
    }
}

/// Le téléchargement demandé en dernier.
struct Travail {
    departement: String,
    etat: Etat,
    partage: Arc<Partage>,
}

/// Téléchargement d'un département, un seul à la fois.
#[derive(Resource, Default)]
pub struct Prechargement(Option<Travail>);

/// Ce que demande le joueur.
#[derive(Message, Debug, Clone, PartialEq)]
pub enum Commande {
    /// Télécharger le département `departement` (`D029`), de paquets `urls` ; celui en cours s'arrête.
    Telecharger { departement: String, urls: Vec<String> },
    /// Arrêter le téléchargement en cours.
    Arreter,
}

/// Téléchargements d'avance, sur commande.
pub struct PrechargementPlugin;

impl Plugin for PrechargementPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Prechargement>().add_message::<Commande>().add_systems(Update, (obeir, suivre).chain());
    }
}

impl Prechargement {
    fn lancer(&mut self, departement: String, urls: Vec<String>) {
        self.arreter();
        let etat = Etat::Mesure { lus: 0, sur: urls.len() };
        let partage = Arc::new(Partage { arret: AtomicBool::new(false), etat: Mutex::new(etat.clone()) });
        let p = partage.clone();
        info!("préchargement : {departement}, {} paquets", urls.len());
        let fil = std::thread::Builder::new().name("prechargement".into()).spawn(move || {
            let fin = parcourir(&Serveur, &urls, &p).unwrap_or_else(|e| e);
            p.dire(fin);
        });
        if let Err(e) = fil {
            partage.dire(Etat::Echec(e.to_string()));
        }
        self.0 = Some(Travail { departement, etat, partage });
    }

    /// Arrête le téléchargement en cours, après la requête en vol.
    fn arreter(&mut self) {
        if let Some(t) = &self.0 {
            t.partage.arret.store(true, Ordering::Relaxed);
        }
    }

    /// Le dernier département demandé, et où il en est.
    pub fn etat(&self) -> Option<(&str, &Etat)> {
        self.0.as_ref().map(|t| (t.departement.as_str(), &t.etat))
    }
}

fn obeir(mut commandes: MessageReader<Commande>, mut p: ResMut<Prechargement>) {
    for c in commandes.read() {
        match c.clone() {
            Commande::Telecharger { departement, urls } => p.lancer(departement, urls),
            Commande::Arreter => p.arreter(),
        }
    }
}

/// Reprend ce que dit le fil ; la ressource ne change que s'il a avancé.
fn suivre(mut p: ResMut<Prechargement>, mut annonces: MessageWriter<Annonce>) {
    let Some(t) = &p.0 else { return };
    let etat = t.partage.etat.lock().unwrap_or_else(|x| x.into_inner()).clone();
    if etat == t.etat {
        return;
    }
    let nom = departements::nom(&t.departement).unwrap_or(&t.departement);
    match &etat {
        Etat::Fini(octets) => annonces.montrer(format!("{nom} : téléchargé, {}.", taille(*octets))),
        Etat::Echec(e) => annonces.montrer(format!("{nom} : téléchargement interrompu ({e}).")),
        _ => {}
    }
    if let Some(t) = &mut p.0 {
        t.etat = etat;
    }
}

/// Taille lisible : « 640 Mo », « 1,3 Go ».
pub fn taille(octets: u64) -> String {
    let mo = octets.div_ceil(1_000_000);
    if mo < 1000 { format!("{mo} Mo") } else { format!("{:.1} Go", octets as f64 / 1e9).replace('.', ",") }
}

/// D'où viennent les paquets : le serveur et le cache, ou un essai.
trait Source {
    /// Rien de plus pressé ne passe sur le lien.
    fn libre(&self) -> bool;
    /// Morceaux (décalage, taille) du paquet `url`.
    fn index(&self, url: &str) -> Result<Vec<(u64, u64)>, Echec>;
    /// Ce morceau est au cache.
    fn presente(&self, url: &str, morceau: (u64, u64)) -> bool;
    /// Met au cache les morceaux d'une plage.
    fn garder(&self, url: &str, plage: &Plage<()>) -> Result<(), Echec>;
}

/// Le serveur de données, et le cache du disque.
struct Serveur;

impl Source for Serveur {
    fn libre(&self) -> bool {
        !reseau::en_pause() && !reseau::a_menager()
    }

    fn index(&self, url: &str) -> Result<Vec<(u64, u64)>, Echec> {
        let fin = tile::pack_index_len((tile::PACK_SIDE * tile::PACK_SIDE) as usize) as u64;
        let r = reseau::lire_plage(url, 0, fin)?;
        let octets = r.plage(0, r.debut + r.octets.len() as u64).unwrap_or_default();
        let entrees = tile::decode_pack_index(octets).map_err(|_| Echec::Autre("index illisible".to_owned()))?;
        Ok(entrees.into_iter().map(|e| (e.offset, u64::from(e.len))).collect())
    }

    fn presente(&self, url: &str, (o, l): (u64, u64)) -> bool {
        cache::morceau(url, o, o + l).is_some_and(|e| disque::presente(&e))
    }

    fn garder(&self, url: &str, plage: &Plage<()>) -> Result<(), Echec> {
        let debut = Instant::now();
        let morceaux: Vec<(u64, u64)> = plage.morceaux.iter().map(|m| (m.1, m.2)).collect();
        reseau::lire_morceaux(url, (plage.debut, plage.fin), &morceaux)?;
        if disque::hors_service() {
            return Err(Echec::Autre("le cache n'accepte plus rien, disque plein ?".to_owned()));
        }
        let voulu = Duration::from_secs_f64((plage.fin - plage.debut) as f64 / DEBIT);
        std::thread::sleep(voulu.saturating_sub(debut.elapsed()));
        Ok(())
    }
}

/// Fait `f` dès que le lien est libre, et recommence s'il échoue ; `Err` : l'état où le travail s'arrête.
fn insister<T>(s: &impl Source, p: &Partage, f: impl Fn() -> Result<T, Echec>) -> Result<T, Etat> {
    let mut echecs = 0;
    loop {
        while !s.libre() && !p.arrete() {
            std::thread::sleep(PATIENCE);
        }
        if p.arrete() {
            return Err(Etat::Arrete);
        }
        match f() {
            Ok(x) => return Ok(x),
            Err(Echec::Sature) => {}
            Err(Echec::Autre(e)) => {
                echecs += 1;
                if echecs == ESSAIS {
                    return Err(Etat::Echec(e));
                }
            }
        }
    }
}

/// Télécharge ce qui manque des paquets `urls` ; rend l'état où le travail finit, `Err` s'il n'est pas allé au bout.
fn parcourir(s: &impl Source, urls: &[String], p: &Partage) -> Result<Etat, Etat> {
    let mut sur = 0;
    let mut manque = Vec::new();
    for (lus, url) in urls.iter().enumerate() {
        p.dire(Etat::Mesure { lus, sur: urls.len() });
        let morceaux = insister(s, p, || s.index(url))?;
        sur += morceaux.iter().map(|m| m.1).sum::<u64>();
        let absents: Vec<_> = morceaux.into_iter().filter(|&m| !s.presente(url, m)).map(|(o, l)| ((), o, l)).collect();
        manque.push((url, plages::regrouper(absents, plages::ECART, plages::MAX)));
    }
    let utiles = |plage: &Plage<()>| plage.morceaux.iter().map(|m| m.2).sum::<u64>();
    let mut faits = sur - manque.iter().flat_map(|(_, v)| v).map(utiles).sum::<u64>();
    for (url, plages) in manque {
        for plage in plages {
            p.dire(Etat::Tiles { faits, sur });
            insister(s, p, || s.garder(url, &plage))?;
            faits += utiles(&plage);
        }
    }
    Ok(Etat::Fini(sur))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;

    /// Serveur d'essai : deux paquets, un cache, des pannes.
    #[derive(Default)]
    struct Faux {
        cache: RefCell<BTreeSet<(String, u64)>>,
        requetes: Cell<u32>,
        refus: Cell<u32>,
        pannes: Cell<u32>,
    }

    impl Source for Faux {
        fn libre(&self) -> bool {
            true
        }

        fn index(&self, url: &str) -> Result<Vec<(u64, u64)>, Echec> {
            Ok(if url == "a" { vec![(100, 50), (150, 50), (9_000_000, 10)] } else { vec![(0, 1000)] })
        }

        fn presente(&self, url: &str, (o, _): (u64, u64)) -> bool {
            self.cache.borrow().contains(&(url.to_owned(), o))
        }

        fn garder(&self, url: &str, plage: &Plage<()>) -> Result<(), Echec> {
            self.requetes.set(self.requetes.get() + 1);
            if self.refus.get() > 0 {
                self.refus.set(self.refus.get() - 1);
                return Err(Echec::Sature);
            }
            if self.pannes.get() > 0 {
                self.pannes.set(self.pannes.get() - 1);
                return Err(Echec::Autre("panne".to_owned()));
            }
            self.cache.borrow_mut().extend(plage.morceaux.iter().map(|m| (url.to_owned(), m.1)));
            Ok(())
        }
    }

    fn partage() -> Partage {
        Partage { arret: AtomicBool::new(false), etat: Mutex::new(Etat::Arrete) }
    }

    fn urls() -> Vec<String> {
        ["a", "b"].map(str::to_owned).to_vec()
    }

    #[test]
    fn tout_une_fois_puis_plus_rien() {
        let (s, p) = (Faux::default(), partage());
        // Des refus de la limite de débit : ils ne comptent pas comme des échecs.
        s.refus.set(7);
        assert_eq!(parcourir(&s, &urls(), &p), Ok(Etat::Fini(1110)));
        assert_eq!((s.requetes.get(), s.cache.borrow().len()), (7 + 3, 4), "trois plages, quatre tiles");
        assert_eq!(*p.etat.lock().unwrap(), Etat::Tiles { faits: 110, sur: 1110 });
        // Recommencé : tout est au cache, rien ne part.
        assert_eq!(parcourir(&s, &urls(), &p), Ok(Etat::Fini(1110)));
        assert_eq!(s.requetes.get(), 10);
        // Une seule tile manque : elle seule est redemandée.
        s.cache.borrow_mut().remove(&("a".to_owned(), 150));
        assert_eq!(parcourir(&s, &urls(), &p), Ok(Etat::Fini(1110)));
        assert_eq!((s.requetes.get(), p.etat.lock().unwrap().part()), (11, 1060.0 / 1110.0));
    }

    #[test]
    fn arret_et_echec() {
        let (s, p) = (Faux::default(), partage());
        s.pannes.set(2);
        assert!(parcourir(&s, &urls(), &p).is_ok(), "deux pannes passent");
        let s = Faux::default();
        s.pannes.set(3);
        assert_eq!(parcourir(&s, &urls(), &p), Err(Etat::Echec("panne".to_owned())));
        p.arret.store(true, Ordering::Relaxed);
        assert_eq!(parcourir(&s, &urls(), &p), Err(Etat::Arrete));
        assert!(!Etat::Arrete.en_cours() && Etat::Mesure { lus: 0, sur: 2 }.en_cours());
    }

    #[test]
    fn tailles_lisibles() {
        assert_eq!([0, 1, 640_000_000, 1_312_000_000].map(taille), ["0 Mo", "1 Mo", "640 Mo", "1,3 Go"]);
    }
}
