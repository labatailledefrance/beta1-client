//! Saisons des arbres (A-11, B-04) : où en est le feuillage d'une essence à feuilles caduques un jour de l'année.
//! Logique pure, testée en natif.
//!
//! Le feuillage prend sa couleur d'automne, tombe, puis repousse ; les autres essences gardent le leur. Les dates sont
//! celles d'un arbre moyen de la moitié nord de la France (indicatives, à vérifier), les mêmes partout : chaque arbre
//! a son avance ou son retard ([`RETARD`]), que le shader tire de lui. Affichage seul : le serveur n'en sait rien, un
//! arbre nu cache et brûle comme avant.
//!
//! `arbres_plat.wesl` colore et fait tomber les feuilles une à une, d'après la couche d'hiver de leur texture
//! ([`crate::modeles_arbres::Modeles::caducs`]) : sans elle, une essence reste en feuilles.

/// Écart entre l'arbre le plus en avance et le plus en retard, en part de la durée d'une étape (`arbres_plat.wesl`).
pub const RETARD: f32 = 0.5;
/// Jour de l'année où l'on passe de la repousse à l'automne suivant : le 1er août, tous sont en feuilles.
const ETE: f32 = jour(8, 1);
/// Au-delà, une part ne change plus rien : bornée, pour la précision du shader.
const BORNES: (f32, f32) = (-2.0, 3.0);

/// Feuillage d'une essence un jour donné.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Feuillage {
    /// Sa couleur d'automne (linéaire, luminance d'une feuille moyenne).
    pub teinte: [f32; 3],
    /// Part des feuilles qui l'ont prise : sous 0, aucune, même sur un arbre en avance ; au-delà de 1, toutes.
    pub prises: f32,
    /// Part des feuilles tombées, de même.
    pub tombees: f32,
}

/// Année d'une essence : premières feuilles colorées, début et fin de leur chute, débourrement, fin de la repousse.
struct Annee {
    essence: &'static str,
    couleur: f32,
    chute: f32,
    nu: f32,
    bourgeons: f32,
    feuilles: f32,
    teinte: [f32; 3],
}

