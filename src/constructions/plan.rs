//! Plan en main (CONSTRUCTIONS.md, Plans) : un groupe de constructions du catalogue, posé d'un clic
//! autour de la souris, tourné d'un seizième de tour par R. Chaque élément est jugé comme le
//! serveur le jugera ; ceux qu'il refuserait sont montrés en vermillon et laissés à la pose.

use beta1_common::catalogue::{Catalogue, Plan, TypeConstruction};
use beta1_common::emprise::{Emprise, genent};
use beta1_common::geo::{Pos, TileId};

use super::{
    Accroche, EMPILE, MARGE_ZOMBIE, OCCUPEE, Placement, RIEN_DESSOUS, TERRAIN, Vue, ZOMBIES, emprise_refusee,
    ponts::Assise, ponts::assise, sous_voisins, volume_remblai,
};

/// Un plan sous la souris.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlanPose {
    /// Plan (indice dans le catalogue).
    pub plan: u16,
    pub pivot: Pos,
    /// Rotation (1/256 de tour, sens direct).
    pub tour: u8,
    /// Ses éléments, dans l'ordre du plan.
    pub elements: Vec<Placement>,
}

impl PlanPose {
    /// Éléments que le serveur refuserait, et la raison la plus fréquente.
    pub fn impossibles(&self) -> (usize, Option<&'static str>) {
        let mut raisons: Vec<(&'static str, usize)> = Vec::new();
        for r in self.elements.iter().filter_map(|x| x.refus) {
            match raisons.iter_mut().find(|x| x.0 == r) {
                Some(x) => x.1 += 1,
                None => raisons.push((r, 1)),
            }
        }
        (raisons.iter().map(|x| x.1).sum(), raisons.iter().max_by_key(|x| x.1).map(|x| x.0))
    }
}

/// Demi-diagonale de l'emprise d'un type (m) : tout son contour est à moins de cela du centre.
fn demi(t: &TypeConstruction) -> f32 {
    t.longueur.hypot(t.largeur) / 2.0
}

/// Rayon (m) du plan autour de son pivot, emprises comprises.
pub(crate) fn rayon(catalogue: &Catalogue, plan: &Plan) -> f32 {
    let types = catalogue.constructions();
    plan.elements
        .iter()
        .map(|e| e.decalage[0].hypot(e.decalage[1]) + types.get(usize::from(e.genre.0)).map_or(0.0, demi))
        .fold(0.0, f32::max)
}

/// Éléments du plan au pivot, tourné de `tour`, chacun avec le refus que le serveur lui opposerait.
/// Un plan ne se recouvre pas lui-même (le serveur le vérifie au chargement) : seules les
/// constructions déjà là gênent, et un étage tombe avec l'élément du dessous. Le remblai est compté,
/// pas dessiné : son maillage serait à refaire à chaque pas de la souris. `altitude` et
/// `constructible` : comme pour [`super::placer`] et [`super::terrain_refuse`].
pub(crate) fn valider(
    catalogue: &Catalogue,
    plan: &Plan,
    (pivot, tour): (Pos, u8),
    voisins: &[Vue],
    zombies: &[Pos],
    altitude: impl Fn(Pos) -> Option<f32>,
    constructible: impl Fn(TileId, usize) -> Option<bool>,
) -> Vec<Placement> {
    let type_de = |g: u16| catalogue.constructions().get(usize::from(g));
    let autour: Vec<(&Vue, &TypeConstruction, Emprise)> =
        voisins.iter().filter_map(|v| type_de(v.genre).map(|t| (v, t, Emprise::de(t, v.pos, v.cap)))).collect();
    let sous = sous_voisins(catalogue, voisins);
    let mut faits: Vec<Placement> = Vec::with_capacity(plan.elements.len());
    for (genre, pos, cap, niveau) in plan.poser(pivot, tour) {
        let Some(t) = type_de(genre.0) else { continue };
        let e = Emprise::de(t, pos, cap);
        let Assise { base, pente, sols } = assise(t, &e, &altitude).unwrap_or_else(|| {
            let h = altitude(pos).unwrap_or(0.0);
            Assise { base: h, pente: 0.0, sols: [h; 4] }
        });
        let base = base + t.hauteur * f32::from(niveau);
        let remblai = if niveau == 0 { volume_remblai(&e, base, sols) } else { 0.0 };
        let accroche = if niveau == 0 { Accroche::Libre } else { Accroche::Dessus };
        let sols = [base; 4];
        let x = Placement { genre: genre.0, pos, cap, niveau, accroche, base, pente, sols, remblai, refus: None };
        // L'élément du dessous : même type, même cap, même centre, un niveau plus bas.
        let porte =
            |g: u16, c: u8, n: u8, p: Pos| g == x.genre && c == cap && n + 1 == niveau && p.distance(pos) < EMPILE;
        let dessous = niveau == 0
            || faits.iter().any(|o| o.refus.is_none() && porte(o.genre, o.cap, o.niveau, o.pos))
            || voisins.iter().any(|v| !v.a_demonter() && porte(v.genre, v.cap, v.niveau, v.pos));
        let pris = || {
            autour
                .iter()
                .filter(|(v, ..)| v.niveau == niveau)
                .any(|(v, tv, ev)| v.pos.distance(pos) <= demi(t) + demi(tv) && genent((t, &e), (tv, ev)))
        };
        let zombie = || niveau == 0 && t.pont.is_none() && zombies.iter().any(|z| e.contient(*z, MARGE_ZOMBIE));
        let refus = if !dessous {
            Some(RIEN_DESSOUS)
        } else if pris() {
            Some(OCCUPEE)
        } else if zombie() {
            Some(ZOMBIES)
        } else {
            emprise_refusee(catalogue, &x, &sous, &constructible).then_some(TERRAIN)
        };
        faits.push(Placement { refus, ..x });
    }
    faits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constructions::tests::{ICI, catalogue, vue};
    use beta1_common::catalogue::{ElementPlan, IdConstruction};

    /// Deux HESCO accolés, le premier surmonté, et un mur à 10 m à l'est.
    fn plan() -> Plan {
        let e =
            |genre, x: f32, niveau| ElementPlan { genre: IdConstruction(genre), decalage: [x, 0.0], cap: 0, niveau };
        Plan { id: "essai".into(), elements: vec![e(1, 0.0, 0), e(1, 1.2, 0), e(1, 0.0, 1), e(2, 10.0, 0)] }
    }

    fn refus(voisins: &[Vue], zombies: &[Pos], tour: u8, eau: &[(TileId, usize)]) -> Vec<Option<&'static str>> {
        let terre = |t: TileId, k: usize| Some(!eau.contains(&(t, k)));
        let v = valider(&catalogue(), &plan(), (ICI, tour), voisins, zombies, |_| Some(10.0), terre);
        v.iter().map(|x| x.refus).collect()
    }

