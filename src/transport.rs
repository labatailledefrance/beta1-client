//! Transport aérien (D-05) : quels véhicules prend un aéronef posé, dans sa soute ou à l'élingue, et ce que les avions
//! choisis ont à larguer, du fret ou des parachutistes. Le serveur en juge ; ici, on dit d'avance pourquoi ce serait non.

use beta1_common::catalogue::{Catalogue, Motorisation};
use beta1_common::protocol::{AeronefVue, Attelage, Consigne, PhaseVol, U_EN_MARCHE, UniteVue};

use crate::app::SelectionRes;
use crate::commandement::{PORTEE_EMBARQUER, a_fret};
use crate::selection::{self, Selection};
use crate::state::ClientState;

const SANS_SOUTE: &str = "Cet aéronef ne prend pas de véhicule";
const TROP_GRAND: &str = "Trop lourd ou trop grand pour la soute de cet avion";
const TROP_LOURD: &str = "Trop lourd pour l'élingue de cet hélicoptère";
const DEJA_CHARGE: &str = "Cet hélicoptère a déjà un véhicule sous élingue";
const PLEINE: &str = "Plus de place dans la soute avec les véhicules qui y sont";
const CHARGE: &str = "Cet avion porte déjà du fret";
const EAU: &str = "Soute pleine d'eau ou de retardant : choisissez d'abord le transport dans son armement";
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
    if !selection::transporte(t, a) {
        return Err(EAU);
    }
    if a.fret.is_some() || a_du_fret(s, a) {
        return Err(CHARGE);
    }
    let (a_pied, dedans) = a_bord(s, c, a);
    if t.embarque(a_pied, &dedans, Some(v)) { Ok(()) } else { Err(PLEINE) }
}

/// Ceux qui sont à bord de `a`, si le serveur nous les a dits : combien à pied, et leurs véhicules.
fn a_bord<'a>(s: &ClientState, c: &'a Catalogue, a: &AeronefVue) -> (usize, Vec<&'a Motorisation>) {
    let tous: Vec<Option<&Motorisation>> = match s.passagers.get(&a.numero).filter(|_| a.passagers > 0) {
        Some(p) => p.iter().map(|p| c.unites().get(usize::from(p.genre))?.vehicule.as_ref()).collect(),
        None => Vec::new(),
    };
    let vehicules: Vec<&Motorisation> = tous.iter().copied().flatten().collect();
    (tous.len() - vehicules.len(), vehicules)
}

/// Places à pied libres de `a`, comptées comme le serveur : un véhicule en soute en prend. Ceux qui sont à bord pas encore
/// connus, chacun compte pour une place.
pub fn places_libres(s: &ClientState, c: &Catalogue, a: &AeronefVue) -> Option<u16> {
    let t = c.aeronefs().get(usize::from(a.genre))?;
    let (a_pied, dedans) = a_bord(s, c, a);
    if a_pied + dedans.len() != usize::from(a.passagers) {
        return Some(t.places.saturating_sub(a.passagers.into()));
    }
    let prise = dedans.iter().map(|v| v.longueur).fold(0.0, |x, y| x + y);
    Some(t.places_a_pied(prise).saturating_sub(a_pied) as u16)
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

/// Pourquoi aucun de ces véhicules, ni les soldats choisis (`soldats` : il y en a), ne monte dans l'aéronef posé `a`.
pub fn refus(s: &ClientState, a: &AeronefVue, soldats: bool, vehicules: &[&UniteVue]) -> Option<&'static str> {
    let t = s.catalogue.as_ref().and_then(|c| c.aeronefs().get(usize::from(a.genre)));
    if soldats && t.is_some_and(|t| t.places > 0 && !selection::transporte(t, a)) {
        return Some(EAU);
    }
    let refus: Vec<&'static str> = vehicules.iter().filter_map(|u| monte(s, a, u).err()).collect();
    refus.first().copied().filter(|_| refus.len() == vehicules.len())
}

/// Il a des passagers ou du fret à bord, ou va en charger : sa soute n'est pas à prendre.
pub fn occupe(s: &ClientState, a: &AeronefVue) -> bool {
    a.passagers > 0 || a.fret.is_some() || a_du_fret(s, a)
}

/// Un véhicule logistique à l'arrêt ravitaille et arme ce qui est à moins de cela de lui (m), comme le serveur
/// (`RAYON_MOBILE` de sa logistique).
const RAYON_MOBILE: f32 = 25.0;

/// Véhicules logistiques où l'aéronef `a`, posé à terre, prend son armement : à l'arrêt, près de lui.
pub fn armuriers<'a>(s: &'a ClientState, a: &'a AeronefVue) -> impl Iterator<Item = &'a UniteVue> {
    let pose = a.phase == PhaseVol::Pose && a.pont.is_none();
    let c = s.catalogue.as_ref();
    let sert = move |u: &&UniteVue| {
        u.drapeaux & U_EN_MARCHE == 0 && u.pos.distance(a.pos) <= RAYON_MOBILE && a_fret(c, u.genre)
    };
    s.unites.iter().filter(move |_| pose).filter(sert)
}

