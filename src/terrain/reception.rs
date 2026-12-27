//! Requêtes du relief : fichiers de la publication (paquets, marées, grains, modèles d'arbres),
//! index des paquets, puis plages de tiles autour du point visé. Ce qui arrive est rangé dans
//! [`Terrain`] ; les tiles reçues partent au décodage ([`super::decodage`]).
//!
//! Le choix de ce qu'il faut lire ([`examiner`], [`decouper`]) et le rangement des réponses ne
//! touchent pas au réseau : seuls les deux systèmes parlent aux requêtes.

use std::collections::BTreeMap;

use beta1_common::geo::{Pos, TileId};
use beta1_common::marees::Marees;
use beta1_common::paquets::Paquets;
use beta1_common::tile;
use bevy::prelude::*;

use super::{Index, Morceaux, Terrain, Tuile, attendue, decodage, distance, fin};
use crate::app::{ChargementRes, DonneesRes, GlobeRes, Signaler, VueRes};
use crate::batiments::textures::{self, Textures};
use crate::chargement::Etape;
use crate::donnees::{self, Publications};
use crate::modeles_arbres::{self, Modeles};
use crate::plages::{self, Plage};
use crate::reseau::{Echec, Reponse, Requetes, permises};
use crate::{grain, relief, sol};

/// Requêtes du relief.
#[derive(Clone, Copy)]
pub(super) enum Req {
    Paquets,
    /// Marées des tiles côtières (`marees.bin`, publication des tiles).
    Marees,
    /// Grain du sol (`sol.p24t`, publication d'assets).
    GrainSol,
    /// Grain des matériaux des bâtiments (`batiments.p24t`, publication d'assets).
    Grain,
    /// Matières des bâtiments vus de près (`matieres.p24m`, publication d'assets).
    Matieres,
    /// Modèles d'arbres (`arbres.p24a`, publication d'assets).
    Arbres,
    /// Tile proche, relue pour son relief de 1 m ([`fin`]).
    Fin(TileId),
    /// Textures des arbres (`arbres.p24t`, publication d'assets).
    TexturesArbres,
    /// Index d'un paquet.
    Index(CleIndex),
    /// Plage de tiles voisines d'un paquet (numéro dans `Terrain::plages`).
    Plage(u32),
}

/// Index d'un paquet : (rang du département dans la liste, bx, by).
type CleIndex = (u16, i32, i32);
/// Paquet de tiles : (rang du département dans la liste, bloc).
type PaquetTiles = (usize, (i32, i32));
/// Réponse à une requête.
pub(super) type Recu = Result<Reponse, Echec>;

/// Requêtes du relief en vol au plus (index de paquets et plages).
pub(super) const EN_VOL_MAX: usize = 4;
/// Tiles manquantes examinées par image au plus, avant d'être regroupées en plages.
const TILES_PAR_PASSE: usize = 48;

