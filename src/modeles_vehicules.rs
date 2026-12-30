//! Modèles de véhicules, d'aéronefs et de navires (E-01) : un fichier par
//! modèle, `modeles/vehicules/<nom>.p24v` de la publication d'assets, et un
//! fichier pour toutes les constructions, un pour la cargaison, un pour les
//! épaves (format : `blender/glb.py`, beta1-assets). Logique pure, testée en natif.
//!
//! Maillages indexés, normales lissées, coordonnées de texture : un
//! sous-maillage par matériau, texture peinte (JPEG, répétée) ou couleur unie
//! (E-01 : jamais de formes à facettes). Repère du modèle en mètres, +X avant,
//! +Y gauche, +Z haut ; origine au sol au centre de la caisse (véhicules,
//! hélicoptères), au centre du modèle (avions), à la flottaison (navires). Un
//! modèle est fait de pièces : la caisse, puis des tourelles, canons, rotors,
//! roues et chenilles, chacun tournant autour de son pivot après ses parents.
//! Deux niveaux de détail : 0 de près, 1 au loin, où roues et chenilles sont
//! fondues dans leur parente.
//!
//! Les textures sont décodées ici, avec toute leur chaîne de mipmaps (sans
//! elles, une texture vue de loin scintille) : la lecture est faite en tâche
//! de fond, hors de l'image en cours.

use bevy::math::Vec3;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;

use beta1_common::asset::{IdAsset, Place, modele_valide};

use crate::relief::lineaire;

/// Constructions (beta1-assets, `blender/constructions.py`), même format : grand côté sur X, origine au centre de
/// l'emprise, au sol.
pub const CHEMIN_CONSTRUCTIONS_PROJET: &str = "modeles/constructions-projet.p24v";
/// Cargaison et piles des dépôts (beta1-assets, `blender/objets.py`), même format.
pub const CHEMIN_OBJETS_PROJET: &str = "modeles/objets-projet.p24v";
/// Épaves de véhicules civils (beta1-assets, `blender/civils.py`), même format.
pub const CHEMIN_EPAVES_PROJET: &str = "modeles/epaves-projet.p24v";
/// Niveaux de détail par pièce.
pub const NIVEAUX: usize = 2;
/// Version du format.
const VERSION: u32 = 2;
/// Garde-fous d'un fichier venu du réseau.
const MODELES_MAX: u32 = 64;
const PIECES_MAX: u8 = 96;
const SOUS_MAILLAGES_MAX: u8 = 32;
/// Triangles d'un maillage : le plus lourd du jeu, le Charles de Gaulle, en a 41 205.
const TRIANGLES_MAX: u32 = 65_536;
const TEXTURE_OCTETS_MAX: u32 = 16 << 20;
const TEXTURE_COTE_MAX: usize = 4096;
/// Plus loin de son origine que va un modèle (m) : la tour Eiffel en fait 330 de haut.
const ETENDUE_MAX: f32 = 400.0;
/// Points de la ligne d'une chenille.
const LIGNE_MAX: u16 = 512;
/// Coordonnées de texture au plus (répétées : au-delà de 1).
const UV_MAX: f32 = 1000.0;

/// Chemin du fichier d'un véhicule dans la publication d'assets, si c'est un nom de modèle.
pub fn chemin(nom: &str) -> Option<String> {
    IdAsset::lire(nom).filter(|_| modele_valide(nom)).map(|id| id.chemin(Place::Vehicule))
}

/// Genre du modèle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    Terrestre,
    Helicoptere,
    Avion,
    Drone,
    Navire,
    Construction,
}

/// Rôle d'une pièce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Fixe.
    Caisse,
    /// Lacet, autour de Z.
    Tourelle,
    /// Site, autour de Y.
    Canon,
    /// Rotor ou hélice, autour de son axe.
    Rotor,
    /// Jambe de train ou son logement, repliée d'un quart de tour autour de son axe : vers l'arrière (axe Y)
    /// ou vers l'axe de l'avion (axe X).
    Train,
    /// Roue, autour de Y : [`Piece::roue`].
    Roue,
    /// Chenille, qui tourne le long de sa ligne : [`Piece::courroie`].
    Chenille,
}

/// Texture décodée : sRGB, tous les niveaux de mipmaps à la suite (du plus grand au 1 × 1), en RGBA 8 bits ou en
/// BC1 ([`Texture::compresser`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    pub largeur: u32,
    pub hauteur: u32,
    pub niveaux: u32,
    pub bc1: bool,
    pub octets: Vec<u8>,
}

/// Un matériau : couleur (linéaire), multipliée par la texture s'il en a une.
#[derive(Debug, Clone, PartialEq)]
pub struct Materiau {
    pub couleur: [f32; 4],
    pub texture: Option<Texture>,
}

/// Triangles indexés d'un même matériau.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SousMaillage {
    pub materiau: usize,
    pub positions: Vec<[f32; 3]>,
    /// Normales unitaires.
    pub normales: Vec<[f32; 3]>,
    /// (0, 0) en haut à gauche de la texture, répétée au-delà de 1.
    pub uv: Vec<[f32; 2]>,
    pub indices: Vec<u16>,
}

