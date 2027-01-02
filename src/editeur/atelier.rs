//! L'atelier des monuments (B-02, E-01) : ceux du mod où est le scénario, et celui qu'on règle. On choisit un bâtiment, un
//! modèle de la publication du serveur, puis on l'ajuste à vue : le monde montre ce que la partie montrera.
//!
//! Chaque monument a son fichier, écrit avec le scénario (Ctrl+S) ; annuler et rétablir ne le concernent pas.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use beta1_common::affichage::monuments::Monument;
use bevy::prelude::*;
use bevy_egui::egui;

use super::action::Action;
use super::batiments::Touche;
use super::fichiers::ecrire_du_mod;
use super::monuments::{
    basculer, centimetres, chemin, dixiemes, du_mod, lieu, montres, neuf, promouvoir, refus, texte,
};
use super::proprietes::ALERTE;
use crate::state::StateRes;
use crate::terrain::{MontrerMonuments, Terrain};

/// Modèles proposés à la fois.
const PROPOSES: usize = 12;

/// Le monument qu'on règle.
struct EnMain {
    monument: Monument,
    /// Tel qu'il est sur le disque, ou chez le serveur ; `None` : il est neuf.
    avant: Option<Monument>,
}

/// Les monuments du mod, et celui qu'on règle.
#[derive(Resource, Default)]
pub struct Atelier {
    /// Ceux du mod, par identifiant, tels qu'ils sont sur le disque.
    du_mod: BTreeMap<String, Monument>,
    /// Fichiers qu'on n'a pas su lire, et pourquoi.
    illisibles: Vec<String>,
    en_main: Option<EnMain>,
    /// Ce qu'on cherche parmi les modèles.
    filtre: String,
}

/// Ce que le serveur et le monde apprennent à l'atelier.
pub(super) struct Sources<'a> {
    /// Monuments du contenu du serveur.
    pub(super) serveur: &'a [Monument],
    /// Modèles de sa publication.
    pub(super) modeles: &'a [String],
    pub(super) terrain: &'a Terrain,
}

impl Atelier {
    /// L'atelier du mod où est le scénario.
    pub fn ouvrir(scenario: &Path) -> Atelier {
        let (du_mod, illisibles) = du_mod(scenario);
        Atelier { du_mod, illisibles, ..Atelier::default() }
    }

    /// Le monument qu'on règle.
    pub(super) fn regle(&self) -> Option<&Monument> {
        self.en_main.as_ref().map(|e| &e.monument)
    }

    /// Le monument qu'on règle n'est pas enregistré.
    pub(super) fn modifie(&self) -> bool {
        self.en_main.as_ref().is_some_and(|e| e.avant.as_ref() != Some(&e.monument))
    }

    /// Règle le monument qui habille le bâtiment `b` ; s'il n'y en a pas, un nouveau.
    pub(super) fn habiller(&mut self, b: &Touche, s: &Sources) {
        let connu = montres(s.serveur, &self.du_mod, None).into_iter().find(|m| m.batiments.contains(&b.batiment));
        let sol = super::document::pos_de(b.lieu).and_then(|p| s.terrain.altitude_d_avant(p));
        let monument = connu.clone().unwrap_or_else(|| neuf(b, sol.unwrap_or(0.0)));
        self.en_main = Some(EnMain { monument, avant: connu });
    }

    /// Pourquoi le monument qu'on règle ne s'enregistre pas.
    fn refus(&self, serveur: &[Monument]) -> Option<String> {
        let e = self.en_main.as_ref()?;
        let autres = montres(serveur, &self.du_mod, None);
        let pris = e.avant.is_none() && autres.iter().any(|m| m.id == e.monument.id);
        let pris = pris.then(|| format!("« {} » existe déjà : le rouvrir pour le changer", e.monument.id));
        pris.or_else(|| refus(&e.monument, &autres))
    }

    /// Enregistre le monument qu'on règle, s'il a changé : ce qu'il faut en dire, et si c'est une erreur.
    pub(super) fn enregistrer(&mut self, scenario: &Path, serveur: &[Monument]) -> Option<(String, bool)> {
        if !self.modifie() {
            return None;
        }
        if let Some(r) = self.refus(serveur) {
            return Some((format!("Monument non enregistré : {r}"), true));
        }
        let e = self.en_main.as_mut()?;
        let chemin = chemin(scenario, &e.monument.id);
        let ancien = match std::fs::read_to_string(&chemin) {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
            lu => lu.map_err(|e| format!("Lecture impossible : {e}")),
        };
        let ecrit = ancien.and_then(|a| texte(&e.monument, &a)).and_then(|t| ecrire_du_mod(&chemin, &t));
        Some(match ecrit {
            Ok(()) => {
                self.du_mod.insert(e.monument.id.clone(), e.monument.clone());
                e.avant = Some(e.monument.clone());
                (format!("Monument enregistré : {}", chemin.display()), false)
            }
            Err(e) => (e, true),
        })
    }
}

