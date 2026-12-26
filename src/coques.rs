//! Coque des navires (G-05), en logique pure : ce qu'une explosion a pris de leur barre de vie, en mots pour le panneau de
//! sélection, et la gîte que prend à l'écran celui qui est avarié.

use beta1_common::catalogue::{Catalogue, IMMOBILISE, TypeNavire};
use beta1_common::protocol::NavireVue;

/// Gîte (rad) d'un navire avarié, puis hors de combat.
const GITE: [f32; 2] = [0.07, 0.16];
/// Sous cette longueur (m), un bateau reste droit : on y voit son équipage à sa place.
const LONGUEUR_GITE: f32 = 40.0;
/// Écart à l'axe (m) d'un spot du pont d'envol au-delà duquel le pont reste plat, sous les aéronefs qui y sont.
const AXE: f32 = 2.0;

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
