//! Dépannage (SYSTEMES, véhicules), en logique pure : le véhicule qu'un clic droit fait remorquer à un
//! dépanneur, comme le serveur en jugera, et ce que le panneau de sélection dit des attelages et des
//! véhicules à réparer.

use beta1_common::catalogue::{Catalogue, Depannage};
use beta1_common::geo::Pos;
use beta1_common::protocol::{Attelage, Consigne, U_EN_MARCHE, UniteVue};

use crate::selection::{RAYON_VEHICULE, Selection};

/// Ce que remorque le type `genre` ; `None` : ce n'est pas un dépanneur.
fn depannage(c: Option<&Catalogue>, genre: u16) -> Option<&Depannage> {
    c?.unites().get(usize::from(genre))?.vehicule.as_ref()?.depannage.as_ref()
}

/// Le dépanneur `d` peut atteler `v` : à l'arrêt, endommagé ou à sec, d'une classe qu'il remorque, et
/// d'aucun attelage.
fn prenable(c: Option<&Catalogue>, d: &UniteVue, v: &UniteVue) -> bool {
    let Some(e) = v.vehicule else { return false };
    let classe = c.and_then(|c| c.unites().get(usize::from(v.genre))).map(|t| t.itineraire);
    d.numero != v.numero
        && v.drapeaux & U_EN_MARCHE == 0
        && (e.perte > 0 || e.carburant == 0)
        && e.attelage == Attelage::Libre
        && depannage(c, d.genre).zip(classe).is_some_and(|(x, k)| x.classes.contains(&k))
}

/// Véhicules que les dépanneurs choisis peuvent aller chercher : (véhicule, dépanneur le plus proche).
pub fn a_depanner<'a>(
    sel: &Selection,
    unites: &'a [UniteVue],
    c: Option<&Catalogue>,
) -> Vec<(&'a UniteVue, &'a UniteVue)> {
    let choisis: Vec<&UniteVue> =
        unites.iter().filter(|u| sel.0.contains(&u.numero) && depannage(c, u.genre).is_some()).collect();
    if choisis.is_empty() {
        return Vec::new();
    }
    let plus_proche = |v: &UniteVue| {
        let d = |u: &UniteVue| u.pos.distance(v.pos);
        let capables = choisis.iter().copied().filter(|u| prenable(c, u, v));
        capables.min_by(|a, b| d(a).total_cmp(&d(b)).then(a.numero.cmp(&b.numero)))
    };
    unites.iter().filter_map(|v| Some((v, plus_proche(v)?))).collect()
}

/// Clic droit en `p` (`rayon` : celui du clic) sur un véhicule à dépanner : le dépanneur choisi le plus
/// proche va le chercher ; les autres unités gardent leur ordre.
pub fn diriger(
    ordres: &mut Vec<(Vec<u32>, Consigne)>,
    sel: &Selection,
    unites: &[UniteVue],
    c: Option<&Catalogue>,
    p: Pos,
    rayon: f32,
) {
    let vise = a_depanner(sel, unites, c)
        .into_iter()
        .map(|(v, d)| (v.pos.distance(p), v.numero, d.numero))
        .filter(|(d, ..)| *d <= rayon + RAYON_VEHICULE)
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let Some((_, vehicule, depanneur)) = vise else { return };
    for (numeros, _) in ordres.iter_mut() {
        numeros.retain(|n| *n != depanneur);
    }
    ordres.retain(|(numeros, _)| !numeros.is_empty());
    ordres.push((vec![depanneur], Consigne::Depanner { vehicule }));
}

/// Ce que le panneau de sélection dit des attelages et des avaries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Etat {
    /// Dépanneurs choisis qui remorquent un véhicule, croissants.
    pub tracteurs: Vec<u32>,
    /// Véhicules choisis qu'un dépanneur remorque.
    pub remorques: usize,
    /// Véhicules choisis que personne à bord ne peut conduire.
    pub sans_conducteur: usize,
    /// Véhicules choisis à réparer, et la barre de vie du plus touché (%).
    pub a_reparer: Option<(usize, u8)>,
}

/// État des véhicules choisis ; `None` : rien à en dire.
pub fn etat(sel: &Selection, unites: &[UniteVue]) -> Option<Etat> {
    let mut e = Etat::default();
    for (u, v) in unites.iter().filter(|u| sel.0.contains(&u.numero)).filter_map(|u| Some((u, u.vehicule?))) {
        match v.attelage {
            Attelage::Libre => {}
            Attelage::Tracteur => e.tracteurs.push(u.numero),
            Attelage::Remorque => e.remorques += 1,
        }
        e.sans_conducteur += usize::from(v.sans_conducteur);
        // Une épave ne se répare pas.
        if (1..u8::MAX).contains(&v.perte) {
            let reste = (f32::from(u8::MAX - v.perte) / 2.55).round() as u8;
            let (n, pire) = e.a_reparer.unwrap_or((0, u8::MAX));
            e.a_reparer = Some((n + 1, pire.min(reste)));
        }
    }
    e.tracteurs.sort_unstable();
    (e != Etat::default()).then_some(e)
}

impl Etat {
    /// Attelages, en une ligne.
    pub fn attelages(&self) -> Option<String> {
        let mut v = Vec::new();
        match self.tracteurs.len() {
            0 => {}
            1 => v.push("remorque un véhicule".to_owned()),
            n => v.push(format!("{n} dépanneurs remorquent un véhicule")),
        }
        match self.remorques {
            0 => {}
            1 => v.push("remorqué par un dépanneur".to_owned()),
            n => v.push(format!("{n} véhicules remorqués")),
        }
        (!v.is_empty()).then(|| format!("Attelage : {}", v.join(" · ")))
    }