impl SousMaillage {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Ce qui fait rouler une roue ; son maillage est autour de son pivot, qui est son moyeu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Roue {
    pub rayon: f32,
    /// Retournée d'un demi-tour autour de Z : le maillage de l'autre côté du véhicule.
    pub retournee: bool,
    /// La pièce dont elle reprend le maillage ; `None` : elle a le sien.
    pub forme: Option<usize>,
}

/// La ligne d'une chenille (x, z), fermée, de tour direct vu avec +X à droite, et la longueur d'un maillon (m).
#[derive(Debug, Clone, PartialEq)]
pub struct Courroie {
    pub maillon: f32,
    pub ligne: Vec<[f32; 2]>,
}

/// Une pièce : rôle, axe de rotation (0 X, 1 Y, 2 Z), parent, pivot, niveaux
/// (aucun sous-maillage : une pièce vide, qui ne sert que de pivot à ses enfants).
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub role: Role,
    pub axe: u8,
    pub parent: Option<usize>,
    pub pivot: [f32; 3],
    /// Sens dans lequel tourne une hélice d'avion, d'après le pas de ses pales ([`sens_d_helice`]) : 1 ou -1 autour de
    /// son axe ; 1 pour toute autre pièce.
    pub sens: f32,
    pub roue: Option<Roue>,
    pub courroie: Option<Courroie>,
    pub niveaux: [Vec<SousMaillage>; NIVEAUX],
}

/// Sens dans lequel tourne une hélice d'axe X (l'avant) et de pivot `pivot` pour tirer vers l'avant : 1 si l'aile
/// gauche monte (+Y vers +Z), -1 sinon. Le pas des pales le dit : une pale se visse dans l'air, son bord d'attaque est
/// à la fois devant et du côté où elle va ; la normale de ses deux faces penche donc vers l'arrière quand elle regarde
/// ce côté. Les pales en miroir de deux moteurs tournent ainsi en sens contraires.
fn sens_d_helice(pivot: [f32; 3], niveau: &[SousMaillage]) -> f32 {
    let mut pas = 0.0f32;
    for s in niveau {
        for t in s.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| Vec3::from(s.positions[usize::from(i)]) - Vec3::from(pivot));
            // Normale, de longueur double de l'aire ; direction où va ce triangle quand l'hélice tourne à 1.
            let (n, va) = ((b - a).cross(c - a), Vec3::X.cross(a + b + c).normalize_or_zero());
            pas += n.x * n.dot(va) / n.length().max(1e-9);
        }
    }
    if pas > 0.0 { -1.0 } else { 1.0 }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Modele {
    /// Identifiant du manifeste de beta1-assets, sans l'auteur (`nh90-caiman`).
    pub nom: String,
    pub genre: Genre,
    pub materiaux: Vec<Materiau>,
    pub pieces: Vec<Piece>,
}

impl Modele {
    /// Un avion à hélices : il n'a pas de postcombustion.
    pub fn a_helices(&self) -> bool {
        self.genre == Genre::Avion && self.pieces.iter().any(|p| p.role == Role::Rotor)
    }

