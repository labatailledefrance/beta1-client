//! Le serveur de données d'un essai, sur cette machine : la publication de Brest que livre la chaîne de données (de vraies
//! tiles, leur carte, leurs lieux et leurs communes), et, pour chaque asset que le client demande, un fichier fabriqué au
//! plus petit, de son format.

use std::io::{Cursor, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::image::{Image, ImageFormat};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::reseau::tests::{recue, reponse};
use crate::{feux, fond, foule, grain, matieres, modeles_arbres, modeles_vehicules, sons};

/// Identifiant de la publication de tiles (hexadécimal, comme les vrais), que le serveur de jeu annonce aussi.
pub const PUBLICATION: &str = "b2e57";
pub const TILES: &str = "/tiles/b2e57/";
const ASSETS: &str = "/assets/essai/";

/// Dossier de la publication d'essai de Brest. Sans elle l'essai se saute ; il échoue là où elle est promise.
pub fn publication() -> Option<PathBuf> {
    let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/generated/essai-ci/publication");
    if d.join("COMPLET").is_file() {
        return Some(d);
    }
    assert!(!super::donnees_promises(), "jeu d'essai de Brest absent de {}", d.display());
    eprintln!("pas de jeu d'essai de Brest : essai sauté");
    None
}

/// Ce que le serveur fait d'une requête d'après son chemin : y répondre, après ce délai, ou la refuser.
pub type Humeur = fn(&str) -> Option<Duration>;

/// Le serveur, jusqu'à la fin de l'essai.
pub struct Donnees {
    pub url: String,
    absents: Arc<Mutex<Vec<String>>>,
    paquets: Arc<AtomicUsize>,
}

impl Donnees {
    /// Sert les tiles du dossier `tiles` et les assets fabriqués, une requête par connexion.
    pub fn servir(tiles: PathBuf) -> Donnees {
        Donnees::servir_au_menu(tiles, None)
    }

    /// Les mêmes, servis selon `humeur`.
    pub fn servir_selon(tiles: PathBuf, humeur: Humeur) -> Donnees {
        Donnees::lancer(tiles, None, humeur)
    }

    /// Les mêmes, et ce catalogue et cet affichage au menu qui les demande (`GET /catalogue`).
    pub fn servir_au_menu(tiles: PathBuf, contenu: Option<[Vec<u8>; 2]>) -> Donnees {
        Donnees::lancer(tiles, contenu, |_| Some(Duration::ZERO))
    }

    fn lancer(tiles: PathBuf, contenu: Option<[Vec<u8>; 2]>, humeur: Humeur) -> Donnees {
        let contenu = contenu.map(|c| {
            let morceaux = c.iter().flat_map(|x| [&(x.len() as u32).to_le_bytes()[..], x.as_slice()].concat());
            fond::MAGIQUE.iter().copied().chain(morceaux).collect::<Vec<u8>>()
        });
        let ecoute = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", ecoute.local_addr().unwrap());
        let absents = Arc::<Mutex<Vec<String>>>::default();
        let paquets = Arc::<AtomicUsize>::default();
        let (note, compte) = (absents.clone(), paquets.clone());
        std::thread::spawn(move || {
            for mut s in ecoute.incoming().flatten() {
                let (tiles, contenu) = (tiles.clone(), contenu.clone());
                let (note, compte) = (note.clone(), compte.clone());
                std::thread::spawn(move || {
                    let requete = recue(&mut s);
                    compte.fetch_add(usize::from(requete.contains("/paquets/")), Ordering::Relaxed);
                    let Some(delai) = humeur(chemin_de(&requete)) else {
                        let _ = s.write_all(&reponse("404 Not Found", "", b""));
                        return;
                    };
                    std::thread::sleep(delai);
                    let _ = s.write_all(&repondre(&requete, (&tiles, contenu), &note));
                });
            }
        });
        Donnees { url, absents, paquets }
    }

    /// Requêtes reçues pour des paquets de tiles.
    pub fn paquets(&self) -> usize {
        self.paquets.load(Ordering::Relaxed)
    }

    /// Fichiers de la publication de tiles que le client a demandés et qu'elle n'a pas.
    pub fn absents(&self) -> Vec<String> {
        self.absents.lock().unwrap().iter().filter(|c| c.starts_with(TILES)).cloned().collect()
    }
}

/// Le chemin que demande une requête.
fn chemin_de(requete: &str) -> &str {
    requete.split_whitespace().nth(1).unwrap_or_default()
}

fn repondre(requete: &str, (tiles, contenu): (&Path, Option<Vec<u8>>), absents: &Mutex<Vec<String>>) -> Vec<u8> {
    let chemin = chemin_de(requete);
    let octets = if chemin == "/catalogue" { contenu } else { fichier(chemin, tiles) };
    let Some(octets) = octets else {
        absents.lock().unwrap().push(chemin.to_owned());
        return reponse("404 Not Found", "", b"");
    };
    let Some((a, b)) = plage(requete) else { return reponse("200 OK", "", &octets) };
    let b = (b + 1).min(octets.len());
    if a >= b {
        return reponse("416 Range Not Satisfiable", "", b"");
    }
    reponse("206 Partial Content", &format!("Content-Range: bytes {a}-{}/{}\r\n", b - 1, octets.len()), &octets[a..b])
}

/// Premier et dernier octets de l'en-tête `Range`, s'il y en a un.
fn plage(requete: &str) -> Option<(usize, usize)> {
    let requete = requete.to_ascii_lowercase();
    let (a, b) = requete.lines().find_map(|l| l.strip_prefix("range: bytes="))?.trim().split_once('-')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

fn fichier(chemin: &str, tiles: &Path) -> Option<Vec<u8>> {
    if let Some(relatif) = chemin.strip_prefix(TILES) {
        return std::fs::read(tiles.join(relatif)).ok();
    }
    if let Some(relatif) = chemin.strip_prefix(ASSETS) {
        return asset(relatif);
    }
    match chemin {
        "/publications.json" => Some(format!(r#"{{"tiles":"{TILES}","assets":"{ASSETS}"}}"#).into_bytes()),
        "/etat" => {
            let empreinte = crate::lancement::empreinte_locale();
            Some(format!(r#"{{"format":1,"empreinte":"{empreinte}","scenario":"brest","joueurs":3}}"#).into_bytes())
        }
        _ => None,
    }
}

/// L'asset `chemin`, au plus petit.
fn asset(chemin: &str) -> Option<Vec<u8>> {
    let (nom, extension) = chemin.rsplit('/').next()?.rsplit_once('.').unwrap_or((chemin, ""));
    Some(match (chemin, extension) {
        ("MANIFESTE", _) => "publication essai\nversion 0\naa  modeles/vehicules/griffon.p24v\n".into(),
        (crate::credits::CHEMIN, _) => "# Attributions\n".into(),
        (feux::CHEMIN, _) => grain::tests::fichier(8, feux::COUCHES_EXPLOSIONS),
        (matieres::CHEMIN, _) => matieres::tests::fichier(8, matieres::OPAQUES),
        (modeles_arbres::CHEMIN, _) => {
            let essences = [(0, "chene"), (1, "sapin"), (4, "noisetier")];
            modeles_arbres::tests::en_v3(&modeles_arbres::tests::fichier_noms(&essences), [2, 3])
        }
        (modeles_arbres::CHEMIN_TEXTURES, _) => grain::tests::fichier(4, 4),
        // Fichier groupé : un modèle de construction.
        (modeles_vehicules::CHEMIN_CONSTRUCTIONS_PROJET, _) => modeles_vehicules::tests::fichier("conteneur"),
        (_, "p24v") if nom == "leclerc" => modeles_vehicules::tests::blinde(nom),
        (_, "p24v") => modeles_vehicules::tests::fichier(nom),
        (_, "vat") => foule::tests::fichier(6),
        (_, "wav") => sons::tests::wav(4410),
        (_, "png") => png(),
        (_, "ttf" | "otf") => bevy::text::DEFAULT_FONT_DATA.to_vec(),
        _ => return None,
    })
}

/// Une icône unie de 8 pixels.
fn png() -> Vec<u8> {
    let taille = Extent3d { width: 8, height: 8, depth_or_array_layers: 1 };
    let (plat, format) = (TextureDimension::D2, TextureFormat::Rgba8UnormSrgb);
    let image = Image::new_fill(taille, plat, &[200, 180, 120, 255], format, RenderAssetUsages::default());
    let mut sortie = Cursor::new(Vec::new());
    let png = ImageFormat::Png.as_image_crate_format().unwrap();
    image.try_into_dynamic().unwrap().write_to(&mut sortie, png).unwrap();
    sortie.into_inner()
}
