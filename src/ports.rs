//! Couche « Ports » (C-02 ; LOCATIONS, ports) : ce que chaque port peut recevoir à cette heure. Sous chacun, son nom, s'il
//! a sa garnison, combien de navires y sont arrêtés, la longueur de ses quais, l'eau qu'il y a, qui monte ou descend, et
//! s'il n'a pas de grue pour les conteneurs.
//! Tout est en mots, sans la couleur (C-08). De loin, les ports tenus et les plus grands d'abord.

use std::cmp::Ordering;

use bevy::prelude::*;

use beta1_common::protocol::NavireVue;

use crate::accostages::Escale;
use crate::app::{StateRes, sol};
use crate::bassins::{Eau, Mer, eau};
use crate::calques::{Calques, Couche};
use crate::carte_lieux::CarteLieux;
use crate::charte::{DOUX, PAPIER};
use crate::etiquettes::{ETIQUETTES, Noeuds, Regard, SorteEtiquettes};
use crate::nombres::{arrondi, milliers, nombre};
use crate::options::elements::Element;

/// Deux ports plus proches que cela à l'écran (px d'interface) : le moins utile des deux n'a pas d'étiquette.
const ECART: Vec2 = Vec2::new(300.0, 46.0);

/// Étiquettes des ports (jeu seulement).
pub struct PortsPlugin;

/// La sorte de ces étiquettes.
#[derive(Default)]
struct Ports;

impl SorteEtiquettes for Ports {
    const DESSOUS: bool = true;
}

impl Plugin for PortsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, etiqueter.in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Du port le plus utile au moins utile : tenu, puis grand.
fn utile(a: &Escale, b: &Escale) -> Ordering {
    let quais = |e: &Escale| e.genre.bassin.map_or(f32::INFINITY, |b| b.longueur);
    b.tenu.cmp(&a.tenu).then(quais(b).total_cmp(&quais(a)))
}

/// Les ports qu'on étiquette parmi ceux de l'écran, les plus utiles d'abord, puis les plus proches du `centre` : assez
/// loin les uns des autres, et [`ETIQUETTES`] au plus.
fn choisir<'a>(mut ports: Vec<(Vec2, Escale<'a>)>, centre: Vec2) -> Vec<(Vec2, Escale<'a>)> {
    ports.sort_by(|(p, a), (q, b)| utile(a, b).then(p.distance_squared(centre).total_cmp(&q.distance_squared(centre))));
    let mut choisis: Vec<(Vec2, Escale)> = Vec::new();
    for (place, e) in ports {
        if choisis.len() == ETIQUETTES {
            break;
        }
        if !choisis.iter().any(|(p, _)| (p - place).abs().cmplt(ECART).all()) {
            choisis.push((place, e));
        }
    }
    choisis
}

/// Navires arrêtés dans le port `e`.
fn arretes(e: &Escale, navires: &[NavireVue]) -> usize {
    navires.iter().filter(|n| n.but.is_none() && n.pos.distance(e.pos) <= e.genre.portee).count()
}

/// Ce qu'on dit du port `e`, où sont arrêtés `navires` navires et où attendent `refugies` réfugiés à embarquer (A-15),
/// avec l'eau qu'il a.
fn dire(e: &Escale, navires: usize, refugies: u32, eau: Option<Eau>) -> String {
    let garde = if e.tenu { "tenu" } else { "sans garnison" };
    let presents = match navires {
        0 => String::new(),
        1 => ", 1 navire".to_owned(),
        n => format!(", {n} navires"),
    };
    let refugies = match refugies {
        0 => String::new(),
        n => format!(", {} réfugié{}", milliers(u64::from(n)), if n > 1 { "s" } else { "" }),
    };
    let quais = match (e.genre.bassin, eau) {
        (Some(b), Some(x)) => {
            let sens = match x.monte {
                Some(true) => ", qui monte",
                Some(false) => ", qui descend",
                None => "",
            };
            format!("navires de {} m au plus, {} m d'eau{sens}", arrondi(b.longueur), nombre(x.profondeur))
        }
        _ => "navires de toute taille".to_owned(),
    };
    let grue = if e.genre.levage > 0.0 { "" } else { ", sans grue" };
    format!("{} : {garde}{presents}{refugies}\n{quais}{grue}", e.nom)
}

