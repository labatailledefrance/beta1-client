//! Réception des données de la publication, l'une après l'autre : `publications.json`, le dossier du cache, les polices,
//! puis les manifestes, l'index national et le masque des terres.

use bevy::prelude::*;

use super::{
    DonneesRes, EtatDonnees, MondeRecu, POLICE, POLICE_DYSLEXIE, POLICE_TEXTE, POLICE_TITRE, Publications, a_une_carte,
    constructions, departements, empreinte, empreinte_index, lire_index, lire_monde, modeles,
};
use crate::chargement::Signaler;
use crate::lancement::ServeurRes;
use crate::polices::{Demander, PoliceRefusee, PolicesRecues};
use crate::reseau::Requetes;

/// Attente au plus de l'état du serveur avant de choisir le dossier du cache (s).
const ATTENTE_ETAT: f32 = 6.0;

/// Fichiers demandés au serveur de données.
#[derive(Clone, Copy)]
pub(crate) enum Requete {
    Publications,
    ManifesteTiles,
    ManifesteAssets,
    Index,
    Monde,
}

/// Publications lues, pas encore rendues au reste du client ([`DonneesRes`]).
#[derive(Resource, Default)]
pub(crate) struct PublicationsRecues {
    /// `publications.json` reçue, et quand : elle attend l'état du serveur (le scénario) pour choisir
    /// le dossier du cache.
    recues: Option<(Publications, f32)>,
    /// Cache choisi : rendue une fois les polices reçues, que tout le reste du chargement attend.
    attente: Option<Publications>,
}

/// `publications.json` reçue et l'état du serveur connu (ou [`ATTENTE_ETAT`] passée) : choisit le dossier du cache de ce
/// serveur (H-06), fait le ménage, puis demande les polices ; le reste du chargement les attend.
pub(crate) fn choisir_cache(
    serveur: Res<ServeurRes>,
    mut publications: ResMut<PublicationsRecues>,
    mut polices: MessageWriter<Demander>,
    temps: Res<Time>,
) {
    let Some((_, recue)) = &publications.recues else { return };
    if serveur.etat.is_none() && temps.elapsed_secs() - recue < ATTENTE_ETAT {
        return;
    }
    let Some((p, _)) = publications.recues.take() else { return };
    let scenario = serveur.scenario().to_owned();
    match crate::lancement::dossier_cache(&serveur.adresse, &scenario, p.id_tiles()) {
        Some(nom) => {
            crate::disque::choisir(&nom, &serveur.adresse, &scenario);
            crate::disque::nettoyer(crate::cache::a_garder(p.id_tiles(), p.id_assets()), &serveur.adresse, &scenario);
        }
        None => warn!("cache : pas de dossier pour « {} » : sans cache", serveur.adresse),
    }
    // D'abord les polices seules ; le reste attend qu'elles soient là (`attente`).
    polices.write(Demander([POLICE, POLICE_TEXTE, POLICE_TITRE, POLICE_DYSLEXIE].map(|f| p.url_assets(f))));
    info!("publications : {} et {}", p.tiles, p.assets);
    publications.attente = Some(p);
}

