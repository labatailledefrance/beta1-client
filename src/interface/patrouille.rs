//! Ordre Patrouiller : P (ou le bouton), puis clic au centre et glisser ; la
//! longueur donne le rayon, la direction l'axe du huit ; R alterne cercle et
//! huit, Échap annule. Seuls les aéronefs choisis reçoivent l'ordre.
//!
//! Ordre Frapper (axe de frappe, D-02) : F (ou le bouton), puis clic sur le
//! premier point visé et glisser jusqu'au dernier ; seuls les aéronefs choisis
//! qui ont des bombes, des roquettes ou des missiles à bord reçoivent l'ordre.
//!
//! Ordre Larguer (D-05) : L (ou le bouton), puis clic sur le début de l'axe et glisser dans son sens ; du fret, ou les
//! passagers en parachute ; R passe de l'un à l'autre. Seuls les avions choisis capables de larguer
//! reçoivent l'ordre. Le même axe, tracé après le choix d'un dépôt et de ressources
//! ([`super::chargement`]), donne une navette de largage.
//!
//! Mission de feu (D-02) : G (ou le bouton), puis clic au centre de la zone et glisser
//! jusqu'à son rayon ; la portée des pièces choisies est tracée ; molette : coups par
//! pièce ; R : obus explosifs ou éclairants (A-11). Seuls les unités qui ont une arme à tir indirect et les navires qui ont un canon reçoivent l'ordre.

use bevy::prelude::*;

use beta1_common::geo::{Pos, cap_octet};
use beta1_common::protocol::{Consigne, Forme, Largage, Obus, Patrouille, RAYON_MISSION_MAX, RAYON_PATROUILLE};

use super::{SourisSurInterface, Toast, envoyer};
use crate::annonces::Annoncer;
use crate::app::{GlobeRes, SelectionRes, Sous, StateRes, VueRes, sous};
use crate::options::Action;
use crate::reseau::Connection;
use crate::state::ConnectionStatus;
use crate::terrain::Terrain;
use crate::transport::ALarguer;

/// Ce qui se pose : un circuit, un axe (frappe, largage) ou une zone de feu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pose {
    Circuit,
    Frappe,
    Largage,
    /// Axe d'une navette de largage : le dépôt et les ressources sont dans [`Patrouillage::navette`].
    Navette,
    Feu,
}

/// Coups par pièce d'une mission de feu, au départ.
pub const COUPS_DEFAUT: u16 = 6;

/// Pose d'un circuit, d'un axe ou d'une zone en cours.
#[derive(Resource)]
pub struct Patrouillage {
    pub actif: bool,
    pub pose: Pose,
    pub forme: Forme,
    /// Coups par pièce de la mission de feu.
    pub coups: u16,
    /// Genre de ses obus.
    pub obus: Obus,
    /// Ce que largue l'axe de largage.
    pub largage: Largage,
    /// Navette de largage : dépôt et ressources à livrer (aucune : tout le dépôt).
    navette: (u32, Vec<u16>),
    centre: Option<Pos>,
    bout: Option<Pos>,
}

impl Default for Patrouillage {
    fn default() -> Self {
        Patrouillage {
            actif: false,
            pose: Pose::Circuit,
            forme: Forme::Cercle,
            coups: COUPS_DEFAUT,
            obus: Obus::Explosif,
            largage: Largage::Fret,
            navette: (0, Vec::new()),
            centre: None,
            bout: None,
        }
    }
}

impl Patrouillage {
    /// Circuit en cours de pose, s'il a un centre et un bout.
    pub fn circuit(&self) -> Option<Patrouille> {
        let (c, b) = (self.centre?, self.bout?);
        circuit(c, b, self.forme)
    }

    /// Axe de frappe ou de largage en cours de pose : (début, fin).
    pub fn axe(&self) -> Option<(Pos, Pos)> {
        matches!(self.pose, Pose::Frappe | Pose::Largage | Pose::Navette).then_some((self.centre?, self.bout?))
    }

    /// Zone de la mission de feu en cours de pose : (centre, rayon en m).
    pub fn zone(&self) -> Option<(Pos, u16)> {
        let (c, b) = (self.centre?, self.bout?);
        (self.pose == Pose::Feu).then(|| (c, rayon_mission(c.distance(b))))
    }

    fn commencer_pose(&mut self, pose: Pose) {
        self.actif = true;
        self.pose = pose;
        self.centre = None;
        self.bout = None;
    }