/// Montre dans le monde les monuments du mod et celui qu'on règle, avec ceux du serveur.
pub(super) fn montrer_monuments(
    atelier: Res<Atelier>,
    state: Res<StateRes>,
    mut montrer: MessageWriter<MontrerMonuments>,
    mut vus: Local<Option<Vec<Monument>>>,
) {
    let Some(a) = &state.0.affichage else { return };
    let voulus = montres(a.monuments(), &atelier.du_mod, atelier.regle());
    if vus.as_ref() != Some(&voulus) {
        montrer.write(MontrerMonuments(voulus.clone()));
        *vus = Some(voulus);
    }
}

/// Monuments du mod : un clic en rouvre un.
pub(super) fn liste(ui: &mut egui::Ui, a: &mut Atelier, actions: &mut Vec<Action>) {
    let titre = format!("Monuments du mod ({})", a.du_mod.len());
    egui::CollapsingHeader::new(titre).id_salt("monuments").show(ui, |ui| {
        for e in &a.illisibles {
            ui.colored_label(ALERTE, format!("⚠ {e}"));
        }
        let (modifie, ouvert) = (a.modifie(), a.regle().map(|m| m.id.clone()));
        let mut rouvrir = None;
        for (id, m) in &a.du_mod {
            let bouton = egui::Button::selectable(ouvert.as_ref() == Some(id), id);
            let clic = ui.add_enabled(!modifie, bouton).on_disabled_hover_text("Enregistrer d'abord celui qu'on règle");
            if clic.clicked() {
                actions.push(Action::Centrer(lieu(m)));
                actions.push(Action::Outil(super::action::Outil::Choisir));
                rouvrir = Some(m.clone());
            }
        }
        if let Some(m) = rouvrir {
            a.en_main = Some(EnMain { avant: Some(m.clone()), monument: m });
        }
        ui.weak("Pour en poser un : cliquer sur le bâtiment qu'il remplace, sans outil.");
    });
}

/// Le monument qu'on règle ; `choisi` : le bâtiment du monde qu'on a désigné d'un clic.
pub(super) fn reglages(
    ui: &mut egui::Ui,
    a: &mut Atelier,
    choisi: Option<&Touche>,
    s: &Sources,
    actions: &mut Vec<Action>,
) {
    let (modifie, refus) = (a.modifie(), a.refus(s.serveur));
    let Some(e) = &mut a.en_main else { return };
    let m = &mut e.monument;
    ui.horizontal(|ui| {
        ui.heading("Monument");
        if e.avant.is_some() {
            ui.strong(&m.id);
        } else {
            ui.add(egui::TextEdit::singleline(&mut m.id).hint_text("chateau-de-chambord").desired_width(170.0));
        }
    });
    if let Some(r) = refus {
        ui.colored_label(ALERTE, format!("⚠ {r}"));
    }
    egui::ScrollArea::vertical().id_salt("monument").max_height(ui.available_height() - 40.0).show(ui, |ui| {
        modele(ui, &mut m.modele, &mut a.filtre, s.modeles);
        place(ui, m, s.terrain);
        habilles(ui, m, choisi);
    });
    ui.horizontal(|ui| {
        let bouton = egui::Button::new("Enregistrer");
        if ui.add_enabled(modifie, bouton).on_hover_text("Ctrl+S, avec le scénario").clicked() {
            actions.push(Action::Enregistrer(false));
        }
        let fermer = if modifie { "Abandonner les changements" } else { "Fermer" };
        if ui.button(fermer).clicked() {
            a.en_main = None;
        }
    });
}

/// Le modèle, cherché parmi ceux de la publication du serveur.
fn modele(ui: &mut egui::Ui, modele: &mut String, filtre: &mut String, connus: &[String]) {
    ui.horizontal(|ui| {
        ui.label("Modèle");
        if modele.is_empty() {
            ui.weak("à choisir");
        } else {
            ui.strong(modele.as_str());
        }
    });
    if !modele.is_empty() && !connus.contains(modele) {
        ui.colored_label(ALERTE, "⚠ absent des assets du serveur : rien à montrer ici");
    }
    let aide = "Ceux que publie le serveur du contenu : ceux d'un mod y sont une fois ses assets publiés";
    ui.add(egui::TextEdit::singleline(filtre).hint_text("chercher un modèle").desired_width(200.0)).on_hover_text(aide);
    let cherche = filtre.trim().to_lowercase();
    if cherche.is_empty() {
        return;
    }
    let mut trouves = connus.iter().filter(|c| c.contains(&cherche));
    let mut choix = None;
    for c in trouves.by_ref().take(PROPOSES) {
        if ui.selectable_label(modele == c, c).clicked() {
            choix = Some(c);
        }
    }
    let reste = trouves.count();
    if reste > 0 {
        ui.weak(format!("et {reste} de plus"));
    }
    if let Some(c) = choix {
        c.clone_into(modele);
        filtre.clear();
    }
}

