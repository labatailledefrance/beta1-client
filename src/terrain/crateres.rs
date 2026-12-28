//! Cratères, terrassements, plaques au sol et ponts tombés, posés dans le monde (B-05) : le relief proche des tiles
//! façonnées se refait ([`crate::crateres`]), le relief lointain passe sous les plaques, rien ne pousse plus sous une
//! construction, et le matériau des routes est **percé** où il n'y a plus de chaussée.
//!
//! Percer dans le shader évite de garder en mémoire les maillages des routes pour les recouper : la
//! liste des trous les plus proches suffit, revue quand elle change.

use std::sync::Arc;

use beta1_common::catalogue::TypeConstruction;
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TILE_SIZE, TileId};
use beta1_common::piste::tiles_autour;
use beta1_common::protocol::{BATIE, PONT_DETRUIT};
use bevy::platform::collections::HashSet;
use bevy::prelude::*;

use super::{Terrain, Tuile};
use crate::crateres::{Trous, plaques_proches};
use crate::rendu::{MatRoute, TROUS};
use crate::state::ClientState;
use crate::tabliers::Tablier;
use crate::terrassements::{Constructions, tranchees};
use crate::vue::Vue;

/// Au-dessus et au-dessous du sol d'un cratère, ce qu'il perce (m) : sa chaussée, pas le pont qui
/// passe par-dessus.
const EPAISSEUR: f32 = 1.5;
/// Au-dessous et au-dessus du tablier, ce que perd une travée tombée (m) : le tablier et ses
/// garde-corps, pas le pied des piles ni la route d'en bas.
const TRAVEE: [f32; 2] = [3.0, 12.0];
/// Ce qu'une tranchée perce de plus que sa demi-largeur (m) : la chaussée casse à son bord, pas dans son flanc.
const BORD: f32 = 0.3;
/// Bande autour d'une construction où rien ne pousse (m) : un buisson planté là la traverserait.
const TOUFFE: f32 = 1.0;
/// Pas du relevé du sol le long d'une tranchée (m).
const PAS_TRANCHEE: f32 = 8.0;

/// Cratères et terrassements d'une tile, et ce qu'en montre son relief.
#[derive(Debug, Default)]
pub(super) struct Creuse {
    /// Versions des coupures, des constructions et des tabliers dont ils viennent (`None` : pas encore lues).
    version: Option<(u64, u64, u64)>,
    /// Ceux qui la touchent.
    pub trous: Option<Arc<Trous>>,
    /// Le relief proche ne les montre pas encore.
    a_refaire: bool,
    /// Plaques sous lesquelles passe son relief lointain, et s'il ne le montre pas encore.
    pub plaques: Vec<Tablier>,
    a_refaire_de_loin: bool,
    /// Cases que couvrent des constructions, déjà défrichées.
    couvertes: HashSet<u32>,
}

impl Creuse {
    /// Versions de ce qui façonne la tile : au même état, rien n'y a changé.
    pub fn version(&self) -> Option<(u64, u64, u64)> {
        self.version
    }

    /// Rien ne pousse plus sur la case `k` de centre `p` : une construction la couvre, ou un cratère, un fossé ou un talus
    /// l'a remuée.
    pub fn nue(&self, k: u32, p: [f32; 2]) -> bool {
        self.couvertes.contains(&k) || self.trous.as_ref().is_some_and(|t| t.remuee(p))
    }

    /// Le relief du niveau `niveau` ne montre pas encore ce qui le façonne.
    pub fn a_refaire(&self, niveau: Option<u8>) -> bool {
        niveau.is_some_and(|n| if n == 0 { self.a_refaire } else { self.a_refaire_de_loin })
    }

    /// Il vient d'être refait.
    pub fn refait(&mut self, niveau: u8) {
        if niveau == 0 {
            self.a_refaire = false;
        } else {
            self.a_refaire_de_loin = false;
        }
    }
}

