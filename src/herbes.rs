//! Hautes herbes (E-01), en logique pure : personne n'a fauché depuis des mois. Une prairie, une lande ou un verger porte
//! des touffes, serrées par plages, que le client sème près de la caméra, comme les arbres : le serveur n'en sait rien.
//! Toujours les mêmes au même endroit.
//!
//! Un carré de [`CARRE`] m se maille d'un coup. Un brin n'est que son axe : `herbes.wesl` lui donne sa largeur, face à la
//! caméra, et le plie sous le vent.

use beta1_common::geo::TileId;

use crate::relief::{Maillage, Sol, lineaire};
use crate::sol::{CLASSES, classe};

/// Côté d'un carré (m).
pub const CARRE: f32 = 20.0;
/// Cases de 2 m par côté d'un carré.
pub const CASES: usize = 10;
/// Carrés par côté d'une tile.
pub const CARRES: usize = 50;
/// Classe d'une case où rien ne pousse.
pub const NUE: u8 = u8::MAX;

/// Détail d'un carré.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Niveau {
    /// Toutes les touffes, leurs brins courbés, leurs épis.
    Pres,
    /// Une touffe sur deux, de moins de brins, plus larges.
    Loin,
}

/// Ce qui pousse sur une classe du sol.
struct Pousse {
    /// Touffes par case de 2 m, là où elles sont serrées.
    touffes: u32,
    /// Part qu'il en reste entre les plages.
    eparse: f32,
    /// Hauteurs (m).
    haut: [f32; 2],
    /// Part des touffes sèches.
    seche: f32,
}

fn pousse(cl: u8) -> Option<Pousse> {
    match cl {
        classe::PRAIRIE => Some(Pousse { touffes: 34, eparse: 0.015, haut: [0.35, 0.95], seche: 0.35 }),
        classe::VERGER => Some(Pousse { touffes: 24, eparse: 0.02, haut: [0.25, 0.60], seche: 0.25 }),
        classe::LANDE => Some(Pousse { touffes: 22, eparse: 0.03, haut: [0.30, 0.75], seche: 0.75 }),
        _ => None,
    }
}

/// Une case de cette classe porte-t-elle de l'herbe ?
pub fn pousse_sur(cl: u8) -> bool {
    pousse(cl).is_some()
}

