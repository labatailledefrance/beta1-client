//! Coque des navires (G-05), en logique pure : ce qu'une explosion a pris de leur barre de vie, en mots pour le panneau de
//! sélection, la gîte que prend à l'écran celui qui est avarié, et les ordres que refuse celui qui est hors de combat.

use bevy::math::Vec3;

use beta1_common::catalogue::{Catalogue, IMMOBILISE, TypeNavire};
use beta1_common::protocol::{Consigne, NavireVue};

/// Gîte (rad) d'un navire avarié, puis hors de combat.
const GITE: [f32; 2] = [0.07, 0.16];
/// Sous cette longueur (m), un bateau reste droit : on y voit son équipage à sa place.
const LONGUEUR_GITE: f32 = 40.0;
/// Écart à l'axe (m) d'un spot du pont d'envol au-delà duquel le pont reste plat, sous les aéronefs qui y sont.
const AXE: f32 = 2.0;

/// Pourquoi un navire hors de combat ne part pas.
const PERDU: &str = "Hors de combat : ce navire ne fait plus que se vider";

/// Contour d'une coque à plat, étrave en pointe, poupe carrée : son milieu, son cap (rad), sa demi-longueur et sa
/// demi-largeur (m).
pub fn trace(milieu: Vec3, cap: f32, [l, b]: [f32; 2]) -> [Vec3; 6] {
    let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
    let q = |x: f32, y: f32| milieu + avant * x + cote * y;
    [q(l, 0.0), q(l * 0.7, b), q(-l, b), q(-l, -b), q(l * 0.7, -b), q(l, 0.0)]
}

/// Il a perdu la moitié de sa barre de vie : il n'avance plus qu'au ralenti, ou plus du tout.
pub fn avarie(n: &NavireVue) -> bool {
    n.perte >= IMMOBILISE
}

/// La coque la plus touchée des navires `choisis`, en mots, et si elle est avariée ; `None` : toutes sont intactes.
pub fn en_mots<'a>(c: Option<&Catalogue>, choisis: impl Iterator<Item = &'a NavireVue>) -> Option<(String, bool)> {
    let n = choisis.filter(|n| n.perte > 0).max_by_key(|n| (n.perte, std::cmp::Reverse(n.numero)))?;
    if n.perte == u8::MAX {
        return Some(("Coque : hors de combat, il ne fait plus que se vider".to_owned(), true));
    }
    let reste = (f32::from(u8::MAX - n.perte) / 2.55).round();
    let allure = c.and_then(|c| c.navires().get(usize::from(n.genre))).map(|t| (t.allure_avarie * 100.0).round());
    let avarie = avarie(n);
    let suite = match allure.filter(|_| avarie) {
        Some(a) => format!(", avarié, à {a} % de sa vitesse ; se répare arrêté à un port tenu"),
        None => ", se répare arrêté à un port tenu".to_owned(),
    };
    Some((format!("Coque : {reste} %{suite}"), avarie))
}

/// Retire des ordres les navires hors de combat que le serveur n'écouterait pas : ils ne font plus que se vider. Pourquoi,
/// s'il y en avait.
pub fn filtrer(ordres: &mut [(Vec<u32>, Consigne)], navires: &[NavireVue]) -> Option<&'static str> {
    let perdus: Vec<u32> = navires.iter().filter(|n| n.perte == u8::MAX).map(|n| n.numero).collect();
    let mut retires = false;
    for (numeros, consigne) in ordres.iter_mut() {
        let se_vide = |n: u32| match *consigne {
            Consigne::Tenir | Consigne::Debarquer => true,
            Consigne::Transborder { navire, .. } => navire == n,
            _ => false,
        };
        let avant = numeros.len();
        numeros.retain(|n| se_vide(*n) || !perdus.contains(n));
        retires |= numeros.len() < avant;
    }
    retires.then_some(PERDU)
}

