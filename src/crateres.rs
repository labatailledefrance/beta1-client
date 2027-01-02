//! Cratères des explosions au sol, vus du client (B-05), en logique pure : le trou creusé dans le
//! relief proche, ce qu'on ne peut pas y bâtir ; et, dans le même relief, les fossés et les talus du
//! génie ([`crate::terrassements`]), et le sol aplani sous une piste sommaire ou un emplacement d'avion
//! ([`Tablier::plafond`]).
//!
//! Le serveur n'envoie que le centre et le rayon de chaque cratère ; sa forme vient des règles du
//! catalogue, par le même code que lui ([`beta1_common::crateres`]). Le relief est une grille de 4 m,
//! trop lâche pour un trou d'obus : les carreaux qu'un cratère ou un fossé touche en sortent,
//! remplacés par des pièces fines façonnées. À leur bord, le dénivelé est nul : rien ne bâille entre
//! les deux.
//!
//! Analogie : un correctif appliqué à la volée sur un fichier publié ; le fichier, lui, ne change pas.

use std::collections::BTreeMap;
use std::f32::consts::SQRT_2;

use beta1_common::catalogue::{ReglesCrateres, Remise, TypeConstruction};
use beta1_common::crateres;
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};
use beta1_common::piste::tiles_autour;
use beta1_common::protocol::CoupuresTile;
use beta1_common::terrassement;

use crate::relief::{self, COTE, Maillage, PAS, Sol, jupe, lineaire};
use crate::tabliers::Tablier;
use crate::terrassements::{self, Constructions};

/// Cratères, ponts touchés et voies ferrées coupées reçus, par tile.
pub type Coupures = BTreeMap<TileId, CoupuresTile>;

/// Demi-côté d'une tile (m).
const DEMI: f32 = beta1_common::geo::TILE_SIZE / 2.0;
/// Dénivelé (m) d'un terrassement, ou de ce qu'on a retiré sous une plaque, au-delà duquel il ne reste que de la terre nue.
const NU: f32 = 0.25;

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

/// Un carreau du relief : sa colonne, sa ligne.
type Carreau = (usize, usize);

/// Cratères et terrassements qui touchent une tile.
#[derive(Debug, Clone, PartialEq)]
pub struct Trous {
    tile: TileId,
    regles: Option<ReglesCrateres>,
    /// Cratères : centre (m, local à la tile) et rayon (m).
    liste: Vec<([f32; 2], f32)>,
    /// Types des terrassements, par rang dans le catalogue.
    types: BTreeMap<u16, TypeConstruction>,
    /// Terrassements : rang de leur type, et emprise.
    terres: Vec<(u16, Emprise)>,
    /// Plaques sous lesquelles le sol est aplani.
    plaques: Vec<Tablier>,
    /// Carreaux du relief touchés, et par quoi.
    carreaux: BTreeMap<Carreau, Parmi>,
}

