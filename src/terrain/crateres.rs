//! Cratères et ponts tombés, posés dans le monde (B-05) : le relief proche des tiles creusées se
//! refait ([`crate::crateres`]), et le matériau des routes est **percé** où il n'y a plus de chaussée.
//!
//! Percer dans le shader évite de garder en mémoire les maillages des routes pour les recouper : la
//! liste des trous les plus proches suffit, revue quand elle change.

use std::sync::Arc;

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::PONT_DETRUIT;
use bevy::prelude::*;

use super::{Terrain, Tuile};
use crate::crateres::Trous;
use crate::rendu::{MatRoute, TROUS};
use crate::state::ClientState;
use crate::vue::Vue;

/// Au-dessus et au-dessous du sol d'un cratère, ce qu'il perce (m) : sa chaussée, pas le pont qui
/// passe par-dessus.
const EPAISSEUR: f32 = 1.5;
/// Au-dessous et au-dessus du tablier, ce que perd une travée tombée (m) : le tablier et ses
/// garde-corps, pas le pied des piles ni la route d'en bas.
const TRAVEE: [f32; 2] = [3.0, 12.0];

/// Cratères d'une tile, et ce qu'en montre son relief.
#[derive(Debug, Default)]
pub(super) struct Creuse {
    /// Version des coupures dont ils viennent (`None` : pas encore lues).
    version: Option<u64>,
    /// Les cratères qui la touchent.
    pub trous: Option<Arc<Trous>>,
    /// Le relief proche ne les montre pas encore.
    pub a_refaire: bool,
}

/// Chaque tile prête prend ses cratères quand le serveur en donne de nouveaux, ou quand elle arrive.
pub(super) fn creuser(t: &mut Terrain, etat: &ClientState) {
    let regles = etat.catalogue.as_ref().and_then(|c| c.crateres());
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { creuse, .. } = tuile else { continue };
        if creuse.version == Some(etat.version_coupures) {
            continue;
        }
        creuse.version = Some(etat.version_coupures);
        let trous = Trous::new(*id, &etat.coupures, regles);
        if trous.as_ref() != creuse.trous.as_deref() {
            creuse.trous = trous.map(Arc::new);
            creuse.a_refaire = true;
        }
    }
}

/// Perce les routes et les ponts sous les cratères et aux travées tombées, les plus proches du point
/// visé d'abord ; ils sont donnés au shader dans le repère du rendu.
pub(super) fn percer(v: &Vue, t: &Terrain, etat: &ClientState, mats: &mut Assets<MatRoute>) {
    let Some(h) = &t.mat_routes else { return };
    let mut trous: Vec<(f32, [Vec4; 2])> = Vec::new();
    let mut trou = |p: Pos, rayon: f32, [bas, haut]: [f32; 2]| {
        let m = v.monde(p);
        trous.push((v.centre.distance(p), [Vec4::new(m[0], m[1], rayon, 0.0), Vec4::new(bas, haut, 0.0, 0.0)]));
    };
    for (id, c) in &etat.coupures {
        if let Some(sol) = t.sol(*id) {
            for x in &c.crateres {
                let z = sol.altitude(x.local);
                trou(Pos { tile: *id, local: x.local }, x.rayon, [z - EPAISSEUR, z + EPAISSEUR]);
            }
        }
        for pont in c.ponts.iter().filter(|p| p.etat == PONT_DETRUIT).flat_map(|p| &p.tabliers) {
            let Some((tile, [x, y, z], rayon)) = travee(t, *pont) else { continue };
            trou(Pos { tile, local: [x, y] }.normalized(), rayon, [z - TRAVEE[0], z + TRAVEE[1]]);
        }
    }
    trous.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    trous.truncate(TROUS);
    // Dans un ordre qui ne dépend pas du point visé : la liste ne change que si les trous changent.
    trous.sort_unstable_by(|a, b| a.1[0].x.total_cmp(&b.1[0].x).then(a.1[0].y.total_cmp(&b.1[0].y)));
    let trous: Vec<[Vec4; 2]> = trous.into_iter().map(|x| x.1).collect();
    if mats.get(h).is_some_and(|m| !m.extension.est_perce(&trous))
        && let Some(mut m) = mats.get_mut(h)
    {
        crate::rendu::percer(&mut m, &trous);
    }
}

