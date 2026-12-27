//! La flotte du scénario (G-01, G-06) : ce que chaque navire a à bord, les aéronefs sur son pont d'envol, et ce que
//! le serveur en refuserait au démarrage (logique pure ; le terrain vient de l'appelant).

use std::collections::BTreeMap;

use beta1_common::catalogue::cap_scenario;
use beta1_common::geo::{Pos, TileId, cap_radians};

use super::document::{Detail, Document, Genre, Id, Objet, pos_de};
use super::types::{TypeNavire, Types};

/// Place d'un aéronef sur le pont d'un navire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Spot {
    pub(super) pos: Pos,
    /// Cap du navire (1/256 de tour depuis l'est) : l'aéronef le prend.
    pub(super) cap: u8,
    /// Hauteur du pont au-dessus de l'eau (m).
    pub(super) hauteur: f32,
}

/// Places des aéronefs posés sur un pont, comme le serveur les pose : chacun au premier spot libre, dans l'ordre du
/// fichier ; `None` : ce pont ne l'accueille pas, ou n'a plus de spot. Un navire introuvable n'y est pas.
pub(super) fn appontages(doc: &Document, types: &Types) -> BTreeMap<Id, Option<Spot>> {
    let mut pris: BTreeMap<Id, usize> = BTreeMap::new();
    let mut places = BTreeMap::new();
    for o in doc.objets() {
        let Detail::Aeronef { genre, .. } = &o.detail else { continue };
        let Some(navire) = doc.porteur(o) else { continue };
        places.insert(o.id, spot(types, genre, navire, pris.entry(navire.id).or_default()));
    }
    places
}

/// Le spot de rang `rang` du pont de `navire`, pour un aéronef du type `aeronef` ; pris, le suivant l'est pour le
/// prochain.
fn spot(types: &Types, aeronef: &str, navire: &Objet, rang: &mut usize) -> Option<Spot> {
    let Detail::Navire { genre, .. } = &navire.detail else { return None };
    let pont = types.navires.get(genre)?.pont.as_ref().filter(|_| types.apponte(aeronef, genre))?;
    let &[avant, gauche] = pont.spots.get(*rang)?;
    *rang += 1;
    let cap = cap_scenario(navire.cap);
    let (s, c) = cap_radians(cap).sin_cos();
    let pos = pos_de(navire.lieu)?.offset([c * avant - s * gauche, s * avant + c * gauche]);
    Some(Spot { pos, cap, hauteur: pont.hauteur })
}

/// Ce que le navire `id` a à bord, comme le serveur le compte : unités à pied (colons compris), véhicules, embarcations.
pub(super) fn a_bord(doc: &Document, types: &Types, navire: &Objet) -> [u32; 3] {
    let vehicule = |u: &str| usize::from(types.unites.get(u).is_some_and(|t| t.vehicule));
    let mut n = [0u32; 3];
    if let Detail::Navire { cale, .. } = &navire.detail {
        n[0] += u32::from(cale.colons);
    }
    for o in doc.a_bord_de(navire.id) {
        match &o.detail {
            Detail::Groupe { membres, .. } => membres.iter().for_each(|m| n[vehicule(m)] += 1),
            Detail::Formation { modele, .. } => {
                let composition = types.formations.get(modele).map(|t| &t.composition);
                composition.into_iter().flatten().for_each(|(u, k)| n[vehicule(u)] += k);
            }
            Detail::Navire { .. } => n[2] += 1,
            _ => {}
        }
    }
    n
}

/// Masse des stocks en cale d'un navire (kg).
pub(super) fn masse_en_cale(types: &Types, stocks: &[(String, f64)]) -> f64 {
    stocks.iter().map(|(r, q)| q * f64::from(types.masses.get(r).copied().unwrap_or_default())).sum()
}