/// Ce qui touche un carreau du relief : rangs des cratères, des terrassements, et des plaques.
#[derive(Debug, Clone, Default, PartialEq)]
struct Parmi {
    crateres: Vec<usize>,
    terres: Vec<usize>,
    plaques: Vec<usize>,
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

/// Relief du niveau `niveau`, avec des jupes de `hauteur` m, sans les carreaux que `garde` écarte ; au niveau fin, les
/// `trous` y sont façonnés.
pub fn mailler(
    sol: &Sol,
    niveau: u8,
    hauteur: f32,
    trous: Option<&Trous>,
    garde: impl Fn(Carreau) -> bool,
) -> Maillage {
    let Some(t) = trous.filter(|_| niveau == 0) else { return relief::mailler(sol, niveau, hauteur, garde) };
    let mut m = relief::mailler(sol, niveau, hauteur, |c| garde(c) && !t.carreaux.contains_key(&c));
    t.creuser(&mut m, sol, hauteur);
    m
}

/// Plaques que le relief de la tile `tile` pourrait traverser, vu de loin : à moins d'un de ses plus grands carreaux.
pub fn plaques_proches(plaques: &[Tablier], tile: TileId) -> Vec<Tablier> {
    let marge = PAS * relief::saut(u8::MAX) as f32 * SQRT_2;
    let proche = |x: &&Tablier| {
        let (c, e) = (Pos { tile, local: [0.0; 2] }.vector_to(x.emprise.centre), x.etendue());
        x.au_sol && (0..2).all(|k| c[k].abs() < DEMI + e[k] + marge)
    };
    plaques.iter().filter(proche).copied().collect()
}

/// Le relief de la tile `tile` à maillage lâche (`niveau` 1 et plus), ses nœuds passés sous les `plaques` : ceux des
/// carreaux que touche une plaque sont sous son plan, et les triangles entre eux aussi. `None` : rien ne la traverse.
pub fn abaisser(tile: TileId, sol: &Sol, niveau: u8, plaques: &[Tablier]) -> Option<Sol> {
    if niveau == 0 {
        return None;
    }
    let s = relief::saut(niveau);
    let pas = PAS * s as f32;
    let marge = pas * SQRT_2;
    let mut bas: Vec<(usize, f32)> = Vec::new();
    for x in plaques {
        let (c, e) = (Pos { tile, local: [0.0; 2] }.vector_to(x.emprise.centre), x.etendue());
        let rangs = |k: usize| {
            let [de, a] = [-1.0, 1.0].map(|cote| (c[k] + cote * (e[k] + marge * SQRT_2) + DEMI) / pas);
            de.ceil().max(0.0) as usize..=a.floor().clamp(0.0, ((COTE - 1) / s) as f32) as usize
        };
        for (i, j) in rangs(1).flat_map(|j| rangs(0).map(move |i| (i, j))) {
            let k = j * s * COTE + i * s;
            let l = [i as f32 * pas - DEMI, j as f32 * pas - DEMI];
            bas.extend(x.plan(Pos { tile, local: l }, marge).filter(|z| sol.alt[k] > *z).map(|z| (k, z)));
        }
    }
    (!bas.is_empty()).then(|| {
        let mut sol = sol.clone();
        for (k, z) in bas {
            sol.alt[k] = sol.alt[k].min(z);
        }
        sol
    })
}

impl Trous {
    /// Une tile au relief intact.
    pub fn new(tile: TileId) -> Trous {
        let (types, carreaux) = (BTreeMap::new(), BTreeMap::new());
        Trous { tile, regles: None, liste: Vec::new(), types, terres: Vec::new(), plaques: Vec::new(), carreaux }
    }

    /// Avec ses cratères, ceux des voisines qui débordent compris ; aucun si le catalogue ne dit pas leur
    /// forme.
    pub fn crateres(mut self, coupures: &Coupures, regles: Option<&ReglesCrateres>) -> Trous {
        self.regles = regles.copied();
        let Some(r) = self.regles else { return self };
        for (pos, rayon) in autour(coupures, self.tile) {
            let p = crateres::portee(&r, rayon);
            let Some((c, touches)) = self.touches(pos, [p; 2]) else { continue };
            for ij in touches {
                self.carreaux.entry(ij).or_default().crateres.push(self.liste.len());
            }
            self.liste.push((c, rayon));
        }
        self
    }

    /// Avec ses terrassements bâtis, ceux des voisines qui débordent compris.
    pub fn terrassements(mut self, constructions: &Constructions, types: &[TypeConstruction]) -> Trous {
        for (genre, e) in terrassements::autour(constructions, types, self.tile) {
            let Some((t, x)) = types.get(usize::from(genre)).and_then(|t| Some((t, terrassement::etendue(t, &e)?)))
            else {
                continue;
            };
            let ([ax, ay], [l, w]) = (x.axe.map(f32::abs), x.demi);
            let Some((_, touches)) = self.touches(e.centre, [ax * l + ay * w, ay * l + ax * w]) else { continue };
            for ij in touches {
                self.carreaux.entry(ij).or_default().terres.push(self.terres.len());
            }
            self.terres.push((genre, e));
            self.types.entry(genre).or_insert_with(|| t.clone());
        }
        self
    }

    /// Avec le relief `sol` aplani sous celles des `plaques` qu'il traverse : les seuls carreaux où il dépasse.
    pub fn aplani(mut self, plaques: &[Tablier], sol: &Sol) -> Trous {
        let pas = PAS / decoupe(0) as f32;
        for x in plaques {
            let Some((_, touches)) = self.touches(x.emprise.centre, x.etendue()) else { continue };
            let depasse = |&(i, j): &Carreau| {
                (0..=decoupe(0)).flat_map(|v| (0..=decoupe(0)).map(move |u| (u, v))).any(|(u, v)| {
                    let l = [i as f32 * PAS - DEMI + u as f32 * pas, j as f32 * PAS - DEMI + v as f32 * pas];
                    x.plafond(Pos { tile: self.tile, local: l }).is_some_and(|z| sol.altitude(l) > z)
                })
            };
            let hauts: Vec<Carreau> = touches.into_iter().filter(depasse).collect();
            if hauts.is_empty() {
                continue;
            }
            for ij in hauts {
                self.carreaux.entry(ij).or_default().plaques.push(self.plaques.len());
            }
            self.plaques.push(*x);
        }
        self
    }