/// Demande les fichiers de la publication, les index des paquets et les tiles autour du point
/// visé ; signale l'avancement du relief de départ à l'écran de chargement.
#[allow(clippy::too_many_arguments)]
pub(super) fn demander(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    donnees: Res<DonneesRes>,
    fenetres: Query<&Window>,
    requetes: NonSend<Requetes<Req>>,
    chargement: Res<ChargementRes>,
    mut terrain: ResMut<Terrain>,
    mut signaler: MessageWriter<Signaler>,
) {
    let (d, ouvert) = (&donnees.0, !chargement.0.ferme);
    // Publication sans relief (pas de ligne `paquets`) : rien à attendre.
    if ouvert && d.departements.is_some() && d.empreinte_paquets.is_none() {
        signaler.write(Signaler::Etape(Etape::ReliefDepart, 0, 0));
    }
    let (Some(p), Some(_)) = (&d.publications, &d.empreinte_paquets) else { return };
    let t = &mut *terrain;
    demander_fichiers(t, p, d.empreinte_marees.is_some(), &requetes);
    let (Some(v), Some(_)) = (&vue.0, &t.paquets) else { return };
    let visible = !globe.actif() && distance(v, &fenetres) <= relief::VISIBLE;
    if ouvert {
        // Tiles décodées (ou sans relief) à moins de 3 km du départ.
        let (pretes, total) = if visible { pretes(t, v.centre, relief::NIVEAUX[1]) } else { (0, 0) };
        signaler.write(Signaler::Etape(Etape::ReliefDepart, pretes, total));
    }
    // Pause du repli (429) : rien de nouveau sur le réseau.
    if !visible || crate::reseau::en_pause() {
        return;
    }
    let a_lire = examiner(t, v.centre, relief::niveaux()[3] * 1.12);
    for (cle, chemin) in a_lire.index {
        let fin = tile::pack_index_len((tile::PACK_SIDE * tile::PACK_SIDE) as usize) as u64;
        requetes.get_plage(Req::Index(cle), &p.url_tiles(&chemin), 0, fin);
    }
    for (id, chemin, plage) in decouper(t, a_lire.tiles) {
        let m = plage.morceaux.iter().map(|&(_, o, l)| (o, l)).collect();
        requetes.get_morceaux(Req::Plage(id), &p.url_tiles(&chemin), plage.debut, plage.fin, m);
    }
}

/// Demande une fois les fichiers indispensables des deux publications ; sans marées
/// (`marees`), l'estran reste comme la chaîne l'a rangé.
fn demander_fichiers(t: &mut Terrain, p: &Publications, marees: bool, requetes: &Requetes<Req>) {
    if std::mem::replace(&mut t.fichiers_demandes, true) {
        return;
    }
    requetes.get_essentiel(Req::Grain, &p.url_assets(grain::CHEMIN));
    requetes.get_essentiel(Req::GrainSol, &p.url_assets(sol::CHEMIN));
    requetes.get_essentiel(Req::Matieres, &p.url_assets(textures::CHEMIN));
    requetes.get_essentiel(Req::Arbres, &p.url_assets(modeles_arbres::CHEMIN));
    requetes.get_essentiel(Req::TexturesArbres, &p.url_assets(modeles_arbres::CHEMIN_TEXTURES));
    if marees {
        requetes.get_essentiel(Req::Marees, &p.url_tiles("marees.bin"));
    } else {
        t.marees = Some(None);
    }
    requetes.get_essentiel(Req::Paquets, &p.url_tiles("paquets.bin"));
}

/// Tiles décodées ou sans relief à moins de `rayon` de `centre`, et leur total.
fn pretes(t: &Terrain, centre: Pos, rayon: f32) -> (u32, u32) {
    relief::autour(centre, rayon).iter().fold((0, 0), |(pretes, total), tile| {
        let prete = matches!(t.tiles.get(tile), Some(Tuile::Prete { .. } | Tuile::Absente));
        (pretes + u32::from(prete), total + 1)
    })
}

/// Ce qui manque autour du point visé.
#[derive(Default)]
struct ALire {
    /// Index de paquets à demander, et le chemin du paquet.
    index: Vec<(CleIndex, String)>,
    /// Tiles à lire, par paquet, les plus proches d'abord.
    tiles: Vec<(PaquetTiles, Morceaux)>,
}

