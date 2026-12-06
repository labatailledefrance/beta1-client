//! Toutes les unités sur la carte et le globe (C-02) : la position de chacune,
//! reçue toutes les 2 s ([`beta1_common::protocol::ServerMessage::Positions`]),
//! en symbole de taille fixe à l'écran, comme un tableau de supervision qui
//! montre tous les nœuds du parc et pas seulement ceux du rack devant soi. Sur
//! la carte, les unités proches de la vue (`Unites`, 5 km) gardent leur dessin
//! précis, à l'estime ; les autres viennent d'ici. Sur le globe, toutes.
//! Logique pure ([`a_dessiner`], [`forme`]) testée en natif.

use bevy::prelude::*;

use beta1_common::catalogue::Catalogue;
use beta1_common::geodesie;
use beta1_common::protocol::{AeronefVue, PositionVue, UniteVue};

use crate::app::{CameraPrincipale, GlobeRes, SelectionRes, StateRes, VueRes};

/// Rayon d'un symbole (pixels) : un peu plus que les unités proches, pour se voir de loin.
const PIXELS: f32 = 4.0;

/// Forme du symbole d'une unité.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forme {
    /// À pied : un cercle.
    Pied,
    /// Véhicule : un losange.
    Vehicule,
    /// Aéronef : un triangle.
    Aeronef,
}

impl Forme {
    /// Côtés du polygone tracé (un cercle grossier pour l'infanterie).
    fn cotes(self) -> u32 {
        match self {
            Forme::Pied => 10,
            Forme::Vehicule => 4,
            Forme::Aeronef => 3,
        }
    }
}

/// Forme d'une unité d'après son type au catalogue (à pied si le type est inconnu).
pub fn forme(catalogue: Option<&Catalogue>, p: &PositionVue) -> Forme {
    if p.aeronef {
        return Forme::Aeronef;
    }
    let vehicule = catalogue.and_then(|c| c.unites().get(usize::from(p.genre))).is_some_and(|t| t.vehicule.is_some());
    if vehicule { Forme::Vehicule } else { Forme::Pied }
}

/// Positions à dessiner : toutes sur le globe ; sur la carte, celles qui ne sont pas
/// déjà dessinées depuis `Unites` (unités et aéronefs proches, numéros croissants).
pub fn a_dessiner<'a>(
    positions: &'a [PositionVue],
    unites: &'a [UniteVue],
    aeronefs: &'a [AeronefVue],
    globe: bool,
) -> impl Iterator<Item = &'a PositionVue> + 'a {
    positions.iter().filter(move |p| {
        globe
            || if p.aeronef {
                aeronefs.binary_search_by_key(&p.numero, |a| a.numero).is_err()
            } else {
                unites.binary_search_by_key(&p.numero, |u| u.numero).is_err()
            }
    })
}

/// Unités sur la carte et le globe.
pub struct PositionsPlugin;

impl Plugin for PositionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, dessiner.after(crate::app::placer_camera).run_if(crate::app::jeu_ouvert));
    }
}

/// Symboles : à plat sur la carte (territoire de la caméra), ou sur la face visible du
/// globe ; rien sur le relief, où les unités proches ont leurs modèles.
#[allow(clippy::too_many_arguments)]
fn dessiner(
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    sel: Res<SelectionRes>,
    fenetres: Query<&Window>,
    cameras: Query<&GlobalTransform, With<CameraPrincipale>>,
    mut gizmos: Gizmos,
) {
    let (Some(v), Ok(f), Ok(gt)) = (&vue.0, fenetres.single(), cameras.single()) else { return };
    let s = &state.0;
    if s.positions.is_empty() {
        return;
    }
    let actif = globe.globe.as_ref().filter(|g| g.actif);
    if actif.is_none() && v.distance(f.height()) <= crate::relief::VISIBLE {
        return;
    }
    let oeil = gt.translation();
    // Taille d'un pixel à 1 m de l'œil.
    let pixel = 2.0 * (crate::vue::FOV / 2.0).tan() / f.height().max(1.0);
    // Sur la carte, seulement ce qui est près de l'écran.
    let portee = f.width().max(f.height()) * v.echelle * 2.0;
    let couleur = crate::interface::charte::AMI;
    let choisie = crate::interface::charte::PAPIER;
    for p in a_dessiner(&s.positions, &s.unites, &s.aeronefs, actif.is_some()) {
        let pos = p.pos();
        let point = match actif {
            Some(g) => {
                let Some(geo) = geodesie::geo_de(pos) else { continue };
                if !g.face(geo, oeil.as_dvec3()) {
                    continue;
                }
                g.scene(geodesie::ecef(geo)).as_vec3()
            }
            None if pos.tile.zone() == v.zone() && pos.distance(v.centre) <= portee => {
                let m = v.monde(pos);
                Vec3::new(m[0], m[1], 0.0)
            }
            None => continue,
        };
        let r = PIXELS * pixel * (oeil - point).length();
        let q = Quat::from_rotation_arc(Vec3::Z, (oeil - point).normalize_or(Vec3::Z));
        let iso = Isometry3d::new(point, q);
        // Deux tracés, l'un dans l'autre : le symbole paraît plein.
        let cotes = forme(s.catalogue.as_ref(), p).cotes();
        gizmos.circle(iso, r, couleur).resolution(cotes);
        gizmos.circle(iso, r * 0.5, couleur).resolution(cotes);
        if sel.selection.0.contains(&p.numero) {
            gizmos.circle(iso, r * 1.8, choisie).resolution(16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::{Pos, TileId};

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    fn unite(numero: u32) -> UniteVue {
        UniteVue {
            numero,
            genre: 0,
            pos: BREST,
            cap: 0,
            drapeaux: 0,
            but: None,
            vehicule: None,
            munitions: [None; beta1_common::protocol::ARMES_VUES],
            tourelle: None,
            sante: None,
        }
    }

    #[test]
    fn proches_dessinees_une_fois() {
        let positions = [
            PositionVue::new(1, 0, false, BREST),
            PositionVue::new(2, 0, false, BREST),
            PositionVue::new(3, 0, true, BREST),
            PositionVue::new(9, 0, false, BREST.offset([20_000.0, 0.0])),
        ];
        let unites = [unite(2)];
        let numeros = |globe| a_dessiner(&positions, &unites, &[], globe).map(|p| p.numero).collect::<Vec<_>>();
        // Carte : l'unité 2 est déjà dessinée depuis `Unites` ; l'aéronef 3 n'y est pas.
        assert_eq!(numeros(false), [1, 3, 9]);
        // Globe : toutes.
        assert_eq!(numeros(true), [1, 2, 3, 9]);
    }

    #[test]
    fn formes() {
        let p = PositionVue::new(1, 0, false, BREST);
        assert_eq!(forme(None, &p), Forme::Pied);
        assert_eq!(forme(None, &PositionVue { aeronef: true, ..p }), Forme::Aeronef);
    }
}