    /// `None` : rien ne touche la tile.
    pub fn utiles(self) -> Option<Trous> {
        (!self.carreaux.is_empty()).then_some(self)
    }

    /// Place dans la tile de ce qui est centré en `p` et s'étend de `demi` (m) de chaque côté, et les carreaux
    /// qu'il touche ; `None` : il est hors de la tile.
    fn touches(&self, p: Pos, demi: [f32; 2]) -> Option<([f32; 2], Vec<Carreau>)> {
        let c = Pos { tile: self.tile, local: [0.0; 2] }.vector_to(p);
        if (0..2).any(|k| c[k].abs() >= DEMI + demi[k]) {
            return None;
        }
        let rangs = |k: usize| rang(c[k] - demi[k])..=rang(c[k] + demi[k]);
        Some((c, rangs(1).flat_map(|j| rangs(0).map(move |i| (i, j))).collect()))
    }

    /// Dénivelé (m) au point local `l`, où le relief d'avant est à `sol` m.
    pub fn denivele(&self, l: [f32; 2], sol: f32) -> f32 {
        self.carreaux.get(&(rang(l[0]), rang(l[1]))).map_or(0.0, |parmi| self.forme(l, sol, parmi).0)
    }

    /// Un fossé ou un talus a remué la terre au point local `l`.
    pub fn remuee(&self, l: [f32; 2]) -> bool {
        let p = Pos { tile: self.tile, local: l };
        let sous = self.carreaux.get(&(rang(l[0]), rang(l[1]))).into_iter().flat_map(|x| &x.terres);
        sous.filter_map(|&k| self.terres.get(k))
            .any(|(genre, e)| self.types.get(genre).is_some_and(|t| terrassement::denivele(t, e, p) != 0.0))
    }

    /// Dénivelé (m) au point local `l`, à `sol` m avant, sous ce qui le touche, `parmi`, et part de terre nue (0 à 1). Où
    /// deux se chevauchent, le plus creux l'emporte sur l'autre et sur son bourrelet, un fossé sur un talus ; sous une
    /// plaque, rien ne dépasse.
    fn forme(&self, l: [f32; 2], sol: f32, parmi: &Parmi) -> (f32, f32) {
        let (mut creux, mut bosse, mut terre) = (0.0f32, 0.0f32, 0.0f32);
        let crateres = parmi.crateres.iter().filter_map(|&k| Some((self.liste.get(k)?, self.regles?)));
        for (&(c, rayon), r) in crateres {
            let d = (l[0] - c[0]).hypot(l[1] - c[1]);
            let z = crateres::denivele(&r, rayon, d);
            (creux, bosse) = (creux.min(z), bosse.max(z));
            let p = crateres::portee(&r, rayon);
            terre = terre.max(((p - d) / (p - rayon)).clamp(0.0, 1.0));
        }
        for (genre, e) in parmi.terres.iter().filter_map(|&k| self.terres.get(k)) {
            let Some(t) = self.types.get(genre) else { continue };
            let z = terrassement::denivele(t, e, Pos { tile: self.tile, local: l });
            (creux, bosse) = (creux.min(z), bosse.max(z));
            terre = terre.max((z.abs() / NU).min(1.0));
        }
        let mut z = if creux < 0.0 { creux } else { bosse };
        for x in parmi.plaques.iter().filter_map(|&k| self.plaques.get(k)) {
            let Some(trop) = x.plafond(Pos { tile: self.tile, local: l }).map(|haut| sol + z - haut) else { continue };
            if trop > 0.0 {
                z -= trop;
                terre = terre.max((trop / NU).min(1.0));
            }
        }
        (z, terre)
    }

