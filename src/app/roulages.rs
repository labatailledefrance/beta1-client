//! Véhicules qui roulent (E-01) : à chaque image, le sol dessiné sous leurs roues et le chemin qu'ils ont fait, pour
//! [`crate::roulage`] ; ce que le dessin en tire, la place et l'inclinaison de leur caisse.

use std::collections::BTreeMap;

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::cap_radians;

use super::*;
use crate::roulage::{Etape, Gabarit, Roulage, Suivi, appuis};
use crate::state::StateRes;

/// Au-delà de cette distance (m) du point visé, un véhicule se dessine à plat.
const LOIN: f32 = 3_000.0;
/// Entre le centre et une roue (m), au bord d'un pont : au-delà, elle n'est pas sur la même chaussée.
const MARCHE: f32 = 1.5;

/// Les véhicules suivis d'une image à l'autre.
#[derive(Resource, Default)]
pub(crate) struct Roulages(BTreeMap<u32, Suivi>);

impl Roulages {
    pub(super) fn de(&self, numero: u32) -> Option<&Roulage> {
        self.0.get(&numero).map(|s| &s.roulage)
    }
}

/// Longueur et largeur (m) du véhicule du type `genre`.
fn gabarit(c: Option<&Catalogue>, genre: u16) -> Option<Gabarit> {
    c?.unites().get(usize::from(genre))?.vehicule.as_ref().map(|v| [v.longueur, v.largeur])
}

/// Altitudes sous un véhicule en `p` tourné vers `cap` ; `None` : le relief n'est pas là.
fn sous(terrain: &Terrain, g: Gabarit, p: Pos, cap: f32) -> Option<(f32, [f32; 4])> {
    appuis(g, cap, |d| terrain.altitude(p.offset(d)))
}

/// Les mêmes, sur un pont s'il y roule : une roue au-delà du garde-corps reste à hauteur du tablier.
fn sous_ou_pont(terrain: &Terrain, g: Gabarit, p: Pos, cap: f32) -> Option<(f32, [f32; 4])> {
    let dessus = |q: Pos| Some((terrain.altitude(q)?, terrain.tablier(q, Some(cap))));
    let (sol, pont) = dessus(p)?;
    let centre = sol + pont;
    appuis(g, cap, |d| {
        let (sol, ici) = dessus(p.offset(d))?;
        let z = sol + ici;
        Some(if pont.max(ici) > 0.0 && (z - centre).abs() > MARCHE { centre } else { z })
    })
}

/// Un véhicule qui ne roule pas (éditeur) ou une épave : posé sur la pente ; de combien il est au-dessus du sol sous son
/// centre (m), et son inclinaison.
pub(crate) fn pose_au_sol(terrain: Option<&Terrain>, g: Gabarit, p: Pos, cap: f32) -> (f32, Quat) {
    let r = terrain.and_then(|t| sous(t, g, p, cap)).map(|(centre, coins)| Roulage::pose(g, centre, coins));
    r.map_or((0.0, Quat::IDENTITY), |r| (r.releve, r.penche(cap)))
}

/// Suit les véhicules en vue, après leur extrapolation.
pub(super) fn suivre(
    vue: Res<VueRes>,
    state: Res<StateRes>,
    ex: Res<Extrapolees>,
    terrain: Res<Terrain>,
    temps: Res<Time>,
    mut suivis: ResMut<Roulages>,
) {
    let Some(v) = &vue.0 else { return };
    let state = &state.0;
    let avant = std::mem::take(&mut suivis.0);
    let vehicules = state.unites.iter().filter(|u| u.vehicule.is_some());
    suivis.0.extend(vehicules.filter_map(|u| {
        let (pos, cap) = (ex.position(u.numero).unwrap_or(u.pos), ex.cap(u.numero).unwrap_or(cap_radians(u.cap)));
        if pos.distance(v.centre) > LOIN {
            return None;
        }
        let g = gabarit(state.catalogue.as_ref(), u.genre)?;
        let etape = Etape {
            pos,
            cap,
            mouvement: ex.mouvement(u.numero).unwrap_or_default(),
            sol: sous_ou_pont(&terrain, g, pos, cap)?,
            porte: crate::depannage::hauteur(u, &state.unites, state.catalogue.as_ref()) > 0.0,
        };
        let suivi = avant.get(&u.numero).map(|s| {
            let mut s = *s;
            s.avancer(g, &etape, temps.delta_secs());
            s
        });
        Some((u.numero, suivi.unwrap_or_else(|| Suivi::new(g, &etape))))
    }));
}
