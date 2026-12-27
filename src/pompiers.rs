//! Lutte contre le feu (A-06), en logique pure : un clic droit sur des flammes y envoie les unités
//! choisies qui ont une lance à incendie ; les autres gardent leur ordre. Une équipe à pied éteint au bout des
//! tuyaux d'un engin, qu'on voit au sol.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, TypeArme};
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{Consigne, FeuTile, Tache, U_EN_MARCHE, UniteVue};

use crate::ordres::{Ordres, detourner};

/// Rayon où un clic cherche une case en feu (m), quel que soit le zoom.
const RAYON_CLIC: [f32; 2] = [4.0, 30.0];

/// Une giclée suit la précédente un peu plus tard que la pause de sa lance (s).
const REPRISE: f64 = 0.3;

/// Le type `genre` a une lance à incendie.
fn a_lance(c: Option<&Catalogue>, genre: u16) -> bool {
    let arme = |id| c.and_then(|c| c.arme(id));
    let unite = c.and_then(|c| c.unites().get(usize::from(genre)));
    unite.is_some_and(|t| t.armes.iter().any(|d| arme(d.arme).is_some_and(|a| a.lance())))
}

/// La lance de l'unité `u`, et s'il lui reste de l'eau.
fn lance<'a>(c: &'a Catalogue, u: &UniteVue) -> Option<(&'a TypeArme, bool)> {
    let armes = c.unites().get(usize::from(u.genre))?.armes.iter().zip(u.munitions);
    armes.filter_map(|(d, reste)| Some((c.arme(d.arme)?, reste != Some(0)))).find(|(a, _)| a.lance())
}

/// Temps que coule un jet de l'arme `a` (s) : tous les coups d'une giclée ; une lance à incendie ne se ferme pas pour viser
/// ailleurs, elle coule jusqu'à la giclée suivante.
pub(crate) fn giclee(a: &TypeArme) -> f64 {
    let coups = f64::from(a.rafale[0]) * f64::from(a.intervalle);
    if a.lance() { coups + f64::from(a.pause[1]) + REPRISE } else { coups }
}

/// Les tuyaux déroulés, de l'engin à l'équipe : une équipe arrêtée qui éteint prend l'eau de l'engin arrêté le plus
/// proche, à longueur de tuyaux, comme au serveur.
pub fn tuyaux(unites: &[UniteVue], c: &Catalogue) -> Vec<[Pos; 2]> {
    let arretees = || unites.iter().filter(|u| u.drapeaux & U_EN_MARCHE == 0);
    let equipes: Vec<(Pos, f32)> = arretees()
        .filter(|u| u.tache == Tache::Eteindre)
        .filter_map(|u| Some((u.pos, lance(c, u)?.0.tuyaux)))
        .filter(|(_, longueur)| *longueur > 0.0)
        .collect();
    if equipes.is_empty() {
        return Vec::new();
    }
    let a_de_l_eau = |u: &&UniteVue| lance(c, u).is_some_and(|(a, eau)| eau && a.tuyaux == 0.0);
    let engins: Vec<Pos> = arretees().filter(a_de_l_eau).map(|u| u.pos).collect();
    let relie = |(p, longueur): (Pos, f32)| {
        let engin = engins.iter().copied().min_by(|a, b| a.distance(p).total_cmp(&b.distance(p)))?;
        (engin.distance(p) <= longueur).then_some([engin, p])
    };
    equipes.into_iter().filter_map(relie).collect()
}

/// De la végétation brûle à `rayon` m du point `p` (celui du clic, borné).
pub fn vegetation_en_feu(feux: &BTreeMap<TileId, FeuTile>, p: Pos, rayon: f32) -> bool {
    let n = (rayon.clamp(RAYON_CLIC[0], RAYON_CLIC[1]) / 2.0).ceil() as i32;
    let cases = (-n..=n).flat_map(|j| (-n..=n).map(move |i| [i as f32 * 2.0, j as f32 * 2.0]));
    cases.map(|d| p.offset(d).normalized()).any(|q| {
        let case = crate::feux::case(q.local);
        feux.get(&q.tile).is_some_and(|f| f.en_feu.contient(case))
    })
}