    #[test]
    fn chaque_element_du_plan_est_juge() {
        assert_eq!(refus(&[], &[], 0, &[]), [None; 4]);
        // Un étage tombe avec l'élément du dessous, pris par une construction déjà là.
        let voisin = [vue(1, ICI.offset([-1.0, 0.0]), 1, 0, 0)];
        assert_eq!(refus(&voisin, &[], 0, &[]), [Some(OCCUPEE), None, Some(RIEN_DESSOUS), None]);
        // Un zombie, puis de l'eau, sous le mur seul.
        assert_eq!(refus(&[], &[ICI.offset([10.5, 0.1])], 0, &[]), [None, None, None, Some(ZOMBIES)]);
        let c = catalogue();
        let eau = Emprise::de(&c.constructions()[2], ICI.offset([10.0, 0.0]), 0).cases();
        assert_eq!(refus(&[], &[], 0, &eau), [None, None, None, Some(TERRAIN)]);
        // D'un demi-tour, le mur passe à l'ouest : l'eau ne le gêne plus.
        assert_eq!(refus(&[], &[], 128, &eau), [None; 4]);
    }

    #[test]
    fn base_etage_et_bilan() {
        let c = catalogue();
        let v = valider(&c, &plan(), (ICI, 0), &[], &[], |_| Some(10.0), |_, _| Some(true));
        assert!((v[2].base - 11.1).abs() < 1e-4, "un étage au-dessus du sol : {}", v[2].base);
        assert!((rayon(&c, &plan()) - (10.0 + 3.0f32.hypot(0.5) / 2.0)).abs() < 1e-4);
        let mut p = PlanPose { plan: 0, pivot: ICI, tour: 0, elements: v };
        assert_eq!(p.impossibles(), (0, None));
        for (k, r) in [(0, OCCUPEE), (1, TERRAIN), (3, TERRAIN)] {
            p.elements[k].refus = Some(r);
        }
        assert_eq!(p.impossibles(), (3, Some(TERRAIN)));
    }
}
