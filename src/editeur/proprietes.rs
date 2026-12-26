//! Propriétés de l'objet choisi, modifiables : ce que dit le fichier de lui, champ par champ.

use bevy_egui::egui;

use beta1_common::catalogue::MAX_SNLE;
use beta1_common::geo::ZONES;
use beta1_common::protocol::Echelon;

use super::action::Action;
use super::dessin::RAYON_DEGAGE;
use super::document::{Cale, Detail, Document, Emport, Objet, Snle, Stocks};
use super::flotte::{a_bord, masse_en_cale};
use super::types::{Appontage, TypeNavire, Types};

/// Couleur de ce que le serveur refuserait.
const ALERTE: egui::Color32 = egui::Color32::from_rgb(0xff, 0x9a, 0x85);

/// Les quatre SNLE de la Marine nationale : le nom d'un nouveau, tant qu'il en reste un.
const NOMS_SNLE: [&str; 4] = ["Le Triomphant", "Le Téméraire", "Le Vigilant", "Le Terrible"];
/// Missiles à bord d'un nouveau SNLE.
const MISSILES_SNLE: u16 = 16;

/// Noms d'un échelon : ses modèles dans la palette et la liste des modèles.
pub(super) fn titre_echelon(e: Echelon) -> &'static str {
    match e {
        Echelon::Equipe => "Équipes",
        Echelon::Groupe => "Groupes",
        Echelon::Section => "Sections et pelotons",
        Echelon::Compagnie => "Compagnies, escadrons et batteries",
        Echelon::Regiment => "Régiments",
    }
}

/// Propriétés de l'objet choisi.
pub(super) fn proprietes(
    ui: &mut egui::Ui,
    doc: &Document,
    o: &Objet,
    types: &Types,
    refus: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let id = o.id;
    ui.heading(types.nom(o));
    for i in types.inconnus(o) {
        ui.colored_label(ALERTE, format!("⚠ inconnu du catalogue du serveur : {i}"));
    }
    if let Some(r) = refus {
        ui.colored_label(ALERTE, format!("⚠ le serveur la refusera au démarrage : {r}"));
    }
    position(ui, o, actions);
    ui.separator();
    let mut d = o.detail.clone();
    let change = match &mut d {
        Detail::Groupe { membres, regiment, rayon_degage, a_bord } => {
            let a_bord = choisir_porteur(ui, doc, o, types, a_bord, "À terre");
            let regiment = choisir_regiment(ui, types, regiment);
            let membres = groupe(ui, types, membres);
            a_bord | regiment | membres | rayon(ui, rayon_degage)
        }
        Detail::Formation { modele, regiment, rayon_degage, a_bord } => {
            let modele = formation(ui, o, types, modele, actions);
            let a_bord = choisir_porteur(ui, doc, o, types, a_bord, "À terre");
            let regiment = choisir_regiment(ui, types, regiment);
            modele | a_bord | regiment | rayon(ui, rayon_degage)
        }
        Detail::Aeronef { genre, carburant, emport } => aeronef(ui, doc, o, types, (genre, carburant, emport)),
        Detail::Construction { genre, niveau } => construction(ui, types, genre, niveau),
        Detail::Navire { genre, nom, a_bord, cale } => {
            let navire = navire(ui, doc, o, types, (genre, nom, a_bord), actions);
            navire | en_cale(ui, doc, o, types, cale)
        }
        Detail::Depot { rayon, stocks } => depot(ui, types, rayon, stocks),
    };
    if change {
        actions.push(Action::Modifier(id, d, format!("détail {id:?}")));
    }
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Centrer la vue").clicked() {
            actions.push(Action::Centrer(o.lieu));
        }
        if ui.button("Dupliquer").on_hover_text("Ctrl+D").clicked() {
            actions.push(Action::Dupliquer);
        }
        if ui.button("Supprimer").on_hover_text("Suppr").clicked() {
            actions.push(Action::Supprimer);
        }
    });
}

