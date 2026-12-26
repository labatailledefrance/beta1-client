//! Bateaux échoués près des ports (B-05, G-06) : des chalutiers et des voiliers qui ont rompu leurs amarres pendant
//! les mois d'abandon, jetés sur le haut de l'estran. Semés par le client d'après le relief et les ports seuls, les
//! mêmes pour tous les joueurs ; décor pur : rien n'en dépend, on passe au travers.

use std::collections::BTreeMap;

use beta1_common::geo::{TileId, cap_radians};
use beta1_common::rng::{hash3, uniform};
use bevy::prelude::*;

use crate::sol;

/// Des bateaux s'échouent entre ces distances d'un port (m) : pas devant ses quais, où l'on accoste.
const DU_PORT: [f32; 2] = [80.0, 900.0];
/// Côté d'un carré de grève où il s'en échoue un au plus (cases de 2 m).
const CARRE: usize = 60;
/// Part des carrés de grève qui en ont un.
const PART: f32 = 0.3;
/// Part basse de l'estran qu'ils laissent libre : la tempête les jette en haut.
const LIBRE: f32 = 0.5;
/// De l'étrave à la poupe, la grève monte de cela au plus (m).
const PENTE: f32 = 2.0;
/// Leurs modèles, leur demi-longueur (m), et la part de chacun.
const MODELES: [(&str, f32, f32); 2] = [("epave-voilier", 5.5, 0.65), ("epave-bateau-de-peche", 10.0, 0.35)];

/// Un bateau échoué.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Echoue {
    pub(crate) modele: &'static str,
    /// Position locale dans sa tile (m).
    pub(crate) pos: [f32; 2],
    /// Sa demi-longueur (m).
    demi: f32,
    /// Cap (radians).
    cap: f32,
}

impl Echoue {
    /// Sa place dans le repère de sa tile : couché de l'étrave à la poupe dans la pente de la grève, d'après son
    /// altitude `sol`. Aucune où elle est trop raide pour qu'il y tienne.
    pub(crate) fn place(&self, sol: impl Fn([f32; 2]) -> Option<f32>) -> Option<Transform> {
        let (sin, cos) = self.cap.sin_cos();
        let en = |d: f32| {
            let p = [self.pos[0] + d * cos, self.pos[1] + d * sin];
            Some(Vec3::new(p[0], p[1], sol(p)?))
        };
        let (avant, arriere) = (en(self.demi)?, en(-self.demi)?);
        let monte = avant.z - arriere.z;
        let assiette = Quat::from_rotation_z(self.cap) * Quat::from_rotation_y(-monte.atan2(2.0 * self.demi));
        (monte.abs() <= PENTE).then(|| Transform::from_translation((avant + arriere) / 2.0).with_rotation(assiette))
    }
}

/// Bateaux échoués de la tile `t`, d'après son `estran` (case, altitude, de bas en haut) et la position locale des
/// `ports` d'alentour.
pub(crate) fn semer(
    t: TileId,
    estran: &[(u32, i32)],
    ports: &[[f32; 2]],
    sol: impl Fn([f32; 2]) -> Option<f32>,
) -> Vec<Echoue> {
    if ports.is_empty() {
        return Vec::new();
    }
    let graine = hash3(t.ix as u64, t.iy as u64, 0x6e61_7566);
    let haut = &estran[(estran.len() as f32 * LIBRE) as usize..];
    // Dans chaque carré, la case que le hasard met en tête.
    let mut choisies: BTreeMap<usize, (u64, [f32; 2])> = BTreeMap::new();
    for &(k, _) in haut {
        let (i, j) = (k as usize % sol::COTE, k as usize / sol::COTE);
        let carre = j / CARRE * sol::COTE + i / CARRE;
        let h = hash3(graine, u64::from(k), 1);
        let place = choisies.entry(carre).or_insert((u64::MAX, [0.0; 2]));
        if h < place.0 {
            *place = (h, sol::centre(i, j));
        }
    }
    let pres = |p: [f32; 2]| {
        let distances = ports.iter().map(|q| (p[0] - q[0]).hypot(p[1] - q[1]));
        let d = distances.fold(f32::INFINITY, f32::min);
        (DU_PORT[0]..DU_PORT[1]).contains(&d)
    };
    let mut v = Vec::new();
    for (carre, (h, pos)) in choisies.into_iter().filter(|(_, (_, p))| pres(*p)) {
        if uniform(hash3(graine, carre as u64, 2)) >= PART {
            continue;
        }
        let (modele, demi, _) = MODELES[usize::from(uniform(hash3(h, 3, 0)) >= MODELES[0].2)];
        let e = Echoue { modele, pos, demi, cap: cap_radians((h & 0xff) as u8) };
        if e.place(&sol).is_some() {
            v.push(e);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: TileId = TileId { ix: 146, iy: 6837 };

    /// Une grève de 100 m de large le long du bord sud, qui monte vers le nord.
    fn greve() -> Vec<(u32, i32)> {
        (0..50).flat_map(|j| (0..sol::COTE).map(move |i| ((j * sol::COTE + i) as u32, j as i32 * 8))).collect()
    }

    #[test]
    fn en_haut_de_la_greve_pres_du_port() {
        let sol = |p: [f32; 2]| Some((p[1] + 500.0) * 0.04);
        let port = [0.0, -350.0];
        let v = semer(T, &greve(), &[port], sol);
        assert!(!v.is_empty() && v.len() <= 9, "{v:?}");
        for e in &v {
            let d = (e.pos[0] - port[0]).hypot(e.pos[1] - port[1]);
            assert!((DU_PORT[0]..DU_PORT[1]).contains(&d) && e.pos[1] > -451.0 && e.pos[1] < -399.0, "{e:?}");
        }
        assert_eq!(v, semer(T, &greve(), &[port], sol), "les mêmes pour tous");
        // Son étrave suit la grève : vers le large, elle pique.
        let e = Echoue { modele: MODELES[0].0, pos: [0.0, -420.0], demi: 5.0, cap: -std::f32::consts::FRAC_PI_2 };
        let place = e.place(sol).unwrap();
        assert!((place.translation.z - 3.2).abs() < 1e-3, "{place:?}");
        let etrave = place.rotation * Vec3::X;
        assert!(etrave.y < -0.99 && (etrave.z + 0.04).abs() < 1e-3, "{etrave:?}");
        assert!((place.rotation * Vec3::Z).z > 0.99, "la coque en bas");
        assert!(e.place(|p| Some(p[1])).is_none(), "trop raide");
        // Sans port, loin de lui, ou sans relief : aucun.
        assert!(semer(T, &greve(), &[], sol).is_empty());
        assert!(semer(T, &greve(), &[[0.0, 2000.0]], sol).is_empty());
        assert!(semer(T, &greve(), &[port], |_| None).is_empty());
        assert!(semer(T, &[], &[port], sol).is_empty());
    }
}