    /// Commence la pose d'un axe de frappe (bouton ou touche F).
    pub fn commencer_frappe(&mut self, toast: &mut impl Annoncer) {
        self.commencer_pose(Pose::Frappe);
        toast.montrer(
            "Frappe ou arrosage : clic sur le premier point visé et glisser jusqu'au dernier · Échap : annuler"
                .to_owned(),
        );
    }

    /// Commence la pose d'un axe de largage (bouton ou touche L) : des passagers s'il n'y a qu'eux à bord, sinon du
    /// fret.
    pub fn commencer_largage(&mut self, a_bord: &ALarguer, toast: &mut impl Annoncer) {
        self.commencer_pose(Pose::Largage);
        self.largage = if a_bord.fret || a_bord.sauteurs.is_empty() { Largage::Fret } else { Largage::Passagers };
        self.annoncer_largage(a_bord, toast);
    }

    /// Passe du fret aux passagers, et retour ; reste au fret s'il n'y a personne à larguer.
    fn changer_largage(&mut self, a_bord: &ALarguer, toast: &mut impl Annoncer) {
        if self.largage == Largage::Fret && a_bord.sauteurs.is_empty() {
            toast.montrer("Aucun avion choisi n'a de passagers à larguer.".to_owned());
            return;
        }
        self.largage = if self.largage == Largage::Fret { Largage::Passagers } else { Largage::Fret };
        self.annoncer_largage(a_bord, toast);
    }

    fn annoncer_largage(&self, a_bord: &ALarguer, toast: &mut impl Annoncer) {
        let (quoi, autre) = match self.largage {
            Largage::Fret => ("du fret", "parachutistes"),
            Largage::Passagers => ("des parachutistes", "fret"),
        };
        let autre = if a_bord.sauteurs.is_empty() { String::new() } else { format!(" · R : {autre}") };
        toast.montrer(format!(
            "Largage {quoi} : clic sur le début de l'axe et glisser dans son sens{autre} · Échap : annuler"
        ));
    }

    /// Commence la pose de l'axe d'une navette de largage, depuis le dépôt `depot`.
    pub fn commencer_navette(&mut self, depot: u32, ressources: Vec<u16>, toast: &mut impl Annoncer) {
        self.commencer_pose(Pose::Navette);
        self.navette = (depot, ressources);
        toast.montrer(
            "Navette de largage : clic sur le début de l'axe et glisser dans son sens · Échap : annuler".to_owned(),
        );
    }

    /// Commence la pose d'une mission de feu (bouton ou touche G).
    pub fn commencer_feu(&mut self, toast: &mut impl Annoncer) {
        self.commencer_pose(Pose::Feu);
        // Toujours explosifs d'abord : on ne tire pas à blanc sur une horde par mégarde.
        self.obus = Obus::Explosif;
        toast.montrer(format!(
            "Mission de feu : clic au centre et glisser jusqu'au rayon · molette : coups par pièce ({}) · R : obus éclairants · Échap : annuler",
            self.coups
        ));
    }

    /// Règle la mission de feu en cours de pose : ses coups par pièce, de 1 à 60 (`cran` de molette), et le genre de ses
    /// obus s'il faut en `changer` ; `eclairants` : une pièce choisie en tire.
    fn regler_feu(&mut self, cran: f32, changer: bool, eclairants: bool, toast: &mut impl Annoncer) {
        if changer && self.obus == Obus::Explosif && !eclairants {
            toast.montrer("Aucune pièce choisie ne tire d'obus éclairants.".to_owned());
            return;
        }
        if changer {
            self.obus = if self.obus == Obus::Explosif { Obus::Eclairant } else { Obus::Explosif };
        }
        self.coups = (i32::from(self.coups) + cran as i32).clamp(1, 60) as u16;
        if changer || cran != 0.0 {
            let genre = if self.obus == Obus::Explosif { "explosif" } else { "éclairant" };
            let s = if self.coups > 1 { "s" } else { "" };
            toast.montrer(format!("Mission de feu : {} obus {genre}{s} par pièce", self.coups));
        }
    }

    /// Commence la pose (bouton ou touche P).
    pub fn commencer(&mut self, toast: &mut impl Annoncer) {
        self.commencer_pose(Pose::Circuit);
        toast.montrer("Patrouille : clic au centre et glisser · R : cercle ou huit · Échap : annuler".to_owned());
    }