/// Cherche les tiles qui manquent à moins de `rayon` de `centre` dans les index des paquets,
/// les plus proches d'abord. Les index rendus sont notés comme demandés ; une tile qu'aucun
/// paquet n'a est absente.
fn examiner(t: &mut Terrain, centre: Pos, rayon: f32) -> ALire {
    let mut a_lire = ALire::default();
    let Terrain { paquets: Some(paquets), index, tiles, en_vol, retouches, .. } = t else { return a_lire };
    let mut examinees = 0;
    for tile in relief::autour(centre, rayon) {
        match tiles.get(&tile) {
            None => {}
            Some(Tuile::Prete { .. }) if retouches.a_relire(tile) => {}
            Some(_) => continue,
        }
        if examinees >= TILES_PAR_PASSE {
            break;
        }
        examinees += 1;
        let (zone, zi, iy) = (tile.zone(), tile.zone_ix(), tile.iy);
        let bloc = tile::pack_of(zi, iy);
        let mut attente = false;
        let mut trouve = None;
        for (k, (d, blocs)) in paquets.departements().iter().enumerate() {
            if relief::zone_departement(d) != zone || blocs.binary_search(&bloc).is_err() {
                continue;
            }
            let cle = (k as u16, bloc.0, bloc.1);
            match index.get(&cle) {
                None if *en_vol >= permises(EN_VOL_MAX) => attente = true,
                None => {
                    a_lire.index.push((cle, relief::chemin_paquet(d, bloc)));
                    index.insert(cle, Index::Demande);
                    *en_vol += 1;
                    attente = true;
                }
                Some(Index::Demande) => attente = true,
                Some(Index::Absent) => {}
                Some(Index::Pret(m)) => {
                    if let Some(&(o, l)) = m.get(&(zi, iy)) {
                        trouve = Some((k, o, l));
                    }
                }
            }
        }
        match trouve {
            Some((k, o, l)) => match a_lire.tiles.iter_mut().find(|(q, _)| *q == (k, bloc)) {
                Some((_, v)) => v.push((tile, o, l)),
                None => a_lire.tiles.push(((k, bloc), vec![(tile, o, l)])),
            },
            None if !attente => {
                tiles.insert(tile, Tuile::Absente);
            }
            None => {}
        }
    }
    a_lire
}

/// Découpe les tiles à lire en requêtes, une par plage de tiles voisines dans le fichier du
/// paquet, sans dépasser les requêtes en vol : numéro de la plage, chemin du paquet, plage. Les
/// tiles des requêtes rendues sont notées comme demandées.
fn decouper(t: &mut Terrain, a_lire: Vec<(PaquetTiles, Morceaux)>) -> Vec<(u32, String, Plage<TileId>)> {
    let mut out = Vec::new();
    for ((k, bloc), morceaux) in a_lire {
        let Some((d, _)) = t.paquets.as_ref().and_then(|p| p.departements().get(k)) else { continue };
        let chemin = relief::chemin_paquet(d, bloc);
        for plage in plages::regrouper(morceaux, plages::ECART, plages::MAX) {
            if t.en_vol >= permises(EN_VOL_MAX) {
                return out;
            }
            let id = t.prochaine;
            t.prochaine = t.prochaine.wrapping_add(1);
            for m in &plage.morceaux {
                // Une tile qu'on relit reste posée jusqu'à ce que sa nouvelle version soit prête.
                let posee = matches!(t.tiles.get(&m.0), Some(Tuile::Prete { .. }));
                if !t.retouches.redemander(m.0, posee) {
                    t.tiles.insert(m.0, Tuile::Demandee);
                }
            }
            t.plages.insert(id, (k, plage.morceaux.clone()));
            t.en_vol += 1;
            out.push((id, chemin.clone(), plage));
        }
    }
    out
}

