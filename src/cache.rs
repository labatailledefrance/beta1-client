//! Cache persistant des fichiers immuables (C-04, H-06), dans l'OPFS du
//! navigateur (Origin Private File System : un système de fichiers privé à
//! l'origine, durable, que la page lit et écrit). Tout ce qui est sous
//! `/tiles/<id>/` et `/assets/<id>/` est immuable : l'identifiant de la
//! publication est dans l'URL, comme un artefact adressé par son digest. Une
//! région déjà visitée ne se retélécharge pas ; `/publications.json`, qui
//! change, n'est jamais gardé.
//!
//! Une entrée par fichier entier, par plage demandée telle quelle (index d'un
//! paquet), et surtout par tile ou tuile (« chemin, décalage, taille ») : les
//! plages regroupées varient d'une visite à l'autre, pas les tiles. Chaque
//! entrée porte les 8 premiers octets de son BLAKE3 : une entrée abîmée est
//! ignorée et retéléchargée.
//!
//! Logique pure (clés, noms, intégrité, ménage), testée en natif ; les accès
//! à l'OPFS sont dans `web`.

/// Dossier racine du cache dans l'OPFS.
pub const RACINE: &str = "cache";
/// Octets d'empreinte ajoutés à chaque entrée.
const EMPREINTE: usize = 8;

/// Une entrée : dossier de la publication (`tiles-<id>`, `assets-<id>`) et nom du fichier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entree {
    pub dossier: String,
    pub nom: String,
}

/// Dossier de la publication d'une URL immuable, et chemin relatif dans la
/// publication ; `None` pour tout le reste (pas en cache).
fn publication(url: &str) -> Option<(String, &str)> {
    for prefixe in ["tiles", "assets"] {
        if let Some(r) = url.strip_prefix('/').and_then(|r| r.strip_prefix(prefixe)).and_then(|r| r.strip_prefix('/')) {
            let (id, chemin) = r.split_once('/')?;
            let ok = !id.is_empty()
                && id.len() <= 64
                && id.bytes().all(|o| o.is_ascii_lowercase() || o.is_ascii_digit() || o == b'-')
                && !chemin.is_empty();
            return ok.then(|| (format!("{prefixe}-{id}"), chemin));
        }
    }
    None
}

fn entree(url: &str, suffixe: &str) -> Option<Entree> {
    let (dossier, chemin) = publication(url)?;
    let h = blake3::hash(format!("{chemin}#{suffixe}").as_bytes());
    Some(Entree { dossier, nom: h.to_hex()[..32].to_owned() })
}

/// Entrée d'un fichier entier.
pub fn fichier(url: &str) -> Option<Entree> {
    entree(url, "")
}

/// Entrée des octets `[debut, fin[` d'un fichier (une tile, une tuile, l'index d'un paquet).
pub fn morceau(url: &str, debut: u64, fin: u64) -> Option<Entree> {
    entree(url, &format!("{debut}-{fin}"))
}

/// Contenu écrit : les octets, puis leur empreinte.
pub fn emballer(octets: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(octets.len() + EMPREINTE);
    v.extend_from_slice(octets);
    v.extend_from_slice(&blake3::hash(octets).as_bytes()[..EMPREINTE]);
    v
}

/// Octets d'une entrée lue, si son empreinte est bonne.
pub fn deballer(mut v: Vec<u8>) -> Option<Vec<u8>> {
    let n = v.len().checked_sub(EMPREINTE)?;
    (blake3::hash(&v[..n]).as_bytes()[..EMPREINTE] == v[n..]).then(|| {
        v.truncate(n);
        v
    })
}

/// Dossiers à garder : ceux des publications courantes.
pub fn a_garder(tiles: &str, assets: &str) -> [String; 2] {
    [format!("tiles-{tiles}"), format!("assets-{assets}")]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cles() {
        let f = fichier("/tiles/1e15135fe34a7d18/index.bin").unwrap();
        assert_eq!(f.dossier, "tiles-1e15135fe34a7d18");
        assert_eq!(f.nom.len(), 32);
        let m = morceau("/tiles/1e15135fe34a7d18/carte/n3/1_2.p07", 10, 20).unwrap();
        assert_ne!(m.nom, morceau("/tiles/1e15135fe34a7d18/carte/n3/1_2.p07", 10, 21).unwrap().nom);
        assert_ne!(m.nom, fichier("/tiles/1e15135fe34a7d18/carte/n3/1_2.p07").unwrap().nom);
        assert_eq!(fichier("/assets/e6191330/polices/a.ttf").unwrap().dossier, "assets-e6191330");
        // Ni ce qui change, ni ce qui sort des publications.
        for u in [
            "/publications.json",
            "/tiles/",
            "/tiles/abc/",
            "/tiles/ABC/x",
            "/ws",
            "https://ailleurs/tiles/a/b",
            "/tiles/../x",
        ] {
            assert_eq!(fichier(u), None, "{u}");
        }
        assert_eq!(a_garder("1e15", "e619"), ["tiles-1e15", "assets-e619"]);
    }

    #[test]
    fn integrite() {
        let e = emballer(b"tile");
        assert_eq!(e.len(), 4 + 8);
        assert_eq!(deballer(e.clone()).as_deref(), Some(&b"tile"[..]));
        let mut abime = e.clone();
        abime[1] ^= 1;
        assert_eq!(deballer(abime), None);
        assert_eq!(deballer(e[..e.len() - 1].to_vec()), None);
        assert_eq!(deballer(Vec::new()), None);
        assert_eq!(deballer(emballer(b"")).as_deref(), Some(&b""[..]));
    }
}