    /// L'ordre du tracé achevé, et à qui le donner ; aucun tant que rien n'est tracé.
    fn ordre(&self, qui: Tracables, s: &crate::state::ClientState, sel: &SelectionRes) -> Option<(Vec<u32>, Consigne)> {
        Some(match self.pose {
            Pose::Circuit => (qui.patrouilleurs, Consigne::Patrouiller(self.circuit()?)),
            Pose::Feu => {
                let ((centre, rayon), coups, obus) = (self.zone()?, self.coups, self.obus);
                (qui.pieces, Consigne::MissionDeFeu { centre, rayon, coups, obus })
            }
            Pose::Frappe => {
                let (de, a) = self.axe()?;
                (qui.bombardiers, Consigne::Frapper { de, a })
            }
            Pose::Largage => {
                let (de, a) = self.axe()?;
                let qui = match self.largage {
                    Largage::Fret => qui.largueurs,
                    Largage::Passagers => ALarguer::de(s, sel).sauteurs,
                };
                (qui, Consigne::Larguer { de, a, quoi: self.largage })
            }
            Pose::Navette => {
                let ((de, a), (depot, ressources)) = (self.axe()?, self.navette.clone());
                (qui.largueurs, Consigne::NavetteLargage { depot, ressources, de, a })
            }
        })
    }

    /// Les touches qui commencent un tracé (`juste` enfoncées), si un des choisis peut en recevoir l'ordre.
    fn commencer_au_clavier(
        &mut self,
        juste: impl Fn(Action) -> bool,
        qui: &Tracables,
        a_larguer: impl Fn() -> ALarguer,
        toast: &mut impl Annoncer,
    ) {
        let demande = |a, pose| juste(a) && !qui.pour(pose).is_empty();
        if demande(Action::Patrouiller, Pose::Circuit) {
            self.commencer(toast);
        }
        if demande(Action::Frapper, Pose::Frappe) {
            self.commencer_frappe(toast);
        }
        if demande(Action::Larguer, Pose::Largage) {
            self.commencer_largage(&a_larguer(), toast);
        }
        if demande(Action::MissionDeFeu, Pose::Feu) {
            self.commencer_feu(toast);
        }
    }

    fn arreter(&mut self) {
        self.actif = false;
        self.centre = None;
        self.bout = None;
    }
}

/// Rayon d'une mission de feu tiré d'un glisser de `d` m : au moins 50 m, au plus
/// [`RAYON_MISSION_MAX`].
pub fn rayon_mission(d: f32) -> u16 {
    (d.round() as u32).clamp(50, u32::from(RAYON_MISSION_MAX)) as u16
}

/// Avions choisis capables de larguer (largage au catalogue).
pub fn largueurs(state: &crate::state::ClientState, sel: &crate::app::SelectionRes) -> Vec<u32> {
    let c = state.catalogue.as_ref();
    sel.connues
        .aeronefs(&state.aeronefs)
        .iter()
        .filter(|a| sel.selection.0.contains(&a.numero) && crate::commandement::largueur(c, a.genre))
        .map(|a| a.numero)
        .collect()
}

/// Une pièce choisie, qui peut tirer une mission de feu.
pub struct Piece {
    pub numero: u32,
    pub pos: Pos,
    /// Portées minimale et maximale (m).
    pub portee: [f32; 2],
    /// Rayon qu'éclaire un de ses obus (m) ; 0 s'il explose.
    pub lumiere: f32,
}

/// Unités choisies qui tirent ce genre d'obus en tir indirect, et navires choisis qui ont un canon : les leurs explosent.
pub fn pieces(state: &crate::state::ClientState, sel: &crate::app::SelectionRes, genre: Obus) -> Vec<Piece> {
    let Some(c) = state.catalogue.as_ref() else { return Vec::new() };
    let canons = crate::soutes::canons(c, &sel.connues.navires(&state.navires), &sel.selection.0);
    let canons = canons.into_iter().filter(|_| genre == Obus::Explosif);
    sel.connues
        .unites(&state.unites)
        .iter()
        .filter(|u| sel.selection.0.contains(&u.numero))
        .filter_map(|u| {
            let t = c.unites().get(usize::from(u.genre))?;
            let armes = t.armes.iter().filter_map(|d| c.arme(d.arme));
            let (i, obus) = armes.filter_map(|a| a.indirect.zip(crate::fusees::obus(c, a, genre))).next()?;
            let lumiere = obus.fusee.map_or(0.0, |f| f.rayon);
            Some(Piece { numero: u.numero, pos: u.pos, portee: [i.portee_min, i.portee_max], lumiere })
        })
        .chain(canons.map(|(numero, pos, min, max)| Piece { numero, pos, portee: [min, max], lumiere: 0.0 }))
        .collect()
}

