//! Dépannage (SYSTEMES, véhicules), en logique pure : le véhicule qu'un clic droit fait remorquer à un
//! dépanneur, ou charger sur un porte-char, comme le serveur en jugera, la hauteur de celui qu'on porte, et ce que le
//! panneau de sélection dit des attelages et des véhicules à réparer.

use std::f32::consts::TAU;

use beta1_common::catalogue::{Catalogue, Depannage, Plateau};
use beta1_common::geo::Pos;
use beta1_common::protocol::{Attelage, Consigne, U_EN_MARCHE, UniteVue};

use crate::selection::{RAYON_VEHICULE, Selection};

/// Ce que remorque le type `genre` ; `None` : ce n'est pas un dépanneur.
fn depannage(c: Option<&Catalogue>, genre: u16) -> Option<&Depannage> {
    c?.unites().get(usize::from(genre))?.vehicule.as_ref()?.depannage.as_ref()
}

/// Le plateau du type `genre` ; `None` : ce n'est pas un porte-char.
fn plateau(c: Option<&Catalogue>, genre: u16) -> Option<Plateau> {
    depannage(c, genre)?.plateau
}

/// L'unité `numero` est un porte-char.
pub fn porte(unites: &[UniteVue], c: Option<&Catalogue>, numero: u32) -> bool {
    unites.iter().any(|u| u.numero == numero && plateau(c, u.genre).is_some())
}

/// Hauteur du véhicule `u` au-dessus du sol (m) : celle du plateau du porte-char qui le porte, une part de celle-ci
/// sur ses rampes.
pub fn hauteur(u: &UniteVue, unites: &[UniteVue], c: Option<&Catalogue>) -> f32 {
    if u.vehicule.is_none_or(|v| v.attelage != Attelage::Remorque) {
        return 0.0;
    }
    let demi = |genre: u16| Some(c?.unites().get(usize::from(genre))?.vehicule.as_ref()?.longueur / 2.0);
    let sur = |t: &UniteVue| {
        let p = plateau(c, t.genre).filter(|_| t.vehicule.is_some_and(|v| v.attelage == Attelage::Tracteur))?;
        let (v, (sin, cos)) = (t.pos.vector_to(u.pos), (f32::from(t.cap) / 256.0 * TAU).sin_cos());
        let (avant, cote) = (v[0] * cos + v[1] * sin, v[1] * cos - v[0] * sin);
        let (arriere, demi_porte) = (avant + demi(t.genre)?, demi(u.genre)?);
        let dessus = cote.abs() < 1.0 && avant < demi(t.genre)?;
        dessus.then(|| p.hauteur * (1.0 + arriere / demi_porte).clamp(0.0, 1.0))
    };
    unites.iter().filter_map(sur).fold(0.0, f32::max)
}

/// Le dépanneur `d` peut atteler `v` : à l'arrêt, endommagé ou à sec (un porte-char en prend aussi un en état), d'une
/// classe qu'il remorque, et d'aucun attelage.
fn prenable(c: Option<&Catalogue>, d: &UniteVue, v: &UniteVue) -> bool {
    let Some(e) = v.vehicule else { return false };
    let classe = c.and_then(|c| c.unites().get(usize::from(v.genre))).map(|t| t.itineraire);
    d.numero != v.numero
        && v.drapeaux & U_EN_MARCHE == 0
        && (e.perte > 0 || e.carburant == 0 || plateau(c, d.genre).is_some())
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
    /// Dépanneurs choisis qui remorquent ou portent un véhicule, croissants.
    pub tracteurs: Vec<u32>,
    /// Combien d'entre eux sont des porte-chars.
    pub porteurs: usize,
    /// Véhicules choisis qu'un dépanneur remorque.
    pub remorques: usize,
    /// Véhicules choisis qu'un porte-char porte.
    pub portes: usize,
    /// Véhicules choisis que personne à bord ne peut conduire.
    pub sans_conducteur: usize,
    /// Véhicules choisis à réparer, et la barre de vie du plus touché (%).
    pub a_reparer: Option<(usize, u8)>,
}

