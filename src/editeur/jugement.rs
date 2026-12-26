//! Ce que le serveur refuserait du scénario au démarrage, jugé dans l'éditeur pour le
//! montrer avant l'enregistrement (G-06) : constructions sur l'eau, sans rien dessous ou
//! sur l'emprise d'une autre, emplacements d'avion sans piste, avions sans emplacement,
//! navires à terre, embarcations sans porteur (logique pure ; le terrain vient de
//! l'appelant).

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, Gabarit, cap_scenario};
use beta1_common::emprise::{Emprise, genent};
use beta1_common::geo::{Pos, TileId};
use beta1_common::piste::{self, Piste, RefPiste};
use beta1_common::pont::Dessous;
use beta1_common::protocol::BATIE;

use super::document::{Detail, Document, Genre, Id, pos_de};
use super::types::Types;
use crate::constructions::{Accroche, EMPILE, Placement, Vue as VueConstruction, pistes, ponts, terrain_refuse};

/// Marge (m) au-delà de laquelle deux constructions ne partagent aucune case de 2 m : la
/// diagonale d'une case, arrondie au-dessus.
const MARGE_CASES: f32 = 3.0;
/// Les constructions du document, comme le client les voit (indice = rang parmi elles).
pub(super) fn vues_constructions(doc: &Document, types: &Types) -> Vec<(Id, VueConstruction)> {
    doc.objets()
        .iter()
        .filter_map(|o| {
            let Detail::Construction { genre, niveau } = &o.detail else { return None };
            let t = types.constructions.get(genre)?;
            let pos = pos_de(o.lieu)?;
            let vue = VueConstruction {
                numero: o.id.rang as u32,
                pos,
                genre: t.indice,
                cap: cap_scenario(o.cap),
                niveau: *niveau,
                avancement: BATIE,
                ouvrage: None,
            };
            Some((o.id, vue))
        })
        .collect()
}

/// Avions du document qui n'auraient pas d'emplacement (comme le serveur les pose au
/// démarrage) : dans l'ordre du fichier, chacun prend l'emplacement libre le plus proche, à
/// moins de sa portée ; un emplacement refusé ne compte pas.
pub(super) fn avions_sans_emplacement(
    c: &Catalogue,
    doc: &Document,
    vues: &[(Id, VueConstruction)],
    refusees: &BTreeMap<Id, &'static str>,
) -> Vec<(Id, &'static str)> {
    let emplacements: Vec<(Pos, f32, Gabarit)> = vues
        .iter()
        .filter(|(id, v)| v.niveau == 0 && !refusees.contains_key(id))
        .filter_map(|(_, v)| {
            let e = c.constructions().get(usize::from(v.genre))?.emplacement?;
            Some((v.pos, e.portee, e.gabarit))
        })
        .collect();
    let avions: Vec<(Id, (Pos, Gabarit))> = doc
        .objets()
        .iter()
        .filter_map(|o| {
            let Detail::Aeronef { genre, .. } = &o.detail else { return None };
            let f = c.aeronefs().iter().find(|a| a.id == *genre)?.voilure_fixe.as_ref()?;
            Some((o.id, (pos_de(o.lieu)?, f.gabarit)))
        })
        .collect();
    let positions: Vec<(Pos, Gabarit)> = avions.iter().map(|(_, p)| *p).collect();
    piste::affecter(&positions, &emplacements)
        .into_iter()
        .zip(&avions)
        .filter(|(k, _)| k.is_none())
        .map(|(_, (id, _))| (*id, "Aucun emplacement d'avion libre à portée et à son gabarit"))
        .collect()
}

/// Navires et passagers que le serveur refuserait au démarrage (comme `catalogue::compiler`) :
/// nom en double, porteur introuvable, embarcation sans radier ; et un navire posé à terre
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
                let radier = types.navires.get(g).is_some_and(|t| t.radier);
                if types.pret && !(embarcation && radier) {
                    r.push((o.id, "Pas une embarcation, ou son porteur n'a pas de radier"));
                }
            }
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
    r
}

