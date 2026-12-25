//! Tours de guet (CONSTRUCTIONS.md) : le clic droit qui y poste des unités à pied, et la hauteur où l'on dessine et où
//! l'on choisit celles qui y sont. Le serveur les place sur la plateforme ; personne d'autre ne peut être dans l'emprise
//! d'une tour bâtie, qui ferme le passage.

use beta1_common::emprise::Emprise;
use beta1_common::geo::Pos;
use beta1_common::protocol::{BATIE, Consigne, ConstructionVue, UniteVue};

use crate::constructions::{Vue, contour, sous, vues};
use crate::ordres::{Ordres, detourner};
use crate::state::ClientState;
use crate::terrain::Terrain;

/// On montre à des unités à pied les tours à moins de cela du curseur (m).
const EN_VUE: f32 = 500.0;

/// Tours de guet bâties : leur emprise, et la hauteur de leur plateforme (m).
#[derive(Debug, Default)]
pub struct Tours(Vec<(Emprise, f32)>);

impl Tours {
    /// Celles que le client connaît.
    pub fn de(state: &ClientState) -> Tours {
        let Some(c) = state.catalogue.as_ref() else { return Tours::default() };
        let toutes = state.constructions.iter().flat_map(|(tile, l)| l.iter().map(move |v| (*tile, v)));
        let tour = |(tile, v): (_, &ConstructionVue)| {
            let t = c.constructions().get(usize::from(v.genre)).filter(|_| v.avancement == BATIE)?;
            Some((Emprise::de(t, Pos { tile, local: v.local }, v.cap), t.poste?.hauteur))
        };
        Tours(toutes.filter_map(tour).collect())
    }

    /// Celles qui se voient : aucune sur la carte, sans relief.
    pub fn vues(relief: Option<&Terrain>, state: &ClientState) -> Tours {
        relief.map_or_else(Tours::default, |_| Tours::de(state))
    }

    /// Hauteur au-dessus du sol (m) de qui est en `p` : 0, sauf en haut d'une tour.
    pub fn hauteur(&self, p: Pos) -> f32 {
        self.0.iter().find(|(e, _)| e.contient(p, 0.0)).map_or(0.0, |x| x.1)
    }
}

/// La tour de guet bâtie qu'un clic en `p` désigne : son emprise, à un mètre près.
pub fn tour_sous(state: &ClientState, p: Pos) -> Option<Vue> {
    sous(state, p, 1.0, |v, t| t.poste.filter(|_| v.batie())).map(|x| x.0)
}

/// Celles qu'on montre autour du curseur : (distance, contour).
pub fn en_vue(state: &ClientState, p: Pos) -> Vec<(f32, Vec<Pos>)> {
    let c = state.catalogue.as_ref();
    let tour = |v: &Vue| {
        v.batie() && c.is_some_and(|c| c.constructions().get(usize::from(v.genre)).is_some_and(|t| t.poste.is_some()))
    };
    vues(state, p, EN_VUE).iter().filter(|v| tour(v)).map(|v| (v.pos.distance(p), contour(c, v))).collect()
}

