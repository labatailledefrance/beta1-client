//! Saisons des arbres (A-11, B-04) : où en est le feuillage d'un arbre à feuilles caduques un jour de l'année.
//! Logique pure, testée en natif.
//!
//! Le feuillage prend sa couleur d'automne, tombe, puis repousse, aux dates que donnent les données du jeu
//! ([`beta1_common::affichage::saisons`]) ; un arbre sans saison garde ses feuilles. Les dates sont les mêmes partout :
//! chaque arbre a son avance ou son retard ([`RETARD`]), que le shader tire de lui. Affichage seul : le serveur n'en
//! fait rien, un arbre nu cache et brûle comme avant.
//!
//! `arbres_plat.wesl` colore et fait tomber les feuilles une à une, d'après la couche d'hiver de leur texture
//! ([`crate::modeles_arbres::Modeles::caducs`]) : sans elle, une essence reste en feuilles.

use beta1_common::affichage::saisons::{ETE, Saison};

use crate::relief::lineaire;

/// Écart entre l'arbre le plus en avance et le plus en retard, en part de la durée d'une étape (`arbres_plat.wesl`).
pub const RETARD: f32 = 0.5;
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

/// Feuillage de l'arbre `arbre` au jour `jour` de l'année (0 : 1er janvier, fraction comprise), selon ces `saisons` ;
/// aucun : il garde ses feuilles, ou n'est pas connu.
pub fn feuillage(saisons: &[Saison], arbre: &str, jour: f32) -> Option<Feuillage> {
    let s = saisons.iter().find(|s| s.arbre == arbre)?;
    let part = |debut: u16, fin: u16| {
        let (debut, fin) = (f32::from(debut), f32::from(fin));
        ((jour - debut) / (fin - debut)).clamp(BORNES.0, BORNES.1)
    };
    let (prises, tombees) = if jour < f32::from(ETE) {
        // La repousse est la chute à rebours, en feuilles vertes.
        (BORNES.0, 1.0 - part(s.bourgeons, s.feuilles))
    } else {
        (part(s.couleur, s.chute), part(s.chute, s.nu))
    };
    Some(Feuillage { teinte: s.teinte.map(lineaire), prises, tombees })
}

#[cfg(test)]
pub(crate) mod tests {
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    use super::*;

    /// Le chêne du mod `base`.
    pub(crate) fn chene() -> Saison {
        Saison {
            arbre: "chene".into(),
            couleur: jour(10, 10) as u16,
            chute: jour(11, 5) as u16,
            nu: jour(12, 10) as u16,
            bourgeons: jour(4, 15) as u16,
            feuilles: jour(5, 10) as u16,
            teinte: [149, 101, 48],
        }
    }

    /// Rang dans l'année (0 : 1er janvier) du jour `j` du mois `m`, année ordinaire.
    fn jour(m: usize, j: u16) -> f32 {
        const AVANT: [u16; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
        f32::from(AVANT[m - 1] + j - 1)
    }

    #[test]
    fn une_annee_de_chene() {
        assert_eq!(jour(8, 1), f32::from(ETE));
        let f = |m, j| feuillage(&[chene()], "chene", jour(m, j)).unwrap();
        // L'été, toutes ses feuilles sont là et vertes, même sur l'arbre le plus en avance.
        for (m, j) in [(6, 1), (7, 31), (8, 1), (9, 15)] {
            let e = f(m, j);
            assert!(e.prises <= -RETARD / 2.0 && e.tombees <= -RETARD / 2.0, "{j}/{m} : {e:?}");
        }
        let octobre = f(10, 25);
        assert!(octobre.prises > 0.4 && octobre.prises < 0.8 && octobre.tombees < 0.0, "{octobre:?}");
        assert!((octobre.teinte[0] - 0.3).abs() < 0.01, "couleur linéaire : {octobre:?}");
        let novembre = f(11, 22);
        assert!(novembre.prises > 1.0 && novembre.tombees > 0.3 && novembre.tombees < 0.7, "{novembre:?}");
        let avril = f(4, 28);
        assert!(avril.prises < 0.0 && avril.tombees > 0.3 && avril.tombees < 0.7, "repousse verte : {avril:?}");
        // Nu l'hiver, le plus en retard compris : le passage d'une année à l'autre ne se voit pas.
        for j in [jour(12, 20), jour(12, 31) + 0.99, 0.0, jour(2, 1), jour(3, 1)] {
            let f = feuillage(&[chene()], "chene", j).unwrap();
            assert!(f.tombees >= 1.0 + RETARD / 2.0, "jour {j} : {f:?}");
        }
    }

    #[test]
    fn les_autres_gardent_leurs_feuilles() {
        for e in ["sapin", "chene_brule", ""] {
            assert_eq!(feuillage(&[chene()], e, 0.0), None, "{e}");
        }
        assert_eq!(feuillage(&[], "chene", 0.0), None);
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
