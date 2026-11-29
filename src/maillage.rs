//! Maillages posés sur l'ellipsoïde, en logique pure : morceaux du globe et
//! rectangles de la grille d'un territoire (tuiles de la carte, population)
//! drapés sur la Terre. Sommets en ECEF relatifs au centre du maillage (f32
//! précis : C-03), centre en f64.

use beta1_common::geodesie::{self, Geo};
use bevy::math::DVec3;

/// Maillage brut : positions (relatives à `centre`), normales, uv, indices.
#[derive(Debug, Default, Clone)]
pub struct Brut {
    /// Positions relatives au centre (m).
    pub positions: Vec<[f32; 3]>,
    /// Normales (verticales de l'ellipsoïde).
    pub normales: Vec<[f32; 3]>,
    /// Coordonnées de texture.
    pub uv: Vec<[f32; 2]>,
    /// Triangles (sens direct vus de l'extérieur).
    pub indices: Vec<u32>,
    /// Centre ECEF.
    pub centre: DVec3,
}

/// Grille de `n × n` cases dont chaque sommet `(a, b)` (0..1, b vers le nord)
/// est le point `point(a, b)` ; uv = (a, 1 - b) ou celui de `uv`.
fn grille(n: u32, point: impl Fn(f64, f64) -> Geo, uv: impl Fn(f64, f64, Geo) -> [f32; 2]) -> Brut {
    let c = DVec3::from_array(geodesie::ecef(point(0.5, 0.5)));
    let mut b = Brut { centre: c, ..Brut::default() };
    for j in 0..=n {
        for i in 0..=n {
            let (x, y) = (f64::from(i) / f64::from(n), f64::from(j) / f64::from(n));
            let g = point(x, y);
            b.positions.push((DVec3::from_array(geodesie::ecef(g)) - c).as_vec3().to_array());
            b.normales.push(geodesie::unitaire(g).map(|v| v as f32));
            b.uv.push(uv(x, y, g));
        }
    }
    for j in 0..n {
        for i in 0..n {
            let k = j * (n + 1) + i;
            // Sud-ouest, sud-est, nord-est ; sud-ouest, nord-est, nord-ouest : sens direct vu de dehors.
            b.indices.extend_from_slice(&[k, k + 1, k + n + 2, k, k + n + 2, k + n + 1]);
        }
    }
    b
}

/// Côté d'un morceau du globe (degrés) : 10° (1 100 km), découpé en cases de 1°.
pub const PAS_MORCEAU: i32 = 10;

/// Morceau du globe de `PAS_MORCEAU` degrés au coin sud-ouest `(lat0, lon0)` ;
/// uv équirectangulaires (ceux du masque des terres).
pub fn morceau_globe(lat0: i32, lon0: i32) -> Brut {
    let p = f64::from(PAS_MORCEAU);
    grille(
        PAS_MORCEAU as u32,
        |a, b| Geo { lat: f64::from(lat0) + b * p, lon: f64::from(lon0) + a * p },
        |a, b, _| {
            let lon = f64::from(lon0) + a * p;
            let lat = f64::from(lat0) + b * p;
            [((lon + 180.0) / 360.0) as f32, ((90.0 - lat) / 180.0) as f32]
        },
    )
}

/// Coins sud-ouest de tous les morceaux du globe.
pub fn morceaux() -> impl Iterator<Item = (i32, i32)> {
    (-90 / PAS_MORCEAU..90 / PAS_MORCEAU)
        .flat_map(|j| (-180 / PAS_MORCEAU..180 / PAS_MORCEAU).map(move |i| (j * PAS_MORCEAU, i * PAS_MORCEAU)))
}

/// Rectangle de la grille de `zone` (coin sud-ouest `x0, y0` et taille en m)
/// drapé sur l'ellipsoïde en `n × n` cases ; `None` pour une zone inconnue.
pub fn draper(zone: u8, x0: f64, y0: f64, largeur: f64, hauteur: f64, n: u32) -> Option<Brut> {
    let pr = geodesie::projection(zone)?;
    Some(grille(n, |a, b| pr.inverse([x0 + largeur * a, y0 + hauteur * b]), |a, b, _| [a as f32, (1.0 - b) as f32]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morceaux_du_globe() {
        assert_eq!(morceaux().count(), 18 * 36);
        let m = morceau_globe(40, 0);
        assert_eq!(m.positions.len(), 11 * 11);
        assert_eq!(m.indices.len(), 10 * 10 * 6);
        // Sommets à moins de 900 km du centre : f32 au dixième de mètre.
        assert!(m.positions.iter().all(|p| p.iter().map(|v| v * v).sum::<f32>().sqrt() < 900_000.0));
        // Normale tournée vers l'extérieur, triangle en sens direct vu de dehors.
        let [a, b, c] = [0, 1, 12].map(|k| DVec3::from_array(m.positions[k].map(f64::from)));
        let n = (b - a).cross(c - a);
        assert!(n.dot(DVec3::from_array(m.normales[0].map(f64::from))) > 0.0);
    }

    #[test]
    fn tuile_drapee() {
        // Tuile de 32 km au-dessus de Brest (Lambert-93).
        let Some(d) = draper(0, 128_000.0, 6_816_000.0, 32_000.0, 32_000.0, 16) else { panic!() };
        assert_eq!(d.positions.len(), 17 * 17);
        // Le coin sud-ouest et le coin nord-est sont à ~22,6 km du centre, de part et d'autre.
        let (a, b) =
            (DVec3::from_array(d.positions[0].map(f64::from)), DVec3::from_array(d.positions[288].map(f64::from)));
        assert!((a.length() - 22_627.0).abs() < 200.0 && (a + b).length() < 100.0, "{a:?} {b:?}");
        assert_eq!(d.uv[0], [0.0, 1.0]);
        assert!(draper(9, 0.0, 0.0, 1.0, 1.0, 1).is_none());
    }
}