/// Circuit de centre `c` dont le bout du glisser est `b` : rayon borné, axe pour un huit.
pub fn circuit(c: Pos, b: Pos, forme: Forme) -> Option<Patrouille> {
    let v = c.vector_to(b);
    let d = (v[0] * v[0] + v[1] * v[1]).sqrt();
    let rayon =
        (d.round() as u32).clamp(u32::from(*RAYON_PATROUILLE.start()), u32::from(*RAYON_PATROUILLE.end())) as u16;
    let axe = match forme {
        Forme::Cercle => 0,
        Forme::Huit => cap_octet(v[1].atan2(v[0])),
    };
    Some(Patrouille { centre: c, rayon, axe, forme })
}

/// Choisis qui recevraient chaque genre de tracé.
struct Tracables {
    /// Ceux qui patrouillent : les aéronefs et les navires choisis.
    patrouilleurs: Vec<u32>,
    /// Aéronefs choisis qui emportent des bombes, ou de l'eau à verser.
    bombardiers: Vec<u32>,
    /// Avions choisis qui larguent.
    largueurs: Vec<u32>,
    /// Pièces à tir indirect et navires à canon choisis, qui tirent ce genre d'obus.
    pieces: Vec<u32>,
}

impl Tracables {
    /// Ceux à qui irait ce tracé.
    fn pour(&self, pose: Pose) -> &[u32] {
        match pose {
            Pose::Circuit => &self.patrouilleurs,
            Pose::Frappe => &self.bombardiers,
            Pose::Largage | Pose::Navette => &self.largueurs,
            Pose::Feu => &self.pieces,
        }
    }
}

fn tracables(s: &crate::state::ClientState, sel: &SelectionRes, obus: Obus) -> Tracables {
    let mut patrouilleurs: Vec<u32> = sel
        .connues
        .aeronefs(&s.aeronefs)
        .iter()
        .map(|a| a.numero)
        .chain(sel.connues.navires(&s.navires).iter().map(|n| n.numero))
        .filter(|n| sel.selection.0.contains(n))
        .collect();
    patrouilleurs.sort_unstable();
    let bombardiers: Vec<u32> = sel
        .connues
        .aeronefs(&s.aeronefs)
        .iter()
        .filter(|a| sel.selection.0.contains(&a.numero) && crate::commandement::bombardier(s.catalogue.as_ref(), a))
        .map(|a| a.numero)
        .collect();
    let pieces = pieces(s, sel, obus).into_iter().map(|x| x.numero).collect();
    Tracables { patrouilleurs, bombardiers, largueurs: largueurs(s, sel), pieces }
}