/// État des véhicules choisis ; `None` : rien à en dire.
pub fn etat(sel: &Selection, unites: &[UniteVue], c: Option<&Catalogue>) -> Option<Etat> {
    let mut e = Etat::default();
    for (u, v) in unites.iter().filter(|u| sel.0.contains(&u.numero)).filter_map(|u| Some((u, u.vehicule?))) {
        match v.attelage {
            Attelage::Libre => {}
            Attelage::Tracteur => {
                e.tracteurs.push(u.numero);
                e.porteurs += usize::from(plateau(c, u.genre).is_some());
            }
            Attelage::Remorque if hauteur(u, unites, c) > 0.0 => e.portes += 1,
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
        let mut dire = |n: usize, seul: &str, plusieurs: &str| match n {
            0 => {}
            1 => v.push(seul.to_owned()),
            n => v.push(format!("{n} {plusieurs}")),
        };
        let tireurs = self.tracteurs.len() - self.porteurs;
        dire(tireurs, "remorque un véhicule", "dépanneurs remorquent un véhicule");
        dire(self.porteurs, "porte un véhicule", "porte-chars portent un véhicule");
        dire(self.remorques, "remorqué par un dépanneur", "véhicules remorqués");
        dire(self.portes, "sur un porte-char", "véhicules sur un porte-char");
        (!v.is_empty()).then(|| format!("Attelage : {}", v.join(" · ")))
    }

    /// Ce que dit le bouton qui défait ces attelages.
    pub fn lacher(&self) -> &'static str {
        if self.porteurs > 0 && self.porteurs == self.tracteurs.len() { "Décharger" } else { "Dételer" }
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
        camion.depannage =
            Some(Depannage { classes: vec![IdItineraire(1)], vitesse: 7.0, attelage: 60.0, plateau: None });
        Catalogue::new(x).unwrap()
    }

    /// Le même, son camion en porte-char.
    fn porte_char() -> Catalogue {
        let mut x = contenu();
        let camion = x.unites[usize::from(CAMION)].vehicule.as_mut().unwrap();
        camion.longueur = 18.0;
        let plateau = Some(Plateau { charge: IdItineraire(1), recul: 3.5, hauteur: 1.1 });
        camion.depannage = Some(Depannage { classes: vec![IdItineraire(1)], vitesse: 7.0, attelage: 60.0, plateau });
        x.unites[usize::from(VBCI)].vehicule.as_mut().unwrap().longueur = 8.0;
        Catalogue::new(x).unwrap()
    }

    #[test]
    fn le_porte_char_prend_un_vehicule_en_etat_et_le_porte_haut() {
        let c = porte_char();
        let mut unites = vec![vehicule(1, CAMION, 0.0, 0), vehicule(2, VBCI, 60.0, 0), vehicule(3, LECLERC, 90.0, 0)];
        let choisi = Selection([1].into());
        let prenables = |unites: &[UniteVue]| -> Vec<u32> {
            a_depanner(&choisi, unites, Some(&c)).iter().map(|(v, _)| v.numero).collect()
        };
        assert_eq!(prenables(&unites), [2], "le Leclerc n'est pas de sa classe");
        assert!(porte(&unites, Some(&c), 1) && !porte(&unites, Some(&c), 2));
        assert!(!porte(&unites, Some(&catalogue()), 1));

        // Il le porte : à plat sur le plateau, à mi-hauteur sur les rampes, au sol derrière elles et à côté.
        unites[0].vehicule.as_mut().unwrap().attelage = Attelage::Tracteur;
        unites[1].vehicule.as_mut().unwrap().attelage = Attelage::Remorque;
        for (x, y, h) in [(-3.5, 0.0, 1.1), (-11.0, 0.0, 0.55), (-14.0, 0.0, 0.0), (-3.5, 5.0, 0.0), (15.0, 0.0, 0.0)] {
            unites[1].pos = BREST.offset([x, y]);
            let lu = hauteur(&unites[1], &unites, Some(&c));
            assert!((lu - h).abs() < 1e-3, "en {x} ; {y} : {lu} m");
        }
        assert_eq!(hauteur(&unites[0], &unites, Some(&c)), 0.0);
        unites[1].pos = BREST.offset([-3.5, 0.0]);
        let e = etat(&Selection([1, 2].into()), &unites, Some(&c)).unwrap();
        assert_eq!(e.attelages().as_deref(), Some("Attelage : porte un véhicule · sur un porte-char"));
        assert_eq!(e.lacher(), "Décharger");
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
        let c = catalogue();
        let mut unites =
            vec![vehicule(1, CAMION, 0.0, 0), vehicule(2, VBCI, 10.0, 51), vehicule(3, VBCI, 20.0, u8::MAX)];
        let choisies = |n: &[u32]| Selection(n.iter().copied().collect());
        // En état, ou une épave : rien à en dire.
        assert_eq!(etat(&choisies(&[1, 3]), &unites, Some(&c)), None);
        let e = etat(&choisies(&[1, 2, 3]), &unites, Some(&c)).unwrap();
        assert_eq!((e.a_reparer, e.attelages()), (Some((1, 80)), None));
        assert!(e.reparations().unwrap().starts_with("Barre de vie : 80 %"));
        unites[0].vehicule.as_mut().unwrap().attelage = Attelage::Tracteur;
        unites[2].vehicule.as_mut().unwrap().attelage = Attelage::Remorque;
        let e = etat(&choisies(&[1, 3]), &unites, Some(&c)).unwrap();
        assert_eq!((e.tracteurs.as_slice(), e.remorques, e.reparations()), ([1].as_slice(), 1, None));
        let texte = "Attelage : remorque un véhicule · remorqué par un dépanneur";
        assert_eq!((e.attelages().as_deref(), e.lacher()), (Some(texte), "Dételer"));
        // Une voiture remise en route, vide.
        assert_eq!(e.conduite(), None);
        unites[1].vehicule.as_mut().unwrap().sans_conducteur = true;
        let e = etat(&choisies(&[2]), &unites, Some(&c)).unwrap();
        assert!(e.conduite().unwrap().starts_with("Sans conducteur"));
    }
}
