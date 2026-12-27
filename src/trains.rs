//! Géométrie des trains à l'écran (D-03) : leurs voitures posées sur les voies, d'un attelage au suivant, leur contour,
//! et ce qu'un clic en désigne.
//!
//! Le serveur seul les fait rouler : il dit où est chaque attelage et ce qui le porte (le sol, un tablier, un
//! tunnel), le client n'a pas à connaître les voies. Une voiture en tunnel ne se voit pas ; choisi, le train y garde
//! son contour, au sol au-dessus de lui.

use bevy::prelude::*;

use beta1_common::protocol::{Assise, TrainVue};

use crate::app::Extrapolees;
use crate::selection::Cible;
use crate::terrain::Terrain;
use crate::vue::Vue;

/// Largeur d'une voiture (m) : le gabarit courant.
const LARGEUR: f32 = 3.0;
/// Dessus du rail au-dessus du sol, ou du tablier qui le porte (m).
const RAIL: f32 = 0.1;

/// Un attelage dans le repère du rendu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bout {
    pub ici: Vec3,
    /// En tunnel : on ne le voit pas.
    cache: bool,
}

/// Les attelages d'un train là où on les dessine, de la tête à la queue : sur le relief, sur leurs rails ; sur la
/// carte (`relief` : `None`), à plat.
pub(crate) fn bouts(v: &Vue, relief: Option<&Terrain>, ex: &Extrapolees, t: &TrainVue) -> Vec<Bout> {
    let bout = |(k, a): (u8, &beta1_common::protocol::Attache)| {
        let p = ex.attelage(t.numero, k).unwrap_or(a.pos);
        let m = v.monde(p);
        let z = relief.map(|r| match a.assise {
            Assise::Tablier(z) => f32::from(z) / 10.0,
            Assise::Sol | Assise::Tunnel => r.altitude(p).unwrap_or(0.0),
        });
        Bout { ici: Vec3::new(m[0], m[1], z.map_or(0.0, |z| z + RAIL)), cache: a.assise == Assise::Tunnel }
    };
    (0u8..).zip(&t.attaches).map(bout).collect()
}

/// Pose d'une voiture entre ses attelages, `a` vers la tête et `b` vers la queue : son milieu et son orientation.
/// `None` : en tunnel, on ne la voit pas ; à l'entrée du tunnel, elle garde la hauteur du bout qu'on voit.
pub(crate) fn voiture(a: Bout, b: Bout) -> Option<(Vec3, Quat)> {
    let (a, b) = match (a.cache, b.cache) {
        (true, true) => return None,
        (true, false) => (a.ici.with_z(b.ici.z), b.ici),
        (false, true) => (a.ici, b.ici.with_z(a.ici.z)),
        (false, false) => (a.ici, b.ici),
    };
    let avant = (a - b).try_normalize()?;
    let cote = Vec3::new(-avant.y, avant.x, 0.0).try_normalize()?;
    Some(((a + b) / 2.0, Quat::from_mat3(&Mat3::from_cols(avant, cote, avant.cross(cote)))))
}

/// Contour d'un train, élargi de `marge` (m), refermé : un côté de la tête à la queue, puis l'autre.
pub(crate) fn contour(bouts: &[Bout], marge: f32) -> Vec<Vec3> {
    let demi = LARGEUR / 2.0 + marge;
    let ecart = |k: usize| {
        let au = |k: usize| bouts.get(k).map_or(Vec3::ZERO, |b| b.ici);
        let d = (au(k.saturating_sub(1)) - au((k + 1).min(bouts.len() - 1))).truncate().normalize_or_zero();
        Vec3::new(-d.y, d.x, 0.0) * demi
    };
    let gauche = (0..bouts.len()).map(|k| bouts[k].ici + ecart(k));
    let droite = (0..bouts.len()).rev().map(|k| bouts[k].ici - ecart(k));
    let mut v: Vec<Vec3> = gauche.chain(droite).collect();
    let tete = v.first().copied();
    v.extend(tete);
    v
}

