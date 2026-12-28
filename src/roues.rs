//! Roues et chenilles d'un modèle (E-01), dans le repère de sa caisse, d'après le [`Roulage`] de son véhicule. Logique
//! pure.
//!
//! Analogie : les roues d'un camion sont des instances d'une même image ; chacune ne porte que sa place et son angle, et
//! la carte graphique les dessine en un seul appel.

use bevy::prelude::*;

use crate::modeles_vehicules::{Courroie, Modele, Piece, Role, Roue, SousMaillage};
use crate::roulage::Roulage;

/// Images d'une chenille qui avance d'un maillon.
pub const PHASES: usize = 6;
/// Braquage au plus (rad).
const BRAQUAGE_MAX: f32 = 0.6;
/// Débattement au plus d'une roue sous la caisse (m).
const DEBATTEMENT: f32 = 0.14;
/// Deux essieux plus proches que tant de rayons sont ceux d'un bogie, ou d'une remorque.
const BOGIE: f32 = 3.4;

/// Les essieux d'un véhicule : lesquels braquent, et autour desquels il tourne.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Essieux {
    /// Milieu de ceux qui ne braquent pas (m).
    fixes: f32,
    /// Ceux qui sont plus en avant que cela braquent (m) ; infini : aucun.
    devant: f32,
    /// Demi-distance entre le premier et le dernier (m).
    demi: f32,
    /// Il a des chenilles : ses galets restent avec elles, sans débattement.
    chenille: bool,
}

impl Essieux {
    /// `None` : le modèle n'a pas de roue mobile.
    pub fn de(m: &Modele) -> Option<Essieux> {
        let mut x: Vec<f32> = m.pieces.iter().filter(|p| p.roue.is_some()).map(|p| p.pivot[0]).collect();
        x.sort_by(|a, b| b.total_cmp(a));
        x.dedup_by(|a, b| (*a - *b).abs() < 0.1);
        let rayon = m.pieces.iter().filter_map(|p| p.roue).map(|r| r.rayon).fold(f32::MAX, f32::min);
        let (premier, dernier) = (*x.first()?, *x.last()?);
        let chenille = m.pieces.iter().any(|p| p.role == Role::Chenille);
        let proches = |k: usize| x.get(k).zip(x.get(k + 1)).is_some_and(|(a, b)| a - b < BOGIE * rayon);
        // Deux essieux ou trois : celui de devant ; quatre : les deux de devant ; plus, c'est un tracteur et sa remorque.
        let directeurs = match x.len() {
            _ if chenille || premier - dernier < BOGIE * rayon => 0,
            4 => 2,
            n if n > 4 && proches(0) => 2,
            _ => 1,
        };
        let autres = &x[directeurs..(directeurs + 3).min(x.len())];
        let fixes = autres.iter().sum::<f32>() / autres.len().max(1) as f32;
        let devant = if directeurs == 0 { f32::INFINITY } else { (x[directeurs - 1] + x[directeurs]) * 0.5 };
        Some(Essieux { fixes, devant, demi: ((premier - dernier) * 0.5).max(0.1), chenille })
    }

    /// Braquage de la roue en (x, y) dans un virage de cette courbure : son axe passe par le centre du virage.
    fn braquage(&self, x: f32, y: f32, courbure: f32) -> f32 {
        if x < self.devant || y.abs() < 0.1 {
            return 0.0;
        }
        ((x - self.fixes) * courbure).atan2(1.0 - y * courbure).clamp(-BRAQUAGE_MAX, BRAQUAGE_MAX)
    }

    /// Où en est la roue `roue` de pivot `pivot`, dans le repère de la caisse.
    pub fn poser(&self, pivot: [f32; 3], roue: Roue, r: &Roulage) -> Transform {
        let [x, y, z] = pivot;
        // La roue reste au sol quand la caisse se balance ou que le sol est gauchi.
        let sol = r.gauchi * (x / self.demi).clamp(-1.0, 1.0) * y.signum() - x * r.ressorts[0] + y * r.ressorts[1];
        let sol = if self.chenille { 0.0 } else { sol.clamp(-DEBATTEMENT, DEBATTEMENT) };
        let retournee = if roue.retournee { std::f32::consts::PI } else { 0.0 };
        let rotation = Quat::from_rotation_z(self.braquage(x, y, r.courbure))
            * Quat::from_rotation_y(r.angle(y, roue.rayon))
            * Quat::from_rotation_z(retournee);
        Transform::from_xyz(x, y, z + sol).with_rotation(rotation)
    }
}

/// Image de la chenille quand elle a défilé de `chemin` m.
pub fn phase(maillon: f32, chemin: f64) -> usize {
    let part = (chemin / f64::from(maillon)).rem_euclid(1.0);
    (part * PHASES as f64) as usize % PHASES
}