    /// Ajoute à `m` les carreaux creusés du relief `sol`, avec des jupes de `hauteur` m au bord de la
    /// tile. L'opacité d'un sommet dit au shader (`sol.wesl`) ce qu'il reste du sol d'avant : 0, terre nue.
    fn creuser(&self, m: &mut Maillage, sol: &Sol, hauteur: f32) {
        let n = decoupe(self.carreaux.len());
        let (pas, cote) = (PAS / n as f32, n as u32 + 1);
        for (&(i, j), parmi) in &self.carreaux {
            let base = m.positions.len() as u32;
            let coin = [i as f32 * PAS - DEMI, j as f32 * PAS - DEMI];
            let avant = |x: f32, y: f32| sol.altitude([x, y]);
            let z = |x: f32, y: f32| avant(x, y) + self.forme([x, y], avant(x, y), parmi).0;
            let [r, g, b] = sol.couleurs[j * COTE + i].map(lineaire);
            for v in 0..=n {
                for u in 0..=n {
                    let (x, y) = (coin[0] + u as f32 * pas, coin[1] + v as f32 * pas);
                    let (dx, dy) = (z(x + pas, y) - z(x - pas, y), z(x, y + pas) - z(x, y - pas));
                    let l = (dx * dx + dy * dy + 4.0 * pas * pas).sqrt();
                    m.positions.push([x, y, z(x, y)]);
                    m.normales.push([-dx / l, -dy / l, 2.0 * pas / l]);
                    m.uv.push([x, y]);
                    m.couleurs.push([r, g, b, 1.0 - self.forme([x, y], avant(x, y), parmi).1]);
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
    use bevy::math::Vec3;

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
                epaves_degagees: Vec::new(),
                barrages: Vec::new(),
            },
        )]
        .into()
    }

    fn trous(t: TileId, c: &Coupures) -> Option<Trous> {
        Trous::new(t).crateres(c, Some(&REGLES)).utiles()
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
        let trous = trous(T, &c).unwrap();
        let sol = plat(10.0);
        let m = mailler(&sol, 0, 30.0, Some(&trous), |_| true);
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
        assert_eq!(
            mailler(&sol, 1, 30.0, Some(&trous), |_| true).positions,
            mailler(&sol, 1, 30.0, None, |_| true).positions
        );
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
            let trous = trous(t, &c).unwrap();
            let m = mailler(&sol, 0, 30.0, Some(&trous), |_| true);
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
        assert!(trous(TileId { ix: 145, iy: 6837 }, &c).is_none());
        assert!(Trous::new(T).crateres(&c, None).utiles().is_none(), "sans règles au catalogue");
    }

    #[test]
    fn le_plus_creux_l_emporte() {
        let c = coupures(T, &[(0.0, 0.0, 4.0), (5.0, 0.0, 4.0)]);
        let trous = trous(T, &c).unwrap();
        // Au bord du second, dans le premier : le creux du premier, pas le bourrelet du second.
        assert!(trous.denivele([1.0, 0.0], 10.0) < -1.5);
        assert_eq!(trous.denivele([0.0, 0.0], 10.0), -2.0);
        assert!(trous.denivele([-5.0, 0.0], 10.0) > 0.0, "le bourrelet");
        assert_eq!(trous.denivele([-20.0, 0.0], 10.0), 0.0);
        assert!([1, 800, 801, 5000, 60_000].map(decoupe).is_sorted_by(|a, b| a >= b));
    }

    #[test]
    fn un_fosse_et_un_talus_dans_le_relief() {
        use crate::terrassements::tests::{posees, types};
        let types = types();
        // Une ligne de fossés vers le nord, à cheval sur la tile du nord ; un talus à l'écart.
        let ligne: Vec<_> = (0..4).map(|k| (0, 1.0, 487.0 + 4.0 * k as f32, 64, 255)).collect();
        let c = posees(T, &[&ligne[..], &[(1, -40.0, 0.0, 0, 255)]].concat());
        let faconne = |t: TileId| Trous::new(t).terrassements(&c, &types).utiles();
        let t = faconne(T).unwrap();
        for (l, z) in [
            ([1.0, 489.0], -2.0),
            ([1.0, 485.5], -2.0),
            ([2.0, 489.0], -2.0),
            ([2.5, 489.0], -1.0),
            ([3.0, 489.0], 0.0),
            ([-40.0, 0.0], 2.0),
            ([-40.0, 1.5], 1.0),
        ] {
            assert!((t.denivele(l, 10.0) - z).abs() < 1e-3, "{l:?} : {} pour {z}", t.denivele(l, 10.0));
        }
        let sol = plat(10.0);
        let m = mailler(&sol, 0, 30.0, Some(&t), |_| true);
        assert!((surface(&m) - 1e6).abs() < 1.0, "ni trou ni recouvrement : {}", surface(&m));
        // La ligne se prolonge dans la tile du nord, au même fond.
        let nord = faconne(TileId { ix: 146, iy: 6838 }).unwrap();
        assert_eq!((nord.denivele([1.0, -500.0], 10.0), t.denivele([1.0, 500.0], 10.0)), (-2.0, -2.0));
        assert!(faconne(TileId { ix: 145, iy: 6837 }).is_none());
    }