/// Gîte (rad) à laquelle dessiner un navire de type `t` qui a perdu `perte` ; `None` : il est droit.
pub fn gite(t: &TypeNavire, perte: u8) -> Option<f32> {
    let plat = t.pont.as_ref().is_some_and(|p| p.spots.iter().any(|x| x[1].abs() > AXE));
    if perte < IMMOBILISE || plat || t.longueur < LONGUEUR_GITE {
        return None;
    }
    Some(GITE[usize::from(perte == u8::MAX)])
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::PontEnvol;

    use super::*;
    use crate::commandement::tests::{avec_navires, n};

    /// Le contour ne dépasse ni de l'étrave ni de la poupe.
    #[test]
    fn le_contour_tient_dans_la_coque() {
        let milieu = Vec3::new(10.0, 20.0, 1.0);
        for cap in [0.0f32, 1.0, 4.0] {
            let t = trace(milieu, cap, [100.0, 16.0]).map(|p| (p - milieu).rotate_z(-cap));
            assert_eq!(t[0], t[5], "fermé");
            assert!((t[0] - Vec3::X * 100.0).length() < 1e-3, "{t:?}");
            assert!(t.iter().all(|p| p.x.abs() < 100.01 && p.y.abs() < 16.01 && p.z == 0.0), "{t:?}");
        }
    }

    fn touche(numero: u32, perte: u8) -> NavireVue {
        NavireVue { perte, ..n(numero, 1, 0.0) }
    }

    #[test]
    fn la_coque_la_plus_touchee_se_dit() {
        let c = avec_navires();
        let dire = |pertes: &[u8]| {
            let v: Vec<NavireVue> = (1..).zip(pertes).map(|(k, &p)| touche(k, p)).collect();
            en_mots(Some(&c), v.iter())
        };
        assert_eq!(dire(&[0, 0]), None);
        assert_eq!(dire(&[0, 51]), Some(("Coque : 80 %, se répare arrêté à un port tenu".to_owned(), false)));
        let (avarie, oui) = dire(&[204, 51]).unwrap();
        assert!(oui && avarie.starts_with("Coque : 20 %, avarié, à 50 % de sa vitesse"), "{avarie}");
        assert!(dire(&[204, 255]).is_some_and(|x| x.0.contains("hors de combat") && x.1));
    }

    #[test]
    fn hors_de_combat_il_ne_fait_que_se_vider() {
        let navires = [touche(1, 0), touche(2, 200), touche(3, u8::MAX)];
        let but = crate::commandement::tests::BREST;
        let juger = |consigne| {
            let mut o = [(vec![1, 2, 3], consigne)];
            let pourquoi = filtrer(&mut o, &navires);
            (o[0].0.clone(), pourquoi)
        };
        assert_eq!(juger(Consigne::Rejoindre { but }), (vec![1, 2], Some(PERDU)));
        for consigne in [Consigne::Tenir, Consigne::Debarquer] {
            assert_eq!(juger(consigne), (vec![1, 2, 3], None));
        }
    }

    #[test]
    fn un_navire_avarie_prend_de_la_gite() {
        let t = TypeNavire { longueur: 142.0, ..avec_navires().navires()[1].clone() };
        assert_eq!(gite(&t, IMMOBILISE - 1), None);
        assert!(gite(&t, IMMOBILISE) < gite(&t, u8::MAX));
        // Un canot, dont on voit l'équipage ; un pont où des hélicoptères sont posés sur le côté.
        assert_eq!(gite(&TypeNavire { longueur: 12.0, ..t.clone() }, u8::MAX), None);
        let pont = |y| Some(PontEnvol { hauteur: 5.0, spots: vec![[-50.0, y]], avions: false });
        assert!(gite(&TypeNavire { pont: pont(0.0), ..t.clone() }, u8::MAX).is_some());
        assert_eq!(gite(&TypeNavire { pont: pont(9.0), ..t }, u8::MAX), None);
    }
}
