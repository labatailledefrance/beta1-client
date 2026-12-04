//! Ordre Patrouiller : P (ou le bouton), puis clic au centre et glisser ; la
//! longueur donne le rayon, la direction l'axe du huit ; R alterne cercle et
//! huit, Échap annule. Seuls les aéronefs choisis reçoivent l'ordre.
//!
//! Ordre Frapper (axe de frappe, D-02) : F (ou le bouton), puis clic sur le
//! premier point visé et glisser jusqu'au dernier ; seuls les aéronefs choisis
//! qui ont des bombes à bord reçoivent l'ordre.

use bevy::prelude::*;

use beta1_common::geo::Pos;
use beta1_common::protocol::{Consigne, Forme, Patrouille, RAYON_PATROUILLE};

use super::{SourisSurInterface, Toast, envoyer};
use crate::app::{GlobeRes, SelectionRes, Sous, StateRes, VueRes, sous};
use crate::reseau::Connection;
use crate::state::ConnectionStatus;
use crate::terrain::Terrain;

/// Pose d'un circuit en cours.
#[derive(Resource)]
pub struct Patrouillage {
    pub actif: bool,
    /// Axe de frappe au lieu d'un circuit.
    pub frappe: bool,
    pub forme: Forme,
    centre: Option<Pos>,
    bout: Option<Pos>,
}

impl Default for Patrouillage {
    fn default() -> Self {
        Patrouillage { actif: false, frappe: false, forme: Forme::Cercle, centre: None, bout: None }
    }
}

impl Patrouillage {
    /// Circuit en cours de pose, s'il a un centre et un bout.
    pub fn circuit(&self) -> Option<Patrouille> {
        let (c, b) = (self.centre?, self.bout?);
        circuit(c, b, self.forme)
    }

    /// Axe de frappe en cours de pose : (premier point visé, dernier).
    pub fn axe(&self) -> Option<(Pos, Pos)> {
        self.frappe.then_some((self.centre?, self.bout?))
    }

    /// Commence la pose d'un axe de frappe (bouton ou touche F).
    pub fn commencer_frappe(&mut self, toast: &mut Toast) {
        self.actif = true;
        self.frappe = true;
        self.centre = None;
        self.bout = None;
        toast.montrer(
            "Frappe : clic sur le premier point visé et glisser jusqu'au dernier · Échap : annuler".to_owned(),
        );
    }

    /// Commence la pose (bouton ou touche P).
    pub fn commencer(&mut self, toast: &mut Toast) {
        self.actif = true;
        self.frappe = false;
        self.centre = None;
        self.bout = None;
        toast.montrer("Patrouille : clic au centre et glisser · R : cercle ou huit · Échap : annuler".to_owned());
    }

    fn arreter(&mut self) {
        self.actif = false;
        self.centre = None;
        self.bout = None;
    }
}

/// Circuit de centre `c` dont le bout du glisser est `b` : rayon borné, axe pour un huit.
pub fn circuit(c: Pos, b: Pos, forme: Forme) -> Option<Patrouille> {
    let v = c.vector_to(b);
    let d = (v[0] * v[0] + v[1] * v[1]).sqrt();
    let rayon =
        (d.round() as u32).clamp(u32::from(*RAYON_PATROUILLE.start()), u32::from(*RAYON_PATROUILLE.end())) as u16;
    let axe = match forme {
        Forme::Cercle => 0,
        Forme::Huit => {
            (v[1].atan2(v[0]).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * 256.0).round() as u32 as u8
        }
    };
    Some(Patrouille { centre: c, rayon, axe, forme })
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
) {
    use crate::options::Action;
    // P et F ne commencent un circuit ou un axe que dans l'affichage Commandement.
    if *affichage != super::Affichage::Commandement && !p.actif {
        return;
    }
    let aeronefs: Vec<u32> = sel
        .connues
        .aeronefs(&state.0.aeronefs)
        .iter()
        .map(|a| a.numero)
        .filter(|n| sel.selection.0.contains(n))
        .collect();
    let bombardiers: Vec<u32> = sel
        .connues
        .aeronefs(&state.0.aeronefs)
        .iter()
        .filter(|a| a.emport > 0 && sel.selection.0.contains(&a.numero))
        .map(|a| a.numero)
        .collect();
    if touches.juste(Action::Patrouiller, &clavier) && !aeronefs.is_empty() {
        p.commencer(&mut toast);
    }
    if touches.juste(Action::Frapper, &clavier) && !bombardiers.is_empty() {
        p.commencer_frappe(&mut toast);
    }
    if !p.actif {
        return;
    }
    if clavier.just_pressed(KeyCode::Escape) || aeronefs.is_empty() {
        p.arreter();
        return;
    }
    if p.frappe && bombardiers.is_empty() {
        p.arreter();
        return;
    }
    if touches.juste(Action::Tourner, &clavier) {
        p.forme = match p.forme {
            Forme::Cercle => Forme::Huit,
            Forme::Huit => Forme::Cercle,
        };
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
        && let Some((de, a)) = p.axe()
    {
        if let Some(connection) = connection
            && state.0.status == ConnectionStatus::Connected
        {
            envoyer(&connection, vec![(bombardiers, Consigne::Frapper { de, a })], &mut toast);
        }
        p.arreter();
        return;
    }
    if souris.just_released(MouseButton::Left)
        && !p.frappe
        && let Some(c) = p.circuit()
    {
        if let Some(connection) = connection
            && state.0.status == ConnectionStatus::Connected
        {
            envoyer(&connection, vec![(aeronefs, Consigne::Patrouiller(c))], &mut toast);
        }
        p.arreter();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };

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