/// Zone, coordonnées et cap.
fn position(ui: &mut egui::Ui, o: &Objet, actions: &mut Vec<Action>) {
    let id = o.id;
    egui::Grid::new("position").num_columns(2).show(ui, |ui| {
        ui.label("Zone");
        ui.label(ZONES.get(usize::from(o.lieu.zone)).copied().unwrap_or("?"));
        ui.end_row();
        let mut l = o.lieu;
        ui.label("x (m, vers l'est)");
        let rx = ui.add(egui::DragValue::new(&mut l.x).speed(0.5).fixed_decimals(1));
        ui.end_row();
        ui.label("y (m, vers le nord)");
        let ry = ui.add(egui::DragValue::new(&mut l.y).speed(0.5).fixed_decimals(1));
        ui.end_row();
        if rx.changed() || ry.changed() {
            actions.push(Action::Deplacer(id, l, format!("position {id:?}")));
        }
        if id.genre.a_un_cap() {
            let mut cap = o.cap;
            ui.label("Cap (°, 0 = nord, sens horaire)").on_hover_text("R, Maj+R : un seizième de tour");
            if ui.add(egui::DragValue::new(&mut cap).range(0.0..=360.0).speed(1.0).fixed_decimals(1)).changed() {
                actions.push(Action::Orienter(id, cap, format!("cap {id:?}")));
            }
            ui.end_row();
        }
    });
}

/// Membres d'un groupe, dans l'ordre de commandement ; rend vrai s'ils ont changé.
fn groupe(ui: &mut egui::Ui, types: &Types, membres: &mut Vec<String>) -> bool {
    let mut change = false;
    ui.label("Membres (le premier commande)");
    let mut retirer = None;
    let mut monter = None;
    for (k, m) in membres.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.small_button("✕").on_hover_text("Retirer").clicked() {
                retirer = Some(k);
            }
            if ui.add_enabled(k > 0, egui::Button::new("↑").small()).on_hover_text("Monter").clicked() {
                monter = Some(k);
            }
            ui.label(types.nom_unite(m)).on_hover_text(m.as_str());
        });
    }
    if let Some(k) = retirer {
        membres.remove(k);
        change = true;
    }
    if let Some(k) = monter {
        membres.swap(k - 1, k);
        change = true;
    }
    egui::ComboBox::from_id_salt("ajouter-membre").selected_text("Ajouter un membre…").show_ui(ui, |ui| {
        for (uid, t) in &types.unites {
            if ui.selectable_label(false, &t.nom).on_hover_text(uid.as_str()).clicked() {
                membres.push(uid.clone());
                change = true;
            }
        }
    });
    change
}

/// Modèle d'une formation, ses unités, et de quoi la décomposer ; rend vrai si le modèle a changé.
fn formation(ui: &mut egui::Ui, o: &Objet, types: &Types, modele: &mut String, actions: &mut Vec<Action>) -> bool {
    let mut change = false;
    let t = types.formations.get(modele.as_str());
    egui::ComboBox::from_label("Modèle").selected_text(t.map_or(modele.as_str(), |t| t.nom.as_str())).show_ui(
        ui,
        |ui| {
            for e in Echelon::TOUS.into_iter().rev() {
                ui.weak(titre_echelon(e));
                for (fid, t) in types.formations.iter().filter(|(_, t)| t.echelon == e) {
                    change |= ui.selectable_value(modele, fid.clone(), &t.nom).changed();
                }
            }
        },
    );
    let Some(t) = types.formations.get(modele.as_str()) else { return change };
    egui::CollapsingHeader::new(format!("Composition : {} unités", t.effectif())).show(ui, |ui| {
        for (u, n) in &t.composition {
            ui.label(format!("{n} × {}", types.nom_unite(u))).on_hover_text(u.as_str());
        }
    });
    let aide = "La remplace par ses subordonnées directes, chacune à sa place, que l'on déplace alors une à une ; \
                en jeu, plus rien ne les commande ensemble";
    if ui
        .add_enabled(t.decomposable, egui::Button::new("Décomposer"))
        .on_hover_text(aide)
        .on_disabled_hover_text("Elle n'a pas de subordonnées")
        .clicked()
    {
        actions.push(Action::Decomposer(o.id));
    }
    change
}

/// Régiment d'un groupe ou d'une formation ; rend vrai s'il a changé.
fn choisir_regiment(ui: &mut egui::Ui, types: &Types, regiment: &mut Option<String>) -> bool {
    let mut change = false;
    let choisi = regiment.as_deref().map_or("Aucun", |r| types.nom_regiment(r)).to_owned();
    egui::ComboBox::from_label("Régiment").selected_text(choisi).show_ui(ui, |ui| {
        change |= ui.selectable_value(regiment, None, "Aucun").changed();
        for (rid, nom) in &types.regiments {
            change |= ui.selectable_value(regiment, Some(rid.clone()), nom).changed();
        }
    });
    change
}

/// Rayon dégagé de zombies au départ ; rend vrai s'il a changé.
fn rayon(ui: &mut egui::Ui, rayon_degage: &mut Option<f64>) -> bool {
    let mut change = false;
    let mut defini = rayon_degage.is_some();
    let mut r = rayon_degage.unwrap_or(RAYON_DEGAGE);
    ui.horizontal(|ui| {
        change |= ui.checkbox(&mut defini, "Rayon dégagé (m)").changed();
        change |= ui.add_enabled(defini, egui::DragValue::new(&mut r).range(0.0..=1000.0).speed(1.0)).changed();
    });
    *rayon_degage = defini.then_some(r);
    change
}

