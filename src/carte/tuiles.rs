//! Tuiles de la carte de fond : lesquelles demander, paquets entiers et plages, réception, décodage, mémoire.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use beta1_common::geo::TileId;
use beta1_common::geodesie;
use bevy::math::DVec3;
use bevy::prelude::*;

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::carte;
use crate::chargement::ChargementRes;
use crate::communes::CommunesTuile;
use crate::donnees::{DonneesRes, Publications};
use crate::globe::Globe;
use crate::plages;
use crate::population::Population;
use crate::population::couche::CouchesPopulation;
use crate::rendu::couche::{Couche, Quad, couche, image, oublier};
use crate::rendu::{self, MatPlat};
use crate::reseau::{Echec, Reponse, Requetes};
use crate::vue::Vue;

/// Premier niveau de la carte drapé sur le globe (32 km) : en dessous, il serait trop fin pour la vue.
pub(crate) const N_DRAPE: u32 = 5;

/// Requêtes de la carte en cours.
#[derive(Clone, Copy)]
pub(crate) enum Requete {
    /// Index d'un paquet de la carte (niveau, bx, by).
    PaquetCarte(u32, i32, i32),
    /// Tuile de la carte (niveau, x, y).
    TuileCarte(u32, i32, i32),
    /// Paquet entier de la carte (niveau, bx, by), préchargé au démarrage.
    PaquetComplet(u32, i32, i32),
    /// Plage regroupant plusieurs tuiles d'un paquet (numéro dans `CarteRes::plages`).
    PlageCarte(u32),
}

/// Index d'un paquet de la carte : demandé, absent, ou (x, y) → (décalage, taille).
enum IndexPaquet {
    Demande,
    Absent,
    Pret(BTreeMap<(i32, i32), (u64, u64)>),
}

/// Carte de fond : paquets connus, tuiles en cache (une couche chacune).
#[derive(Resource, Default)]
pub(crate) struct CarteRes {
    /// Paquets qui existent (depuis l'index national) ; `None` tant qu'il n'est pas lu.
    existants: Option<BTreeSet<(u32, i32, i32)>>,
    paquets: BTreeMap<(u32, i32, i32), IndexPaquet>,
    pub(crate) tuiles: carte::Cache<TuileCarte>,
    en_cours: BTreeSet<carte::Cle>,
    absentes: BTreeSet<carte::Cle>,
    /// Réponses reçues, traitées par `carte_recevoir`.
    recues: Vec<(Requete, Reponse)>,
    /// Paquets entiers des niveaux de 32 km et plus (15 Mo pour la France),
    /// préchargés au démarrage : leurs tuiles se lisent ici, sans requête.
    complets: BTreeMap<(u32, i32, i32), Vec<u8>>,
    /// Paquets entiers demandés, et reçus (ou absents) ; `None` avant le lancement.
    pub(crate) nationaux: Option<(u32, u32)>,
    /// Paquets entiers encore à demander (les plus grossiers à la fin, pris d'abord), et demandés.
    a_precharger: Vec<(u32, i32, i32)>,
    lances: u32,
    /// Paquets plus fins demandés entiers, pour le relief lointain.
    demandes: BTreeSet<(u32, i32, i32)>,
    /// Tuiles prêtes sur les tuiles voulues, tant que l'écran de chargement est ouvert.
    pub(crate) depart: Option<(u32, u32)>,
    /// Requêtes HTTP en vol (index de paquets et plages).
    en_vol: usize,
    /// Plages en vol : numéro → (tuile, décalage, taille) de chaque tuile couverte.
    plages: BTreeMap<u32, Morceaux>,
    prochaine: u32,
}

/// Une tuile de la carte posée : sa couche, et la commune de chaque pixel (vue contrôle).
pub(crate) struct TuileCarte {
    pub(crate) base: Couche,
    pub(crate) communes: Arc<CommunesTuile>,
}

/// Une tuile de la carte a quitté la mémoire : ce qu'on avait posé par-dessus s'oublie avec elle.
#[derive(Message, Debug, Clone, Copy)]
pub(crate) struct TuileOubliee(pub(crate) carte::Cle);

/// Tuiles lues dans les paquets entiers par image au plus (décodage et image chacune).
const LOCALES_PAR_IMAGE: usize = 8;

/// Tuiles d'une plage : (tuile, décalage, taille).
type Morceaux = Vec<(carte::Cle, u64, u64)>;

