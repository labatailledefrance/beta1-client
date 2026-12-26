//! Transport aérien (D-05) : quels véhicules prend un aéronef posé, dans sa soute ou à l'élingue, et ce que les avions
//! choisis ont à larguer, du fret ou des parachutistes. Le serveur en juge ; ici, on dit d'avance pourquoi ce serait non.

use beta1_common::protocol::{AeronefVue, Attelage, Consigne, PhaseVol, UniteVue};

use crate::app::SelectionRes;
use crate::commandement::PORTEE_EMBARQUER;
use crate::selection::Selection;
use crate::state::ClientState;

const SANS_SOUTE: &str = "Cet aéronef ne prend pas de véhicule : il faut une soute ou une élingue";
const TROP_GRAND: &str = "Trop lourd ou trop grand pour la soute de cet avion";
const TROP_LOURD: &str = "Trop lourd pour l'élingue de cet hélicoptère";
const DEJA_CHARGE: &str = "Cet hélicoptère a déjà un véhicule sous élingue";
const PLEINE: &str = "Plus de place dans la soute avec les véhicules qui y sont";
const CHARGE: &str = "Cet avion porte du fret, ou va en charger : c'est du fret ou des véhicules";
const ATTELE: &str = "Il faut d'abord dételer ce véhicule";

/// Le véhicule `u` monte-t-il dans l'aéronef posé `a` ? Sinon, pourquoi.
pub fn monte(s: &ClientState, a: &AeronefVue, u: &UniteVue) -> Result<(), &'static str> {
    let c = s.catalogue.as_ref().ok_or(SANS_SOUTE)?;
    let motorisation = |genre: u16| c.unites().get(usize::from(genre)).and_then(|t| t.vehicule.as_ref());
    let t = c.aeronefs().get(usize::from(a.genre)).ok_or(SANS_SOUTE)?;
    let v = motorisation(u.genre).ok_or(SANS_SOUTE)?;
    match (&t.soute, &t.elingue) {
        (Some(soute), _) if !soute.accueille([], v) => return Err(TROP_GRAND),
        (Some(_), _) => {}
        (None, Some(e)) if v.masse > e.masse => return Err(TROP_LOURD),
        (None, Some(_)) if a.charge.is_some() => return Err(DEJA_CHARGE),
        (None, Some(_)) => {}
        (None, None) => return Err(SANS_SOUTE),
    }
    if u.vehicule.is_some_and(|e| e.attelage != Attelage::Libre) {
        return Err(ATTELE);
    }
    if a.fret.is_some() || a_du_fret(s, a) {
        return Err(CHARGE);
    }
    let Some(soute) = &t.soute else { return Ok(()) };
    // Ceux qui y sont, si le serveur nous les a dits.
    let a_bord = s.passagers.get(&a.numero).filter(|_| a.passagers > 0);
    let dedans = a_bord.into_iter().flatten().filter_map(|p| motorisation(p.genre));
    if soute.accueille(dedans, v) { Ok(()) } else { Err(PLEINE) }
}

/// Clic droit sur l'aéronef posé `a` : ceux de ces véhicules qu'il prend y montent, avec les soldats choisis.
pub fn monter(ordres: &mut Vec<(Vec<u32>, Consigne)>, s: &ClientState, a: &AeronefVue, vehicules: &[&UniteVue]) {
    let montent: Vec<u32> = vehicules.iter().filter(|u| monte(s, a, u).is_ok()).map(|u| u.numero).collect();
    if montent.is_empty() {
        return;
    }
    let embarquer = Consigne::Embarquer { vehicule: a.numero };
    if let Some((numeros, _)) = ordres.iter_mut().find(|(_, o)| *o == embarquer) {
        numeros.extend(montent);
        numeros.sort_unstable();
    } else {
        ordres.push((montent, embarquer));
    }
}

