//! Relief des tiles (B-01, C-02), en logique pure : où lire une tile, niveau
//! de détail selon la distance, altitude au sol, maillage. Porté de P-26
//! (`client/flux.rs`, `client/scene.rs`), relief seul (sans bâtiments).
//!
//! Le client lit la tile par plages HTTP (index du paquet, puis la tile),
//! garde le relief de 2 m réduit à 4 m et l'occupation du sol, et en fait un
//! maillage par tile : 4 m de près, 8 m plus loin, avec des jupes sur les
//! bords pour cacher les écarts entre niveaux voisins. Comme un cache à deux
//! niveaux : la donnée reste, le maillage se refait au besoin. Au niveau fin, les carreaux que touche un
//! cratère en sont ôtés ([`crate::crateres`] les refait, B-05).

use crate::nombres::lisse;
use beta1_common::geo::{Pos, TileId};
use beta1_common::tile::codes::{OCC_FOREIGN, OCC_FORESHORE, OCC_SALT, OCC_SEA, OCC_WATER};
use beta1_common::tile::relief::{NONE, Nodes};

/// Pas de la grille gardée (m) et nœuds par côté.
pub const PAS: f32 = 4.0;
/// Nœuds par côté de la grille gardée (1 000 m / 4 m + 1).
pub const COTE: usize = 251;
/// Distances (m, de l'œil au centre de la tile) des niveaux de détail : 4 m, 8 m, 20 m, 40 m ;
/// la dernière est celle des réglages ([`niveaux`]).
pub const NIVEAUX: [f32; 4] = [1000.0, 3500.0, 7000.0, 12_000.0];
/// Pas du maillage de chaque niveau, en nœuds de la grille gardée. Il en divise le côté : sinon le maillage s'arrêterait
/// avant le bord de la tile.
const SAUT: [usize; 4] = [1, 2, 5, 10];
const _: () = assert!(COTE == 251 && 250 % SAUT[1] == 0 && 250 % SAUT[2] == 0 && 250 % SAUT[3] == 0);
/// Horizon (m) : plan lointain de la caméra au sol, un peu au-delà du dernier
/// niveau ; le brouillard fond la fin du rendu avant lui.
pub const HORIZON: f32 = 14_000.0;
/// Marge avant de passer à un niveau moins fin (part de la distance).
pub const HYSTERESIS: f32 = 1.12;
/// Altitude (m) donnée aux nœuds sans relief (mer) : sous la carte à plat.
pub const MER: f32 = -3.0;
/// Au-delà de cette distance de la caméra au point visé (m), pas de relief :
/// la carte. Au-delà des tiles maillées, la carte à plat sert de fond.
pub const VISIBLE: f32 = 8000.0;
/// Distance (m) de la caméra au point visé où la carte commence à paraître sur le relief (C-02, P-25) : la
/// caméra est d'aplomb, l'une et l'autre se superposent.
const FONDU: f32 = 6000.0;

/// Part de la carte dans ce qu'on voit du sol, la caméra à `distance` m du point visé : 0, le relief seul ;
/// 1, la carte seule, à partir de [`VISIBLE`].
pub fn part_de_carte(distance: f32) -> f32 {
    lisse(FONDU, VISIBLE, distance)
}

/// Zone de projection d'un département : métropole, ou l'outre-mer d'après son code.
pub fn zone_departement(d: &str) -> u8 {
    match d {
        "D971" | "D972" | "D977" | "D978" => 1,
        "D973" => 2,
        "D974" => 3,
        "D976" => 4,
        "D975" => 5,
        _ => 0,
    }
}

/// Chemin d'un paquet de tiles dans la publication.
pub fn chemin_paquet(departement: &str, (bx, by): (i32, i32)) -> String {
    format!("departements/{departement}/paquets/bloc_x{bx}_y{by}.p07")
}

/// Distances des niveaux pour un relief qui s'arrête à `fin` m : aucun ne va plus loin.
fn limiter(fin: f32) -> [f32; 4] {
    let [a, b, c, _] = NIVEAUX;
    [a.min(fin), b.min(fin), c.min(fin), fin]
}

/// Distances des niveaux en cours : la dernière est la distance du relief des réglages (menu d'options).
pub fn niveaux() -> [f32; 4] {
    limiter(crate::options::relief_m())
}

/// Horizon en cours (m) : au moins [`HORIZON`], et au-delà du dernier niveau.
pub fn horizon() -> f32 {
    HORIZON.max(niveaux()[3] + 2000.0)
}

