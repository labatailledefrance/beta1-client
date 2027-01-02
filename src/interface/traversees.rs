//! Traversées de la haute mer (G-01) : l'ordre en cours des navires choisis, en mots, et leur route sur la carte et
//! le globe.

use bevy::prelude::*;

use super::Affichage;
use crate::app::{CameraPrincipale, GlobeRes, SelectionRes, VueRes};
use crate::charte::PAPIER;
use crate::commandement::distance;
use crate::nombres::duree;
use crate::positions::Planche;
use crate::selection::Selection;
use crate::state::{ClientState, StateRes};
use crate::territoires::NOMS;

/// Rayon du cercle posé sur le but d'une traversée, en pixels.
const PIXELS_BUT: f32 = 7.0;

/// Ordre en cours de ceux des choisis qui traversent : celui du plus long à arriver, et le territoire où il va.
/// `None` : aucun ne traverse.
pub(super) fn ordre(s: &ClientState, sel: &Selection) -> Option<(&'static str, String)> {
    let tick = s.tick.unwrap_or_default();
    let choisies = sel.0.iter().filter_map(|n| s.haute_mer.traversee(*n));
    let (t, m) = choisies.map(|t| (t, s.haute_mer.avancee(t, tick))).max_by(|a, b| a.1.duree.total_cmp(&b.1.duree))?;
    let Some(but) = t.but else {
        return Some(("Tenir", "stoppé en haute mer".to_owned()));
    };
    let ou = NOMS.get(usize::from(but.tile.zone())).copied().unwrap_or_default();
    let reste = format!("{} · {}", distance(m.distance as f32), duree(m.duree as f32));
    let detail = if t.au_large { format!("{ou} · {reste}") } else { format!("{ou} · au large, puis {reste}") };
    Some(("Haute mer", detail))
}

/// Trace la route des choisis qui traversent, d'où ils sont ou de là où ils prendront le large jusqu'à leur but.
pub(super) fn dessiner(
    (vue, globe): (Res<VueRes>, Res<GlobeRes>),
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    affichage: Res<Affichage>,
    fenetres: Query<&Window>,
    cameras: Query<&GlobalTransform, With<CameraPrincipale>>,
    mut gizmos: Gizmos,
) {
    let (Some(v), Ok(f), Ok(camera)) = (&vue.0, fenetres.single(), cameras.single()) else { return };
    // Sur le relief, la porte est bien au-delà de l'horizon.
    let de_loin = globe.actif() || v.distance(f.height()) > crate::relief::VISIBLE;
    if !de_loin || *affichage != Affichage::Commandement {
        return;
    }
    let s = &state.0;
    let oeil = camera.translation();
    let planche = Planche::new(v, &globe, oeil);
    let pixel = 2.0 * (crate::vue::FOV / 2.0).tan() / f.height().max(1.0);
    for t in sel.selection.0.iter().filter_map(|n| s.haute_mer.traversee(*n)) {
        let trace = s.haute_mer.trace(t, s.tick.unwrap_or_default());
        let points: Vec<Option<Vec3>> = trace.iter().map(|g| planche.geo(*g, f32::INFINITY)).collect();
        for w in points.windows(2) {
            if let [Some(a), Some(b)] = w {
                gizmos.line(*a, *b, PAPIER.with_alpha(0.6));
            }
        }
        if let Some(Some(b)) = points.last().filter(|_| t.but.is_some()) {
            let vers = oeil - *b;
            let face = Quat::from_rotation_arc(Vec3::Z, vers.normalize_or(Vec3::Z));
            gizmos.circle(Isometry3d::new(*b, face), PIXELS_BUT * pixel * vers.length(), PAPIER).resolution(16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::haute_mer::tests::traversee;
    use beta1_common::protocol::TraverseeVue;

    #[test]
    fn l_ordre_dit_ou_va_le_navire_et_en_combien_de_temps() {
        let mut s = ClientState { tick: Some(0), ..ClientState::default() };
        let choix = |n: &[u32]| Selection(n.iter().copied().collect());
        assert_eq!(ordre(&s, &choix(&[7])), None);
        let stoppe = TraverseeVue { but: None, ..traversee(9, true) };
        s.haute_mer.recevoir(0, vec![traversee(7, true), traversee(8, false), stoppe]);
        let (nom, detail) = ordre(&s, &choix(&[7])).unwrap();
        // Environ 6 000 km à 10 m/s : une semaine.
        assert_eq!(nom, "Haute mer");
        assert!(detail.starts_with("Antilles · ") && detail.contains(" km · ≈ "), "{detail}");
        assert!(ordre(&s, &choix(&[8])).unwrap().1.contains("au large, puis"));
        assert_eq!(ordre(&s, &choix(&[9])), Some(("Tenir", "stoppé en haute mer".to_owned())));
        assert_eq!(ordre(&s, &choix(&[3])), None, "un navire qui ne traverse pas");
    }
}