    /// Sommets du niveau `n`, toutes pièces confondues, chacune à sa place.
    pub fn points(&self, n: usize) -> impl Iterator<Item = [f32; 3]> {
        self.pieces.iter().flat_map(move |p| {
            // Les sommets d'une roue sont autour de son moyeu.
            let [x, y, z] = if p.roue.is_some() { p.pivot } else { [0.0; 3] };
            let s = p.niveaux[n].iter().flat_map(|s| s.positions.iter());
            s.map(move |q| [q[0] + x, q[1] + y, q[2] + z])
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Modeles {
    pub modeles: Vec<Modele>,
}

/// Lecteur borné : toute lecture hors du fichier est une erreur.
struct Lecteur<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Lecteur<'a> {
    fn octets(&mut self, n: usize) -> Result<&'a [u8], String> {
        let fin = self.i.checked_add(n).filter(|&f| f <= self.b.len()).ok_or("p24v tronqué")?;
        let s = &self.b[self.i..fin];
        self.i = fin;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.octets(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let o = self.octets(2)?;
        Ok(u16::from_le_bytes([o[0], o[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let o = self.octets(4)?;
        Ok(u32::from_le_bytes([o[0], o[1], o[2], o[3]]))
    }
    /// `n` f32, tous finis et bornés par `max` en valeur absolue.
    fn flottants(&mut self, n: usize, max: f32) -> Result<Vec<f32>, String> {
        let o = self.octets(n.checked_mul(4).ok_or("p24v : taille")?)?;
        let v: Vec<f32> = o.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        if v.iter().all(|x| x.is_finite() && x.abs() <= max) { Ok(v) } else { Err("p24v : valeur hors bornes".into()) }
    }
    fn point(&mut self) -> Result<[f32; 3], String> {
        let v = self.flottants(3, ETENDUE_MAX)?;
        Ok([v[0], v[1], v[2]])
    }
}

/// Décode un JPEG en RGBA sRGB, et calcule ses mipmaps.
fn decoder(jpeg: &[u8]) -> Result<Texture, String> {
    let o = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(jpeg), o);
    d.decode_headers().map_err(|e| format!("JPEG : {e:?}"))?;
    let (l, h) = d.dimensions().ok_or("JPEG : dimensions inconnues")?;
    if l == 0 || h == 0 || l > TEXTURE_COTE_MAX || h > TEXTURE_COTE_MAX {
        return Err(format!("JPEG : {l} × {h}"));
    }
    let px = d.decode().map_err(|e| format!("JPEG : {e:?}"))?;
    if px.len() != l * h * 4 {
        return Err(format!("JPEG : {} octets pour {l} × {h}", px.len()));
    }
    Ok(mipmaps(l, h, px))
}

/// sRGB 8 bits depuis une valeur linéaire.
fn srgb(x: f32) -> u8 {
    let x = x.clamp(0.0, 1.0);
    let s = if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

/// Chaîne de mipmaps : chaque niveau moyenne 2 × 2 pixels du précédent, en
/// lumière linéaire (une moyenne en sRGB assombrit les détails clairs).
pub fn mipmaps(l: usize, h: usize, px: Vec<u8>) -> Texture {
    let table: Vec<f32> = (0..=255u8).map(lineaire).collect();
    let mut octets = px;
    let (mut w, mut hh, mut debut, mut niveaux) = (l, h, 0usize, 1u32);
    while w > 1 || hh > 1 {
        let (w2, h2) = ((w / 2).max(1), (hh / 2).max(1));
        let mut suivant = Vec::with_capacity(w2 * h2 * 4);
        for y in 0..h2 {
            for x in 0..w2 {
                let mut acc = [0f32; 4];
                let (xs, ys) = ([2 * x, (2 * x + 1).min(w - 1)], [2 * y, (2 * y + 1).min(hh - 1)]);
                for yy in ys {
                    for xx in xs {
                        let p = debut + (yy * w + xx) * 4;
                        for c in 0..3 {
                            acc[c] += table[usize::from(octets[p + c])];
                        }
                        acc[3] += f32::from(octets[p + 3]);
                    }
                }
                suivant.extend([
                    srgb(acc[0] / 4.0),
                    srgb(acc[1] / 4.0),
                    srgb(acc[2] / 4.0),
                    (acc[3] / 4.0 + 0.5) as u8,
                ]);
            }
        }
        debut = octets.len();
        octets.extend(suivant);
        (w, hh) = (w2, h2);
        niveaux += 1;
    }
    Texture { largeur: l as u32, hauteur: h as u32, niveaux, bc1: false, octets }
}

/// Côté d'un bloc BC1 (pixels).
const BLOC: u32 = 4;
/// Une texture n'est pas réduite en dessous de ce côté (pixels) : les petites ne pèsent rien et se verraient.
const REDUITE_MIN: u32 = 256;

impl Texture {
    /// Retire `crans` niveaux du haut : la moitié de la résolution, puis le quart ([`crate::options::reduction_textures`]).
    fn reduire(mut self, crans: u32) -> Texture {
        for _ in 0..crans {
            if self.largeur.min(self.hauteur) / 2 < REDUITE_MIN {
                break;
            }
            self.octets.drain(..self.largeur as usize * self.hauteur as usize * 4);
            (self.largeur, self.hauteur, self.niveaux) = (self.largeur / 2, self.hauteur / 2, self.niveaux - 1);
        }
        self
    }

    /// La même en BC1, huit fois plus petite sur la carte graphique : sans cela, les grands atlas des modèles la
    /// remplissent. Un côté qui n'est pas un multiple de quatre, que ce format n'admet pas, la laisse telle quelle.
    fn compresser(self) -> Texture {
        if self.bc1 || !self.largeur.is_multiple_of(BLOC) || !self.hauteur.is_multiple_of(BLOC) {
            return self;
        }
        let reglage = texpresso::Params { algorithm: texpresso::Algorithm::RangeFit, ..Default::default() };
        let (mut l, mut h, mut debut) = (self.largeur as usize, self.hauteur as usize, 0);
        let mut octets = Vec::with_capacity(self.octets.len() / 7);
        for _ in 0..self.niveaux {
            let fin = debut + l * h * 4;
            let place = octets.len();
            octets.resize(place + texpresso::Format::Bc1.compressed_size(l, h), 0);
            texpresso::Format::Bc1.compress(&self.octets[debut..fin], l, h, reglage, &mut octets[place..]);
            (l, h, debut) = ((l / 2).max(1), (h / 2).max(1), fin);
        }
        Texture { bc1: true, octets, ..self }
    }
}

fn sous_maillage(l: &mut Lecteur, materiaux: usize) -> Result<SousMaillage, String> {
    let materiau = usize::from(l.u8()?);
    if materiau >= materiaux {
        return Err(format!("p24v : matériau {materiau} sur {materiaux}"));
    }
    let n = l.u32()? as usize;
    if n == 0 || n > usize::from(u16::MAX) + 1 {
        return Err(format!("p24v : {n} sommets"));
    }
    let pos = l.flottants(n * 3, ETENDUE_MAX)?;
    let nor = l.flottants(n * 3, 2.0)?;
    let uv = l.flottants(n * 2, UV_MAX)?;
    let ni = l.u32()?;
    if ni == 0 || ni % 3 != 0 || ni > TRIANGLES_MAX * 3 {
        return Err(format!("p24v : {ni} indices"));
    }
    let o = l.octets(ni as usize * 2)?;
    let indices: Vec<u16> = o.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    if indices.iter().any(|&i| usize::from(i) >= n) {
        return Err("p24v : indice hors des sommets".into());
    }
    Ok(SousMaillage {
        materiau,
        positions: pos.as_chunks::<3>().0.to_vec(),
        normales: nor.as_chunks::<3>().0.to_vec(),
        uv: uv.as_chunks::<2>().0.to_vec(),
        indices,
    })
}

fn niveau(l: &mut Lecteur, materiaux: usize) -> Result<Vec<SousMaillage>, String> {
    let n = l.u8()?;
    if n > SOUS_MAILLAGES_MAX {
        return Err(format!("p24v : {n} sous-maillages"));
    }
    (0..n).map(|_| sous_maillage(l, materiaux)).collect()
}

/// Ce qui suit le pivot de la roue `k` : son rayon, si elle est retournée, la roue dont elle reprend le maillage.
fn roue(l: &mut Lecteur, k: usize, pieces: &[Piece]) -> Result<Roue, String> {
    let rayon = l.flottants(1, ETENDUE_MAX)?[0];
    let (retournee, forme) = (l.u8()? != 0, l.u8()?);
    if rayon < 0.01 {
        return Err(format!("p24v : roue de {rayon} m"));
    }
    let forme = (forme != u8::MAX).then_some(usize::from(forme));
    // Une forme est une roue déjà lue, qui a son propre maillage.
    if forme.is_some_and(|f| pieces.get(f).and_then(|p| p.roue).is_none_or(|r| r.forme.is_some())) {
        return Err(format!("p24v : roue {k} : forme inconnue"));
    }
    Ok(Roue { rayon, retournee, forme })
}

/// Ce qui suit le pivot d'une chenille : la longueur d'un maillon et sa ligne.
fn courroie(l: &mut Lecteur) -> Result<Courroie, String> {
    let maillon = l.flottants(1, ETENDUE_MAX)?[0];
    let n = l.u16()?;
    if maillon < 0.01 || !(3..=LIGNE_MAX).contains(&n) {
        return Err(format!("p24v : chenille de {n} points, maillon de {maillon} m"));
    }
    let v = l.flottants(usize::from(n) * 2, ETENDUE_MAX)?;
    Ok(Courroie { maillon, ligne: v.as_chunks::<2>().0.to_vec() })
}

/// Un matériau du modèle `nom` : sa couleur, et sa texture s'il en a une.
fn materiau(l: &mut Lecteur, nom: &str) -> Result<Materiau, String> {
    let c = l.octets(3)?;
    let couleur = [lineaire(c[0]), lineaire(c[1]), lineaire(c[2]), 1.0];
    let texture = match l.u32()? {
        0 => None,
        t if t > TEXTURE_OCTETS_MAX => return Err(format!("p24v : {nom}, texture de {t} octets")),
        t => {
            let lue = decoder(l.octets(t as usize)?).map_err(|e| format!("{nom} : {e}"))?;
            Some(lue.reduire(crate::options::reduction_textures()).compresser())
        }
    };
    Ok(Materiau { couleur, texture })
}

/// La pièce du modèle `nom` qui suit celles déjà lues (`pieces`).
fn piece(l: &mut Lecteur, nom: &str, pieces: &[Piece], materiaux: usize) -> Result<Piece, String> {
    let k = pieces.len();
    let role = match l.u8()? {
        0 => Role::Caisse,
        1 => Role::Tourelle,
        2 => Role::Canon,
        3 => Role::Rotor,
        4 => Role::Train,
        5 => Role::Roue,
        6 => Role::Chenille,
        r => return Err(format!("p24v : {nom}, rôle {r} inconnu")),
    };
    let axe = l.u8()?;
    let parent = l.u8()?;
    // La caisse d'abord, sans parent ; les autres pièces après leur parent.
    let parent = match (k, parent) {
        (0, 255) if role == Role::Caisse => None,
        (k, p) if k > 0 && usize::from(p) < k => Some(usize::from(p)),
        _ => return Err(format!("p24v : {nom}, pièce {k} : parent {parent} invalide")),
    };
    if axe > 2 {
        return Err(format!("p24v : {nom}, axe {axe}"));
    }
    let pivot = l.point()?;
    let roue = if role == Role::Roue { Some(roue(l, k, pieces)?) } else { None };
    let courroie = if role == Role::Chenille { Some(courroie(l)?) } else { None };
    let niveaux = [niveau(l, materiaux)?, niveau(l, materiaux)?];
    let helice = role == Role::Rotor && axe == 0;
    let sens = if helice { sens_d_helice(pivot, &niveaux[0]) } else { 1.0 };
    Ok(Piece { role, axe, parent, pivot, sens, roue, courroie, niveaux })
}

impl Modeles {
    /// Lit un fichier `p24v` (version 2) et décode ses textures ; refuse tout fichier incohérent.
    pub fn lire(b: &[u8]) -> Result<Modeles, String> {
        let mut l = Lecteur { b, i: 0 };
        if l.octets(4)? != b"P24V" {
            return Err("p24v : signature inconnue".into());
        }
        let version = l.u32()?;
        if version != VERSION {
            return Err(format!("p24v : version {version} inconnue"));
        }
        let n = l.u32()?;
        if n == 0 || n > MODELES_MAX {
            return Err(format!("p24v : {n} modèles"));
        }
        let mut m = Modeles::default();
        for _ in 0..n {
            let ln = usize::from(l.u8()?);
            let nom = String::from_utf8_lossy(l.octets(ln)?).into_owned();
            let genre = match l.u8()? {
                0 => Genre::Terrestre,
                1 => Genre::Helicoptere,
                2 => Genre::Avion,
                3 => Genre::Drone,
                4 => Genre::Navire,
                5 => Genre::Construction,
                g => return Err(format!("p24v : {nom}, genre {g} inconnu")),
            };
            let nm = l.u8()?;
            if nm == 0 {
                return Err(format!("p24v : {nom}, sans matériau"));
            }
            let materiaux = (0..nm).map(|_| materiau(&mut l, &nom)).collect::<Result<Vec<_>, _>>()?;
            let np = l.u8()?;
            if np == 0 || np > PIECES_MAX {
                return Err(format!("p24v : {nom}, {np} pièces"));
            }
            let mut pieces = Vec::with_capacity(usize::from(np));
            for _ in 0..np {
                pieces.push(piece(&mut l, &nom, &pieces, materiaux.len())?);
            }
            m.modeles.push(Modele { nom, genre, materiaux, pieces });
        }
        if l.i != b.len() {
            return Err("p24v : octets en trop".into());
        }
        Ok(m)
    }

    pub fn modele(&self, nom: &str) -> Option<&Modele> {
        self.modeles.iter().find(|m| m.nom == nom)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// JPEG de 8 × 8 : moitié gauche bleue, moitié droite rouge.
    const CARRE: &[u8] = &[
        255, 216, 255, 224, 0, 16, 74, 70, 73, 70, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 255, 219, 0, 67, 0, 2, 1, 1, 1, 1, 1,
        2, 1, 1, 1, 2, 2, 2, 2, 2, 4, 3, 2, 2, 2, 2, 5, 4, 4, 3, 4, 6, 5, 6, 6, 6, 5, 6, 6, 6, 7, 9, 8, 6, 7, 9, 7, 6,
        6, 8, 11, 8, 9, 10, 10, 10, 10, 10, 6, 8, 11, 12, 11, 10, 12, 9, 10, 10, 10, 255, 219, 0, 67, 1, 2, 2, 2, 2, 2,
        2, 5, 3, 3, 5, 10, 7, 6, 7, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10,
        10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10,
        10, 255, 192, 0, 17, 8, 0, 8, 0, 8, 3, 1, 34, 0, 2, 17, 1, 3, 17, 1, 255, 196, 0, 21, 0, 1, 1, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 255, 196, 0, 24, 16, 1, 0, 3, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7, 68,
        131, 194, 255, 196, 0, 21, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 8, 255, 196, 0, 26, 17, 0, 0,
        7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 5, 8, 55, 131, 180, 255, 218, 0, 12, 3, 1, 0, 2, 17, 3, 17, 0,
        63, 0, 140, 227, 107, 185, 244, 0, 167, 19, 49, 169, 211, 156, 161, 108, 183, 104, 113, 50, 237, 6, 143, 255,
        217,
    ];

    /// Un tétraèdre (4 sommets, 4 triangles) autour de `c`, matériau `m`.
    fn tetra(b: &mut Vec<u8>, c: [f32; 3], m: u8) {
        let s = [[0.3f32, 0.0, 0.0], [-0.2, 0.25, 0.0], [-0.2, -0.25, 0.0], [0.0, 0.0, 1.0]];
        b.push(1);
        b.push(m);
        b.extend(4u32.to_le_bytes());
        for p in s {
            for k in 0..3 {
                b.extend((p[k] + c[k]).to_le_bytes());
            }
        }
        for _ in 0..4 {
            for x in [0.0f32, 0.0, 1.0] {
                b.extend(x.to_le_bytes());
            }
        }
        for _ in 0..4 {
            for x in [0.5f32, 2.5] {
                b.extend(x.to_le_bytes());
            }
        }
        b.extend(12u32.to_le_bytes());
        for i in [0u16, 2, 1, 0, 1, 3, 1, 2, 3, 2, 0, 3] {
            b.extend(i.to_le_bytes());
        }
    }

    /// Fichier minimal : l'hélicoptère `nom`, deux matériaux (texture, couleur unie),
    /// caisse et rotor (axe Z, pivot à 2 m).
    pub fn fichier(nom: &str) -> Vec<u8> {
        fichier_de(nom, 1, &[(0, 2, 255, [0.0; 3], 0), (3, 2, 0, [0.5, 0.0, 2.0], 1)])
    }

    /// Le même d'un véhicule : caisse, tourelle (axe Z) et canon (axe Y).
    pub fn blinde(nom: &str) -> Vec<u8> {
        fichier_de(nom, 0, &[(0, 2, 255, [0.0; 3], 0), (1, 2, 0, [0.0, 0.0, 1.5], 1), (2, 1, 1, [0.5, 0.0, 1.8], 1)])
    }

    /// Fichier d'un seul modèle, de ces pièces : rôle, axe, parente (255 : aucune), pivot, matériau.
    fn fichier_de(nom: &str, genre: u8, pieces: &[(u8, u8, u8, [f32; 3], u8)]) -> Vec<u8> {
        let mut b = b"P24V".to_vec();
        b.extend(2u32.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.push(nom.len() as u8);
        b.extend(nom.as_bytes());
        b.extend([genre, 2]);
        b.extend([255, 255, 255]);
        b.extend((CARRE.len() as u32).to_le_bytes());
        b.extend(CARRE);
        b.extend([8, 11, 13]);
        b.extend(0u32.to_le_bytes());
        b.push(pieces.len() as u8);
        for &(role, axe, parent, pivot, m) in pieces {
            b.extend([role, axe, parent]);
            for x in pivot {
                b.extend(x.to_le_bytes());
            }
            tetra(&mut b, pivot, m);
            tetra(&mut b, pivot, m);
        }
        b
    }

    /// Un véhicule sur deux roues d'un même maillage (tétraèdre), la seconde retournée, et une chenille.
    pub fn roulant(nom: &str) -> Vec<u8> {
        let mut b = fichier_de(nom, 0, &[(0, 2, 255, [0.0; 3], 0)]);
        *b.get_mut(apres_materiaux(nom) - 1).unwrap() = 4;
        let piece = |b: &mut Vec<u8>, role: u8, pivot: [f32; 3]| {
            b.extend([role, 1, 0]);
            b.extend(pivot.iter().flat_map(|x| x.to_le_bytes()));
        };
        for (y, retournee, forme) in [(1.0, 0, 255), (-1.0, 1, 1)] {
            piece(&mut b, 5, [1.5, y, 0.5]);
            b.extend(0.5f32.to_le_bytes());
            b.extend([retournee, forme]);
            if forme == 255 {
                tetra(&mut b, [0.0; 3], 1);
            } else {
                b.push(0);
            }
            b.push(0);
        }
        piece(&mut b, 6, [0.0; 3]);
        b.extend(0.2f32.to_le_bytes());
        b.extend(3u16.to_le_bytes());
        b.extend([0.0f32, 0.0, 2.0, 0.0, 1.0, 1.0].iter().flat_map(|x| x.to_le_bytes()));
        tetra(&mut b, [0.0; 3], 1);
        b.push(0);
        b
    }

    /// Position du premier octet après les matériaux (rôle de la caisse).
    fn apres_materiaux(nom: &str) -> usize {
        12 + 1 + nom.len() + 1 + 1 + 3 + 4 + CARRE.len() + 3 + 4 + 1
    }

    /// Un grand navire tient dans les bornes ; un fichier qui les dépasse est refusé.
    #[test]
    fn un_grand_navire_se_lit() {
        let de = |triangles: u32| {
            let mut b = fichier("porte-avions");
            // Le premier maillage : rôle, axe, parente et pivot de sa pièce, ses 4 sommets, puis ses indices.
            let n = apres_materiaux("porte-avions") + 15 + 6 + 4 * 32;
            assert_eq!(b[n..n + 4], 12u32.to_le_bytes());
            b.splice(n..n + 4 + 24, (triangles * 3).to_le_bytes().into_iter().chain([0; 6].repeat(triangles as usize)));
            Modeles::lire(&b)
        };
        assert!(de(41_205).is_ok(), "{:?}", de(41_205).err());
        assert!(de(TRIANGLES_MAX).is_ok() && de(TRIANGLES_MAX + 1).is_err());
    }

    #[test]
    fn lecture() {
        let m = Modeles::lire(&fichier("nh90-caiman")).unwrap();
        let h = m.modele("nh90-caiman").unwrap();
        assert_eq!(h.genre, Genre::Helicoptere);
        assert_eq!(h.materiaux.len(), 2);
        let t = h.materiaux[0].texture.as_ref().unwrap();
        // 8 × 8 et ses mipmaps jusqu'à 1 × 1 : 4 niveaux.
        assert_eq!((t.largeur, t.hauteur, t.niveaux), (8, 8, 4));
        // Compressés, en blocs de 4 × 4 pixels et de huit octets : quatre, puis un par niveau.
        assert!(t.bc1);
        assert_eq!(t.octets.len(), (4 + 1 + 1 + 1) * 8);
        let mut lu = [0; 8 * 8 * 4];
        texpresso::Format::Bc1.decompress(&t.octets[..4 * 8], 8, 8, &mut lu);
        // À gauche bleu, à droite rouge.
        assert!(lu[2] > 150 && lu[0] < 80, "{:?}", &lu[..4]);
        assert!(lu[7 * 4] > 150 && lu[7 * 4 + 2] < 80);
        assert!(h.materiaux[1].texture.is_none());
        assert!(h.materiaux[1].couleur[2] > h.materiaux[1].couleur[0]);
        assert_eq!(h.pieces.len(), 2);
        assert_eq!((h.pieces[0].role, h.pieces[0].parent), (Role::Caisse, None));
        assert_eq!((h.pieces[1].role, h.pieces[1].axe, h.pieces[1].parent), (Role::Rotor, 2, Some(0)));
        assert_eq!(h.pieces[1].pivot, [0.5, 0.0, 2.0]);
        let s = &h.pieces[1].niveaux[0][0];
        // Sommets partagés : 4 sommets pour 4 triangles.
        assert_eq!((s.materiau, s.triangles(), s.positions.len()), (1, 4, 4));
        assert_eq!(s.uv[0], [0.5, 2.5]);
        assert_eq!(h.points(0).count(), 8);
    }

    #[test]
    fn roues_et_chenilles() {
        let bon = roulant("camion");
        let m = Modeles::lire(&bon).unwrap();
        let c = m.modele("camion").unwrap();
        let roue = |forme, retournee| Some(Roue { rayon: 0.5, retournee, forme });
        assert_eq!(
            c.pieces.iter().map(|p| p.roue).collect::<Vec<_>>(),
            [None, roue(None, false), roue(Some(1), true), None]
        );
        assert!(c.pieces[2].niveaux[0].is_empty(), "elle reprend le maillage de l'autre");
        let courroie = c.pieces[3].courroie.as_ref().unwrap();
        assert_eq!((courroie.maillon, courroie.ligne.len()), (0.2, 3));
        // Les sommets d'une roue se comptent à la place de son moyeu.
        assert!(c.points(0).any(|p| p == [1.8, 1.0, 0.5]), "{:?}", c.points(0).collect::<Vec<_>>());
        // Première roue : rôle, axe, parente, pivot, rayon, retournée, forme.
        let r = apres_materiaux("camion") + 15 + 2 * (1 + 1 + 4 + 4 * 32 + 4 + 24);
        assert_eq!(bon[r], 5);
        let mut nul = bon.clone();
        nul[r + 15..r + 19].copy_from_slice(&0f32.to_le_bytes());
        assert!(Modeles::lire(&nul).is_err(), "rayon nul");
        for forme in [0, 1, 9] {
            let mut b = bon.clone();
            b[r + 20] = forme;
            assert!(Modeles::lire(&b).is_err(), "forme {forme}");
        }
    }

    /// Une pale vers le haut dont le bord d'attaque, à l'avant, est du côté -Y : c'est là qu'elle va, et +Y vers +Z.
    #[test]
    fn helice_tourne_selon_le_pas_de_ses_pales() {
        let pale = |cote: f32| SousMaillage {
            // Bord d'attaque (devant), bord de fuite (derrière, de l'autre côté), sur 1 m de haut.
            positions: vec![[2.1, cote, 1.5], [1.9, -cote, 1.5], [1.9, -cote, 2.5], [2.1, cote, 2.5]],
            indices: vec![0, 1, 2, 0, 2, 3, 2, 1, 0, 3, 2, 0],
            ..SousMaillage::default()
        };
        let pivot = [2.0, 0.0, 1.0];
        assert_eq!(sens_d_helice(pivot, &[pale(-0.1)]), 1.0);
        assert_eq!(sens_d_helice(pivot, &[pale(0.1)]), -1.0);
    }

    #[test]
    fn textures_reduites_puis_compressees() {
        // Rouge à gauche, bleu à droite : les couleurs restent, dans huit fois moins de place.
        let px = |l: usize, h: usize| -> Vec<u8> {
            (0..l * h).flat_map(|k| if k % l < l / 2 { [200, 30, 20, 255] } else { [20, 40, 180, 255] }).collect()
        };
        let t = mipmaps(1024, 512, px(1024, 512));
        assert_eq!(t.clone().reduire(0), t);
        // Un cran, puis plus rien : 256 pixels de haut au moins.
        let r = t.clone().reduire(2);
        assert_eq!((r.largeur, r.hauteur, r.niveaux), (512, 256, t.niveaux - 1));
        assert_eq!(r.octets, mipmaps(512, 256, px(512, 256)).octets);
        let c = r.clone().compresser();
        assert!(c.bc1 && c.octets.len() < r.octets.len() / 7, "{} pour {}", c.octets.len(), r.octets.len());
        let blocs: usize =
            (0..c.niveaux).map(|n| (512usize >> n).div_ceil(4) * (256usize >> n).max(1).div_ceil(4)).sum();
        assert_eq!(c.octets.len(), blocs * 8);
        let mut lu = vec![0; 512 * 256 * 4];
        texpresso::Format::Bc1.decompress(&c.octets[..512 * 256 / 2], 512, 256, &mut lu);
        assert!(lu.iter().zip(&r.octets).all(|(a, b)| a.abs_diff(*b) <= 8));
        // Un côté hors des blocs de 4 : laissée telle quelle.
        let impaire = mipmaps(6, 4, px(6, 4));
        assert_eq!(impaire.clone().compresser(), impaire);
    }

    #[test]
    fn mipmaps_en_lumiere_lineaire() {
        // Noir et blanc moyennés : gris moyen linéaire (188 en sRGB), pas 128.
        let px = vec![0, 0, 0, 255, 255, 255, 255, 255];
        let t = mipmaps(2, 1, px);
        assert_eq!(t.niveaux, 2);
        assert_eq!(&t.octets[8..], &[188, 188, 188, 255]);
    }

    #[test]
    fn chemins() {
        assert_eq!(chemin("nh90-caiman").as_deref(), Some("modeles/vehicules/nh90-caiman.p24v"));
        assert_eq!(chemin("m:leclerc").as_deref(), Some("modeles/vehicules/m/leclerc.p24v"));
        assert!(chemin("../secret").is_none());
        assert!(chemin("m/leclerc").is_none());
        assert!(chemin("").is_none());
        assert!(chemin("A").is_none());
    }

    #[test]
    fn refus() {
        let bon = fichier("nh90-caiman");
        assert!(Modeles::lire(&bon).is_ok());
        assert!(Modeles::lire(&bon[..bon.len() - 1]).is_err(), "tronqué");
        let mut trop = bon.clone();
        trop.push(0);
        assert!(Modeles::lire(&trop).is_err(), "octets en trop");
        let mut sig = bon.clone();
        sig[0] = b'X';
        assert!(Modeles::lire(&sig).is_err());
        let mut v1 = bon.clone();
        v1[4] = 1;
        assert!(Modeles::lire(&v1).is_err(), "version 1");
        // En-tête : 12 octets, longueur et nom (12), genre, nombre de matériaux.
        let genre = 12 + 12;
        let mut g = bon.clone();
        g[genre] = 9;
        assert!(Modeles::lire(&g).is_err(), "genre inconnu");
        let mut jpeg = bon.clone();
        // Marqueur de début d'image (FF D8) abîmé.
        jpeg[genre + 2 + 3 + 4 + 1] ^= 0xff;
        assert!(Modeles::lire(&jpeg).is_err(), "JPEG abîmé");
        let mut taille = bon.clone();
        taille[genre + 2 + 3..genre + 2 + 7].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Modeles::lire(&taille).is_err(), "texture trop grande");
        let p0 = apres_materiaux("nh90-caiman");
        let mut np = bon.clone();
        np[p0 - 1] = 0;
        assert!(Modeles::lire(&np).is_err(), "sans pièce");
        // Première pièce : rôle, axe, parent, pivot, puis le premier niveau.
        let mut role = bon.clone();
        role[p0] = 7;
        assert!(Modeles::lire(&role).is_err(), "rôle inconnu");
        let mut axe = bon.clone();
        axe[p0 + 1] = 3;
        assert!(Modeles::lire(&axe).is_err(), "axe");
        let mut parent = bon.clone();
        parent[p0 + 2] = 0;
        assert!(Modeles::lire(&parent).is_err(), "caisse avec un parent");
        let mut loin = bon.clone();
        loin[p0 + 3..p0 + 7].copy_from_slice(&1e6f32.to_le_bytes());
        assert!(Modeles::lire(&loin).is_err(), "pivot hors du modèle");
        let mut nan = bon.clone();
        nan[p0 + 3..p0 + 7].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Modeles::lire(&nan).is_err(), "NaN");
        // Niveau 0 : nombre de sous-maillages, matériau, sommets.
        let n0 = p0 + 15;
        let mut mat = bon.clone();
        mat[n0 + 1] = 2;
        assert!(Modeles::lire(&mat).is_err(), "matériau inconnu");
        let mut sommets = bon.clone();
        sommets[n0 + 2..n0 + 6].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Modeles::lire(&sommets).is_err(), "trop de sommets");
        // Après les 4 sommets (8 flottants chacun) : nombre d'indices, indices.
        let ind = n0 + 6 + 4 * 8 * 4;
        let mut nind = bon.clone();
        nind[ind..ind + 4].copy_from_slice(&13u32.to_le_bytes());
        assert!(Modeles::lire(&nind).is_err(), "indices pas par trois");
        let mut hors = bon.clone();
        hors[ind + 4..ind + 6].copy_from_slice(&4u16.to_le_bytes());
        assert!(Modeles::lire(&hors).is_err(), "indice hors des sommets");
        assert!(Modeles::lire(b"").is_err());
    }
}
