//! Remblai sous une construction posée sur une pente (B-05) : de la terre tassée, en talus jusqu'au sol, dont le bord
//! irrégulier se perd dans l'herbe. Logique pure.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use beta1_common::emprise::Emprise;

/// Ce que devient la couleur de la terre au pied du talus (facteur linéaire).
const BORD: [f32; 4] = [1.15, 1.6, 1.45, 1.0];
/// Avancée du pied par mètre de haut, et au plus (m).
const PENTE: f32 = 1.2;
const ETENDUE: f32 = 1.5;
/// Le pied entre dans le sol de tant (m) : le terrain n'est pas droit d'un coin à l'autre.
const ENFOUI: f32 = 0.12;

/// Contour d'un remblai : un point tous les mètres environ, d'un coin au suivant, chacun avec la direction du dehors et
/// l'altitude du sol, entre celles des deux coins.
fn contour(e: &Emprise, sols: [f32; 4]) -> Vec<(Vec2, Vec2, f32)> {
    let [l, w] = e.demi;
    let coins = [Vec2::new(l, -w), Vec2::new(l, w), Vec2::new(-l, w), Vec2::new(-l, -w)];
    let mut v = Vec::new();
    for k in 0..4 {
        let (a, b) = (coins[k], coins[(k + 1) % 4]);
        let n = a.distance(b).round().clamp(2.0, 60.0) as usize;
        let cote = -(b - a).perp().normalize_or_zero();
        for i in 0..n {
            let t = i as f32 / n as f32;
            // Au coin, vers les deux côtés à la fois.
            let dehors = if i == 0 { a.signum() * std::f32::consts::FRAC_1_SQRT_2 } else { cote };
            v.push((a.lerp(b, t), dehors, sols[k] + (sols[(k + 1) % 4] - sols[k]) * t));
        }
    }
    v
}

/// Remblai, dans le repère de l'élément (base en z = 0) : de la terre tassée sous la base, qui descend en talus jusqu'au
/// sol, d'un bord irrégulier, plus claire et plus verte là où elle se perd dans l'herbe.
pub(super) fn maillage(e: &Emprise, base: f32, sols: [f32; 4]) -> Mesh {
    let bord = contour(e, sols);
    let n = bord.len() as u32;
    let mut positions = vec![[0.0; 3]];
    let mut couleurs = vec![[1.0; 4]];
    for &(p, ..) in &bord {
        positions.push([p.x, p.y, 0.0]);
        couleurs.push(BORD.map(|x| 1.0 + (x - 1.0) * 0.35));
    }
    for (k, &(p, dehors, sol)) in bord.iter().enumerate() {
        let haut = (base - sol).max(0.0);
        // Toujours le même bord pour la même place.
        let inegal = (k as f32 * 12.9898 + p.x * 3.7).sin() * 0.5 + 0.5;
        let q = p + dehors * ((PENTE * haut).min(ETENDUE) + 0.15 + 0.35 * inegal);
        positions.push([q.x, q.y, -haut - ENFOUI]);
        couleurs.push(BORD);
    }
    let mut idx = Vec::with_capacity(bord.len() * 9);
    for k in 0..n {
        let (a, b) = (1 + k, 1 + (k + 1) % n);
        idx.extend([0, a, b, a, a + n, b + n, a, b + n, b]);
    }
    let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, couleurs)
        .with_inserted_indices(Indices::U32(idx));
    // Normales lissées : une motte, pas un prisme.
    m.compute_smooth_normals();
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn le_remblai_descend_au_sol_et_monte_a_la_base() {
        let e = Emprise::de(&crate::constructions::tests::types()[0], crate::commandement::tests::BREST, 0);
        let m = maillage(&e, 10.0, [10.0, 9.0, 8.0, 9.5]);
        let Some(VertexAttributeValues::Float32x3(p)) = m.attribute(Mesh::ATTRIBUTE_POSITION) else { panic!() };
        let (bas, haut) = p.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q[2]), b.max(q[2])));
        assert!((bas + 2.0 + ENFOUI).abs() < 1e-4 && haut == 0.0, "{bas} {haut}");
        // Le pied déborde de l'emprise, sans aller loin ; tout regarde en haut ou dehors.
        assert!(p.iter().all(|q| (0..2).all(|k| q[k].abs() < e.demi[k] + ETENDUE + 0.6)));
        let Some(VertexAttributeValues::Float32x3(n)) = m.attribute(Mesh::ATTRIBUTE_NORMAL) else { panic!() };
        assert!(n.iter().all(|n| n[2] > 0.0));
    }
}