/// Un point de la ligne d'une chenille, à l'abscisse `s` : sa place et sa tangente.
fn sur_la_ligne(ligne: &[[f32; 2]], abscisses: &[f32], s: f32) -> (Vec2, Vec2) {
    let tour = abscisses.last().copied().unwrap_or(1.0);
    let s = s.rem_euclid(tour);
    let k = abscisses.partition_point(|a| *a <= s).clamp(1, ligne.len()) - 1;
    let (a, b) = (Vec2::from(ligne[k]), Vec2::from(ligne[(k + 1) % ligne.len()]));
    let t = (s - abscisses[k]) / (abscisses[k + 1] - abscisses[k]).max(1e-6);
    (a.lerp(b, t), (b - a).normalize_or_zero())
}

/// Le maillage d'une chenille à chacune de ses [`PHASES`] : chaque sommet glisse le long de la ligne, à la même distance
/// d'elle. Quand le véhicule avance, elle recule sous lui et revient par-dessus.
pub fn derouler(c: &Courroie, maillage: &[SousMaillage]) -> Vec<Vec<SousMaillage>> {
    let ligne = &c.ligne;
    let mut abscisses = vec![0.0f32];
    for k in 0..ligne.len() {
        let pas = Vec2::from(ligne[k]).distance(Vec2::from(ligne[(k + 1) % ligne.len()]));
        abscisses.push(abscisses[k] + pas);
    }
    // Où est un point : abscisse du plus proche de la ligne, écart le long de la tangente et de la normale.
    let situer = |p: Vec2| {
        let pres = |k: usize| {
            let (a, b) = (Vec2::from(ligne[k]), Vec2::from(ligne[(k + 1) % ligne.len()]));
            let t = ((p - a).dot(b - a) / (b - a).length_squared().max(1e-9)).clamp(0.0, 1.0);
            (a.lerp(b, t).distance_squared(p), abscisses[k] + t * (abscisses[k + 1] - abscisses[k]))
        };
        let s = (0..ligne.len()).map(pres).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |x| x.1);
        let (q, t) = sur_la_ligne(ligne, &abscisses, s);
        (s, t, Vec2::new((p - q).dot(t), (p - q).dot(t.perp())))
    };
    let decaler = |s: &SousMaillage, phase: usize| {
        let glisse = c.maillon * phase as f32 / PHASES as f32;
        let mut x = s.clone();
        for (p, n) in x.positions.iter_mut().zip(&mut x.normales) {
            let (ici, avant, ecart) = situer(Vec2::new(p[0], p[2]));
            let (q, t) = sur_la_ligne(ligne, &abscisses, ici - glisse);
            let q = q + t * ecart.x + t.perp() * ecart.y;
            // La normale tourne comme la tangente.
            let tourne = Vec2::new(avant.dot(t), avant.perp_dot(t)).rotate(Vec2::new(n[0], n[2]));
            (*p, *n) = ([q.x, p[1], q.y], [tourne.x, n[1], tourne.y]);
        }
        x
    };
    (0..PHASES).map(|k| maillage.iter().map(|s| decaler(s, k)).collect()).collect()
}

