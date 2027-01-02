//! Liaison avec le serveur : WebSocket, cache sur disque, requêtes au serveur de données, vue et unités suivies envoyées.

use beta1_common::protocol::NiveauLiaison;

#[allow(unused_imports)]
use super::*;

/// Ce qu'une autre source que la connexion change à l'état reçu : la scène du fond du menu
/// (connexion simulée, comme une partie), les réglages qui demandent de repeindre les couches, l'éditeur.
/// L'état reçu n'est écrit qu'ici.
#[derive(Message, Debug, Clone)]
pub(crate) enum ModifierEtat {
    /// Catalogue et affichage de la scène du fond : connexion simulée.
    Scene(Box<(beta1_common::catalogue::Catalogue, beta1_common::affichage::Affichage)>),
    /// Heure de la scène du fond : (tick, ms depuis 1970).
    Horloge(u64, i64),
    /// Tick de la scène, puis ses messages du serveur encodés, reçus comme ceux d'une partie.
    Recevoir(u64, Vec<Vec<u8>>),
    /// Couleurs changées (daltonisme) : les couches de la carte se repeignent.
    Repeindre,
    /// Dégâts des bâtiments d'une tile dans le scénario édité : l'état de chacun ; `None` : tous intacts.
    Degats(beta1_common::geo::TileId, Option<Vec<u8>>),
}

/// Réponse du serveur à une demande du joueur (vote) : au panneau qui l'a faite.
#[derive(Message, Debug, Clone)]
pub(crate) struct ReponseDemande(pub Result<u32, beta1_common::protocol::RefusDemande>);

/// Un ordre du joueur s'est perdu (H-02) : l'interface le lui dit.
#[derive(Message, Debug, Clone)]
pub(crate) struct OrdrePerdu(pub beta1_common::protocol::RaisonPerdu);

/// Des aéronefs n'exécutent pas un ordre du joueur (B-07), et pourquoi : l'interface le lui dit.
#[derive(Message, Debug, Clone)]
pub(crate) struct VolsRefuses(pub Vec<(u32, beta1_common::protocol::RefusVol)>);

/// Applique les changements demandés à l'état reçu, dans l'ordre.
pub(super) fn modifier_etat(mut lus: MessageReader<ModifierEtat>, mut state: ResMut<StateRes>) {
    if lus.is_empty() {
        return;
    }
    let s = &mut state.0;
    for m in lus.read() {
        match m {
            ModifierEtat::Scene(x) => {
                s.catalogue = Some(x.0.clone());
                s.affichage = Some(x.1.clone());
                s.status = ConnectionStatus::Connected;
            }
            ModifierEtat::Horloge(tick, ms) => s.horloge = Some((*tick, *ms)),
            ModifierEtat::Recevoir(tick, messages) => {
                s.tick = Some(*tick);
                for m in messages {
                    s.receive(m);
                }
            }
            ModifierEtat::Repeindre => {
                s.version_communes += 1;
                s.version_densites += 1;
                s.version_comptes += 1;
            }
            ModifierEtat::Degats(t, etats) => {
                match etats {
                    Some(e) => s.degats.insert(*t, std::sync::Arc::new(e.clone())),
                    None => s.degats.remove(t),
                };
            }
        }
    }
}

/// Transmet les réponses du serveur aux demandes et aux ordres du joueur, reçues avec l'état.
pub(super) fn transmettre_reponses(
    mut state: ResMut<StateRes>,
    mut sortie: MessageWriter<ReponseDemande>,
    mut perdus: MessageWriter<OrdrePerdu>,
    mut vols: MessageWriter<VolsRefuses>,
) {
    if state.0.reponses.is_empty() && state.0.ordre_perdu.is_none() && state.0.vols_refuses.is_empty() {
        return;
    }
    sortie.write_batch(std::mem::take(&mut state.0.reponses).into_iter().map(ReponseDemande));
    perdus.write_batch(state.0.ordre_perdu.take().map(OrdrePerdu));
    let refuses = std::mem::take(&mut state.0.vols_refuses);
    vols.write_batch((!refuses.is_empty()).then_some(VolsRefuses(refuses)));
}

