//! Fossés et talus du génie vus du client (B-05), en logique pure : ceux qui façonnent une tile, les tranchées où une
//! chaussée ne tient plus, et la forme que montrent un chantier ou un fantôme.
//!
//! Le serveur n'envoie que des constructions (type, centre, cap) ; leur relief vient du catalogue, par le même code pour
//! tous ([`beta1_common::terrassement`]). Bâti, un terrassement n'a pas de modèle : il est dans le relief
//! ([`crate::crateres`]).

use std::collections::BTreeMap;

use beta1_common::catalogue::TypeConstruction;
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};
use beta1_common::piste::tiles_autour;
use beta1_common::protocol::{BATIE, ConstructionVue};
use beta1_common::terrassement::{denivele, etendue};

/// Constructions reçues, par tile.
pub type Constructions = BTreeMap<TileId, Vec<ConstructionVue>>;

/// Hauteur au-dessus du sol du tracé d'un fossé à creuser (m) : son fond ne se verrait pas.
const TRACE: f32 = 0.15;
/// Écart toléré entre deux éléments d'une même tranchée (m).
const JEU: f32 = 0.2;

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
