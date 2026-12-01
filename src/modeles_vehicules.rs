//! Modèles de véhicules, d'aéronefs et de navires (E-01) :
//! `modeles/vehicules.p24v` de la publication d'assets, produit par
//! `blender/militaires.py` (beta1-assets). Logique pure, testée en natif.
//!
//! Comme les arbres : triangles à couleur par face, sans texture. Repère du
//! modèle en mètres, +X avant, +Y gauche, +Z haut ; origine au sol au centre
//! de la caisse (véhicules, hélicoptères), au centre du modèle (avions), à la
//! flottaison (navires). Un modèle est fait de pièces : la caisse, puis des
//! tourelles, canons et rotors, chacun tournant autour de son pivot après ses
//! parents. Deux niveaux de détail : 0 de près, 1 au loin.

use crate::modeles_arbres::Niveau;
use crate::relief::lineaire;

/// Chemin du fichier dans la publication d'assets.
pub const CHEMIN: &str = "modeles/vehicules.p24v";
/// Niveaux de détail par pièce.
pub const NIVEAUX: usize = 2;
/// Garde-fous d'un fichier venu du réseau.
const MODELES_MAX: u32 = 256;
const PIECES_MAX: u8 = 32;
const TRIANGLES_MAX: u32 = 20_000;
/// Demi-étendue d'un modèle (m) : un navire de 260 m, avec une marge.
const ETENDUE_MAX: f32 = 200.0;

/// Genre du modèle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    Terrestre,
    Helicoptere,
    Avion,
    Drone,
    Navire,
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
}

/// Une pièce : rôle, axe de rotation (0 X, 1 Y, 2 Z), parent, pivot, niveaux.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub role: Role,
    pub axe: u8,
    pub parent: Option<usize>,
    pub pivot: [f32; 3],
    pub niveaux: [Niveau; NIVEAUX],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Modele {
    /// Identifiant du manifeste de beta1-assets, sans l'auteur (`nh90-caiman`).
    pub nom: String,
    pub genre: Genre,
    pub pieces: Vec<Piece>,
}

#[derive(Debug, Clone, Default)]
pub struct Modeles {
    pub modeles: Vec<Modele>,
}

/// Modèle d'un type d'aéronef du catalogue. Provisoire : le catalogue dira
/// lui-même quel asset afficher quand les mods auront leurs `assets.toml` (F-03).
pub fn modele_aeronef(id_catalogue: &str) -> Option<&'static str> {
    match id_catalogue {
        "nh90-caiman-tth" => Some("nh90-caiman"),
        _ => None,
    }
}

/// Lecteur borné : toute lecture hors du fichier est une erreur.
struct Lecteur<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Lecteur<'a> {
    fn octets(&mut self, n: usize) -> Result<&'a [u8], String> {
        let fin = self.i.checked_add(n).filter(|&f| f <= self.b.len()).ok_or("vehicules.p24v tronqué")?;
        let s = &self.b[self.i..fin];
        self.i = fin;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.octets(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, String> {
        let o = self.octets(4)?;
        Ok(u32::from_le_bytes([o[0], o[1], o[2], o[3]]))
    }
    fn point(&mut self) -> Result<[f32; 3], String> {
        let o = self.octets(12)?;
        let f = |j: usize| f32::from_le_bytes([o[j], o[j + 1], o[j + 2], o[j + 3]]);
        let v = [f(0), f(4), f(8)];
        if v.iter().all(|x| x.is_finite() && x.abs() <= ETENDUE_MAX) {
            Ok(v)
        } else {
            Err("vehicules.p24v : point hors du modèle".into())
        }
    }
}

/// Soupe de triangles à couleur par face, non soudée (faces plates).
fn niveau(l: &mut Lecteur, nom: &str) -> Result<Niveau, String> {
    let t = l.u32()?;
    if t > TRIANGLES_MAX {
        return Err(format!("vehicules.p24v : {nom}, {t} triangles"));
    }
    let t = t as usize;
    let mut n = Niveau::default();
    let mut pos = Vec::with_capacity(t * 3);
    for _ in 0..t * 3 {
        pos.push(l.point()?);
    }
    let cols = l.octets(t * 3)?;
    for (k, p) in pos.into_iter().enumerate() {
        let c = &cols[(k / 3) * 3..(k / 3) * 3 + 3];
        n.indices.push(n.positions.len() as u32);
        n.positions.push(p);
        n.couleurs.push([lineaire(c[0]), lineaire(c[1]), lineaire(c[2]), 1.0]);
    }
    Ok(n)
}

