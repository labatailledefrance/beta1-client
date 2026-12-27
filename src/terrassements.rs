//! Fossés et talus du génie vus du client (B-05), en logique pure : ceux qui façonnent une tile, les tranchées où une
//! chaussée ne tient plus, et la forme que montrent un chantier ou un fantôme.
//!
//! Le serveur n'envoie que des constructions (type, centre, cap) ; leur relief vient du catalogue, par le même code pour
//! tous ([`beta1_common::terrassement`]). Bâti, un terrassement n'a pas de modèle : il est dans le relief
//! ([`crate::crateres`]) ; son aperçu est une motte de terrain ([`motte`]).

use std::collections::BTreeMap;

use beta1_common::catalogue::TypeConstruction;
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};
use beta1_common::piste::tiles_autour;
use beta1_common::protocol::{BATIE, ConstructionVue};
use beta1_common::terrassement::{denivele, etendue};
use bevy::color::Color;

use crate::sol::{CLASSES, classe};

/// Constructions reçues, par tile.
pub type Constructions = BTreeMap<TileId, Vec<ConstructionVue>>;

/// Hauteur au-dessus du sol du tracé d'un fossé à creuser (m) : son fond ne se verrait pas.
const TRACE: f32 = 0.15;
/// Écart toléré entre deux éléments d'une même tranchée (m).
const JEU: f32 = 0.2;
/// Motte d'un aperçu : prairie laissée de chaque côté, terre sous le point le plus bas, et pas du maillage (m).
const BORD: f32 = 1.2;
const SOCLE: f32 = 0.5;
const MAILLE: f32 = 0.25;

/// Terrassements bâtis de la tile `v` : rang de leur type, et emprise.
fn de_la_tile<'a>(
    constructions: &'a Constructions,
    types: &'a [TypeConstruction],
    v: TileId,
) -> impl Iterator<Item = (u16, Emprise)> + 'a {
    constructions.get(&v).into_iter().flatten().filter(|c| c.avancement == BATIE).filter_map(move |c| {
        let t = types.get(usize::from(c.genre)).filter(|t| t.terrassement.is_some())?;
        Some((c.genre, Emprise::de(t, Pos { tile: v, local: c.local }, c.cap)))
    })
}

/// Terrassements bâtis des neuf tiles autour de `t`.
pub fn autour<'a>(
    constructions: &'a Constructions,
    types: &'a [TypeConstruction],
    t: TileId,
) -> impl Iterator<Item = (u16, Emprise)> + 'a {
    tiles_autour(t).flat_map(move |v| de_la_tile(constructions, types, v))
}

/// Tranchées des fossés bâtis, flancs des bouts compris : ceux d'une ligne, posés l'un après l'autre, n'en font
/// qu'une.
pub fn tranchees(constructions: &Constructions, types: &[TypeConstruction]) -> Vec<Emprise> {
    let mut faites: Vec<Emprise> = Vec::new();
    for (genre, e) in constructions.keys().flat_map(|v| de_la_tile(constructions, types, *v)) {
        let t = &types[usize::from(genre)];
        let Some(e) = etendue(t, &e).filter(|_| t.terrassement.is_some_and(|x| x.creuse)) else { continue };
        match faites.last_mut().and_then(|d| prolongee(d, &e).map(|p| (d, p))) {
            Some((derniere, p)) => *derniere = p,
            None => faites.push(e),
        }
    }
    faites
}

/// La tranchée `a` prolongée de `b`, si elles se suivent sur le même axe.
fn prolongee(a: &Emprise, b: &Emprise) -> Option<Emprise> {
    let [long, travers] = a.repere(b.centre);
    let meme_axe = (a.axe[0] * b.axe[0] + a.axe[1] * b.axe[1]).abs() > 0.9999;
    let se_suivent = travers.abs() < JEU && long.abs() <= a.demi[0] + b.demi[0] + JEU;
    if !meme_axe || !se_suivent || (a.demi[1] - b.demi[1]).abs() > JEU {
        return None;
    }
    let (debut, fin) = ((-a.demi[0]).min(long - b.demi[0]), a.demi[0].max(long + b.demi[0]));
    let milieu = (debut + fin) / 2.0;
    let centre = a.centre.offset([a.axe[0] * milieu, a.axe[1] * milieu]).normalized();
    Some(Emprise { centre, demi: [(fin - debut) / 2.0, a.demi[1]], ..*a })
}

