//! Outil Déplacer de l'affichage Construction (F2) : ce qui se relève sans rien perdre (des chevaux de frise) change de
//! place en bloc. Un clic prend l'élément et tous ceux du même type qui se touchent de proche en proche, avec Maj lui
//! seul ; le bloc suit la souris comme un plan ([`super::plan`]), et un second clic le pose : les anciens sont à
//! démonter, les nouveaux sont des chantiers, dans une seule zone qui couvre les deux. Les matériaux rendus au sol
//! resservent : on ne le pose donc pas plus loin que la portée où un chantier les prend.

use beta1_common::catalogue::{Catalogue, ElementPlan, IdConstruction, Plan};
use beta1_common::geo::Pos;
use beta1_common::protocol::MAX_ELEMENTS_POSE;
use bevy::prelude::*;

use super::{GLISSER, Outil, Placement, Pose, Vue, demontage, vues};
use crate::app::{GlobeRes, VueRes, point_sous};
use crate::interface::{Affichage, SourisSurInterface};
use crate::state::{ClientState, StateRes};
use crate::terrain::Terrain;

/// Écart (m) sous lequel deux éléments du même type se touchent, en plus de la longueur de l'un.
const ECART: f32 = 1.0;
/// Rayon où l'on cherche ceux d'un bloc (m).
const RAYON: f32 = 400.0;
/// Pourquoi un élément ne se pose pas si loin.
const TROP_LOIN: &str = "Trop loin : ses matériaux resteraient sur place";

/// `v` se déplace : bâtie, et relevée elle rend tous ses matériaux.
fn mobile(c: &Catalogue, v: &Vue) -> bool {
    let t = c.constructions().get(usize::from(v.genre));
    v.batie()
        && !v.a_demonter()
        && t.is_some_and(|t| t.demontable() && t.niveaux == 1 && t.solidite.recuperation >= 1.0)
}

/// Ce que prend un clic en `p` : l'élément désigné s'il se déplace, et de proche en proche ceux du même type qui le
/// touchent ; lui `seul`, sinon. Vide : rien ne se déplace là.
pub(crate) fn bloc(state: &ClientState, p: Pos, seul: bool) -> Vec<Vue> {
    let Some(c) = state.catalogue.as_ref() else { return Vec::new() };
    let Some((v, _)) = demontage::designee(state, p, false).filter(|(v, _)| mobile(c, v)) else { return Vec::new() };
    let mut pris = vec![v];
    if seul {
        return pris;
    }
    let portee = c.constructions().get(usize::from(v.genre)).map_or(0.0, |t| t.longueur) + ECART;
    let mut autres = vues(state, v.pos, RAYON);
    autres.retain(|x| x.genre == v.genre && x.numero != v.numero && mobile(c, x));
    let mut k = 0;
    while k < pris.len() {
        let ici = pris[k].pos;
        let (touchent, restent): (Vec<Vue>, Vec<Vue>) = autres.into_iter().partition(|x| x.pos.distance(ici) <= portee);
        pris.extend(touchent);
        autres = restent;
        k += 1;
    }
    // Un seul ordre les démonte, un seul les pose.
    pris.truncate(MAX_ELEMENTS_POSE);
    pris
}

/// Le bloc comme un plan, autour de son milieu ; `None` : il est vide.
pub(super) fn plan(bloc: &[Vue]) -> Option<Plan> {
    let (origine, n) = (bloc.first()?.pos, bloc.len() as f32);
    let depuis: Vec<[f32; 2]> = bloc.iter().map(|v| origine.vector_to(v.pos)).collect();
    let milieu = [0, 1].map(|k| depuis.iter().map(|d| d[k]).sum::<f32>() / n);
    let element = |(v, d): (&Vue, &[f32; 2])| ElementPlan {
        genre: IdConstruction(v.genre),
        decalage: [d[0] - milieu[0], d[1] - milieu[1]],
        cap: v.cap,
        niveau: 0,
    };
    Some(Plan { id: String::new(), elements: bloc.iter().zip(&depuis).map(element).collect() })
}

/// Refuse aux `places` du bloc, dans son ordre, celles où les matériaux des anciens ne suivraient pas.
pub(super) fn a_portee(c: &Catalogue, bloc: &[Vue], places: &mut [Placement]) {
    for (v, x) in bloc.iter().zip(places) {
        let portee = c.constructions().get(usize::from(v.genre)).map_or(0.0, |t| t.portee_materiaux);
        if x.refus.is_none() && v.pos.distance(x.pos) > portee {
            x.refus = Some(TROP_LOIN);
        }
    }
}

