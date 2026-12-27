//! Relief de 1 m (B-01), en logique pure. Le sol est maillé au pas de 4 m ([`crate::relief`]) ; ce que le relief de 1 m
//! de la tile y ajoute (talus, terrasses, fossés, murets) devient une carte de pentes que le shader du sol ajoute à sa
//! normale, comme une gravure : la lumière le montre, sans un sommet de plus, et ce qui est posé au sol n'en bouge pas.
//!
//! La source est lisse en plaine : la tile n'a alors rien à y gagner, et pas de carte.

use beta1_common::tile::relief::{NONE, Nodes, decode_two};
use beta1_common::tile::{self, SectionId};

use crate::grain;
use crate::relief::PAS;

/// Côté de la carte : un texel par mètre.
pub const COTE: usize = 1000;
/// Pente (m par m) d'un texel plein.
pub const PENTE_MAX: f32 = 1.5;
/// Écart (cm) au sol dessiné en deçà duquel rien n'est montré : le pas des altitudes de la chaîne, dont l'arrondi
/// dessinerait des courbes de niveau dans les champs.
const SEUIL: f32 = 10.0;
/// Une tile dont moins d'un nœud sur tant s'écarte du sol dessiné n'a pas de carte.
const UTILE: usize = 1000;

/// Carte de pentes : octets signés (vers l'est, vers le nord) de tous ses niveaux, ligne 0 au sud, et leur nombre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pentes {
    /// Octets, la pleine taille d'abord.
    pub octets: Vec<u8>,
    /// Niveaux réduits compris.
    pub niveaux: u32,
}

/// Pentes que le relief de 1 m d'une tile encodée ajoute au sol ; `None` s'il n'y ajoute rien, ou s'il manque.
pub fn lire(octets: &[u8]) -> Option<Pentes> {
    let t = tile::decode(octets, true).ok()?;
    let section = |s| t.section(s).ok().flatten();
    pentes(&decode_two(&section(SectionId::Relief)?, &section(SectionId::Relief1m)?).ok()?)
}

/// Écart (cm) du nœud (i, j) de 1 m au sol dessiné, sur le triangle du maillage fin ([`crate::relief::Sol`]) ; `None`
/// au bord de la mer, sans relief.
fn ecart(g: &Nodes, i: usize, j: usize) -> Option<f32> {
    let pas = PAS as usize;
    let z = |i, j| Some(g.get(i, j)).filter(|v| *v != NONE).map(|v| v as f32);
    let coin = |k: usize| (k / pas).min(COTE / pas - 1) * pas;
    let (a, b) = (coin(i), coin(j));
    let (x, y) = ((i - a) as f32 / PAS, (j - b) as f32 / PAS);
    let (so, ne) = (z(a, b)?, z(a + pas, b + pas)?);
    let sol = if x >= y {
        let se = z(a + pas, b)?;
        so + x * (se - so) + y * (ne - se)
    } else {
        let no = z(a, b + pas)?;
        so + y * (no - so) + x * (ne - no)
    };
    Some(z(i, j)? - sol)
}

/// Pentes des écarts du relief de 1 m au sol dessiné.
fn pentes(g: &Nodes) -> Option<Pentes> {
    let n = g.side;
    if g.step != 1 || n != COTE + 1 {
        return None;
    }
    // Un écart commence à compter au-delà du seuil, sans marche.
    let net = |e: f32| e.signum() * (e.abs() - SEUIL).max(0.0);
    let ecarts: Vec<f32> = (0..n * n).map(|k| net(ecart(g, k % n, k / n).unwrap_or(0.0))).collect();
    if ecarts.iter().filter(|e| **e != 0.0).count() * UTILE < ecarts.len() {
        return None;
    }
    // Deux différences d'écarts (cm) par mètre.
    let pente = |a: f32| (a / 200.0 / PENTE_MAX * 127.0).round().clamp(-127.0, 127.0) as i8;
    let texel = |k: usize| {
        let k = k / COTE * n + k % COTE;
        let [so, se, no, ne] = [k, k + 1, k + n, k + n + 1].map(|k| ecarts[k]);
        [pente(se + ne - so - no), pente(no + ne - so - se)]
    };
    let moyenne = |t: [[i8; 2]; 4]| [0, 1].map(|c| (t.iter().map(|v| i32::from(v[c])).sum::<i32>() / 4) as i8);
    let (texels, niveaux) = grain::reduire((0..COTE * COTE).map(texel).collect(), COTE, moyenne);
    Some(Pentes { octets: texels.into_iter().flatten().map(|v| v as u8).collect(), niveaux })
}

