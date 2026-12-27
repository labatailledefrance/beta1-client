//! Emplacements d'avion (bases aériennes, B-07), en logique pure : ce que le serveur
//! acceptera, prévu avec le même code que lui (`beta1_common::piste`).
//!
//! Un avion ne reçoit l'ordre de se poser que vers une piste qui a un emplacement libre à
//! son gabarit (un petit avion prend un grand emplacement, pas l'inverse) ;
//! un emplacement se rattache à la piste en dur la plus proche, à la portée
//! de son type, ou sans elle, pour un gros porteur, à une piste sommaire ([`crate::constructions::pistes`]). Le
//! client refuse avant d'envoyer, le serveur reste juge : tant que les
//! tiles autour du point ne sont pas chargées, le client laisse passer.

use std::collections::BTreeSet;

use beta1_common::catalogue::{Catalogue, Gabarit, VoilureFixe};
use beta1_common::geo::Pos;
use beta1_common::piste::{self, Piste, RefPiste};
use beta1_common::protocol::{AeronefVue, Consigne, PhaseVol};

use crate::constructions::Vue;
use crate::crateres::Coupures;

/// Un emplacement bâti, rattaché à sa piste.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Emplacement {
    /// Numéro de la construction.
    pub numero: u32,
    /// Piste où il se rattache.
    pub piste: RefPiste,
    /// Gabarit : il accueille les avions de ce gabarit et des plus petits.
    pub gabarit: Gabarit,
}

/// Emplacements bâtis parmi `vues`, rattachés comme le serveur les rattache ; `pistes(p)` :
/// les pistes autour de `p` (`None` : tiles pas chargées, l'emplacement est ignoré).
pub fn emplacements(
    c: &Catalogue,
    vues: &[Vue],
    pistes: impl Fn(Pos) -> Option<Vec<(RefPiste, Piste)>>,
) -> Vec<Emplacement> {
    vues.iter()
        .filter(|v| v.batie())
        .filter_map(|v| {
            let e = c.constructions().get(usize::from(v.genre))?.emplacement?;
            let autour = pistes(v.pos)?;
            let piste = piste::rattacher(autour.iter().map(|(r, x)| (*r, x)), v.pos, &e)?;
            Some(Emplacement { numero: v.numero, piste, gabarit: e.gabarit })
        })
        .collect()
}

/// Ce que les cratères laissent de ces pistes, comme le serveur en juge (B-05) : le plus long tronçon
/// intact de chacune, sans celles qui n'en sont plus. `bande` : celle des règles du catalogue.
pub fn entamees(pistes: Vec<(RefPiste, Piste)>, coupures: &Coupures, bande: f32) -> Vec<(RefPiste, Piste)> {
    let crateres = || {
        coupures.iter().flat_map(|(t, c)| c.crateres.iter().map(move |x| (Pos { tile: *t, local: x.local }, x.rayon)))
    };
    pistes.into_iter().filter_map(|(r, p)| Some((r, p.utilisable(r.tile, crateres(), bande)?))).collect()
}

/// Emplacements pris : ceux où un avion stationne ou vers lesquels il roule.
pub fn pris(aeronefs: &[AeronefVue]) -> BTreeSet<u32> {
    aeronefs.iter().filter_map(|a| a.emplacement).collect()
}

/// Pourquoi un avion de voilure `f` ne peut pas recevoir l'ordre de se poser en `p` ; `None` : le serveur
/// l'acceptera. `pistes` : celles d'autour de `p`, en dur et sommaires ; `tenue` : la base où est ce point a sa garnison
/// (LOCATIONS), dont une piste sommaire se passe.
pub fn refus_poser(
    f: &VoilureFixe,
    p: Pos,
    tenue: impl Fn(Pos) -> bool,
    pistes: &[(RefPiste, Piste)],
    emplacements: &[Emplacement],
    pris: &BTreeSet<u32>,
) -> Option<&'static str> {
    let Some(r) = piste::designee(pistes.iter().map(|(r, x)| (*r, x)), p, f) else {
        return Some(if f.sommaire {
            "aucune piste assez longue près de ce point"
        } else {
            "aucune piste en dur assez longue près de ce point"
        });
    };
    if pistes.iter().find(|x| x.0 == r && !r.sommaire()).is_some_and(|(r, x)| !tenue(x.milieu(r.tile))) {
        return Some("la base n'a pas sa garnison");
    }
    if emplacements.iter().any(|e| e.piste == r && !pris.contains(&e.numero) && e.gabarit.accueille(f.gabarit)) {
        None
    } else {
        Some("aucun emplacement libre à son gabarit sur cette piste")
    }
}

