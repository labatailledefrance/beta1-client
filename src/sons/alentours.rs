//! Bruits d'alentour, en boucle (E-01) : ce qui se passe près de l'oreille, sans unité qui en soit la source.
//!
//! - **Incendie** : la tile en feu la plus proche.
//! - **Eau** (A-06) : la lance qui coule et le largage qui tombe les plus proches, au bruit que leur donnent les données du
//!   jeu. Une lance ne s'entend pas à chaque tir : elle coule d'une giclée à l'autre.
//! - **Chantiers** : les plus proches où l'on travaille, au bruit d'un outil, et les engins qui y sont.
//! - **Ville** : le vent dans les rues désertes.

use beta1_common::affichage::bruits::Occasion;
use beta1_common::catalogue::{TypeArme, TypeConstruction};
use beta1_common::geo::Pos;
use beta1_common::protocol::{Tache, TirVue, U_EN_MARCHE};
use bevy::prelude::*;

use super::cote::Ecoute;
use super::{Boucle, Portee, Voulue, bruit_de_munition, plus_forts, situe, volume};
use crate::state::ClientState;
use crate::terrain::Terrain;
use crate::vue::Vue;

const LANCE: Portee = Portee { reference: 20.0, gain: 0.5 };
const LARGAGE: Portee = Portee { reference: 120.0, gain: 0.7 };
const CHANTIER: Portee = Portee { reference: 15.0, gain: 0.4 };
const ENGIN: Portee = Portee { reference: 30.0, gain: 0.45 };
const INCENDIE: Portee = Portee { reference: 150.0, gain: 0.4 };
/// Bâtiments d'une tile à partir desquels c'est une ville.
const VILLE: usize = 300;

/// Lances qui coulent : d'où, leur arme (son rang au catalogue), et jusqu'à quand (s).
#[derive(Default)]
pub(super) struct Lances(Vec<(Pos, u16, f32)>);

impl Lances {
    /// La lance `arme` tire `t`, à l'instant `maintenant` (s) : elle coule jusqu'à la giclée suivante.
    pub(super) fn ouvrir(&mut self, t: &TirVue, arme: &TypeArme, maintenant: f32) {
        let fin = maintenant + crate::pompiers::giclee(arme) as f32;
        match self.0.iter_mut().find(|(de, a, _)| *de == t.de && *a == t.arme) {
            Some(l) => l.2 = fin,
            None => self.0.push((t.de, t.arme, fin)),
        }
    }

    /// Oublie celles qui ne coulent plus.
    pub(super) fn fermer(&mut self, maintenant: f32) {
        self.0.retain(|l| l.2 > maintenant);
    }
}

/// Les bruits d'alentour du point visé ; `ici` : ce que l'oreille entend d'un point, à une hauteur (m) ; `bas` : 1 au ras
/// du sol, 0 de haut.
pub(super) fn voulues<'a>(
    etat: &'a ClientState,
    lances: &Lances,
    (v, terrain): (&Vue, &Terrain),
    ici: &impl Fn(Pos, f32) -> Ecoute,
    bas: f32,
) -> Vec<Voulue<'a>> {
    let mut voulues = Vec::new();
    // D'autant plus fort qu'elle brûle.
    if let Some((d, n)) = incendie_proche(etat, ici) {
        let vol = volume(INCENDIE, d) * (n as f32 / 400.0).clamp(0.2, 1.0);
        voulues.push(Voulue::fond(Boucle::Incendie, vol, "incendie"));
    }
    voulues.extend(lance_proche(etat, lances, ici));
    voulues.extend(largage_proche(etat, ici));
    voulues.extend(chantiers(etat, v, ici));
    let deserte = terrain.bati(v.centre.tile).is_some_and(|b| b.bats.len() >= VILLE);
    if deserte && etat.meteo.pluie_mmh() <= 0.0 {
        voulues.push(Voulue::fond(Boucle::Ville, 0.12 * bas, "ville-vide"));
    }
    voulues
}