impl Modeles {
    /// Lit `vehicules.p24v` ; refuse tout fichier incohérent.
    pub fn lire(b: &[u8]) -> Result<Modeles, String> {
        let mut l = Lecteur { b, i: 0 };
        if l.octets(4)? != b"P24V" {
            return Err("vehicules.p24v : signature inconnue".into());
        }
        let version = l.u32()?;
        if version != 1 {
            return Err(format!("vehicules.p24v : version {version} inconnue"));
        }
        let n = l.u32()?;
        if n == 0 || n > MODELES_MAX {
            return Err(format!("vehicules.p24v : {n} modèles"));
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
                g => return Err(format!("vehicules.p24v : {nom}, genre {g} inconnu")),
            };
            let np = l.u8()?;
            if np == 0 || np > PIECES_MAX {
                return Err(format!("vehicules.p24v : {nom}, {np} pièces"));
            }
            let mut pieces = Vec::with_capacity(usize::from(np));
            for k in 0..usize::from(np) {
                let role = match l.u8()? {
                    0 => Role::Caisse,
                    1 => Role::Tourelle,
                    2 => Role::Canon,
                    3 => Role::Rotor,
                    r => return Err(format!("vehicules.p24v : {nom}, rôle {r} inconnu")),
                };
                let axe = l.u8()?;
                let parent = l.u8()?;
                // La caisse d'abord, sans parent ; les autres pièces après leur parent.
                let parent = match (k, parent) {
                    (0, 255) if role == Role::Caisse => None,
                    (k, p) if k > 0 && usize::from(p) < k => Some(usize::from(p)),
                    _ => return Err(format!("vehicules.p24v : {nom}, pièce {k} : parent {parent} invalide")),
                };
                if axe > 2 {
                    return Err(format!("vehicules.p24v : {nom}, axe {axe}"));
                }
                let pivot = l.point()?;
                let niveaux = [niveau(&mut l, &nom)?, niveau(&mut l, &nom)?];
                pieces.push(Piece { role, axe, parent, pivot, niveaux });
            }
            m.modeles.push(Modele { nom, genre, pieces });
        }
        if l.i != b.len() {
            return Err("vehicules.p24v : octets en trop".into());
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

    /// Un tétraèdre (4 triangles) autour de `c`.
    fn tetra(b: &mut Vec<u8>, c: [f32; 3]) {
        let s = [[0.3f32, 0.0, 0.0], [-0.2, 0.25, 0.0], [-0.2, -0.25, 0.0], [0.0, 0.0, 1.0]];
        let faces = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        b.extend(4u32.to_le_bytes());
        for f in faces {
            for i in f {
                for k in 0..3 {
                    b.extend((s[i][k] + c[k]).to_le_bytes());
                }
            }
        }
        for k in 0..4u8 {
            b.extend([40, 80 + k * 10, 30]);
        }
    }

    /// Fichier minimal : un hélicoptère, caisse et rotor (axe Z, pivot à 2 m).
    pub fn fichier() -> Vec<u8> {
        let mut b = b"P24V".to_vec();
        b.extend(1u32.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.push(11);
        b.extend(b"nh90-caiman");
        b.extend([1, 2]);
        for (role, axe, parent, pivot) in [(0u8, 2u8, 255u8, [0.0f32; 3]), (3, 2, 0, [0.5, 0.0, 2.0])] {
            b.extend([role, axe, parent]);
            for x in pivot {
                b.extend(x.to_le_bytes());
            }
            tetra(&mut b, pivot);
            tetra(&mut b, pivot);
        }
        b
    }

    #[test]
    fn lecture() {
        let m = Modeles::lire(&fichier()).unwrap();
        let h = m.modele("nh90-caiman").unwrap();
        assert_eq!(h.genre, Genre::Helicoptere);
        assert_eq!(h.pieces.len(), 2);
        assert_eq!((h.pieces[0].role, h.pieces[0].parent), (Role::Caisse, None));
        assert_eq!((h.pieces[1].role, h.pieces[1].axe, h.pieces[1].parent), (Role::Rotor, 2, Some(0)));
        assert_eq!(h.pieces[1].pivot, [0.5, 0.0, 2.0]);
        let n = &h.pieces[1].niveaux[0];
        // Faces plates : trois sommets par triangle, couleur de la face.
        assert_eq!((n.triangles(), n.positions.len()), (4, 12));
        assert_eq!(n.couleurs[0], n.couleurs[2]);
        assert!(n.couleurs[0][1] < n.couleurs[3][1]);
        assert_eq!(modele_aeronef("nh90-caiman-tth"), Some("nh90-caiman"));
        assert_eq!(modele_aeronef("inconnu"), None);
    }

    #[test]
    fn refus() {
        let bon = fichier();
        assert!(Modeles::lire(&bon).is_ok());
        assert!(Modeles::lire(&bon[..bon.len() - 1]).is_err(), "tronqué");
        let mut trop = bon.clone();
        trop.push(0);
        assert!(Modeles::lire(&trop).is_err(), "octets en trop");
        let mut sig = bon.clone();
        sig[0] = b'X';
        assert!(Modeles::lire(&sig).is_err());
        // En-tête : 12 octets, longueur et nom (12), genre, nombre de pièces.
        let genre = 12 + 12;
        let mut g = bon.clone();
        g[genre] = 9;
        assert!(Modeles::lire(&g).is_err(), "genre inconnu");
        let mut np = bon.clone();
        np[genre + 1] = 0;
        assert!(Modeles::lire(&np).is_err(), "sans pièce");
        // Première pièce : rôle, axe, parent.
        let p0 = genre + 2;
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
        let mut tris = bon.clone();
        tris[p0 + 15..p0 + 19].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Modeles::lire(&tris).is_err(), "trop de triangles");
        assert!(Modeles::lire(b"").is_err());
    }
}