/// Pas du maillage du niveau `niveau`, en nœuds de la grille gardée.
pub fn saut(niveau: u8) -> usize {
    SAUT[usize::from(niveau).min(SAUT.len() - 1)]
}

/// Niveau le plus fin que les réglages laissent mailler.
pub fn plus_fin() -> u8 {
    2 - crate::options::finesse_relief().min(2)
}

/// Niveau voulu à `distance` m de l'œil, sachant le niveau `actuel` (hystérésis) ; `None` au-delà.
pub fn niveau(distance: f32, actuel: Option<u8>) -> Option<u8> {
    let n = niveaux();
    let marge = |k: usize| if actuel.is_some_and(|a| usize::from(a) <= k) { n[k] * HYSTERESIS } else { n[k] };
    (0..n.len()).find(|&k| distance < marge(k)).map(|k| (k as u8).max(plus_fin()))
}

/// Couleur (sRGB) d'une case d'occupation, dans la palette d'état-major.
pub fn couleur(occ: u8) -> [u8; 3] {
    if occ & OCC_SEA != 0 || occ & OCC_SALT != 0 {
        [54, 70, 84]
    } else if occ & OCC_FORESHORE != 0 {
        [120, 116, 96]
    } else if occ & OCC_WATER != 0 {
        [70, 96, 120]
    } else {
        match occ & 15 {
            0 => [128, 124, 100],
            // Forêts, bois, peupleraie, forêt ouverte.
            1..=4 | 9 | 10 => [66, 88, 62],
            OCC_FOREIGN => [90, 90, 90],
            _ => [104, 118, 86],
        }
    }
}

/// Sol d'une tile : altitudes (m) au pas de 4 m (ligne 0 au sud) et couleur de chaque nœud.
#[derive(Debug, Clone, PartialEq)]
pub struct Sol {
    /// Altitudes, `COTE × COTE`.
    pub alt: Vec<f32>,
    /// Couleurs sRGB, `COTE × COTE`.
    pub couleurs: Vec<[u8; 3]>,
}

impl Sol {
    /// Depuis le relief de 2 m (501 nœuds par côté) et l'occupation à 2 m (500 × 500, ligne 0 au sud).
    pub fn new(relief: &Nodes, occupation: Option<&[u8]>) -> Option<Sol> {
        if relief.step != 2 || relief.side != 501 {
            return None;
        }
        let mut alt = Vec::with_capacity(COTE * COTE);
        let mut vide = Vec::with_capacity(COTE * COTE);
        let mut couleurs = Vec::with_capacity(COTE * COTE);
        for j in 0..COTE {
            for i in 0..COTE {
                let v = relief.get(2 * i, 2 * j);
                // Sans relief (pleine mer) : sous la carte à plat, qui dessine la mer partout
                // de la même façon (à 0 m, les deux surfaces se disputeraient les pixels).
                alt.push(if v == NONE { MER } else { v as f32 / 100.0 });
                vide.push(v == NONE);
                let (ci, cj) = ((2 * i).min(499), (2 * j).min(499));
                let occ = occupation.and_then(|o| o.get(cj * 500 + ci)).copied().unwrap_or(OCC_SEA);
                couleurs.push(couleur(occ));
            }
        }
        remplir_mer(&mut alt, &vide);
        Some(Sol { alt, couleurs })
    }

    /// Altitude (m) au point local `l` (m depuis le centre de la tile), interpolée sur le triangle du maillage fin.
    pub fn altitude(&self, l: [f32; 2]) -> f32 {
        self.altitude_au_pas(l, 1)
    }

    /// La même, sur le maillage dont un carreau fait `saut` nœuds de côté ([`saut`]).
    #[inline]
    pub fn altitude_au_pas(&self, l: [f32; 2], saut: usize) -> f32 {
        let (pas, n) = (PAS * saut as f32, (COTE - 1) / saut);
        let x = ((l[0] + 500.0) / pas).clamp(0.0, n as f32);
        let y = ((l[1] + 500.0) / pas).clamp(0.0, n as f32);
        let (i, j) = ((x as usize).min(n - 1), (y as usize).min(n - 1));
        let (fx, fy) = (x - i as f32, y - j as f32);
        let a = |i: usize, j: usize| self.alt[(j * COTE + i) * saut];
        // Même diagonale que le maillage (sud-ouest → nord-est).
        if fx >= fy {
            a(i, j) + fx * (a(i + 1, j) - a(i, j)) + fy * (a(i + 1, j + 1) - a(i + 1, j))
        } else {
            a(i, j) + fy * (a(i, j + 1) - a(i, j)) + fx * (a(i + 1, j + 1) - a(i, j + 1))
        }
    }
}