/// La pièce dont `p` montre le maillage : elle-même, ou la roue dont elle reprend la forme.
pub fn forme(p: &Piece, k: usize) -> usize {
    p.roue.and_then(|r| r.forme).unwrap_or(k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeles_vehicules::Genre;

    fn piece(role: Role, pivot: [f32; 3], roue: Option<Roue>) -> Piece {
        Piece { role, axe: 1, parent: Some(0), pivot, sens: 1.0, roue, courroie: None, niveaux: Default::default() }
    }

    /// Un véhicule dont les essieux sont là (m), de roues de 50 cm de rayon.
    fn roulant(essieux: &[f32], chenille: bool) -> Modele {
        let roue = Some(Roue { rayon: 0.5, retournee: false, forme: None });
        let paire = |x: &f32| [1.0, -1.0].map(|y| piece(Role::Roue, [*x, y, 0.5], roue));
        let mut pieces: Vec<Piece> = essieux.iter().flat_map(paire).collect();
        pieces.extend(chenille.then(|| piece(Role::Chenille, [0.0; 3], None)));
        Modele { nom: "essai".into(), genre: Genre::Terrestre, materiaux: Vec::new(), pieces }
    }

    #[test]
    fn seules_les_roues_de_devant_braquent() {
        let braquent = |essieux: &[f32], chenille| {
            let e = Essieux::de(&roulant(essieux, chenille)).unwrap();
            essieux.iter().filter(|&&x| e.braquage(x, 1.0, 0.1).abs() > 0.01).count()
        };
        assert_eq!(braquent(&[1.6, -1.6], false), 1);
        assert_eq!(braquent(&[2.0, -0.4, -2.0], false), 1);
        assert_eq!(braquent(&[2.6, 1.0, -0.8, -2.6], false), 2);
        // Un tracteur et sa remorque.
        assert_eq!(braquent(&[6.0, 2.4, 1.0, -4.0, -5.2, -6.4], false), 1);
        // Une remorque seule, un engin à chenilles.
        assert_eq!(braquent(&[0.7, -0.7], false), 0);
        assert_eq!(braquent(&[2.0, 1.0, 0.0, -1.0], true), 0);
        assert_eq!(Essieux::de(&roulant(&[], false)), None);
    }

    #[test]
    fn la_roue_du_dedans_braque_plus() {
        let e = Essieux::de(&roulant(&[1.6, -1.6], false)).unwrap();
        // À gauche, de 10 m de rayon.
        let (dedans, dehors) = (e.braquage(1.6, 1.0, 0.1), e.braquage(1.6, -1.0, 0.1));
        assert!((dedans - (3.2f32 / 9.0).atan()).abs() < 1e-4 && (dehors - (3.2f32 / 11.0).atan()).abs() < 1e-4);
        assert_eq!(e.braquage(1.6, 1.0, 0.0), 0.0);
    }

    #[test]
    fn une_roue_roule_vers_l_avant_meme_retournee() {
        let e = Essieux::de(&roulant(&[1.6, -1.6], false)).unwrap();
        // Un quart de tour : le haut de la roue passe devant.
        let r = Roulage { avance: f64::from(std::f32::consts::FRAC_PI_4), ..Roulage::default() };
        for (y, retournee) in [(1.0, false), (-1.0, true)] {
            let t = e.poser([-1.6, y, 0.5], Roue { rayon: 0.5, retournee, forme: None }, &r);
            assert!(t.transform_point(Vec3::Z * 0.5).distance(Vec3::new(-1.1, y, 0.5)) < 1e-4, "{t:?}");
            // Son enjoliveur regarde dehors.
            assert!((t.transform_point(Vec3::Y * 0.2).y - (y + 0.2 * y)).abs() < 1e-4, "{t:?}");
        }
        // Sur un sol gauchi, chaque roue garde le sien, sans sortir de son logement.
        let z = |gauchi| {
            let r = Roulage { gauchi, ..Roulage::default() };
            e.poser([1.6, 1.0, 0.5], Roue { rayon: 0.5, retournee: false, forme: None }, &r).translation.z
        };
        assert!((z(0.05) - 0.55).abs() < 1e-5 && (z(-0.05) - 0.45).abs() < 1e-5);
        assert!((z(3.0) - 0.5 - DEBATTEMENT).abs() < 1e-5);
    }

    #[test]
    fn une_chenille_recule_dessous_et_revient_dessus() {
        // Une boucle de 4 m sur 1 m, de tour direct : le dessous va vers l'avant.
        let c = Courroie { maillon: 0.6, ligne: vec![[-2.0, 0.0], [2.0, 0.0], [2.0, 1.0], [-2.0, 1.0]] };
        // Un point au sol, 5 cm sous la ligne, et un autre au-dessus d'elle.
        let s = SousMaillage {
            positions: vec![[1.0, 0.3, -0.05], [-1.0, 0.3, 1.05], [-1.95, 0.3, -0.05]],
            normales: vec![[0.0, 0.0, -1.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]],
            ..SousMaillage::default()
        };
        let images = derouler(&c, &[s]);
        assert_eq!(images.len(), PHASES);
        let en = |k: usize, i: usize| Vec3::from(images[k][0].positions[i]);
        assert!(en(0, 0).distance(Vec3::new(1.0, 0.3, -0.05)) < 1e-5, "au départ, rien ne bouge");
        assert!(en(3, 0).distance(Vec3::new(0.7, 0.3, -0.05)) < 1e-5, "{}", en(3, 0));
        assert!(en(3, 1).distance(Vec3::new(-0.7, 0.3, 1.05)) < 1e-5, "{}", en(3, 1));
        // Au bout, il remonte derrière : sa face regarde vers l'arrière.
        assert!(en(3, 2).distance(Vec3::new(-2.05, 0.3, 0.25)) < 1e-4, "{}", en(3, 2));
        assert!(Vec3::from(images[3][0].normales[2]).distance(Vec3::NEG_X) < 1e-4);
        assert_eq!([phase(0.6, 0.0), phase(0.6, 0.31), phase(0.6, 0.61), phase(0.6, -0.05)], [0, 3, 0, 5]);
    }
}