/// Tuiles de la carte gardées (≈ 250 ko de mémoire graphique chacune).
const TUILES_MAX: usize = 300;

/// Requêtes de la carte en vol au plus (index de paquets et plages).
const EN_VOL_MAX: usize = 6;

/// Paquets entiers en vol au plus : avec la carte, le relief et les fichiers
/// nationaux, 16 requêtes au plus, la limite du serveur de données par adresse IP.
const COMPLETS_EN_VOL: usize = 3;

/// Tuiles de la carte au plus par territoire sur le globe.
const TUILES_GLOBE: usize = 96;

/// Tuiles manquantes examinées par image au plus, avant d'être regroupées en plages.
const TUILES_PAR_PASSE: usize = 64;

/// Tuiles de la carte voulues sur le globe : par territoire tourné vers la
/// caméra, le niveau le plus fin qui tient en `TUILES_GLOBE` tuiles.
fn voulues_globe(v: &Vue, g: &Globe, pop: &Population, oeil: DVec3) -> Vec<carte::Cle> {
    let mut out = Vec::new();
    for e in pop.etendues.values() {
        let Some(centre) = geodesie::geo_de(e.centre()) else { continue };
        let demi = f64::from(e.taille[0]).hypot(f64::from(e.taille[1])) * 500.0;
        // Face cachée (au-delà d'un quart de tour) : rien.
        if !g.face(centre, oeil) && geodesie::distance(centre, g.g) > demi {
            continue;
        }
        let mut n = carte::niveau(v.echelle).max(N_DRAPE);
        let mut k = carte::couvrant(e.sud_ouest, e.taille, n);
        while k.len() > TUILES_GLOBE && n + 1 < beta1_common::carte::NIVEAUX {
            n += 1;
            k = carte::couvrant(e.sud_ouest, e.taille, n);
        }
        out.extend(k);
    }
    out
}

/// Tuiles de la carte sous une vue à plat. Inclinée, elle voit plus loin que le rectangle de l'écran : marge selon
/// l'inclinaison.
fn voulues_carte(v: &Vue, f: &Window) -> Vec<carte::Cle> {
    let (_, p) = v.angles(v.distance(f.height()));
    let k = 0.5 * v.echelle / p.sin().max(0.35);
    carte::visibles(v.centre, [f.width() * k, f.height() * k], carte::niveau(v.echelle))
}

