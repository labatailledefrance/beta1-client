//! Matières des murs, des toits, du sol et des chaussées (B-02, C-09, E-01), en logique pure : lecture de
//! `modeles/surfaces.p24s` (publication d'assets, dépôt beta1-assets), déjà compressé pour la carte graphique.
//!
//! Format (petit-boutien) : `"P24S"`, u32 côté, u32 couches opaques, u32 couches ajourées, puis quatre tableaux, couche
//! par couche, chacune avec ses mipmaps du côté à 1 px : couleurs opaques (BC1, sRGB), reliefs (BC5 : x et y de la
//! normale), surfaces (BC5 : rugosité, part du ciel que voit le point), couleurs ajourées (BC3, sRGB). Une couleur vaut
//! environ 0,4 × (texel ÷ moyenne de la couche) : la teinte reste au style, à la classe du sol ou à la route.
//!
//! Tous les matériaux qui s'en servent les lisent par les mêmes images ([`couleurs`], [`reliefs`], [`surfaces`]) : ils
//! attendent, sans être dessinés, qu'elles soient posées.

use bevy::asset::uuid_handle;
use bevy::prelude::{Handle, Image};

/// Chemin du fichier dans la publication d'assets.
pub const CHEMIN: &str = "modeles/surfaces.p24s";
/// Couches opaques attendues : murs et toits ([`crate::batiments::matiere::Mat`]), puis [`sols`].
pub const OPAQUES: u32 = 40;
/// Couches ajourées attendues : ferronneries, feuillages, inscriptions.
pub const AJOURS: u32 = 11;
/// Côté maximal accepté (px) : borne contre un fichier hostile.
const COTE_MAX: u32 = 2048;

/// Taille réelle (m) d'une répétition de chaque couche opaque ; `matieres.wesl` a la même table. Celle d'un sol divise
/// 1 000 m, le côté d'une tile : ses motifs se raccordent d'une tile à l'autre.
pub const ECHELLES: [f32; OPAQUES as usize] = [
    2.4, 2.4, 2.4, 2.4, 1.4, 3.6, 3.6, 2.4, 2.7, 1.6, 1.8, 1.8, 2.5, 2.6, 3.5, 3.0, 1.14, 1.8, 2.0, 2.0, 2.5, 2.0, 2.6,
    0.5, 1.0, 2.0, 1.0, 1.5, 3.0, 1.0, 2.5, 2.5, 2.5, 4.0, 4.0, 5.0, 2.5, 2.5, 4.0, 2.5,
];

/// Couches du sol et des chaussées.
pub mod sols {
    /// Prairie.
    pub const HERBE: u8 = 30;
    /// Terre battue.
    pub const TERRE: u8 = 31;
    /// Feuilles mortes et mousse d'un sous-bois.
    pub const SOUS_BOIS: u8 = 32;
    /// Herbe jaunie, bruyère et ajonc ras.
    pub const LANDE: u8 = 33;
    /// Sable ridé.
    pub const SABLE: u8 = 34;
    /// Roche.
    pub const ROCHE: u8 = 35;
    /// Ballast.
    pub const BALLAST: u8 = 36;
    /// Enrobé.
    pub const ENROBE: u8 = 37;
}

const COULEURS: Handle<Image> = uuid_handle!("0d5b3c0e-7a1f-4b6c-9f52-3f6a1c7e9b10");
const RELIEFS: Handle<Image> = uuid_handle!("0d5b3c0e-7a1f-4b6c-9f52-3f6a1c7e9b11");
const SURFACES: Handle<Image> = uuid_handle!("0d5b3c0e-7a1f-4b6c-9f52-3f6a1c7e9b12");

/// Couleurs des matières opaques, une couche par matière.
pub fn couleurs() -> Handle<Image> {
    COULEURS
}

/// Reliefs des matières opaques.
pub fn reliefs() -> Handle<Image> {
    RELIEFS
}

/// Rugosités et creux des matières opaques.
pub fn surfaces() -> Handle<Image> {
    SURFACES
}

