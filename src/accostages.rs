//! Accostages : où un navire arrêté laisse monter à bord des unités au sol, et d'où elles en descendent (A-18, D-03).
//!
//! Le serveur seul en décide ; le client refait son calcul pour dire d'avance ce que fera un clic : un navire est à
//! quai quand il est arrêté à portée d'un port qui a sa garnison. Des unités y montent d'un clic droit sur lui,
//! véhicules compris, et descendent dans le port par l'ordre Débarquer.

use std::collections::BTreeMap;

use bevy::prelude::*;

use beta1_common::catalogue::TypeNavire;
use beta1_common::geo::Pos;
use beta1_common::protocol::{Consigne, NavireVue, UniteVue};

use crate::app::StateRes;
use crate::carte_lieux::CarteLieux;
use crate::nombres::arrondi;
use crate::ordres::{Ordres, detourner};

/// Un port où un navire fait escale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Escale<'a> {
    pub pos: Pos,
    pub nom: &'a str,
    /// Distance du port où un navire est à quai (m).
    pub portee: f32,
    /// Unités qui montent ou descendent par minute.
    pub passages: f32,
    /// Il a sa garnison.
    pub tenu: bool,
}

/// Où est un navire qui prend des passagers ou des véhicules.
#[derive(Debug, Clone, PartialEq)]
pub enum Accostage {
    /// À quai dans un port tenu.
    AQuai {
        port: String,
        /// Unités qui montent ou descendent par minute.
        passages: f32,
        /// Il n'a plus de place.
        plein: bool,
    },
    /// Dans un port qui n'a pas sa garnison.
    SansGarnison(String),
    /// En route, en navette ou en liaison.
    EnRoute,
    /// Arrêté hors de tout port.
    HorsPort,
}

impl Accostage {
    /// Celui du navire `n`, de type `t` ; `en_liaison` : il porte du fret d'un port à l'autre.
    pub fn new(n: &NavireVue, t: &TypeNavire, en_liaison: bool, ports: &[Escale]) -> Accostage {
        if en_liaison || n.but.is_some() || n.patrouille.is_some() || n.navette.is_some() {
            return Accostage::EnRoute;
        }
        let distance = |e: &Escale| e.pos.distance(n.pos);
        // Un port tenu d'abord, puis le plus proche.
        let proche = ports
            .iter()
            .filter(|e| distance(e) <= e.portee)
            .min_by(|a, b| b.tenu.cmp(&a.tenu).then(distance(a).total_cmp(&distance(b))));
        match proche {
            Some(e) if e.tenu => Accostage::AQuai {
                port: e.nom.to_owned(),
                passages: e.passages,
                plein: u32::from(n.unites) >= u32::from(t.passagers) + u32::from(t.vehicules),
            },
            Some(e) => Accostage::SansGarnison(e.nom.to_owned()),
            None => Accostage::HorsPort,
        }
    }

    /// Pourquoi personne n'y monte ; `None` : on y monte.
    pub fn refus(&self) -> Option<&'static str> {
        match self {
            Accostage::AQuai { plein: false, .. } => None,
            Accostage::AQuai { .. } => Some("Ce navire n'a plus de place"),
            Accostage::SansGarnison(_) => Some("Ce port n'a pas sa garnison : personne n'y embarque"),
            Accostage::EnRoute => Some("Ce navire fait route : l'arrêter d'abord dans un port tenu"),
            Accostage::HorsPort => Some("Ce navire n'est pas dans un port : l'y envoyer d'abord"),
        }
    }

    /// Ce qu'en dit le panneau du navire ; `None` : rien, il est en mer.
    pub fn phrase(&self) -> Option<String> {
        match self {
            Accostage::AQuai { port, passages, .. } => {
                Some(format!("À quai : {port} · {} unités par minute", arrondi(*passages)))
            }
            Accostage::SansGarnison(port) => Some(format!("Au port : {port}, qui n'a pas sa garnison")),
            Accostage::EnRoute | Accostage::HorsPort => None,
        }
    }
}

/// Où sont les navires en vue qui prennent des passagers ou des véhicules, par numéro.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct Accostages(pub BTreeMap<u32, Accostage>);

impl Accostages {
    /// Pourquoi personne ne monte à bord du navire `n` ; `None` : on y monte.
    pub fn refus(&self, n: u32) -> Option<&'static str> {
        self.0.get(&n).map_or(Some("Ce navire ne prend ni passagers ni véhicules"), Accostage::refus)
    }

    /// Le navire `n` est à quai : ceux qu'il porte descendent dans le port.
    pub fn a_quai(&self, n: u32) -> bool {
        matches!(self.0.get(&n), Some(Accostage::AQuai { .. }))
    }

    /// Navires où l'on monte.
    pub fn ouverts(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().filter(|(_, a)| a.refus().is_none()).map(|(&n, _)| n)
    }
}

/// Clic droit sur le navire `navire`, de type `t`, où l'on monte : les unités au sol qui allaient au point du clic
/// montent à bord, celles qu'il peut prendre.
pub fn diriger(ordres: &mut Ordres, unites: &[UniteVue], navire: u32, t: &TypeNavire) {
    let a_sa_place = |u: &UniteVue| if u.vehicule.is_some() { t.vehicules > 0 } else { t.passagers > 0 };
    let monte = |n: u32| unites.iter().any(|u| u.numero == n && a_sa_place(u));
    detourner(ordres, monte, || true, Consigne::Embarquer { vehicule: navire });
}