/// Type, pont, plein, armement et fret d'un aéronef ; rend vrai s'il a changé.
fn aeronef(
    ui: &mut egui::Ui,
    doc: &Document,
    o: &Objet,
    types: &Types,
    (genre, carburant, emport): (&mut String, &mut Option<f64>, &mut Emport),
) -> bool {
    let mut change = false;
    egui::ComboBox::from_label("Type")
        .selected_text(types.aeronefs.get(genre.as_str()).map_or(genre.as_str(), |t| t.nom.as_str()))
        .show_ui(ui, |ui| {
            for (aid, t) in &types.aeronefs {
                change |= ui.selectable_value(genre, aid.clone(), &t.nom).changed();
            }
        });
    let mut plein = carburant.is_none();
    let mut c = carburant.unwrap_or(1.0);
    change |= ui.checkbox(&mut plein, "Réservoir plein").changed();
    if !plein {
        change |= ui.add(egui::Slider::new(&mut c, 0.0..=1.0).text("carburant")).changed();
    }
    *carburant = (!plein).then_some(c);
    let Some(t) = types.aeronefs.get(genre.as_str()) else { return change };
    if t.appontage != Appontage::Aucun || emport.pont.is_some() {
        change |= choisir_porteur(ui, doc, o, types, &mut emport.pont, "À terre");
    }
    if let Some((_, premier)) = t.chargements.first() {
        let nom = |c: &str| t.chargements.iter().find(|(x, _)| x == c).map_or(c.to_owned(), |(_, n)| n.clone());
        let defaut = format!("{premier} (par défaut)");
        egui::ComboBox::from_label("Armement")
            .selected_text(emport.chargement.as_deref().map_or(defaut.clone(), nom))
            .show_ui(ui, |ui| {
                change |= ui.selectable_value(&mut emport.chargement, None, &defaut).changed();
                for (cid, nom) in &t.chargements {
                    change |= ui.selectable_value(&mut emport.chargement, Some(cid.clone()), nom).changed();
                }
            });
    }
    // Sur un pont, le serveur n'en charge pas : le fret se prend à terre.
    if (t.fret && emport.pont.is_none()) || !emport.cargaison.is_empty() {
        ui.label("Fret à bord");
        change |= stocks(ui, types, "cargaison", &mut emport.cargaison);
    }
    change
}

/// Type et niveau d'une construction ; rend vrai si elle a changé.
fn construction(ui: &mut egui::Ui, types: &Types, genre: &mut String, niveau: &mut u8) -> bool {
    let mut change = false;
    egui::ComboBox::from_label("Type")
        .selected_text(types.constructions.get(genre.as_str()).map_or(genre.as_str(), |t| t.nom.as_str()))
        .show_ui(ui, |ui| {
            for (cid, t) in &types.constructions {
                change |= ui.selectable_value(genre, cid.clone(), &t.nom).changed();
            }
        });
    let max = types.constructions.get(genre.as_str()).map_or(0, |t| t.niveaux.saturating_sub(1));
    ui.horizontal(|ui| {
        ui.label("Niveau").on_hover_text("0 au sol ; 1 sur un élément du même type, au même centre et au même cap");
        change |= ui.add(egui::DragValue::new(niveau).range(0..=max)).changed();
    });
    change
}

