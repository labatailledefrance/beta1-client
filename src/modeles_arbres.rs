//! Modèles d'arbres (B-04, E-01) : `modeles/arbres.p24a` de la publication
//! d'assets, produit par `blender/arbres.py` (beta1-assets) depuis des
//! modèles d'essences de France. Logique pure, testée en natif.
//!
//! Chaque modèle a une hauteur de 1, le pied à l'origine, +Z en haut, et
//! trois niveaux de détail en triangles à couleur par face : 0 le modèle
//! (quelques centaines de triangles), 1 et 2 les enveloppes de ses morceaux
//! (une centaine, une vingtaine). Le client les met à l'échelle de chaque
//! arbre ; pour une essence, il tire un modèle parmi ceux du fichier, comme
//! un tirage dans un pool.

use crate::arbres::Essence;
use crate::relief::lineaire;

/// Chemin du fichier dans la publication d'assets.
pub const CHEMIN: &str = "modeles/arbres.p24a";
/// Niveaux de détail par modèle.
pub const NIVEAUX: usize = 3;
/// Modèles au plus, triangles par niveau au plus (garde-fous d'un fichier venu du réseau).
const MODELES_MAX: u32 = 256;
const TRIANGLES_MAX: u32 = 20_000;

/// Un niveau de détail : maillage indexé. Sommets soudés aux niveaux 1 et 2
/// (couleur moyenne des faces voisines : un tiers des sommets d'une soupe de
/// triangles), une couleur par face au niveau 0. Le fragment shader recalcule
/// une normale plate par face (`arbres.wesl`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Niveau {
    pub positions: Vec<[f32; 3]>,
    /// Couleur linéaire.
    pub couleurs: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

impl Niveau {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Un modèle : essence, nom (pour les journaux), niveaux.
#[derive(Debug, Clone, PartialEq)]
pub struct Modele {
    pub essence: Essence,
    pub nom: String,
    pub niveaux: [Niveau; NIVEAUX],
}

/// Modèles du fichier, et rangs des modèles de chaque essence.
#[derive(Debug, Clone, Default)]
pub struct Modeles {
    pub modeles: Vec<Modele>,
    pools: [Vec<u16>; 5],
}

fn essence(code: u8) -> Option<Essence> {
    Some(match code {
        0 => Essence::Feuillu,
        1 => Essence::Conifere,
        2 => Essence::Peuplier,
        3 => Essence::Fruitier,
        4 => Essence::Buisson,
        _ => return None,
    })
}

/// Lecteur borné : toute lecture hors du fichier est une erreur.
struct Lecteur<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Lecteur<'a> {
    fn octets(&mut self, n: usize) -> Result<&'a [u8], String> {
        let fin = self.i.checked_add(n).filter(|&f| f <= self.b.len()).ok_or("arbres.p24a tronqué")?;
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
}

/// Soupe de triangles → maillage indexé : sommets soudés (`souder`) ou non.
fn indexer(pos: &[[f32; 3]], cols: &[[f32; 4]], souder: bool) -> Niveau {
    let mut n = Niveau::default();
    if !souder {
        for (t, c) in pos.as_chunks::<3>().0.iter().zip(cols) {
            for p in t {
                n.indices.push(n.positions.len() as u32);
                n.positions.push(*p);
                n.couleurs.push(*c);
            }
        }
        return n;
    }
    let mut vus: std::collections::HashMap<[u32; 3], u32> = std::collections::HashMap::new();
    let mut sommes: Vec<([f32; 3], f32)> = Vec::new();
    for (t, c) in pos.as_chunks::<3>().0.iter().zip(cols) {
        for p in t {
            let cle = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
            let i = *vus.entry(cle).or_insert_with(|| {
                n.positions.push(*p);
                sommes.push(([0.0; 3], 0.0));
                (n.positions.len() - 1) as u32
            });
            let s = &mut sommes[i as usize];
            for k in 0..3 {
                s.0[k] += c[k];
            }
            s.1 += 1.0;
            n.indices.push(i);
        }
    }
    n.couleurs = sommes.iter().map(|(s, k)| [s[0] / k, s[1] / k, s[2] / k, 1.0]).collect();
    n
}