/// Toutes les polices reçues, la publication est rendue au client et le reste se demande ; chaque fichier reçu se lit.
pub(crate) fn poll_requetes(
    requetes: NonSend<Requetes<Requete>>,
    mut etat: ResMut<DonneesRes>,
    mut monde: MessageWriter<MondeRecu>,
    mut publications: ResMut<PublicationsRecues>,
    (polices, mut refusees): (Res<PolicesRecues>, MessageReader<PoliceRefusee>),
    temps: Res<Time>,
) {
    if polices.pretes()
        && publications.attente.is_some()
        && let Some(p) = publications.attente.take()
    {
        requetes.get_essentiel(Requete::ManifesteTiles, &p.url_tiles("MANIFESTE"));
        requetes.get_essentiel(Requete::ManifesteAssets, &p.url_assets("MANIFESTE"));
        etat.0.publications = Some(p);
    }
    for PoliceRefusee(e) in refusees.read() {
        etat.0.erreur = Some(e.clone());
    }
    for (cle, r) in requetes.drain() {
        let octets = match r {
            Ok(t) => t.octets,
            Err(e) => {
                warn!("données : {e}");
                etat.0.erreur = Some(e.to_string());
                continue;
            }
        };
        match cle {
            Requete::Index => {
                let attendue = etat.0.empreinte_index.clone().unwrap_or_default();
                match lire_index(&octets, &attendue) {
                    Ok(x) => {
                        info!("index national : {} tiles", x.len());
                        etat.0.index = Some(x);
                    }
                    Err(e) => etat.0.erreur = Some(e),
                }
            }
            Requete::Monde => {
                let attendue = etat.0.empreinte_monde.clone().unwrap_or_default();
                match lire_monde(&octets, &attendue) {
                    Ok(m) => {
                        monde.write(MondeRecu(m));
                    }
                    Err(e) => etat.0.erreur = Some(e),
                }
            }
            // Elle attend l'état du serveur, pour le dossier du cache ([`choisir_cache`]).
            Requete::Publications => match Publications::lire(&String::from_utf8_lossy(&octets)) {
                Ok(p) => publications.recues = Some((p, temps.elapsed_secs())),
                Err(e) => etat.0.erreur = Some(e),
            },
            Requete::ManifesteTiles => {
                recevoir_manifeste_tiles(&String::from_utf8_lossy(&octets), &requetes, &mut etat.0)
            }
            Requete::ManifesteAssets => {
                let texte = String::from_utf8_lossy(&octets);
                etat.0.constructions = Some(constructions(&texte));
                etat.0.modeles = modeles(&texte);
            }
        }
    }
}

/// Un fichier indispensable manque ou est refusé, dit un autre module : montré au joueur.
pub(crate) fn noter_erreurs(mut lus: MessageReader<Signaler>, mut donnees: ResMut<DonneesRes>) {
    for s in lus.read() {
        if let Signaler::Erreur(e) = s {
            donnees.0.erreur = Some(e.clone());
        }
    }
}

/// Manifeste de la publication de tiles reçu : départements, empreintes, index et masque du monde demandés.
fn recevoir_manifeste_tiles(texte: &str, requetes: &Requetes<Requete>, etat: &mut EtatDonnees) {
    etat.departements = Some(departements(texte));
    etat.carte = a_une_carte(texte);
    match (empreinte_index(texte), &etat.publications) {
        (Some(e), Some(p)) => {
            requetes.get_essentiel(Requete::Index, &p.url_tiles("index.bin"));
            etat.empreinte_index = Some(e.to_owned());
        }
        _ => etat.erreur = Some("publication sans index national".to_owned()),
    }
    // Le globe est un plus : une publication sans masque des terres reste jouable.
    etat.empreinte_paquets = empreinte(texte, "paquets").map(str::to_owned);
    etat.empreinte_lieux = empreinte(texte, "lieux").map(str::to_owned);
    etat.empreinte_marees = empreinte(texte, "marees").map(str::to_owned);
    etat.empreinte_communes = empreinte(texte, "communes").map(str::to_owned);
    if let (Some(e), Some(p)) = (empreinte(texte, "monde"), &etat.publications) {
        requetes.get_essentiel(Requete::Monde, &p.url_tiles("monde.bin"));
        etat.empreinte_monde = Some(e.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::chargement::{ChargementRes, Etape, noter_chargement};

    #[test]
    fn chargement_signale_par_les_modules() {
        let mut w = World::new();
        w.init_resource::<Messages<Signaler>>();
        w.init_resource::<ChargementRes>();
        w.init_resource::<DonneesRes>();
        w.write_message(Signaler::Etape(Etape::Lieux, 0, 1));
        w.write_message(Signaler::Etape(Etape::Lieux, 1, 1));
        w.write_message(Signaler::Etape(Etape::ReliefDepart, 3, 9));
        w.write_message(Signaler::Erreur("lieux.bin illisible".into()));
        w.run_system_once(noter_chargement).unwrap();
        w.run_system_once(noter_erreurs).unwrap();
        let c = &w.resource::<ChargementRes>().0;
        assert!(c.finie(Etape::Lieux) && !c.finie(Etape::ReliefDepart));
        assert_eq!(w.resource::<DonneesRes>().0.erreur.as_deref(), Some("lieux.bin illisible"));
    }
}
