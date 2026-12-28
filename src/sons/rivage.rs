//! La mer s'entend : le ressac, depuis la côte la plus proche du point visé, et la houle au large. L'un et l'autre sont
//! d'autant plus forts que les vagues de la météo locale sont hautes.

use beta1_common::geo::Pos;

use super::cote::Ecoute;
use super::{Boucle, Portee, Voulue, volume};

const RESSAC: Portee = Portee { reference: 220.0, gain: 0.7 };
const HOULE: Portee = Portee { reference: 300.0, gain: 0.6 };
/// Distances (m) du point visé où la mer se cherche, dans chacune des [`DIRECTIONS`].
const RAYONS: [f32; 8] = [30.0, 70.0, 140.0, 260.0, 450.0, 750.0, 1200.0, 1800.0];
const DIRECTIONS: usize = 16;
/// Demi-pas de la recherche du bord entre deux rayons : à quelques mètres près.
const AFFINAGE: usize = 6;
/// Distances (m) de la côte où la houle commence à s'entendre, puis s'entend tout entière.
const LARGE: (f32, f32) = (150.0, 900.0);

/// La mer autour du point visé.
#[derive(Debug, Default)]
pub(super) struct Rivage {
    /// Le point visé est en mer.
    en_mer: bool,
    /// Part de la mer alentour (0 à 1).
    pub part: f32,
    /// Bords de l'eau, un par direction où il y en a un.
    bords: Vec<Pos>,
}

/// Le rivage autour de `centre` ; `mer` : ce point est-il en mer, si on le sait ?
pub(super) fn chercher(centre: Pos, mer: impl Fn(Pos) -> Option<bool>) -> Rivage {
    let Some(en_mer) = mer(centre) else { return Rivage::default() };
    let (mut connus, mut mouilles, mut bords) = (1, usize::from(en_mer), Vec::new());
    for k in 0..DIRECTIONS {
        let (s, c) = (k as f32 / DIRECTIONS as f32 * std::f32::consts::TAU).sin_cos();
        let a = |r: f32| centre.offset([r * c, r * s]);
        let mut pres = 0.0;
        let mut trouve = false;
        for r in RAYONS {
            let Some(m) = mer(a(r)) else { break };
            connus += 1;
            mouilles += usize::from(m);
            if !trouve && m != en_mer {
                trouve = true;
                let (mut dedans, mut dehors) = (pres, r);
                for _ in 0..AFFINAGE {
                    let milieu = (dedans + dehors) / 2.0;
                    let place = if mer(a(milieu)) == Some(en_mer) { &mut dedans } else { &mut dehors };
                    *place = milieu;
                }
                bords.push(a(dehors));
            }
            pres = r;
        }
    }
    Rivage { en_mer, part: mouilles as f32 / connus as f32, bords }
}

/// Ressac et houle, sous des vagues de `vagues` m ; `ici` : ce que l'oreille entend d'un point.
pub(super) fn voulues(r: &Rivage, centre: Pos, vagues: f32, ici: impl Fn(Pos) -> Ecoute) -> Vec<Voulue<'static>> {
    let mut voulues = Vec::new();
    let entendus: Vec<Ecoute> = r.bords.iter().map(|p| ici(*p)).collect();
    if let Some(d) = entendus.iter().map(|e| e.distance).min_by(f32::total_cmp) {
        // Le côté de tout le rivage, le plus proche d'abord : il ne saute pas d'un bord à l'autre d'une ria.
        let poids = |e: &Ecoute| (d.max(1.0) / e.distance.max(1.0)).powi(4);
        let cote = entendus.iter().map(|e| poids(e) * e.cote).sum::<f32>() / entendus.iter().map(poids).sum::<f32>();
        // Même à l'abri, l'eau clapote.
        let force = 0.4 + 0.6 * (vagues / 2.5).min(1.0);
        let volume = volume(RESSAC, d) * force;
        voulues.push(Voulue { boucle: Boucle::Vagues, volume, vitesse: 1.0, nom: Some("vagues"), cote: Some(cote) });
    }
    if r.en_mer {
        let cote = r.bords.iter().map(|p| centre.distance(*p)).fold(f32::INFINITY, f32::min);
        let large = ((cote - LARGE.0) / (LARGE.1 - LARGE.0)).clamp(0.0, 1.0);
        let force = 0.3 + 0.7 * (vagues / 3.0).min(1.0);
        voulues.push(Voulue::fond(Boucle::Houle, volume(HOULE, ici(centre).distance) * force * large, "houle"));
    }
    voulues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;

    /// Une côte droite : la mer à l'ouest de `x` m à l'est de Brest.
    fn cote(x: f32) -> impl Fn(Pos) -> Option<bool> {
        move |p| {
            let d = (p.tile.ix - BREST.tile.ix) as f32 * 1000.0 + p.local[0] - BREST.local[0];
            Some(d < x)
        }
    }

    /// Ressac et houle au-dessus de `BREST`, la caméra à `haut` m, regardant le nord.
    fn entendre(x: f32, vagues: f32, haut: f32) -> [Option<(f32, Option<f32>)>; 2] {
        let r = chercher(BREST, cote(x));
        let v = voulues(&r, BREST, vagues, |p| {
            let dx = (p.tile.ix - BREST.tile.ix) as f32 * 1000.0 + p.local[0] - BREST.local[0];
            let distance = BREST.distance(p).hypot(haut);
            Ecoute { distance, cote: dx / distance }
        });
        [Boucle::Vagues, Boucle::Houle].map(|b| v.iter().find(|x| x.boucle == b).map(|x| (x.volume, x.cote)))
    }

    #[test]
    fn le_ressac_vient_de_la_cote_la_plus_proche() {
        let [Some((pres, Some(a_gauche))), None] = entendre(-300.0, 1.0, 100.0) else {
            panic!("ressac seul, à terre")
        };
        assert!(pres > 0.2 && a_gauche < -0.5, "{pres} {a_gauche}");
        // Plus loin, plus haut ou par mer calme : plus bas, mais encore là à 1,5 km.
        let volume = |x, vagues, haut| entendre(x, vagues, haut)[0].map_or(0.0, |v| v.0);
        assert!(volume(-1500.0, 1.0, 100.0) < pres / 2.0 && volume(-1500.0, 1.0, 100.0) > 0.05);
        assert!(volume(-300.0, 1.0, 1500.0) < pres / 2.0);
        assert!(volume(-300.0, 0.0, 100.0) < pres && volume(-300.0, 4.0, 100.0) > pres);
        assert_eq!(entendre(-5000.0, 6.0, 100.0), [None, None], "loin dans les terres");
    }

    #[test]
    fn la_houle_s_entend_au_large() {
        let [Some(_), Some((bord, _))] = entendre(100.0, 2.0, 100.0) else { panic!("près de la côte") };
        assert_eq!(bord, 0.0, "contre la côte, le ressac seul");
        let [None, Some((large, None))] = entendre(5000.0, 2.0, 100.0) else { panic!("au large") };
        assert!(large > 0.3, "{large}");
        let calme = entendre(5000.0, 0.2, 100.0)[1].map_or(0.0, |v| v.0);
        assert!(calme > 0.05 && calme < large / 2.0, "{calme}");
    }

    #[test]
    fn un_sol_pas_encore_recu_ne_s_entend_pas() {
        let r = chercher(BREST, |_| None);
        assert!(voulues(&r, BREST, 3.0, |_| Ecoute { distance: 10.0, cote: 0.0 }).is_empty());
        assert_eq!(r.part, 0.0);
    }
}