/// Un véhicule choisi a près de lui un avion posé où monter.
pub fn a_portee(s: &ClientState, sel: &Selection, unites: &[UniteVue]) -> bool {
    let poses = || s.aeronefs.iter().filter(|a| a.phase == PhaseVol::Pose && a.pont.is_none());
    let mut choisis = unites.iter().filter(|u| u.vehicule.is_some() && sel.0.contains(&u.numero));
    choisis.any(|u| poses().any(|a| a.pos.distance(u.pos) <= PORTEE_EMBARQUER && monte(s, a, u).is_ok()))
}

/// Pourquoi aucun de ces véhicules ne monte dans l'aéronef posé `a`.
pub fn refus(s: &ClientState, a: &AeronefVue, vehicules: &[&UniteVue]) -> Option<&'static str> {
    let refus: Vec<&'static str> = vehicules.iter().filter_map(|u| monte(s, a, u).err()).collect();
    refus.first().copied().filter(|_| refus.len() == vehicules.len())
}

/// Cet aéronef a du fret à bord, d'après la dernière cargaison reçue.
fn a_du_fret(s: &ClientState, a: &AeronefVue) -> bool {
    s.cargaisons.get(&a.numero).is_some_and(|c| c.lots.iter().any(|(_, q)| *q > 0.0))
}

/// Ce que les avions choisis ont à larguer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ALarguer {
    /// L'un d'eux a du fret à bord.
    pub fret: bool,
    /// Ceux qui ont des passagers, et d'où l'on saute.
    pub sauteurs: Vec<u32>,
}

