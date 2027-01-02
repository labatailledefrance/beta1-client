//! Mobilisation (A-18) : lever une formation de civils parmi les colons.
//!
//! La fiche d'un logement propose les formations que le catalogue dit civiles ; l'ordre attend ensuite un
//! clic, là où elles se rassemblent. Le serveur choisit les colons, les plus proches de ce point ; s'il n'y en
//! a pas assez à portée, personne ne sort, et le curseur le dit avant le clic.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, IdFormation};
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::Consigne;

use crate::colons::Logements;
use crate::state::ClientState;
use crate::terrain::Terrain;
use crate::textes::Textes;

/// Le client mesure du milieu des logements, le serveur de leur porte (m) : un écart en faveur du clic, que le
/// serveur jugera.
const MARGE: f32 = 30.0;
/// Demi-côté d'une tile (m).
const DEMI: f32 = beta1_common::geo::TILE_SIZE / 2.0;

/// Une formation qu'on lève parmi les colons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Levable {
    /// Son modèle (indice dans les formations du catalogue).
    pub modele: u16,
    /// Son nom, et ce qu'il lui faut de colons : « Groupe de milice (10) ».
    pub nom: String,
}

/// Formations civiles du catalogue, les plus petites d'abord.
pub fn levables(c: &Catalogue, textes: &Textes) -> Vec<Levable> {
    let civiles = (0..c.formations().len() as u16).filter(|m| c.civile(IdFormation(*m)));
    let mut v: Vec<(u32, u16)> = civiles.map(|m| (c.effectif(IdFormation(m)), m)).collect();
    v.sort_unstable();
    let levable = |(effectif, modele): (u32, u16)| {
        let id = &c.formations()[usize::from(modele)].id;
        Levable { modele, nom: format!("{} ({effectif})", textes.texte(&format!("formation-{id}"))) }
    };
    v.into_iter().map(levable).collect()
}

/// Distance de `p` au point le plus proche de la tile `t` (m).
fn distance(p: Pos, t: TileId) -> f32 {
    let d = Pos { tile: t, local: [0.0; 2] }.vector_to(p).map(|x| (x.abs() - DEMI).max(0.0));
    d[0].hypot(d[1])
}

/// Colons logés à `rayon` m au plus de `p` ; `toits` dit où sont ceux d'une tile dont les bâtiments sont
/// chargés, et d'une autre à portée, tous comptent.
fn autour(
    habitants: &BTreeMap<TileId, Logements>,
    p: Pos,
    rayon: f32,
    toits: impl Fn(TileId, &Logements) -> Option<Vec<(Pos, u32)>>,
) -> u32 {
    let proches = habitants.iter().filter(|(t, _)| t.zone() == p.tile.zone() && distance(p, **t) <= rayon);
    let de = |(t, l): (&TileId, &Logements)| match toits(*t, l) {
        Some(v) => v.iter().filter(|(q, _)| q.distance(p) <= rayon).map(|x| x.1).sum::<u32>(),
        None => l.iter().map(|x| x.1).sum(),
    };
    proches.map(de).sum()
}

/// Pourquoi la formation `modele` ne se lèverait pas autour de `p` ; `None` : rien ne s'y oppose, vu d'ici.
pub fn refus(state: &ClientState, terrain: &Terrain, modele: u16, p: Pos) -> Option<&'static str> {
    let c = state.catalogue.as_ref()?;
    let rayon = c.colons()?.rayon + MARGE;
    let toits = |t: TileId, l: &Logements| {
        terrain.bati_charge(t).then(|| terrain.toits(t, l).into_iter().map(|(q, _, n)| (q, n)).collect())
    };
    (autour(&state.habitants, p.normalized(), rayon, toits) < c.effectif(IdFormation(modele)))
        .then_some("Pas assez de colons logés autour de ce point")
}

/// L'ordre : `modele` se lève, et se rassemble en `zone` ; il ne s'adresse à aucune unité.
pub fn ordre(modele: u16, zone: Pos) -> (Vec<u32>, Consigne) {
    (Vec::new(), Consigne::Mobiliser { zone, modele })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, contenu};
    use beta1_common::catalogue::{Echelon, ElementFormation, IdUnite, TypeFormation};

    #[test]
    fn colons_a_portee() {
        let ici = BREST.normalized();
        let voisine = TileId { ix: ici.tile.ix + 1, iy: ici.tile.iy };
        let loin = TileId { ix: ici.tile.ix + 5, iy: ici.tile.iy };
        let h = BTreeMap::from([(ici.tile, vec![(3, 5), (9, 4)]), (voisine, vec![(1, 7)]), (loin, vec![(1, 100)])]);
        // Les bâtiments de la tile sont chargés : le deuxième logement est trop loin.
        let toits = |t: TileId, l: &Logements| {
            (t == ici.tile).then(|| vec![(ici, l[0].1), (ici.offset([0.0, 2000.0]), l[1].1)])
        };
        assert_eq!(autour(&h, ici, 1500.0, toits), 12, "tous ceux d'une tile à portée qu'on n'a pas chargée");
        assert_eq!(autour(&h, ici, 1500.0, |_, _| None), 16);
        assert_eq!(autour(&BTreeMap::new(), ici, 1500.0, |_, _| None), 0);
    }

    #[test]
    fn seules_les_formations_civiles_se_levent() {
        let mut x = contenu();
        x.unites[1].civil = true;
        x.colons = Some(crate::inventaire::tests::COLONS);
        let f = |id: &str, membres: Vec<IdUnite>, elements| TypeFormation {
            id: id.into(),
            echelon: if membres.is_empty() { Echelon::Section } else { Echelon::Groupe },
            membres,
            elements,
            ecart: 30.0,
            numerotee: true,
            instruction: None,
        };
        // Triées par identifiant, comme le catalogue les range.
        x.formations = vec![
            f("section", vec![], vec![ElementFormation { modele: IdFormation(2), nombre: 3 }]),
            f("soldats", vec![IdUnite(0), IdUnite(1)], vec![]),
            f("voisins", vec![IdUnite(1); 4], vec![]),
        ];
        let c = Catalogue::new(x).unwrap();
        let noms: Vec<(u16, String)> =
            levables(&c, &Textes::default()).into_iter().map(|l| (l.modele, l.nom)).collect();
        assert_eq!(noms, [(2, "formation-voisins (4)".to_owned()), (0, "formation-section (12)".to_owned())]);

        // Rien ne s'y oppose tant que le serveur n'a rien dit ; puis il faut quatre colons à portée.
        let (mut state, terrain) = (ClientState::default(), Terrain::default());
        assert_eq!(refus(&state, &terrain, 2, BREST), None);
        state.catalogue = Some(c);
        assert!(refus(&state, &terrain, 2, BREST).is_some(), "personne ne loge là");
        state.habitants.insert(BREST.tile, vec![(3, 3), (9, 1)]);
        assert_eq!(refus(&state, &terrain, 2, BREST), None);
        assert!(refus(&state, &terrain, 0, BREST).is_some(), "une section en demande douze");
    }
}
