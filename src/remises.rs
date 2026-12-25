//! Véhicules civils abandonnés à remettre en route (SYSTEMES.md, véhicules civils trouvés), en logique pure : l'épave
//! qu'un clic droit désigne à des unités à pied, comme le serveur en jugera, et l'état où on la trouve.

use beta1_common::catalogue::Catalogue;
use beta1_common::emprise::Emprise;
use beta1_common::epaves::Trouvee;
use beta1_common::geo::Pos;
use beta1_common::protocol::{Consigne, UniteVue};

use crate::ordres::{Ordres, detourner};
use crate::relief;
use crate::terrain::Terrain;

/// On montre à des unités à pied les épaves qui peuvent repartir à moins de cela du curseur (m).
const EN_VUE: f32 = 150.0;

/// L'état d'une épave qui peut repartir, tel qu'on le dit au joueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Etat {
    /// Batterie à plat : il faut un véhicule en marche à côté.
    pub a_plat: bool,
    pub sans_cles: bool,
    /// Ce qui reste dans le réservoir (%).
    pub reservoir: u8,
    /// Ce qui reste de la barre de vie (%).
    pub barre: u8,
}

impl Etat {
    fn de(x: &Trouvee) -> Etat {
        Etat {
            a_plat: x.a_plat,
            sans_cles: x.sans_cles,
            reservoir: (x.reservoir * 100.0).round() as u8,
            barre: (f32::from(u8::MAX - x.perte) / 2.55).round() as u8,
        }
    }

    /// En une ligne ; trop abîmée, elle ne roulera pas avant l'atelier.
    pub fn texte(self) -> String {
        let mut v = Vec::new();
        if self.a_plat {
            v.push("batterie à plat (approcher un véhicule)".to_owned());
        }
        if self.sans_cles {
            v.push("sans clés".to_owned());
        }
        v.push(match self.reservoir {
            0 => "réservoir vide".to_owned(),
            r => format!("réservoir à {r} %"),
        });
        v.push(format!("barre de vie à {} %", self.barre));
        v.join(", ")
    }
}

/// Une épave qui peut repartir.
#[derive(Debug, Clone, PartialEq)]
pub struct ARemettre {
    /// Son rang dans la tile de son centre.
    pub epave: u32,
    pub emprise: Emprise,
    pub etat: Etat,
}

impl ARemettre {
    /// Son contour au sol.
    pub fn contour(&self) -> Vec<Pos> {
        let ([ax, ay], [l, w]) = (self.emprise.axe, self.emprise.demi);
        let coin = |x: f32, y: f32| self.emprise.centre.offset([x * ax - y * ay, x * ay + y * ax]);
        vec![coin(l, w), coin(-l, w), coin(-l, -w), coin(l, -w)]
    }

    /// L'ordre de la remettre en route.
    pub fn consigne(&self) -> Consigne {
        Consigne::RemettreEnRoute { pos: self.emprise.centre, epave: self.epave }
    }
}

/// Épaves qui peuvent repartir à moins de `rayon` m de `p`, la plus proche d'abord : (distance à la carrosserie, épave).
fn autour(terrain: &Terrain, c: Option<&Catalogue>, p: Pos, rayon: f32) -> Vec<(f32, ARemettre)> {
    let Some(r) = c.and_then(|c| c.epaves()).filter(|r| r.remise.is_some()) else { return Vec::new() };
    let mut v: Vec<(f32, ARemettre)> = Vec::new();
    for t in relief::autour(p, rayon) {
        v.extend(terrain.epaves(t).filter_map(|(epave, x)| {
            let emprise = x.emprise(x.modele(r)?);
            let d = emprise.distance(p);
            let etat = (d <= rayon).then(|| x.trouvee(r, epave))??;
            Some((d, ARemettre { epave, emprise, etat: Etat::de(&etat) }))
        }));
    }
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v
}

/// L'épave qu'un clic en `p` désigne (`rayon` : celui du clic), si elle peut repartir.
pub fn sous(terrain: &Terrain, c: Option<&Catalogue>, p: Pos, rayon: f32) -> Option<ARemettre> {
    autour(terrain, c, p, rayon).into_iter().next().map(|x| x.1)
}

/// Celles qu'on montre autour du curseur : (distance, contour).
pub fn en_vue(terrain: &Terrain, c: Option<&Catalogue>, p: Pos) -> impl Iterator<Item = (f32, Vec<Pos>)> {
    autour(terrain, c, p, EN_VUE).into_iter().map(|(d, x)| (d, x.contour()))
}

/// Clic droit sur une épave qui peut repartir (`epave`, demandée seulement quand des unités à pied y vont) : elles vont
/// la remettre en route, les véhicules s'y rendent.
pub fn diriger(ordres: &mut Ordres, unites: &[UniteVue], epave: impl FnOnce() -> Option<ARemettre>) {
    let a_pied = |n: u32| unites.iter().any(|u| u.numero == n && u.vehicule.is_none());
    detourner(ordres, a_pied, || epave().map(|x| x.consigne()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, u};
    use beta1_common::catalogue::IdUnite;
    use beta1_common::protocol::{Attelage, EtatVehicule};

    fn epave() -> ARemettre {
        let etat = Trouvee { unite: IdUnite(0), a_plat: true, sans_cles: false, reservoir: 0.253, perte: 51 };
        ARemettre { epave: 7, emprise: Emprise::new(BREST, 0, 4.0, 2.0), etat: Etat::de(&etat) }
    }

    #[test]
    fn son_etat_se_lit() {
        let e = epave().etat;
        assert_eq!(e.texte(), "batterie à plat (approcher un véhicule), réservoir à 25 %, barre de vie à 80 %");
        let e = Etat { a_plat: false, sans_cles: true, reservoir: 0, barre: 100 };
        assert_eq!(e.texte(), "sans clés, réservoir vide, barre de vie à 100 %");
    }

    #[test]
    fn qui_est_a_pied_y_travaille() {
        let mut camion = u(2, 5, [3.0, 0.0]);
        camion.vehicule = Some(EtatVehicule {
            carburant: 255,
            passagers: 0,
            perte: 0,
            attelage: Attelage::Libre,
            sans_conducteur: false,
        });
        let unites = [u(1, 1, [0.0, 0.0]), camion];
        let y_aller = |n: &[u32]| (n.to_vec(), Consigne::Rejoindre { but: BREST });
        let mut o = vec![y_aller(&[1, 2])];
        diriger(&mut o, &unites, || Some(epave()));
        assert_eq!(o, [y_aller(&[2]), (vec![1], Consigne::RemettreEnRoute { pos: BREST, epave: 7 })]);
        let mut o = vec![y_aller(&[1, 2])];
        diriger(&mut o, &unites, || None);
        assert_eq!(o, [y_aller(&[1, 2])]);
        // Des véhicules seuls : on ne la cherche même pas.
        let mut o = vec![y_aller(&[2])];
        diriger(&mut o, &unites, || unreachable!("personne à pied"));
        assert_eq!(o, [y_aller(&[2])]);
    }

    #[test]
    fn son_contour_est_celui_de_l_emprise() {
        let coins = epave().contour();
        assert_eq!(coins.len(), 4);
        assert!(coins.iter().all(|p| (BREST.distance(*p) - 5.0f32.sqrt()).abs() < 1e-3));
    }
}
