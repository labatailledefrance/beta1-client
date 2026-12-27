//! Pistes sommaires (B-07), vues du client : celles que font les tronçons bâtis qu'on voit, assemblées avec le même code
//! que le serveur ([`beta1_common::piste::sommaire`]), et l'emplacement d'avion qui est sur
//! une piste, ou n'en a d'aucune sorte à sa portée.

use beta1_common::catalogue::{Catalogue, Emplacement, Gabarit};
use beta1_common::emprise::Emprise;
use beta1_common::geo::Pos;
use beta1_common::piste::sommaire::{self, Sommaire, Troncon};
use beta1_common::piste::{self, Piste, RefPiste};

use super::Vue;

/// Pistes sommaires que font les tronçons bâtis parmi `vues`.
pub(crate) fn sommaires<'a>(c: &Catalogue, vues: impl IntoIterator<Item = &'a Vue>) -> Vec<Sommaire> {
    let troncon = |v: &Vue| {
        let t = c.constructions().get(usize::from(v.genre)).filter(|t| t.piste.is_some() && v.batie())?;
        Some(Troncon { numero: v.numero, emprise: Emprise::de(t, v.pos, v.cap) })
    };
    sommaire::assembler(vues.into_iter().filter_map(troncon).collect())
}

/// Toutes les pistes autour de `p` : les `dures` (celles des tiles autour de lui ; `None` : pas toutes chargées), et
/// celles des `sommaires` qui passent près de lui.
pub(crate) fn autour(
    dures: Option<Vec<(RefPiste, Piste)>>,
    sommaires: &[Sommaire],
    p: Pos,
) -> Option<Vec<(RefPiste, Piste)>> {
    dures.map(|v| v.into_iter().chain(sommaire::autour(sommaires, p)).collect())
}

/// Refus de l'emplacement `e` posé sur une piste, ou sans piste à sa portée, parmi celles d'autour de lui ([`autour`] ;
/// `None` : on ne sait pas, le serveur jugera).
pub(crate) fn refus(
    pistes: Option<Vec<(RefPiste, Piste)>>,
    emprise: &Emprise,
    e: &Emplacement,
) -> Option<&'static str> {
    let pistes = pistes?;
    let connues = || pistes.iter().map(|(r, x)| (*r, x));
    if piste::dessus(connues(), emprise) {
        return Some("Sur une piste : à poser à côté");
    }
    let rattache = piste::rattacher(connues(), emprise.centre, e);
    rattache.is_none().then_some(match e.gabarit {
        Gabarit::Chasseur => "Aucune piste en dur à portée",
        Gabarit::GrosPorteur => "Aucune piste à portée",
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{catalogue_de, types, vue};
    use super::*;
    use beta1_common::catalogue::{TronconDePiste, TypeConstruction};
    use beta1_common::geo::TileId;

    #[test]
    fn des_troncons_batis_font_une_piste() {
        let troncon = TypeConstruction {
            longueur: 60.0,
            largeur: 30.0,
            niveaux: 1,
            franchissable: true,
            piste: Some(TronconDePiste { denivele: 1.5 }),
            ..types().swap_remove(0)
        };
        let c = catalogue_de(vec![troncon]);
        let ouest = Pos { tile: TileId { ix: 104, iy: 6848 }, local: [-420.0, 0.0] };
        let place = |k: u8| ouest.offset([60.0 * f32::from(k), 0.0]);
        let vues: Vec<Vue> = (0..15u8).map(|k| vue(u32::from(k), place(k), 0, 0, 0)).collect();
        let longueurs = |v: &[Vue]| sommaires(&c, v).iter().map(|x| x.piste.longueur.round()).collect::<Vec<_>>();
        assert_eq!(longueurs(&vues), [900.0]);
        // Un tronçon en chantier au milieu la coupe en deux.
        let chantier = |v: &Vue| if v.numero == 7 { Vue { avancement: 0, ..*v } } else { *v };
        assert_eq!(longueurs(&vues.iter().map(chantier).collect::<Vec<_>>()), [420.0, 420.0]);
        // Un emplacement de gros porteur s'y rattache, pas celui d'un chasseur ; sans les tiles, on ne sait pas.
        let (faites, p) = (sommaires(&c, &vues), ouest.offset([420.0, 80.0]));
        let refus = |dures: Option<Vec<(RefPiste, Piste)>>, gabarit| {
            let emprise = Emprise::new(p, 0, 48.0, 46.0);
            super::refus(autour(dures, &faites, p), &emprise, &Emplacement { portee: 300.0, gabarit })
        };
        assert_eq!([refus(Some(vec![]), Gabarit::GrosPorteur), refus(None, Gabarit::Chasseur)], [None, None]);
        assert_eq!(refus(Some(vec![]), Gabarit::Chasseur), Some("Aucune piste en dur à portée"));
    }
}