    /// Véhicules sans conducteur, en une ligne.
    pub fn conduite(&self) -> Option<String> {
        match self.sans_conducteur {
            0 => None,
            1 => Some("Sans conducteur : faire monter quelqu'un d'apte à bord".to_owned()),
            n => Some(format!("{n} véhicules sans conducteur : faire monter quelqu'un d'apte à bord")),
        }
    }

    /// Véhicules à réparer, en une ligne.
    pub fn reparations(&self) -> Option<String> {
        let (n, reste) = self.a_reparer?;
        Some(match n {
            1 => format!("Barre de vie : {reste} % · se répare en atelier ou dans une base militaire tenue"),
            _ => format!("{n} véhicules à réparer, en atelier ou dans une base militaire tenue ; le pire à {reste} %"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, contenu, u};
    use beta1_common::catalogue::IdItineraire;
    use beta1_common::protocol::EtatVehicule;

    /// Types du catalogue d'essai : un Leclerc (classe 0), un VBCI (classe 1) et un camion.
    const LECLERC: u16 = 2;
    const VBCI: u16 = 4;
    const CAMION: u16 = 5;

    fn vehicule(numero: u32, genre: u16, x: f32, perte: u8) -> UniteVue {
        let etat =
            EtatVehicule { carburant: 255, passagers: 0, perte, attelage: Attelage::Libre, sans_conducteur: false };
        UniteVue { vehicule: Some(etat), ..u(numero, genre, [x, 0.0]) }
    }

    /// Le catalogue d'essai, son camion en dépanneur qui ne remorque que la classe du VBCI.
    fn catalogue() -> Catalogue {
        let mut x = contenu();
        let camion = x.unites[usize::from(CAMION)].vehicule.as_mut().unwrap();
        camion.depannage = Some(Depannage { classes: vec![IdItineraire(1)], vitesse: 7.0, attelage: 60.0 });
        Catalogue::new(x).unwrap()
    }

    #[test]
    fn le_depanneur_le_plus_proche_va_chercher_le_vehicule() {
        let c = catalogue();
        // Deux dépanneurs ; un VBCI avarié, un Leclerc avarié trop lourd, un VBCI en état, un à sec.
        let mut unites = vec![
            vehicule(1, CAMION, 0.0, 0),
            vehicule(2, CAMION, 40.0, 0),
            vehicule(3, VBCI, 60.0, 130),
            vehicule(4, LECLERC, 90.0, 130),
            vehicule(5, VBCI, 120.0, 0),
            vehicule(6, VBCI, 150.0, 0),
        ];
        unites[5].vehicule.as_mut().unwrap().carburant = 0;
        let clic = |unites: &[UniteVue], x: f32| {
            let p = BREST.offset([x, 0.0]);
            let mut o = vec![(vec![1, 2], Consigne::Rejoindre { but: p })];
            diriger(&mut o, &Selection([1, 2].into()), unites, Some(&c), p, 1.0);
            o
        };
        let y_aller = |x: f32| Consigne::Rejoindre { but: BREST.offset([x, 0.0]) };
        for (x, vehicule) in [(60.0, 3), (150.0, 6)] {
            assert_eq!(clic(&unites, x), [(vec![1], y_aller(x)), (vec![2], Consigne::Depanner { vehicule })]);
        }
        for x in [90.0, 120.0, 300.0] {
            assert_eq!(clic(&unites, x), [(vec![1, 2], y_aller(x))], "à {x} m");
        }
        // Déjà attelé, ou qui roule : on n'y va pas pour lui.
        unites[2].vehicule.as_mut().unwrap().attelage = Attelage::Remorque;
        unites[5].drapeaux |= U_EN_MARCHE;
        assert!(a_depanner(&Selection([1, 2].into()), &unites, Some(&c)).is_empty());
    }

    #[test]
    fn ce_que_dit_le_panneau() {
        let mut unites =
            vec![vehicule(1, CAMION, 0.0, 0), vehicule(2, VBCI, 10.0, 51), vehicule(3, VBCI, 20.0, u8::MAX)];
        let choisies = |n: &[u32]| Selection(n.iter().copied().collect());
        // En état, ou une épave : rien à en dire.
        assert_eq!(etat(&choisies(&[1, 3]), &unites), None);
        let e = etat(&choisies(&[1, 2, 3]), &unites).unwrap();
        assert_eq!((e.a_reparer, e.attelages()), (Some((1, 80)), None));
        assert!(e.reparations().unwrap().starts_with("Barre de vie : 80 %"));
        unites[0].vehicule.as_mut().unwrap().attelage = Attelage::Tracteur;
        unites[2].vehicule.as_mut().unwrap().attelage = Attelage::Remorque;
        let e = etat(&choisies(&[1, 3]), &unites).unwrap();
        assert_eq!((e.tracteurs.as_slice(), e.remorques, e.reparations()), ([1].as_slice(), 1, None));
        let texte = "Attelage : remorque un véhicule · remorqué par un dépanneur";
        assert_eq!(e.attelages().as_deref(), Some(texte));
        // Une voiture remise en route, vide.
        assert_eq!(e.conduite(), None);
        unites[1].vehicule.as_mut().unwrap().sans_conducteur = true;
        let e = etat(&choisies(&[2]), &unites).unwrap();
        assert!(e.conduite().unwrap().starts_with("Sans conducteur"));
    }
}