    #[test]
    fn de_loin_non_plus_rien_ne_traverse_une_plaque() {
        let ici = Pos { tile: T, local: [93.0, -61.0] };
        let emprise = Emprise::new(ici, 20, 60.0, 50.0);
        let plaque = Tablier { emprise, base: 11.0, pente: 0.03, hauteur: 0.06, rampe: 0.0, au_sol: true };
        // Des sillons de deux mètres : la plaque en coupe les crêtes.
        let mut sol = plat(10.0);
        for (k, z) in sol.alt.iter_mut().enumerate() {
            *z += ((k % COTE) as f32 * 0.9).sin() + ((k / COTE) as f32 * 0.7).cos();
        }
        let proches = plaques_proches(&[plaque], T);
        assert_eq!(proches, [plaque]);
        for niveau in 1..4 {
            let abaisse = abaisser(T, &sol, niveau, &proches).unwrap();
            let m = mailler(&abaisse, niveau, 30.0, None, |_| true);
            // Chaque triangle, en quinze points.
            let p = |k: u32| Vec3::from(m.positions[k as usize]);
            for t in m.indices.chunks(3).map(|t| [p(t[0]), p(t[1]), p(t[2])]) {
                for (a, b) in (0..=4).flat_map(|a| (0..=4 - a).map(move |b| (a as f32 / 4.0, b as f32 / 4.0))) {
                    let q = t[0] * a + t[1] * b + t[2] * (1.0 - a - b);
                    if let Some(z) = plaque.altitude(Pos { tile: T, local: [q.x, q.y] }) {
                        assert!(q.z < z, "niveau {niveau} : le relief à {} sur la plaque à {z}, en {q}", q.z);
                    }
                }
            }
            let loin = |s: &Sol| s.altitude([-300.0, 300.0]);
            assert_eq!(loin(&abaisse), loin(&sol), "intact plus loin");
        }
        assert!(abaisser(T, &sol, 0, &proches).is_none(), "de près, le relief est façonné");
        assert!(abaisser(T, &plat(5.0), 1, &proches).is_none(), "tout est déjà dessous");
        // La tile voisine s'abaisse aussi si la plaque est près de son bord ; pas une autre.
        let au_bord = Tablier { emprise: Emprise { centre: ici.offset([370.0, 0.0]), ..emprise }, ..plaque };
        assert_eq!([T, EST].map(|t| plaques_proches(&[au_bord], t).len()), [1, 1]);
        assert!(plaques_proches(&[plaque], EST).is_empty());
        assert!(plaques_proches(&[Tablier { au_sol: false, ..plaque }], T).is_empty(), "un pont passe au-dessus");
    }

    #[test]
    fn aucune_bosse_ne_traverse_une_plaque() {
        let ici = Pos { tile: T, local: [101.0, -57.0] };
        // De biais, sur une bosse d'un mètre large de vingt, sous son milieu : ses coins sont sur le plat.
        let emprise = Emprise::new(ici, 20, 60.0, 30.0);
        let plaque = Tablier { emprise, base: 10.0, pente: 0.0, hauteur: 0.06, rampe: 0.0, au_sol: true };
        let mut sol = plat(10.0);
        for (k, z) in sol.alt.iter_mut().enumerate() {
            let l = [(k % COTE) as f32 * PAS - DEMI, (k / COTE) as f32 * PAS - DEMI];
            let d = (l[0] - ici.local[0]).hypot(l[1] - ici.local[1]);
            *z += (1.0 - d / 20.0).max(0.0);
        }
        let trous = Trous::new(T).aplani(&[plaque], &sol).utiles().unwrap();
        let m = mailler(&sol, 0, 30.0, Some(&trous), |_| true);
        assert!((surface(&m) - 1e6).abs() < 1.0, "ni trou ni recouvrement : {}", surface(&m));
        let sous = |p: &[f32; 3]| emprise.contient(Pos { tile: T, local: [p[0], p[1]] }, 0.0);
        // Les sommets dessinés : le relief garde ceux des carreaux qu'il a cédés, sans triangle.
        let dessines = m.indices.iter().map(|&k| m.positions[k as usize]);
        let haut = dessines.filter(sous).map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!((10.0..10.03).contains(&haut), "rien ne dépasse de l'épaisseur de la plaque : {haut}");
        assert_eq!(trous.denivele([ici.local[0] + 200.0, ici.local[1]], 10.0), 0.0, "intact plus loin");
        // Sur un sol plat, au niveau de la plaque ou plus bas, il n'y a rien à reprendre.
        assert!([9.0, 10.0].into_iter().all(|z| Trous::new(T).aplani(&[plaque], &plat(z)).utiles().is_none()));
    }
}
