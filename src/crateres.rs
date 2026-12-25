//! Cratères des explosions au sol, vus du client (B-05), en logique pure : le trou creusé dans le
//! relief proche, ce qu'on ne peut pas y bâtir.
//!
//! Le serveur n'envoie que le centre et le rayon de chaque cratère ; sa forme vient des règles du
//! catalogue, par le même code que lui ([`beta1_common::crateres`]). Le relief est une grille de 4 m,
//! trop lâche pour un trou d'obus : les carreaux qu'un cratère touche en sortent, remplacés par des
//! pièces fines creusées. À leur bord, le dénivelé est nul : rien ne bâille entre les deux.
//!
//! Analogie : un correctif appliqué à la volée sur un fichier publié ; le fichier, lui, ne change pas.

use std::collections::BTreeMap;

use beta1_common::catalogue::{ReglesCrateres, Remise, TypeConstruction};
use beta1_common::crateres;
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};
use beta1_common::piste::tiles_autour;
use beta1_common::protocol::CoupuresTile;

use crate::relief::{self, COTE, Maillage, PAS, Sol, jupe, lineaire};

/// Cratères, ponts touchés et voies ferrées coupées reçus, par tile.
pub type Coupures = BTreeMap<TileId, CoupuresTile>;

/// Demi-côté d'une tile (m).
const DEMI: f32 = 500.0;

/// Cratères des neuf tiles autour de `t` : centre et rayon (m).
fn autour(coupures: &Coupures, t: TileId) -> impl Iterator<Item = (Pos, f32)> + '_ {
    let de = |v: TileId| coupures.get(&v).into_iter().flat_map(|c| &c.crateres);
    tiles_autour(t).flat_map(move |v| de(v).map(move |c| (Pos { tile: v, local: c.local }, c.rayon)))
}

/// Où des voies ferrées sont coupées dans la tile `t` (B-05).
pub fn voies(coupures: &Coupures, t: TileId) -> impl Iterator<Item = Pos> + '_ {
    coupures.get(&t).into_iter().flat_map(|c| &c.voies).map(move |&local| Pos { tile: t, local })
}

/// Pourquoi les cratères empêchent de poser au sol un élément du type `t` sur `e`, comme le serveur en
/// juge ; `None` : rien ne l'empêche.
pub fn refus(coupures: &Coupures, t: &TypeConstruction, e: &Emprise) -> Option<&'static str> {
    if t.remise == Some(Remise::Voie) {
        // Sur le ballast, où un cratère ne gêne pas : elle le comble.
        let sous = tiles_autour(e.centre.tile).any(|v| voies(coupures, v).any(|p| e.contient(p, 0.0)));
        return (!sous).then_some("Aucune voie ferrée coupée ici");
    }
    let mut proches = autour(coupures, e.centre.tile);
    if t.remise == Some(Remise::Cratere) {
        let sous = proches.any(|(p, _)| e.contient(p, 0.0));
        return (!sous).then_some("Aucun cratère à combler ici");
    }
    proches.any(|(p, rayon)| crateres::gene(t, e, p, rayon)).then_some("Cratère à combler d'abord")
}

/// Cratères qui touchent une tile.
#[derive(Debug, Clone, PartialEq)]
pub struct Trous {
    regles: ReglesCrateres,
    /// Centre (m, local à la tile) et rayon (m).
    liste: Vec<([f32; 2], f32)>,
    /// Carreaux du relief (colonne, ligne) que chacun touche, avec le rang des cratères.
    carreaux: BTreeMap<(usize, usize), Vec<usize>>,
}

/// Rang du carreau du relief où tombe la coordonnée locale `x`.
fn rang(x: f32) -> usize {
    ((x + DEMI) / PAS).floor().clamp(0.0, (COTE - 2) as f32) as usize
}