/// Où il est posé, et comment il est tourné.
fn place(ui: &mut egui::Ui, m: &mut Monument, terrain: &Terrain) {
    let sol = super::document::pos_de(lieu(m)).and_then(|p| terrain.altitude_d_avant(p));
    egui::Grid::new("place-monument").num_columns(2).show(ui, |ui| {
        for (nom, x) in ["x (m, vers l'est)", "y (m, vers le nord)", "Altitude (m)"].into_iter().zip(&mut m.position) {
            ui.label(nom);
            let mut v = f64::from(*x) / 100.0;
            if ui.add(egui::DragValue::new(&mut v).speed(0.1).fixed_decimals(2)).changed() {
                *x = centimetres(v);
            }
            ui.end_row();
        }
        ui.label("Cap de son devant (°, 0 = nord)");
        let mut cap = f64::from(m.cap) / 10.0;
        if ui.add(egui::DragValue::new(&mut cap).speed(0.5).fixed_decimals(1)).changed() {
            m.cap = dixiemes(cap);
        }
        ui.end_row();
    });
    if let Some(sol) = sol
        && ui.button("Le poser au sol").on_hover_text(format!("{sol:.2} m sous son origine")).clicked()
    {
        m.position[2] = centimetres(sol.into());
    }
    ui.checkbox(&mut m.loin, "Visible jusqu'à l'horizon").on_hover_text("Sinon, aussi loin que les autres bâtiments");
}

/// Les bâtiments qu'il habille : on ne les dessine plus.
fn habilles(ui: &mut egui::Ui, m: &mut Monument, choisi: Option<&Touche>) {
    ui.separator();
    ui.label("Bâtiments remplacés (il tombe avec le premier)");
    let (mut oter, mut premier) = (None, None);
    for (k, b) in m.batiments.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.small_button("✕").on_hover_text("Le dessiner de nouveau").clicked() {
                oter = Some(*b);
            }
            if ui.add_enabled(k > 0, egui::Button::new("↑").small()).on_hover_text("En faire le premier").clicked() {
                premier = Some(*b);
            }
            ui.label(b.to_string());
        });
    }
    if let Some(b) = premier {
        promouvoir(m, b);
    }
    let ajoute = choisi.map(|t| t.batiment).filter(|b| !m.batiments.contains(b)).filter(|b| {
        let texte = format!("Remplacer aussi le bâtiment choisi ({b})");
        ui.button(texte).clicked()
    });
    if let Some(b) = oter.or(ajoute) {
        basculer(m, b);
    }
    if choisi.is_none() {
        ui.weak("Pour en remplacer un autre : cliquer dessus.");
    }
}

#[cfg(test)]
mod tests {
    use super::super::monuments::tests::touche;
    use super::*;

    /// Posé, réglé, enregistré dans le mod, puis relu avec lui.
    #[test]
    fn du_batiment_au_fichier() {
        let d = std::env::temp_dir().join(format!("lbdf-atelier-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("scenarios")).unwrap();
        std::fs::write(d.join("mod.toml"), "id = \"essai\"\n").unwrap();
        let scenario = d.join("scenarios/officiel.toml");
        let terrain = Terrain::default();
        let s = Sources { serveur: &[], modeles: &[], terrain: &terrain };

        let mut a = Atelier::ouvrir(&scenario);
        assert!(!a.modifie() && a.enregistrer(&scenario, &[]).is_none());
        a.habiller(&touche(7), &s);
        assert!(a.modifie());
        assert!(a.enregistrer(&scenario, &[]).is_some_and(|(_, erreur)| erreur), "ni nom ni modèle");
        let m = &mut a.en_main.as_mut().unwrap().monument;
        (m.id, m.modele) = ("chateau".into(), "essai:chateau".into());
        let attendu = m.clone();
        assert!(a.enregistrer(&scenario, &[]).is_some_and(|(_, erreur)| !erreur));
        assert!(!a.modifie() && d.join("monuments/chateau.toml").is_file());

        // Rouvert par son bâtiment ; un autre ne peut pas prendre son nom, ni son bâtiment.
        let mut a = Atelier::ouvrir(&scenario);
        a.habiller(&touche(7), &s);
        assert_eq!((a.regle(), a.modifie()), (Some(&attendu), false));
        a.habiller(&touche(8), &s);
        let m = &mut a.en_main.as_mut().unwrap().monument;
        (m.id, m.modele) = ("chateau".into(), "essai:tour".into());
        assert!(a.refus(&[]).unwrap().contains("existe déjà"));
        let m = &mut a.en_main.as_mut().unwrap().monument;
        m.id = "tour".into();
        assert_eq!(a.refus(&[]), None);
        basculer(&mut a.en_main.as_mut().unwrap().monument, 7);
        assert!(a.refus(&[]).unwrap().contains("déjà habillé"));
        std::fs::write(d.join("monuments/faux.toml"), "[monument]\n").unwrap();
        let a = Atelier::ouvrir(&scenario);
        assert_eq!((a.du_mod.len(), a.illisibles.len()), (1, 1));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