/// Demande les tuiles de la carte qui manquent à l'écran (niveau selon
/// l'échelle), les plus proches du centre d'abord ; sur le globe, celles des
/// territoires visibles.
#[allow(clippy::too_many_arguments)]
pub(crate) fn carte_demander(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    population: Res<CouchesPopulation>,
    donnees: Res<DonneesRes>,
    fenetres: Query<&Window>,
    cameras: Query<&GlobalTransform, With<CameraPrincipale>>,
    requetes: NonSend<Requetes<Requete>>,
    chargement: Res<ChargementRes>,
    mut carte_res: ResMut<CarteRes>,
) {
    let Some(p) = &donnees.0.publications else { return };
    if !donnees.0.carte {
        return;
    }
    precharger(&mut carte_res, &requetes, p);
    let Some(v) = &vue.0 else { return };
    if carte_res.existants.is_none() {
        return;
    }
    let Ok(f) = fenetres.single() else { return };
    let voulues = match (&globe.globe, &population.population, cameras.single()) {
        (Some(g), Some(pop), Ok(cam)) if g.actif => voulues_globe(v, g, pop, cam.translation().as_dvec3()),
        (Some(g), _, _) if g.actif => return,
        _ => voulues_carte(v, f),
    };
    let CarteRes {
        existants: Some(existants),
        paquets,
        tuiles,
        en_cours,
        absentes,
        recues,
        complets,
        depart,
        en_vol,
        plages,
        prochaine,
        ..
    } = &mut *carte_res
    else {
        return;
    };
    // Écran de chargement : tuiles voulues déjà là, ou qui n'existent pas.
    if !chargement.0.ferme {
        let pretes = voulues.iter().filter(|&&k| prete(k, tuiles, absentes, existants, paquets)).count();
        *depart = Some((pretes as u32, voulues.len() as u32));
    }
    let mut locales = 0;
    // Pause du repli (429) : rien de nouveau sur le réseau ; les tuiles
    // préchargées restent servies, et le niveau grossier reste affiché.
    let pause = crate::reseau::en_pause();
    // Tuiles à lire sur le réseau, par paquet, dans l'ordre de priorité.
    let mut a_lire: Vec<((u32, i32, i32), Morceaux)> = Vec::new();
    let mut examinees = 0;
    for k in voulues {
        if tuiles.toucher(&k) || en_cours.contains(&k) || absentes.contains(&k) {
            continue;
        }
        if examinees >= TUILES_PAR_PASSE {
            break;
        }
        examinees += 1;
        let pq = carte::paquet(k);
        match source(k, existants, paquets) {
            Source::EnRoute => {}
            Source::Inexistante => {
                absentes.insert(k);
            }
            Source::SansIndex => {
                if pause || *en_vol >= crate::reseau::permises(EN_VOL_MAX) {
                    continue;
                }
                let fin = beta1_common::tile::pack_index_len((carte::BLOC * carte::BLOC) as usize) as u64;
                requetes.get_plage(Requete::PaquetCarte(pq.0, pq.1, pq.2), &p.url_tiles(&carte::chemin(pq)), 0, fin);
                paquets.insert(pq, IndexPaquet::Demande);
                *en_vol += 1;
            }
            Source::Paquet(o, l) => match (complets.get(&pq), a_lire.iter_mut().find(|(q, _)| *q == pq)) {
                // Paquet préchargé : la tuile est déjà là, décodée par `carte_recevoir`.
                (Some(b), _) if locales < LOCALES_PAR_IMAGE => {
                    locales += 1;
                    let octets = b.get(o as usize..(o + l) as usize).map(<[u8]>::to_vec).unwrap_or_default();
                    recues.push((Requete::TuileCarte(k.0, k.1, k.2), Reponse { debut: o, octets }));
                    en_cours.insert(k);
                }
                (Some(_), _) => {}
                (None, Some((_, v))) => v.push((k, o, l)),
                (None, None) => a_lire.push((pq, vec![(k, o, l)])),
            },
        }
    }
    // Une requête par plage de tuiles voisines dans le fichier du paquet.
    'paquets: for (pq, morceaux) in a_lire {
        for plage in plages::regrouper(morceaux, plages::ECART, plages::MAX) {
            if pause || *en_vol >= crate::reseau::permises(EN_VOL_MAX) {
                break 'paquets;
            }
            let id = *prochaine;
            *prochaine = prochaine.wrapping_add(1);
            let m = plage.morceaux.iter().map(|&(_, o, l)| (o, l)).collect();
            requetes.get_morceaux(Requete::PlageCarte(id), &p.url_tiles(&carte::chemin(pq)), plage.debut, plage.fin, m);
            en_cours.extend(plage.morceaux.iter().map(|m| m.0));
            plages.insert(id, plage.morceaux);
            *en_vol += 1;
        }
    }
}

/// Dès l'index connu : les paquets de 32 km et plus, entiers (une requête chacun, sans
/// plages), pour le pays et le globe ; trois à la fois, les plus grossiers d'abord (le globe
/// et le pays entier).
fn precharger(carte_res: &mut CarteRes, requetes: &Requetes<Requete>, p: &Publications) {
    if carte_res.nationaux.is_none()
        && let Some(existants) = &carte_res.existants
    {
        let complets: Vec<_> = existants.iter().filter(|pq| pq.0 >= N_DRAPE).copied().collect();
        for &pq in &complets {
            carte_res.paquets.insert(pq, IndexPaquet::Demande);
        }
        info!("carte : {} paquets de 32 km et plus à demander", complets.len());
        carte_res.nationaux = Some((complets.len() as u32, 0));
        carte_res.a_precharger = complets;
    }
    if let Some((_, recus)) = carte_res.nationaux {
        while carte_res.lances.saturating_sub(recus) < crate::reseau::permises(COMPLETS_EN_VOL) as u32
            && let Some(pq) = carte_res.a_precharger.pop()
        {
            requetes.get_essentiel(Requete::PaquetComplet(pq.0, pq.1, pq.2), &p.url_tiles(&carte::chemin(pq)));
            carte_res.lances += 1;
        }
    }
}

/// Où se lit une tuile de la carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// Nulle part : ni elle, ni peut-être son paquet.
    Inexistante,
    /// L'index de son paquet est à demander.
    SansIndex,
    /// L'index de son paquet est demandé.
    EnRoute,
    /// Dans son paquet : décalage et taille.
    Paquet(u64, u64),
}