/// Tranchées des fossés bâtis, et la version des constructions dont elles viennent.
#[derive(Debug, Default)]
pub(super) struct Tranchees {
    version: Option<u64>,
    liste: Vec<Emprise>,
}

/// Cases de la tile `id` où une construction est bâtie, d'ici ou d'une voisine, et la bande qui l'entoure.
fn couvertes(constructions: &Constructions, types: &[TypeConstruction], id: TileId) -> HashSet<u32> {
    let mut cases = HashSet::new();
    let toutes = tiles_autour(id).flat_map(|v| constructions.get(&v).into_iter().flatten().map(move |c| (v, c)));
    for (tile, c) in toutes.filter(|(_, c)| c.avancement == BATIE) {
        let Some(t) = types.get(usize::from(c.genre)) else { continue };
        let e = Emprise::de(t, Pos { tile, local: c.local }, c.cap);
        let e = Emprise { demi: e.demi.map(|d| d + TOUFFE), ..e };
        let (d, rayon) = (Pos { tile: id, local: [0.0; 2] }.vector_to(e.centre), e.demi[0].hypot(e.demi[1]));
        if d.iter().all(|x| x.abs() < TILE_SIZE / 2.0 + rayon) {
            cases.extend(e.cases().into_iter().filter(|(t, _)| *t == id).map(|(_, k)| k as u32));
        }
    }
    cases
}

/// Chaque tile prête prend ses cratères, ses terrassements, ses plaques au sol et ses constructions quand il y en a de
/// nouveaux, ou quand elle arrive.
pub(super) fn creuser(t: &mut Terrain, etat: &ClientState) {
    let regles = etat.catalogue.as_ref().and_then(|c| c.crateres());
    let types = etat.catalogue.as_ref().map_or(&[][..], |c| c.constructions());
    let version = (etat.version_coupures, etat.version_constructions, t.tabliers.version);
    if t.tranchees.version != Some(version.1) {
        t.tranchees = Tranchees { version: Some(version.1), liste: tranchees(&etat.constructions, types) };
    }
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { creuse, foret, sol, .. } = tuile else { continue };
        if creuse.version == Some(version) {
            continue;
        }
        let avant = creuse.version.replace(version);
        if avant.is_none_or(|v| v.1 != version.1)
            && let Some(f) = foret
        {
            let cases = couvertes(&etat.constructions, types, *id);
            if cases != creuse.couvertes {
                f.defricher(&cases);
                creuse.couvertes = cases;
            }
        }
        if avant.is_none_or(|v| v.2 != version.2) {
            let plaques = plaques_proches(&t.tabliers.plaques, *id);
            creuse.a_refaire_de_loin |= plaques != creuse.plaques;
            creuse.plaques = plaques;
        }
        let faconnes = Trous::new(*id).crateres(&etat.coupures, regles).terrassements(&etat.constructions, types);
        let trous = faconnes.aplani(&t.tabliers.plaques, sol).utiles();
        if trous.as_ref() != creuse.trous.as_deref() {
            if let (Some(x), Some(f)) = (&trous, foret) {
                f.arracher(|p| x.remuee(p));
            }
            creuse.trous = trous.map(Arc::new);
            creuse.a_refaire = true;
        }
    }
}