/// Réponses reçues, puis tiles décodées en tâches de fond.
pub(super) fn recevoir(
    requetes: NonSend<Requetes<Req>>,
    donnees: Res<DonneesRes>,
    mut terrain: ResMut<Terrain>,
    mut signaler: MessageWriter<Signaler>,
) {
    let t = &mut *terrain;
    for (cle, r) in requetes.drain() {
        match cle {
            Req::Paquets => {
                let empreinte = donnees.0.empreinte_paquets.as_deref().unwrap_or_default();
                match donnees::lire("paquets.bin", r.map(|rep| rep.octets), empreinte, Paquets::decode) {
                    Ok(p) => {
                        info!("relief : {} paquets dans {} départements", p.len(), p.departements().len());
                        t.paquets = Some(p);
                    }
                    Err(e) => {
                        signaler.write(Signaler::Erreur(e));
                    }
                }
            }
            Req::Marees => {
                let empreinte = donnees.0.empreinte_marees.as_deref().unwrap_or_default();
                t.marees =
                    Some(match donnees::lire("marees.bin", r.map(|rep| rep.octets), empreinte, Marees::decode) {
                        Ok(m) => {
                            info!("marées : {} tiles côtières", m.tiles().len());
                            Some(m)
                        }
                        Err(e) => {
                            warn!("{e} : estran sans marée");
                            None
                        }
                    });
            }
            Req::Grain => t.grain_recu = Some(lire_grain(r, grain::CHEMIN, grain::COUCHES, "bâtiments sans grain")),
            Req::GrainSol => t.grain_sol_recu = Some(lire_grain(r, sol::CHEMIN, sol::COUCHES, "sol sans grain")),
            Req::Matieres => t.matieres_recues = Some(lire_matieres(r)),
            Req::Arbres => t.arbres_recus = Some(lire_modeles(r)),
            Req::TexturesArbres => t.textures_arbres_recues = Some(lire_textures(r)),
            Req::Index(cle) => ranger_index(t, cle, r),
            Req::Fin(id) => fin::ranger(t, id, r),
            Req::Plage(id) => ranger_plage(t, id, &r),
        }
    }
    decodage::lancer(t);
    decodage::poser(t);
}

/// Tableau de textures reçu, à `couches` couches ; absent ou illisible : `sans` dit ce qui manquera.
fn lire_grain(r: Recu, chemin: &str, couches: u32, sans: &str) -> Option<grain::Tableau> {
    let tableau = r.ok().and_then(|rep| grain::decoder(&rep.octets, couches));
    if tableau.is_none() {
        warn!("{chemin} absent ou illisible : {sans}");
    }
    tableau
}

/// Matières des bâtiments reçues.
fn lire_matieres(r: Recu) -> Option<Textures> {
    let t = r.ok().and_then(|rep| textures::decoder(&rep.octets));
    if t.is_none() {
        warn!("{} absent ou illisible : bâtiments sans détail", textures::CHEMIN);
    }
    t
}

/// Modèles d'arbres reçus.
fn lire_modeles(r: Recu) -> Option<Modeles> {
    match r.map_err(|e| e.to_string()).and_then(|rep| Modeles::lire(&rep.octets)) {
        Ok(m) => {
            info!("arbres : {} modèles", m.modeles.len());
            Some(m)
        }
        Err(e) => {
            warn!("{} absent ou illisible ({e}) : pas d'arbres", modeles_arbres::CHEMIN);
            None
        }
    }
}

/// Textures des arbres reçues ; leur nombre de couches est vérifié contre les modèles une fois
/// les deux reçus ([`super::boisement`]).
fn lire_textures(r: Recu) -> Option<grain::Tableau> {
    let couches = |b: &[u8]| Some(u32::from_le_bytes(b.get(8..12)?.try_into().ok()?));
    let n = r.as_ref().ok().and_then(|rep| couches(&rep.octets)).unwrap_or_default();
    lire_grain(r, modeles_arbres::CHEMIN_TEXTURES, n, "pas d'arbres")
}

/// Index d'un paquet reçu ; refusé par la limite de débit, il sera redemandé après la pause.
fn ranger_index(t: &mut Terrain, cle: CleIndex, r: Recu) {
    t.en_vol = t.en_vol.saturating_sub(1);
    if let Err(Echec::Sature) = r {
        t.index.remove(&cle);
        return;
    }
    let lu = r
        .ok()
        .and_then(|rep| tile::decode_pack_index(rep.plage(0, rep.debut + rep.octets.len() as u64).unwrap_or(&[])).ok());
    let etat = lu.map_or(Index::Absent, |e| {
        Index::Pret(e.into_iter().map(|p| ((p.ix, p.iy), (p.offset, u64::from(p.len)))).collect::<BTreeMap<_, _>>())
    });
    t.index.insert(cle, etat);
}