impl ALarguer {
    /// Ce qu'ont à bord les avions choisis.
    pub fn de(s: &ClientState, sel: &SelectionRes) -> ALarguer {
        let types = |genre: u16| s.catalogue.as_ref().and_then(|c| c.aeronefs().get(usize::from(genre)));
        let connus = sel.connues.aeronefs(&s.aeronefs);
        let choisis = || connus.iter().filter(|a| sel.selection.0.contains(&a.numero));
        let saute = |a: &&AeronefVue| a.passagers > 0 && types(a.genre).is_some_and(|t| t.saut.is_some());
        ALarguer {
            fret: choisis().any(|a| a_du_fret(s, a)),
            sauteurs: choisis().filter(saute).map(|a| a.numero).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::{Catalogue, Elingue, Saut, SouteVehicules};
    use beta1_common::protocol::{CargaisonVue, EtatVehicule, PassagerVue};

    use super::*;
    use crate::commandement::tests::{contenu, u};
    use crate::selection::tests::nh90;

    /// Le catalogue d'essai : l'aéronef 0 a une soute de 30 t et l'on en saute, l'unité 4 (VBCI) pèse 25 t.
    fn monde(soute: Option<SouteVehicules>) -> ClientState {
        let mut x = contenu();
        x.aeronefs[0].soute = soute;
        x.aeronefs[0].saut = Some(Saut { hauteur: 300.0, descente: 6.0, intervalle: 25.0 });
        ClientState { catalogue: Catalogue::new(x).ok(), aeronefs: vec![avion()], ..ClientState::default() }
    }

    const SOUTE: SouteVehicules = SouteVehicules { masse: 30_000.0, longueur: 17.0, largeur: 4.0 };

    fn avion() -> AeronefVue {
        nh90(20, [40.0, 0.0], PhaseVol::Pose)
    }

    fn vbci(numero: u32) -> UniteVue {
        let etat =
            EtatVehicule { carburant: 255, passagers: 0, perte: 0, attelage: Attelage::Libre, sans_conducteur: false };
        UniteVue { vehicule: Some(etat), ..u(numero, 4, [0.0, 0.0]) }
    }

    #[test]
    fn la_soute_prend_ce_qui_y_tient() {
        let (a, v) = (avion(), vbci(9));
        assert_eq!(monte(&monde(Some(SOUTE)), &a, &v), Ok(()));
        assert_eq!(monte(&monde(None), &a, &v), Err(SANS_SOUTE));
        let etroite = SouteVehicules { largeur: 2.0, ..SOUTE };
        assert_eq!(monte(&monde(Some(etroite)), &a, &v), Err(TROP_GRAND));
        let mut attele = v;
        attele.vehicule = v.vehicule.map(|e| EtatVehicule { attelage: Attelage::Tracteur, ..e });
        assert_eq!(monte(&monde(Some(SOUTE)), &a, &attele), Err(ATTELE));
        // Un VBCI y est déjà : il ne reste pas 25 t.
        let mut s = monde(Some(SOUTE));
        s.passagers.insert(20, vec![PassagerVue { numero: 8, genre: 4, etat: 0 }]);
        assert_eq!(monte(&s, &AeronefVue { passagers: 1, ..a }, &v), Err(PLEINE));
        // Il en est redescendu : la liste ne compte plus.
        assert_eq!(monte(&s, &a, &v), Ok(()));
        // Du fret à bord.
        s.cargaisons
            .insert(20, CargaisonVue { numero: 20, lots: vec![(0, 10.0)], emballes: vec![], conteneurs: vec![] });
        assert_eq!(monte(&s, &a, &v), Err(CHARGE));
    }

    #[test]
    fn l_elingue_prend_un_vehicule_leger() {
        let sous_elingue = |masse| {
            let mut x = contenu();
            x.aeronefs[0].elingue = Some(Elingue { masse, longueur: 12.0, vitesse: 36.0 });
            ClientState { catalogue: Catalogue::new(x).ok(), ..ClientState::default() }
        };
        let (a, v) = (avion(), vbci(9));
        assert_eq!(monte(&sous_elingue(30_000.0), &a, &v), Ok(()));
        assert_eq!(monte(&sous_elingue(4_000.0), &a, &v), Err(TROP_LOURD));
        let pris = AeronefVue { charge: Some(4), ..a };
        assert_eq!(monte(&sous_elingue(30_000.0), &pris, &v), Err(DEJA_CHARGE));
    }

    #[test]
    fn les_vehicules_montent_avec_les_soldats() {
        let (s, a) = (monde(Some(SOUTE)), avion());
        let embarquer = Consigne::Embarquer { vehicule: 20 };
        let mut ordres = vec![(vec![1, 12], embarquer.clone())];
        monter(&mut ordres, &s, &a, &[&vbci(9)]);
        assert_eq!(ordres, [(vec![1, 9, 12], embarquer.clone())]);
        let mut seul = Vec::new();
        monter(&mut seul, &s, &a, &[&vbci(9)]);
        assert_eq!(seul, [(vec![9], embarquer)]);
        // Aucun n'y tient : pas d'ordre, et on dit pourquoi.
        let sans = monde(None);
        let mut rien = Vec::new();
        monter(&mut rien, &sans, &a, &[&vbci(9)]);
        assert!(rien.is_empty());
        assert_eq!(refus(&sans, &a, &[&vbci(9)]), Some(SANS_SOUTE));
        assert_eq!((refus(&s, &a, &[&vbci(9)]), refus(&s, &a, &[])), (None, None));
        // Le bouton Embarquer s'allume pour lui, près de l'avion.
        let choisi = Selection([9].into());
        assert!(a_portee(&s, &choisi, &[vbci(9)]) && !a_portee(&sans, &choisi, &[vbci(9)]));
        assert!(!a_portee(&s, &Selection::default(), &[vbci(9)]));
    }

    #[test]
    fn ce_que_les_avions_choisis_ont_a_larguer() {
        let mut s = monde(Some(SOUTE));
        let mut sel = SelectionRes::default();
        assert_eq!(ALarguer::de(&s, &sel), ALarguer::default());
        sel.selection.0.insert(20);
        assert_eq!(ALarguer::de(&s, &sel), ALarguer::default());
        s.aeronefs[0].passagers = 8;
        assert_eq!(ALarguer::de(&s, &sel), ALarguer { fret: false, sauteurs: vec![20] });
        s.cargaisons
            .insert(20, CargaisonVue { numero: 20, lots: vec![(0, 10.0)], emballes: vec![], conteneurs: vec![] });
        assert!(ALarguer::de(&s, &sel).fret);
    }
}