/// Type, nom et porteur d'un navire, et ce qui est à son bord ; rend vrai s'il a changé.
fn navire(
    ui: &mut egui::Ui,
    doc: &Document,
    o: &Objet,
    types: &Types,
    (genre, nom, a_bord): (&mut String, &mut Option<String>, &mut Option<String>),
    actions: &mut Vec<Action>,
) -> bool {
    let id = o.id;
    let mut change = false;
    egui::ComboBox::from_label("Type")
        .selected_text(types.navires.get(genre.as_str()).map_or(genre.as_str(), |t| t.nom.as_str()))
        .show_ui(ui, |ui| {
            for (nid, t) in &types.navires {
                change |= ui.selectable_value(genre, nid.clone(), &t.nom).changed();
            }
        });
    // Le nom s'écrit à la validation (Entrée, ou en quittant le champ) : ses passagers
    // le suivent, et un nom à moitié tapé ne les renomme pas lettre à lettre.
    let cle = egui::Id::new(("nom-navire", id));
    let mut saisie: String = ui.data_mut(|d| d.get_temp(cle)).unwrap_or_else(|| nom.clone().unwrap_or_default());
    let r = ui
        .horizontal(|ui| {
            ui.label("Nom").on_hover_text("Les groupes et les embarcations à bord y renvoient (a_bord)");
            ui.text_edit_singleline(&mut saisie)
        })
        .inner;
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(cle));
        let saisi = saisie.trim().to_owned();
        if Some(&saisi) != nom.as_ref() && !(saisi.is_empty() && nom.is_none()) {
            *nom = (!saisi.is_empty()).then_some(saisi);
            change = true;
        }
    } else if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(cle, saisie));
    }
    if types.navires.get(genre.as_str()).is_some_and(|t| t.embarcation) {
        change |= choisir_porteur(ui, doc, o, types, a_bord, "À flot");
    }
    let passagers = doc.a_bord_de(id);
    if !passagers.is_empty() {
        ui.label("À bord");
        for p in passagers {
            if ui.selectable_label(false, format!("  {}", types.nom(p))).clicked() {
                actions.push(Action::Choisir(p.id));
            }
        }
    } else if nom.is_none() {
        ui.weak("Sans nom, rien ne peut monter à bord.");
    }
    change
}

/// Nom propre, places prises, stocks en cale, soute d'aviation et colons d'un navire ; rend vrai s'ils ont changé.
fn en_cale(ui: &mut egui::Ui, doc: &Document, o: &Objet, types: &Types, cale: &mut Cale) -> bool {
    let mut change = false;
    let mut nom = cale.nom_affiche.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label("Nom affiché").on_hover_text("Son nom propre au jeu (« Tonnerre ») ; vide, celui de son type");
        if ui.add(egui::TextEdit::singleline(&mut nom).char_limit(64)).changed() {
            cale.nom_affiche = (!nom.is_empty()).then_some(nom);
            change = true;
        }
    });
    let Detail::Navire { genre, .. } = &o.detail else { return change };
    let Some(t) = types.navires.get(genre) else { return change };
    for ((quoi, porte), place) in
        ["À pied", "Véhicules", "Embarcations"].into_iter().zip(a_bord(doc, types, o)).zip(t.places)
    {
        if porte > 0 || place > 0 {
            let texte = format!("{quoi} : {porte} pour {place} places");
            let trop = porte > u32::from(place);
            ui.colored_label(if trop { ALERTE } else { ui.visuals().text_color() }, texte);
        }
    }
    if t.places[0] > 0 {
        ui.horizontal(|ui| {
            ui.label("Colons").on_hover_text("À bord au départ ; ils débarquent par un port repris");
            change |= ui.add(egui::DragValue::new(&mut cale.colons).range(0..=t.places[0])).changed();
        });
    }
    if t.charge > 0.0 || !cale.stocks.is_empty() {
        let (porte, place) = (masse_en_cale(types, &cale.stocks) / 1000.0, t.charge / 1000.0);
        ui.label(format!("Stocks en cale : {porte:.0} t pour {place:.0} t"));
        change |= stocks(ui, types, "cales", &mut cale.stocks);
    }
    if t.pont.is_some() || !cale.aviation.is_empty() {
        ui.label("Soute d'aviation").on_hover_text("Carburant et munitions des aéronefs de son pont");
        change |= stocks(ui, types, "aviation", &mut cale.aviation);
    }
    change
}

/// SNLE en patrouille (G-05) : nom, missile et nombre de chacun ; il n'a pas de position.
pub(super) fn snle(ui: &mut egui::Ui, liste: &[Snle], types: &Types, actions: &mut Vec<Action>) {
    let mut nouvelle = liste.to_vec();
    let mut retirer = None;
    egui::Grid::new("snle").num_columns(4).show(ui, |ui| {
        for (k, x) in nouvelle.iter_mut().enumerate() {
            if ui.small_button("✕").on_hover_text("Retirer").clicked() {
                retirer = Some(k);
            }
            ui.add(egui::TextEdit::singleline(&mut x.nom).char_limit(64).desired_width(120.0));
            ui.add(egui::DragValue::new(&mut x.nombre).range(0..=64)).on_hover_text("Missiles à bord");
            let nom = types.missiles.iter().find(|(m, _)| *m == x.missile).map_or(x.missile.as_str(), |(_, n)| n);
            egui::ComboBox::from_id_salt(("missile", k)).selected_text(nom.to_owned()).show_ui(ui, |ui| {
                for (m, nom) in &types.missiles {
                    ui.selectable_value(&mut x.missile, m.clone(), nom);
                }
            });
            ui.end_row();
        }
    });
    if let Some(k) = retirer {
        nouvelle.remove(k);
    }
    // Un SNLE sans nom, le serveur le refuse : le nom vidé garde sa dernière lettre.
    let sans_nom = nouvelle.iter().any(|x| x.nom.is_empty());
    if let Some((missile, _)) = types.missiles.first().filter(|_| nouvelle.len() < MAX_SNLE)
        && ui.button("Ajouter un SNLE").clicked()
    {
        let libre = NOMS_SNLE.into_iter().find(|n| nouvelle.iter().all(|x| x.nom != *n)).unwrap_or("SNLE");
        nouvelle.push(Snle { nom: libre.to_owned(), missile: missile.clone(), nombre: MISSILES_SNLE });
    }
    if nouvelle != liste && !sans_nom {
        actions.push(Action::Snle(nouvelle));
    }
}