/// Où se lit la tuile `k`, d'après les paquets qui existent et les index reçus.
fn source(
    k: carte::Cle,
    existants: &BTreeSet<(u32, i32, i32)>,
    paquets: &BTreeMap<(u32, i32, i32), IndexPaquet>,
) -> Source {
    let pq = carte::paquet(k);
    if !existants.contains(&pq) {
        return Source::Inexistante;
    }
    match paquets.get(&pq) {
        None => Source::SansIndex,
        Some(IndexPaquet::Demande) => Source::EnRoute,
        Some(IndexPaquet::Absent) => Source::Inexistante,
        Some(IndexPaquet::Pret(m)) => m.get(&(k.1, k.2)).map_or(Source::Inexistante, |&(o, l)| Source::Paquet(o, l)),
    }
}

/// La tuile `k` est prête pour l'écran de chargement : déjà là, ou elle n'existe pas.
fn prete(
    k: carte::Cle,
    tuiles: &mut carte::Cache<TuileCarte>,
    absentes: &BTreeSet<carte::Cle>,
    existants: &BTreeSet<(u32, i32, i32)>,
    paquets: &BTreeMap<(u32, i32, i32), IndexPaquet>,
) -> bool {
    tuiles.toucher(&k) || absentes.contains(&k) || matches!(source(k, existants, paquets), Source::Inexistante)
}

/// Paquet entier voulu pour ses tuiles : celui de la tuile donnée. La carte le demande une fois.
#[derive(Message, Debug, Clone, Copy)]
pub(crate) struct PaquetVoulu(pub(crate) carte::Cle);

/// Vrai quand on sait ce que contient le paquet entier de la tuile `k` : il est là, ou il n'existe pas.
pub(crate) fn paquet_connu(carte_res: &CarteRes, k: carte::Cle) -> bool {
    let pq = carte::paquet(k);
    let absent = || matches!(carte_res.paquets.get(&pq), Some(IndexPaquet::Absent));
    let existants = carte_res.existants.as_ref();
    existants.is_some_and(|e| carte_res.complets.contains_key(&pq) || !e.contains(&pq) || absent())
}

/// Ajoute les paquets voulus à ceux à demander.
pub(crate) fn demander_paquets(mut voulus: MessageReader<PaquetVoulu>, mut carte_res: ResMut<CarteRes>) {
    for &PaquetVoulu(k) in voulus.read() {
        let (pq, c) = (carte::paquet(k), &mut *carte_res);
        if let Some((demandes, _)) = &mut c.nationaux
            && pq.0 < N_DRAPE
            && c.demandes.insert(pq)
        {
            *demandes += 1;
            c.a_precharger.push(pq);
        }
    }
}

/// Tuile de la carte du niveau `n` (32 km et plus : préchargée) qui contient la tile `t`, décodée.
pub(crate) fn tuile_prechargee(carte_res: &CarteRes, n: u32, t: TileId) -> Option<beta1_common::carte::Tuile> {
    let (x, y) = beta1_common::carte::repere(t.ix, t.iy, n);
    let pq = carte::paquet((n, x, y));
    let b = carte_res.complets.get(&pq)?;
    let Some(IndexPaquet::Pret(m)) = carte_res.paquets.get(&pq) else { return None };
    let &(o, l) = m.get(&(x, y))?;
    beta1_common::carte::Tuile::decode(b.get(o as usize..(o + l) as usize)?).ok()
}