/// Trains comme cibles du clic, là où ils sont dessinés : une par voiture, toutes au numéro du train.
pub(crate) fn cibles(trains: &[TrainVue], ex: &Extrapolees) -> Vec<Cible> {
    let voitures = |t: &TrainVue| -> Vec<Cible> {
        let ici = |k: usize| ex.attelage(t.numero, k as u8).unwrap_or(t.attaches[k].pos);
        let cible = |k: usize| {
            let (a, v) = (ici(k), ici(k).vector_to(ici(k + 1)));
            let axe = [v[0] / 2.0, v[1] / 2.0];
            Cible { numero: t.numero, pos: a.offset(axe), rayon: LARGEUR / 2.0, axe, priorite: false }
        };
        (0..t.attaches.len().saturating_sub(1)).map(cible).collect()
    };
    trains.iter().flat_map(voitures).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::commandement::tests::BREST;
    use beta1_common::catalogue::{TypeTrain, Voiture};
    use beta1_common::protocol::{Attache, EtatTrain};

    /// Un train arrêté, vers l'est, d'une voiture de 20 m, la tête à Brest.
    pub(crate) fn train(numero: u32) -> TrainVue {
        let attache = |x: f32| Attache { pos: BREST.offset([x, 0.0]), assise: Assise::Sol };
        TrainVue {
            numero,
            genre: 0,
            attaches: vec![attache(0.0), attache(-20.0)],
            vitesse: 0,
            etat: EtatTrain::Arrete,
            a_quai: None,
            vers: None,
            unites: 0,
            tonnes: 0,
            perte: 0,
        }
    }

    /// Un type de train d'une voiture de 20 m, qui porte `charge` kg de fret.
    pub(crate) fn genre(id: &str, charge: f32) -> TypeTrain {
        TypeTrain {
            id: id.into(),
            vitesse: 40.0,
            acceleration: 0.5,
            voitures: vec![Voiture { modele: "rame-electrique".into(), longueur: 20.0 }],
            passagers: 100,
            vehicules: 0,
            charge,
            portee_bruit: 1_000.0,
            part_des_gares: 0.1,
            seuils: [15.0, 40.0],
        }
    }

    const fn bout(x: f32, y: f32, z: f32, cache: bool) -> Bout {
        Bout { ici: Vec3::new(x, y, z), cache }
    }

    #[test]
    fn une_voiture_va_d_un_attelage_au_suivant() {
        // Vers l'ouest, en montée d'un mètre pour dix.
        let (centre, q) = voiture(bout(-10.0, 0.0, 6.0, false), bout(10.0, 0.0, 4.0, false)).unwrap();
        assert_eq!(centre, Vec3::new(0.0, 0.0, 5.0));
        let avant = q * Vec3::X;
        assert!(avant.x < -0.99 && (avant.z / -avant.x - 0.1).abs() < 1e-4, "{avant}");
        assert!((q * Vec3::Z).z > 0.99, "sur ses roues");
        assert!((q * Vec3::Y).distance(Vec3::NEG_Y) < 1e-4, "sa gauche au sud");
        // À l'entrée d'un tunnel, elle reste à la hauteur du bout qu'on voit ; dedans, on ne la voit plus.
        let (centre, _) = voiture(bout(-10.0, 0.0, 90.0, true), bout(10.0, 0.0, 4.0, false)).unwrap();
        assert_eq!(centre.z, 4.0);
        assert_eq!(voiture(bout(-10.0, 0.0, 90.0, true), bout(10.0, 0.0, 90.0, true)), None);
    }

    #[test]
    fn un_train_suit_ses_rails() {
        let assises = [Assise::Sol, Assise::Tablier(123), Assise::Tunnel];
        let attache = |(k, assise): (usize, Assise)| Attache { pos: BREST.offset([-20.0 * k as f32, 0.0]), assise };
        let t = TrainVue { attaches: assises.into_iter().enumerate().map(attache).collect(), ..train(7) };
        let (v, ex) = (Vue::new(BREST), Extrapolees::default());
        // Le relief n'est pas arrivé : le sol est à zéro ; le tablier, lui, dit sa hauteur.
        let poses: Vec<_> =
            bouts(&v, Some(&Terrain::default()), &ex, &t).into_iter().map(|b| (b.ici, b.cache)).collect();
        assert_eq!(poses.iter().map(|b| b.1).collect::<Vec<_>>(), [false, false, true]);
        assert!([RAIL, 12.3 + RAIL, RAIL].iter().zip(&poses).all(|(z, b)| (b.0.z - z).abs() < 1e-4), "{poses:?}");
        assert!((poses[0].0.x - poses[2].0.x - 40.0).abs() < 1e-2, "{poses:?}");
        assert!(bouts(&v, None, &ex, &t).iter().all(|b| b.ici.z == 0.0), "à plat sur la carte");
    }

    #[test]
    fn le_contour_fait_le_tour_du_train() {
        let droit = [bout(0.0, 0.0, 0.0, false), bout(-20.0, 0.0, 0.0, false)];
        let c = contour(&droit, 0.5);
        assert_eq!((c.len(), c[0], c[4]), (5, Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 2.0, 0.0)));
        assert_eq!(c[2], Vec3::new(-20.0, -2.0, 0.0));
        assert!(contour(&[], 0.5).is_empty());
    }

    #[test]
    fn on_choisit_un_train_par_n_importe_quelle_voiture() {
        let long = TrainVue {
            attaches: (0..4)
                .map(|k| Attache { pos: BREST.offset([-20.0 * k as f32, 0.0]), assise: Assise::Sol })
                .collect(),
            ..train(7)
        };
        let v = cibles(&[long], &Extrapolees::default());
        assert_eq!(v.len(), 3);
        let sous = |x: f32, y: f32| crate::selection::plus_proche(&v, BREST.offset([x, y]), 2.0);
        assert_eq!(
            [sous(-55.0, 1.0), sous(-1.0, 3.0), sous(-30.0, 5.0), sous(10.0, 0.0)],
            [Some(7), Some(7), None, None]
        );
    }
}