/// Clic droit sur une tour de guet (`tour`, demandée seulement quand des unités à pied y vont) : elles vont s'y poster,
/// les véhicules s'y rendent.
pub fn diriger(ordres: &mut Ordres, unites: &[UniteVue], tour: impl FnOnce() -> Option<Vue>) {
    let a_pied = |n: u32| unites.iter().any(|u| u.numero == n && u.vehicule.is_none());
    detourner(ordres, a_pied, || tour().map(|v| Consigne::Poster { construction: v.numero }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Extrapolees, SelectionRes};
    use crate::commandement::Ordre;
    use crate::commandement::tests::u;
    use crate::constructions::tests::{ICI, catalogue_de, types};
    use crate::designation::{Contexte, Geste, Objet};
    use crate::interface::saisie::SaisieOrdre;
    use beta1_common::catalogue::{Poste, TypeConstruction};
    use beta1_common::protocol::{Attelage, EtatVehicule, INTACTE};

    /// Plateforme de la tour d'essai (m).
    const PLATEFORME: f32 = 3.95;

    /// Une tour bâtie en `ICI` (7), un chantier de tour à 20 m (8), un soldat à 50 m (1), un camion à 60 m (2) et un
    /// soldat en haut de la tour (3).
    fn monde() -> ClientState {
        let mur = types().remove(2);
        let poste = Some(Poste { places: 4, hauteur: PLATEFORME });
        let tour = TypeConstruction { id: "tour".into(), longueur: 3.0, largeur: 3.0, hauteur: 6.0, poste, ..mur };
        let v = |numero, x: f32, avancement| ConstructionVue {
            numero,
            genre: 0,
            local: [x, 0.0],
            cap: 0,
            niveau: 0,
            avancement,
            drapeaux: 0,
            vie: INTACTE,
        };
        let en = |numero, x: f32| UniteVue { pos: ICI.offset([x, 0.0]), ..u(numero, 0, [0.0, 0.0]) };
        let etat =
            EtatVehicule { carburant: 255, passagers: 0, perte: 0, attelage: Attelage::Libre, sans_conducteur: false };
        ClientState {
            catalogue: Some(catalogue_de(vec![tour])),
            constructions: [(ICI.tile, vec![v(7, 0.0, BATIE), v(8, 20.0, 50)])].into(),
            unites: vec![en(1, 50.0), UniteVue { vehicule: Some(etat), ..en(2, 60.0) }, en(3, 0.5)],
            ..ClientState::default()
        }
    }

    /// Ce que `lire` tire du contexte où ces unités sont choisies.
    fn avec<T>(s: &ClientState, n: &[u32], saisie: SaisieOrdre, lire: impl Fn(&mut Contexte) -> T) -> T {
        let selection = crate::selection::Selection(n.iter().copied().collect());
        let sel = SelectionRes { selection, ..Default::default() };
        let (ex, terrain) = (Extrapolees::default(), Terrain::default());
        lire(&mut Contexte::new(s, &sel, &saisie, &ex, &terrain, 1.5))
    }

    #[test]
    fn qui_est_a_pied_s_y_poste() {
        let s = monde();
        let clic = |n: &[u32], x: f32| {
            let p = ICI.offset([x, 0.0]);
            avec(&s, n, SaisieOrdre::default(), |ctx| (ctx.prevoir(p).geste, ctx.droit(p)))
        };
        let poster = (vec![1], Consigne::Poster { construction: 7 });
        assert_eq!(clic(&[1], 1.0), (Geste::Poster, vec![poster.clone()]));
        // Le camion choisi avec lui s'en approche ; seul, il n'y monte pas.
        let (geste, ordres) = clic(&[1, 2], 1.0);
        assert!(geste == Geste::Poster && ordres.len() == 2 && ordres.contains(&poster), "{ordres:?}");
        assert!(clic(&[2], 1.0).1.iter().all(|o| !matches!(o.1, Consigne::Poster { .. })));
        // Ni à côté, ni dans une tour en chantier.
        for x in [6.0, 20.0] {
            assert!(clic(&[1], x).1.iter().all(|o| !matches!(o.1, Consigne::Poster { .. })), "{x}");
        }
    }

    #[test]
    fn embarquer_montre_les_tours_baties() {
        let s = monde();
        let possibles = |n: &[u32]| {
            let embarquer = SaisieOrdre { viser: Some(Ordre::Embarquer), ..Default::default() };
            avec(&s, n, embarquer, |ctx| (ctx.prevoir(ICI).geste, ctx.possibles(ICI)))
        };
        let (geste, montres) = possibles(&[1]);
        assert_eq!(geste, Geste::Poster);
        let contours = montres.iter().filter(|o| matches!(o, Objet::Contour(c) if c.len() == 4)).count();
        assert_eq!((montres.len(), contours), (1, 1));
        assert!(possibles(&[2]).1.is_empty(), "un camion n'y monte pas");
    }

    #[test]
    fn on_le_voit_et_on_le_vise_en_haut() {
        let s = monde();
        let tours = Tours::de(&s);
        assert_eq!([0.5, 6.0, 20.0].map(|x| tours.hauteur(ICI.offset([x, 0.0]))), [PLATEFORME, 0.0, 0.0]);
        assert_eq!(Tours::vues(None, &s).hauteur(ICI), 0.0, "sur la carte, tout est à plat");
        // L'œil à 100 m derrière et au-dessus de la plateforme : le rayon qui passe par elle touche le sol plus loin.
        let cibles = avec(&s, &[], SaisieOrdre::default(), |ctx| {
            ctx.oeil = Some((ICI.offset([0.5, -100.0]), 100.0 + PLATEFORME));
            ctx.cibles()
        });
        let ici = |n: u32| ICI.vector_to(cibles.iter().find(|c| c.numero == n).unwrap().pos);
        assert_eq!(ici(1), [50.0, 0.0], "au sol, rien ne change");
        let [x, y] = ici(3);
        assert!((x - 0.5).abs() < 1e-3 && (y - PLATEFORME).abs() < 1e-3, "{x} {y}");
    }
}