/// Polices de l'interface, depuis la publication d'assets, réservées puis remplies ici à la
/// réception ; DotGothic16 en repli tant qu'elles manquent (publication d'avant).
#[derive(Resource)]
pub struct Polices {
    pub texte: Handle<Font>,
    pub titre: Handle<Font>,
    /// OpenDyslexic (option d'accessibilité), pour le texte comme pour les titres.
    pub dyslexie: Handle<Font>,
    /// Absente de la publication (publication d'avant) : l'option reste sans effet.
    pub dyslexie_absente: bool,
}

/// Réponse de la sonde de `GET /etat` : l'état et la latence (ms).
pub(super) type ReponseSonde = ((), Result<(Etat, u32), String>);

/// Vide la file du WebSocket dans l'état ; ménage les tiles quand le serveur dit que le lien ne suit plus, sauf
/// derrière l'écran de chargement, qui les attend.
pub(super) fn poll_network(
    connection: Option<NonSend<Connection>>,
    chargement: Res<ChargementRes>,
    mut state: ResMut<StateRes>,
) {
    let Some(connection) = connection else { return };
    for e in connection.drain() {
        match e {
            NetEvent::Message(b) => state.0.receive(&b),
            NetEvent::Closed(fin) => {
                let duree = fin.duree.map_or_else(|| "jamais ouverte".to_owned(), |d| format!("{} s", d.as_secs()));
                let tick = state.0.tick.map_or_else(|| "aucun".to_owned(), |t| t.to_string());
                warn!("WebSocket {} ; durée : {duree} ; dernier tick reçu : {tick}", fin.cause);
                state.0.close(fin.rupture);
            }
        }
    }
    crate::reseau::menager(chargement.0.ferme && state.0.liaison >= NiveauLiaison::TilesUneAUne);
}

/// Attente au plus de l'état du serveur avant de choisir le dossier du cache (s).
pub(super) const ATTENTE_ETAT: f32 = 6.0;