/// Clic droit en `p` : si le feu y est (`feu`, demandé seulement quand une lance est choisie), les
/// unités à lance qui allaient s'y rendre vont l'éteindre.
pub fn diriger(ordres: &mut Ordres, unites: &[UniteVue], c: Option<&Catalogue>, p: Pos, feu: impl FnOnce() -> bool) {
    let lance = |n: u32| unites.iter().any(|u| u.numero == n && a_lance(c, u.genre));
    detourner(ordres, lance, || feu().then_some(Consigne::Eteindre { zone: p }));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, contenu, u};
    use crate::state::sans_feu;
    use beta1_common::catalogue::{Dotation, Extinction, IdArme, IdRessource, MunitionArme, TypeArme};
    use beta1_common::protocol::Plages;

    /// Le camion du catalogue d'essai, en camion-citerne, et le fusilier.
    pub(crate) const CITERNE: u16 = 5;
    const FUSILIER: u16 = 1;

    /// Une lance à incendie de 40 m : un litre par coup, sur 2,5 m.
    pub(crate) fn lance_incendie() -> TypeArme {
        TypeArme {
            id: "lance-incendie".into(),
            munitions: vec![MunitionArme {
                ressource: IdRessource(0),
                rayon_effet: 0.0,
                efficacite: 0.0,
                obus: None,
                incendiaire: false,
                vitesse: 30.0,
                extinction: Some(Extinction { rayon: 2.5, duree: 1200.0, retardant: false }),
            }],
            portee: 40.0,
            portee_errants: 0.0,
            intervalle: 0.12,
            rafale: [20, 20],
            pause: [0.6, 0.6],
            chargeur: 20,
            rechargement: 0.0,
            reaction: [0.0, 0.0],
            touche_pres: 0.0,
            distance_touche: 40.0,
            touche_plancher: 0.0,
            facteur_mouvement: 1.0,
            portee_bruit: 300.0,
            tourelle: false,
            indirect: None,
            groupe_min: 1,
            servie: None,
            tuyaux: 0.0,
        }
    }

    /// Le catalogue d'essai, son camion avec une lance.
    pub(crate) fn catalogue() -> Catalogue {
        let mut x = contenu();
        x.armes = vec![lance_incendie()];
        x.unites[usize::from(CITERNE)].armes =
            vec![Dotation { arme: IdArme(0), coups: [2000, 0, 0, 0], a_passer: false }];
        Catalogue::new(x).unwrap()
    }

    #[test]
    fn les_lances_vont_au_feu_les_autres_gardent_leur_ordre() {
        let c = catalogue();
        let unites = [u(1, FUSILIER, [0.0, 0.0]), u(2, CITERNE, [10.0, 0.0]), u(3, CITERNE, [20.0, 0.0])];
        let clic = |feu: bool| {
            let mut o =
                vec![(vec![1, 2], Consigne::Rejoindre { but: BREST }), (vec![3], Consigne::Embarquer { vehicule: 9 })];
            diriger(&mut o, &unites, Some(&c), BREST, || feu);
            o
        };
        let y_aller = |n: &[u32]| (n.to_vec(), Consigne::Rejoindre { but: BREST });
        let embarque = (vec![3], Consigne::Embarquer { vehicule: 9 });
        assert_eq!(clic(false), [y_aller(&[1, 2]), embarque.clone()]);
        assert_eq!(clic(true), [y_aller(&[1]), embarque, (vec![2], Consigne::Eteindre { zone: BREST })]);
        // Sans lance, on ne cherche même pas le feu.
        let mut o = vec![y_aller(&[1])];
        diriger(&mut o, &unites, Some(&c), BREST, || unreachable!("aucune lance choisie"));
        assert_eq!(o, [y_aller(&[1])]);
    }

    #[test]
    fn une_equipe_au_bout_de_ses_tuyaux() {
        let mut x = contenu();
        x.armes = vec![lance_incendie(), TypeArme { id: "petite-lance".into(), tuyaux: 80.0, ..lance_incendie() }];
        let dotation = |k, l| vec![Dotation { arme: IdArme(k), coups: [l, 0, 0, 0], a_passer: false }];
        x.unites[usize::from(CITERNE)].armes = dotation(0, 2000);
        x.unites[usize::from(FUSILIER)].armes = dotation(1, 40);
        let c = Catalogue::new(x).unwrap();
        let eau = |n: u8| std::array::from_fn(|k| (k == 0).then_some(n));
        let engin = |n, d, l| UniteVue { munitions: eau(l), ..u(n, CITERNE, d) };
        let equipe = UniteVue { tache: Tache::Eteindre, munitions: eau(0), ..u(1, FUSILIER, [0.0, 0.0]) };
        let de = |unites: &[UniteVue]| tuyaux(unites, &c);
        let (vide, pres, loin) = (engin(2, [10.0, 0.0], 0), engin(3, [60.0, 0.0], 9), engin(4, [90.0, 0.0], 255));
        // Le plus proche qui a de l'eau, à longueur de tuyaux.
        assert_eq!(de(&[equipe, vide, pres, loin]), [[pres.pos, equipe.pos]]);
        assert!(de(&[equipe, vide, loin]).is_empty());
        // Ni en marche, ni sans l'ordre d'éteindre.
        let roule = UniteVue { drapeaux: U_EN_MARCHE, ..pres };
        assert!(de(&[equipe, roule]).is_empty());
        assert!(de(&[UniteVue { tache: Tache::Tenir, ..equipe }, pres]).is_empty());
    }

    #[test]
    fn des_flammes_pres_du_clic() {
        let ici = BREST.normalized();
        let k = crate::feux::case(ici.local);
        let feux = BTreeMap::from([(ici.tile, FeuTile { en_feu: Plages::depuis([k]), ..sans_feu(ici.tile) })]);
        assert!(vegetation_en_feu(&feux, BREST, 0.5));
        assert!(vegetation_en_feu(&feux, BREST.offset([3.0, 0.0]), 0.5), "à deux cases près, au moins");
        assert!(!vegetation_en_feu(&feux, BREST.offset([20.0, 0.0]), 0.5));
        assert!(vegetation_en_feu(&feux, BREST.offset([20.0, 0.0]), 25.0), "vu de haut");
        assert!(!vegetation_en_feu(&feux, BREST.offset([60.0, 0.0]), 500.0), "borné");
    }
}