impl Modeles {
    /// Lit `arbres.p24a` ; refuse tout fichier incohérent (le réseau ne choisit
    /// ni la taille des tableaux ni les valeurs).
    pub fn lire(b: &[u8]) -> Result<Modeles, String> {
        let mut l = Lecteur { b, i: 0 };
        if l.octets(4)? != b"P24A" {
            return Err("arbres.p24a : signature inconnue".into());
        }
        let version = l.u32()?;
        if version != 1 {
            return Err(format!("arbres.p24a : version {version} inconnue"));
        }
        let n = l.u32()?;
        if n == 0 || n > MODELES_MAX {
            return Err(format!("arbres.p24a : {n} modèles"));
        }
        let mut m = Modeles::default();
        for _ in 0..n {
            let code = l.u8()?;
            let essence = essence(code).ok_or_else(|| format!("arbres.p24a : essence {code} inconnue"))?;
            let ln = usize::from(l.u8()?);
            let nom = String::from_utf8_lossy(l.octets(ln)?).into_owned();
            let mut niveaux: [Niveau; NIVEAUX] = Default::default();
            for (k, niv) in niveaux.iter_mut().enumerate() {
                let t = l.u32()?;
                if t == 0 || t > TRIANGLES_MAX {
                    return Err(format!("arbres.p24a : {nom}, niveau {k} : {t} triangles"));
                }
                let t = t as usize;
                let brut = l.octets(t * 36)?;
                let mut pos = Vec::with_capacity(t * 3);
                for p in brut.as_chunks::<12>().0 {
                    let f = |j: usize| f32::from_le_bytes([p[j], p[j + 1], p[j + 2], p[j + 3]]);
                    let v = [f(0), f(4), f(8)];
                    // Hauteur 1, pied à l'origine : une marge, pas davantage.
                    if !v.iter().all(|x| x.is_finite() && x.abs() <= 2.0) {
                        return Err(format!("arbres.p24a : {nom}, sommet hors du modèle"));
                    }
                    pos.push(v);
                }
                let cols: Vec<[f32; 4]> = l
                    .octets(t * 3)?
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| [lineaire(c[0]), lineaire(c[1]), lineaire(c[2]), 1.0])
                    .collect();
                *niv = indexer(&pos, &cols, k > 0);
            }
            m.pools[code as usize].push(m.modeles.len() as u16);
            m.modeles.push(Modele { essence, nom, niveaux });
        }
        if l.i != b.len() {
            return Err("arbres.p24a : octets en trop".into());
        }
        Ok(m)
    }

    /// Modèle d'une essence tiré par `graine` ; à défaut de modèle de cette
    /// essence, un modèle de feuillu, puis le premier.
    pub fn choisir(&self, essence: Essence, graine: u32) -> u16 {
        let pool = &self.pools[essence as usize];
        let pool = if pool.is_empty() { &self.pools[Essence::Feuillu as usize] } else { pool };
        if pool.is_empty() { 0 } else { pool[graine as usize % pool.len()] }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Fichier minimal : un modèle par essence de `essences`, chaque niveau un
    /// tétraèdre (4 triangles) de hauteur 1.
    pub fn fichier(essences: &[u8]) -> Vec<u8> {
        let mut b = b"P24A".to_vec();
        b.extend(1u32.to_le_bytes());
        b.extend((essences.len() as u32).to_le_bytes());
        let s = [[0.3f32, 0.0, 0.2], [-0.2, 0.25, 0.2], [-0.2, -0.25, 0.2], [0.0, 0.0, 1.0]];
        let faces = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        for (k, &e) in essences.iter().enumerate() {
            let nom = format!("m{k}");
            b.push(e);
            b.push(nom.len() as u8);
            b.extend(nom.as_bytes());
            for _ in 0..NIVEAUX {
                b.extend((faces.len() as u32).to_le_bytes());
                for f in faces {
                    for i in f {
                        for x in s[i] {
                            b.extend(x.to_le_bytes());
                        }
                    }
                }
                for k in 0..faces.len() {
                    b.extend([40, 80 + k as u8 * 10, 30]);
                }
            }
        }
        b
    }

    #[test]
    fn lecture_et_soudure() {
        let m = Modeles::lire(&fichier(&[0, 1, 0, 4])).unwrap();
        assert_eq!(m.modeles.len(), 4);
        assert_eq!(m.modeles[1].essence, Essence::Conifere);
        let fin = &m.modeles[0].niveaux[0];
        assert_eq!((fin.triangles(), fin.positions.len()), (4, 12));
        // Soudés : 4 sommets pour 4 triangles, couleur moyenne des faces voisines.
        let loin = &m.modeles[0].niveaux[2];
        assert_eq!((loin.triangles(), loin.positions.len()), (4, 4));
        assert!(loin.couleurs.iter().all(|c| c[3] == 1.0 && c[1] > c[0]));
        assert!(loin.indices.iter().all(|&i| (i as usize) < loin.positions.len()));
    }

    #[test]
    fn pools() {
        let m = Modeles::lire(&fichier(&[0, 1, 0, 4])).unwrap();
        let feuillus: std::collections::BTreeSet<u16> = (0..50).map(|g| m.choisir(Essence::Feuillu, g)).collect();
        assert_eq!(feuillus, [0, 2].into());
        assert_eq!(m.choisir(Essence::Buisson, 7), 3);
        // Pas de peuplier dans ce fichier : un feuillu.
        assert!([0, 2].contains(&m.choisir(Essence::Peuplier, 3)));
    }

    #[test]
    fn refus() {
        let bon = fichier(&[0]);
        assert!(Modeles::lire(&bon).is_ok());
        assert!(Modeles::lire(&bon[..bon.len() - 1]).is_err(), "tronqué");
        let mut trop = bon.clone();
        trop.push(0);
        assert!(Modeles::lire(&trop).is_err(), "octets en trop");
        let mut sig = bon.clone();
        sig[0] = b'X';
        assert!(Modeles::lire(&sig).is_err());
        let mut ess = bon.clone();
        ess[12] = 9;
        assert!(Modeles::lire(&ess).is_err(), "essence inconnue");
        let mut n = bon.clone();
        n[8..12].copy_from_slice(&100_000u32.to_le_bytes());
        assert!(Modeles::lire(&n).is_err(), "trop de modèles");
        let mut loin = bon.clone();
        // Premier x du premier triangle : très loin du modèle.
        let i = 12 + 2 + 2 + 4;
        loin[i..i + 4].copy_from_slice(&1e6f32.to_le_bytes());
        assert!(Modeles::lire(&loin).is_err(), "sommet hors du modèle");
        assert!(Modeles::lire(b"").is_err());
    }
}