/// Pourquoi le serveur refuserait ce que porte un navire.
fn surcharge(doc: &Document, types: &Types, navire: &Objet) -> Option<&'static str> {
    let Detail::Navire { genre, cale, .. } = &navire.detail else { return None };
    let t = types.navires.get(genre)?;
    let porte = a_bord(doc, types, navire);
    let trop = |k: usize| porte[k] > u32::from(t.places[k]);
    if trop(0) {
        Some("Plus d'unités à pied et de colons à bord que de places")
    } else if cale.colons > t.colons {
        Some("Plus de colons à bord que ce navire n'en prend")
    } else if trop(1) {
        Some("Plus de véhicules à bord que de places")
    } else if trop(2) && t.radier() {
        // Sans radier, c'est l'embarcation qui est refusée.
        Some("Plus d'embarcations à bord que de places")
    } else if masse_en_cale(types, &cale.stocks) > f64::from(t.charge) {
        Some("Des stocks trop lourds pour ses cales")
    } else if cale.stocks.iter().any(|(r, _)| types.unites_compte.get(r).is_some_and(|u| !t.cargaison.prend(*u))) {
        Some("Des stocks que ses cales ne prennent pas")
    } else if t.pont.is_none() && !cale.aviation.is_empty() {
        Some("Une soute d'aviation sans pont d'envol")
    } else {
        None
    }
}

