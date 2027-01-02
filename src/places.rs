//! Places libres au-dessus de ce où l'on peut monter (D-03), tant que l'ordre Embarquer attend son clic : véhicules à
//! l'arrêt, aéronefs posés, navires et trains arrêtés.

use bevy::prelude::*;

use beta1_common::geo::Pos;
use beta1_common::protocol::U_EN_MARCHE;

use crate::app::{Extrapolees, sol};
use crate::charte::{CUIVRE, PAPIER};
use crate::commandement::Ordre;
use crate::etiquettes::{ETIQUETTES, Etiquette, Noeuds, Regard, SorteEtiquettes};
use crate::interface::saisie::SaisieOrdre;
use crate::options::elements::Element;
use crate::selection;
use crate::state::{ClientState, StateRes};

/// Au-delà de cette distance de l'œil (m), pas d'étiquette.
const PORTEE: f32 = 3_000.0;
/// Au-dessus du véhicule (m).
const AU_DESSUS: f32 = 4.0;
/// Écart au moins entre deux étiquettes à l'écran (px des étiquettes) : plus près, celle du plus loin du curseur se cache.
const ECART: Vec2 = Vec2::new(74.0, 24.0);

/// Étiquettes des places.
#[derive(Default)]
pub struct Places;

impl SorteEtiquettes for Places {
    const DESSOUS: bool = false;
}

pub struct PlacesPlugin;

impl Plugin for PlacesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, etiqueter.in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Places libres, en mots.
fn en_mots(n: u16) -> String {
    match n {
        0 => "Complet".to_owned(),
        1 => "1 place".to_owned(),
        _ => format!("{n} places"),
    }
}

/// Où l'on peut monter : son numéro, sa position, ses places libres.
fn libres(s: &ClientState) -> Vec<(u32, Pos, u16)> {
    let Some(c) = s.catalogue.as_ref() else { return Vec::new() };
    let vehicules = s.unites.iter().filter(|u| u.drapeaux & U_EN_MARCHE == 0).filter_map(|u| {
        let v = c.unites().get(usize::from(u.genre))?.vehicule.as_ref().filter(|v| v.places > 0)?;
        Some((u.numero, u.pos, v.places.saturating_sub(u.vehicule?.passagers.into())))
    });
    let aeronefs = s
        .aeronefs
        .iter()
        .filter(|a| selection::on_y_monte(Some(c), a))
        .filter_map(|a| Some((a.numero, a.pos, crate::transport::places_libres(s, c, a)?)));
    // Hommes et véhicules y ont chacun leurs places ; on n'en connaît que le total.
    let navires = s.navires.iter().filter(|n| n.but.is_none()).filter_map(|n| {
        let t = c.navires().get(usize::from(n.genre)).filter(|t| t.passagers > 0)?;
        Some((n.numero, n.pos, (t.passagers + t.vehicules).saturating_sub(n.unites)))
    });
    let trains = s.trains.iter().filter(|x| x.a_quai.is_some()).filter_map(|x| {
        let t = c.trains().get(usize::from(x.genre)).filter(|t| t.passagers > 0)?;
        Some((x.numero, x.pos(), (t.passagers + t.vehicules).saturating_sub(x.unites)))
    });
    vehicules.chain(aeronefs).chain(navires).chain(trains).collect()
}

/// Celles qui tiennent à l'écran sans se couvrir, les plus proches de `centre` d'abord.
fn espacer(mut v: Vec<Etiquette<u16>>, centre: Vec2) -> Vec<Etiquette<u16>> {
    v.sort_by(|a, b| a.0.distance_squared(centre).total_cmp(&b.0.distance_squared(centre)));
    let mut gardees: Vec<Etiquette<u16>> = Vec::new();
    for e in v {
        if gardees.len() == ETIQUETTES {
            break;
        }
        if gardees.iter().all(|g| (g.0 - e.0).abs().cmpge(ECART).any()) {
            gardees.push(e);
        }
    }
    gardees
}

/// Place les étiquettes, ou les cache.
fn etiqueter(
    (state, saisie, ex, regard): (Res<StateRes>, Res<SaisieOrdre>, Res<Extrapolees>, Regard),
    mut noeuds: Noeuds<Places>,
) {
    let vue = regard.de_pres(PORTEE).filter(|_| saisie.viser == Some(Ordre::Embarquer));
    let (Some(v), Some(taille)) = (vue, regard.taille(Element::Etiquettes)) else {
        noeuds.poser(&[], |n: &u16| (en_mots(*n), PAPIER));
        return;
    };
    let ici = libres(&state.0).into_iter().filter(|(_, p, _)| p.tile.zone() == v.zone());
    let a_l_ecran = ici.filter_map(|(n, p, places)| {
        let haut = ex.hauteur(n).unwrap_or(0.0) + AU_DESSUS;
        let pied = sol(v, Some(&*regard.terrain), ex.position(n).unwrap_or(p));
        let e = regard.place(pied + Vec3::Z * haut, Element::Etiquettes)?;
        (e.cmpge(Vec2::ZERO).all() && e.cmple(taille).all()).then_some((e, places))
    });
    let etiquettes = espacer(a_l_ecran.collect(), regard.curseur(Element::Etiquettes).unwrap_or(taille / 2.0));
    noeuds.poser(&etiquettes, |n| (en_mots(*n), if *n == 0 { CUIVRE } else { PAPIER }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::essai::{catalogue, groupe};

    #[test]
    fn les_places_libres_se_comptent() {
        assert_eq!([0, 1, 7].map(en_mots), ["Complet", "1 place", "7 places"]);
        let (catalogue, mut unites) = (catalogue(), groupe());
        let k = unites.iter().position(|u| selection::a_des_places(Some(&catalogue), u)).unwrap();
        let places = catalogue.unites()[usize::from(unites[k].genre)].vehicule.as_ref().unwrap().places;
        let numero = unites[k].numero;
        let mut libre = |passagers: u8, en_marche: bool| {
            if let Some(v) = &mut unites[k].vehicule {
                v.passagers = passagers;
            }
            unites[k].drapeaux = if en_marche { U_EN_MARCHE } else { 0 };
            let s =
                ClientState { catalogue: Some(catalogue.clone()), unites: unites.clone(), ..ClientState::default() };
            libres(&s).into_iter().find(|x| x.0 == numero).map(|x| x.2)
        };
        assert_eq!(libre(0, false), Some(places));
        assert_eq!(libre(1, false), Some(places - 1));
        assert_eq!(libre(u8::MAX, false), Some(0), "jamais moins que complet");
        assert_eq!(libre(0, true), None, "on ne monte qu'à l'arrêt");
    }

    #[test]
    fn celle_sous_le_curseur_se_voit_toujours() {
        let en = |x: f32, n: u16| (Vec2::new(x, 100.0), n);
        let v = vec![en(100.0, 1), en(140.0, 2), en(300.0, 3)];
        assert_eq!(espacer(v.clone(), Vec2::new(145.0, 100.0)), [en(140.0, 2), en(300.0, 3)]);
        assert_eq!(espacer(v, Vec2::new(90.0, 100.0)), [en(100.0, 1), en(300.0, 3)]);
    }
}