/// Place les étiquettes.
fn etiqueter(
    (state, calques, lieux, regard): (Res<StateRes>, Res<Calques>, Res<CarteLieux>, Regard),
    mut noeuds: Noeuds<Ports>,
) {
    let vue = regard.de_pres(f32::INFINITY).filter(|_| calques.montre(Couche::Ports));
    let (Some(v), Some(taille)) = (vue, regard.taille(Element::Etiquettes)) else {
        noeuds.poser(&[], |x: &(String, Color)| x.clone());
        return;
    };
    let s = &state.0;
    let a_l_ecran = lieux.escales(s).into_iter().filter(|e| e.pos.tile.zone() == v.zone()).filter_map(|e| {
        let place = regard.place(sol(v, Some(&*regard.terrain), e.pos), Element::Etiquettes)?;
        (place.cmpge(Vec2::ZERO).all() && place.cmple(taille).all()).then_some((place, e))
    });
    let mer = Mer { marees: regard.terrain.marees(), heure: s.heure(0.0) };
    let etiquettes: Vec<(Vec2, (String, Color))> = choisir(a_l_ecran.collect(), taille / 2.0)
        .into_iter()
        .map(|(place, e)| {
            let refugies = s.bilan.and_then(|b| b.refugies.get(usize::from(e.pos.tile.zone())).copied()).unwrap_or(0);
            let texte = dire(&e, arretes(&e, &s.navires), refugies, eau(&e.genre, e.pos, mer));
            (place, (texte, if e.tenu { PAPIER } else { DOUX }))
        })
        .collect();
    noeuds.poser(&etiquettes, Clone::clone);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bassins::tests::{COURTS, escale};
    use crate::commandement::tests::{BREST, n};
    use beta1_common::catalogue::{Bassin, Escale as TypeEscale};

    fn port(nom: &str, bassin: Option<Bassin>, tenu: bool) -> Escale<'_> {
        Escale { pos: BREST, nom, genre: escale(bassin), tenu }
    }

    #[test]
    fn ce_qu_un_port_peut_recevoir() {
        let monte = Eau { profondeur: 6.24, monte: Some(true) };
        assert_eq!(
            dire(&port("Rochefort", Some(COURTS), false), 0, 0, Some(monte)),
            "Rochefort : sans garnison\nnavires de 120 m au plus, 6,2 m d'eau, qui monte"
        );
        let etale = Eau { profondeur: 4.0, monte: None };
        assert_eq!(
            dire(&port("Sète", Some(COURTS), true), 1, 0, Some(etale)),
            "Sète : tenu, 1 navire\nnavires de 120 m au plus, 4 m d'eau"
        );
        assert_eq!(dire(&port("Brest", None, true), 3, 0, None), "Brest : tenu, 3 navires\nnavires de toute taille");
        let petit = Escale { genre: TypeEscale { levage: 0.0, ..escale(None) }, ..port("Le Conquet", None, true) };
        assert_eq!(dire(&petit, 0, 0, None), "Le Conquet : tenu\nnavires de toute taille, sans grue");
        assert_eq!(
            dire(&port("Dégrad des Cannes", None, true), 0, 1_500_000, None),
            "Dégrad des Cannes : tenu, 1\u{202f}500\u{202f}000 réfugiés\nnavires de toute taille"
        );
    }

    #[test]
    fn navires_arretes_dans_un_port() {
        let ici = n(1, 0, 100.0);
        let part = NavireVue { but: Some(BREST), ..n(2, 0, 200.0) };
        let loin = n(3, 0, 5_000.0);
        assert_eq!(arretes(&port("Brest", None, true), &[ici, part, loin]), 1);
    }

    #[test]
    fn les_plus_utiles_d_abord_sans_se_toucher() {
        let petit = Bassin { longueur: 60.0, ..COURTS };
        let v = vec![
            (Vec2::new(100.0, 100.0), port("petit", Some(petit), false)),
            (Vec2::new(150.0, 110.0), port("grand", Some(COURTS), false)),
            (Vec2::new(900.0, 100.0), port("tenu", Some(petit), true)),
            (Vec2::new(150.0, 400.0), port("sans limite", None, false)),
        ];
        let noms: Vec<&str> = choisir(v, Vec2::ZERO).iter().map(|(_, e)| e.nom).collect();
        assert_eq!(noms, ["tenu", "sans limite", "grand"], "le petit toucherait le grand");
        let beaucoup = (0..200).map(|k| (Vec2::new(k as f32 * 400.0, 0.0), port("p", None, true))).collect();
        assert_eq!(choisir(beaucoup, Vec2::ZERO).len(), ETIQUETTES);
    }
}
