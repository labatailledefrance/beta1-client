//! Données du jeu servies par le serveur de données (H-06) : publication de
//! tiles et publication d'assets, chacune immuable et adressée par son
//! identifiant. `/publications.json` donne les deux chemins courants ; tout le
//! reste se lit sous ces chemins et se garde en cache sans expiration.
//!
//! Logique pure (lecture, validation, ligne d'état), testée en natif ; les
//! requêtes HTTP sont dans `reseau`.

use beta1_common::asset::{Place, modele_du_chemin};
use beta1_common::index::NationalIndex;
use serde::Deserialize;

/// URL des publications courantes (sur le serveur de données).
pub const URL_PUBLICATIONS: &str = "/publications.json";

/// Police de l'interface, dans la publication d'assets.
pub const POLICE: &str = "polices/DotGothic16-Regular.ttf";
/// Polices de l'interface (celles du site) : texte et titres.
pub const POLICE_TEXTE: &str = "polices/VT323-Regular.ttf";
pub const POLICE_TITRE: &str = "polices/Jersey10-Regular.ttf";
/// Police de l'option d'accessibilité pour la dyslexie (OpenDyslexic, OFL-1.1).
pub const POLICE_DYSLEXIE: &str = "polices/OpenDyslexic-Regular.otf";

/// Chemins des publications courantes, validés : `/tiles/<id>/`, `/assets/<id>/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publications {
    pub tiles: String,
    pub assets: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Brut {
    tiles: String,
    assets: String,
}

/// `/<prefixe>/<id>/` avec `id` en `[a-z0-9-]`, 1 à 64 caractères : le reste
/// est refusé (une URL venue du réseau ne choisit ni l'hôte ni le chemin).
fn identifiant<'a>(chemin: &'a str, prefixe: &str) -> Option<&'a str> {
    let id = chemin.strip_prefix('/')?.strip_prefix(prefixe)?.strip_prefix('/')?.strip_suffix('/')?;
    let ok = !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('-')
        && id.bytes().all(|o| o.is_ascii_lowercase() || o.is_ascii_digit() || o == b'-');
    ok.then_some(id)
}

impl Publications {
    pub fn lire(json: &str) -> Result<Publications, String> {
        let b: Brut = serde_json::from_str(json).map_err(|e| format!("publications.json illisible : {e}"))?;
        if identifiant(&b.tiles, "tiles").is_none() {
            return Err(format!("chemin de tiles refusé : {:?}", b.tiles));
        }
        if identifiant(&b.assets, "assets").is_none() {
            return Err(format!("chemin d'assets refusé : {:?}", b.assets));
        }
        Ok(Publications { tiles: b.tiles, assets: b.assets })
    }

    pub fn id_tiles(&self) -> &str {
        identifiant(&self.tiles, "tiles").unwrap_or_default()
    }

    pub fn id_assets(&self) -> &str {
        identifiant(&self.assets, "assets").unwrap_or_default()
    }

    /// URL (même hôte) d'un fichier de la publication de tiles.
    pub fn url_tiles(&self, relatif: &str) -> String {
        format!("{}{relatif}", self.tiles)
    }

    /// URL (même hôte) d'un fichier de la publication d'assets.
    pub fn url_assets(&self, relatif: &str) -> String {
        format!("{}{relatif}", self.assets)
    }
}

/// Lignes utiles d'un MANIFESTE : après `publication` et `version`.
fn entrees(manifeste: &str) -> impl Iterator<Item = &str> {
    manifeste.lines().filter(|l| !l.is_empty() && !l.starts_with("publication ") && !l.starts_with("version "))
}

/// Départements d'une publication de tiles (`D029 <empreinte>` par ligne) ;
/// les autres lignes (`graphe <empreinte>`…) ne sont pas des départements.
pub fn departements(manifeste: &str) -> Vec<String> {
    entrees(manifeste)
        .filter_map(|l| l.split_whitespace().next())
        .filter(|d| est_departement(d))
        .map(str::to_owned)
        .collect()
}