/// Forme d'un terrassement à faire, dans le repère de l'élément (sa base en z = 0) : un talus à sa hauteur, un fossé en
/// tracé au ras du sol. Drapée sur les `sols` aux coins de l'emprise (avant droit, avant gauche, arrière gauche, arrière
/// droit). Sommets et triangles ; `None` : ce n'est pas un terrassement.
pub fn forme(t: &TypeConstruction, base: f32, sols: [f32; 4]) -> Option<(Vec<[f32; 3]>, Vec<u32>)> {
    let x = t.terrassement?;
    let e = Emprise::de(t, Pos { tile: TileId { ix: 0, iy: 0 }, local: [0.0; 2] }, 0);
    let bornes = |demi: f32, dehors: f32, dedans: f32| {
        let mut v = vec![-demi - dehors, dedans - demi, demi - dedans, demi + dehors];
        v.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
        v
    };
    let (long, travers) = (bornes(e.demi[0], x.flanc, 0.0), bornes(e.demi[1], 0.0, x.flanc));
    let sol = |a: f32, b: f32| {
        let (u, v) = (a / e.demi[0], b / e.demi[1]);
        let poids = [(1.0 + u) * (1.0 - v), (1.0 + u) * (1.0 + v), (1.0 - u) * (1.0 + v), (1.0 - u) * (1.0 - v)];
        poids.iter().zip(sols).map(|(p, s)| p * s).sum::<f32>() / 4.0
    };
    let mut sommets = Vec::with_capacity(long.len() * travers.len());
    for &b in &travers {
        for &a in &long {
            let z = if x.creuse { TRACE } else { denivele(t, &e, e.centre.offset([a, b])) };
            sommets.push([a, b, sol(a, b) - base + z]);
        }
    }
    let n = long.len() as u32;
    let mut triangles = Vec::new();
    for v in 0..travers.len() as u32 - 1 {
        for u in 0..n - 1 {
            let k = v * n + u;
            triangles.extend_from_slice(&[k, k + 1, k + n + 1, k, k + n + 1, k + n]);
        }
    }
    Some((sommets, triangles))
}

/// Maillage d'une motte de terrain.
#[derive(Debug, Default, Clone)]
pub struct Motte {
    /// Sommets (m) : +X le long du terrassement, le sol d'avant en z = 0.
    pub positions: Vec<[f32; 3]>,
    pub normales: Vec<[f32; 3]>,
    /// Teintes linéaires.
    pub teintes: Vec<[f32; 4]>,
    pub triangles: Vec<u32>,
}