/// Clic droit sur un navire où l'on ne monte pas : aucune unité au sol ne va se mettre sous sa coque.
pub fn retenir(ordres: &mut Ordres, unites: &[UniteVue]) {
    for (numeros, _) in ordres.iter_mut().filter(|(_, o)| matches!(o, Consigne::Rejoindre { .. })) {
        numeros.retain(|n| !unites.iter().any(|u| u.numero == *n));
    }
    ordres.retain(|(numeros, _)| !numeros.is_empty());
}

/// Tient à jour les accostages des navires en vue (jeu seulement).
pub struct AccostagesPlugin;

impl Plugin for AccostagesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Accostages>().add_systems(Update, relever.after(crate::app::placer_camera));
    }
}

/// Relève où sont les navires, quand l'état ou les lieux de la carte ont changé.
fn relever(state: Res<StateRes>, lieux: Res<CarteLieux>, mut accostages: ResMut<Accostages>) {
    if !state.is_changed() && !lieux.is_changed() {
        return;
    }
    let s = &state.0;
    let ports = if s.navires.is_empty() { Vec::new() } else { lieux.escales(s) };
    let releve = s.navires.iter().filter_map(|n| {
        let t = s.catalogue.as_ref()?.navires().get(usize::from(n.genre))?;
        let en_liaison = s.cales.get(&n.numero).is_some_and(|c| c.liaison.is_some());
        (t.passagers > 0 || t.vehicules > 0).then(|| (n.numero, Accostage::new(n, t, en_liaison, &ports)))
    });
    accostages.set_if_neq(Accostages(releve.collect()));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, avec_navires, n, u};
    use beta1_common::protocol::{Attelage, EtatVehicule};

    /// Le navire `navire` est à quai, avec de la place.
    pub(crate) fn a_quai(navire: u32) -> Accostages {
        let a = Accostage::AQuai { port: "Brest".into(), passages: 60.0, plein: false };
        Accostages(BTreeMap::from([(navire, a)]))
    }

    fn port(nom: &str, x: f32, tenu: bool) -> Escale<'_> {
        Escale { pos: BREST.offset([x, 0.0]), nom, portee: 1_500.0, passages: 60.0, tenu }
    }

    #[test]
    fn un_navire_est_a_quai_arrete_dans_un_port_tenu() {
        let c = avec_navires();
        let ferry = &c.navires()[1];
        let ou = |n: &NavireVue, ports: &[Escale]| Accostage::new(n, ferry, false, ports);
        let arrete = n(11, 1, 0.0);
        let brest = |plein| Accostage::AQuai { port: "Brest".into(), passages: 60.0, plein };
        assert_eq!(ou(&arrete, &[port("Brest", 1_000.0, true)]), brest(false));
        assert_eq!(ou(&arrete, &[port("Brest", 2_000.0, true)]), Accostage::HorsPort);
        // Un port sans garnison, plus proche, ne cache pas le port tenu.
        let deux = [port("Le Conquet", 200.0, false), port("Brest", 1_000.0, true)];
        assert_eq!(ou(&arrete, &deux), brest(false));
        assert_eq!(ou(&arrete, &deux[..1]), Accostage::SansGarnison("Le Conquet".into()));
        // En route, en liaison, plein : personne n'y monte ; plein, on en descend encore.
        let en_route = NavireVue { but: Some(BREST), ..arrete };
        assert_eq!(ou(&en_route, &deux), Accostage::EnRoute);
        assert_eq!(Accostage::new(&arrete, ferry, true, &deux), Accostage::EnRoute);
        let plein = ou(&NavireVue { unites: 102, ..arrete }, &deux);
        assert_eq!(plein, brest(true));
        assert!(plein.refus().is_some());
        let tous = Accostages(BTreeMap::from([(11, plein), (12, brest(false)), (13, Accostage::HorsPort)]));
        assert!(tous.a_quai(11) && tous.a_quai(12) && !tous.a_quai(13));
        assert_eq!(tous.ouverts().collect::<Vec<_>>(), [12]);
        assert!(tous.refus(99).is_some(), "un navire sans passagers ni véhicules");
    }

    #[test]
    fn soldats_et_vehicules_montent_s_ils_ont_leur_place() {
        let mut camion = u(5, 5, [80.0, 0.0]);
        camion.vehicule = Some(EtatVehicule { carburant: 255, passagers: 0, perte: 0, attelage: Attelage::Libre });
        let unites = [u(1, 1, [0.0, 0.0]), camion];
        let y_aller = |n: &[u32]| (n.to_vec(), Consigne::Rejoindre { but: BREST });
        let c = avec_navires();
        let clic = |vehicules: u16| {
            // Le navire 11, choisi avec eux, garde son ordre.
            let mut o = vec![y_aller(&[1, 5]), y_aller(&[11])];
            diriger(&mut o, &unites, 11, &TypeNavire { vehicules, ..c.navires()[1].clone() });
            o
        };
        let monter = |n: &[u32]| (n.to_vec(), Consigne::Embarquer { vehicule: 11 });
        assert_eq!(clic(2), [y_aller(&[11]), monter(&[1, 5])]);
        assert_eq!(clic(0), [y_aller(&[5]), y_aller(&[11]), monter(&[1])]);
        let mut o = vec![y_aller(&[1, 5]), y_aller(&[11])];
        retenir(&mut o, &unites);
        assert_eq!(o, [y_aller(&[11])]);
    }

    #[test]
    fn le_panneau_dit_ou_est_le_navire() {
        let a = a_quai(11);
        assert_eq!(a.0[&11].phrase().as_deref(), Some("À quai : Brest · 60 unités par minute"));
        let sans = Accostage::SansGarnison("Le Conquet".into());
        assert_eq!(sans.phrase().as_deref(), Some("Au port : Le Conquet, qui n'a pas sa garnison"));
        assert_eq!(Accostage::HorsPort.phrase(), None);
    }
}
