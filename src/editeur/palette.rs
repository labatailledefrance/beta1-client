//! Palette de l'éditeur : tout ce qui se pose, rangé par rubriques et filtré par un mot.

use bevy_egui::egui;

use beta1_common::catalogue::Categorie;
use beta1_common::protocol::Echelon;

use super::action::{Action, Outil};
use super::batiments::Batiment;
use super::document::{Cale, Detail, Emport};
use super::proprietes::titre_echelon;
use super::types::Types;

/// Rayon d'un dépôt nouvellement posé (m).
const RAYON_DEPOT: f64 = 100.0;

/// Un objet de la palette.
struct Modele {
    detail: Detail,
    nom: String,
    /// Ce qu'on en dit au survol : son identifiant.
    bulle: String,
}

impl Modele {
    fn new(detail: Detail, nom: &str, bulle: impl Into<String>) -> Modele {
        Modele { detail, nom: nom.to_owned(), bulle: bulle.into() }
    }
}

/// Une rubrique de la palette, ouverte ou fermée au départ.
struct Rubrique {
    titre: &'static str,
    ouverte: bool,
    modeles: Vec<Modele>,
}

/// Le filtre de la palette, en minuscules.
struct Filtre(String);

impl Filtre {
    fn garde(&self, id: &str, nom: &str) -> bool {
        self.0.is_empty() || id.contains(&self.0) || nom.to_lowercase().contains(&self.0)
    }

    /// Une rubrique d'objets du catalogue (identifiant, nom, ce qu'on pose), ceux que garde le filtre.
    fn rubrique<'a>(
        &self,
        titre: &'static str,
        objets: impl Iterator<Item = (&'a String, &'a str, Detail)>,
    ) -> Rubrique {
        let gardes = objets.filter(|(id, nom, _)| self.garde(id, nom));
        let modeles = gardes.map(|(id, nom, detail)| Modele::new(detail, nom, id)).collect();
        Rubrique { titre, ouverte: true, modeles }
    }
}

/// Unités, seules dans leur groupe.
fn unites(types: &Types, filtre: &Filtre) -> [Rubrique; 2] {
    [("Véhicules", true), ("Soldats", false)].map(|(titre, vehicule)| {
        let siennes = types.unites.iter().filter(|(_, t)| t.vehicule == vehicule);
        let groupe = |id: &String| Detail::Groupe {
            membres: vec![id.clone()],
            regiment: None,
            rayon_degage: None,
            a_bord: None,
        };
        filtre.rubrique(titre, siennes.map(|(id, t)| (id, t.nom.as_str(), groupe(id))))
    })
}

/// Formations d'un échelon.
fn formations(types: &Types, filtre: &Filtre, echelon: Echelon) -> Vec<Modele> {
    let siennes = types.formations.iter().filter(|(id, t)| t.echelon == echelon && filtre.garde(id, &t.nom));
    let modele = |(id, t): (&String, &super::types::TypeFormation)| {
        let detail = Detail::Formation {
            modele: id.clone(),
            regiment: None,
            rayon_degage: None,
            a_bord: None,
            places: Vec::new(),
        };
        Modele::new(detail, &t.nom, format!("{id} : {} unités", t.effectif()))
    };
    siennes.map(modele).collect()
}

