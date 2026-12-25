//! Ponts du génie (A-08, CONSTRUCTIONS.md, franchissement), vus du client : où celui qu'on a en main tient, comment il
//! repose, et le tablier où l'on marche une fois qu'il est bâti. Où un pont tient : [`beta1_common::pont`], le même code
//! que le serveur. Un tronçon de piste sommaire (B-07) repose et porte de même : d'un bout à l'autre, sans marche au
//! raccord du suivant.

use bevy::prelude::*;

use beta1_common::catalogue::{Catalogue, PontDuGenie, TypeConstruction};
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};
use beta1_common::pont::{self, Dessous};

use super::{Placement, RAYON_DESSIN, Vue, base_au_sol, vues};
use crate::app::{StateRes, VueRes};
use crate::terrain::Terrain;
use crate::terrain::tabliers::{Tablier, TabliersReleves};

/// Longueur des rampes d'un pont d'assaut (m) : cotes du modèle.
const RAMPE: f32 = 4.0;
/// Déplacement de la vue au-delà duquel on relève les tabliers à nouveau (m).
const PAS: f32 = 200.0;

/// Refus d'un pont, en mots ([`Placement::refus`]).
const BOUTS: &str = "Ses deux bouts doivent reposer sur la terre ferme";
const A_SEC: &str = "Un pont flottant se pose sur l'eau";
const SANS_APPUI: &str = "Ni berge ni module avant lui : le tracer depuis la rive";

/// Comment un élément repose sur le sol.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Assise {
    /// Altitude de sa base au centre (m).
    pub base: f32,
    /// Ce qu'elle monte par mètre vers l'avant de son axe.
    pub pente: f32,
    /// Sol aux quatre coins (m), comme si l'élément était à plat : le remblai va de là à la base. Un pont n'en a pas.
    pub sols: [f32; 4],
}

/// Assise d'un élément au sol du type `t` sur `e` : au plus haut de ses coins ; un pont flottant, au niveau de l'eau ; un
/// pont d'assaut, d'une rive à l'autre ; un tronçon de piste, au plus haut de chacun de ses bouts, qu'il partage avec ses
/// voisins. `None` tant que le relief d'un coin n'est pas chargé.
pub(super) fn assise(t: &TypeConstruction, e: &Emprise, altitude: impl Fn(Pos) -> Option<f32>) -> Option<Assise> {
    let (base, sols) = base_au_sol(e, &altitude)?;
    let pont = |base: f32, pente: f32| Assise { base, pente, sols: [base; 4] };
    let entre = |avant: f32, arriere: f32| ((avant + arriere) / 2.0, (avant - arriere) / (2.0 * e.demi[0]));
    Some(match t.pont {
        None if t.piste.is_some() => {
            let (avant, arriere) = (sols[0].max(sols[1]), sols[2].max(sols[3]));
            let (base, pente) = entre(avant, arriere);
            let bouts = [avant, avant, arriere, arriere];
            Assise { base, pente, sols: std::array::from_fn(|k| base - (bouts[k] - sols[k])) }
        }
        None => Assise { base, pente: 0.0, sols },
        Some(PontDuGenie::Flottant) => {
            pont(sols.iter().copied().chain(altitude(e.centre)).fold(f32::MAX, f32::min), 0.0)
        }
        Some(PontDuGenie::Assaut) => {
            let (base, pente) = entre((sols[0] + sols[1]) / 2.0, (sols[2] + sols[3]) / 2.0);
            pont(base, pente)
        }
    })
}

/// Emprise d'un module de pont flottant du type `genre` ; `None` pour une autre construction.
fn module(catalogue: &Catalogue, genre: u16, pos: Pos, cap: u8) -> Option<Emprise> {
    let t = catalogue.constructions().get(usize::from(genre))?;
    (t.pont == Some(PontDuGenie::Flottant)).then(|| Emprise::de(t, pos, cap))
}

/// Modules de pont flottant parmi les `voisins`, sauf ceux qu'on replie.
pub(crate) fn modules(catalogue: &Catalogue, voisins: &[Vue]) -> Vec<Emprise> {
    voisins.iter().filter(|v| !v.a_demonter()).filter_map(|v| module(catalogue, v.genre, v.pos, v.cap)).collect()
}

/// Pourquoi le serveur refuserait un pont `p` sur `e`, après ces `modules` ; `dessous` : ce qu'il y a sous une case de
/// 2 m (`None` : inconnu, tile pas chargée ; on ne refuse rien).
pub(crate) fn refus(
    p: PontDuGenie,
    e: &Emprise,
    modules: &[Emprise],
    dessous: impl Fn(TileId, usize) -> Option<Dessous>,
) -> Option<&'static str> {
    if e.cases().into_iter().any(|(t, k)| dessous(t, k).is_none()) {
        return None;
    }
    let sous = |t: TileId, k: usize| dessous(t, k).unwrap_or(Dessous::Rien);
    let assaut = p == PontDuGenie::Assaut;
    if !pont::tient(p, e, sous) {
        return Some(if assaut { BOUTS } else { A_SEC });
    }
    let suit = assaut || pont::a_la_berge(e, sous) || modules.iter().any(|m| pont::se_suivent(e, m));
    (!suit).then_some(SANS_APPUI)
}