/// Un clic bref de l'outil en main prend un bloc ; [`super::pose::poser`] le pose. Échap range l'outil, et quitter
/// l'affichage aussi.
#[allow(clippy::type_complexity)]
pub(crate) fn prendre(
    (state, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    (affichage, interface, clavier, boutons): (
        Res<Affichage>,
        Res<SourisSurInterface>,
        Res<ButtonInput<KeyCode>>,
        Res<ButtonInput<MouseButton>>,
    ),
    (fenetres, cameras): (Query<&Window>, Query<(&Camera, &GlobalTransform)>),
    mut pose: ResMut<Pose>,
    mut appui: Local<Option<Vec2>>,
) {
    if pose.outil != Outil::Deplacer {
        *appui = None;
        return;
    }
    if *affichage != Affichage::Construction || clavier.just_pressed(KeyCode::Escape) {
        pose.prendre(Outil::Aucun);
        return;
    }
    let curseur = fenetres.single().ok().and_then(|f| f.cursor_position());
    if boutons.just_pressed(MouseButton::Left) {
        *appui = curseur.filter(|_| !interface.0 && pose.bloc.is_empty());
    }
    // Un glisser déplace la caméra.
    let clic = boutons.just_released(MouseButton::Left)
        && appui.take().zip(curseur).is_some_and(|(a, c)| a.distance(c) <= GLISSER);
    let (true, Some(v), Some(c)) = (clic, &vue.0, curseur) else { return };
    let seul = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let pris = point_sous(c, v, &globe, &terrain, &cameras).map(|p| bloc(&state.0, p, seul)).unwrap_or_default();
    if !pris.is_empty() {
        // Le bloc garde d'abord son orientation.
        (pose.bloc, pose.cap) = (pris, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constructions::tests::{ICI, catalogue_de, types};
    use beta1_common::catalogue::{Solidite, TypeConstruction};
    use beta1_common::protocol::{BATIE, C_DEMONTAGE, ConstructionVue, INTACTE};

    /// Des chevaux de frise de 3 m (type 0), et le mur qui les borde (type 1).
    fn monde() -> ClientState {
        let mur = types().swap_remove(2);
        let solidite = Solidite { recuperation: 1.0, ..mur.solidite };
        let chevaux = TypeConstruction { id: "chevaux-de-frise".into(), solidite, ..mur.clone() };
        let c = |numero, genre, x: f32, drapeaux| ConstructionVue {
            numero,
            genre,
            local: [x, 0.0],
            cap: 0,
            niveau: 0,
            avancement: BATIE,
            drapeaux,
            vie: INTACTE,
        };
        let rangee = vec![
            c(1, 0, 0.0, 0),
            c(2, 0, 3.0, 0),
            c(3, 0, 6.0, 0),
            // Déjà à démonter, d'un autre type, puis à part.
            c(4, 0, 9.0, C_DEMONTAGE),
            c(5, 1, -3.0, 0),
            c(6, 0, 30.0, 0),
        ];
        ClientState {
            catalogue: Some(catalogue_de(vec![chevaux, mur])),
            constructions: [(ICI.tile, rangee)].into(),
            ..ClientState::default()
        }
    }

    #[test]
    fn un_clic_prend_la_rangee_ou_l_element_seul() {
        let s = monde();
        let pris = |x: f32, seul| bloc(&s, ICI.offset([x, 0.0]), seul).iter().map(|v| v.numero).collect::<Vec<_>>();
        assert_eq!(pris(3.0, false), [2, 1, 3]);
        assert_eq!(pris(3.0, true), [2]);
        assert_eq!(pris(30.0, false), [6]);
        for x in [-3.0, 9.0, 60.0] {
            assert!(pris(x, false).is_empty(), "rien à déplacer à {x} m");
        }
    }

    #[test]
    fn le_bloc_se_pose_comme_il_etait_puis_ailleurs() {
        let s = monde();
        let pris = bloc(&s, ICI, false);
        let p = plan(&pris).unwrap();
        let milieu = ICI.offset([3.0, 0.0]);
        for (v, (genre, pos, cap, niveau)) in pris.iter().zip(p.poser(milieu, 0)) {
            assert!(pos.distance(v.pos) < 1e-3 && (genre.0, cap, niveau) == (v.genre, v.cap, v.niveau));
        }
        // D'un quart de tour, la rangée va vers le nord.
        let tournee = p.poser(milieu, 64);
        assert!(tournee.iter().all(|x| x.1.vector_to(milieu)[0].abs() < 1e-3 && x.2 == 64));
        assert!(plan(&[]).is_none());
    }

    #[test]
    fn pas_plus_loin_que_ses_materiaux() {
        let s = monde();
        let (c, pris) = (s.catalogue.as_ref().unwrap(), bloc(&s, ICI, false));
        let refus = |d: f32| {
            let place = |v: &Vue| Placement {
                genre: v.genre,
                pos: v.pos.offset([0.0, d]),
                cap: v.cap,
                niveau: 0,
                accroche: crate::constructions::Accroche::Libre,
                base: 0.0,
                pente: 0.0,
                sols: [0.0; 4],
                remblai: 0.0,
                refus: None,
            };
            let mut places: Vec<Placement> = pris.iter().map(place).collect();
            a_portee(c, &pris, &mut places);
            places.iter().filter(|x| x.refus == Some(TROP_LOIN)).count()
        };
        assert_eq!((refus(299.0), refus(301.0)), (0, 3));
    }
}