/// Ce qui n'est ni une unité ni une formation.
fn autres(types: &Types, filtre: &Filtre) -> Vec<Rubrique> {
    let aeronef = |id: &String| Detail::Aeronef { genre: id.clone(), carburant: None, emport: Emport::default() };
    let navire = |id: &String| Detail::Navire { genre: id.clone(), nom: None, a_bord: None, cale: Cale::default() };
    let mut liste = vec![
        filtre.rubrique("Aéronefs", types.aeronefs.iter().map(|(id, t)| (id, t.nom.as_str(), aeronef(id)))),
        filtre.rubrique("Navires", types.navires.iter().map(|(id, t)| (id, t.nom.as_str(), navire(id)))),
    ];
    for (titre, categorie) in [
        ("Constructions : défenses", Categorie::Defenses),
        ("Constructions : franchissement", Categorie::Franchissement),
        ("Constructions : soutien", Categorie::Soutien),
    ] {
        let siennes = types.constructions.iter().filter(|(_, t)| t.categorie == categorie);
        let construction = |id: &String| Detail::Construction { genre: id.clone(), niveau: 0 };
        liste.push(filtre.rubrique(titre, siennes.map(|(id, t)| (id, t.nom.as_str(), construction(id)))));
    }
    let depot = Detail::Depot { rayon: RAYON_DEPOT, stocks: Vec::new() };
    let fob = Detail::Fob { nom: "Base avancée".to_owned() };
    let logistique = vec![
        Modele::new(depot, "Dépôt sans modèle", "depot"),
        Modele::new(fob, "Base avancée (nom sur la carte)", "fob"),
    ];
    liste.push(Rubrique { titre: "Logistique", ouverte: true, modeles: logistique });
    let site = |id: &String, nom: &String| Detail::Site { categorie: id.clone(), nom: nom.clone() };
    let lieux = filtre.rubrique("Lieux", types.categories.iter().map(|(id, nom)| (id, nom.as_str(), site(id, nom))));
    liste.push(Rubrique { ouverte: false, ..lieux });
    let batiments = Batiment::modeles()
        .into_iter()
        .map(|(nom, b)| Modele::new(Detail::Batiment(Box::new(b)), nom, "à retoucher une fois posé"));
    liste.push(Rubrique { titre: "Bâtiments", ouverte: true, modeles: batiments.collect() });
    liste
}

/// Les objets d'une rubrique : un clic en fait l'outil, un second le lâche.
fn choisir(ui: &mut egui::Ui, modeles: Vec<Modele>, outil: &Outil, actions: &mut Vec<Action>) {
    for m in modeles {
        let actif = matches!(outil, Outil::Poser(d) if *d == m.detail);
        if ui.selectable_label(actif, m.nom).on_hover_text(m.bulle).clicked() {
            actions.push(Action::Outil(if actif { Outil::Choisir } else { Outil::Poser(m.detail) }));
        }
    }
}

/// Une rubrique ; celle que le filtre a vidée ne se montre pas.
fn montrer(ui: &mut egui::Ui, x: Rubrique, outil: &Outil, actions: &mut Vec<Action>) {
    if !x.modeles.is_empty() {
        let entete = egui::CollapsingHeader::new(x.titre).default_open(x.ouverte);
        entete.show(ui, |ui| choisir(ui, x.modeles, outil, actions));
    }
}

/// Panneau de gauche : la palette, et où elle est à l'écran. `outil` : ce qu'on pose.
pub(super) fn palette(
    racine: &mut egui::Ui,
    (filtre, outil): (&mut String, &Outil),
    types: &Types,
    actions: &mut Vec<Action>,
) -> egui::Rect {
    let r = egui::Panel::left("palette").default_size(250.0).show(racine, |ui| {
        ui.heading("Poser");
        if !types.pret {
            ui.weak("En attente du catalogue du serveur…");
            return;
        }
        ui.horizontal(|ui| {
            ui.label("Filtre");
            ui.text_edit_singleline(filtre);
        });
        let filtre = Filtre(filtre.to_lowercase());
        egui::ScrollArea::vertical().show(ui, |ui| {
            for x in unites(types, &filtre) {
                montrer(ui, x, outil, actions);
            }
            // Fermées au départ, ouvertes par le filtre : il y en a près de cent.
            let ouvertes = (!filtre.0.is_empty()).then_some(true);
            egui::CollapsingHeader::new("Formations").open(ouvertes).show(ui, |ui| {
                for e in Echelon::TOUS.into_iter().filter(|e| e.a_terre()).rev() {
                    let entete = egui::CollapsingHeader::new(titre_echelon(e)).open(ouvertes);
                    entete.show(ui, |ui| choisir(ui, formations(types, &filtre, e), outil, actions));
                }
            });
            for x in autres(types, &filtre) {
                montrer(ui, x, outil, actions);
            }
            ui.weak(
                "Pour retirer un bâtiment, l'endommager, y mettre des survivants ou un monument : cliquer dessus, sans outil.",
            );
        });
    });
    r.response.rect
}