/// Perce les routes et les ponts sous les cratères, dans les tranchées et aux travées tombées, les plus
/// proches du point visé d'abord ; ils sont donnés au shader dans le repère du rendu.
pub(super) fn percer(v: &Vue, t: &Terrain, etat: &ClientState, mats: &mut Assets<MatRoute>) {
    let mut trous: Vec<(f32, [Vec4; 2])> = Vec::new();
    let mut trou = |p: Pos, rayon: f32, [bas, haut]: [f32; 2]| {
        let m = v.monde(p);
        trous.push((v.centre.distance(p), [Vec4::new(m[0], m[1], rayon, 0.0), Vec4::new(bas, haut, 0.0, 0.0)]));
    };
    let mut fosses: Vec<(f32, [Vec4; 2])> = Vec::new();
    for x in &t.tranchees.liste {
        fosses.extend(trou_de_tranchee(v, t, x));
    }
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
    trous.append(&mut fosses);
    trous.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    trous.truncate(TROUS);
    // Dans un ordre qui ne dépend pas du point visé : la liste ne change que si les trous changent.
    trous.sort_unstable_by(|a, b| a.1[0].x.total_cmp(&b.1[0].x).then(a.1[0].y.total_cmp(&b.1[0].y)));
    let trous: Vec<[Vec4; 2]> = trous.into_iter().map(|x| x.1).collect();
    for h in t.mats_routes() {
        if mats.get(h).is_some_and(|m| !m.extension.est_perce(&trous))
            && let Some(mut m) = mats.get_mut(h)
        {
            crate::rendu::percer(&mut m, &trous);
        }
    }
}