/// Pièces par côté d'un carreau creusé : 50 cm, plus grossières si les carreaux sont nombreux, pour
/// que le relief d'une tile pilonnée reste maillé d'une image à l'autre.
fn decoupe(carreaux: usize) -> usize {
    match carreaux {
        0..=800 => 8,
        801..=3000 => 4,
        3001..=12_000 => 2,
        _ => 1,
    }
}

/// Relief du niveau `niveau`, avec des jupes de `hauteur` m ; au niveau fin, les cratères `trous` y sont
/// creusés.
pub fn mailler(sol: &Sol, niveau: u8, hauteur: f32, trous: Option<&Trous>) -> Maillage {
    let Some(t) = trous.filter(|_| niveau == 0) else { return relief::mailler(sol, niveau, hauteur, |_| true) };
    let mut m = relief::mailler(sol, niveau, hauteur, |c| !t.carreaux.contains_key(&c));
    t.creuser(&mut m, sol, hauteur);
    m
}

impl Trous {
    /// Cratères de la tile `t`, ceux des voisines qui débordent compris ; `None` : aucun, ou le catalogue
    /// ne dit pas leur forme.
    pub fn new(t: TileId, coupures: &Coupures, regles: Option<&ReglesCrateres>) -> Option<Trous> {
        let mut trous = Trous { regles: *regles?, liste: Vec::new(), carreaux: BTreeMap::new() };
        let origine = Pos { tile: t, local: [0.0; 2] };
        for (pos, rayon) in autour(coupures, t) {
            let c = origine.vector_to(pos);
            let p = crateres::portee(&trous.regles, rayon);
            if c.iter().any(|x| x.abs() >= DEMI + p) {
                continue;
            }
            for j in rang(c[1] - p)..=rang(c[1] + p) {
                for i in rang(c[0] - p)..=rang(c[0] + p) {
                    trous.carreaux.entry((i, j)).or_default().push(trous.liste.len());
                }
            }
            trous.liste.push((c, rayon));
        }
        (!trous.liste.is_empty()).then_some(trous)
    }

    /// Dénivelé (m) au point local `l`.
    pub fn denivele(&self, l: [f32; 2]) -> f32 {
        self.carreaux.get(&(rang(l[0]), rang(l[1]))).map_or(0.0, |parmi| self.forme(l, parmi).0)
    }

    /// Dénivelé (m) au point local `l` sous les cratères `parmi`, et part de terre nue (0 à 1). Où deux
    /// se chevauchent, le plus creux l'emporte sur l'autre et sur son bourrelet.
    fn forme(&self, l: [f32; 2], parmi: &[usize]) -> (f32, f32) {
        let (mut creux, mut bosse, mut terre) = (0.0f32, 0.0f32, 0.0f32);
        for &(c, rayon) in parmi.iter().filter_map(|&k| self.liste.get(k)) {
            let d = (l[0] - c[0]).hypot(l[1] - c[1]);
            let z = crateres::denivele(&self.regles, rayon, d);
            (creux, bosse) = (creux.min(z), bosse.max(z));
            let p = crateres::portee(&self.regles, rayon);
            terre = terre.max(((p - d) / (p - rayon)).clamp(0.0, 1.0));
        }
        (if creux < 0.0 { creux } else { bosse }, terre)
    }