impl Motte {
    /// Ajoute un sommet, son grain tiré de son rang.
    fn sommet(&mut self, p: [f32; 3], normale: [f32; 3], nature: u8, eclat: f32) {
        let tirage = ((self.positions.len() as u32).wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0;
        let [r, v, b] = CLASSES[usize::from(nature)].teinte;
        let (c, k) = (Color::srgb_u8(r, v, b).to_linear(), eclat * (0.8 + 0.4 * tirage));
        self.positions.push(p);
        self.normales.push(normale);
        self.teintes.push([c.red * k, c.green * k, c.blue * k, 1.0]);
    }

    /// Paroi sous le bord `dessus`, parcouru dans le sens direct vu du ciel, jusqu'à la hauteur `fond`.
    fn paroi(&mut self, dessus: impl Iterator<Item = [f32; 3]>, normale: [f32; 3], fond: f32) {
        let debut = self.positions.len() as u32;
        for [x, y, z] in dessus {
            self.sommet([x, y, z], normale, classe::TERRE, 0.7);
            self.sommet([x, y, fond], normale, classe::TERRE, 0.45);
        }
        for haut in (debut..self.positions.len() as u32 - 2).step_by(2) {
            self.triangles.extend_from_slice(&[haut + 1, haut + 3, haut + 2, haut + 1, haut + 2, haut]);
        }
    }
}

/// Un terrassement bâti, taillé dans le terrain avec un peu de ce qui l'entoure, et coupé à ses deux bouts : on en voit le
/// profil. `None` : ce n'est pas un terrassement.
pub fn motte(t: &TypeConstruction) -> Option<Motte> {
    let x = t.terrassement?;
    let e = Emprise::de(t, Pos { tile: TileId { ix: 0, iy: 0 }, local: [0.0; 2] }, 0);
    let demi = [e.demi[0], e.demi[1] + BORD];
    let fond = if x.creuse { -t.hauteur - SOCLE } else { -SOCLE };
    let profil = |b: f32| denivele(t, &e, e.centre.offset([0.0, b]));
    let [n, m] = demi.map(|d| (2.0 * d / MAILLE).ceil() as u32);
    let point = |i: u32, j: u32| {
        let a = demi[0] * (2.0 * i as f32 / n as f32 - 1.0);
        let b = demi[1] * (2.0 * j as f32 / m as f32 - 1.0);
        [a, b, profil(b)]
    };
    let mut motte = Motte::default();
    for j in 0..=m {
        for i in 0..=n {
            let p = point(i, j);
            let pente = (profil(p[1] + MAILLE) - profil(p[1] - MAILLE)) / (2.0 * MAILLE);
            let k = pente.hypot(1.0).recip();
            let nature = if p[1].abs() < e.demi[1] { classe::TERRE } else { classe::PRAIRIE };
            motte.sommet(p, [0.0, -pente * k, k], nature, 1.0);
        }
    }
    for (i, j) in (0..m).flat_map(|j| (0..n).map(move |i| (i, j))) {
        let k = j * (n + 1) + i;
        motte.triangles.extend_from_slice(&[k, k + 1, k + n + 2, k, k + n + 2, k + n + 1]);
    }
    motte.paroi((0..=n).map(|i| point(i, 0)), [0.0, -1.0, 0.0], fond);
    motte.paroi((0..=m).map(|j| point(n, j)), [1.0, 0.0, 0.0], fond);
    motte.paroi((0..=n).rev().map(|i| point(i, m)), [0.0, 1.0, 0.0], fond);
    motte.paroi((0..=m).rev().map(|j| point(0, j)), [-1.0, 0.0, 0.0], fond);
    Some(motte)
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::catalogue::Terrassement;
    use beta1_common::protocol::INTACTE;

    use super::*;

    const T: TileId = TileId { ix: 146, iy: 6837 };

    /// Fossé (0) et talus (1) de 4 × 4 m, deux de profondeur ou de haut, des flancs d'un mètre ; mur (2).
    pub(crate) fn types() -> Vec<TypeConstruction> {
        let mur = crate::constructions::tests::catalogue().constructions()[2].clone();
        let terre = |id: &str, creuse| TypeConstruction {
            id: id.into(),
            longueur: 4.0,
            largeur: 4.0,
            hauteur: 2.0,
            terrassement: Some(Terrassement { creuse, flanc: 1.0 }),
            ..mur.clone()
        };
        vec![terre("fosse", true), terre("levee", false), mur]
    }

    /// Constructions de la tile `t` : (type, x, y, cap, avancement).
    pub(crate) fn posees(t: TileId, l: &[(u16, f32, f32, u8, u8)]) -> Constructions {
        let vue = |(k, &(genre, x, y, cap, avancement)): (usize, &(u16, f32, f32, u8, u8))| ConstructionVue {
            numero: k as u32,
            genre,
            local: [x, y],
            cap,
            niveau: 0,
            avancement,
            drapeaux: 0,
            vie: INTACTE,
        };
        [(t, l.iter().enumerate().map(vue).collect())].into()
    }

    #[test]
    fn les_seuls_terrassements_batis_faconnent_le_relief() {
        let types = types();
        let c = posees(
            T,
            &[(0, 0.0, 0.0, 0, BATIE), (1, 20.0, 0.0, 0, 100), (2, 40.0, 0.0, 0, BATIE), (9, 0.0, 9.0, 0, BATIE)],
        );
        let vus = |t| autour(&c, &types, t).map(|x| x.0).collect::<Vec<u16>>();
        assert_eq!(vus(T), [0], "ni le chantier, ni le mur, ni un type inconnu");
        assert_eq!(vus(TileId { ix: 147, iy: 6838 }), [0], "vu des tiles voisines");
        assert!(vus(TileId { ix: 148, iy: 6837 }).is_empty());
    }

    #[test]
    fn une_ligne_de_fosses_est_une_seule_tranchee() {
        let types = types();
        // Trois fossés au nord l'un de l'autre, un quatrième à l'écart, un talus.
        let ligne = [0.0, 4.0, 8.0].map(|y| (0, 0.0, y, 64, BATIE));
        let c = posees(T, &[&ligne[..], &[(0, 30.0, 8.0, 64, BATIE), (1, 0.0, 12.0, 64, BATIE)]].concat());
        let t = tranchees(&c, &types);
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[0].centre.distance(Pos { tile: T, local: [0.0, 4.0] }) < 1e-3);
        assert!((t[0].demi[0] - 7.0).abs() < 1e-3 && t[0].demi[1] == 2.0, "{:?}", t[0].demi);
        // En travers l'un de l'autre, ils ne se prolongent pas.
        let croix = posees(T, &[(0, 0.0, 0.0, 0, BATIE), (0, 4.0, 0.0, 64, BATIE)]);
        assert_eq!(tranchees(&croix, &types).len(), 2);
    }