/// Code de département du manifeste : `D` puis trois caractères (`D029`, `D02A`, `D974`).
fn est_departement(d: &str) -> bool {
    d.len() == 4 && d.starts_with('D') && d[1..].bytes().all(|o| o.is_ascii_digit() || o == b'A' || o == b'B')
}

/// Empreinte d'un fichier national annoncée par le MANIFESTE des tiles (ligne `<cle> <empreinte>`).
pub fn empreinte<'a>(manifeste: &'a str, cle: &str) -> Option<&'a str> {
    entrees(manifeste)
        .find_map(|l| l.strip_prefix(cle).and_then(|r| r.strip_prefix(' ')))
        .map(str::trim)
        .filter(|e| e.len() >= 16 && e.bytes().all(|o| o.is_ascii_hexdigit()))
}

/// Empreinte de l'index national annoncée par le MANIFESTE des tiles (ligne `index <empreinte>`).
pub fn empreinte_index(manifeste: &str) -> Option<&str> {
    empreinte(manifeste, "index")
}

/// Vérifie qu'un fichier a l'empreinte annoncée par le MANIFESTE (préfixe BLAKE3 hexadécimal).
pub fn verifier(nom: &str, octets: &[u8], empreinte: &str) -> Result<(), String> {
    let obtenue = blake3::hash(octets).to_hex();
    if obtenue.starts_with(empreinte) {
        Ok(())
    } else {
        Err(format!("{nom} : empreinte {} au lieu de {empreinte}", &obtenue[..16]))
    }
}

/// Lit un fichier national reçu (ou l'échec de sa requête) : empreinte annoncée par le
/// MANIFESTE, puis décodage strict.
pub fn lire<T, E>(
    nom: &str,
    recu: Result<impl AsRef<[u8]>, impl std::fmt::Display>,
    empreinte: &str,
    decoder: impl FnOnce(&[u8]) -> Result<T, E>,
) -> Result<T, String> {
    let octets = recu.map_err(|e| e.to_string())?;
    verifier(nom, octets.as_ref(), empreinte)?;
    decoder(octets.as_ref()).map_err(|_| format!("{nom} illisible"))
}

/// Lit `monde.bin` (masque des terres du globe).
pub fn lire_monde(octets: &[u8], empreinte: &str) -> Result<beta1_common::monde::Monde, String> {
    lire("monde.bin", Ok::<_, String>(octets), empreinte, beta1_common::monde::Monde::decode)
}

/// La publication de tiles a une carte de fond (ligne `carte <empreinte>` du MANIFESTE).
pub fn a_une_carte(manifeste: &str) -> bool {
    entrees(manifeste).any(|l| l.starts_with("carte "))
}

/// Lit `index.bin`.
pub fn lire_index(octets: &[u8], empreinte: &str) -> Result<NationalIndex, String> {
    lire("index.bin", Ok::<_, String>(octets), empreinte, NationalIndex::decode)
}

/// Nombre de fichiers d'une publication d'assets (`<sha256>  <chemin>` par ligne).
pub fn fichiers(manifeste: &str) -> usize {
    entrees(manifeste).count()
}

/// Modèles de constructions qui ont leur propre fichier dans une publication d'assets : ceux des mods, et ceux qui
/// prennent la place d'un modèle du jeu (F-03).
pub fn constructions(manifeste: &str) -> Vec<String> {
    chemins(manifeste).filter(|c| modele_du_chemin(c, Place::Construction).is_some()).map(str::to_owned).collect()
}

/// Modèles d'une publication d'assets au format des véhicules : véhicules, aéronefs, navires, monuments…
pub fn modeles(manifeste: &str) -> Vec<String> {
    chemins(manifeste).filter_map(|c| modele_du_chemin(c, Place::Vehicule)).collect()
}

/// Chemins des fichiers d'une publication d'assets.
fn chemins(manifeste: &str) -> impl Iterator<Item = &str> {
    entrees(manifeste).filter_map(|l| l.split_once("  ")).map(|(_, chemin)| chemin)
}