/// Distance (m) de l'oreille à la tile en feu la plus proche, et nombre de ses cases en feu.
fn incendie_proche(etat: &ClientState, ici: &impl Fn(Pos, f32) -> Ecoute) -> Option<(f32, u32)> {
    let cases = |f| crate::fumee::objets(f).map(|x| x.1).sum::<u32>();
    let en_feu = etat.feux.iter().map(|(t, f)| (t, f.en_feu.len() + cases(f))).filter(|(_, n)| *n > 0);
    en_feu
        .map(|(t, n)| ((ici(Pos { tile: *t, local: [0.0; 2] }, 0.0).distance - 500.0).max(0.0), n))
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// La lance qui coule la plus proche.
fn lance_proche<'a>(etat: &'a ClientState, lances: &Lances, ici: &impl Fn(Pos, f32) -> Ecoute) -> Option<Voulue<'a>> {
    let ecoutees = lances.0.iter().map(|(p, arme, _)| (ici(*p, 1.0), *arme));
    let (e, arme) = ecoutees.min_by(|a, b| a.0.distance.total_cmp(&b.0.distance))?;
    let id = &etat.catalogue.as_ref()?.armes().get(usize::from(arme))?.id;
    let nom = etat.affichage.as_ref()?.bruit(Occasion::Tir, id)?;
    Some(situe(Boucle::Lance, (LANCE, e, 1.0), 1.0, Some(nom)))
}

/// La part d'eau ou de retardant qui tombe le plus près.
fn largage_proche<'a>(etat: &'a ClientState, ici: &impl Fn(Pos, f32) -> Ecoute) -> Option<Voulue<'a>> {
    let bombes = etat.catalogue.as_ref()?.bombes();
    let eau = etat.munitions.iter().filter(|m| bombes.get(usize::from(m.bombe)).is_some_and(|b| b.eau.is_some()));
    let ecoutees = eau.map(|m| (ici(m.pos, f32::from(m.hauteur) / 10.0), m.bombe));
    let (e, bombe) = ecoutees.min_by(|a, b| a.0.distance.total_cmp(&b.0.distance))?;
    let nom = bruit_de_munition(etat, bombe, Occasion::Depart)?;
    Some(situe(Boucle::Largage, (LARGAGE, e, 1.0), 1.0, Some(nom)))
}

/// Les chantiers où l'on travaille et les engins qui bâtissent, les plus forts, autour du point visé.
fn chantiers<'a>(etat: &'a ClientState, v: &Vue, ici: &impl Fn(Pos, f32) -> Ecoute) -> Vec<Voulue<'a>> {
    let Some(c) = &etat.catalogue else { return Vec::new() };
    let centre = v.centre.tile;
    let proches =
        etat.constructions.iter().filter(|(t, _)| t.ix.abs_diff(centre.ix) < 2 && t.iy.abs_diff(centre.iy) < 2);
    let outils = proches.flat_map(|(&tile, l)| {
        l.iter().filter(|x| crate::constructions::avance(x)).filter_map(move |x| {
            let nom = outil(c.constructions().get(usize::from(x.genre))?, x.numero);
            let e = ici(Pos { tile, local: x.local }, 1.0);
            Some(situe(Boucle::Chantier(x.numero), (CHANTIER, e, 1.0), 1.0, Some(nom)))
        })
    });
    let a_l_oeuvre = etat.unites.iter().filter(|u| u.vehicule.is_some() && u.tache == Tache::Batir);
    let engins = a_l_oeuvre
        .filter(|u| u.drapeaux & U_EN_MARCHE == 0)
        .map(|u| situe(Boucle::Engin(u.numero), (ENGIN, ici(u.pos, 1.0), 1.0), 1.0, Some("chantier-engin")));
    let forts = |l: Vec<(f32, Voulue<'a>)>, n| plus_forts(l, n).into_iter().map(|(_, x)| x);
    let outils = forts(outils.map(|x| (x.volume, x)).collect(), 3);
    outils.chain(forts(engins.map(|x| (x.volume, x)).collect(), 2)).collect()
}

