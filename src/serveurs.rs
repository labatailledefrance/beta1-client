//! Serveurs personnalisés (F-04, 2026-12-12) : la liste du menu, à la manière de Minecraft,
//! gardée dans les préférences du joueur (`serveurs.json`). Une entrée illisible (adresse
//! refusée, nom vide) est ignorée à la lecture. Logique pure, testée en natif, et accès au
//! fichier.

use serde::{Deserialize, Serialize};

use crate::lancement::lire_adresse;

/// Fichier de la liste, dans le dossier des préférences.
pub const FICHIER: &str = "serveurs.json";
/// Serveurs au plus.
pub const MAX_SERVEURS: usize = 100;
/// Caractères au plus d'un nom.
pub const MAX_NOM: usize = 40;
/// Nom proposé pour un serveur ajouté.
pub const NOM_PAR_DEFAUT: &str = "Serveur de La Bataille de France";
/// Taille au plus du fichier lu (octets).
const MAX_FICHIER: u64 = 256 * 1024;

/// Un serveur de la liste.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Serveur {
    /// Nom choisi par le joueur.
    pub nom: String,
    /// Adresse : `hôte[:port]`, jointe en HTTPS ([`lire_adresse`]).
    pub adresse: String,
}

impl Serveur {
    /// Un serveur d'après une saisie : nom (vide : [`NOM_PAR_DEFAUT`]) et adresse.
    pub fn saisi(nom: &str, adresse: &str) -> Result<Serveur, &'static str> {
        Ok(Serveur { nom: nom_propre(nom), adresse: lire_adresse(adresse)? })
    }
}

/// Nom gardé : sans caractères de contrôle, sans blancs autour, borné ; vide, le nom par défaut.
fn nom_propre(nom: &str) -> String {
    let n: String = nom.chars().filter(|c| !c.is_control()).take(MAX_NOM).collect();
    let n = n.trim();
    if n.is_empty() { NOM_PAR_DEFAUT.to_owned() } else { n.to_owned() }
}

/// Liste lue d'un fichier ; les entrées illisibles sont ignorées.
pub fn lire(octets: &[u8]) -> Vec<Serveur> {
    let brut: Vec<Serveur> = serde_json::from_slice(octets).unwrap_or_default();
    brut.into_iter().filter_map(|s| Serveur::saisi(&s.nom, &s.adresse).ok()).take(MAX_SERVEURS).collect()
}

/// Fichier d'une liste.
pub fn ecrire(liste: &[Serveur]) -> Vec<u8> {
    serde_json::to_vec_pretty(&liste[..liste.len().min(MAX_SERVEURS)]).unwrap_or_default()
}

/// Liste des préférences (vide sans fichier).
pub fn charger() -> Vec<Serveur> {
    let Some(f) = crate::dossiers::configuration().map(|d| d.join(FICHIER)) else { return Vec::new() };
    match std::fs::metadata(&f) {
        Ok(m) if m.len() <= MAX_FICHIER => std::fs::read(&f).map(|o| lire(&o)).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Garde la liste dans les préférences (fichier temporaire, puis renommage).
pub fn garder(liste: &[Serveur]) -> std::io::Result<()> {
    let d = crate::dossiers::configuration().ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(&d)?;
    let tmp = d.join(format!("{FICHIER}.tmp"));
    std::fs::write(&tmp, ecrire(liste))?;
    std::fs::rename(tmp, d.join(FICHIER))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liste_relue_sans_les_entrees_refusees() {
        let liste = vec![
            Serveur::saisi("Club de Brest", "https://Bataille.Brest.exemple.fr/").unwrap(),
            Serveur::saisi("   ", "bataille.exemple.fr:8443").unwrap(),
        ];
        assert_eq!(liste[0].adresse, "bataille.brest.exemple.fr");
        assert_eq!(liste[1].nom, NOM_PAR_DEFAUT);
        assert_eq!(lire(&ecrire(&liste)), liste);
        // Une entrée en HTTP, ou d'adresse impossible, ajoutée à la main : ignorée.
        let brut =
            br#"[{"nom":"a","adresse":"http://x.fr"},{"nom":"b","adresse":"../etc"},{"nom":"c","adresse":"c.fr"}]"#;
        assert_eq!(lire(brut), [Serveur { nom: "c".into(), adresse: "c.fr".into() }]);
        assert!(lire(b"pas du json").is_empty());
        assert!(Serveur::saisi("x", "http://x.fr").is_err());
        let long = "n".repeat(100);
        assert_eq!(Serveur::saisi(&long, "x.fr").unwrap().nom.chars().count(), MAX_NOM);
    }
}