/// Rayon et stocks d'un dépôt sans modèle ; rend vrai s'il a changé.
fn depot(ui: &mut egui::Ui, types: &Types, rayon: &mut f64, stock: &mut Stocks) -> bool {
    let mut change = false;
    ui.label("Sans modèle : un point, un rayon, des stocks.");
    ui.horizontal(|ui| {
        ui.label("Rayon (m)");
        change |= ui.add(egui::DragValue::new(rayon).range(0.0..=5000.0).speed(1.0)).changed();
    });
    ui.label("Stocks");
    change | stocks(ui, types, "stocks", stock)
}

/// Quantités par ressource, à retirer, changer ou ajouter ; `cle` les distingue des autres du même panneau. Rend vrai
/// si elles ont changé.
fn stocks(ui: &mut egui::Ui, types: &Types, cle: &str, stocks: &mut Stocks) -> bool {
    let mut change = false;
    let mut retirer = None;
    egui::Grid::new(cle).num_columns(3).show(ui, |ui| {
        for (k, (r, q)) in stocks.iter_mut().enumerate() {
            if ui.small_button("✕").on_hover_text("Retirer").clicked() {
                retirer = Some(k);
            }
            ui.label(types.nom_ressource(r)).on_hover_text(r.as_str());
            change |= ui.add(egui::DragValue::new(q).range(0.0..=1.0e9).speed(1.0)).changed();
            ui.end_row();
        }
    });
    if let Some(k) = retirer {
        stocks.remove(k);
        change = true;
    }
    let libres: Vec<&(String, String)> =
        types.ressources.iter().filter(|(r, _)| !stocks.iter().any(|(s, _)| s == r)).collect();
    egui::ComboBox::from_id_salt((cle, "ajouter")).selected_text("Ajouter une ressource…").show_ui(ui, |ui| {
        for (rid, nom) in libres {
            if ui.selectable_label(false, nom).on_hover_text(rid.as_str()).clicked() {
                stocks.push((rid.clone(), 1.0));
                change = true;
            }
        }
    });
    change
}

/// Le navire à bord duquel est l'objet `o` : `libre` (à terre, à flot) ou un navire nommé
/// qui peut le porter (pour une embarcation : un navire à radier, avant elle ; pour un
/// aéronef : un pont d'envol qui l'accueille). Rend vrai s'il a changé.
fn choisir_porteur(
    ui: &mut egui::Ui,
    doc: &Document,
    o: &Objet,
    types: &Types,
    a_bord: &mut Option<String>,
    libre: &str,
) -> bool {
    let porte = |n: &Objet, navire: &str| match &o.detail {
        Detail::Navire { .. } => n.id.rang < o.id.rang && types.navires.get(navire).is_some_and(TypeNavire::radier),
        Detail::Aeronef { genre, .. } => types.apponte(genre, navire),
        _ => true,
    };
    let porteurs: Vec<(&str, String)> = doc
        .objets()
        .iter()
        .filter(|n| n.id != o.id)
        .filter_map(|n| match &n.detail {
            Detail::Navire { genre, nom: Some(nom), .. } if porte(n, genre) => Some((nom.as_str(), types.nom(n))),
            _ => None,
        })
        .collect();
    let mut change = false;
    egui::ComboBox::from_label("À bord de")
        .selected_text(a_bord.as_deref().map_or(libre.to_owned(), |n| {
            porteurs.iter().find(|(x, _)| *x == n).map_or(format!("« {n} » (introuvable)"), |(_, t)| t.clone())
        }))
        .show_ui(ui, |ui| {
            change |= ui.selectable_value(a_bord, None, libre).changed();
            for (nom, texte) in &porteurs {
                change |= ui.selectable_value(a_bord, Some((*nom).to_owned()), texte).changed();
            }
        });
    change
}