/// L'état du serveur (`GET /etat`) revient ; `publications.json` reçue et l'état connu (ou
/// [`ATTENTE_ETAT`] passée) : choisit le dossier du cache de ce serveur (H-06), fait le
/// ménage, puis demande les polices ; le reste du chargement les attend (`OuvertureRes`).
pub(super) fn choisir_cache(
    mut commands: Commands,
    requetes: NonSend<Requetes<Requete>>,
    mut serveur: ResMut<ServeurRes>,
    fonts: Res<Assets<Font>>,
    mut ouv: ResMut<OuvertureRes>,
    temps: Res<Time>,
) {
    let recu = serveur.sonde.lock().ok().and_then(|r| r.try_recv().ok());
    if let Some((_, r)) = recu {
        match &r {
            Ok((e, ms)) => {
                info!("serveur {} : scénario « {} », {} joueurs, {ms} ms", serveur.adresse, e.scenario, e.joueurs)
            }
            Err(e) => warn!("serveur {} : état illisible ({e})", serveur.adresse),
        }
        serveur.etat = Some(r);
    }
    let Some((_, recue)) = &serveur.publications else { return };
    if serveur.etat.is_none() && temps.elapsed_secs() - recue < ATTENTE_ETAT {
        return;
    }
    let Some((p, _)) = serveur.publications.take() else { return };
    let scenario = serveur.scenario().to_owned();
    match crate::lancement::dossier_cache(&serveur.adresse, &scenario, p.id_tiles()) {
        Some(nom) => {
            crate::disque::choisir(&nom, &serveur.adresse, &scenario);
            crate::disque::nettoyer(crate::cache::a_garder(p.id_tiles(), p.id_assets()), &serveur.adresse, &scenario);
        }
        None => warn!("cache : pas de dossier pour « {} » : sans cache", serveur.adresse),
    }
    // D'abord les polices seules ; le reste attend qu'elles soient là (`ouv.attente`).
    // Polices : poignées réservées tout de suite, remplies à la réception.
    let h = [(); POLICES as usize].map(|_| fonts.reserve_handle());
    let chemins = [donnees::POLICE, donnees::POLICE_TEXTE, donnees::POLICE_TITRE, donnees::POLICE_DYSLEXIE];
    for (k, f) in chemins.iter().enumerate() {
        requetes.get_essentiel(Requete::Police(k as u8), &p.url_assets(f));
    }
    commands.insert_resource(Police(h[0].clone()));
    commands.insert_resource(crate::app::Polices {
        texte: h[1].clone(),
        titre: h[2].clone(),
        dyslexie: h[3].clone(),
        dyslexie_absente: false,
    });
    ouv.poignees = Some(h);
    info!("publications : {} et {}", p.tiles, p.assets);
    ouv.attente = Some(p);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn poll_requetes(
    requetes: NonSend<Requetes<Requete>>,
    mut etat: ResMut<DonneesRes>,
    mut carte_res: ResMut<CarteRes>,
    mut monde: MessageWriter<crate::app::MondeRecu>,
    mut fonts: ResMut<Assets<Font>>,
    mut ouv: ResMut<OuvertureRes>,
    (mut serveur, temps): (ResMut<ServeurRes>, Res<Time>),
    mut polices: Option<ResMut<crate::app::Polices>>,
) {
    for (cle, r) in requetes.drain() {
        if let Requete::Police(k) = cle {
            recevoir_police(k, r, &requetes, &mut etat.0, &mut ouv, &mut fonts, polices.as_deref_mut());
            continue;
        }
        // Carte : traitée à part (une tuile absente n'est pas une erreur des données).
        let Some(r) = recevoir_carte(cle, r, &mut carte_res) else { continue };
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
                let empreinte = etat.0.empreinte_index.clone().unwrap_or_default();
                match donnees::lire_index(&octets, &empreinte) {
                    Ok(x) => {
                        info!("index national : {} tiles", x.len());
                        carte_res.existants = Some(carte::paquets_existants(&x));
                        etat.0.index = Some(x);
                    }
                    Err(e) => etat.0.erreur = Some(e),
                }
            }
            Requete::Monde => {
                let empreinte = etat.0.empreinte_monde.clone().unwrap_or_default();
                match donnees::lire_monde(&octets, &empreinte) {
                    Ok(m) => {
                        monde.write(crate::app::MondeRecu(m));
                    }
                    Err(e) => etat.0.erreur = Some(e),
                }
            }
            // Elle attend l'état du serveur, pour le dossier du cache ([`choisir_cache`]).
            Requete::Publications => match Publications::lire(&String::from_utf8_lossy(&octets)) {
                Ok(p) => serveur.publications = Some((p, temps.elapsed_secs())),
                Err(e) => etat.0.erreur = Some(e),
            },
            Requete::ManifesteTiles => {
                recevoir_manifeste_tiles(&String::from_utf8_lossy(&octets), &requetes, &mut etat.0)
            }
            Requete::ManifesteAssets => {
                let texte = String::from_utf8_lossy(&octets);
                etat.0.constructions = Some(donnees::constructions(&texte));
                etat.0.modeles = donnees::modeles(&texte);
            }
            Requete::PaquetCarte(..)
            | Requete::TuileCarte(..)
            | Requete::PaquetComplet(..)
            | Requete::PlageCarte(..)
            | Requete::Police(..) => {}
        }
    }
}