/// Ce que le client sait des données.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EtatDonnees {
    pub publications: Option<Publications>,
    pub departements: Option<Vec<String>>,
    /// Empreinte de l'index national (MANIFESTE des tiles).
    pub empreinte_index: Option<String>,
    /// Empreinte du masque des terres du globe (ligne `monde` du MANIFESTE), s'il y en a un.
    pub empreinte_monde: Option<String>,
    /// Empreinte des lieux d'intérêt (ligne `lieux` du MANIFESTE).
    pub empreinte_lieux: Option<String>,
    /// Empreinte de la liste des paquets (ligne `paquets` du MANIFESTE), pour le relief.
    pub empreinte_paquets: Option<String>,
    /// Empreinte des marées (ligne `marees` du MANIFESTE), s'il y en a.
    pub empreinte_marees: Option<String>,
    /// Empreinte des communes (ligne `communes` du MANIFESTE), s'il y en a : noms et mairies
    /// de la vue contrôle.
    pub empreinte_communes: Option<String>,
    /// Index national, une fois téléchargé et vérifié.
    pub index: Option<NationalIndex>,
    /// La publication a une carte de fond (ligne `carte` du MANIFESTE).
    pub carte: bool,
    pub fichiers: Option<usize>,
    /// Fichiers de la publication d'assets qui portent un seul modèle de construction.
    pub constructions: Option<Vec<String>>,
    /// Modèles de la publication d'assets au format des véhicules.
    pub modeles: Vec<String>,
    pub erreur: Option<String>,
}

