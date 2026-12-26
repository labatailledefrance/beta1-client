//! Fichiers des modèles de constructions, de ce qu'on pose dans les dépôts ([`super::piles`]) et des épaves des
//! routes ([`crate::epaves`]), dont on fait des barricades. Ceux du jeu sont groupés ; ceux des mods, et ceux qui
//! prennent la place d'un modèle du jeu, ont chacun le leur (F-03). Logique pure, testée en natif.

use std::collections::BTreeMap;

use beta1_common::asset::{Place, modele_du_chemin};

use crate::modeles_vehicules::{self, Modele};

/// Fichiers groupés, le premier prioritaire sur un même nom : tiers, puis du projet (une construction sans modèle est
/// un pavé) ; puis la cargaison, et les épaves.
const GROUPES: [&str; 4] = [
    modeles_vehicules::CHEMIN_CONSTRUCTIONS,
    modeles_vehicules::CHEMIN_CONSTRUCTIONS_PROJET,
    modeles_vehicules::CHEMIN_OBJETS_PROJET,
    modeles_vehicules::CHEMIN_EPAVES_PROJET,
];

/// Distances de la caméra (m) où un modèle prend son niveau lointain, puis disparaît.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Distances {
    pub(super) loin: f32,
    pub(super) fin: f32,
}

/// Où une épave cesse de se voir (m) : elle ne fait plus qu'un point.
pub(crate) const FIN_EPAVES: f32 = 1500.0;

/// Une construction se voit de partout ; une caisse ou une palette, de près ; une épave, entre les deux.
pub(super) const D_CONSTRUCTION: Distances = Distances { loin: 150.0, fin: f32::INFINITY };
const D_OBJET: Distances = Distances { loin: 40.0, fin: 1200.0 };
const D_EPAVE: Distances = Distances { loin: 60.0, fin: FIN_EPAVES };

/// Ce que l'on demande à la publication : les fichiers groupés, puis ceux d'un seul modèle.
pub(super) fn a_demander(seuls: &[String]) -> Vec<String> {
    GROUPES.map(str::to_owned).into_iter().chain(seuls.iter().cloned()).collect()
}

/// Distances des modèles d'un fichier groupé.
fn distances(fichier: &str) -> Distances {
    match fichier {
        modeles_vehicules::CHEMIN_OBJETS_PROJET => D_OBJET,
        modeles_vehicules::CHEMIN_EPAVES_PROJET => D_EPAVE,
        _ => D_CONSTRUCTION,
    }
}

/// Distances d'un modèle nouveau, d'après son nom : un tas ou une palette est un objet.
fn distances_du_nom(nom: &str) -> Distances {
    let nom = nom.split_once(':').map_or(nom, |(_, nom)| nom);
    if nom.starts_with("tas-") || nom.starts_with("palette-") { D_OBJET } else { D_CONSTRUCTION }
}

/// Tous les modèles, par nom, avec leurs distances. Un fichier à lui l'emporte sur un groupe, dont il garde les
/// distances ; il porte le nom de sa place, pas celui qu'il a dans le mod.
pub(super) fn rassembler(
    lus: impl IntoIterator<Item = (String, Vec<Modele>)>,
) -> BTreeMap<String, (Modele, Distances)> {
    let mut tous = BTreeMap::new();
    for (fichier, modeles) in lus {
        match modele_du_chemin(&fichier, Place::Construction) {
            Some(nom) => {
                let Some(m) = modeles.into_iter().next() else { continue };
                let d = tous.get(&nom).map_or_else(|| distances_du_nom(&nom), |(_, d)| *d);
                tous.insert(nom.clone(), (Modele { nom, ..m }, d));
            }
            None => {
                for m in modeles {
                    tous.entry(m.nom.clone()).or_insert((m, distances(&fichier)));
                }
            }
        }
    }
    tous
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeles_vehicules::Genre;

    fn modele(nom: &str, genre: Genre) -> Modele {
        Modele { nom: nom.into(), genre, materiaux: Vec::new(), pieces: Vec::new() }
    }

    #[test]
    fn un_mod_ajoute_et_remplace() {
        let seuls = ["modeles/constructions/tas-obus.p24v", "modeles/constructions/m/bunker.p24v"].map(str::to_owned);
        let demandes = a_demander(&seuls);
        assert_eq!(demandes[..4], GROUPES);
        assert_eq!(demandes[4..], seuls);
        let lus = [
            (GROUPES[0], vec![modele("hesco", Genre::Construction)]),
            (GROUPES[1], vec![modele("hesco", Genre::Terrestre), modele("mirador", Genre::Construction)]),
            (GROUPES[2], vec![modele("tas-obus", Genre::Construction)]),
            (&seuls[0], vec![modele("m:mes-obus", Genre::Terrestre)]),
            (&seuls[1], vec![modele("m:bunker", Genre::Construction)]),
            ("modeles/constructions/m/tas-sable.p24v", vec![modele("m:tas-sable", Genre::Construction)]),
            ("modeles/constructions/absent.p24v", Vec::new()),
        ];
        let tous = rassembler(lus.map(|(f, m)| (f.to_owned(), m)));
        let noms: Vec<&str> = tous.keys().map(String::as_str).collect();
        assert_eq!(noms, ["hesco", "m:bunker", "m:tas-sable", "mirador", "tas-obus"]);
        assert_eq!(tous["hesco"].0.genre, Genre::Construction, "le premier fichier l'emporte");
        let (m, d) = &tous["tas-obus"];
        assert_eq!((m.nom.as_str(), m.genre, *d), ("tas-obus", Genre::Terrestre, D_OBJET), "remplacé, vu d'aussi loin");
        assert_eq!((tous["m:bunker"].1, tous["m:tas-sable"].1), (D_CONSTRUCTION, D_OBJET));
    }

    /// Un seul niveau de détail se voit à la fois, et toujours un jusqu'à la distance de fin.
    #[test]
    fn un_niveau_a_chaque_distance() {
        for x in GROUPES.map(distances) {
            for d in [0.0, 20.0, x.loin - 0.1, x.loin, x.loin + 0.1, 1100.0, 2500.0] {
                let vus: Vec<usize> =
                    (0..2).filter(|&n| super::super::portee(n, true, x).is_visible_at_all(d)).collect();
                let attendu = if d < x.fin { vec![usize::from(d >= x.loin)] } else { vec![] };
                assert_eq!(vus, attendu, "{d} m");
                let seul = super::super::portee(0, false, x).is_visible_at_all(d);
                assert_eq!(seul, d < x.fin, "{d} m, sans niveau lointain");
            }
        }
    }
}