/// Police `k` reçue : remplit la poignée réservée ; sans la police de repli, l'erreur reste
/// affichée. Toutes les polices reçues : la publication est rendue au client, le reste se charge.
fn recevoir_police(
    k: u8,
    r: Result<Reponse, Echec>,
    requetes: &Requetes<Requete>,
    etat: &mut EtatDonnees,
    ouv: &mut OuvertureRes,
    fonts: &mut Assets<Font>,
    polices: Option<&mut crate::app::Polices>,
) {
    ouv.polices += 1;
    if ouv.polices >= POLICES
        && let Some(p) = ouv.attente.take()
    {
        requetes.get_essentiel(Requete::ManifesteTiles, &p.url_tiles("MANIFESTE"));
        requetes.get_essentiel(Requete::ManifesteAssets, &p.url_assets("MANIFESTE"));
        etat.publications = Some(p);
    }
    let Some(h) = ouv.poignees.as_ref().and_then(|p| p.get(usize::from(k))).cloned() else { return };
    match r {
        Ok(rep) => {
            if fonts.insert(h.id(), Font::from_bytes(rep.octets)).is_err() {
                warn!("police {k} : poignée invalide");
            }
        }
        Err(e) if k == 0 => {
            warn!("police : {e}");
            etat.erreur = Some(format!("police de l'interface : {e}"));
        }
        // Publication d'avant OpenDyslexic : l'option d'accessibilité reste sans effet.
        Err(e) if usize::from(k) == POLICES as usize - 1 => {
            warn!("police OpenDyslexic absente ({e}) : option sans effet");
            if let Some(p) = polices {
                p.dyslexie_absente = true;
            }
        }
        // Publication d'avant les polices de la charte : DotGothic16 reste.
        Err(e) => warn!("police {k} absente ({e}) : police de repli"),
    }
}

/// Réponse d'une requête de la carte (plage, index de paquet, tuile) : rangée pour être
/// décodée, ou la tuile oubliée ; rendue telle quelle pour une autre requête.
fn recevoir_carte(cle: Requete, r: Result<Reponse, Echec>, carte_res: &mut CarteRes) -> Option<Result<Reponse, Echec>> {
    // Plage de la carte : redécoupée en tuiles, chacune traitée comme avant.
    if let Requete::PlageCarte(id) = cle {
        carte_res.en_vol = carte_res.en_vol.saturating_sub(1);
        let morceaux = carte_res.plages.remove(&id).unwrap_or_default();
        if let Err(e) = &r {
            debug!("carte : plage de {} tuiles : {e}", morceaux.len());
        }
        for (k, o, l) in morceaux {
            // Refusée par la limite de débit : la tuile redevient à demander (le niveau grossier reste affiché).
            if let Err(Echec::Sature) = r {
                carte_res.en_cours.remove(&k);
                continue;
            }
            match r.as_ref().ok().and_then(|rep| rep.plage(o, o + l)) {
                Some(b) => carte_res
                    .recues
                    .push((Requete::TuileCarte(k.0, k.1, k.2), Reponse { debut: o, octets: b.to_vec() })),
                None => {
                    carte_res.en_cours.remove(&k);
                    carte_res.absentes.insert(k);
                }
            }
        }
        return None;
    }
    if let Requete::PaquetCarte(..) = cle {
        carte_res.en_vol = carte_res.en_vol.saturating_sub(1);
    }
    let (Requete::PaquetCarte(n, x, y) | Requete::TuileCarte(n, x, y) | Requete::PaquetComplet(n, x, y)) = cle else {
        return Some(r);
    };
    match r {
        Ok(rep) => carte_res.recues.push((cle, rep)),
        // Index refusé par la limite de débit : redemandé après la pause.
        Err(Echec::Sature) if matches!(cle, Requete::PaquetCarte(..)) => {
            carte_res.paquets.remove(&(n, x, y));
        }
        Err(e) => {
            debug!("carte ({n}, {x}, {y}) : {e}");
            match cle {
                Requete::TuileCarte(..) => {
                    carte_res.en_cours.remove(&(n, x, y));
                    carte_res.absentes.insert((n, x, y));
                }
                _ => {
                    carte_res.paquets.insert((n, x, y), IndexPaquet::Absent);
                }
            }
            if let (Requete::PaquetComplet(..), Some((_, recus))) = (cle, &mut carte_res.nationaux) {
                *recus += 1;
            }
        }
    }
    None
}