impl EtatDonnees {
    /// Ligne d'état affichée au joueur.
    pub fn ligne(&self) -> String {
        if let Some(e) = &self.erreur {
            return format!("Données indisponibles : {e}");
        }
        let Some(p) = &self.publications else { return "Données : chargement…".to_owned() };
        let court = |id: &str| id.chars().take(8).collect::<String>();
        let mut tiles = match &self.departements {
            None => "…".to_owned(),
            Some(d) if d.len() <= 4 => d.join(", "),
            Some(d) => format!("{} départements", d.len()),
        };
        if let Some(x) = &self.index {
            tiles.push_str(&format!(", {} tiles", x.len()));
        }
        let assets = match self.fichiers {
            None => "…".to_owned(),
            Some(n) => format!("{n} fichiers"),
        };
        format!("Tiles {} : {tiles} — assets {} : {assets}", court(p.id_tiles()), court(p.id_assets()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{"tiles":"/tiles/4cf1f60562e68f79/","assets":"/assets/bf566b7e10f4062b/"}"#;

    #[test]
    fn lecture() {
        let p = Publications::lire(JSON).unwrap();
        assert_eq!((p.id_tiles(), p.id_assets()), ("4cf1f60562e68f79", "bf566b7e10f4062b"));
        assert_eq!(p.url_assets(POLICE), "/assets/bf566b7e10f4062b/polices/DotGothic16-Regular.ttf");
        assert_eq!(p.url_tiles("MANIFESTE"), "/tiles/4cf1f60562e68f79/MANIFESTE");
        assert_eq!(p.url_assets("MANIFESTE"), "/assets/bf566b7e10f4062b/MANIFESTE");
    }

    #[test]
    fn refus() {
        for (a, b) in [
            ("/tiles/4cf1f60562e68f79/", "https://ailleurs.example/tiles/x/"),
            ("/tiles/4cf1f60562e68f79/", "/tiles/../x/"),
            ("/tiles/4cf1f60562e68f79/", "/tiles/4cf1f60562e68f79"),
            ("/tiles/4cf1f60562e68f79/", "/assets/4cf1f60562e68f79/"),
            ("/assets/bf566b7e10f4062b/", "/assets/BF56/"),
            ("/assets/bf566b7e10f4062b/", "/assets/a/b/"),
            ("/assets/bf566b7e10f4062b/", "/assets//"),
        ] {
            assert!(Publications::lire(&JSON.replace(a, b)).is_err(), "accepté : {b}");
        }
        assert!(Publications::lire("pas du json").is_err());
        assert!(Publications::lire(r#"{"tiles":"/tiles/a/"}"#).is_err());
        assert!(Publications::lire(&JSON.replace('}', r#","autre":1}"#)).is_err());
    }

    #[test]
    fn manifestes() {
        let t = "publication 4cf1f60562e68f79\nversion 0.1.0\nD029 eb1c48\nD02A bb\nD974 aa\ngraphe c52bd1a41982396f\n";
        assert_eq!(departements(t), ["D029", "D02A", "D974"]);
        assert_eq!(empreinte_index(t), None);
        let t = format!("{t}index 382b9db6312ec2cf\n");
        assert_eq!(departements(&t), ["D029", "D02A", "D974"]);
        assert_eq!(empreinte_index(&t), Some("382b9db6312ec2cf"));
        assert_eq!(empreinte_index("publication a\nindex ../../x\n"), None);
        assert_eq!(empreinte("index 382b9db6312ec2cf\nmonde 02e30c0f961de622\n", "monde"), Some("02e30c0f961de622"));
        assert_eq!(empreinte("mondes 02e30c0f961de622\n", "monde"), None);
        assert!(!a_une_carte(&t));
        assert!(a_une_carte("publication a\ncarte 1b192b38371751e7\n"));
        let a = "publication bf56\nversion 0.1.0\n660b  ATTRIBUTIONS.md\n44aa  modeles/arbre.glb\n";
        assert_eq!(fichiers(a), 2);
        assert!(constructions(a).is_empty());
        let mods = "aa  modeles/constructions.p24v\nbb  modeles/constructions/hesco.p24v\n\
                    cc  modeles/constructions/m/bunker.p24v\ndd  modeles/vehicules/m/leclerc.p24v\n";
        assert_eq!(
            constructions(&format!("{a}{mods}")),
            ["modeles/constructions/hesco.p24v", "modeles/constructions/m/bunker.p24v"]
        );
        assert_eq!(modeles(mods), ["m:leclerc"]);
    }

    #[test]
    fn index_verifie() {
        let x = NationalIndex::new(Vec::new()).unwrap_or_default();
        // Trame zstd d'un bloc brut vide.
        let b = x.encode(|c| {
            let mut o = vec![0x28, 0xB5, 0x2F, 0xFD, 0x20, c.len() as u8];
            o.extend_from_slice(&(1 | (c.len() as u32) << 3).to_le_bytes()[..3]);
            o.extend_from_slice(c);
            o
        });
        let e = blake3::hash(&b).to_hex()[..16].to_owned();
        assert_eq!(lire_index(&b, &e), Ok(x));
        assert!(lire_index(&b, "0000000000000000").is_err());
        assert!(lire_index(b"faux", &blake3::hash(b"faux").to_hex()[..16]).is_err());
    }

    #[test]
    fn fichier_national() {
        let e = blake3::hash(b"abc").to_hex()[..16].to_owned();
        let longueur = |b: &[u8]| if b.is_empty() { Err(()) } else { Ok(b.len()) };
        assert_eq!(lire("x.bin", Ok::<_, String>(b"abc"), &e, longueur), Ok(3));
        assert_eq!(lire("x.bin", Err::<Vec<u8>, _>("HTTP 404"), &e, longueur), Err("HTTP 404".to_owned()));
        assert_eq!(lire("x.bin", Ok::<_, String>(b"abc"), &e, |_| Err::<(), _>(())), Err("x.bin illisible".to_owned()));
        let faux = lire("x.bin", Ok::<_, String>(b"abd"), &e, longueur).unwrap_err();
        assert!(faux.starts_with("x.bin : empreinte ") && faux.ends_with(&e), "{faux}");
    }

    #[test]
    fn lignes() {
        let mut e = EtatDonnees::default();
        assert!(e.ligne().contains("chargement"));
        e.publications = Some(Publications::lire(JSON).unwrap());
        assert_eq!(e.ligne(), "Tiles 4cf1f605 : … — assets bf566b7e : …");
        e.departements = Some(vec!["D029".into()]);
        e.fichiers = Some(44);
        assert_eq!(e.ligne(), "Tiles 4cf1f605 : D029 — assets bf566b7e : 44 fichiers");
        e.departements = Some((0..101).map(|i| format!("D{i:03}")).collect());
        assert!(e.ligne().contains("101 départements"));
        e.erreur = Some("HTTP 404".into());
        assert!(e.ligne().starts_with("Données indisponibles"));
    }
}
