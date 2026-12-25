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
use beta1_common::protocol::{Consigne, NavireVue};

use crate::app::{CameraPrincipale, GlobeRes, StateRes, VueRes, sol};
use crate::charte::{PANNEAU, PAPIER, Style};
use crate::ordres::{Ordres, detourner};
use crate::terrain::Terrain;

/// Étiquettes à l'écran au plus.
const ETIQUETTES: usize = 32;
/// Logements plus proches que cela à l'écran (px d'interface) : une seule étiquette.
const ECART: Vec2 = Vec2::new(110.0, 30.0);
/// Au-delà de cette distance de l'œil (m), pas d'étiquette : la vue contrôle compte par commune.
const PORTEE: f32 = 3_000.0;
/// Au-dessus du toit (m).
const AU_DESSUS: f32 = 2.0;

/// Colons présents dans les logements d'une tile : (bâtiment, colons), bâtiments croissants.
pub type Logements = Vec<(u64, u32)>;

/// Un nombre de colons, en mots.
pub fn en_mots(n: u32) -> String {
    format!("{} colon{}", crate::nombres::milliers(u64::from(n)), if n > 1 { "s" } else { "" })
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

/// Une étiquette : sa place à l'écran (px d'interface), et ses colons.
type Etiquette = (Vec2, u32);

/// Réunit les logements plus proches que [`ECART`] à l'écran : l'étiquette reste au premier, le plus près du
/// centre ; [`ETIQUETTES`] au plus, et tous les colons des logements réunis comptés.
fn reunir(mut logements: Vec<Etiquette>, centre: Vec2) -> Vec<Etiquette> {
    logements.sort_by(|a, b| a.0.distance_squared(centre).total_cmp(&b.0.distance_squared(centre)));
    let mut v: Vec<Etiquette> = Vec::new();
    for (place, n) in logements {
        match v.iter().position(|e| (e.0 - place).abs().cmplt(ECART).all()) {
            Some(k) => v[k].1 += n,
            None if v.len() < ETIQUETTES => v.push((place, n)),
            None => {}
        }
    }
    v
}

/// Étiquettes des logements habités (jeu seulement).
pub struct ColonsPlugin;

impl Plugin for ColonsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, preparer).add_systems(Update, etiqueter.after(crate::app::placer_camera));
    }
}

/// Une étiquette, par son rang.
#[derive(Component)]
struct NoeudColons(usize);

/// Crée les étiquettes, cachées.
fn preparer(mut commands: Commands) {
    for k in 0..ETIQUETTES {
        commands.spawn((
            NoeudColons(k),
            Text::new(""),
            Style::Texte(16.0),
            TextColor(PAPIER),
            BackgroundColor(PANNEAU),
            Node {
                position_type: PositionType::Absolute,
                padding: UiRect::horizontal(px(4)),
                display: Display::None,
                ..default()
            },
            UiTransform::from_translation(Val2::percent(-50.0, -100.0)),
            GlobalZIndex(-3),
        ));
    }
}

/// Logements habités dont le bâtiment est chargé, et ce qui les a donnés : la version des colons reçus, et le
/// nombre de tiles chargées.
#[derive(Default)]
struct Toits {
    cle: (u64, usize),
    /// Le toit : point au sol, hauteur (m), colons.
    liste: Vec<(Pos, f32, u32)>,
}

/// Place les étiquettes.
fn etiqueter(
    (state, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    calques: Res<crate::calques::Calques>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<CameraPrincipale>>,
    mut toits: Local<Toits>,
    mut noeuds: Query<(&NoeudColons, &mut Node, &mut Text)>,
) {
    let (Some(v), Ok((cam, gt)), Ok(f)) = (&vue.0, cameras.single(), fenetres.single()) else { return };
    let habitants = &state.0.habitants;
    let cle = (state.0.version_habitants, habitants.keys().filter(|t| terrain.bati_charge(**t)).count());
    if toits.cle != cle {
        toits.cle = cle;
        toits.liste = habitants.iter().flat_map(|(t, l)| terrain.toits(*t, l)).collect();
    }
    let k = crate::accessibilite::echelle_ui();
    let taille = Vec2::new(f.width(), f.height()) / k;
    let mut places = Vec::new();
    if calques.montre(crate::calques::Couche::Colons) && !globe.actif() && v.distance(f.height()) <= PORTEE {
        for &(p, hauteur, n) in toits.liste.iter().filter(|(p, ..)| p.tile.zone() == v.zone()) {
            let toit = sol(v, Some(&*terrain), p) + Vec3::Z * (hauteur + AU_DESSUS);
            let Ok(e) = cam.world_to_viewport(gt, toit) else { continue };
            let place = e / k;
            if place.cmpge(Vec2::ZERO).all() && place.cmple(taille).all() {
                places.push((place, n));
            }
        }
    }
    let etiquettes = reunir(places, taille / 2.0);
    for (rang, mut noeud, mut texte) in &mut noeuds {
        let Some(&(place, n)) = etiquettes.get(rang.0) else {
            if noeud.display != Display::None {
                noeud.display = Display::None;
            }
            continue;
        };
        (noeud.display, noeud.left, noeud.top) = (Display::Flex, px(place.x), px(place.y));
        let voulu = en_mots(n);
        if texte.0 != voulu {
            texte.0 = voulu;
        }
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
    fn les_logements_proches_a_l_ecran_se_reunissent() {
        let v = vec![
            (Vec2::new(100.0, 100.0), 5),
            (Vec2::new(150.0, 110.0), 4),
            (Vec2::new(150.0, 200.0), 3),
            (Vec2::new(500.0, 100.0), 1),
        ];
        let r = reunir(v, Vec2::new(100.0, 100.0));
        assert_eq!(r, [(Vec2::new(100.0, 100.0), 9), (Vec2::new(150.0, 200.0), 3), (Vec2::new(500.0, 100.0), 1)]);
        let beaucoup = (0..200).map(|k| (Vec2::new(k as f32 * 200.0, 0.0), 1)).collect();
        assert_eq!(reunir(beaucoup, Vec2::ZERO).len(), ETIQUETTES);
    }

    #[test]
    fn colons_d_un_batiment_et_en_mots() {
        let t = BREST.normalized().tile;
        let h = BTreeMap::from([(t, vec![(3, 5), (9, 1)])]);
        assert_eq!([(t, 3), (t, 4), (t, 9)].map(|b| presents(&h, b)), [5, 0, 1]);
        assert_eq!([en_mots(1), en_mots(12)], ["1 colon", "12 colons"]);
    }
}