#[cfg(test)]
mod tests {
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    use super::*;

    /// Une grille de 1 m, à l'altitude `z` (cm).
    fn grille(z: impl Fn(usize, usize) -> i32) -> Nodes {
        let mut g = Nodes::new(1);
        let n = g.side;
        for (k, v) in g.cm.iter_mut().enumerate() {
            *v = z(k % n, k / n);
        }
        g
    }

    /// Pente (m par m) du texel (i, j), vers l'est et vers le nord.
    fn texel(p: &Pentes, i: usize, j: usize) -> [f32; 2] {
        [0, 1].map(|c| f32::from(p.octets[2 * (j * COTE + i) + c] as i8) / 127.0 * PENTE_MAX)
    }

    #[test]
    fn une_plaine_n_a_pas_de_carte() {
        // Deux centimètres par mètre, arrondis au pas de la chaîne : l'escalier des arrondis ne se montre pas.
        assert_eq!(pentes(&grille(|i, _| (i as i32 * 2 + 5) / 10 * 10)), None);
        assert_eq!(pentes(&grille(|_, _| NONE)), None, "pleine mer");
        assert_eq!(pentes(&Nodes::new(2)), None);
    }

    #[test]
    fn un_fosse_se_creuse_sans_toucher_au_reste() {
        // Un mètre de profondeur, deux nœuds de large, entre deux nœuds du sol dessiné.
        let fosse = |i: usize| (401..=402).contains(&i);
        let p = pentes(&grille(|i, _| if fosse(i) { 900 } else { 1000 })).unwrap();
        for (i, attendue) in [(399, 0.0), (400, -0.9), (401, 0.0), (402, 0.9), (403, 0.0)] {
            let [est, nord] = texel(&p, i, 300);
            assert!((est - attendue).abs() < 0.01 && nord == 0.0, "{i} : {est} au lieu de {attendue}");
        }
        // Les niveaux réduits suivent : au premier, les deux talus se compensent à moitié.
        let cotes = [1000, 500, 250, 125, 62, 31, 15, 7, 3, 1];
        assert_eq!(p.niveaux as usize, cotes.len());
        assert_eq!(p.octets.len(), cotes.iter().map(|c| 2 * c * c).sum::<usize>());
    }

    #[test]
    fn un_talus_au_bord_de_la_mer_ne_deborde_pas() {
        // La mer, sans relief, commence au pied d'un talus.
        let p = pentes(&grille(|i, j| match i {
            0..500 => NONE,
            _ if j % 4 == 2 => 1100,
            _ => 1000,
        }))
        .unwrap();
        assert_eq!(texel(&p, 300, 300), [0.0, 0.0]);
        let [est, nord] = texel(&p, 700, 301);
        assert!(est == 0.0 && (nord - 0.9).abs() < 0.01, "{nord}");
    }

    /// Un shader refusé ne se verrait qu'à l'écran : plus de sol, sans erreur du jeu.
    #[test]
    fn la_gravure_est_un_shader_valide() {
        let shader = include_str!("shaders/sol.wesl");
        let i = shader.find("fn graver(").unwrap();
        let graver = &shader[i..i + shader[i..].find("\n}\n").unwrap() + 2];
        let source = format!(
            "@group(0) @binding(108) var<uniform> fin: vec4<f32>;\n\
             @group(0) @binding(109) var pentes: texture_2d<f32>;\n\
             @group(0) @binding(110) var echantillon_pentes: sampler;\n{graver}\
             @fragment fn fragment(@location(0) n: vec3<f32>, @location(1) p: vec2<f32>) -> @location(0) vec4<f32> {{\n\
             return vec4(graver(n, p, 10.0, 1.0), 1.0);\n}}\n"
        );
        let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let mut v = Validator::new(ValidationFlags::all(), Capabilities::empty());
        if let Err(e) = v.validate(&module) {
            panic!("{}", e.emit_to_string(&source));
        }
    }
}