/// Navires, passagers et aéronefs embarqués que le serveur refuserait au démarrage (comme
/// `catalogue::flotte`) : nom en double, porteur introuvable, embarcation sans radier, pont qui
/// n'accueille pas l'aéronef ou n'a plus de spot, navire surchargé ; et un navire posé à terre
/// (le serveur l'accepte, mais il n'en bougera pas). `constructible` : la case de 2 m `k`
/// d'une tile est terre ferme (`None` : tile pas chargée).
pub(super) fn refus_flotte(
    doc: &Document,
    types: &Types,
    constructible: impl Fn(TileId, usize) -> Option<bool>,
) -> Vec<(Id, &'static str)> {
    let mut r = Vec::new();
    let mut noms: Vec<&str> = Vec::new();
    for o in doc.objets() {
        if let Some(n) = o.detail.nom_navire() {
            if noms.contains(&n) {
                r.push((o.id, "Nom de navire en double"));
            }
            noms.push(n);
        }
        let porteur = doc.porteur(o);
        if o.detail.a_bord().is_some() {
            let Some(porteur) = porteur else {
                r.push((o.id, "Aucun navire de ce nom (avant lui, pour une embarcation)"));
                continue;
            };
            if let (Detail::Navire { genre, .. }, Detail::Navire { genre: g, .. }) = (&o.detail, &porteur.detail) {
                let embarcation = types.navires.get(genre).is_some_and(|t| t.embarcation);
                let radier = types.navires.get(g).is_some_and(TypeNavire::radier);
                if types.pret && !(embarcation && radier) {
                    r.push((o.id, "Pas une embarcation, ou son porteur n'a pas de radier"));
                }
            }
        }
        if types.pret && o.id.genre == Genre::Navire {
            r.extend(surcharge(doc, types, o).map(|raison| (o.id, raison)));
        }
        // À flot : pas sur une case où l'on construirait (terre ferme).
        if o.id.genre == Genre::Navire
            && porteur.is_none()
            && let Some(p) = pos_de(o.lieu)
        {
            let case = |v: f32| ((v + 500.0) / 2.0).floor().clamp(0.0, 499.0) as usize;
            if constructible(p.tile, case(p.local[1]) * 500 + case(p.local[0])) == Some(true) {
                r.push((o.id, "À terre : un navire se pose sur l'eau"));
            }
        }
    }
    for (id, place) in appontages(doc, types) {
        if types.pret && place.is_none() {
            r.push((id, "Ce pont ne l'accueille pas, ou n'a plus de spot libre"));
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editeur::document::Lieu;
    use crate::editeur::jugement::tests::document;
    use crate::editeur::types::{Appontage, TypeAeronef, TypeUnite};
    use beta1_common::catalogue::{Cargaison, PontEnvol, UniteCompte};

    fn navire(genre: &str, x: f64, nom: &str, a_bord: Option<&str>) -> String {
        let a_bord = a_bord.map(|n| format!("a_bord = \"{n}\"\n")).unwrap_or_default();
        format!(
            "[[scenario.navires]]\nzone = \"LAMB93\"\nx = {x}\ny = 6829400.0\ntype = \"{genre}\"\nnom = \"{nom}\"\n{a_bord}"
        )
    }

    fn type_navire(embarcation: bool, radier: u16) -> TypeNavire {
        TypeNavire {
            nom: String::new(),
            modele: None,
            longueur: 10.0,
            largeur: 5.0,
            embarcation,
            places: [3, 1, radier],
            colons: 2,
            charge: 1000.0,
            cargaison: Cargaison::Mixte,
            pont: None,
        }
    }

    #[test]
    fn flotte_refusee_comme_au_serveur() {
        let types = Types {
            pret: true,
            navires: BTreeMap::from([
                ("pha".to_owned(), type_navire(false, 2)),
                ("fregate".to_owned(), type_navire(false, 0)),
                ("eda-r".to_owned(), type_navire(true, 0)),
            ]),
            ..Default::default()
        };
        let doc = document(
            &[
                navire("pha", 143200.0, "pha", None),
                navire("eda-r", 143200.0, "eda-1", Some("pha")),
                navire("fregate", 145200.0, "fregate", None),
                // Embarcation à bord d'un navire sans radier.
                navire("eda-r", 145200.0, "eda-2", Some("fregate")),
                // Porteur inconnu.
                navire("eda-r", 147200.0, "eda-3", Some("bpc")),
                // Nom déjà pris.
                navire("fregate", 147200.0, "pha", None),
            ]
            .concat(),
        );
        // La tile du dernier est à terre, les autres en mer.
        let terre = pos_de(doc.objets()[5].lieu).unwrap().tile;
        let r = refus_flotte(&doc, &types, |t, _| Some(t == terre));
        let navire = |rang| Id { genre: Genre::Navire, rang };
        assert_eq!(
            r,
            [
                (navire(3), "Pas une embarcation, ou son porteur n'a pas de radier"),
                (navire(4), "Aucun navire de ce nom (avant lui, pour une embarcation)"),
                (navire(5), "Nom de navire en double"),
                (navire(5), "À terre : un navire se pose sur l'eau"),
            ]
        );
        // Catalogue pas encore reçu : les types ne sont pas jugés, les noms si.
        let r = refus_flotte(&doc, &Types::default(), |_, _| None);
        assert_eq!(r.iter().map(|(id, _)| id.rang).collect::<Vec<_>>(), [4, 5]);
    }

    fn aeronef(genre: &str, pont: &str) -> String {
        format!("[[scenario.aeronefs]]\nzone = \"LAMB93\"\nx = 1.0\ny = 2.0\ntype = \"{genre}\"\npont = \"{pont}\"\n")
    }

    /// Un porte-hélicoptères à deux spots, une frégate sans pont, un hélicoptère, un avion embarqué, deux unités.
    fn types() -> Types {
        let pont = PontEnvol { hauteur: 12.0, spots: vec![[40.0, 5.0], [-20.0, 0.0]], avions: false };
        let avion = |appontage| TypeAeronef {
            nom: String::new(),
            modele: None,
            chargements: vec![],
            fret: false,
            vide: None,
            appontage,
        };
        let unite = |vehicule| TypeUnite {
            nom: String::new(),
            vehicule,
            ecart: 3.0,
            gabarit: [1.0, 1.0],
            modele: None,
            artillerie: false,
        };
        Types {
            pret: true,
            unites: BTreeMap::from([("fusilier".to_owned(), unite(false)), ("vbci".to_owned(), unite(true))]),
            aeronefs: BTreeMap::from([
                ("nh90".to_owned(), avion(Appontage::Tous)),
                ("rafale-m".to_owned(), avion(Appontage::PorteAvions)),
            ]),
            navires: BTreeMap::from([
                ("pha".to_owned(), TypeNavire { pont: Some(pont), ..type_navire(false, 1) }),
                ("fregate".to_owned(), type_navire(false, 0)),
                ("vraquier".to_owned(), TypeNavire { cargaison: Cargaison::Seche, ..type_navire(false, 0) }),
            ]),
            masses: BTreeMap::from([("gazole".to_owned(), 0.8)]),
            unites_compte: BTreeMap::from([("gazole".to_owned(), UniteCompte::Litre)]),
            ..Default::default()
        }
    }

    #[test]
    fn chaque_aeronef_a_son_spot() {
        // Cap 0 par défaut : le navire regarde le nord ; l'avant est au nord, bâbord à l'ouest.
        let doc = document(
            &[
                aeronef("nh90", "pha"),
                aeronef("rafale-m", "pha"),
                aeronef("nh90", "pha"),
                aeronef("nh90", "pha"),
                aeronef("nh90", "fregate"),
                navire("pha", 143200.0, "pha", None),
                navire("fregate", 145200.0, "fregate", None),
            ]
            .concat(),
        );
        let types = types();
        let places = appontages(&doc, &types);
        let centre = pos_de(Lieu { zone: 0, x: 143_200.0, y: 6_829_400.0 }).unwrap();
        let ecart = |rang| {
            let spot = places[&Id { genre: Genre::Aeronef, rang }];
            spot.map(|s| (centre.vector_to(s.pos).map(|v| v.round() as i32), s.hauteur))
        };
        assert_eq!(ecart(0), Some(([-5, 40], 12.0)));
        assert_eq!(ecart(1), None, "un avion ne se pose pas sur un porte-hélicoptères");
        assert_eq!(ecart(2), Some(([0, -20], 12.0)));
        assert_eq!((ecart(3), ecart(4)), (None, None), "plus de spot ; pas de pont");
        let refuses: Vec<usize> = refus_flotte(&doc, &types, |_, _| None).iter().map(|(id, _)| id.rang).collect();
        assert_eq!(refuses, [1, 3, 4]);
    }

    #[test]
    fn un_navire_trop_charge() {
        let groupe = |membres: &str| {
            format!(
                "[[scenario.groupes]]\nzone = \"LAMB93\"\nx = 1.0\ny = 2.0\nmembres = [{membres}]\na_bord = \"pha\"\n"
            )
        };
        let types = types();
        let raison = |corps: &[String]| {
            let doc = document(&corps.concat());
            let refus = refus_flotte(&doc, &types, |_, _| None);
            refus.first().map(|(_, r)| *r)
        };
        let pha = navire("pha", 143200.0, "pha", None);
        let plein = groupe("\"fusilier\", \"fusilier\", \"vbci\"");
        assert_eq!(raison(&[plein.clone(), pha.clone() + "colons = 1\n"]), None);
        assert_eq!(
            raison(&[plein.clone(), pha.clone() + "colons = 2\n"]),
            Some("Plus d'unités à pied et de colons à bord que de places")
        );
        assert_eq!(raison(&[pha.clone() + "colons = 3\n"]), Some("Plus de colons à bord que ce navire n'en prend"));
        assert_eq!(raison(&[plein, groupe("\"vbci\""), pha.clone()]), Some("Plus de véhicules à bord que de places"));
        assert_eq!(raison(&[pha.clone() + "stocks = { gazole = 1200.0 }\n"]), None);
        assert_eq!(
            raison(&[pha.clone() + "stocks = { gazole = 1300.0 }\n"]),
            Some("Des stocks trop lourds pour ses cales")
        );
        assert_eq!(raison(&[pha + "aviation = { gazole = 1300.0 }\n"]), None);
        let fregate = navire("fregate", 145200.0, "fregate", None) + "aviation = { gazole = 1.0 }\n";
        assert_eq!(raison(&[fregate]), Some("Une soute d'aviation sans pont d'envol"));
        let vraquier = navire("vraquier", 147200.0, "vraquier", None) + "stocks = { gazole = 1.0 }\n";
        assert_eq!(raison(&[vraquier]), Some("Des stocks que ses cales ne prennent pas"));
    }
}