/// Rang dans l'année (0 : 1er janvier) du jour `j` du mois `m`, année ordinaire.
const fn jour(m: usize, j: u16) -> f32 {
    const AVANT: [u16; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    (AVANT[m - 1] + j - 1) as f32
}

/// L'année d'une essence : dates (mois, jour) des cinq étapes, couleur d'automne.
const fn annee(essence: &'static str, d: [(usize, u16); 5], teinte: [f32; 3]) -> Annee {
    Annee {
        essence,
        couleur: jour(d[0].0, d[0].1),
        chute: jour(d[1].0, d[1].1),
        nu: jour(d[2].0, d[2].1),
        bourgeons: jour(d[3].0, d[3].1),
        feuilles: jour(d[4].0, d[4].1),
        teinte,
    }
}

/// Essences à feuilles caduques, nommées comme leurs modèles (`blender/arbres.py` de beta1-assets).
const ANNEES: [Annee; 11] = [
    annee("chene", [(10, 10), (11, 5), (12, 10), (4, 15), (5, 10)], [0.30, 0.13, 0.03]),
    annee("hetre", [(10, 5), (10, 28), (11, 30), (4, 10), (5, 1)], [0.42, 0.15, 0.025]),
    annee("frene", [(10, 1), (10, 15), (11, 10), (4, 20), (5, 15)], [0.45, 0.36, 0.06]),
    annee("chataignier", [(10, 1), (10, 25), (11, 25), (4, 20), (5, 15)], [0.42, 0.24, 0.03]),
    annee("platane", [(10, 5), (11, 1), (12, 5), (4, 10), (5, 5)], [0.38, 0.23, 0.04]),
    annee("bouleau", [(9, 25), (10, 20), (11, 20), (3, 25), (4, 20)], [0.62, 0.42, 0.03]),
    annee("tilleul", [(9, 25), (10, 15), (11, 15), (4, 5), (4, 28)], [0.50, 0.38, 0.04]),
    annee("peuplier", [(9, 25), (10, 20), (11, 20), (4, 5), (5, 1)], [0.60, 0.42, 0.03]),
    annee("pommier", [(10, 10), (11, 5), (12, 5), (4, 10), (5, 5)], [0.36, 0.24, 0.04]),
    annee("poirier", [(10, 10), (11, 1), (12, 1), (3, 25), (4, 25)], [0.45, 0.17, 0.04]),
    annee("noisetier", [(10, 5), (11, 1), (12, 1), (3, 5), (4, 5)], [0.42, 0.32, 0.05]),
];

/// Feuillage de l'essence `essence` au jour `jour` de l'année (0 : 1er janvier, fraction comprise) ; aucun : elle
/// garde ses feuilles, ou n'est pas connue.
pub fn feuillage(essence: &str, jour: f32) -> Option<Feuillage> {
    let a = ANNEES.iter().find(|a| a.essence == essence)?;
    let part = |debut: f32, fin: f32| ((jour - debut) / (fin - debut)).clamp(BORNES.0, BORNES.1);
    let (prises, tombees) = if jour < ETE {
        // La repousse est la chute à rebours, en feuilles vertes.
        (BORNES.0, 1.0 - part(a.bourgeons, a.feuilles))
    } else {
        (part(a.couleur, a.chute), part(a.chute, a.nu))
    };
    Some(Feuillage { teinte: a.teinte, prises, tombees })
}

#[cfg(test)]
mod tests {
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    use super::*;

    #[test]
    fn une_annee_de_chene() {
        let f = |m, j| feuillage("chene", jour(m, j)).unwrap();
        // L'été, toutes ses feuilles sont là et vertes, même sur l'arbre le plus en avance.
        for (m, j) in [(6, 1), (7, 31), (8, 1), (9, 15)] {
            let e = f(m, j);
            assert!(e.prises <= -RETARD / 2.0 && e.tombees <= -RETARD / 2.0, "{j}/{m} : {e:?}");
        }
        let octobre = f(10, 25);
        assert!(octobre.prises > 0.4 && octobre.prises < 0.8 && octobre.tombees < 0.0, "{octobre:?}");
        let novembre = f(11, 22);
        assert!(novembre.prises > 1.0 && novembre.tombees > 0.3 && novembre.tombees < 0.7, "{novembre:?}");
        let avril = f(4, 28);
        assert!(avril.prises < 0.0 && avril.tombees > 0.3 && avril.tombees < 0.7, "repousse verte : {avril:?}");
    }

    #[test]
    fn nus_l_hiver_sans_saut_au_nouvel_an() {
        for a in &ANNEES {
            // Nus du 20 décembre au 1er mars, le plus en retard compris : le passage d'une année à l'autre ne se voit pas.
            for j in [jour(12, 20), jour(12, 31) + 0.99, 0.0, jour(2, 1), jour(3, 1)] {
                let f = feuillage(a.essence, j).unwrap();
                assert!(
                    f.tombees >= 1.0 + RETARD / 2.0 || (a.essence == "noisetier" && f.tombees >= 1.0),
                    "{} : {f:?}",
                    a.essence
                );
            }
            assert!(
                a.couleur < a.chute && a.chute < a.nu && a.bourgeons < a.feuilles && a.feuilles < ETE,
                "{}",
                a.essence
            );
        }
    }

    #[test]
    fn les_autres_gardent_leurs_feuilles() {
        for e in ["sapin", "pin_maritime", "olivier", "cocotier", "chene_brule", ""] {
            assert_eq!(feuillage(e, 0.0), None, "{e}");
        }
    }

    /// Ce que les deux shaders des arbres ont en commun : la saison, et le feuillage qu'elle donne.
    fn commun(shader: &str) -> &str {
        let i = shader.find("struct Saison {").unwrap();
        let j = i + shader[i..].find("fn feuillage(").unwrap();
        &shader[i..j + shader[j..].find("\n}\n").unwrap() + 2]
    }

    /// L'ombre d'un arbre est celle des feuilles qui lui restent, et le shader compte comme ce module.
    #[test]
    fn les_shaders_ont_les_memes_saisons() {
        let plat = commun(include_str!("shaders/arbres_plat.wesl"));
        assert_eq!(plat, commun(include_str!("shaders/arbres_prepasse.wesl")));
        assert!(plat.contains(&format!("const RETARD: f32 = {RETARD};")));
        assert!(plat.contains(&format!("array<Saison, {}>", crate::modeles_arbres::COUCHES_MAX)));
    }

    /// Un shader refusé ne se verrait qu'à l'écran : plus d'arbres, sans erreur du jeu.
    #[test]
    fn le_feuillage_est_un_shader_valide() {
        let commun = commun(include_str!("shaders/arbres_plat.wesl")).replace("constants::MATERIAL_BIND_GROUP", "0");
        let source = format!(
            "@group(0) @binding(101) var textures: texture_2d_array<f32>;\n\
             @group(0) @binding(102) var echantillon: sampler;\n{commun}\
             @fragment fn fragment(@location(0) uv: vec2<f32>, @location(1) c: vec2<f32>) -> @location(0) vec4<f32> {{\n\
             return feuillage(uv, c.x, c.y);\n}}\n"
        );
        let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let mut v = Validator::new(ValidationFlags::all(), Capabilities::empty());
        if let Err(e) = v.validate(&module) {
            panic!("{}", e.emit_to_string(&source));
        }
    }
}