/// Travée que perd le pont `id` en tombant : la tile qui le dessine, le milieu de son tablier (local à
/// elle), la demi-longueur de la travée ; `None` s'il n'est pas posé.
fn travee(t: &Terrain, id: u64) -> Option<(TileId, [f32; 3], f32)> {
    let (tile, ..) = t.ponts_poses.get(&id)?;
    let Some(Tuile::Prete { routes_maillees: Some(r), .. }) = t.tiles.get(tile) else { return None };
    let (milieu, rayon) = r.travee(id)?;
    Some((*tile, milieu, rayon))
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::{Catalogue, Contenu};
    use beta1_common::protocol::PontVue;

    use super::super::decodage::tests::decodee;
    use super::super::essais::{centre, tile_en};
    use super::super::routes::RoutesMaillees;
    use super::*;
    use crate::crateres::tests::{REGLES, coupures};
    use crate::relief::Maillage;
    use crate::routes::Routes;

    fn etat() -> ClientState {
        let catalogue = Catalogue::new(Contenu { crateres: Some(REGLES), ..Default::default() }).unwrap();
        ClientState { catalogue: Some(catalogue), ..ClientState::default() }
    }

    fn terrain(id: TileId) -> Terrain {
        let mut t = Terrain::default();
        t.tiles.insert(id, Tuile::prete(decodee(id), 0));
        t
    }

    fn a_refaire(t: &Terrain, id: TileId) -> bool {
        matches!(t.tiles.get(&id), Some(Tuile::Prete { creuse, .. }) if creuse.a_refaire)
    }

    #[test]
    fn le_relief_se_refait_quand_ses_crateres_changent() {
        let id = tile_en(146);
        let (mut t, mut e) = (terrain(id), etat());
        let p = Pos { tile: id, local: [40.0, 40.0] };
        let avant = t.altitude(p).unwrap();
        creuser(&mut t, &e);
        assert!(!a_refaire(&t, id), "aucun cratère");
        (e.coupures, e.version_coupures) = (coupures(id, &[(40.0, 40.0, 3.7)]), 1);
        creuser(&mut t, &e);
        assert!(a_refaire(&t, id));
        assert!((t.altitude(p).unwrap() - (avant - 1.85)).abs() < 1e-3, "on y descend");
        assert_eq!(t.altitude_d_avant(p), Some(avant));
        // Comblé.
        (e.coupures, e.version_coupures) = (Default::default(), 2);
        creuser(&mut t, &e);
        assert_eq!(t.altitude(p), Some(avant));
    }

    #[test]
    fn les_routes_percees_sous_un_cratere_et_a_la_travee_tombee() {
        let id = tile_en(146);
        let (mut t, mut e) = (terrain(id), etat());
        let mut mats = Assets::<MatRoute>::default();
        t.mat_routes = Some(mats.add(crate::rendu::mat_route(&Default::default())));
        // Un tablier de 40 m sur 6, à 12 m d'altitude, sur deux piles.
        let tablier = |x: f32, y: f32, z: f32| [100.0 + x, 200.0 + y, z];
        let mut m = Maillage::default();
        for x in [-20.0, -10.0, 0.0, 10.0, 20.0] {
            m.positions.extend([tablier(x, -3.0, 12.0), tablier(x, 3.0, 12.0)]);
        }
        m.positions.extend([tablier(-10.0, 0.0, 1.0), tablier(10.0, 0.0, 1.0)]);
        let n = m.positions.len();
        (m.normales, m.uv, m.uv_b) = (vec![[0.0, 0.0, 1.0]; n], vec![[0.0; 2]; n], vec![[0.0; 2]; n]);
        (m.couleurs, m.indices) = (vec![[0.0; 4]; n], vec![0, 1, 2]);
        let mut meshes = Assets::<Mesh>::default();
        let routes = Routes { ponts: vec![(7, m)], ..Routes::default() };
        if let Some(Tuile::Prete { routes_maillees, .. }) = t.tiles.get_mut(&id) {
            *routes_maillees = Some(RoutesMaillees::new(routes, &mut meshes));
        }
        let pont = PontVue { local: [100.0, 200.0], etat: PONT_DETRUIT, tabliers: vec![7, 8] };
        e.coupures = coupures(id, &[(40.0, 40.0, 3.7)]);
        e.coupures.get_mut(&id).unwrap().ponts.push(pont);
        let v = Vue::new(centre(id));
        percer(&v, &t, &e, &mut mats);
        let ext = |mats: &Assets<MatRoute>| mats.iter().next().unwrap().1.extension.clone();
        assert_eq!(ext(&mats).rails.y, 1.0, "le pont n'est pas encore posé");
        t.ponts_poses.insert(7, (id, Entity::PLACEHOLDER, Entity::PLACEHOLDER));
        percer(&v, &t, &e, &mut mats);
        let x = ext(&mats);
        assert_eq!(x.rails.y, 2.0);
        assert_eq!(x.trous[0].z, 3.7);
        assert!((x.trous[2].z - 12.13).abs() < 0.01, "près d'un tiers du pont de part et d'autre");
        assert_eq!((x.trous[3].x, x.trous[3].y), (9.0, 24.0), "le tablier, pas le pied des piles");
        // Réparé et comblé.
        e.coupures.clear();
        percer(&v, &t, &e, &mut mats);
        assert_eq!(ext(&mats).rails.y, 0.0);
    }
}