/// Pourquoi le serveur refuserait chaque construction du document au démarrage (comme
/// `constructions::deployer`) : case occupée (eau, bâtiment), pont du génie sans appui, rien dessous, emprise prise,
/// emplacement d'avion sans piste à portée (`pistes_autour` : celles en dur des 9 tiles autour d'un point, `None` tant
/// qu'elles ne sont pas toutes chargées ; les pistes sommaires sont dans les `vues`). `dessous` : ce qu'il y a sous une
/// case de 2 m (`None` : tile pas chargée).
/// Chaque construction n'est comparée qu'à ses voisines assez proches pour la recouvrir ou
/// partager une case de 2 m avec elle : les autres ne changent rien au jugement.
pub(super) fn refus(
    catalogue: &Catalogue,
    vues: &[(Id, VueConstruction)],
    dessous: impl Fn(TileId, usize) -> Option<Dessous>,
    pistes_autour: impl Fn(Pos) -> Option<Vec<(RefPiste, Piste)>>,
) -> BTreeMap<Id, &'static str> {
    let emprise =
        |v: &VueConstruction| catalogue.constructions().get(usize::from(v.genre)).map(|t| Emprise::de(t, v.pos, v.cap));
    let constructible = |t: TileId, k: usize| dessous(t, k).map(|d| d == Dessous::Terre);
    // Demi-diagonale de chaque emprise : tout son contour est à moins de cette distance du centre.
    let rayons: Vec<f32> = vues.iter().map(|(_, v)| emprise(v).map_or(0.0, |e| e.demi[0].hypot(e.demi[1]))).collect();
    let sommaires = pistes::sommaires(catalogue, vues.iter().map(|x| &x.1));
    let mut r = BTreeMap::new();
    for (k, (id, v)) in vues.iter().enumerate() {
        let autres: Vec<VueConstruction> = vues
            .iter()
            .enumerate()
            .filter(|(j, (_, w))| *j != k && w.pos.distance(v.pos) <= rayons[k] + rayons[*j] + MARGE_CASES)
            .map(|(_, (_, w))| *w)
            .collect();
        let place = Placement {
            genre: v.genre,
            pos: v.pos,
            cap: v.cap,
            niveau: v.niveau,
            accroche: Accroche::Libre,
            base: 0.0,
            pente: 0.0,
            sols: [0.0; 4],
            remblai: 0.0,
            refus: None,
        };
        let raison = if v.niveau == 0 {
            terrain_refuse(catalogue, &place, &autres, constructible)
                .then_some("Sur l'eau, un bâtiment ou hors de la zone")
        } else {
            let empilee = autres.iter().any(|w| {
                w.genre == v.genre && w.cap == v.cap && w.niveau + 1 == v.niveau && w.pos.distance(v.pos) < EMPILE
            });
            (!empilee).then_some("Rien dessous (même type, même cap, même centre, un niveau plus bas)")
        };
        let type_de = |v: &VueConstruction| catalogue.constructions().get(usize::from(v.genre));
        let prise = type_de(v).zip(emprise(v)).is_some_and(|(t, e)| {
            let gene =
                |w: &VueConstruction| type_de(w).zip(emprise(w)).is_some_and(|(tw, o)| genent((t, &e), (tw, &o)));
            autres.iter().filter(|w| w.niveau == v.niveau).any(gene)
        });
        // Un module de pont flottant suit ceux que le fichier pose avant lui.
        let sans_appui = type_de(v).and_then(|t| t.pont).zip(emprise(v)).and_then(|(p, e)| {
            let avant: Vec<VueConstruction> = autres.iter().filter(|w| w.numero < v.numero).copied().collect();
            ponts::refus(p, &e, &ponts::modules(catalogue, &avant), &dessous)
        });
        // Emplacement d'avion : une piste à portée (tiles pas chargées : on ne sait pas).
        let sans_piste = type_de(v)
            .and_then(|t| t.emplacement)
            .and_then(|e| pistes::sans_piste(pistes::autour(pistes_autour(v.pos), &sommaires, v.pos), v.pos, &e));
        let raison =
            raison.or(sans_appui).or(prise.then_some("Emprise prise par une autre construction")).or(sans_piste);
        if let Some(x) = raison {
            r.insert(*id, x);
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editeur::types::{TypeConstruction as TypeEditeur, TypeNavire};
    use beta1_common::catalogue::{
        Categorie, ClasseItineraire, Contenu, Emplacement, IdItineraire, IdRessource, IdUnite, PontDuGenie,
        TypeAeronef, TypeConstruction, TypeRessource, TypeUnite, UniteCompte, VoilureFixe,
    };

    const ICI: Pos = Pos { tile: TileId { ix: 104, iy: 6848 }, local: [0.0, 0.0] };
    // Rangs dans le catalogue, trié par identifiant.
    const PLACE_CHASSEUR: u16 = 0;
    const PLACE_GROS: u16 = 1;
    const HESCO: u16 = 2;
    const PONT: u16 = 3;

    fn catalogue() -> Catalogue {
        let c = |id: &str, l, w, niveaux, emplacement: Option<Emplacement>| TypeConstruction {
            id: id.into(),
            categorie: Categorie::Defenses,
            longueur: l,
            largeur: w,
            hauteur: 1.1,
            niveaux,
            cout: vec![],
            batisseurs: vec![IdUnite(0)],
            regiments: vec![],
            batisseurs_min: 1,
            duree: 60.0,
            portee_materiaux: 300.0,
            franchissable: emplacement.is_some(),
            terrassement: None,
            pont: None,
            piste: None,
            emplacement,
            hopital: None,
            logement: None,
            atelier: None,
            poste: None,
            electrique: None,
            traitement: None,
            remise: None,
            solidite: beta1_common::catalogue::Solidite {
                points: 3600.0,
                seuils: [5.0, 15.0],
                demontage: 0.5,
                recuperation: 0.25,
            },
            obstacle: beta1_common::catalogue::Obstacle { cout: 40, traversee: None, porte: false },
            depot: None,
        };
        let place = |portee, gabarit| Some(Emplacement { portee, gabarit });
        let avion = |id: &str, gabarit| TypeAeronef {
            id: id.into(),
            vitesse: 250.0,
            vitesse_verticale: 20.0,
            hauteur_croisiere: 3000.0,
            longueur: 15.3,
            envergure: 10.9,
            places: 0,
            carburant: IdRessource(0),
            secours: None,
            reservoir: 1000.0,
            consommation: 1.0,
            debit_plein: 10.0,
            portee_bruit: 5000.0,
            voilure_fixe: Some(VoilureFixe {
                vitesse_min: 70.0,
                roulage: 800.0,
                virage: 0.2,
                vitesse_roulage: 10.0,
                gabarit,
                embarque: false,
                sommaire: false,
            }),
            chargements: vec![],
            fret: None,
            largage: None,
            soute: None,
            treuil: None,
            elingue: None,
            heliportage: None,
            saut: None,
            ejection: None,
            entretien: None,
            ravitailleur: None,
            perche: false,
            catapulte: false,
            ecopage: None,
            guidage: 0.0,
            plafond: 0.0,
            reconnaissance: 0.0,
            armes: vec![],
            vue_de_nuit: None,
        };
        Catalogue::new(Contenu {
            mods: vec![("base".into(), "0".into())],
            ressources: vec![TypeRessource { id: "f-34".into(), unite: UniteCompte::Litre, masse: 0.8, volume: 1.0 }],
            itineraires: vec![ClasseItineraire {
                id: "pieton".into(),
                masse_t: 0,
                largeur_dm: 1,
                hauteur_dm: 1,
                chenille: false,
                vmax: [5; 7],
                pluie: 1.0,
                neige: 1.0,
            }],
            unites: vec![TypeUnite {
                id: "sapeur".into(),
                itineraire: IdItineraire(0),
                vitesse_marche: 1.4,
                vitesse_course: 3.5,
                armes: vec![],
                vehicule: None,
                seuil_alerte: 0.25,
                sanitaire: false,
                reaffectation: None,
                infirmier: false,
                civil: false,
                guidage: 0.0,
                reconnaissance: 0.0,
                experience: 0.0,
                inventaire: None,
                vue_de_nuit: None,
                optique: false,
                abri: beta1_common::catalogue::Abri { menace: 1.0, rayon_menace: 60.0, pertes: 0.5, portee: 150.0 },
            }],
            constructions: vec![
                c("emplacement-chasseur", 20.0, 20.0, 1, place(300.0, Gabarit::Chasseur)),
                c("emplacement-gros-porteur", 50.0, 50.0, 1, place(300.0, Gabarit::GrosPorteur)),
                c("hesco", 1.2, 1.2, 2, None),
                TypeConstruction {
                    pont: Some(PontDuGenie::Flottant),
                    franchissable: true,
                    ..c("pont-flottant", 10.0, 10.0, 1, None)
                },
            ],
            aeronefs: vec![avion("a400m", Gabarit::GrosPorteur), avion("rafale", Gabarit::Chasseur)],
            ..Default::default()
        })
        .unwrap()
    }

    fn vue(rang: usize, pos: Pos, genre: u16, niveau: u8) -> (Id, VueConstruction) {
        let id = Id { genre: Genre::Construction, rang };
        (id, VueConstruction { numero: rang as u32, pos, genre, cap: 0, niveau, avancement: BATIE, ouvrage: None })
    }

    fn partout(_: TileId, _: usize) -> Option<Dessous> {
        Some(Dessous::Terre)
    }

    fn sans_piste(_: Pos) -> Option<Vec<(RefPiste, Piste)>> {
        Some(Vec::new())
    }

    #[test]
    fn constructions_refusees_comme_au_serveur() {
        let c = catalogue();
        let vues = [
            vue(0, ICI, HESCO, 0),
            // Sur le premier, un niveau plus haut, même centre : accepté.
            vue(1, ICI, HESCO, 1),
            // À 40 cm du premier, au sol : les deux emprises se recouvrent.
            vue(2, ICI.offset([0.4, 0.0]), HESCO, 0),
            // En l'air, sans rien dessous.
            vue(3, ICI.offset([10.0, 0.0]), HESCO, 1),
            // Sur l'eau.
            vue(4, ICI.offset([20.0, 0.0]), HESCO, 0),
        ];
        let eau = Emprise::de(&c.constructions()[usize::from(HESCO)], vues[4].1.pos, 0).cases();
        let terre = |t: TileId, k: usize| Some(if eau.contains(&(t, k)) { Dessous::Eau } else { Dessous::Terre });
        let r = refus(&c, &vues, terre, sans_piste);
        let id = |rang| Id { genre: Genre::Construction, rang };
        assert_eq!(r.get(&id(0)), Some(&"Emprise prise par une autre construction"));
        assert_eq!(r.get(&id(1)), None);
        assert_eq!(r.get(&id(2)), Some(&"Emprise prise par une autre construction"));
        assert!(r.get(&id(3)).is_some_and(|x| x.starts_with("Rien dessous")));
        assert_eq!(r.get(&id(4)), Some(&"Sur l'eau, un bâtiment ou hors de la zone"));
        // Tiles pas chargées : on ne sait pas, le serveur jugera.
        assert!(refus(&c, &vues[4..], |_, _| None, sans_piste).is_empty());
    }

    #[test]
    fn un_pont_flottant_dans_l_ordre_du_fichier() {
        let c = catalogue();
        // De l'eau partout à l'est : le premier module touche la berge, chacun des autres celui d'avant.
        let fleuve = |_: TileId, k: usize| Some(if k % 500 > 250 { Dessous::Eau } else { Dessous::Terre });
        let module = |rang: usize, x: f32| vue(rang, ICI.offset([x, 0.0]), PONT, 0);
        assert!(refus(&c, &[module(0, 3.0), module(1, 13.0), module(2, 23.0)], fleuve, sans_piste).is_empty());
        let r = refus(&c, &[module(0, 13.0), module(1, 3.0)], fleuve, sans_piste);
        assert_eq!(r.keys().map(|id| id.rang).collect::<Vec<_>>(), [0], "posé avant ce qui le porte");
    }

    #[test]
    fn emplacement_d_avion_et_piste_a_portee() {
        let c = catalogue();
        let vues = [vue(0, ICI, PLACE_CHASSEUR, 0)];
        // Une piste de 2 km, axe est-ouest, 250 m au nord de l'emplacement (portée 300 m).
        let piste = Piste { centre: [0.0, 250.0], axe: [1.0, 0.0], longueur: 2000.0 };
        let proche = |_: Pos| Some(vec![(RefPiste::dur(ICI.tile, 0), piste)]);
        assert!(refus(&c, &vues, partout, proche).is_empty());
        let loin = Piste { centre: [0.0, 400.0], ..piste };
        let loin = |_: Pos| Some(vec![(RefPiste::dur(ICI.tile, 0), loin)]);
        assert_eq!(refus(&c, &vues, partout, loin).values().collect::<Vec<_>>(), [&"Aucune piste en dur à portée"]);
        assert_eq!(refus(&c, &vues, partout, sans_piste).len(), 1);
        // Tiles autour pas toutes chargées : on ne sait pas.
        assert!(refus(&c, &vues, partout, |_| None).is_empty());
    }

    /// Scénario d'essai : `corps` après l'en-tête.
    fn document(corps: &str) -> Document {
        Document::lire(&format!(
            "[scenario]\ngraine = 1\ndensite_zombies = 0.0\ntype_zombie = \"ordinaire\"\nzones_peuplees = []\n\
             tiles_actives = []\nsans_zombie = []\n{corps}"
        ))
        .unwrap()
    }

    fn avion(genre: &str, x: f64) -> String {
        format!("[[scenario.aeronefs]]\nzone = \"LAMB93\"\nx = {x}\ny = 6848500.0\ntype = \"{genre}\"\n")
    }

    #[test]
    fn avions_sans_emplacement_dans_l_ordre_du_fichier() {
        let c = catalogue();
        let doc = document(&[avion("rafale", 104500.0), avion("a400m", 104500.0), avion("rafale", 104500.0)].concat());
        let p = pos_de(doc.objets()[0].lieu).unwrap();
        // Un emplacement de chasseur, un de gros porteur, tout près.
        let vues = [vue(0, p.offset([30.0, 0.0]), PLACE_CHASSEUR, 0), vue(1, p.offset([-80.0, 0.0]), PLACE_GROS, 0)];
        let aeronef = |rang| Id { genre: Genre::Aeronef, rang };
        let refusees = BTreeMap::new();
        // Le premier Rafale prend le plus proche (chasseur), l'A400M le seul à son gabarit,
        // le second Rafale n'a plus rien.
        let r = avions_sans_emplacement(&c, &doc, &vues, &refusees);
        assert_eq!(r.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [aeronef(2)]);
        // Un emplacement refusé ne compte pas : l'A400M n'a plus le sien.
        let refusees = BTreeMap::from([(vues[1].0, "Sur l'eau, un bâtiment ou hors de la zone")]);
        let r = avions_sans_emplacement(&c, &doc, &vues, &refusees);
        assert_eq!(r.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [aeronef(1), aeronef(2)]);
        // Trop loin (au-delà de la portée de l'emplacement) : sans emplacement.
        let loin = [vue(0, p.offset([400.0, 0.0]), PLACE_GROS, 0)];
        assert_eq!(avions_sans_emplacement(&c, &doc, &loin, &BTreeMap::new()).len(), 3);
    }

    fn navire(genre: &str, x: f64, nom: &str, a_bord: Option<&str>) -> String {
        let a_bord = a_bord.map(|n| format!("a_bord = \"{n}\"\n")).unwrap_or_default();
        format!(
            "[[scenario.navires]]\nzone = \"LAMB93\"\nx = {x}\ny = 6829400.0\ntype = \"{genre}\"\nnom = \"{nom}\"\n{a_bord}"
        )
    }

    #[test]
    fn flotte_refusee_comme_au_serveur() {
        let type_navire = |embarcation, radier| TypeNavire {
            nom: String::new(),
            modele: None,
            longueur: 10.0,
            largeur: 5.0,
            embarcation,
            radier,
        };
        let types = Types {
            pret: true,
            navires: BTreeMap::from([
                ("pha".to_owned(), type_navire(false, true)),
                ("fregate".to_owned(), type_navire(false, false)),
                ("eda-r".to_owned(), type_navire(true, false)),
            ]),
            constructions: BTreeMap::from([(
                "hesco".to_owned(),
                TypeEditeur { nom: String::new(), indice: 0, categorie: Categorie::Defenses, niveaux: 2 },
            )]),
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

    #[test]
    fn vues_des_constructions_connues() {
        let types = Types {
            constructions: BTreeMap::from([(
                "hesco".to_owned(),
                TypeEditeur { nom: String::new(), indice: 7, categorie: Categorie::Defenses, niveaux: 2 },
            )]),
            ..Default::default()
        };
        let construction = |genre: &str, niveau| {
            format!(
                "[[scenario.constructions]]\nzone = \"LAMB93\"\nx = 104500.0\ny = 6848500.0\ncap = 90.0\n\
                 type = \"{genre}\"\nniveau = {niveau}\n"
            )
        };
        let doc = document(&[construction("hesco", 1), construction("inconnue", 0)].concat());
        let v = vues_constructions(&doc, &types);
        assert_eq!(v.len(), 1, "type inconnu du catalogue : pas de vue");
        let (id, vue) = v[0];
        assert_eq!((id.rang, vue.genre, vue.niveau, vue.cap), (0, 7, 1, cap_scenario(90.0)));
        assert_eq!(Some(vue.pos), pos_de(doc.objets()[0].lieu));
    }
}