/// Tirage de 0 à 1 d'un nœud du monde (`x`, `y`), pour l'usage `k`.
fn tirage(x: i64, y: i64, k: u64) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ k;
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h ^ (h >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

/// Bruit de 0 à 1 au point `p` (m) de la tile, un nœud tous les `maille` m, une division de 1 000 : il se raccorde d'une tile
/// à l'autre.
fn bruit(tile: TileId, p: [f32; 2], maille: f32, k: u64) -> f32 {
    let n = (1000.0 / maille) as i64;
    let q = p.map(|v| (v + 500.0) / maille);
    let i = q.map(|v| v.floor() as i64);
    let u = [0, 1].map(|a| {
        let f = q[a] - q[a].floor();
        f * f * (3.0 - 2.0 * f)
    });
    let noeud = |a: i64, b: i64| tirage(i64::from(tile.ix) * n + i[0] + a, i64::from(tile.iy) * n + i[1] + b, k);
    let bas = noeud(0, 0) + (noeud(1, 0) - noeud(0, 0)) * u[0];
    let haut = noeud(0, 1) + (noeud(1, 1) - noeud(0, 1)) * u[0];
    bas + (haut - bas) * u[1]
}

fn doux(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn meler(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// Une touffe : son pied, sa hauteur (m), les teintes du bas et du haut de ses brins, son tirage (0 à 1).
struct Touffe {
    pied: [f32; 3],
    haut: f32,
    bas: [f32; 3],
    pointe: [f32; 3],
    alea: f32,
}

/// Profil d'un brin, du pied à la pointe : part de sa hauteur, part de sa largeur, part de la teinte du haut.
type Profil = [[f32; 3]];

const BRIN: &Profil = &[[0.0, 0.45, 0.0], [0.38, 1.0, 0.45], [0.74, 0.65, 0.85], [1.0, 0.0, 1.0]];
const BRIN_LOIN: &Profil = &[[0.0, 1.0, 0.0], [1.0, 0.0, 1.0]];
const EPI: &Profil = &[[0.0, 0.35, 0.0], [0.68, 0.30, 0.8], [0.80, 1.0, 1.0], [1.0, 0.0, 1.0]];

/// Ajoute un brin, incliné de `penche` (part de sa hauteur) vers `sens`, de demi-largeur `large` (m).
fn brin(m: &mut Maillage, t: &Touffe, sens: [f32; 2], penche: f32, haut: f32, large: f32, profil: &Profil) {
    // Les brins d'une touffe ne sortent pas tous du même point.
    let ecart = 0.09 * penche;
    let pied = [t.pied[0] + sens[0] * ecart, t.pied[1] + sens[1] * ecart, t.pied[2]];
    let n = {
        let l = (0.36 * (sens[0] * sens[0] + sens[1] * sens[1]) + 1.0).sqrt();
        [0.6 * sens[0] / l, 0.6 * sens[1] / l, 1.0 / l]
    };
    let mut avant: Option<[u32; 2]> = None;
    for &[part, l, teinte] in profil {
        let (z, d) = (haut * part * (1.0 - 0.35 * penche * part), haut * penche * part * part);
        let p = [pied[0] + sens[0] * d, pied[1] + sens[1] * d, pied[2] + z];
        let [r, v, b] = meler(t.bas, t.pointe, teinte);
        let cotes: &[f32] = if l > 0.0 { &[-1.0, 1.0] } else { &[0.0] };
        let i = m.positions.len() as u32;
        for c in cotes {
            m.positions.push(p);
            m.normales.push(n);
            m.couleurs.push([r, v, b, t.alea]);
            m.uv.push([*c, z]);
            m.uv_b.push([large * l, haut]);
        }
        let ici = [i, i + cotes.len() as u32 - 1];
        if let Some([a, b]) = avant {
            m.indices.extend([a, b, ici[1]]);
            if ici[0] != ici[1] {
                m.indices.extend([a, ici[1], ici[0]]);
            }
        }
        avant = Some(ici);
    }
}

/// Ajoute une touffe ; `alea(k)` : ses tirages.
fn touffe(m: &mut Maillage, t: &Touffe, niveau: Niveau, epis: bool, alea: impl Fn(u64) -> f32) {
    let (brins, profil, large) = match niveau {
        Niveau::Pres => (8, BRIN, 0.0075),
        Niveau::Loin => (4, BRIN_LOIN, 0.016),
    };
    let depart = alea(20) * std::f32::consts::TAU;
    for k in 0..brins {
        let a = |r: u64| alea(24 + 4 * k as u64 + r);
        let cap = depart + std::f32::consts::TAU * (k as f32 + 0.7 * a(0)) / brins as f32;
        let sens = [cap.cos(), cap.sin()];
        let haut = t.haut * (0.55 + 0.45 * a(1));
        brin(m, t, sens, 0.18 + 0.55 * a(2), haut, large * (0.7 + 0.6 * a(3)), profil);
    }
    if epis {
        let cap = alea(21) * std::f32::consts::TAU;
        let paille = Touffe { pointe: PAILLE, ..*t };
        brin(m, &paille, [cap.cos(), cap.sin()], 0.12 + 0.2 * alea(22), t.haut * 1.3, 0.008, EPI);
    }
}

/// Teinte linéaire de l'herbe sèche.
const PAILLE: [f32; 3] = [0.31, 0.25, 0.115];

/// Maille le carré `carre` (colonne, ligne) de la tile, dans le repère de la tile ; `classes` : celles de ses `CASES × CASES`
/// cases, ligne du sud d'abord, [`NUE`] là où rien ne pousse.
pub fn mailler(tile: TileId, carre: [usize; 2], classes: &[u8], sol: &Sol, niveau: Niveau) -> Maillage {
    let mut m = Maillage::default();
    for (k, &cl) in classes.iter().enumerate() {
        let Some(p) = pousse(cl) else { continue };
        let case = [carre[0] * CASES + k % CASES, carre[1] * CASES + k / CASES];
        let monde = [i64::from(tile.ix) * 500 + case[0] as i64, i64::from(tile.iy) * 500 + case[1] as i64];
        let teinte = CLASSES[usize::from(cl)].teinte.map(lineaire);
        let pas = if niveau == Niveau::Loin { 2 } else { 1 };
        for n in (0..p.touffes).step_by(pas) {
            let alea = |r: u64| tirage(monde[0], monde[1], (u64::from(n) << 8) + r);
            let [x, y] = [0, 1].map(|a| case[a] as f32 * 2.0 - 500.0 + 2.0 * alea(a as u64));
            let plage = 0.55 * bruit(tile, [x, y], 8.0, 1) + 0.45 * bruit(tile, [x, y], 40.0, 2);
            let dru = doux(0.38, 0.60, plage);
            if alea(2) > p.eparse + (1.0 - p.eparse) * dru {
                continue;
            }
            let haut = (p.haut[0] + (p.haut[1] - p.haut[0]) * alea(3)) * (0.35 + 0.65 * dru);
            let seche = doux(-0.25, 0.25, p.seche - 0.6 * alea(4) - 0.4 * bruit(tile, [x, y], 20.0, 3));
            let vert = teinte.map(|c| c * (0.95 + 0.45 * alea(5)));
            let pointe = meler([vert[0] * 1.05, vert[1] * 1.15, vert[2] * 0.75], PAILLE, 0.75 * seche);
            let bas = pointe.map(|c| 0.32 * c);
            let t = Touffe { pied: [x, y, sol.altitude([x, y]) - 0.03], haut, bas, pointe, alea: alea(6) };
            touffe(&mut m, &t, niveau, niveau == Niveau::Pres && alea(7) < 0.25 + 0.3 * seche, alea);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relief::COTE;

    const TILE: TileId = TileId { ix: 146, iy: 6838 };

    fn sol() -> Sol {
        Sol { alt: vec![12.0; COTE * COTE], couleurs: vec![[0; 3]; COTE * COTE] }
    }

    fn carre(cl: u8, niveau: Niveau) -> Maillage {
        mailler(TILE, [3, 7], &[cl; CASES * CASES], &sol(), niveau)
    }

    #[test]
    fn un_pre_porte_des_touffes_et_une_route_non() {
        let m = carre(classe::PRAIRIE, Niveau::Pres);
        assert_eq!(m, carre(classe::PRAIRIE, Niveau::Pres), "les mêmes au même endroit");
        assert!(m.positions.len() > 2_000, "{}", m.positions.len());
        assert!(m.indices.len().is_multiple_of(3) && m.indices.iter().all(|i| (*i as usize) < m.positions.len()));
        // Dans le carré (m), un débord de brin en plus, le pied au sol.
        for (p, uv) in m.positions.iter().zip(&m.uv) {
            assert!((-441.5..-418.5).contains(&p[0]) && (-361.5..-338.5).contains(&p[1]), "{p:?}");
            assert!((p[2] - 11.97 - uv[1]).abs() < 1e-3 && uv[1] < 1.3, "{p:?} {uv:?}");
        }
        for cl in [classe::ASPHALTE, classe::PAVES, classe::MER, NUE] {
            assert!(carre(cl, Niveau::Pres).positions.is_empty() && !pousse_sur(cl));
        }
    }

    #[test]
    fn de_loin_bien_moins_de_triangles() {
        let [pres, loin] = [Niveau::Pres, Niveau::Loin].map(|n| carre(classe::PRAIRIE, n).indices.len());
        assert!(loin > 0 && loin * 5 < pres, "{loin} {pres}");
    }

    #[test]
    fn les_plages_se_raccordent_d_une_tile_a_l_autre() {
        let est = TileId { ix: TILE.ix + 1, ..TILE };
        for y in [-333.0, 12.5, 480.0] {
            let (a, b) = (bruit(TILE, [499.999, y], 8.0, 1), bruit(est, [-500.0, y], 8.0, 1));
            assert!((a - b).abs() < 1e-3, "{a} {b}");
        }
    }
}