/// Retire des ordres de rejoindre (se poser, pour un aéronef) les avions que le serveur
/// refusera ; rend la raison du premier refus. `refus(voilure, but)` : celle d'un avion de cette voilure
/// ([`refus_poser`]).
pub fn filtrer(
    ordres: &mut [(Vec<u32>, Consigne)],
    c: &Catalogue,
    aeronefs: &[AeronefVue],
    refus: impl Fn(&VoilureFixe, Pos) -> Option<&'static str>,
) -> Option<&'static str> {
    let mut premier = None;
    for (numeros, consigne) in ordres.iter_mut() {
        let Consigne::Rejoindre { but } = *consigne else { continue };
        numeros.retain(|n| {
            let voilure = aeronefs
                .iter()
                .find(|a| a.numero == *n)
                .and_then(|a| c.aeronefs().get(usize::from(a.genre)))
                .and_then(|t| t.voilure_fixe.as_ref());
            match voilure.and_then(|f| refus(f, but)) {
                Some(raison) => {
                    premier.get_or_insert(raison);
                    false
                }
                None => true,
            }
        });
    }
    premier
}

/// Un avion posé sans emplacement : il bloque sa piste.
pub fn bloque(a: &AeronefVue, avion: bool) -> bool {
    avion && a.phase == PhaseVol::Pose && a.emplacement.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constructions::tests::{catalogue_de, types, vue};
    use beta1_common::catalogue::{self, TypeConstruction};
    use beta1_common::geo::TileId;
    use beta1_common::piste::Rang;
    use beta1_common::protocol::{CoupuresTile, CratereVue};

    const T: TileId = TileId { ix: 104, iy: 6848 };

    fn piste() -> (RefPiste, Piste) {
        (RefPiste::dur(T, 0), Piste { centre: [0.0, 0.0], axe: [1.0, 0.0], longueur: 950.0, largeur: 30.0 })
    }

    fn avion(roulage: f32, gabarit: Gabarit) -> VoilureFixe {
        VoilureFixe {
            vitesse_min: 60.0,
            roulage,
            virage: 0.1,
            vitesse_roulage: 10.0,
            portee_bruit: 8000.0,
            gabarit,
            embarque: false,
            sommaire: gabarit == Gabarit::GrosPorteur,
        }
    }

    #[test]
    fn un_emplacement_bati_se_rattache_a_la_piste_a_sa_portee() {
        let parking = catalogue::Emplacement { portee: 200.0, gabarit: Gabarit::Chasseur };
        let mut types = types();
        types[2] = TypeConstruction { emplacement: Some(parking), ..types[2].clone() };
        let c = catalogue_de(types);
        let en = |y: f32| Pos { tile: T, local: [100.0, y] };
        let vues = [
            vue(1, en(150.0), 2, 0, 0),
            // Trop loin de la piste, en chantier, ou qui n'est pas un emplacement : aucun avion n'y va.
            vue(2, en(250.0), 2, 0, 0),
            Vue { avancement: 10, ..vue(3, en(100.0), 2, 0, 0) },
            vue(4, en(100.0), 0, 0, 0),
        ];
        let attendu = Emplacement { numero: 1, piste: piste().0, gabarit: Gabarit::Chasseur };
        assert_eq!(emplacements(&c, &vues, |_| Some(vec![piste()])), [attendu]);
        assert_eq!(emplacements(&c, &vues, |_| None), [], "les tiles d'autour ne sont pas là");
    }

    #[test]
    fn poser_selon_les_emplacements() {
        let pistes = [piste()];
        let p = Pos { tile: T, local: [100.0, 50.0] };
        let (c, g) = (Gabarit::Chasseur, Gabarit::GrosPorteur);
        let tenue = |_| true;
        let e = [Emplacement { numero: 7, piste: pistes[0].0, gabarit: c }];
        let refus = "aucun emplacement libre à son gabarit sur cette piste";
        assert_eq!(refus_poser(&avion(450.0, c), p, tenue, &pistes, &e, &BTreeSet::new()), None);
        assert_eq!(refus_poser(&avion(450.0, c), p, tenue, &pistes, &e, &BTreeSet::from([7])), Some(refus));
        assert_eq!(refus_poser(&avion(450.0, c), p, tenue, &pistes, &[], &BTreeSet::new()), Some(refus));
        assert_eq!(
            refus_poser(&avion(450.0, c), p, |_| false, &pistes, &e, &BTreeSet::new()),
            Some("la base n'a pas sa garnison")
        );
        // Un gros porteur ne prend pas un emplacement de chasseur ; un chasseur, celui d'un gros porteur.
        assert_eq!(refus_poser(&avion(450.0, g), p, tenue, &pistes, &e, &BTreeSet::new()), Some(refus));
        let grand = [Emplacement { gabarit: g, ..e[0] }];
        assert_eq!(refus_poser(&avion(450.0, c), p, tenue, &pistes, &grand, &BTreeSet::new()), None);
        // Roulage de 900 m : il faut 1 080 m de piste.
        assert_eq!(
            refus_poser(&avion(900.0, c), p, tenue, &pistes, &e, &BTreeSet::new()),
            Some("aucune piste en dur assez longue près de ce point")
        );
    }

    #[test]
    fn une_piste_sommaire_pour_les_seuls_gros_porteurs_et_sans_garnison() {
        let terre = Piste { centre: [0.0, 0.0], axe: [1.0, 0.0], longueur: 900.0, largeur: 30.0 };
        let reference = RefPiste { tile: T, rang: Rang::Sommaire(5) };
        let libre = [Emplacement { numero: 40, piste: reference, gabarit: Gabarit::GrosPorteur }];
        let refus = |f: VoilureFixe, longueur: f32| {
            let pistes = [(reference, Piste { longueur, ..terre })];
            let p = Pos { tile: T, local: [0.0, 80.0] };
            refus_poser(&f, p, |_| false, &pistes, &libre, &BTreeSet::new())
        };
        assert_eq!(refus(avion(750.0, Gabarit::GrosPorteur), 900.0), None);
        let courte = refus(avion(750.0, Gabarit::GrosPorteur), 420.0);
        assert_eq!(courte, Some("aucune piste assez longue près de ce point"));
        let chasseur = refus(avion(450.0, Gabarit::Chasseur), 900.0);
        assert_eq!(chasseur, Some("aucune piste en dur assez longue près de ce point"));
    }

    #[test]
    fn un_cratere_raccourcit_la_piste_ou_la_coupe() {
        let vue = |x: f32| CratereVue { local: [x, 3.0], rayon: 3.7, coupe: false };
        let coupures = |x: f32| {
            let c = CoupuresTile {
                tile: T,
                crateres: vec![vue(x)],
                ponts: Vec::new(),
                voies: Vec::new(),
                epaves_degagees: Vec::new(),
                barrages: Vec::new(),
            };
            entamees(vec![piste()], &[(T, c)].into(), 7.5)
        };
        // Au bout : il en reste de quoi faire ; au milieu : deux moitiés trop courtes pour un chasseur.
        let p = Pos { tile: T, local: [0.0, 0.0] };
        let e = [Emplacement { numero: 7, piste: piste().0, gabarit: Gabarit::Chasseur }];
        let refus = |pistes: &[(RefPiste, Piste)]| {
            refus_poser(&avion(450.0, Gabarit::Chasseur), p, |_| true, pistes, &e, &BTreeSet::new())
        };
        let au_bout = coupures(-400.0);
        assert!(au_bout[0].1.longueur > 850.0 && au_bout[0].1.longueur < 950.0);
        assert_eq!(refus(&au_bout), None);
        assert_eq!(refus(&coupures(0.0)), Some("aucune piste en dur assez longue près de ce point"));
        assert_eq!(entamees(vec![piste()], &Coupures::new(), 7.5), [piste()]);
    }
}
