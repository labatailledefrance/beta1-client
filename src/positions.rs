//! Toutes les unités sur la carte et le globe (C-02) : la position de chacune,
//! reçue toutes les 2 s ([`beta1_common::protocol::ServerMessage::Positions`]),
//! en symbole de taille fixe à l'écran (bleu Europe cerclé de blanc), comme un
//! tableau de supervision qui montre tous les nœuds du parc et pas seulement ceux
//! du rack devant soi. Sur la carte comme sur le globe, toutes ; celles qui sont
//! proches de la vue (`Unites`, 5 km) à leur position à l'estime, sans à-coups.
//! Logique pure ([`forme`]) testée en natif.

use bevy::prelude::*;

use beta1_common::catalogue::Catalogue;
use beta1_common::geodesie;
use beta1_common::protocol::{PositionVue, U_MORDUE};

use crate::app::{CameraPrincipale, Extrapolees, GlobeRes, SelectionRes, StateRes, VueRes};

/// Rayon d'un symbole (pixels), constant quel que soit le zoom.
const PIXELS: f32 = 7.0;
/// Pas entre deux tracés concentriques (pixels) : le symbole paraît plein.
const PAS: f32 = 1.5;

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

/// Unités sur la carte et le globe.
pub struct PositionsPlugin;

impl Plugin for PositionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, dessiner.after(crate::app::placer_camera).run_if(crate::app::jeu_ouvert));
    }
}

/// Symboles : à plat sur la carte (territoire de la caméra), ou sur la face visible du
/// globe ; rien sur le relief, où les unités proches ont leurs modèles. Sur la carte,
/// `app::dessiner_unites` ne trace plus que le but des unités choisies.
#[allow(clippy::too_many_arguments)]
fn dessiner(
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    sel: Res<SelectionRes>,
    ex: Res<Extrapolees>,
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
    let (fond, bord) = (crate::interface::charte::EUROPE, Color::WHITE);
    let mordue = crate::interface::charte::CUIVRE;
    let choisie = crate::interface::charte::PAPIER;
    for p in &s.positions {
        // Proche de la vue : la position à l'estime, celle du dessin précis.
        let pos = ex.position(p.numero).unwrap_or(p.pos());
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
        let px = pixel * (oeil - point).length();
        let r = PIXELS * px;
        let q = Quat::from_rotation_arc(Vec3::Z, (oeil - point).normalize_or(Vec3::Z));
        let iso = Isometry3d::new(point, q);
        let cotes = forme(s.catalogue.as_ref(), p).cotes();
        let mordu = !p.aeronef
            && s.unites
                .binary_search_by_key(&p.numero, |u| u.numero)
                .is_ok_and(|i| s.unites[i].drapeaux & U_MORDUE != 0);
        // Tracés concentriques, l'un dans l'autre : le symbole paraît plein ; cerclé de blanc,
        // il se détache sur la carte sombre comme sur le globe.
        let couleur = if mordu { mordue } else { fond };
        let mut k = r;
        while k > 0.0 {
            gizmos.circle(iso, k, couleur).resolution(cotes);
            k -= PAS * px;
        }
        gizmos.circle(iso, r + PAS * px, bord).resolution(cotes);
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

    #[test]
    fn formes() {
        let p = PositionVue::new(1, 0, false, BREST);
        assert_eq!(forme(None, &p), Forme::Pied);
        assert_eq!(forme(None, &PositionVue { aeronef: true, ..p }), Forme::Aeronef);
    }
}