/// Manifeste de la publication de tiles reçu : départements, empreintes, index et masque du monde demandés.
fn recevoir_manifeste_tiles(texte: &str, requetes: &Requetes<Requete>, etat: &mut EtatDonnees) {
    etat.departements = Some(donnees::departements(texte));
    etat.carte = donnees::a_une_carte(texte);
    match (donnees::empreinte_index(texte), &etat.publications) {
        (Some(e), Some(p)) => {
            requetes.get_essentiel(Requete::Index, &p.url_tiles("index.bin"));
            etat.empreinte_index = Some(e.to_owned());
        }
        _ => etat.erreur = Some("publication sans index national".to_owned()),
    }
    // Le globe est un plus : une publication sans masque des terres reste jouable.
    etat.empreinte_paquets = donnees::empreinte(texte, "paquets").map(str::to_owned);
    etat.empreinte_lieux = donnees::empreinte(texte, "lieux").map(str::to_owned);
    etat.empreinte_marees = donnees::empreinte(texte, "marees").map(str::to_owned);
    etat.empreinte_communes = donnees::empreinte(texte, "communes").map(str::to_owned);
    if let (Some(e), Some(p)) = (donnees::empreinte(texte, "monde"), &etat.publications) {
        requetes.get_essentiel(Requete::Monde, &p.url_tiles("monde.bin"));
        etat.empreinte_monde = Some(e.to_owned());
    }
}

/// Retrouve dans le catalogue le scénario que joue le serveur, une fois l'un et l'autre connus.
pub(super) fn trouver_scenario(serveur: Res<ServeurRes>, mut state: ResMut<StateRes>) {
    let scenarios = state.0.catalogue.as_ref().map(|c| &c.contenu().scenarios);
    let rang = scenarios.and_then(|s| s.iter().position(|s| s.id == serveur.scenario()));
    if state.0.rang_scenario != rang {
        state.0.rang_scenario = rang;
    }
}

/// Oublie les densités des tiles loin du point visé, quand il en arrive.
pub(super) fn oublier_densites(mut state: ResMut<StateRes>, vue: Res<VueRes>, mut faite: Local<u64>) {
    let Some(v) = &vue.0 else { return };
    let version = state.0.version_densites;
    if version != *faite {
        *faite = version;
        // Oublier les tiles lointaines ne doit pas repeindre la ligne d'état.
        state.bypass_change_detection().0.oublier_densites(v.centre, OUBLI_DENSITES);
    }
}

/// Demande au serveur les itinéraires des unités au sol choisies quand la sélection
/// change ; oublie ceux des unités qui ne sont plus suivies.
pub(super) fn envoyer_suivies(
    connection: Option<NonSend<Connection>>,
    mut state: ResMut<StateRes>,
    sel: Res<SelectionRes>,
    mut abonnement: Local<crate::itineraires::Abonnement>,
) {
    let Some(connection) = connection else { return };
    if state.0.status != ConnectionStatus::Connected {
        abonnement.oublier();
        return;
    }
    if !sel.is_changed() && !state.is_changed() {
        return;
    }
    let (unites, navires) = (sel.connues.unites(&state.0.unites), sel.connues.navires(&state.0.navires));
    let aeronefs = sel.connues.aeronefs(&state.0.aeronefs);
    // Les trains choisis aussi : qui est à leur bord.
    let trains = state.0.trains_parmi(&sel.selection.0);
    let armuriers = crate::transport::armuriers_a_suivre(&state.0, &sel.selection, &aeronefs);
    let voulue = crate::itineraires::a_suivre(&sel.selection, (&unites, &aeronefs), (&navires, &trains), &armuriers);
    let Some(m) = abonnement.message(voulue) else { return };
    if !connection.send(&m.encode()) {
        warn!("unités suivies non envoyées");
        abonnement.oublier();
        return;
    }
    let suivies = abonnement.suivies();
    if state.0.itineraires.keys().any(|n| !suivies.contains(n)) {
        state.0.itineraires.retain(|n, _| suivies.contains(n));
    }
}
