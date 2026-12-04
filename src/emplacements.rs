//! Emplacements d'avion (bases aériennes, B-07), en logique pure : ce que le serveur
//! acceptera, prévu avec le même code que lui (`beta1_common::piste`).
//!
//! Un avion ne reçoit l'ordre de se poser que vers une piste qui a un emplacement libre ;
//! un emplacement se rattache, à la pose, à la piste en dur la plus proche, à la portée
//! de son type. Le client refuse avant d'envoyer, le serveur reste juge : tant que les
//! tiles autour du point ne sont pas chargées, le client laisse passer.

use std::collections::BTreeSet;

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::piste::{self, Piste, RefPiste};
use beta1_common::protocol::{AeronefVue, Consigne, PhaseVol};

use crate::constructions::Vue;

/// Un emplacement bâti, rattaché à sa piste.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Emplacement {
    /// Numéro de la construction.
    pub numero: u32,
    /// Piste où il se rattache.
    pub piste: RefPiste,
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
            let portee = c.constructions().get(usize::from(v.genre))?.emplacement?.portee;
            let autour = pistes(v.pos)?;
            let piste = piste::rattacher(autour.iter().map(|(r, x)| (*r, x)), v.pos, portee)?;
            Some(Emplacement { numero: v.numero, piste })
        })
        .collect()
}

/// Emplacements pris : ceux où un avion stationne ou vers lesquels il roule.
pub fn pris(aeronefs: &[AeronefVue]) -> BTreeSet<u32> {
    aeronefs.iter().filter_map(|a| a.emplacement).collect()
}

/// Pourquoi un avion qui roule `roulage` m ne peut pas recevoir l'ordre de se poser en `p` ;
/// `None` : le serveur l'acceptera. `pistes` : celles des tiles autour de `p`.
pub fn refus_poser(
    roulage: f32,
    p: Pos,
    pistes: &[(RefPiste, Piste)],
    emplacements: &[Emplacement],
    pris: &BTreeSet<u32>,
) -> Option<&'static str> {
    let Some(r) =
        piste::designee(pistes.iter().map(|(r, x)| (*r, x)), p, piste::RAYON_DESIGNATION, roulage * piste::MARGE)
    else {
        return Some("aucune piste en dur assez longue près de ce point");
    };
    if emplacements.iter().any(|e| e.piste == r && !pris.contains(&e.numero)) {
        None
    } else {
        Some("aucun emplacement libre sur cette piste")
    }
}

/// Retire des ordres de rejoindre (se poser, pour un aéronef) les avions que le serveur
/// refusera ; rend la raison du premier refus. `refus(roulage, but)` : celle d'un avion qui
/// roule `roulage` m ([`refus_poser`]).
pub fn filtrer(
    ordres: &mut [(Vec<u32>, Consigne)],
    c: &Catalogue,
    aeronefs: &[AeronefVue],
    refus: impl Fn(f32, Pos) -> Option<&'static str>,
) -> Option<&'static str> {
    let mut premier = None;
    for (numeros, consigne) in ordres.iter_mut() {
        let Consigne::Rejoindre { but } = *consigne else { continue };
        numeros.retain(|n| {
            let roulage = aeronefs
                .iter()
                .find(|a| a.numero == *n)
                .and_then(|a| c.aeronefs().get(usize::from(a.genre)))
                .and_then(|t| t.voilure_fixe.as_ref())
                .map(|f| f.roulage);
            match roulage.and_then(|r| refus(r, but)) {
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
    use beta1_common::geo::TileId;

    const T: TileId = TileId { ix: 104, iy: 6848 };

    fn piste() -> (RefPiste, Piste) {
        (RefPiste { tile: T, rang: 0 }, Piste { centre: [0.0, 0.0], axe: [1.0, 0.0], longueur: 950.0 })
    }

    #[test]
    fn poser_selon_les_emplacements() {
        let pistes = [piste()];
        let p = Pos { tile: T, local: [100.0, 50.0] };
        let e = [Emplacement { numero: 7, piste: pistes[0].0 }];
        assert_eq!(refus_poser(450.0, p, &pistes, &e, &BTreeSet::new()), None);
        assert_eq!(
            refus_poser(450.0, p, &pistes, &e, &BTreeSet::from([7])),
            Some("aucun emplacement libre sur cette piste")
        );
        assert_eq!(
            refus_poser(450.0, p, &pistes, &[], &BTreeSet::new()),
            Some("aucun emplacement libre sur cette piste")
        );
        // Roulage de 900 m : il faut 1 080 m de piste.
        assert_eq!(
            refus_poser(900.0, p, &pistes, &e, &BTreeSet::new()),
            Some("aucune piste en dur assez longue près de ce point")
        );
    }
}
