//! Outil Démonter de l'affichage Construction (F2) : un clic sur une construction, bâtie ou en
//! chantier, la fait démonter avec ce qui est empilé dessus ; avec Maj, l'élément du haut de la
//! pile seulement. Un chantier disparaît aussitôt, et rend ce qu'il a reçu. Un clic sur une construction à démonter y renonce. Les bâtisseurs choisis y
//! vont ; sans eux, elle attend qu'on en envoie. Elle rend une part de ses matériaux, au sol.

use bevy::prelude::*;

use beta1_common::catalogue::Catalogue;
use beta1_common::emprise::Emprise;
use beta1_common::geo::Pos;
use beta1_common::protocol::{ClientMessage, Consigne, MAX_UNITES_ORDRE};

use super::{EMPILE, GLISSER, Outil, Ouvrage, Pose, Vue, vues};
use crate::annonces::{Annonce, Annoncer};
use crate::app::{GlobeRes, SelectionRes, StateRes, VueRes, point_sous};
use crate::interface::{Affichage, SourisSurInterface};
use crate::reseau::Connection;
use crate::state::{ClientState, ConnectionStatus};
use crate::terrain::Terrain;

/// Marge autour de l'emprise où un clic désigne une construction (m).
const MARGE: f32 = 0.5;

impl Vue {
    /// À démonter.
    pub(crate) fn a_demonter(&self) -> bool {
        self.ouvrage == Some(Ouvrage::Demontage)
    }

    /// Dans la même pile : même type, même cap, même centre.
    pub(crate) fn empilee_avec(&self, o: &Vue) -> bool {
        o.genre == self.genre && o.cap == self.cap && o.pos.distance(self.pos) < EMPILE
    }
}

/// Construction que désigne un clic en `p`, dans la pile la plus proche : son élément du bas, qui
/// emporte tout, ou celui du `haut` ; et combien en sont touchés.
pub(crate) fn designee(state: &ClientState, p: Pos, haut: bool) -> Option<(Vue, usize)> {
    let c = state.catalogue.as_ref()?;
    let sous: Vec<Vue> = vues(state, p, 30.0)
        .into_iter()
        .filter(|v| {
            let t = c.constructions().get(usize::from(v.genre));
            t.is_some_and(|t| Emprise::de(t, v.pos, v.cap).contient(p, MARGE))
        })
        .collect();
    let proche = *sous.iter().min_by(|a, b| a.pos.distance(p).total_cmp(&b.pos.distance(p)))?;
    let pile: Vec<Vue> = sous.into_iter().filter(|v| v.empilee_avec(&proche)).collect();
    if haut {
        return pile.iter().max_by_key(|v| v.niveau).map(|v| (*v, 1));
    }
    pile.iter().min_by_key(|v| v.niveau).map(|v| (*v, pile.len()))
}

/// Pourquoi `v` ne se démonte pas ; `None` : elle se démonte. Une fosse commune encore en chantier
/// se démonte : personne n'y est enterré.
pub(crate) fn refus(c: Option<&Catalogue>, v: &Vue) -> Option<&'static str> {
    let t = c?.constructions().get(usize::from(v.genre))?;
    (v.batie() && !t.demontable()).then_some("On ne rouvre pas une fosse commune")
}

/// Annonce d'un ordre donné : `n` éléments, bâtis ou non, `batisseurs` envoyés.
fn annonce(nom: &str, n: usize, batie: bool, annuler: bool, batisseurs: usize) -> String {
    let quoi = if n > 1 { format!("{n} × {nom}") } else { nom.to_owned() };
    match (annuler, batisseurs) {
        (false, _) if !batie => format!("Chantier supprimé : {quoi}"),
        (true, _) => format!("Démontage annulé : {quoi}"),
        (false, 0) => format!("À démonter : {quoi} — sans bâtisseur"),
        (false, 1) => format!("À démonter : {quoi} — 1 bâtisseur"),
        (false, b) => format!("À démonter : {quoi} — {b} bâtisseurs"),
    }
}