/// Fichier décodé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matieres {
    /// Côté (px), puissance de deux.
    pub cote: u32,
    /// Couleurs des matières opaques, en BC1.
    pub couleurs: Vec<u8>,
    /// Reliefs des matières opaques, en BC5.
    pub reliefs: Vec<u8>,
    /// Rugosités et creux des matières opaques, en BC5.
    pub surfaces: Vec<u8>,
    /// Couleurs des matières ajourées, en BC3.
    pub ajours: Vec<u8>,
}

/// Octets d'une couche et de ses mipmaps, en blocs de 4 × 4 px de `bloc` octets.
fn couche(cote: u32, bloc: usize) -> usize {
    (0..=cote.trailing_zeros()).map(|k| ((cote >> k).div_ceil(4) as usize).pow(2) * bloc).sum()
}

/// Décode le fichier ; `None` s'il est mal formé ou n'a pas les couches attendues.
pub fn decoder(b: &[u8]) -> Option<Matieres> {
    let u32_a = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    if b.get(..4)? != b"P24S" {
        return None;
    }
    let cote = u32_a(4)?;
    if !cote.is_power_of_two() || !(4..=COTE_MAX).contains(&cote) || (u32_a(8)?, u32_a(12)?) != (OPAQUES, AJOURS) {
        return None;
    }
    let n = OPAQUES as usize;
    let (couleurs, reste) = b.get(16..)?.split_at_checked(n * couche(cote, 8))?;
    let (reliefs, reste) = reste.split_at_checked(n * couche(cote, 16))?;
    let (surfaces, ajours) = reste.split_at_checked(n * couche(cote, 16))?;
    (ajours.len() == AJOURS as usize * couche(cote, 16)).then(|| Matieres {
        cote,
        couleurs: couleurs.to_vec(),
        reliefs: reliefs.to_vec(),
        surfaces: surfaces.to_vec(),
        ajours: ajours.to_vec(),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Fichier minimal : des couches unies de `cote` pixels.
    pub(crate) fn fichier(cote: u32, opaques: u32) -> Vec<u8> {
        let mut b = b"P24S".to_vec();
        for x in [cote, opaques, AJOURS] {
            b.extend(x.to_le_bytes());
        }
        let n = opaques as usize * (couche(cote, 8) + 2 * couche(cote, 16)) + AJOURS as usize * couche(cote, 16);
        b.resize(16 + n, 7);
        b
    }

    #[test]
    fn lecture() {
        // 8 px : 4 blocs, puis 1, 1 et 1.
        assert_eq!(couche(8, 8), 7 * 8);
        // La taille du fichier publié, en 512 px.
        assert_eq!(fichier(512, OPAQUES).len(), 38_800_288);
        let t = decoder(&fichier(8, OPAQUES)).unwrap_or_else(|| panic!());
        assert_eq!((t.cote, t.couleurs.len(), t.surfaces.len(), t.ajours.len()), (8, 40 * 56, 40 * 112, 11 * 112));
        assert_eq!(decoder(&fichier(8, 12)), None);
        assert_eq!(decoder(&fichier(6, OPAQUES)), None);
        let mut b = fichier(8, OPAQUES);
        b.pop();
        assert_eq!(decoder(&b), None);
        assert_eq!(decoder(b"P24"), None);
    }

    /// Le shader lit une matière à la taille que le client lui donne.
    #[test]
    fn echelles_du_shader() {
        let shader = include_str!("shaders/matieres.wesl");
        let (_, table) = shader.split_once("= array<f32, 40>(").unwrap_or_else(|| panic!());
        let (table, _) = table.split_once(")").unwrap_or_else(|| panic!());
        let lues: Vec<f32> = table.split(',').filter_map(|v| v.trim().parse().ok()).collect();
        assert_eq!(lues, ECHELLES);
        for e in &ECHELLES[usize::from(sols::HERBE)..] {
            assert_eq!(1000.0 % e, 0.0, "{e} m ne tombe pas juste au bord d'une tile");
        }
    }
}