/// Leurs numéros, pour les `aeronefs` choisis qui ont un armement : le serveur ne dit la cargaison que de ceux qu'on suit.
pub fn armuriers_a_suivre(s: &ClientState, sel: &Selection, aeronefs: &[AeronefVue]) -> Vec<u32> {
    let types = s.catalogue.as_ref().map_or(&[][..], |c| c.aeronefs());
    let arme = |a: &&AeronefVue| {
        types.get(usize::from(a.genre)).is_some_and(|t| t.chargements.iter().any(|x| x.bombe.is_some()))
    };
    let choisis = aeronefs.iter().filter(|a| sel.0.contains(&a.numero)).filter(arme);
    choisis.flat_map(|a| armuriers(s, a)).map(|u| u.numero).collect()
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
pub(crate) mod tests {
    use beta1_common::catalogue::{
        Catalogue, Charge, Chargement, Elingue, Extinction, Fret, IdBombe, IdRessource, LargageEau, Saut,
        SouteVehicules, TypeBombe,
    };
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

    /// L'aéronef 0 du catalogue d'essai en bombardier d'eau : 20 largages, ou des passagers et du fret soute vide. Il est
    /// posé, plein.
    pub(crate) fn bombardier_d_eau() -> ClientState {
        let mut x = contenu();
        let charge = Charge {
            rendement: 0.0,
            hauteur: 0.0,
            bruit: 0.0,
            eclats: None,
            incendiaire: None,
            cratere: None,
            nucleaire: false,
        };
        let extinction = Extinction { rayon: 9.0, duree: 30.0, retardant: false };
        x.bombes = vec![TypeBombe {
            id: "eau".into(),
            munition: IdRessource(0),
            portee_largage: 150.0,
            vitesse: 60.0,
            precision: 3.0,
            ecart_sans_guidage: 5.0,
            tous_temps: false,
            charge,
            nucleaire: None,
            eau: Some(LargageEau { extinction, litres: 500.0, hauteur: 40.0 }),
            fusee: None,
        }];
        x.aeronefs[0].chargements = vec![
            Chargement { id: "eau-20".into(), bombe: Some(IdBombe(0)), nombre: 20 },
            Chargement { id: "transport".into(), bombe: None, nombre: 0 },
        ];
        let fret = Fret { masse: 9000.0, volume: 60_000.0, citerne: 0.0, debit: 25.0, levage: 0.0 };
        x.aeronefs[0].fret = Some(fret);
        // Le véhicule 4 est un camion logistique.
        if let Some(v) = x.unites[4].vehicule.as_mut() {
            v.fret = Some(fret);
        }
        let plein = AeronefVue { emport: 20, ..avion() };
        ClientState { catalogue: Some(Catalogue::new(x).unwrap()), aeronefs: vec![plein], ..ClientState::default() }
    }

    #[test]
    fn un_bombardier_d_eau_ne_prend_du_monde_que_soute_vide() {
        let s = bombardier_d_eau();
        let c = s.catalogue.as_ref();
        let sel = Selection([20].into());
        let plein = s.aeronefs[0];
        // Le transport choisi, tant que l'eau n'est pas partie : pas encore.
        let se_vide = AeronefVue { chargement: 1, ..plein };
        for a in [plein, AeronefVue { emport: 0, ..plein }, se_vide] {
            assert!(!selection::on_y_monte(c, &a));
            assert!(crate::commandement::porteurs_fret(&sel, &[], &[a], c).is_empty());
            assert_eq!(refus(&s, &a, true, &[]), Some(EAU));
        }
        let vide = AeronefVue { emport: 0, ..se_vide };
        assert!(selection::on_y_monte(c, &vide));
        assert_eq!(crate::commandement::porteurs_fret(&sel, &[], &[vide], c), [20]);
        assert_eq!(refus(&s, &vide, true, &[]), None);
        assert!(!occupe(&s, &vide) && occupe(&s, &AeronefVue { passagers: 8, ..vide }));
    }

    /// Comme au serveur (`logistique::servir`) : un camion logistique à l'arrêt, à 25 m au plus de l'avion posé à terre.
    #[test]
    fn un_avion_s_arme_au_camion_arrete_pres_de_lui() {
        let mut s = bombardier_d_eau();
        let a = s.aeronefs[0];
        let camion = |numero, d: f32| UniteVue { pos: a.pos.offset([d, 0.0]), ..vbci(numero) };
        let roule = UniteVue { drapeaux: U_EN_MARCHE, ..camion(3, 5.0) };
        s.unites = vec![camion(1, 24.0), camion(2, 26.0), roule, UniteVue { genre: 0, ..camion(4, 5.0) }];
        let numeros = |a: &AeronefVue| armuriers(&s, a).map(|u| u.numero).collect::<Vec<_>>();
        assert_eq!(numeros(&a), [1]);
        assert!(numeros(&AeronefVue { phase: PhaseVol::Croisiere, ..a }).is_empty());
        assert!(numeros(&AeronefVue { pont: Some(30), ..a }).is_empty());
        // Sa cargaison ne se sait que s'il est suivi : il l'est dès que l'avion est choisi.
        assert_eq!(armuriers_a_suivre(&s, &Selection([20].into()), &s.aeronefs), [1]);
        assert!(armuriers_a_suivre(&s, &Selection::default(), &s.aeronefs).is_empty());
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
        assert_eq!(refus(&sans, &a, false, &[&vbci(9)]), Some(SANS_SOUTE));
        assert_eq!((refus(&s, &a, false, &[&vbci(9)]), refus(&s, &a, true, &[])), (None, None));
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