/// Les éléments d'une pose, avec les refus que leurs ponts recevraient : un module s'appuie sur un des `modules` déjà
/// là, ou sur un de la pose accepté avant lui.
pub(crate) fn juger(
    catalogue: &Catalogue,
    elements: impl IntoIterator<Item = Placement>,
    mut modules: Vec<Emprise>,
    dessous: impl Fn(TileId, usize) -> Option<Dessous>,
) -> Vec<Placement> {
    let juge = |mut x: Placement| {
        let t = catalogue.constructions().get(usize::from(x.genre));
        if let Some((p, e)) = t.and_then(|t| Some((t.pont?, Emprise::de(t, x.pos, x.cap)))) {
            x.refus = x.refus.or_else(|| refus(p, &e, &modules, &dessous));
            if x.refus.is_none() && p == PontDuGenie::Flottant {
                modules.push(e);
            }
        }
        x
    };
    elements.into_iter().map(juge).collect()
}

/// On marche et on roule dessus, pas sur le sol en dessous.
fn porte(t: &TypeConstruction) -> bool {
    t.pont.is_some() || t.piste.is_some()
}

/// Ce qui était vu au dernier relevé des tabliers.
#[derive(Default)]
pub(crate) struct Releve {
    /// Version des constructions et centre de la vue ; `None` : à refaire (relief pas encore chargé).
    fait: Option<(u64, Pos)>,
    tabliers: Vec<Tablier>,
}

