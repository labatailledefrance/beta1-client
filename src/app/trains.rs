//! Trains à l'écran (D-03) : chaque voiture par son modèle, ou par son plancher en traits, et ceux qu'on a choisis.
//! Leur géométrie est dans [`crate::trains`].

use bevy::prelude::*;

use beta1_common::catalogue::IMMOBILISE;

use super::{EtapeImage, Extrapolees, GlobeRes, SelectionRes, StateRes, VueRes, sol};
use crate::carte_lieux::CarteLieux;
use crate::charte::{AMI, CUIVRE, PAPIER};
use crate::terrain::Terrain;
use crate::trains::{bouts, contour, voiture};
use crate::vehicules::{PoseVehicule, PosesVehicules, VehiculesRes};

/// Écart du contour d'un train à ses voitures (m).
const MARGE: f32 = 1.0;

/// Trains en vue (jeu seulement).
pub struct TrainsPlugin;

impl Plugin for TrainsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, dessiner.after(EtapeImage::Dessin).before(EtapeImage::Modeles));
    }
}

/// Dessine les trains en vue : sur le relief, le modèle de chaque voiture s'il est prêt, sinon son plancher en
/// traits, comme sur la carte, en cuivre si le train est immobilisé. Choisis : leur contour, et un trait vers la gare
/// où ils vont.
fn dessiner(
    (vue, globe, state, terrain): (Res<VueRes>, Res<GlobeRes>, Res<StateRes>, Res<Terrain>),
    (sel, ex, lieux): (Res<SelectionRes>, Res<Extrapolees>, Res<CarteLieux>),
    fenetres: Query<&Window>,
    vehicules: Res<VehiculesRes>,
    mut poses: ResMut<PosesVehicules>,
    mut gizmos: Gizmos,
) {
    let (Some(v), Ok(f), false) = (&vue.0, fenetres.single(), globe.actif()) else { return };
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    for t in &state.0.trains {
        let genre = state.0.catalogue.as_ref().and_then(|c| c.trains().get(usize::from(t.genre)));
        let ici = bouts(v, relief, &ex, t);
        let trait_ = if t.perte >= IMMOBILISE { CUIVRE } else { AMI };
        for (k, paire) in ici.windows(2).enumerate() {
            let Some((centre, orientation)) = voiture(paire[0], paire[1]) else { continue };
            let modele = genre.and_then(|g| g.voitures.get(k)).map(|x| x.modele.as_str());
            if let Some(modele) = modele.filter(|m| relief.is_some() && vehicules.a_modele(m)) {
                poses.0.push(PoseVehicule {
                    numero: t.numero,
                    voiture: k as u8,
                    modele: modele.to_owned(),
                    centre,
                    cap: 0.0,
                    echelle: 1.0,
                    vol: None,
                    tourelle: None,
                    site: None,
                    orientation: Some(orientation),
                });
            } else {
                gizmos.linestrip(contour(paire, 0.0), trait_);
            }
        }
        if !sel.selection.0.contains(&t.numero) {
            continue;
        }
        gizmos.linestrip(contour(&ici, MARGE.max(2.0 * v.echelle)), PAPIER);
        if let (Some(tete), Some(gare)) = (ici.first(), t.vers.and_then(|p| lieux.position(p))) {
            let gare = sol(v, relief, gare);
            gizmos.line(tete.ici, gare, PAPIER.with_alpha(0.5));
            gizmos.circle(Isometry3d::from_translation(gare), 6.0_f32.max(5.0 * v.echelle), PAPIER).resolution(16);
        }
    }
}