impl Sol {
    /// Le carreau (colonne, ligne) d'un maillage dont un carreau fait `saut` nœuds de côté est tout entier au fond de la mer.
    pub fn au_fond(&self, saut: usize, (i, j): (usize, usize)) -> bool {
        [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)].iter().all(|(i, j)| self.alt[(j * COTE + i) * saut] <= MER)
    }
}

/// Maillage d'une tile : positions relatives au centre de la tile, normales, couleurs (linéaires), indices.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Maillage {
    /// Positions (m).
    pub positions: Vec<[f32; 3]>,
    /// Normales.
    pub normales: Vec<[f32; 3]>,
    /// Couleurs RGBA linéaires.
    pub couleurs: Vec<[f32; 4]>,
    /// Repère de façade (bâtiments seulement, sinon vide) : travées, niveaux.
    pub uv: Vec<[f32; 2]>,
    /// Code de façade (bâtiments seulement, sinon vide) : graine, gouttière, drapeaux.
    pub uv_b: Vec<[f32; 2]>,
    /// Triangles, sens direct vu d'en haut.
    pub indices: Vec<u32>,
}

/// sRGB → linéaire.
pub fn lineaire(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Largeur de la pente sous la mer, le long de la côte (nœuds de [`PAS`] mètres).
const BANDE: usize = 8;
/// Passes de relaxation de la pente.
const PASSES: usize = 32;

/// Pleine mer sans relief (nœuds `vide`) : au lieu d'un mur de la côte jusqu'à [`MER`], une
/// pente douce sur [`BANDE`] nœuds, interpolée entre l'altitude de la côte et `MER` au large
/// (relaxation de Gauss-Seidel, comme une membrane tendue entre les deux bords). Le bord de
/// l'eau, là où le relief passe sous la marée, suit alors une courbe et non l'escalier des
/// données du RGE ALTI ; au-delà de la bande, la mer reste à `MER`.
///
/// Le bord d'une tile est aussi celui de sa voisine, qui ne voit pas la même côte : la pente s'y calcule d'après lui seul,
/// donc de même des deux côtés. Sans cela, le fond casserait tout droit d'une tile à l'autre. Un coin est commun à deux
/// bords et à quatre tiles : en mer, il reste à `MER`, et la pente de chaque bord s'y éteint.
fn remplir_mer(alt: &mut [f32], vide: &[bool]) {
    let n = COTE;
    // Distance (en nœuds, 4-voisins) de chaque nœud vide à la côte, jusqu'à BANDE.
    let mut dist = vec![usize::MAX; n * n];
    let mut front: Vec<usize> = (0..n * n).filter(|&k| !vide[k]).collect();
    if front.is_empty() || front.len() == n * n {
        return;
    }
    for &k in &front {
        dist[k] = 0;
    }
    // Les quatre bords : premier nœud, et pas de l'un au suivant.
    for (premier, pas) in [(0, 1), (0, n), (n - 1, n), (n * (n - 1), 1)] {
        let noeud = |m: usize| premier + m * pas;
        let coins = [0, n - 1].map(|c| vide[noeud(c)].then_some(c));
        for m in (0..n).filter(|m| vide[noeud(*m)]) {
            let proches = (m.saturating_sub(BANDE)..=(m + BANDE).min(n - 1)).filter(|c| !vide[noeud(*c)]);
            if let Some(c) = proches.min_by_key(|c| m.abs_diff(*c)) {
                let au_coin = coins.iter().flatten().map(|c| m.abs_diff(*c)).min().unwrap_or(n);
                let part = (BANDE + 1 - m.abs_diff(c)).min(au_coin) as f32 / (BANDE + 1) as f32;
                alt[noeud(m)] = (MER + (alt[noeud(c)] - MER) * part).max(MER);
            }
        }
    }
    let voisins = |k: usize| {
        let (i, j) = (k % n, k / n);
        [(i > 0).then(|| k - 1), (i + 1 < n).then(|| k + 1), (j > 0).then(|| k - n), (j + 1 < n).then(|| k + n)]
    };
    let mut bande = Vec::new();
    for d in 1..=BANDE {
        let mut suivant = Vec::new();
        for &k in &front {
            for v in voisins(k).into_iter().flatten() {
                if dist[v] == usize::MAX {
                    dist[v] = d;
                    suivant.push(v);
                }
            }
        }
        bande.extend(suivant.iter().copied());
        front = suivant;
    }
    bande.retain(|k| voisins(*k).iter().all(Option::is_some));
    // Relaxation, bords fixes : la terre, ceux de la tile, et MER au-delà de la bande. La bande est rangée de
    // la côte vers le large : chaque passe porte l'altitude de la côte jusqu'au bout.
    for _ in 0..PASSES {
        for &k in &bande {
            let (mut somme, mut nb) = (0.0, 0.0);
            for v in voisins(k).into_iter().flatten() {
                somme += alt[v];
                nb += 1.0;
            }
            alt[k] = (somme / nb).max(MER);
        }
    }
}

/// Jupe de `hauteur` m sous le bord `bord` de `m` (rangs de ses sommets), sauf sous les segments que
/// `garde` écarte.
pub fn jupe(m: &mut Maillage, bord: &[u32], hauteur: f32, garde: impl Fn(usize) -> bool) {
    let base = m.positions.len() as u32;
    for &k in bord {
        let p = m.positions[k as usize];
        m.positions.push([p[0], p[1], p[2] - hauteur]);
        m.uv.push([p[0], p[1]]);
        m.normales.push(m.normales[k as usize]);
        m.couleurs.push(m.couleurs[k as usize]);
    }
    for (w, s) in bord.windows(2).enumerate().filter(|(w, _)| garde(*w)) {
        let (c, d) = (base + w as u32, base + w as u32 + 1);
        m.indices.extend_from_slice(&[s[0], c, d, s[0], d, s[1]]);
    }
}

/// Maillage du niveau `niveau`, avec des jupes de `hauteur` m sous les bords, sans les carreaux
/// (colonne, ligne) que `garde` écarte, ni leur jupe.
pub fn mailler(sol: &Sol, niveau: u8, hauteur: f32, garde: impl Fn((usize, usize)) -> bool) -> Maillage {
    let s = saut(niveau);
    let n = (COTE - 1) / s + 1;
    let pas = PAS * s as f32;
    let a = |i: usize, j: usize| sol.alt[(j * s).min(COTE - 1) * COTE + (i * s).min(COTE - 1)];
    let mut m = Maillage::default();
    for j in 0..n {
        for i in 0..n {
            let (x, y) = (i as f32 * pas - 500.0, j as f32 * pas - 500.0);
            let z = a(i, j);
            // Normale par différences centrées.
            let dx = (a((i + 1).min(n - 1), j) - a(i.saturating_sub(1), j))
                / (pas * ((i + 1).min(n - 1) - i.saturating_sub(1)) as f32);
            let dy = (a(i, (j + 1).min(n - 1)) - a(i, j.saturating_sub(1)))
                / (pas * ((j + 1).min(n - 1) - j.saturating_sub(1)) as f32);
            let l = (dx * dx + dy * dy + 1.0).sqrt();
            m.positions.push([x, y, z]);
            m.uv.push([x, y]);
            m.normales.push([-dx / l, -dy / l, 1.0 / l]);
            let c = sol.couleurs[(j * s).min(COTE - 1) * COTE + (i * s).min(COTE - 1)];
            m.couleurs.push([lineaire(c[0]), lineaire(c[1]), lineaire(c[2]), 1.0]);
        }
    }
    let n32 = n as u32;
    for j in 0..n32 - 1 {
        for i in 0..n32 - 1 {
            if !garde((i as usize, j as usize)) {
                continue;
            }
            let k = j * n32 + i;
            m.indices.extend_from_slice(&[k, k + 1, k + n32 + 1, k, k + n32 + 1, k + n32]);
        }
    }
    // Jupes : chaque bord, parcouru dans le sens direct vu de l'extérieur de la tile, descend de
    // `hauteur` m.
    let bords: [Vec<u32>; 4] = [
        (0..n32).collect(),                                    // sud, d'ouest en est
        (0..n32).map(|j| j * n32 + n32 - 1).collect(),         // est, du sud au nord
        (0..n32).rev().map(|i| (n32 - 1) * n32 + i).collect(), // nord, d'est en ouest
        (0..n32).rev().map(|j| j * n32).collect(),             // ouest, du nord au sud
    ];
    let fin = n - 2;
    let carreaux: [&dyn Fn(usize) -> (usize, usize); 4] =
        [&|w| (w, 0), &|w| (fin, w), &|w| (fin - w, fin), &|w| (0, fin - w)];
    for (bord, carreau) in bords.iter().zip(carreaux) {
        jupe(&mut m, bord, hauteur, |w| garde(carreau(w)));
    }
    m
}

/// Tiles à moins de `rayon` m de `centre`, dans sa zone, les plus proches d'abord.
pub fn autour(centre: Pos, rayon: f32) -> Vec<TileId> {
    let r = (rayon / 1000.0).ceil() as i32 + 1;
    let mut v: Vec<(f32, TileId)> = Vec::new();
    for dy in -r..=r {
        for dx in -r..=r {
            let t = TileId { ix: centre.tile.ix + dx, iy: centre.tile.iy + dy };
            if t.zone() != centre.tile.zone() {
                continue;
            }
            let d = centre.distance(Pos { tile: t, local: [0.0, 0.0] });
            if d < rayon + 710.0 {
                v.push((d, t));
            }
        }
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|e| e.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pente() -> Sol {
        // Plan incliné : 1 m par 100 m vers l'est, mer au nord de y = 0.
        let mut r = Nodes::new(2);
        for j in 0..501 {
            for i in 0..501 {
                r.cm[j * 501 + i] = (i as i32) * 2;
            }
        }
        let mut occ = vec![0u8; 250_000];
        for c in occ.iter_mut().skip(250 * 500) {
            *c = OCC_SEA;
        }
        Sol::new(&r, Some(&occ)).unwrap_or_else(|| panic!())
    }

    #[test]
    fn altitude_et_couleur() {
        let s = pente();
        assert!((s.altitude([-500.0, 0.0]) - 0.0).abs() < 1e-4);
        assert!((s.altitude([500.0, 0.0]) - 10.0).abs() < 1e-4);
        assert!((s.altitude([1.0, 3.0]) - 5.01).abs() < 1e-3);
        assert_eq!(s.couleurs[0], couleur(0));
        assert_eq!(s.couleurs[COTE * COTE - 1], couleur(OCC_SEA));
        assert_eq!(Sol::new(&Nodes::new(4), None), None);
    }

    #[test]
    fn pente_sous_la_mer() {
        // Côte en escalier (marches de 8 nœuds de 2 m) à 1 m, pleine mer sans relief au nord.
        let mut r = Nodes::new(2);
        for j in 0..501 {
            for i in 0..501 {
                let cote = 200 + (i / 8 % 2) * 8;
                r.cm[j * 501 + i] = if j < cote { 100 } else { NONE };
            }
        }
        let s = Sol::new(&r, None).unwrap_or_else(|| panic!());
        let a = |i: usize, j: usize| s.alt[j * COTE + i];
        // Loin de la côte : la mer à MER ; juste après : entre la côte et MER, en descendant.
        // (Nœuds de 4 m : la colonne 128 est au pied d'une marche, la mer commence à j = 100.)
        assert_eq!(a(128, 200), MER);
        assert!(a(128, 100) < 1.0 && a(128, 100) > MER, "{}", a(128, 100));
        assert!(a(128, 100) > a(128, 102) && a(128, 102) >= a(128, 105));
        // Le mur a disparu : d'un nœud au suivant, la pente reste douce.
        for j in 95..115 {
            assert!((a(60, j) - a(60, j + 1)).abs() < 1.5, "{j} : {} → {}", a(60, j), a(60, j + 1));
        }
        // Sans aucune donnée (pleine mer) : tout à MER.
        let large = Sol::new(&Nodes::new(2), None).unwrap_or_else(|| panic!());
        assert!(large.alt.iter().all(|&z| z == MER));
    }

    /// Deux tiles voisines ont le même fond le long de leur bord commun, même si une seule voit la côte.
    #[test]
    fn meme_fond_des_deux_cotes_d_un_bord() {
        let sol = |terre: &dyn Fn(usize, usize) -> bool| {
            let mut r = Nodes::new(2);
            for (k, z) in r.cm.iter_mut().enumerate() {
                *z = if terre(k % 501, k / 501) { 100 } else { NONE };
            }
            Sol::new(&r, None).unwrap_or_else(|| panic!())
        };
        let bords = |a: &Sol, b: &Sol| -> Vec<[f32; 2]> {
            (0..COTE).map(|j| [a.alt[j * COTE + COTE - 1], b.alt[j * COTE]]).collect()
        };
        // Une côte longe le bord, à 16 m ; la voisine de l'est n'a que la mer.
        let longe = bords(&sol(&|i, _| i < 492), &sol(&|_, _| false));
        assert!(longe.iter().all(|[a, b]| a == b && *a == MER));
        // Une côte coupe le bord, et s'arrête juste après.
        let coupe = bords(&sol(&|_, j| j < 200), &sol(&|i, j| j < 200 && i < 20));
        assert!(coupe.iter().all(|[a, b]| a == b));
        let pente: Vec<f32> = coupe[99..112].iter().map(|b| b[0]).collect();
        assert!(pente.is_sorted_by(|a, b| a >= b) && pente[0] == 1.0 && pente[12] == MER, "{pente:?}");
    }

    #[test]
    fn maillages() {
        let s = pente();
        let fin = mailler(&s, 0, 20.0, |_| true);
        let n = COTE;
        assert_eq!(fin.positions.len(), n * n + 4 * n);
        assert_eq!(fin.indices.len(), (n - 1) * (n - 1) * 6 + 4 * (n - 1) * 6);
        let gros = mailler(&s, 1, 20.0, |_| true);
        assert_eq!(gros.positions.len(), 126 * 126 + 4 * 126);
        // De loin comme de près, la tile va d'un bord à l'autre.
        for niveau in 0..4 {
            let m = mailler(&s, niveau, 20.0, |_| true);
            let bord = |x: f32| [0, 1].map(|k| m.positions.iter().map(|p| p[k] * x).fold(f32::MIN, f32::max));
            assert_eq!((bord(-1.0), bord(1.0)), ([500.0; 2], [500.0; 2]), "niveau {niveau}");
            let p = m.positions[m.indices[0] as usize];
            assert_eq!(s.altitude_au_pas([p[0], p[1]], saut(niveau)), p[2]);
        }
        // Normale du plan incliné vers l'est : tournée vers l'ouest.
        assert!(fin.normales[n * 100 + 100][0] < 0.0 && fin.normales[n * 100 + 100][2] > 0.99);
        // Premier triangle en sens direct vu d'en haut.
        let [a, b, c] = [0, 1, n + 1].map(|k| fin.positions[k]);
        let z = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert!(z > 0.0);
    }

    #[test]
    fn la_carte_parait_avant_de_remplacer_le_relief() {
        assert_eq!([0.0, 500.0, FONDU].map(part_de_carte), [0.0; 3]);
        assert_eq!([VISIBLE, 50_000.0].map(part_de_carte), [1.0; 2]);
        let parts: Vec<f32> = (0..=20).map(|k| part_de_carte(FONDU + (VISIBLE - FONDU) * k as f32 / 20.0)).collect();
        assert!(parts.windows(2).all(|p| p[0] <= p[1] && p[1] - p[0] < 0.1), "sans à-coup : {parts:?}");
        // La caméra est alors d'aplomb : la carte et le relief se superposent.
        let vue = crate::vue::Vue::new(Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0; 2] });
        assert_eq!(vue.angles(FONDU).1, crate::vue::APLOMB);
    }

    #[test]
    fn niveaux_et_voisins() {
        assert_eq!(niveau(500.0, None), Some(0));
        assert_eq!(niveau(1100.0, None), Some(1));
        // Hystérésis : on garde le niveau fin un peu au-delà.
        assert_eq!(niveau(1100.0, Some(0)), Some(0));
        assert_eq!(niveau(5000.0, None), Some(2));
        assert_eq!(niveau(9000.0, None), Some(3));
        assert_eq!(niveau(13_500.0, None), None);
        // Un relief court arrête tous les niveaux avec lui.
        assert_eq!(limiter(2000.0), [1000.0, 2000.0, 2000.0, 2000.0]);
        assert_eq!(limiter(16_000.0), [1000.0, 3500.0, 7000.0, 16_000.0]);
        let brest = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };
        let v = autour(brest, 1500.0);
        assert_eq!(v[0], brest.tile);
        assert!(v.len() >= 9 && v.len() <= 25, "{}", v.len());
        assert_eq!(zone_departement("D974"), 3);
        assert_eq!(chemin_paquet("D029", (9, 427)), "departements/D029/paquets/bloc_x9_y427.p07");
    }
}