/// Plage reçue, redécoupée en tiles qui attendent leur décodage. Refusées par la limite de
/// débit, elles seront redemandées ; sur un autre échec, elles sont absentes.
fn ranger_plage(t: &mut Terrain, id: u32, r: &Recu) {
    t.en_vol = t.en_vol.saturating_sub(1);
    let (k, morceaux) = t.plages.remove(&id).unwrap_or_default();
    if let Err(e) = r {
        debug!("relief : plage de {} tiles : {e}", morceaux.len());
    }
    for (tile, o, l) in morceaux {
        // Tile oubliée pendant le vol, ou déjà servie par une autre requête (oubliée puis
        // redemandée) : rien à faire.
        if !attendue(t, tile) {
            continue;
        }
        if let Err(Echec::Sature) = r {
            if !t.retouches.manquer(tile, true) {
                t.tiles.remove(&tile);
            }
            continue;
        }
        match r.as_ref().ok().and_then(|rep| rep.plage(o, o + l)) {
            Some(b) => t.recues.push_back((tile, k, b.to_vec())),
            // Une tile qu'on relisait garde ce qu'elle montre.
            None if t.retouches.manquer(tile, false) => {}
            None => {
                t.tiles.insert(tile, Tuile::Absente);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::essais::{self, centre, tile_en, zstd};
    use super::*;

    /// Rayon examiné : la tile du centre et ses voisines.
    const RAYON: f32 = 1000.0;

    /// Terrain d'une publication d'un seul département, dont les paquets couvrent `centre`.
    fn terrain(c: Pos) -> Terrain {
        let mut blocs: Vec<_> = relief::autour(c, 2000.0).iter().map(|t| tile::pack_of(t.zone_ix(), t.iy)).collect();
        blocs.sort_unstable();
        blocs.dedup();
        let paquets = Paquets::new(BTreeMap::from([("D029".to_owned(), blocs)])).unwrap();
        Terrain { paquets: Some(paquets), marees: Some(None), ..default() }
    }

    fn recu(octets: Vec<u8>) -> Recu {
        Ok(Reponse { debut: 0, octets })
    }

    #[test]
    fn de_l_index_a_la_tile_a_decoder() {
        let id = tile_en(146);
        let c = centre(id);
        let mut t = terrain(c);
        let ALire { index, tiles: a_lire } = examiner(&mut t, c, RAYON);
        let blocs: std::collections::BTreeSet<_> =
            relief::autour(c, RAYON).iter().map(|t| tile::pack_of(t.zone_ix(), t.iy)).collect();
        assert_eq!((index.len(), a_lire.len(), t.en_vol), (blocs.len(), 0, blocs.len()));
        assert!(t.tiles.is_empty(), "en attente de l'index : ni demandée ni absente");
        assert!(examiner(&mut t, c, RAYON).index.is_empty(), "index déjà demandés");

        // Le paquet n'a que la tile 146 : les voisines sont absentes.
        let octets = essais::pleine_mer(id);
        let paquet = tile::encode_pack(&[(id.zone_ix(), id.iy, &octets)]);
        for (cle, _) in index {
            ranger_index(&mut t, cle, recu(paquet.clone()));
        }
        assert_eq!(t.en_vol, 0);
        let ALire { index, tiles: a_lire } = examiner(&mut t, c, RAYON);
        assert!(index.is_empty());
        assert_eq!(a_lire.iter().flat_map(|(_, m)| m).map(|m| m.0).collect::<Vec<_>>(), [id]);
        assert!(matches!(t.tiles.get(&tile_en(147)), Some(Tuile::Absente)));

        // Une seule plage, demandée une fois ; ses octets partent au décodage.
        let plages = decouper(&mut t, a_lire);
        assert_eq!((plages.len(), t.en_vol), (1, 1));
        assert!(plages[0].1.starts_with("departements/D029/paquets/bloc_"));
        assert!(attendue(&t, id));
        assert!(examiner(&mut t, c, RAYON).tiles.is_empty(), "tile déjà demandée");
        ranger_plage(&mut t, plages[0].0, &recu(paquet));
        assert_eq!((t.en_vol, t.recues.len()), (0, 1));
        assert_eq!(t.recues[0], (id, 0, octets));
        let total = relief::autour(c, RAYON).len() as u32;
        assert_eq!(pretes(&t, c, RAYON), (total - 1, total), "toutes connues, sauf celle qui se décode");
    }

    #[test]
    fn debit_limite_redemande_echec_absent() {
        let id = tile_en(146);
        let mut t = terrain(centre(id));
        let cle = (0, 9, 427);
        t.index.insert(cle, Index::Demande);
        ranger_index(&mut t, cle, Err(Echec::Sature));
        assert!(!t.index.contains_key(&cle), "à redemander après la pause");
        ranger_index(&mut t, cle, Err(Echec::Autre("HTTP 404".into())));
        assert!(matches!(t.index.get(&cle), Some(Index::Absent)));

        let bloc = tile::pack_of(id.zone_ix(), id.iy);
        let demander = |t: &mut Terrain| decouper(t, vec![((0, bloc), vec![(id, 0, 10)])])[0].0;
        let k = demander(&mut t);
        ranger_plage(&mut t, k, &Err(Echec::Sature));
        assert!(!t.tiles.contains_key(&id), "à redemander après la pause");
        let k = demander(&mut t);
        ranger_plage(&mut t, k, &Err(Echec::Autre("HTTP 404".into())));
        assert!(matches!(t.tiles.get(&id), Some(Tuile::Absente)));
        // Oubliée pendant le vol (caméra partie) : la réponse est jetée.
        let k = demander(&mut t);
        t.tiles.remove(&id);
        ranger_plage(&mut t, k, &recu(vec![0; 10]));
        assert!(t.recues.is_empty() && !t.tiles.contains_key(&id));
    }

    #[test]
    fn requetes_en_vol_bornees() {
        let id = tile_en(146);
        let mut t = terrain(centre(id));
        let bloc = tile::pack_of(id.zone_ix(), id.iy);
        // Tiles trop éloignées dans le fichier pour tenir dans une même plage.
        let morceaux: Morceaux = (0..10).map(|k| (tile_en(146 + k), k as u64 * 4 * plages::MAX, 10)).collect();
        let v = decouper(&mut t, vec![((0, bloc), morceaux)]);
        assert_eq!((v.len(), t.en_vol, t.tiles.len()), (EN_VOL_MAX, EN_VOL_MAX, EN_VOL_MAX));
    }

    #[test]
    fn fichiers_absents_ou_illisibles() {
        assert!(lire_modeles(Err(Echec::Autre("HTTP 404".into()))).is_none());
        assert!(lire_modeles(recu(zstd(b"faux"))).is_none());
        assert!(lire_modeles(recu(modeles_arbres::tests::fichier(&[0, 1]))).is_some());
        // Textures : une couche d'un pixel ; le nombre de couches vient du fichier.
        let mut p24t = b"P24T".to_vec();
        p24t.extend([1u32.to_le_bytes(), 1u32.to_le_bytes()].concat());
        p24t.extend([9, 9, 9, 255]);
        assert_eq!(lire_textures(recu(p24t.clone())).map(|t| (t.cote, t.couches)), Some((1, 1)));
        assert!(lire_grain(recu(p24t), "x.p24t", 2, "sans grain").is_none(), "une couche au lieu de deux");
        assert!(lire_textures(recu(b"P24T".to_vec())).is_none(), "tronqué");
        assert!(lire_matieres(recu(b"P24M".to_vec())).is_none(), "tronqué");
    }
}