/// Touches, clics et envoi de l'ordre.
#[allow(clippy::too_many_arguments)]
pub fn poser(
    connection: Option<NonSend<Connection>>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    clavier: Res<ButtonInput<KeyCode>>,
    souris: Res<ButtonInput<MouseButton>>,
    interface: Res<SourisSurInterface>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    mut p: ResMut<Patrouillage>,
    mut toast: ResMut<Toast>,
    affichage: Res<super::Affichage>,
    touches: Res<crate::options::Touches>,
    mut molette: MessageReader<bevy::input::mouse::MouseWheel>,
) {
    // P et F ne commencent un circuit ou un axe que dans l'affichage Commandement.
    if *affichage != super::Affichage::Commandement && !p.actif {
        return;
    }
    let obus = if p.actif { p.obus } else { Obus::Explosif };
    let tracables = tracables(&state.0, &sel, obus);
    let a_larguer = || ALarguer::de(&state.0, &sel);
    p.commencer_au_clavier(|a| touches.juste(a, &clavier), &tracables, a_larguer, &mut toast);
    if !p.actif {
        molette.clear();
        return;
    }
    if clavier.just_pressed(KeyCode::Escape) || tracables.pour(p.pose).is_empty() {
        p.arreter();
        return;
    }
    let tourner = touches.juste(Action::Tourner, &clavier);
    if p.pose == Pose::Feu {
        let cran: f32 = molette.read().map(|m| m.y.signum()).sum();
        let eclairants = tourner && !pieces(&state.0, &sel, Obus::Eclairant).is_empty();
        p.regler_feu(cran, tourner, eclairants, &mut toast);
    } else {
        molette.clear();
    }
    match p.pose {
        Pose::Circuit if tourner => p.forme = if p.forme == Forme::Cercle { Forme::Huit } else { Forme::Cercle },
        Pose::Largage if tourner => p.changer_largage(&a_larguer(), &mut toast),
        _ => {}
    }
    let Some(v) = &vue.0 else { return };
    let au_sol = fenetres
        .single()
        .ok()
        .and_then(|f| f.cursor_position())
        .and_then(|c| sous(c, v, &globe, &terrain, &cameras))
        .and_then(|s| match s {
            Sous::Sol(pos) => Some(pos),
            Sous::Globe(_) => None,
        });
    if souris.just_pressed(MouseButton::Left) && !interface.0 {
        p.centre = au_sol;
        p.bout = au_sol;
    }
    if souris.pressed(MouseButton::Left) && p.centre.is_some() && au_sol.is_some() {
        p.bout = au_sol;
    }
    if souris.just_released(MouseButton::Left)
        && let Some(ordre) = p.ordre(tracables, &state.0, &sel)
    {
        if let Some(connection) = connection
            && state.0.status == ConnectionStatus::Connected
        {
            // Seule la mission de feu se donne à une formation entière : son chef la répartit.
            let formation = super::formation_choisie(&state.0, &sel).filter(|_| p.pose == Pose::Feu);
            envoyer(&connection, vec![ordre], formation, &mut toast);
        }
        p.arreter();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };

    struct Annonces(Vec<String>);

    impl Annoncer for Annonces {
        fn montrer(&mut self, texte: String) {
            self.0.push(texte);
        }
    }

    #[test]
    fn mission_reglee_a_la_molette_et_au_clavier() {
        let (mut p, mut a) = (Patrouillage::default(), Annonces(Vec::new()));
        p.commencer_feu(&mut a);
        // Rien ne bouge : rien à dire de plus.
        p.regler_feu(0.0, false, false, &mut a);
        assert_eq!((p.coups, a.0.len()), (COUPS_DEFAUT, 1));
        // Aucune pièce n'en tire : le genre ne change pas, et on le dit.
        p.regler_feu(0.0, true, false, &mut a);
        assert_eq!(p.obus, Obus::Explosif);
        assert!(a.0[1].contains("Aucune pièce"));
        p.regler_feu(-5.0, true, true, &mut a);
        assert_eq!((p.obus, a.0[2].as_str()), (Obus::Eclairant, "Mission de feu : 1 obus éclairant par pièce"));
        p.regler_feu(100.0, true, false, &mut a);
        assert_eq!(
            (p.obus, p.coups, a.0[3].as_str()),
            (Obus::Explosif, 60, "Mission de feu : 60 obus explosifs par pièce")
        );
        // Une nouvelle mission repart d'obus explosifs.
        p.obus = Obus::Eclairant;
        p.commencer_feu(&mut a);
        assert_eq!(p.obus, Obus::Explosif);
    }

    #[test]
    fn largage_de_fret_ou_de_parachutistes() {
        let (mut p, mut a) = (Patrouillage::default(), Annonces(Vec::new()));
        let a_bord = |fret, sauteurs: &[u32]| ALarguer { fret, sauteurs: sauteurs.to_vec() };
        // Des passagers seuls : ce sont eux. Avec du fret, le fret d'abord, et R passe à eux.
        p.commencer_largage(&a_bord(false, &[20]), &mut a);
        assert_eq!(p.largage, Largage::Passagers);
        p.commencer_largage(&a_bord(true, &[20]), &mut a);
        assert_eq!(p.largage, Largage::Fret);
        assert!(a.0[1].contains("du fret") && a.0[1].contains("R : parachutistes"));
        p.changer_largage(&a_bord(true, &[20]), &mut a);
        assert_eq!(p.largage, Largage::Passagers);
        p.changer_largage(&a_bord(true, &[20]), &mut a);
        assert_eq!(p.largage, Largage::Fret);
        // Personne à bord : il reste au fret, et on dit pourquoi.
        p.commencer_largage(&a_bord(false, &[]), &mut a);
        assert!(!a.0[4].contains("R :"));
        p.changer_largage(&a_bord(false, &[]), &mut a);
        assert_eq!(p.largage, Largage::Fret);
        assert!(a.0[5].contains("Aucun avion choisi"));
    }

    #[test]
    fn rayon_de_mission_borne() {
        assert_eq!(rayon_mission(3.0), 50);
        assert_eq!(rayon_mission(312.4), 312);
        assert_eq!(rayon_mission(9000.0), RAYON_MISSION_MAX);
    }

    #[test]
    fn rayon_borne_et_axe_du_huit() {
        let c = circuit(BREST, BREST.offset([0.0, 50.0]), Forme::Cercle).unwrap();
        assert_eq!((c.rayon, c.axe), (200, 0));
        let h = circuit(BREST, BREST.offset([0.0, 1500.0]), Forme::Huit).unwrap();
        // Vers le nord : un quart de tour depuis l'est.
        assert_eq!((h.rayon, h.axe), (1500, 64));
        let loin = circuit(BREST, BREST.offset([-30_000.0, 0.0]), Forme::Huit).unwrap();
        assert_eq!((loin.rayon, loin.axe), (20_000, 128));
    }
}