/// Relève les tabliers des ponts et des tronçons de piste bâtis autour de la vue, quand les constructions changent ou que
/// la vue se déplace.
pub(crate) fn relever(
    state: Res<StateRes>,
    vue: Res<VueRes>,
    terrain: Res<Terrain>,
    mut releves: MessageWriter<TabliersReleves>,
    mut releve: Local<Releve>,
) {
    let (Some(v), Some(c)) = (&vue.0, &state.0.catalogue) else { return };
    let version = state.0.version_constructions;
    if releve.fait.is_some_and(|(x, centre)| x == version && centre.distance(v.centre) < PAS) {
        return;
    }
    let ponts: Vec<(Vue, &TypeConstruction)> = vues(&state.0, v.centre, RAYON_DESSIN)
        .into_iter()
        .filter(Vue::batie)
        .filter_map(|x| Some((x, c.constructions().get(usize::from(x.genre)).filter(|t| porte(t))?)))
        .collect();
    let tabliers: Vec<Tablier> = ponts
        .iter()
        .filter_map(|(x, t)| {
            let emprise = Emprise::de(t, x.pos, x.cap);
            let a = assise(t, &emprise, |p| terrain.altitude_d_avant(p))?;
            let rampe = if t.pont == Some(PontDuGenie::Assaut) { RAMPE } else { 0.0 };
            Some(Tablier { emprise, base: a.base, pente: a.pente, hauteur: t.hauteur, rampe })
        })
        .collect();
    releve.fait = (tabliers.len() == ponts.len()).then_some((version, v.centre));
    if releve.tabliers != tabliers {
        releves.write(TabliersReleves(tabliers.clone()));
        releve.tabliers = tabliers;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{catalogue_de, types, vue};
    use super::super::{Accroche, placer};
    use super::*;

    const ICI: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };
    const ASSAUT: u16 = 0;
    const FLOTTANT: u16 = 1;

    fn catalogue() -> Catalogue {
        let type_de = |id: &str, l, w, h, pont| {
            let modele = types().swap_remove(0);
            let id = id.to_owned();
            TypeConstruction {
                id,
                longueur: l,
                largeur: w,
                hauteur: h,
                niveaux: 1,
                franchissable: true,
                pont: Some(pont),
                ..modele
            }
        };
        catalogue_de(vec![
            type_de("assaut", 26.0, 4.0, 1.0, PontDuGenie::Assaut),
            type_de("flottant", 10.0, 9.9, 0.42, PontDuGenie::Flottant),
        ])
    }

    /// Un fleuve du nord au sud, de x = 0 à x = `largeur` ; rien n'est chargé hors de la tile.
    fn fleuve(largeur: f32) -> impl Fn(TileId, usize) -> Option<Dessous> + Copy {
        move |t, k| {
            let x = ((k % 500) as f32 + 0.5) * 2.0 - 500.0;
            (t == ICI.tile).then_some(if x > 0.0 && x < largeur { Dessous::Eau } else { Dessous::Terre })
        }
    }

    fn element(c: &Catalogue, genre: u16, x: f32) -> Placement {
        placer(c, genre, ICI.offset([x, 0.0]), 0, true, &[], &[], |_| Some(3.0)).unwrap()
    }

    #[test]
    fn une_ligne_de_modules_part_de_la_berge() {
        let c = catalogue();
        let ligne = |abscisses: &[f32], la: &[Vue]| -> Vec<Option<&'static str>> {
            let elements = abscisses.iter().map(|&x| element(&c, FLOTTANT, x));
            juger(&c, elements, modules(&c, la), fleuve(60.0)).into_iter().map(|x| x.refus).collect()
        };
        assert_eq!(ligne(&[-1.0, 9.0, 19.0], &[]), [None; 3]);
        assert_eq!(ligne(&[19.0, 29.0], &[]), [Some(SANS_APPUI); 2]);
        assert_eq!(ligne(&[-30.0], &[]), [Some(A_SEC)]);
        // Après un module déjà là, bâti ou en chantier.
        assert_eq!(ligne(&[19.0, 29.0], &[vue(1, ICI.offset([9.0, 0.0]), FLOTTANT, 0, 0)]), [None; 2]);
        // Un tile pas encore chargée : le serveur dira.
        assert_eq!(ligne(&[498.0], &[]), [None]);
    }

    #[test]
    fn un_pont_d_assaut_a_les_deux_bouts_au_sec() {
        let c = catalogue();
        let refus = |x: f32, largeur: f32| juger(&c, [element(&c, ASSAUT, x)], vec![], fleuve(largeur))[0].refus;
        assert_eq!((refus(10.0, 20.0), refus(10.0, 40.0)), (None, Some(BOUTS)));
    }

    #[test]
    fn assises() {
        let c = catalogue();
        // L'eau est à 3 m ; la rive ouest à 5 m, l'autre à 7,6 m.
        let sol = |p: Pos| {
            Some(match p.local[0] {
                x if x <= 0.0 => 5.0,
                x if x < 20.0 => 3.0,
                _ => 7.6,
            })
        };
        let de = |genre: u16, x: f32| {
            let t = &c.constructions()[usize::from(genre)];
            assise(t, &Emprise::de(t, ICI.offset([x, 0.0]), 0), sol).unwrap()
        };
        let a = de(ASSAUT, 10.0);
        assert!((a.base - 6.3).abs() < 1e-3 && (a.pente - 0.1).abs() < 1e-3, "{a:?}");
        assert_eq!(a.sols, [a.base; 4], "pas de remblai dans l'eau");
        assert_eq!(de(FLOTTANT, 1.0), Assise { base: 3.0, pente: 0.0, sols: [3.0; 4] });
        let x = placer(&c, FLOTTANT, ICI, 0, true, &[], &[ICI], sol).unwrap();
        assert_eq!((x.base, x.remblai, x.accroche, x.refus), (3.0, 0.0, Accroche::Libre, None), "zombies au fond");
    }

    #[test]
    fn deux_troncons_de_piste_se_raccordent_sans_marche() {
        let t = TypeConstruction {
            longueur: 60.0,
            largeur: 30.0,
            niveaux: 1,
            franchissable: true,
            piste: Some(beta1_common::catalogue::TronconDePiste { denivele: 1.5 }),
            ..types().swap_remove(0)
        };
        // Le sol ondule vers l'est, et monte de 1 % vers le nord.
        let sol = |p: Pos| Some(10.0 + (p.local[0] / 40.0).sin() + 0.01 * p.local[1]);
        let de = |x: f32, cap: u8| assise(&t, &Emprise::de(&t, ICI.offset([x, 0.0]), cap), sol).unwrap();
        // Hauteur du bout est de l'un, et du bout ouest de l'autre, posé dans l'autre sens.
        let (a, b) = (de(0.0, 0), de(60.0, 128));
        let bouts = [a.base + 30.0 * a.pente, b.base + 30.0 * b.pente];
        let attendu = sol(ICI.offset([30.0, 15.0])).unwrap();
        assert!(bouts.iter().all(|h| (h - attendu).abs() < 1e-3), "{bouts:?}, {attendu}");
        // Au coin sud, 30 cm de terre sous le tronçon ; au nord, rien.
        let mut terre = a.sols.map(|s| a.base - s);
        terre.sort_by(f32::total_cmp);
        assert!((terre[0].abs() < 1e-3 && terre[1].abs() < 1e-3), "{terre:?}");
        assert!((terre[2] - 0.3).abs() < 1e-3 && (terre[3] - 0.3).abs() < 1e-3, "{terre:?}");
    }
}