/// L'outil qu'on entend sur le chantier `numero` : la pelle pour la terre et les pistes, sinon l'un ou l'autre.
fn outil(t: &TypeConstruction, numero: u32) -> &'static str {
    match numero % 3 {
        _ if t.terrassement.is_some() || t.piste.is_some() => "chantier-pelle",
        0 => "chantier-scie",
        1 => "chantier-pelle",
        _ => "chantier-marteau",
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::affichage::bruits::Bruit;
    use beta1_common::affichage::{Affichage, Contenu};
    use beta1_common::protocol::{C_MATERIAUX, ConstructionVue};

    use super::*;
    use crate::chargeurs::tests::{LANCE as LANCE_ESSAI, armes};
    use crate::commandement::tests::BREST;

    /// Ce qu'entend une oreille posée à `BREST`.
    fn ici(p: Pos, h: f32) -> Ecoute {
        Ecoute { distance: BREST.distance(p).hypot(h), cote: 0.0 }
    }

    fn tir(x: f32) -> TirVue {
        let de = BREST.offset([x, 0.0]);
        TirVue::new(de, 0.0, de.offset([20.0, 0.0]), false, LANCE_ESSAI, 0).unwrap()
    }

    #[test]
    fn une_lance_s_entend_d_une_giclee_a_l_autre() {
        let catalogue = armes();
        let arme = &catalogue.armes()[usize::from(LANCE_ESSAI)];
        let mut l = Lances::default();
        l.ouvrir(&tir(0.0), arme, 10.0);
        l.ouvrir(&tir(30.0), arme, 10.0);
        // La giclée suivante de la première prolonge la première.
        l.ouvrir(&tir(0.0), arme, 13.0);
        l.fermer(14.0);
        assert_eq!(l.0.len(), 1);
        let bruits = vec![Bruit { occasion: Occasion::Tir, id: arme.id.clone(), son: "lance-incendie".into() }];
        let contenu = crate::batiments::tests::affichage().contenu().clone();
        let affichage = Affichage::new(Contenu { bruits, ..contenu }).unwrap_or_else(|_| panic!());
        let mut etat = ClientState { catalogue: Some(catalogue.clone()), ..ClientState::default() };
        assert!(lance_proche(&etat, &l, &ici).is_none(), "sans bruit dans les données du jeu, rien");
        etat.affichage = Some(affichage);
        let x = lance_proche(&etat, &l, &ici).unwrap();
        assert_eq!((x.boucle, x.nom, x.volume), (Boucle::Lance, Some("lance-incendie"), LANCE.gain));
        l.fermer(20.0);
        assert!(lance_proche(&etat, &l, &ici).is_none());
    }

    #[test]
    fn un_chantier_s_entend_quand_on_y_travaille() {
        use beta1_common::catalogue::Catalogue;
        let contenu = beta1_common::catalogue::Contenu {
            constructions: crate::constructions::tests::types(),
            ..crate::commandement::tests::contenu()
        };
        let chantier = |numero, drapeaux| ConstructionVue {
            numero,
            genre: 0,
            local: BREST.local,
            cap: 0,
            niveau: 0,
            avancement: 90,
            drapeaux,
            vie: 255,
        };
        let v = Vue::new(BREST);
        let etat = |x| ClientState {
            catalogue: Some(Catalogue::new(contenu.clone()).unwrap()),
            constructions: [(BREST.tile, vec![x])].into(),
            ..ClientState::default()
        };
        let entendus = |x| chantiers(&etat(x), &v, &ici).iter().map(|x| x.boucle).collect::<Vec<_>>();
        assert_eq!(entendus(chantier(4, 0)), [Boucle::Chantier(4)]);
        assert!(entendus(chantier(4, C_MATERIAUX)).is_empty(), "il attend ses matériaux");
    }
}