/// Trou allongé que fait la tranchée `x` dans une chaussée, et sa distance au point visé ; `None` tant que le sol n'est
/// pas chargé sous elle.
fn trou_de_tranchee(v: &Vue, t: &Terrain, x: &Emprise) -> Option<(f32, [Vec4; 2])> {
    let ([ax, ay], [long, travers]) = (x.axe, x.demi);
    let au_long = |s: f32| x.centre.offset([ax * s, ay * s]).normalized();
    let n = (2.0 * long / PAS_TRANCHEE).ceil().max(1.0) as u32;
    let sols = (0..=n).filter_map(|k| t.altitude_d_avant(au_long(2.0 * long * k as f32 / n as f32 - long)));
    let (bas, haut) = sols.fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(z), b.max(z)));
    if bas > haut {
        return None;
    }
    let distance = v.centre.distance(au_long(x.repere(v.centre)[0].clamp(-long, long)));
    let m = v.monde(x.centre);
    let trou = [
        Vec4::new(m[0], m[1], travers + BORD, (long - travers).max(0.0)),
        Vec4::new(bas - EPAISSEUR, haut + EPAISSEUR, ax, ay),
    ];
    Some((distance, trou))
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
    use super::super::tabliers::Tabliers;
    use super::*;
    use crate::crateres::tests::{REGLES, coupures};
    use crate::relief::Maillage;
    use crate::routes::Routes;
    use crate::tabliers::Tablier;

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
        matches!(t.tiles.get(&id), Some(Tuile::Prete { creuse, .. }) if creuse.a_refaire(Some(0)))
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
    fn une_plaque_porte_ce_qui_s_y_pose_et_le_sol_s_arrete_dessous() {
        use crate::app::{TRACES, pied, sol};
        let id = tile_en(146);
        let (mut t, e) = (terrain(id), etat());
        let p = Pos { tile: id, local: [40.0, 40.0] };
        let bord = p.offset([11.0, 0.0]);
        let (avant, berme) = (t.altitude(p).unwrap(), t.altitude(bord).unwrap());
        creuser(&mut t, &e);
        let emprise = Emprise::new(p, 0, 20.0, 20.0);
        // Cinquante centimètres plus bas que la bosse qui est sous elle.
        let x = Tablier { emprise, base: avant - 0.5, pente: 0.0, hauteur: 0.06, rampe: 0.0, au_sol: true };
        t.tabliers = Tabliers::from(&[x][..]);
        t.tabliers.version = 1;
        creuser(&mut t, &e);
        assert!(a_refaire(&t, id), "le relief est à refaire dessous");
        let de_loin = |t: &mut Terrain| {
            let Some(Tuile::Prete { creuse, .. }) = t.tiles.get_mut(&id) else { panic!("tile absente") };
            let a_refaire = [Some(1), Some(3), None].map(|n| creuse.a_refaire(n));
            creuse.refait(2);
            (a_refaire, creuse.a_refaire(Some(1)), creuse.a_refaire(Some(0)))
        };
        assert_eq!(de_loin(&mut t), ([true, true, false], false, true), "de loin aussi, puis de près seulement");
        assert!((t.altitude(p).unwrap() - (avant - 0.44)).abs() < 1e-3, "sur la plaque");
        assert!((t.altitude(bord).unwrap() - berme.min(avant - 0.48)).abs() < 1e-3, "à côté, le sol aplani");
        // Un modèle y pose le pied ; un tracé passe un peu au-dessus.
        let v = Vue::new(p);
        assert_eq!(Some(pied(&v, Some(&t), p).z), t.altitude(p));
        assert!((sol(&v, Some(&t), p).z - pied(&v, Some(&t), p).z - TRACES).abs() < 1e-4);
        // Retirée : le sol est rendu.
        t.tabliers = Tabliers::default();
        t.tabliers.version = 2;
        creuser(&mut t, &e);
        assert_eq!((t.altitude(p), t.altitude(bord)), (Some(avant), Some(berme)));
    }

    #[test]
    fn rien_ne_pousse_sous_une_construction() {
        use beta1_common::protocol::{ConstructionVue, INTACTE};
        let id = tile_en(146);
        let types = crate::constructions::tests::types();
        let vue = |x: f32, avancement| ConstructionVue {
            numero: 1,
            genre: 0,
            local: [x, 0.0],
            cap: 0,
            niveau: 0,
            avancement,
            drapeaux: 0,
            vie: INTACTE,
        };
        let cases = |x: f32, avancement, ou: TileId| {
            let posees = Constructions::from([(ou, vec![vue(x, avancement)])]);
            couvertes(&posees, &types, id)
        };
        let ici = cases(40.0, BATIE, id);
        assert!(ici.contains(&crate::arbres::case([40.0, 0.0])) && !ici.contains(&crate::arbres::case([60.0, 0.0])));
        assert!(cases(40.0, 100, id).is_empty(), "un chantier n'a encore rien défriché");
        // Posée chez la voisine, contre le bord : elle déborde ici.
        let voisine = tile_en(145);
        let bord = cases(499.0, BATIE, voisine);
        assert!(!bord.is_empty() && bord.contains(&crate::arbres::case([-499.0, 0.0])), "{bord:?}");
        assert!(cases(400.0, BATIE, voisine).is_empty());
    }

    #[test]
    fn une_ligne_de_fosses_perce_la_route_d_un_seul_trou() {
        use crate::terrassements::tests::{posees, types};
        let id = tile_en(146);
        let (mut t, mut e) = (terrain(id), etat());
        e.catalogue = Some(crate::constructions::tests::catalogue_de(types()));
        let mut mats = Assets::<MatRoute>::default();
        t.mat_routes = Some(mats.add(crate::rendu::mat_route(&Default::default())));
        let p = Pos { tile: id, local: [40.0, 44.0] };
        let avant = t.altitude(p).unwrap();
        e.constructions = posees(id, &[40.0, 44.0, 48.0].map(|y| (0, 40.0, y, 64, 255)));
        e.version_constructions = 1;
        creuser(&mut t, &e);
        assert!(a_refaire(&t, id));
        assert!((t.altitude(p).unwrap() - (avant - 2.0)).abs() < 1e-3, "le fond");
        percer(&Vue::new(centre(id)), &t, &e, &mut mats);
        let x = mats.iter().next().unwrap().1.extension.clone();
        assert_eq!(x.rails.y, 1.0);
        assert!((x.trous[0].z - 2.3).abs() < 1e-3 && (x.trous[0].w - 5.0).abs() < 1e-3, "{:?}", x.trous[0]);
        assert!(x.trous[1].x < avant && x.trous[1].y > avant && x.trous[1].w.abs() > 0.99, "{:?}", x.trous[1]);
        // Comblés : la route est rendue.
        (e.constructions, e.version_constructions) = (Default::default(), 2);
        creuser(&mut t, &e);
        percer(&Vue::new(centre(id)), &t, &e, &mut mats);
        assert_eq!(mats.iter().next().unwrap().1.extension.rails.y, 0.0);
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