/// Index de paquets et tuiles reçus : décodés, peints, mis en cache.
pub(crate) fn carte_recevoir(
    mut commands: Commands,
    quad: Res<Quad>,
    mut carte_res: ResMut<CarteRes>,
    mut oubliees: MessageWriter<TuileOubliee>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    for (cle, rep) in std::mem::take(&mut carte_res.recues) {
        match cle {
            Requete::PaquetCarte(n, bx, by) => {
                let e = beta1_common::tile::decode_pack_index(
                    rep.plage(0, rep.debut + rep.octets.len() as u64).unwrap_or(&[]),
                );
                let etat = match e {
                    Ok(e) => {
                        IndexPaquet::Pret(e.into_iter().map(|p| ((p.ix, p.iy), (p.offset, u64::from(p.len)))).collect())
                    }
                    Err(_) => IndexPaquet::Absent,
                };
                carte_res.paquets.insert((n, bx, by), etat);
            }
            Requete::PaquetComplet(n, bx, by) => {
                // Fichier entier (requête sans plage) : index en tête, décalages absolus.
                let pq = (n, bx, by);
                let etat = match (rep.debut, beta1_common::tile::decode_pack_index(&rep.octets)) {
                    (0, Ok(e)) => {
                        let m = e.into_iter().map(|p| ((p.ix, p.iy), (p.offset, u64::from(p.len)))).collect();
                        carte_res.complets.insert(pq, rep.octets);
                        IndexPaquet::Pret(m)
                    }
                    _ => {
                        warn!("carte : paquet ({n}, {bx}, {by}) illisible");
                        IndexPaquet::Absent
                    }
                };
                carte_res.paquets.insert(pq, etat);
                if let Some((_, recus)) = &mut carte_res.nationaux {
                    *recus += 1;
                }
            }
            Requete::TuileCarte(n, x, y) => {
                let k = (n, x, y);
                carte_res.en_cours.remove(&k);
                let pq = carte::paquet(k);
                let Some(IndexPaquet::Pret(m)) = carte_res.paquets.get(&pq) else { continue };
                let Some(&(o, l)) = m.get(&(x, y)) else { continue };
                let tuile = rep.plage(o, o + l).and_then(|b| beta1_common::carte::Tuile::decode(b).ok());
                let Some(tuile) = tuile else {
                    warn!("carte : tuile ({n}, {x}, {y}) illisible");
                    carte_res.absentes.insert(k);
                    continue;
                };
                let cote = beta1_common::carte::N as u32;
                let h = images.add(image(cote, cote, carte::pixels(&tuile, n), false));
                let base = couche(&mut commands, &quad, &mut mats, h, rendu::ordre_carte(n));
                let communes = Arc::new(CommunesTuile::de(&tuile));
                for (ancienne, t) in carte_res.tuiles.garder(k, TuileCarte { base, communes }, TUILES_MAX) {
                    oublier(&mut commands, &mut images, t.base);
                    oubliees.write(TuileOubliee(ancienne));
                }
            }
            // Redécoupée en tuiles à la réception ([`recevoir_carte`]).
            Requete::PlageCarte(_) => {}
        }
    }
}

/// Réponses du serveur de données pour la carte ; l'index national lu dit quels paquets existent.
pub(crate) fn recevoir(
    requetes: NonSend<Requetes<Requete>>,
    donnees: Res<DonneesRes>,
    mut carte_res: ResMut<CarteRes>,
) {
    if carte_res.existants.is_none()
        && let Some(index) = &donnees.0.index
    {
        carte_res.existants = Some(carte::paquets_existants(index));
    }
    for (cle, r) in requetes.drain() {
        recevoir_carte(cle, r, &mut carte_res);
    }
}

/// Réponse d'une requête de la carte (plage, index de paquet, tuile) : rangée pour être
/// décodée, ou la tuile oubliée.
fn recevoir_carte(cle: Requete, r: Result<Reponse, Echec>, carte_res: &mut CarteRes) {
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
        return;
    }
    if let Requete::PaquetCarte(..) = cle {
        carte_res.en_vol = carte_res.en_vol.saturating_sub(1);
    }
    let (Requete::PaquetCarte(n, x, y) | Requete::TuileCarte(n, x, y) | Requete::PaquetComplet(n, x, y)) = cle else {
        return;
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_tuile_se_lit_dans_son_paquet() {
        let k: carte::Cle = (5, 3, 4);
        let pq = carte::paquet(k);
        let existants = BTreeSet::from([pq]);
        let ou = |index: Option<IndexPaquet>| source(k, &existants, &index.map(|i| (pq, i)).into_iter().collect());
        assert_eq!(ou(None), Source::SansIndex);
        assert_eq!(ou(Some(IndexPaquet::Demande)), Source::EnRoute);
        assert_eq!(ou(Some(IndexPaquet::Absent)), Source::Inexistante);
        assert_eq!(ou(Some(IndexPaquet::Pret([((9, 9), (0, 1))].into()))), Source::Inexistante, "une autre");
        assert_eq!(ou(Some(IndexPaquet::Pret([((3, 4), (70, 12))].into()))), Source::Paquet(70, 12));
        assert_eq!(source(k, &Default::default(), &BTreeMap::new()), Source::Inexistante, "pas de paquet");
    }
}
