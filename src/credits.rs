//! Crédits (F-05) : le projet, ses données, et les œuvres tierces lues dans
//! `ATTRIBUTIONS.md` de la publication d'assets (généré par beta1-assets depuis
//! son manifeste : un asset n'y entre pas sans son attribution). Logique pure,
//! testée en natif ; l'onglet « Crédits » du menu d'options les affiche.

/// Fichier des attributions dans la publication d'assets.
pub const CHEMIN: &str = "ATTRIBUTIONS.md";

/// Le projet et ses données, en tête des crédits (sans « œ », absent de la police VT323).
pub const PROJET: [&str; 4] = [
    "La Bataille de France : jeu libre, code sous AGPL-3.0-or-later, documentation sous CC-BY-SA-4.0 \
     (github.com/labatailledefrance). Moteur : Bevy.",
    "Données : BD TOPO et RGE ALTI (IGN), carreaux de population (INSEE), prévisions AROME et ARPEGE (Météo-France), \
     sous Licence Ouverte 2.0 ; terres de Natural Earth (domaine public).",
    "Marées : FES2022, financé par le CNES, produit par LEGOS, NOVELTIS et CLS, distribué par AVISO+.",
    "Modèles, textures, sons et polices d'autres auteurs (chacun garde sa licence) :",
];

/// Une œuvre tierce : titre, auteur, licence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Oeuvre {
    pub titre: String,
    pub auteur: String,
    pub licence: String,
}

/// Cellules d'une ligne de tableau Markdown, encore échappées (`\|` n'en sépare pas deux).
fn cellules(ligne: &str) -> Vec<&str> {
    let l = ligne.trim().trim_start_matches('|');
    let mut cellules = Vec::new();
    let (mut debut, mut echappe) = (0, false);
    for (i, c) in l.char_indices() {
        match c {
            _ if echappe => echappe = false,
            '\\' => echappe = true,
            '|' => {
                cellules.push(l[debut..i].trim());
                debut = i + 1;
            }
            _ => {}
        }
    }
    let reste = l[debut..].trim();
    if !reste.is_empty() {
        cellules.push(reste);
    }
    cellules
}

/// Texte sans les échappements Markdown (`\[` → `[`).
fn sans_echappement(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut echappe = false;
    for c in s.chars() {
        if c == '\\' && !echappe {
            echappe = true;
        } else {
            o.push(c);
            echappe = false;
        }
    }
    o
}

/// Texte d'une cellule : celui du lien `[texte](url)` s'il y en a un, sinon la cellule.
fn texte(cellule: &str) -> String {
    if let Some(dedans) = cellule.strip_prefix('[') {
        let mut echappe = false;
        for (i, c) in dedans.char_indices() {
            match c {
                _ if echappe => echappe = false,
                '\\' => echappe = true,
                ']' if dedans[i..].starts_with("](") => return sans_echappement(&dedans[..i]),
                _ => {}
            }
        }
    }
    sans_echappement(cellule)
}

/// Œuvres du tableau de `ATTRIBUTIONS.md` (Œuvre | Auteur | Licence | Modifications).
pub fn lire(md: &str) -> Vec<Oeuvre> {
    md.lines()
        .filter(|l| l.trim_start().starts_with("| ["))
        .filter_map(|l| {
            let c = cellules(l);
            (c.len() >= 3).then(|| Oeuvre { titre: texte(c[0]), auteur: texte(c[1]), licence: texte(c[2]) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MD: &str = "# Attributions\n\n\
        Œuvres tierces utilisées par La Bataille de France.\n\n\
        | Œuvre | Auteur | Licence | Modifications |\n|---|---|---|---|\n\
        | [Char Leclerc](https://sketchfab.com/a) | andertan | [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/) | 114 000 → 31 000 triangles |\n\
        | [T Wall Big Section \\[Low Poly\\]](https://sketchfab.com/b) | endbored | [CC-BY-4.0](https://x/) | repère du jeu |\n\
        | [CAESAR – French Army](https://sketchfab.com/c) | rran81 | autorisation de l'auteur (licence publique : Sketchfab Standard) | pièces \\| séparées |\n";

    #[test]
    fn oeuvres() {
        let o = lire(MD);
        assert_eq!(o.len(), 3);
        assert_eq!(
            o[0],
            Oeuvre { titre: "Char Leclerc".into(), auteur: "andertan".into(), licence: "CC-BY-4.0".into() }
        );
        assert_eq!(o[1].titre, "T Wall Big Section [Low Poly]");
        assert_eq!(o[2].licence, "autorisation de l'auteur (licence publique : Sketchfab Standard)");
    }

    #[test]
    fn cellules_echappees() {
        assert_eq!(cellules("| a \\| b | c |"), vec!["a \\| b", "c"]);
        assert_eq!(texte("[x \\] y](u)"), "x ] y");
        assert_eq!(texte("sans lien"), "sans lien");
        assert!(lire("").is_empty());
        assert!(lire("| [incomplet](u) |").is_empty());
    }
}