    #[test]
    fn une_motte_montre_le_profil() {
        let types = types();
        let bornes = |m: &Motte| {
            let z = || m.positions.iter().map(|p| p[2]);
            (z().fold(f32::MAX, f32::min), z().fold(f32::MIN, f32::max))
        };
        let (fosse, levee) = (motte(&types[0]).unwrap(), motte(&types[1]).unwrap());
        assert_eq!((bornes(&fosse), bornes(&levee)), ((-2.0 - SOCLE, 0.0), (-SOCLE, 2.0)));
        assert!(motte(&types[2]).is_none());
        for m in [&fosse, &levee] {
            let p = |k: u32| bevy::math::Vec3::from(m.positions[k as usize]);
            for t in m.triangles.as_chunks::<3>().0 {
                let dehors = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
                assert!(dehors.length() > 0.0, "triangle plat : {t:?}");
                assert!(t.iter().all(|&k| dehors.dot(m.normales[k as usize].into()) > 0.0), "tourné vers le dedans");
            }
            // De la terre au milieu, de l'herbe au bord : plus verte que rouge.
            let verte = |k: usize| m.teintes[k][1] > m.teintes[k][0];
            let milieu = m.positions.iter().position(|p| p[1].abs() < 0.2).unwrap();
            assert!(verte(0) && !verte(milieu));
        }
    }

    #[test]
    fn la_forme_suit_la_pente() {
        let types = types();
        // Le sol monte d'un mètre vers l'avant ; la base est au plus haut des coins.
        let (p, i) = forme(&types[1], 11.0, [11.0, 11.0, 10.0, 10.0]).unwrap();
        assert_eq!((p.len(), i.len()), (16, 54));
        let haut = p.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!((haut - 2.0).abs() < 1e-3, "la crête, à deux mètres au-dessus de l'avant : {haut}");
        let (p, _) = forme(&types[0], 10.0, [10.0; 4]).unwrap();
        assert!(p.iter().all(|p| (p[2] - TRACE).abs() < 1e-3), "un fossé se trace au ras du sol");
        assert!(forme(&types[2], 0.0, [0.0; 4]).is_none());
    }
}