/// Un clic bref de l'outil en main donne l'ordre `Demonter` ; Échap le range, et quitter
/// l'affichage aussi.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn demonter(
    connection: Option<NonSend<Connection>>,
    (state, vue, globe, terrain, sel): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>, Res<SelectionRes>),
    (affichage, interface, clavier, boutons): (
        Res<Affichage>,
        Res<SourisSurInterface>,
        Res<ButtonInput<KeyCode>>,
        Res<ButtonInput<MouseButton>>,
    ),
    (fenetres, cameras): (Query<&Window>, Query<(&Camera, &GlobalTransform)>),
    mut pose: ResMut<Pose>,
    mut toast: MessageWriter<Annonce>,
    mut appui: Local<Option<Vec2>>,
) {
    if pose.outil != Outil::Demonter {
        *appui = None;
        return;
    }
    if *affichage != Affichage::Construction || clavier.just_pressed(KeyCode::Escape) {
        pose.prendre(Outil::Aucun);
        return;
    }
    let curseur = fenetres.single().ok().and_then(|f| f.cursor_position());
    if boutons.just_pressed(MouseButton::Left) {
        *appui = curseur.filter(|_| !interface.0);
    }
    // Un glisser déplace la caméra.
    let clic = boutons.just_released(MouseButton::Left)
        && appui.take().zip(curseur).is_some_and(|(a, c)| a.distance(c) <= GLISSER);
    let (true, Some(v), Some(c), Some(catalogue)) = (clic, &vue.0, curseur, &state.0.catalogue) else { return };
    let haut = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let vise = point_sous(c, v, &globe, &terrain, &cameras).and_then(|p| designee(&state.0, p, haut));
    let Some((x, n)) = vise else { return };
    if let Some(pourquoi) = refus(Some(catalogue), &x) {
        toast.montrer(pourquoi.to_owned());
        return;
    }
    let Some(connexion) = connection.filter(|_| state.0.status == ConnectionStatus::Connected) else {
        warn!("démontage non envoyé : pas de connexion");
        return;
    };
    let Some(t) = catalogue.constructions().get(usize::from(x.genre)) else { return };
    let annuler = x.a_demonter();
    // Numéros croissants, sans doublon : la sélection est un ensemble trié.
    let sait = |n: &u32| {
        let u = state.0.unites.iter().find(|u| u.numero == *n);
        u.is_some_and(|u| state.0.sait_batir(t, u))
    };
    let mut unites: Vec<u32> = sel.selection.0.iter().copied().filter(|n| !annuler && x.batie() && sait(n)).collect();
    unites.sort_unstable();
    unites.truncate(MAX_UNITES_ORDRE);
    let batisseurs = unites.len();
    let consigne = Consigne::Demonter { constructions: vec![x.numero], annuler };
    if connexion.send(&ClientMessage::Ordre { unites, consigne }.encode()) {
        let nom = sel.textes.as_ref().map_or_else(|| t.id.clone(), |s| s.nom_construction(catalogue, x.genre));
        toast.montrer(annonce(&nom, n, x.batie(), annuler, batisseurs));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::constructions::tests::{ICI, catalogue, vue};
    use beta1_common::protocol::{BATIE, C_DEMONTAGE, ConstructionVue, INTACTE};

    /// Deux HESCO l'un sur l'autre (1, 2) et un troisième à côté (3), à démonter.
    pub(crate) fn monde() -> ClientState {
        let c = |numero, x: f32, niveau, drapeaux| ConstructionVue {
            numero,
            genre: 1,
            local: [x, 0.0],
            cap: 0,
            niveau,
            avancement: BATIE,
            drapeaux,
            vie: INTACTE,
        };
        ClientState {
            catalogue: Some(catalogue()),
            constructions: [(ICI.tile, vec![c(1, 0.0, 0, 0), c(2, 0.0, 1, 0), c(3, 5.0, 0, C_DEMONTAGE)])].into(),
            ..ClientState::default()
        }
    }

    #[test]
    fn un_clic_designe_la_pile_ou_son_sommet() {
        let s = monde();
        let numero = |x: f32, haut| designee(&s, ICI.offset([x, 0.2]), haut).map(|(v, n)| (v.numero, n));
        assert_eq!(numero(0.0, false), Some((1, 2)), "la pile entière, par le bas");
        assert_eq!(numero(0.0, true), Some((2, 1)), "le haut seulement");
        assert_eq!(numero(5.0, false), Some((3, 1)));
        assert_eq!(numero(20.0, false), None);
    }

    #[test]
    fn une_fosse_creusee_ne_se_demonte_pas() {
        let c = catalogue();
        let fosse = vue(1, ICI, 4, 0, 0);
        assert!(refus(Some(&c), &fosse).is_some());
        assert_eq!(refus(Some(&c), &Vue { avancement: 100, ..fosse }), None, "encore en chantier");
        assert_eq!(refus(Some(&c), &vue(2, ICI, 1, 0, 0)), None, "un HESCO");
    }

    #[test]
    fn annonces_du_demontage() {
        assert_eq!(annonce("HESCO", 2, true, false, 0), "À démonter : 2 × HESCO — sans bâtisseur");
        assert_eq!(annonce("HESCO", 1, true, false, 1), "À démonter : HESCO — 1 bâtisseur");
        assert_eq!(annonce("HESCO", 1, true, true, 0), "Démontage annulé : HESCO");
        assert_eq!(annonce("HESCO", 1, false, false, 0), "Chantier supprimé : HESCO");
    }
}