    /// Ajoute à `m` les carreaux creusés du relief `sol`, avec des jupes de `hauteur` m au bord de la
    /// tile. L'opacité d'un sommet dit au shader (`sol.wesl`) ce qu'il reste du sol d'avant : 0, terre nue.
    fn creuser(&self, m: &mut Maillage, sol: &Sol, hauteur: f32) {
        let n = decoupe(self.carreaux.len());
        let (pas, cote) = (PAS / n as f32, n as u32 + 1);
        for (&(i, j), parmi) in &self.carreaux {
            let base = m.positions.len() as u32;
            let coin = [i as f32 * PAS - DEMI, j as f32 * PAS - DEMI];
            let z = |x: f32, y: f32| sol.altitude([x, y]) + self.forme([x, y], parmi).0;
            let [r, g, b] = sol.couleurs[j * COTE + i].map(lineaire);
            for v in 0..=n {
                for u in 0..=n {
                    let (x, y) = (coin[0] + u as f32 * pas, coin[1] + v as f32 * pas);
                    let (dx, dy) = (z(x + pas, y) - z(x - pas, y), z(x, y + pas) - z(x, y - pas));
                    let l = (dx * dx + dy * dy + 4.0 * pas * pas).sqrt();
                    m.positions.push([x, y, z(x, y)]);
                    m.normales.push([-dx / l, -dy / l, 2.0 * pas / l]);
                    m.uv.push([x, y]);
                    m.couleurs.push([r, g, b, 1.0 - self.forme([x, y], parmi).1]);
                }
            }
            let k = |u: u32, v: u32| base + v * cote + u;
            let n = cote - 1;
            for v in 0..n {
                for u in 0..n {
                    let (a, c) = (k(u, v), k(u + 1, v + 1));
                    m.indices.extend_from_slice(&[a, k(u + 1, v), c, a, c, k(u, v + 1)]);
                }
            }
            // Bords de la tile, dans le même sens que ceux du relief : sud, est, nord, ouest.
            let bords: [(bool, Vec<u32>); 4] = [
                (j == 0, (0..=n).map(|u| k(u, 0)).collect()),
                (i == COTE - 2, (0..=n).map(|v| k(n, v)).collect()),
                (j == COTE - 2, (0..=n).rev().map(|u| k(u, n)).collect()),
                (i == 0, (0..=n).rev().map(|v| k(0, v)).collect()),
            ];
            for (_, bord) in bords.iter().filter(|(au_bord, _)| *au_bord) {
                jupe(m, bord, hauteur, |_| true);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::protocol::CratereVue;

    use super::*;

    pub(crate) const REGLES: ReglesCrateres = ReglesCrateres { profondeur: 0.5, levre: 0.1, etendue: 1.5, bande: 7.5 };
    const T: TileId = TileId { ix: 146, iy: 6837 };
    const EST: TileId = TileId { ix: 147, iy: 6837 };

    /// Cratères de `t` : (x, y, rayon).
    pub(crate) fn coupures(t: TileId, crateres: &[(f32, f32, f32)]) -> Coupures {
        let vue = |&(x, y, rayon): &(f32, f32, f32)| CratereVue { local: [x, y], rayon, coupe: false };
        [(
            t,
            CoupuresTile {
                tile: t,
                crateres: crateres.iter().map(vue).collect(),
                ponts: Vec::new(),
                voies: Vec::new(),
            },
        )]
        .into()
    }

    fn plat(z: f32) -> Sol {
        Sol { alt: vec![z; COTE * COTE], couleurs: vec![[100, 110, 80]; COTE * COTE] }
    }

    /// Surface du maillage vue d'en haut (m²) : ni trou, ni recouvrement ; les jupes n'y comptent pas.
    fn surface(m: &Maillage) -> f64 {
        let p = |k: u32| m.positions[k as usize].map(f64::from);
        let aire = |a: [f64; 3], b: [f64; 3], c: [f64; 3]| {
            ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
        };
        m.indices.chunks(3).map(|t| aire(p(t[0]), p(t[1]), p(t[2]))).sum()
    }

    #[test]
    fn un_trou_dans_le_relief_sans_rien_qui_baille() {
        let c = coupures(T, &[(1.0, 2.0, 3.7)]);
        let trous = Trous::new(T, &c, Some(&REGLES)).unwrap();
        let sol = plat(10.0);
        let m = mailler(&sol, 0, 30.0, Some(&trous));
        assert!((surface(&m) - 1e6).abs() < 1.0, "{}", surface(&m));
        assert_eq!([m.normales.len(), m.uv.len(), m.couleurs.len()], [m.positions.len(); 3]);
        let dessus = || m.positions.iter().filter(|p| p[2] > -10.0);
        let (bas, haut) = dessus().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[2]), b.max(p[2])));
        assert!((bas - 8.15).abs() < 0.05 && (haut - 10.37).abs() < 0.06, "de {bas} à {haut}");
        // Terre nue au fond, sol intact au-delà du bourrelet.
        let opacite = |x: f32, y: f32| {
            let k = m.positions.iter().rposition(|p| (p[0], p[1]) == (x, y)).unwrap();
            m.couleurs[k][3]
        };
        assert_eq!((opacite(1.0, 2.0), opacite(8.0, 8.0), opacite(100.0, 100.0)), (0.0, 1.0, 1.0));
        // De loin, le relief reste celui de la tile.
        assert_eq!(mailler(&sol, 1, 30.0, Some(&trous)).positions, mailler(&sol, 1, 30.0, None).positions);
    }

