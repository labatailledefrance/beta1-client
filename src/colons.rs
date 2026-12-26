//! Colons (A-15) : l'ordre de les installer, et ce qu'on voit d'eux.
//!
//! Un navire qui a des colons à bord les installe d'un clic : un clic droit à terre, dans une commune, ou le
//! bouton « Installer » de sa fiche, d'aussi loin qu'on regarde. Le serveur choisit le port et les logements.
//!
//! Au-dessus des logements habités, leur nombre : des logements proches à l'écran n'ont qu'une étiquette, à
//! leur total. La couche « Colons » ([`crate::calques`]) les éteint.

use std::collections::BTreeMap;

use bevy::prelude::*;

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{Consigne, Hygiene, NavireVue};

use crate::app::StateRes;
use crate::calques::{Calques, Couche};
use crate::charte::PAPIER;
use crate::etiquettes::{Noeuds, Regard, Toits, poser, preparer};
use crate::ordres::{Ordres, detourner};

/// Colons présents dans les logements d'une tile : (bâtiment, colons), bâtiments croissants.
pub type Logements = Vec<(u64, u32)>;

/// Un nombre de colons, en mots.
pub fn en_mots(n: u32) -> String {
    format!("{} colon{}", crate::nombres::milliers(u64::from(n)), if n > 1 { "s" } else { "" })
}

/// Ce qui rend malade dans une colonie, corps et froid à part (A-17), en mots, du pire au moindre ; vide : rien.
pub fn causes(h: Hygiene) -> String {
    let toutes =
        [(h.eau_douteuse, "eau non potable"), (h.entasses, "logements trop pleins"), (h.eaux_usees, "eaux usées")];
    toutes.into_iter().filter(|x| x.0).map(|x| x.1).collect::<Vec<_>>().join(", ")
}

/// Colons présents dans le bâtiment `b` (sa tile, son identifiant).
pub fn presents(habitants: &BTreeMap<TileId, Logements>, (tile, b): (TileId, u64)) -> u32 {
    let l = habitants.get(&tile);
    l.and_then(|l| l.binary_search_by_key(&b, |x| x.0).ok().map(|k| l[k].1)).unwrap_or(0)
}

/// Navires choisis (`choisi`) qui ont des colons à bord, et combien ils en ont.
pub fn a_bord(navires: &[NavireVue], choisi: impl Fn(u32) -> bool) -> (Vec<u32>, u32) {
    let porteurs = navires.iter().filter(|n| n.colons > 0 && choisi(n.numero));
    let nombre = porteurs.clone().map(|n| n.colons).sum();
    (porteurs.map(|n| n.numero).collect(), nombre)
}

/// Clic droit en `p` : si le point est à terre (`a_terre`, demandé seulement quand un navire a des colons),
/// les navires qui allaient s'y rendre avec des colons les y installent.
pub fn diriger(ordres: &mut Ordres, navires: &[NavireVue], p: Pos, a_terre: impl FnOnce() -> bool) {
    let porteur = |n: u32| navires.iter().any(|x| x.numero == n && x.colons > 0);
    detourner(ordres, porteur, || a_terre().then_some(Consigne::Installer { zone: p }));
}

/// Étiquettes des logements habités (jeu seulement).
pub struct ColonsPlugin;

/// La sorte de ces étiquettes.
#[derive(Default)]
struct Colons;

impl Plugin for ColonsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, |mut c: Commands| preparer::<Colons>(&mut c, false))
            .add_systems(Update, etiqueter.after(crate::app::placer_camera));
    }
}

/// Place les étiquettes.
fn etiqueter(
    (state, calques, regard): (Res<StateRes>, Res<Calques>, Regard),
    mut toits: Local<Toits<u64, u32>>,
    mut noeuds: Noeuds<Colons>,
) {
    let toits = toits.a_jour(state.0.version_habitants, &state.0.habitants, &regard.terrain);
    let toits = if calques.montre(Couche::Colons) { toits } else { &[] };
    if let Some(e) = regard.etiquettes(toits) {
        poser(&mut noeuds, &e, |n| (en_mots(*n), PAPIER));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, n};

    #[test]
    fn un_navire_de_colons_les_installe_a_terre() {
        let navires =
            [NavireVue { colons: 2400, ..n(1, 0, 0.0) }, n(2, 0, 300.0), NavireVue { colons: 5, ..n(3, 0, 600.0) }];
        let clic = |terre: bool| {
            let mut o = vec![(vec![1, 2], Consigne::Rejoindre { but: BREST }), (vec![7], Consigne::Tenir)];
            diriger(&mut o, &navires, BREST, || terre);
            o
        };
        assert_eq!(clic(false), [(vec![1, 2], Consigne::Rejoindre { but: BREST }), (vec![7], Consigne::Tenir)]);
        let attendu = [
            (vec![2], Consigne::Rejoindre { but: BREST }),
            (vec![7], Consigne::Tenir),
            (vec![1], Consigne::Installer { zone: BREST }),
        ];
        assert_eq!(clic(true), attendu);
        assert_eq!(a_bord(&navires, |n| n != 2), (vec![1, 3], 2405));
    }

    #[test]
    fn colons_d_un_batiment_et_en_mots() {
        let t = BREST.normalized().tile;
        let h = BTreeMap::from([(t, vec![(3, 5), (9, 1)])]);
        assert_eq!([(t, 3), (t, 4), (t, 9)].map(|b| presents(&h, b)), [5, 0, 1]);
        assert_eq!([en_mots(1), en_mots(12)], ["1 colon", "12 colons"]);
    }
}