    #[test]
    fn une_voie_se_repare_sur_sa_coupure() {
        let c = crate::constructions::tests::catalogue();
        let type_ = |remise| TypeConstruction { remise, ..c.constructions()[1].clone() };
        let mut coupures = coupures(T, &[(0.0, 0.0, 4.0)]);
        coupures.get_mut(&T).unwrap().voies.push([0.2, 0.0]);
        let refuse = |remise, x: f32| {
            let t = type_(remise);
            refus(&coupures, &t, &Emprise::de(&t, Pos { tile: T, local: [x, 0.0] }, 0))
        };
        assert_eq!(refuse(Some(Remise::Voie), 0.0), None, "le cratère ne la gêne pas");
        assert_eq!(refuse(Some(Remise::Voie), 30.0), Some("Aucune voie ferrée coupée ici"));
        assert_eq!(refuse(None, 0.0), Some("Cratère à combler d'abord"));
        assert_eq!(refuse(None, 30.0), None);
    }

    #[test]
    fn a_cheval_sur_deux_tiles_les_bords_se_rejoignent() {
        let c = coupures(T, &[(499.0, 1.0, 3.7)]);
        let sol = plat(10.0);
        let bord = |t: TileId, x: f32| {
            let trous = Trous::new(t, &c, Some(&REGLES)).unwrap();
            let m = mailler(&sol, 0, 30.0, Some(&trous));
            assert!((surface(&m) - 1e6).abs() < 1.0);
            let mut v: Vec<[i32; 2]> = m
                .positions
                .iter()
                .filter(|p| p[0] == x && p[2] > -10.0 && p[1].abs() < 6.0)
                .map(|p| [(p[1] * 100.0).round() as i32, (p[2] * 100.0).round() as i32])
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let (ouest, est) = (bord(T, 500.0), bord(EST, -500.0));
        assert_eq!(ouest, est);
        assert!(ouest.iter().any(|p| p[1] < 900), "le trou passe d'une tile à l'autre : {ouest:?}");
        assert!(Trous::new(TileId { ix: 145, iy: 6837 }, &c, Some(&REGLES)).is_none());
        assert!(Trous::new(T, &c, None).is_none(), "sans règles au catalogue");
    }

    #[test]
    fn le_plus_creux_l_emporte() {
        let c = coupures(T, &[(0.0, 0.0, 4.0), (5.0, 0.0, 4.0)]);
        let trous = Trous::new(T, &c, Some(&REGLES)).unwrap();
        // Au bord du second, dans le premier : le creux du premier, pas le bourrelet du second.
        assert!(trous.denivele([1.0, 0.0]) < -1.5);
        assert_eq!(trous.denivele([0.0, 0.0]), -2.0);
        assert!(trous.denivele([-5.0, 0.0]) > 0.0, "le bourrelet");
        assert_eq!(trous.denivele([-20.0, 0.0]), 0.0);
        assert!([1, 800, 801, 5000, 60_000].map(decoupe).is_sorted_by(|a, b| a >= b));
    }
}
