//! L'éditeur dans Bevy : le client en mode éditeur (monde, caméra, connexion au serveur),
//! plus l'interface (egui), la pose, le choix, le déplacement et l'enregistrement des
//! objets du scénario.
//!
//! Souris : clic sur un objet pour le choisir, glisser un objet pour le déplacer, glisser
//! ailleurs pour déplacer la carte (comme au jeu) ; un type choisi dans la palette se pose
//! d'un clic, autant de fois qu'on veut, jusqu'à Échap ou au clic droit. R tourne l'objet
//! choisi ou celui qu'on pose ; une construction s'accroche à ses voisines comme au jeu
//! (Alt : sans accroche), et devient vermillon quand le serveur la refuserait (G-06).
//! Un navire se pose sur l'eau ; ce qui est à son bord (groupes, embarcations) ne se
//! dessine pas à part : on l'embarque, le choisit et le débarque dans les propriétés.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use bevy::prelude::*;
use bevy::time::common_conditions::on_timer;
use bevy_egui::{EguiContexts, EguiGlobalSettings, EguiPlugin, EguiPrimaryContextPass, PrimaryEguiContext, egui};

use crate::app::{DonneesRes, EtapeImage, GlobeRes, Sous, StateRes, VueRes, jeu_ouvert, sol, sous};
use crate::charte;
use crate::ciel_rendu::{HeureImposee, ImposerHeure};
use crate::constructions::{
    Accroche, Placement, PoseConstruction, PosesConstructions, Teinte, Vue as VueConstruction, pistes, placer, ponts,
    terrain_refuse,
};
use crate::interface::{InterfaceExterne, Occuper};
use crate::state::ConnectionStatus;
use crate::terrain::Terrain;
use crate::vehicules::{PosesVehicules, VehiculesRes};
use beta1_common::catalogue::{Catalogue, Categorie, cap_scenario, degres_scenario, identifiant_valide};
use beta1_common::emprise::Emprise;
use beta1_common::formation::NORD;
use beta1_common::geo::{Pos, ZONES};
use beta1_common::heure::heure_du_jour;
use beta1_common::protocol::Echelon;

use super::action::{Action, Outil};
use super::apercu::{Montres, montrer};
use super::atelier::{self, Atelier, Sources, montrer_monuments};
use super::batiments::{self, Batiment, Touche};
use super::dessin::{Dessin, numero, rectangle};
use super::document::{Cale, Detail, Document, Emport, Genre, Id, Lieu, Objet, lieu_de, pos_de};
use super::ensemble::{Copie, centre, coller, copier, tourner_autour};
use super::fichiers::{ecrire, ecrire_du_mod};
use super::flotte::{appontages, refus_flotte};
use super::historique::Historique;
use super::jugement::{avions_sans_emplacement, refus, vues_constructions};
use super::monuments;
use super::placement::{morceaux, plus_proche, prises};
use super::plan;
use super::proprietes::{designe, proprietes, snle, titre_echelon};
use super::types::{TypeConstruction, Types, connaitre_types};
use crate::constructions::chaine;

/// Rayon de clic sur un objet (pixels).
const PIXELS_CLIC: f32 = 12.0;
/// Rayon de clic au moins (m).
const RAYON_CLIC_MIN: f32 = 3.0;
/// Un appui qui bouge de plus (pixels) est un glisser, pas un clic.
const GLISSER: f32 = 5.0;
/// Décalage d'un objet dupliqué (m, vers l'est).
const DECALAGE_DOUBLE: f32 = 15.0;
/// Rayon d'un dépôt nouvellement posé (m).
const RAYON_DEPOT: f64 = 100.0;
/// Échelle (m par pixel) sous laquelle les noms des objets s'écrivent à côté d'eux.
const ECHELLE_NOMS: f32 = 3.0;
/// Pas de R : un seizième de tour (1/256 de tour), comme au jeu.
const PAS_ROTATION: u8 = 16;
/// Pas de R pour un élément accroché sur le côté d'une voisine : un quart de tour.
const QUART: u8 = 64;
/// Entre deux passages de l'aperçu des bâtiments : il les montre au second sans changement.
const APERCU: Duration = Duration::from_millis(250);
/// Voisines examinées pour l'accroche, à moins de cette distance du curseur (m).
const RAYON_VOISINS: f32 = 40.0;

/// L'éditeur, avec le document du fichier ouvert ([`Edition::ouvrir`]).
pub struct EditeurPlugin;

impl Plugin for EditeurPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(EguiPlugin::default())
            // egui sur la caméra des traits (la dernière dessinée) : par-dessus le monde et les traits.
            .insert_resource(EguiGlobalSettings { auto_create_primary_context: false, ..default() })
            .init_resource::<Types>()
            .init_resource::<Jugement>()
            .init_resource::<Montres>()
            .init_resource::<Atelier>()
            .add_systems(Update, (attacher_egui, connaitre_types, montrer.run_if(on_timer(APERCU)), montrer_monuments))
            .add_systems(
                Update,
                (souris.run_if(jeu_ouvert), juger, dessiner)
                    .chain()
                    .after(EtapeImage::Dessin)
                    .before(EtapeImage::Modeles),
            )
            .add_systems(EguiPrimaryContextPass, (accessibilite, interface).chain());
    }
}

/// Accessibilité dans l'éditeur (C-08), dont l'interface est en egui : échelle (zoom d'egui),
/// contraste élevé (textes blancs, fonds noirs, filets clairs), OpenDyslexic une fois la
/// police chargée. Refait quand les réglages ou la police changent.
fn accessibilite(
    mut contexts: EguiContexts,
    acces: Res<crate::accessibilite::Accessibilite>,
    polices: Option<Res<crate::app::Polices>>,
    fonts: Res<Assets<Font>>,
    mut fait: Local<Option<(crate::accessibilite::Accessibilite, bool, u32)>>,
    mut origine: Local<Option<egui::Visuals>>,
) -> Result {
    let dyslexie = polices.as_ref().and_then(|p| fonts.get(&p.dyslexie)).filter(|_| acces.dyslexie);
    // L'échelle appliquée : la voulue, bornée par la taille de la fenêtre (`interface::acces`).
    let zoom = crate::accessibilite::echelle_ui();
    let etat = (*acces, dyslexie.is_some(), (zoom * 100.0).round() as u32);
    if *fait == Some(etat) {
        return Ok(());
    }
    let ctx = contexts.ctx_mut()?;
    *fait = Some(etat);
    ctx.set_zoom_factor(zoom);
    let mut polices_egui = egui::FontDefinitions::default();
    if let Some(f) = dyslexie {
        let octets: &[u8] = f.data.as_ref();
        polices_egui
            .font_data
            .insert("opendyslexic".into(), std::sync::Arc::new(egui::FontData::from_owned(octets.to_vec())));
        for famille in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            polices_egui.families.entry(famille).or_default().insert(0, "opendyslexic".into());
        }
    }
    ctx.set_fonts(polices_egui);
    // Les couleurs d'egui d'avant, que le contraste élevé modifie et qu'on retrouve sans lui.
    let mut v = origine.get_or_insert_with(|| ctx.global_style().visuals.clone()).clone();
    if acces.contraste {
        let clair = egui::Stroke::new(1.0, egui::Color32::from_gray(210));
        v.override_text_color = Some(egui::Color32::WHITE);
        v.window_fill = egui::Color32::BLACK;
        v.panel_fill = egui::Color32::BLACK;
        v.extreme_bg_color = egui::Color32::BLACK;
        v.window_stroke = clair;
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active]
        {
            w.bg_stroke = clair;
        }
    }
    ctx.set_visuals(v);
    Ok(())
}

/// Objets qu'on glisse : celui qu'on a attrapé, le décalage (m) du curseur à lui (pour
/// qu'il ne saute pas) et les lieux de départ de la sélection, qui le suit.
struct Glisse {
    id: Id,
    decalage: [f32; 2],
    depart: Vec<(Id, Lieu)>,
}

/// Pose à la chaîne (glisser en posant une construction) : le premier élément, accroché
/// comme au clic, puis ceux qui s'alignent derrière lui jusqu'au curseur, chacun avec le
/// refus que le serveur lui opposerait.
struct Chaine {
    premier: Placement,
    centres: Vec<Pos>,
    elements: Vec<Placement>,
}

/// Le fichier ouvert et l'état de l'édition.
#[derive(Resource)]
pub struct Edition {
    chemin: PathBuf,
    doc: Document,
    /// Texte du fichier sur le disque, à la lecture ou au dernier enregistrement.
    disque: String,
    historique: Historique,
    /// Objets choisis, dans l'ordre du choix.
    selection: Vec<Id>,
    survol: Option<Id>,
    /// Bâtiment du monde sous le curseur, puis celui qu'on a choisi d'un clic : ni l'un ni l'autre n'est un objet.
    vise: Option<Touche>,
    batiment: Option<Touche>,
    outil: Outil,
    /// Point du sol sous le curseur.
    curseur: Option<Pos>,
    /// Le curseur est sur un panneau d'egui.
    sur_egui: bool,
    glisse: Option<Glisse>,
    /// Appui du bouton gauche : position à l'écran, et s'il a bougé depuis.
    appui: Option<(Vec2, bool)>,
    /// Message en bas de l'écran : texte, erreur.
    message: Option<(String, bool)>,
    /// Le fichier a changé sur le disque depuis sa lecture : son texte.
    conflit: Option<String>,
    /// Filtre de la palette.
    filtre: String,
    /// Cap de l'objet qu'on pose (1/256 de tour depuis l'est) ; R le tourne.
    cap_pose: u8,
    /// Construction qu'on pose, accrochée sous le curseur.
    placement: Option<Placement>,
    /// Objets copiés (Ctrl+C, Ctrl+X), à coller sous le curseur (Ctrl+V).
    presse_papiers: Vec<Copie>,
    /// Rectangle de sélection (Maj + glisser) : ses coins à l'écran.
    boite: Option<[Vec2; 2]>,
    /// Pose à la chaîne en cours.
    chaine: Option<Chaine>,
    /// Retour au menu demandé avec des modifications non enregistrées : à confirmer.
    quitter: bool,
}

impl Edition {
    /// Ouvre le fichier lu.
    pub fn ouvrir(chemin: PathBuf, texte: String, doc: Document) -> Edition {
        Edition {
            chemin,
            doc,
            disque: texte,
            historique: Historique::default(),
            selection: Vec::new(),
            survol: None,
            vise: None,
            batiment: None,
            outil: Outil::Choisir,
            curseur: None,
            sur_egui: false,
            glisse: None,
            appui: None,
            message: None,
            conflit: None,
            filtre: String::new(),
            cap_pose: NORD,
            placement: None,
            presse_papiers: Vec::new(),
            boite: None,
            chaine: None,
            quitter: false,
        }
    }

    pub(super) fn document(&self) -> &Document {
        &self.doc
    }

    fn choisi(&self, id: Id) -> bool {
        self.selection.contains(&id)
    }

    /// L'objet choisi, s'il est seul.
    fn seul(&self) -> Option<Id> {
        match self.selection[..] {
            [id] => Some(id),
            _ => None,
        }
    }

    /// Objets choisis, dans l'ordre du document.
    fn objets_choisis(&self) -> Vec<&Objet> {
        self.doc.objets().iter().filter(|o| self.selection.contains(&o.id)).collect()
    }

    /// Pose des objets en un pas d'historique (collage, duplication, chaîne), puis les
    /// choisit ; rend leur nombre.
    fn poser_objets(&mut self, t: f64, objets: &[(Lieu, f64, Detail)]) -> usize {
        let ids = self.appliquer(None, t, |doc| {
            let mut ids = Vec::with_capacity(objets.len());
            for (lieu, cap, d) in objets {
                let id = doc.ajouter(*lieu, d)?;
                if id.genre.a_un_cap() && *cap != 0.0 {
                    doc.tourner(id, *cap)?;
                }
                ids.push(id);
            }
            Ok(ids)
        });
        match ids {
            Some(ids) if !ids.is_empty() => {
                let n = ids.len();
                self.selection = ids;
                n
            }
            _ => 0,
        }
    }

    /// Supprime les objets choisis, en un pas d'historique.
    fn supprimer_choisis(&mut self, t: f64) {
        // Du dernier rang au premier dans chaque genre : les rangs qui restent à supprimer ne bougent pas.
        let mut ids = self.selection.clone();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        if self.appliquer(None, t, |doc| ids.iter().try_for_each(|id| doc.supprimer(*id))).is_some() {
            self.selection.clear();
        }
    }

    /// R (1) ou Maj+R (-1) : tourne d'un seizième de tour, dans le sens direct (comme au jeu) ou en arrière, ce qu'on
    /// pose, sinon l'objet choisi, sinon la sélection d'un bloc autour de son centre.
    fn tourner(&mut self, t: f64, sens: i8) {
        let tourner = |cap: u8, pas: u8| if sens > 0 { cap.wrapping_add(pas) } else { cap.wrapping_sub(pas) };
        let objets: Vec<Objet> = self.objets_choisis().into_iter().cloned().collect();
        match (&self.outil, &objets[..]) {
            (Outil::Poser(_), _) => {
                // Accrochée sur le côté d'une voisine : un quart de tour depuis l'orientation montrée.
                self.cap_pose = match &self.placement {
                    Some(x) if matches!(x.accroche, Accroche::Cote(_)) => tourner(x.cap, QUART),
                    _ => tourner(self.cap_pose, PAS_ROTATION),
                };
            }
            (Outil::Choisir, [o]) if o.id.genre.a_un_cap() => {
                let cap = tourne(o, sens);
                self.appliquer(None, t, |doc| doc.tourner(o.id, cap));
            }
            (Outil::Choisir, [_, _, ..]) => {
                let lieux: Vec<Lieu> = objets.iter().map(|o| o.lieu).collect();
                let Some(c) = centre(&lieux) else { return };
                let degres = -f64::from(sens) * f64::from(PAS_ROTATION) * 360.0 / 256.0;
                self.appliquer(None, t, |doc| {
                    for o in objets.iter().filter(|o| o.lieu.zone == c.zone && o.id.genre.mobile()) {
                        doc.deplacer(o.id, tourner_autour(o.lieu, c, degres))?;
                        if o.id.genre.a_un_cap() {
                            doc.tourner(o.id, tourne(o, sens))?;
                        }
                    }
                    Ok(())
                });
            }
            _ => {}
        }
    }

    /// Remplace une formation par ce qu'elle place elle-même ([`morceaux`]), en un pas d'historique, et le choisit.
    fn decomposer(&mut self, t: f64, id: Id, c: Option<&Catalogue>, types: &Types) {
        let Some(objets) = c.zip(self.doc.objet(id)).and_then(|(c, o)| morceaux(c, types, o)) else { return };
        if let Some(ids) = self.appliquer(None, t, |doc| doc.decomposer(id, &objets)) {
            self.message = Some((format!("Formation remplacée par {} objets", ids.len()), false));
            self.selection = ids;
        }
    }

    /// Pose une copie des objets choisis à côté d'eux.
    fn dupliquer(&mut self, t: f64) {
        let choisis = self.objets_choisis();
        let copies = copier(&choisis);
        let lieux: Vec<Lieu> = choisis.iter().map(|o| o.lieu).collect();
        if let Some(c) = centre(&lieux) {
            let ailleurs = Lieu { x: c.x + f64::from(DECALAGE_DOUBLE), ..c };
            self.poser_objets(t, &coller(&copies, ailleurs));
        }
    }

    /// Met les objets choisis dans le presse-papiers et le dit (`fait` : copiés, coupés) ; rend faux s'il n'y en a pas.
    fn copier(&mut self, fait: &str) -> bool {
        let copies = copier(&self.objets_choisis());
        if copies.is_empty() {
            return false;
        }
        self.message = Some((format!("{} objet(s) {fait}", copies.len()), false));
        self.presse_papiers = copies;
        true
    }

    /// Pose le contenu du presse-papiers autour de `ici`.
    fn coller(&mut self, t: f64, ici: Option<Pos>) {
        if let (Some(ici), false) = (ici, self.presse_papiers.is_empty()) {
            let n = self.poser_objets(t, &coller(&self.presse_papiers, lieu_de(ici)));
            self.message = Some((format!("{n} objet(s) collé(s)"), false));
        }
    }

    /// Bouton gauche enfoncé hors des panneaux, le curseur en `p` : attrape l'objet survolé (Maj : commence un
    /// rectangle), ou commence une chaîne de constructions.
    fn appuyer(&mut self, curseur: Option<Vec2>, p: Option<Pos>, maj: bool) {
        self.appui = curseur.map(|c| (c, false));
        match (&self.outil, self.survol, p) {
            // Sur un objet : il est choisi (avec la sélection, s'il en est) ; un glisser emmène la sélection.
            (Outil::Choisir, Some(id), Some(p)) if !maj => {
                if !self.choisi(id) {
                    self.selection = vec![id];
                }
                let depart: Vec<(Id, Lieu)> = self.objets_choisis().iter().map(|o| (o.id, o.lieu)).collect();
                if let Some(q) = self.doc.objet(id).and_then(|o| pos_de(o.lieu)) {
                    self.glisse = Some(Glisse { id, decalage: p.vector_to(q), depart });
                }
            }
            // Maj + glisser ailleurs : un rectangle de sélection.
            (Outil::Choisir, None, _) if maj => self.boite = curseur.map(|c| [c, c]),
            // Une construction : le premier élément d'une chaîne, si l'on glisse.
            (Outil::Poser(Detail::Construction { .. }), _, Some(_)) => {
                self.chaine =
                    self.placement.clone().map(|premier| Chaine { premier, centres: Vec::new(), elements: Vec::new() });
            }
            _ => {}
        }
    }

    /// Glisse la sélection : elle suit le curseur, en un seul pas d'historique.
    fn glisser(&mut self, t: f64, p: Pos) {
        let Some(g) = &self.glisse else { return };
        let cible = lieu_de(p.offset(g.decalage));
        let cle = format!("glisser {:?}", g.id);
        let lieux: Vec<(Id, Lieu)> = match g.depart.iter().find(|(i, _)| *i == g.id) {
            // Seul, un objet peut changer de zone ; à plusieurs, ils restent dans la leur.
            Some(_) if g.depart.len() == 1 => vec![(g.id, cible)],
            Some((_, l)) if l.zone == cible.zone => {
                let (dx, dy) = (cible.x - l.x, cible.y - l.y);
                g.depart
                    .iter()
                    .filter(|(_, d)| d.zone == l.zone)
                    .map(|(i, d)| (*i, Lieu { x: d.x + dx, y: d.y + dy, ..*d }))
                    .collect()
            }
            _ => Vec::new(),
        };
        if !lieux.is_empty() {
            self.appliquer(Some(&cle), t, |d| d.deplacer_plusieurs(&lieux));
        }
    }

    /// Clic en `p`, sans glisser : pose l'objet de l'outil, sinon choisit celui qu'on survole.
    fn cliquer(&mut self, t: f64, p: Option<Pos>, maj: bool) {
        match (self.outil.clone(), p) {
            (Outil::Poser(d), Some(p)) => {
                // Une construction se pose là où elle s'accroche, à son niveau et à son cap.
                let (lieu, d, cap) = match (&d, &self.placement) {
                    (Detail::Construction { .. }, Some(Placement { refus: Some(r), .. })) => {
                        self.message = Some(((*r).to_owned(), true));
                        return;
                    }
                    (Detail::Construction { genre, .. }, Some(x)) => (
                        lieu_de(x.pos),
                        Detail::Construction { genre: genre.clone(), niveau: x.niveau },
                        degres_scenario(x.cap),
                    ),
                    _ => (lieu_de(p), d.clone(), degres_scenario(self.cap_pose)),
                };
                self.poser_objets(t, &[(lieu, cap, d)]);
            }
            // Maj + clic : l'objet entre dans la sélection ou en sort ; clic : lui seul ; ailleurs : plus rien.
            (Outil::Choisir, _) => match self.survol {
                Some(id) if maj => match self.selection.iter().position(|s| *s == id) {
                    Some(k) => {
                        self.selection.remove(k);
                    }
                    None => self.selection.push(id),
                },
                Some(id) => {
                    self.selection = vec![id];
                    self.batiment = None;
                }
                None if !maj => {
                    self.selection.clear();
                    self.batiment = self.vise.clone();
                }
                None => {}
            },
            _ => {}
        }
    }

    fn modifie(&self) -> bool {
        self.doc.texte() != self.disque
    }

    /// Applique une modification au document, notée dans l'historique (`cle` : voir
    /// [`Historique::noter`]) ; une erreur laisse le document tel quel.
    fn appliquer<T>(
        &mut self,
        cle: Option<&str>,
        t: f64,
        f: impl FnOnce(&mut Document) -> Result<T, String>,
    ) -> Option<T> {
        let mut d = self.doc.clone();
        match f(&mut d) {
            Ok(r) => {
                self.historique.noter(self.doc.texte(), cle, t);
                self.doc = d;
                Some(r)
            }
            Err(e) => {
                self.message = Some((e, true));
                None
            }
        }
    }

    /// Remplace le document par un texte (annuler, rétablir, recharger) ; garde la sélection
    /// si l'objet existe encore.
    fn remplacer(&mut self, texte: &str) {
        match Document::lire(texte) {
            Ok(d) => {
                self.doc = d;
                let doc = &self.doc;
                self.selection.retain(|id| doc.objet(*id).is_some());
                self.glisse = None;
                self.chaine = None;
            }
            Err(e) => self.message = Some((e, true)),
        }
    }

    fn annuler(&mut self) {
        if let Some(t) = self.historique.annuler(self.doc.texte()) {
            self.remplacer(&t);
        }
    }

    fn retablir(&mut self) {
        if let Some(t) = self.historique.retablir(self.doc.texte()) {
            self.remplacer(&t);
        }
    }

    /// Enregistre, sauf si le fichier a changé sur le disque depuis sa lecture (`forcer` : quand même).
    fn enregistrer(&mut self, forcer: bool, refusees: usize) {
        let sur_disque = std::fs::read_to_string(&self.chemin).unwrap_or_default();
        if !forcer && sur_disque != self.disque {
            self.conflit = Some(sur_disque);
            return;
        }
        let texte = self.doc.texte();
        match ecrire(&self.chemin, &texte) {
            Ok(()) => {
                self.disque = texte;
                self.conflit = None;
                self.message = Some(match refusees {
                    0 => (format!("Enregistré : {}", self.chemin.display()), false),
                    n => (format!("Enregistré, mais le serveur refusera {n} objet(s) en vermillon"), true),
                });
            }
            Err(e) => self.message = Some((format!("Écriture impossible : {e}"), true)),
        }
    }

    /// Ajoute à ce que dit le bas de l'écran.
    fn dire_aussi(&mut self, texte: String, erreur: bool) {
        self.message = Some(match self.message.take() {
            Some((avant, deja)) => (format!("{avant} · {texte}"), deja || erreur),
            None => (texte, erreur),
        });
    }

    /// Écrit les constructions choisies en plan de pose `id` du mod ([`plan`]).
    fn enregistrer_plan(&mut self, id: &str) {
        let chemin = plan::chemin(&self.chemin, id);
        let ecrit = plan::texte(&self.objets_choisis()).and_then(|(t, n)| {
            ecrire_du_mod(&chemin, &t)?;
            Ok(n)
        });
        self.message = Some(match ecrit {
            Ok(n) => {
                let nom = format!("son nom s'écrit dans locales/fr du mod : plan-{id} = …");
                (format!("Plan de {n} constructions enregistré : {} ; {nom}", chemin.display()), false)
            }
            Err(e) => (e, true),
        });
    }

    /// Relit le fichier sur le disque ; les modifications non enregistrées vont dans l'historique.
    fn recharger(&mut self) {
        match std::fs::read_to_string(&self.chemin) {
            Ok(t) => match Document::lire(&t) {
                Ok(_) => {
                    let avant = self.doc.texte();
                    self.historique.noter(avant, None, 0.0);
                    self.remplacer(&t);
                    self.disque = t;
                    self.conflit = None;
                    self.message = Some(("Fichier relu".to_owned(), false));
                }
                Err(e) => self.message = Some((format!("Fichier illisible : {e}"), true)),
            },
            Err(e) => self.message = Some((format!("Lecture impossible : {e}"), true)),
        }
    }
}

/// Cap de l'objet `o` après un pas de R (1) ou Maj+R (-1). Un bâtiment garde ses degrés : il s'aligne sur une rue, pas
/// sur les 256 caps du jeu.
fn tourne(o: &Objet, sens: i8) -> f64 {
    if o.id.genre == Genre::Batiment {
        return o.cap - f64::from(sens) * f64::from(PAS_ROTATION) * 360.0 / 256.0;
    }
    let (cap, pas) = (cap_scenario(o.cap), PAS_ROTATION);
    degres_scenario(if sens > 0 { cap.wrapping_add(pas) } else { cap.wrapping_sub(pas) })
}

/// Constructions du document et celles que le serveur refuserait, jugées une fois par image
/// ([`juger`]) pour le dessin et les panneaux.
#[derive(Resource, Default)]
struct Jugement {
    vues: Vec<(Id, VueConstruction)>,
    refusees: BTreeMap<Id, &'static str>,
}

fn juger(ed: Res<Edition>, types: Res<Types>, state: Res<StateRes>, terrain: Res<Terrain>, mut j: ResMut<Jugement>) {
    let vues = vues_constructions(&ed.doc, &types);
    j.refusees = state
        .0
        .catalogue
        .as_ref()
        .map(|c| {
            let constructible = |t, k| terrain.constructible(t, k);
            let mut r = refus(c, &vues, |t, k| terrain.dessous(t, k), |p| terrain.pistes_autour(p));
            let avions = avions_sans_emplacement(c, &ed.doc, &vues, &r);
            r.extend(avions);
            r.extend(refus_flotte(&ed.doc, &types, constructible));
            r.extend(batiments::refus(&ed.doc));
            r
        })
        .unwrap_or_default();
    j.vues = vues;
}

/// egui sur la caméra des traits (ordre 1), une fois qu'elle existe.
fn attacher_egui(
    mut commands: Commands,
    cameras: Query<(Entity, &Camera), Without<PrimaryEguiContext>>,
    mut fait: Local<bool>,
) {
    if *fait {
        return;
    }
    if let Some((e, _)) = cameras.iter().find(|(_, c)| c.order == 1) {
        commands.entity(e).insert(PrimaryEguiContext);
        *fait = true;
    }
}

/// Construction du type `genre` en main au-dessus de `p` : accrochée à ses voisines, sauf en pose `libre` (Alt), et
/// jugée comme le serveur la jugera.
fn construction_en_main(
    ed: &Edition,
    genre: &str,
    p: Pos,
    libre: bool,
    types: &Types,
    c: &Catalogue,
    terrain: &Terrain,
) -> Option<Placement> {
    let t = types.constructions.get(genre)?;
    let toutes: Vec<VueConstruction> = vues_constructions(&ed.doc, types).into_iter().map(|(_, v)| v).collect();
    let voisins: Vec<VueConstruction> = toutes.iter().filter(|v| v.pos.distance(p) < RAYON_VOISINS).copied().collect();
    let x = placer(c, t.indice, p, ed.cap_pose, libre, &voisins, &[], |q| terrain.altitude_d_avant(q))?;
    let mut x = ponts::juger(c, [x], ponts::modules(c, &voisins), |t, k| terrain.dessous(t, k)).pop()?;
    if x.refus.is_none() && terrain_refuse(c, &x, &voisins, |t, k| terrain.constructible(t, k)) {
        x.refus = Some("Sur l'eau, un bâtiment ou hors de la zone");
    }
    if x.refus.is_none()
        && let Some(t) = c.constructions().get(usize::from(x.genre))
        && let Some(e) = &t.emplacement
    {
        let autour = pistes::autour(terrain.pistes_autour(x.pos), &pistes::sommaires(c, &toutes), x.pos);
        x.refus = pistes::refus(autour, &Emprise::de(t, x.pos, x.cap), e);
    }
    Some(x)
}

/// Clic, glisser, pose : ce que fait la souris dans le monde.
#[allow(clippy::too_many_arguments)]
fn souris(
    mut ed: ResMut<Edition>,
    types: Res<Types>,
    (vue, globe, terrain, state): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>, Res<StateRes>),
    montres: Res<Montres>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    boutons: Res<ButtonInput<MouseButton>>,
    clavier: Res<ButtonInput<KeyCode>>,
    temps: Res<Time>,
) {
    let Some(v) = &vue.0 else { return };
    let curseur = fenetres.single().ok().and_then(Window::cursor_position);
    let p = match (curseur, ed.sur_egui, globe.actif()) {
        (Some(c), false, false) => match sous(c, v, &globe, &terrain, &cameras) {
            Some(Sous::Sol(p)) => Some(p),
            _ => None,
        },
        _ => None,
    };
    ed.curseur = p;
    let libre = clavier.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let placement = match (&ed.outil, p, &state.0.catalogue) {
        (Outil::Poser(Detail::Construction { genre, .. }), Some(p), Some(c)) => {
            construction_en_main(&ed, genre, p, libre, &types, c, &terrain)
        }
        _ => None,
    };
    if ed.placement != placement {
        ed.placement = placement;
    }
    let rayon = (PIXELS_CLIC * v.echelle).max(RAYON_CLIC_MIN);
    let mut vise = None;
    ed.survol = match (&ed.outil, &ed.glisse, p) {
        (Outil::Choisir, None, Some(p)) if ed.boite.is_none() => {
            let objet = plus_proche(prises(&ed.doc, state.0.catalogue.as_ref(), &types), p, rayon);
            // Sinon, un bâtiment du monde : celui qu'un objet a posé ou change, ou un autre, à désigner.
            let bati = terrain.batiment_vise(p).filter(|_| objet.is_none());
            let objet = objet.or_else(|| bati.and_then(|(t, b)| montres.objet(&ed.doc, t, b)));
            vise = bati.filter(|_| objet.is_none()).and_then(|(t, b)| Touche::new(t, b));
            objet
        }
        (_, Some(g), _) => Some(g.id),
        _ => None,
    };
    ed.vise = vise;
    let maj = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let t = temps.elapsed_secs_f64();
    if boutons.just_pressed(MouseButton::Right) && !ed.sur_egui {
        match ed.outil {
            Outil::Poser(_) => ed.outil = Outil::Choisir,
            Outil::Choisir => ed.selection.clear(),
        }
        ed.chaine = None;
    }
    if boutons.just_pressed(MouseButton::Left) && !ed.sur_egui {
        ed.appuyer(curseur, p, maj);
    }
    if let (Some((debut, bouge)), Some(c)) = (ed.appui.as_mut(), curseur) {
        *bouge |= debut.distance(c) > GLISSER;
    }
    if boutons.pressed(MouseButton::Left) && ed.appui.is_some_and(|(_, bouge)| bouge) {
        if let Some(p) = p {
            ed.glisser(t, p);
        }
        if let (Some(b), Some(c)) = (ed.boite.as_mut(), curseur) {
            b[1] = c;
        }
        // Chaîne : les éléments alignés du premier au curseur, revus quand ils changent.
        let revue = match (&ed.chaine, p, &state.0.catalogue) {
            (Some(ch), Some(p), Some(cat)) => cat.constructions().get(usize::from(ch.premier.genre)).and_then(|tc| {
                let centres = chaine(ch.premier.pos, ch.premier.cap, tc.longueur, tc.largeur, p);
                (centres != ch.centres).then(|| {
                    let voisins: Vec<VueConstruction> =
                        vues_constructions(&ed.doc, &types).into_iter().map(|(_, v)| v).collect();
                    let elements =
                        crate::constructions::valider_ligne_sur(&terrain, cat, &ch.premier, &centres, &voisins, &[]);
                    (centres, elements)
                })
            }),
            _ => None,
        };
        if let (Some((centres, elements)), Some(ch)) = (revue, ed.chaine.as_mut()) {
            ch.centres = centres;
            ch.elements = elements;
        }
    }
    if boutons.just_released(MouseButton::Left) {
        let clic = ed.appui.take().is_some_and(|(_, bouge)| !bouge);
        ed.glisse = None;
        let boite = ed.boite.take();
        let chaine = ed.chaine.take();
        if let Some([a, b]) = boite.filter(|_| !clic) {
            // Rectangle : les objets dont le point tombe dedans, à l'écran.
            let r = Rect::from_corners(a, b);
            let h = fenetres.single().map_or(720.0, |f| f.height());
            let relief = (v.distance(h) <= crate::relief::VISIBLE).then_some(&*terrain);
            if let Some((cam, gt)) = cameras.iter().find(|(c, _)| c.order == 0) {
                let dedans = |o: &&Objet| {
                    pos_de(o.lieu)
                        .and_then(|q| cam.world_to_viewport(gt, sol(v, relief, q)).ok())
                        .is_some_and(|e| r.contains(e))
                };
                ed.selection = ed.doc.objets().iter().filter(dedans).map(|o| o.id).collect();
            }
        } else if let (Some(ch), false, Outil::Poser(Detail::Construction { genre, .. })) =
            (chaine, clic, ed.outil.clone())
        {
            // Chaîne : les éléments que le serveur accepterait, en un pas d'historique.
            let bons: Vec<(Lieu, f64, Detail)> = ch
                .elements
                .iter()
                .filter(|x| x.refus.is_none())
                .map(|x| {
                    let d = Detail::Construction { genre: genre.clone(), niveau: x.niveau };
                    (lieu_de(x.pos), degres_scenario(x.cap), d)
                })
                .collect();
            let refuses = ch.elements.len() - bons.len();
            let n = ed.poser_objets(t, &bons);
            ed.message = Some(match refuses {
                0 => (format!("{n} élément(s) posé(s)"), false),
                r => (format!("{n} élément(s) posé(s) ; {r} refusé(s) (vermillon), laissé(s)"), true),
            });
        } else if clic && !ed.sur_egui {
            ed.cliquer(t, p, maj);
        }
    }
}

/// Couleurs des traits.
struct Couleurs {
    objet: Color,
    choisi: Color,
    survol: Color,
    depot: Color,
    erreur: Color,
}

/// Objets du document, fantôme de l'outil et zones : modèles sur le relief, traits ailleurs.
#[allow(clippy::too_many_arguments)]
fn dessiner(
    ed: Res<Edition>,
    types: Res<Types>,
    (vue, globe, terrain, state): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>, Res<StateRes>),
    fenetres: Query<&Window>,
    (vehicules, jugement, atelier): (Res<VehiculesRes>, Res<Jugement>, Res<Atelier>),
    mut poses: ResMut<PosesVehicules>,
    mut constructions: ResMut<PosesConstructions>,
    mut gizmos: Gizmos,
) {
    constructions.0.clear();
    let Some(v) = &vue.0 else { return };
    if globe.actif() {
        return;
    }
    let h = fenetres.single().map_or(720.0, |f| f.height());
    let relief = (v.distance(h) <= crate::relief::VISIBLE).then_some(&*terrain);
    let c = Couleurs {
        objet: charte::AMI,
        choisi: charte::PAPIER,
        survol: charte::TOUCHE,
        depot: charte::CUIVRE,
        erreur: charte::KO,
    };
    for (r, couleur) in ed.doc.tiles_actives().iter().map(|r| (r, Color::srgba(0.53, 0.64, 0.79, 0.6))) {
        rectangle(v, relief, r, couleur, &mut gizmos);
    }
    for r in ed.doc.sans_zombie() {
        rectangle(v, relief, r, Color::srgba(0.45, 0.8, 0.5, 0.6), &mut gizmos);
    }
    // Constructions : modèles du jeu, vermillon quand le serveur les refuserait.
    let Jugement { vues, refusees } = &*jugement;
    for (id, x) in vues {
        let teinte = if refusees.contains_key(id) { Teinte::Refusee } else { Teinte::Batie };
        constructions.0.push(PoseConstruction {
            numero: numero((id.genre as u8, id.rang)),
            genre: x.genre,
            pos: x.pos,
            cap: x.cap,
            niveau: x.niveau,
            teinte,
        });
    }
    if let Some(ch) = ed.chaine.as_ref().filter(|ch| !ch.elements.is_empty()) {
        for (k, x) in ch.elements.iter().enumerate() {
            constructions.0.push(PoseConstruction {
                numero: numero(("chaine", k)),
                genre: x.genre,
                pos: x.pos,
                cap: x.cap,
                niveau: x.niveau,
                teinte: if x.refus.is_some() { Teinte::Refusee } else { Teinte::Fantome },
            });
        }
    } else if let (Outil::Poser(Detail::Construction { .. }), Some(x)) = (&ed.outil, &ed.placement) {
        constructions.0.push(PoseConstruction {
            numero: numero("fantome"),
            genre: x.genre,
            pos: x.pos,
            cap: x.cap,
            niveau: x.niveau,
            teinte: if x.refus.is_some() { Teinte::Refusee } else { Teinte::Fantome },
        });
    }
    let emprise = |genre: u16, p: Pos, cap: u8| {
        let cat = state.0.catalogue.as_ref()?;
        cat.constructions().get(usize::from(genre)).map(|t| Emprise::de(t, p, cap))
    };
    let mut d = Dessin {
        v,
        relief,
        catalogue: state.0.catalogue.as_ref(),
        types: &types,
        vehicules: &vehicules,
        poses: &mut poses.0,
        gizmos: &mut gizmos,
    };
    let au_pont = appontages(&ed.doc, &types);
    for o in ed.doc.objets() {
        let couleur = if !types.inconnus(o).is_empty() || refusees.contains_key(&o.id) {
            c.erreur
        } else if ed.choisi(o.id) {
            c.choisi
        } else if ed.survol == Some(o.id) {
            c.survol
        } else if o.id.genre == Genre::Depot {
            c.depot
        } else {
            c.objet
        };
        let choisi = ed.choisi(o.id);
        let cle = (o.id.genre as u8, o.id.rang);
        // À bord : dans son navire, qui seul se dessine ; un aéronef, à son spot sur le pont.
        if ed.doc.porteur(o).is_some() {
            if let (Detail::Aeronef { genre, .. }, Some(Some(spot))) = (&o.detail, au_pont.get(&o.id)) {
                d.au_pont(&cle, genre, *spot, couleur, choisi);
            }
            continue;
        }
        if let Detail::Batiment(b) = &o.detail {
            d.batiment(o.lieu, o.cap, b, couleur);
            continue;
        }
        let Some(p) = pos_de(o.lieu) else { continue };
        let x = vues.iter().find(|(id, _)| *id == o.id).and_then(|(_, x)| emprise(x.genre, x.pos, x.cap));
        d.objet(&cle, p, cap_scenario(o.cap), &o.detail, x, couleur, choisi);
    }
    let choisi = ed.batiment.iter().filter(|_| ed.selection.is_empty()).map(|b| (b, c.choisi));
    for (b, couleur) in ed.vise.iter().map(|b| (b, c.survol)).chain(choisi) {
        d.contour(b.tile, b.batiment, couleur);
    }
    // Les bâtiments que remplace le monument qu'on règle.
    if let Some(m) = atelier.regle()
        && let Some(p) = pos_de(monuments::lieu(m))
    {
        for tile in terrain.tiles_des_batiments(p.tile, &m.batiments) {
            d.contour(tile.0, tile.1, c.objet);
        }
    }
    match (&ed.outil, ed.curseur) {
        (Outil::Poser(Detail::Construction { .. }), _) => {
            let montres: Vec<&Placement> = match &ed.chaine {
                Some(ch) if !ch.elements.is_empty() => ch.elements.iter().collect(),
                _ => ed.placement.iter().collect(),
            };
            for x in montres {
                if let Some(e) = emprise(x.genre, x.pos, x.cap) {
                    let couleur = if x.refus.is_some() { c.erreur } else { c.choisi.with_alpha(0.7) };
                    d.emprise(&e, couleur);
                }
            }
        }
        (Outil::Poser(detail), Some(p)) => {
            let couleur = c.choisi.with_alpha(0.7);
            d.objet(&"fantome", p, ed.cap_pose, detail, None, couleur, false);
        }
        _ => {}
    }
}

/// Panneaux : barre du haut, palette à gauche, objets et propriétés à droite, aide en bas.
#[allow(clippy::too_many_arguments)]
fn interface(
    mut contexts: EguiContexts,
    mut ed: ResMut<Edition>,
    types: Res<Types>,
    state: Res<StateRes>,
    (externe, mut occuper): (Res<InterfaceExterne>, MessageWriter<Occuper>),
    (vue, mut viser): (Res<VueRes>, MessageWriter<crate::app::Viser>),
    temps: Res<Time>,
    (heure, mut imposer): (Res<HeureImposee>, MessageWriter<ImposerHeure>),
    (terrain, fenetres, cameras): (Res<Terrain>, Query<&Window>, Query<(&Camera, &GlobalTransform)>),
    jugement: Res<Jugement>,
    (mut atelier, donnees): (ResMut<Atelier>, Res<DonneesRes>),
    mut sortie: MessageWriter<AppExit>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let mut actions = Vec::new();
    raccourcis(ctx, &ed, &mut actions);
    let refusees = &jugement.refusees;
    let serveur = state.0.affichage.as_ref().map_or(&[][..], |a| a.monuments());
    let sources = Sources { serveur, modeles: &donnees.0.modeles, terrain: &terrain };
    // Racine des panneaux : tout l'écran, sur la couche du fond.
    let racine = egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(ctx.viewport_rect());
    let mut ui = egui::Ui::new(ctx.clone(), "racine".into(), racine);
    // Heure du serveur dans le territoire de la vue : celle que le curseur montre sans heure imposée.
    let maintenant = vue.0.as_ref().map(|v| v.centre.tile.zone()).zip(state.0.heure(0.0));
    let panneaux = [
        barre(&mut ui, &ed, &state, ((&heure, &mut imposer), maintenant), &mut actions),
        aide(&mut ui, &ed),
        palette(&mut ui, &mut ed, &types, &mut actions),
        objets(&mut ui, &ed, &types, refusees, (&mut atelier, &sources), &mut actions),
    ];
    // Zone du monde : l'écran moins les panneaux.
    let [haut, bas, gauche, droite] = panneaux;
    let monde = egui::Rect::from_min_max(egui::pos2(gauche.max.x, haut.max.y), egui::pos2(droite.min.x, bas.min.y));
    let h = fenetres.single().map_or(720.0, |f| f.height());
    if let (Some(v), Some((cam, gt))) = (&vue.0, cameras.iter().find(|(c, _)| c.order == 0)) {
        let relief = (v.distance(h) <= crate::relief::VISIBLE).then_some(&*terrain);
        let ecran = |p: Pos| cam.world_to_viewport(gt, sol(v, relief, p) + Vec3::Z * 2.5).ok();
        noms(
            &ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, "noms".into())).with_clip_rect(monde),
            &ed,
            &types,
            v,
            ecran,
        );
    }
    if let Some(sur_disque) = &ed.conflit {
        conflit(ctx, sur_disque, &mut actions);
    }
    if ed.quitter {
        quitter(ctx, &mut actions);
    }
    // Le curseur sur un panneau ou une fenêtre surgissante (liste déroulante, conflit), ou
    // egui qui suit un geste commencé chez lui : pas au monde.
    let sur = ctx.pointer_hover_pos().is_some_and(|p| {
        panneaux.iter().any(|r| r.contains(p)) || ctx.layer_id_at(p).is_some_and(|l| l.order != egui::Order::Background)
    });
    ed.sur_egui = sur || ctx.egui_is_using_pointer();
    // Le curseur sur un panneau, sur un objet à attraper, un objet qu'on glisse, un rectangle
    // de sélection, ou une construction à poser (glisser : à la chaîne) : pas à la caméra.
    let pose = matches!(ed.outil, Outil::Poser(Detail::Construction { .. })) && ed.placement.is_some();
    let souris = ed.sur_egui || ed.survol.is_some() || ed.glisse.is_some() || ed.boite.is_some() || pose;
    if let Some(coins) = ed.boite {
        dessiner_boite(ctx, coins);
    }
    // Un champ de saisie, ou Ctrl enfoncé (Ctrl+S, Ctrl+D…) : les lettres ne bougent pas la caméra.
    let clavier = ctx.egui_wants_keyboard_input() || ctx.input(|i| i.modifiers.command);
    let occupee = InterfaceExterne { souris, clavier };
    if *externe != occupee {
        occuper.write(Occuper(occupee));
    }
    let monde = Monde {
        vue: vue.0.as_ref(),
        catalogue: state.0.catalogue.as_ref(),
        types: &types,
        sources: &sources,
        refusees: refusees.len(),
        t: temps.elapsed_secs_f64(),
    };
    appliquer(&mut ed, &mut atelier, actions, &monde, &mut viser, &mut sortie);
    Ok(())
}

/// Ce que voit l'éditeur quand il applique un geste.
struct Monde<'a> {
    vue: Option<&'a crate::vue::Vue>,
    catalogue: Option<&'a Catalogue>,
    types: &'a Types,
    sources: &'a Sources<'a>,
    /// Objets que le serveur refuserait.
    refusees: usize,
    /// Instant (s).
    t: f64,
}

/// Fait ce que l'interface a demandé, dans l'ordre.
fn appliquer(
    ed: &mut Edition,
    atelier: &mut Atelier,
    actions: Vec<Action>,
    m: &Monde,
    viser: &mut MessageWriter<crate::app::Viser>,
    sortie: &mut MessageWriter<AppExit>,
) {
    for a in actions {
        match a {
            Action::Choisir(id) => ed.selection = vec![id],
            Action::Basculer(id) => match ed.selection.iter().position(|s| *s == id) {
                Some(k) => {
                    ed.selection.remove(k);
                }
                None => ed.selection.push(id),
            },
            Action::ToutChoisir => ed.selection = ed.doc.objets().iter().map(|o| o.id).collect(),
            Action::Centrer(l) => {
                if let (Some(v), Some(p)) = (m.vue, pos_de(l)) {
                    viser.write(crate::app::Viser::centre(p).avec_echelle(v.echelle.min(0.6)));
                }
            }
            Action::Outil(o) => {
                ed.outil = o;
                ed.selection.clear();
            }
            Action::Placer(l, d) => {
                ed.poser_objets(m.t, &[(l, 0.0, d)]);
            }
            Action::Habiller(b) => atelier.habiller(&b, m.sources),
            Action::Modifier(id, d, cle) => {
                ed.appliquer(Some(&cle), m.t, |doc| doc.modifier(id, &d));
            }
            Action::Deplacer(id, l, cle) => {
                ed.appliquer(Some(&cle), m.t, |doc| doc.deplacer(id, l));
            }
            Action::Orienter(id, cap, cle) => {
                ed.appliquer(Some(&cle), m.t, |doc| doc.tourner(id, cap));
            }
            Action::Snle(liste) => {
                ed.appliquer(Some("snle"), m.t, |doc| doc.ecrire_snle(&liste));
            }
            Action::Decomposer(id) => ed.decomposer(m.t, id, m.catalogue, m.types),
            Action::Tourner(sens) => ed.tourner(m.t, sens),
            Action::Supprimer => ed.supprimer_choisis(m.t),
            Action::Dupliquer => ed.dupliquer(m.t),
            Action::Copier => {
                ed.copier("copié(s)");
            }
            Action::Couper => {
                if ed.copier("coupé(s)") {
                    ed.supprimer_choisis(m.t);
                }
            }
            Action::Coller => {
                // Sous le curseur, sinon au centre de la vue.
                let ici = ed.curseur.or(m.vue.map(|v| v.centre));
                ed.coller(m.t, ici);
            }
            Action::Enregistrer(forcer) => {
                ed.enregistrer(forcer, m.refusees);
                if let Some((texte, erreur)) = atelier.enregistrer(&ed.chemin, m.sources.serveur) {
                    ed.dire_aussi(texte, erreur);
                }
            }
            Action::Plan(id) => ed.enregistrer_plan(&id),
            Action::Recharger => ed.recharger(),
            Action::Annuler => ed.annuler(),
            Action::Retablir => ed.retablir(),
            Action::FermerConflit => ed.conflit = None,
            Action::Menu(forcer) => {
                if (ed.modifie() || atelier.modifie()) && !forcer {
                    ed.quitter = true;
                } else {
                    crate::app::relancer(&crate::lancement::Relance::vers_menu(None), sortie);
                }
            }
            Action::FermerQuitter => ed.quitter = false,
        }
    }
}

fn raccourcis(ctx: &egui::Context, ed: &Edition, actions: &mut Vec<Action>) {
    use egui::{Key, KeyboardShortcut, Modifiers};
    let raccourci = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
    if raccourci(Modifiers::COMMAND, Key::S) {
        actions.push(Action::Enregistrer(false));
    }
    if raccourci(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || raccourci(Modifiers::COMMAND, Key::Y) {
        actions.push(Action::Retablir);
    } else if raccourci(Modifiers::COMMAND, Key::Z) {
        actions.push(Action::Annuler);
    }
    if !ed.selection.is_empty() && raccourci(Modifiers::COMMAND, Key::D) {
        actions.push(Action::Dupliquer);
    }
    // Hors d'un champ de saisie seulement : Suppr et Échap y servent au texte.
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    if !ed.selection.is_empty() && ctx.input(|i| i.key_pressed(Key::Delete)) {
        actions.push(Action::Supprimer);
    }
    // Presse-papiers de l'éditeur (hors d'un champ de saisie, où ils servent au texte).
    if raccourci(Modifiers::COMMAND, Key::C) {
        actions.push(Action::Copier);
    }
    if raccourci(Modifiers::COMMAND, Key::X) {
        actions.push(Action::Couper);
    }
    if raccourci(Modifiers::COMMAND, Key::V) {
        actions.push(Action::Coller);
    }
    if raccourci(Modifiers::COMMAND, Key::A) {
        actions.push(Action::ToutChoisir);
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        actions.push(Action::Outil(Outil::Choisir));
    }
    if ctx.input(|i| i.key_pressed(Key::R)) {
        actions.push(Action::Tourner(if ctx.input(|i| i.modifiers.shift) { -1 } else { 1 }));
    }
}

/// L'heure imposée au ciel, et de quoi la changer.
type HeureDuCiel<'a, 'w> = (&'a HeureImposee, &'a mut MessageWriter<'w, ImposerHeure>);

fn barre(
    racine: &mut egui::Ui,
    ed: &Edition,
    state: &StateRes,
    (heure, maintenant): (HeureDuCiel, Option<(u8, i64)>),
    actions: &mut Vec<Action>,
) -> egui::Rect {
    let r = egui::Panel::top("barre").show(racine, |ui| {
        // Sur deux lignes au besoin : une échelle ou une police plus grandes (accessibilité) ne
        // poussent pas « Menu principal » hors de l'écran.
        ui.horizontal_wrapped(|ui| {
            let nom = ed.chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ui.strong(nom).on_hover_text(ed.chemin.display().to_string());
            if ed.modifie() {
                ui.colored_label(egui::Color32::from_rgb(0xcf, 0x8a, 0x5b), "● modifié");
            } else {
                ui.weak("enregistré");
            }
            ui.separator();
            if ui.button("Enregistrer").on_hover_text("Ctrl+S").clicked() {
                actions.push(Action::Enregistrer(false));
            }
            if ui
                .add_enabled(ed.historique.peut_annuler(), egui::Button::new("Annuler"))
                .on_hover_text("Ctrl+Z")
                .clicked()
            {
                actions.push(Action::Annuler);
            }
            if ui
                .add_enabled(ed.historique.peut_retablir(), egui::Button::new("Rétablir"))
                .on_hover_text("Ctrl+Maj+Z")
                .clicked()
            {
                actions.push(Action::Retablir);
            }
            if ui.button("Relire le fichier").on_hover_text("Reprend le fichier tel qu'il est sur le disque").clicked()
            {
                actions.push(Action::Recharger);
            }
            ui.separator();
            let serveur = match &state.0.status {
                ConnectionStatus::Connecting => "Connexion au serveur…".to_owned(),
                ConnectionStatus::Connected => "Serveur connecté".to_owned(),
                _ => state.0.status_line(),
            };
            ui.weak(serveur);
            if let Some((zone, ms)) = maintenant {
                ui.separator();
                curseur_heure(ui, heure, heure_du_jour(zone, ms));
            }
            ui.separator();
            if ui.button("Menu principal").on_hover_text("Fermer l'éditeur et revenir au menu").clicked() {
                actions.push(Action::Menu(false));
            }
        });
    });
    r.response.rect
}

/// Heure du ciel : un curseur sur l'heure légale du territoire (le quart d'heure), pour
/// l'éclairage seulement ; sans geste, il suit l'heure du serveur.
fn curseur_heure(ui: &mut egui::Ui, (heure, imposer): HeureDuCiel, serveur: f32) {
    ui.label("Heure");
    let mut h = heure.0.unwrap_or(serveur);
    ui.spacing_mut().slider_width = 240.0;
    let curseur = ui
        .add(egui::Slider::new(&mut h, 0.0..=24.0).step_by(0.25).custom_formatter(|h, _| {
            let mn = (h * 60.0).round() as u32;
            format!("{} h {:02}", mn / 60, mn % 60)
        }))
        .on_hover_text("Heure légale du territoire affiché : l'éclairage seulement, le scénario ne change pas");
    if curseur.changed() {
        imposer.write(ImposerHeure(Some(h)));
    }
    if ui
        .add_enabled(heure.0.is_some(), egui::Button::new("Heure du serveur"))
        .on_hover_text("Reprendre l'heure réelle de la partie")
        .clicked()
    {
        imposer.write(ImposerHeure(None));
    }
}

fn palette(racine: &mut egui::Ui, ed: &mut Edition, types: &Types, actions: &mut Vec<Action>) -> egui::Rect {
    let r = egui::Panel::left("palette").default_size(250.0).show(racine, |ui| {
        ui.heading("Poser");
        if !types.pret {
            ui.weak("En attente du catalogue du serveur…");
            return;
        }
        ui.horizontal(|ui| {
            ui.label("Filtre");
            ui.text_edit_singleline(&mut ed.filtre);
        });
        let filtre = ed.filtre.to_lowercase();
        let garde =
            |id: &str, nom: &str| filtre.is_empty() || id.contains(&filtre) || nom.to_lowercase().contains(&filtre);
        let courant = match &ed.outil {
            Outil::Poser(d) => Some(d.clone()),
            Outil::Choisir => None,
        };
        let mut item = |ui: &mut egui::Ui, d: Detail, nom: &str, id: &str| {
            let actif = courant.as_ref() == Some(&d);
            if ui.selectable_label(actif, nom).on_hover_text(id).clicked() {
                actions.push(Action::Outil(if actif { Outil::Choisir } else { Outil::Poser(d) }));
            }
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (titre, vehicule) in [("Véhicules", true), ("Soldats", false)] {
                egui::CollapsingHeader::new(titre).default_open(true).show(ui, |ui| {
                    for (id, t) in types.unites.iter().filter(|(id, t)| t.vehicule == vehicule && garde(id, &t.nom)) {
                        let membres = vec![id.clone()];
                        let d = Detail::Groupe { membres, regiment: None, rayon_degage: None, a_bord: None };
                        item(ui, d, &t.nom, id);
                    }
                });
            }
            // Fermées au départ, ouvertes par le filtre : il y en a près de cent.
            let ouvertes = (!filtre.is_empty()).then_some(true);
            egui::CollapsingHeader::new("Formations").open(ouvertes).show(ui, |ui| {
                for e in Echelon::TOUS.into_iter().filter(|e| e.a_terre()).rev() {
                    egui::CollapsingHeader::new(titre_echelon(e)).open(ouvertes).show(ui, |ui| {
                        for (id, t) in types.formations.iter().filter(|(id, t)| t.echelon == e && garde(id, &t.nom)) {
                            let modele = id.clone();
                            let d = Detail::Formation { modele, regiment: None, rayon_degage: None, a_bord: None };
                            item(ui, d, &t.nom, &format!("{id} : {} unités", t.effectif()));
                        }
                    });
                }
            });
            egui::CollapsingHeader::new("Aéronefs").default_open(true).show(ui, |ui| {
                for (id, t) in types.aeronefs.iter().filter(|(id, t)| garde(id, &t.nom)) {
                    item(
                        ui,
                        Detail::Aeronef { genre: id.clone(), carburant: None, emport: Emport::default() },
                        &t.nom,
                        id,
                    );
                }
            });
            egui::CollapsingHeader::new("Navires").default_open(true).show(ui, |ui| {
                for (id, t) in types.navires.iter().filter(|(id, t)| garde(id, &t.nom)) {
                    item(
                        ui,
                        Detail::Navire { genre: id.clone(), nom: None, a_bord: None, cale: Cale::default() },
                        &t.nom,
                        id,
                    );
                }
            });
            for (titre, categorie) in [
                ("Constructions : défenses", Categorie::Defenses),
                ("Constructions : franchissement", Categorie::Franchissement),
                ("Constructions : soutien", Categorie::Soutien),
            ] {
                let liste: Vec<(&String, &TypeConstruction)> = types
                    .constructions
                    .iter()
                    .filter(|(id, t)| t.categorie == categorie && garde(id, &t.nom))
                    .collect();
                if liste.is_empty() {
                    continue;
                }
                egui::CollapsingHeader::new(titre).default_open(true).show(ui, |ui| {
                    for (id, t) in liste {
                        item(ui, Detail::Construction { genre: id.clone(), niveau: 0 }, &t.nom, id);
                    }
                });
            }
            egui::CollapsingHeader::new("Logistique").default_open(true).show(ui, |ui| {
                item(ui, Detail::Depot { rayon: RAYON_DEPOT, stocks: Vec::new() }, "Dépôt sans modèle", "depot");
                item(ui, Detail::Fob { nom: "Base avancée".to_owned() }, "Base avancée (nom sur la carte)", "fob");
            });
            egui::CollapsingHeader::new("Lieux").default_open(false).show(ui, |ui| {
                for (id, nom) in types.categories.iter().filter(|(id, nom)| garde(id, nom)) {
                    item(ui, Detail::Site { categorie: id.clone(), nom: nom.clone() }, nom, id);
                }
            });
            egui::CollapsingHeader::new("Bâtiments").default_open(true).show(ui, |ui| {
                for (nom, b) in Batiment::modeles() {
                    item(ui, Detail::Batiment(Box::new(b)), nom, "à retoucher une fois posé");
                }
                ui.weak("Pour en retirer un, l'endommager, y mettre des survivants ou un monument : cliquer dessus, sans outil.");
            });
        });
    });
    r.response.rect
}

fn objets(
    racine: &mut egui::Ui,
    ed: &Edition,
    types: &Types,
    refusees: &BTreeMap<Id, &'static str>,
    (atelier, sources): (&mut Atelier, &Sources),
    actions: &mut Vec<Action>,
) -> egui::Rect {
    let r = egui::Panel::right("objets").default_size(320.0).show(racine, |ui| {
        ui.heading("Objets du scénario");
        egui::ScrollArea::vertical().id_salt("liste").max_height(ui.available_height() * 0.45).show(ui, |ui| {
            for genre in Genre::TOUS {
                let liste: Vec<&Objet> = ed.doc.objets().iter().filter(|o| o.id.genre == genre).collect();
                egui::CollapsingHeader::new(format!("{} ({})", genre.titre(), liste.len())).default_open(true).show(
                    ui,
                    |ui| {
                        for o in liste {
                            let mut nom = types.nom(o);
                            if ed.doc.porteur(o).is_some() {
                                nom = format!("{nom} (à bord)");
                            }
                            if !types.inconnus(o).is_empty() || refusees.contains_key(&o.id) {
                                nom = format!("⚠ {nom}");
                            }
                            let r = ui.selectable_label(ed.choisi(o.id), nom);
                            if r.clicked() && ui.input(|i| i.modifiers.shift) {
                                actions.push(Action::Basculer(o.id));
                            } else if r.clicked() {
                                actions.push(Action::Choisir(o.id));
                                actions.push(Action::Centrer(o.lieu));
                            }
                        }
                    },
                );
            }
        });
        egui::CollapsingHeader::new(format!("SNLE en patrouille ({})", ed.doc.snle().len()))
            .show(ui, |ui| snle(ui, ed.doc.snle(), types, actions));
        atelier::liste(ui, atelier, actions);
        ui.separator();
        match (ed.seul().and_then(|id| ed.doc.objet(id)), ed.selection.len()) {
            (Some(o), _) => proprietes(ui, &ed.doc, o, types, refusees.get(&o.id).copied(), actions),
            (None, 0) if atelier.regle().is_some() => {
                atelier::reglages(ui, atelier, ed.batiment.as_ref(), sources, actions);
            }
            (None, 0) => match &ed.batiment {
                Some(b) => designe(ui, b, actions),
                None => {
                    ui.weak("Aucun objet choisi.");
                }
            },
            (None, n) => plusieurs(ui, ed, n, refusees, actions),
        }
    });
    r.response.rect
}

/// Rectangle de sélection (Maj + glisser), ses coins à l'écran.
fn dessiner_boite(ctx: &egui::Context, [a, b]: [Vec2; 2]) {
    let r = egui::Rect::from_two_pos(egui::pos2(a.x, a.y), egui::pos2(b.x, b.y));
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, "boite".into()));
    p.rect_filled(r, 0.0, egui::Color32::from_rgba_unmultiplied(0x86, 0xa3, 0xc9, 30));
    let trait_ = egui::Stroke::new(1.0, egui::Color32::from_rgb(0x86, 0xa3, 0xc9));
    p.rect_stroke(r, 0.0, trait_, egui::StrokeKind::Inside);
}

/// Enregistrer les constructions choisies en plan de pose, que le joueur posera d'un clic.
fn plan_de_pose(ui: &mut egui::Ui, ed: &Edition, actions: &mut Vec<Action>) {
    let n = ed.selection.iter().filter(|id| id.genre == Genre::Construction).count();
    if n == 0 {
        return;
    }
    ui.separator();
    ui.label(format!("Plan de pose : {n} construction(s)"));
    let cle = egui::Id::new("plan-de-pose");
    let mut id: String = ui.data_mut(|d| d.get_temp(cle)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut id).hint_text("poste-de-combat").desired_width(150.0));
        let valide = identifiant_valide(&id);
        let existe = valide && plan::chemin(&ed.chemin, &id).exists();
        let bouton = egui::Button::new(if existe { "Remplacer" } else { "Enregistrer" });
        let aide = "Dans plans/ du mod ; identifiant en minuscules, chiffres et tirets";
        if ui.add_enabled(valide, bouton).on_hover_text(aide).on_disabled_hover_text(aide).clicked() {
            actions.push(Action::Plan(id.clone()));
        }
    });
    ui.data_mut(|d| d.insert_temp(cle, id));
}

/// Plusieurs objets choisis : leur nombre par genre, et ce qu'on fait d'un bloc.
fn plusieurs(
    ui: &mut egui::Ui,
    ed: &Edition,
    n: usize,
    refusees: &BTreeMap<Id, &'static str>,
    actions: &mut Vec<Action>,
) {
    ui.heading(format!("{n} objets choisis"));
    for genre in Genre::TOUS {
        let k = ed.selection.iter().filter(|id| id.genre == genre).count();
        if k > 0 {
            ui.label(format!("{} : {k}", genre.titre()));
        }
    }
    let refus = ed.selection.iter().filter(|id| refusees.contains_key(id)).count();
    if refus > 0 {
        ui.colored_label(egui::Color32::from_rgb(0xff, 0x9a, 0x85), format!("⚠ {refus} refusé(s) par le serveur"));
    }
    ui.weak("Glisser l'un d'eux : tous suivent · R, Maj+R : tourner le bloc");
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        if ui.button("Copier").on_hover_text("Ctrl+C").clicked() {
            actions.push(Action::Copier);
        }
        if ui.button("Couper").on_hover_text("Ctrl+X").clicked() {
            actions.push(Action::Couper);
        }
        if ui.button("Dupliquer").on_hover_text("Ctrl+D").clicked() {
            actions.push(Action::Dupliquer);
        }
        if ui.button("Supprimer").on_hover_text("Suppr").clicked() {
            actions.push(Action::Supprimer);
        }
    });
    plan_de_pose(ui, ed, actions);
}

fn aide(racine: &mut egui::Ui, ed: &Edition) -> egui::Rect {
    let r = egui::Panel::bottom("aide").show(racine, |ui| {
        ui.horizontal_wrapped(|ui| {
            match &ed.message {
                Some((m, true)) => {
                    ui.colored_label(egui::Color32::from_rgb(0xff, 0x9a, 0x85), m);
                }
                Some((m, false)) => {
                    ui.label(m);
                }
                None => {}
            }
            ui.separator();
            let texte = match ed.outil {
                Outil::Poser(Detail::Construction { .. }) => {
                    "Clic : poser · Glisser : poser à la chaîne · R, Maj+R : tourner · Alt : sans accroche · ZQSD : la carte · Échap ou clic droit : arrêter"
                }
                Outil::Poser(_) => {
                    "Clic : poser · R, Maj+R : tourner · Glisser : la carte · Échap ou clic droit : arrêter de poser"
                }
                Outil::Choisir => {
                    "Clic : choisir · Maj+clic : ajouter, retirer · Maj+glisser : rectangle · Glisser un objet : déplacer la sélection · Clic sur un bâtiment : le retirer, l'endommager, le remplacer · R, Maj+R : tourner · Glisser ailleurs : la carte · Suppr · Ctrl+C, X, V : copier, couper, coller · Ctrl+D : dupliquer · Ctrl+A : tout · Ctrl+Z, Ctrl+Maj+Z · Ctrl+S"
                }
            };
            ui.weak(texte);
            if let Some(p) = ed.curseur {
                let l = lieu_de(p);
                ui.separator();
                ui.weak(format!("{} x {:.1} y {:.1}", ZONES.get(usize::from(l.zone)).copied().unwrap_or("?"), l.x, l.y));
            }
        });
    });
    r.response.rect
}

/// Noms des objets à côté d'eux, de près ; toujours celui de l'objet choisi.
fn noms(
    painter: &egui::Painter,
    ed: &Edition,
    types: &Types,
    v: &crate::vue::Vue,
    ecran: impl Fn(Pos) -> Option<Vec2>,
) {
    let police = egui::FontId::proportional(13.0);
    for o in ed.doc.objets() {
        let choisi = ed.choisi(o.id);
        // À bord : le nom de son navire seul, avec le nombre de ses passagers.
        if (v.echelle > ECHELLE_NOMS && !choisi) || ed.doc.porteur(o).is_some() {
            continue;
        }
        let Some(e) = pos_de(o.lieu).and_then(&ecran) else { continue };
        let nom = match ed.doc.a_bord_de(o.id).len() {
            0 => types.nom(o),
            n => format!("{} ({n} à bord)", types.nom(o)),
        };
        let couleur =
            if choisi { egui::Color32::from_rgb(0xec, 0xe4, 0xd0) } else { egui::Color32::from_rgb(0x97, 0xa1, 0xaa) };
        let at = egui::pos2(e.x + 10.0, e.y - 10.0);
        let fond = egui::Color32::from_rgba_unmultiplied(15, 20, 26, 180);
        let galley = painter.layout_no_wrap(nom, police.clone(), couleur);
        let rect = egui::Rect::from_min_size(at, galley.size()).expand(2.0);
        painter.rect_filled(rect, 2.0, fond);
        painter.galley(at, galley, couleur);
    }
}

/// Retour au menu avec des modifications non enregistrées.
fn quitter(ctx: &egui::Context, actions: &mut Vec<Action>) {
    egui::Window::new("Modifications non enregistrées").collapsible(false).resizable(false).show(ctx, |ui| {
        ui.label("Le scénario, ou le monument qu'on règle, a changé depuis le dernier enregistrement.");
        ui.horizontal(|ui| {
            if ui.button("Enregistrer et revenir au menu").clicked() {
                actions.push(Action::Enregistrer(false));
                actions.push(Action::FermerQuitter);
                actions.push(Action::Menu(false));
            }
            if ui.button("Revenir sans enregistrer").clicked() {
                actions.push(Action::Menu(true));
            }
            if ui.button("Annuler").clicked() {
                actions.push(Action::FermerQuitter);
            }
        });
    });
}

fn conflit(ctx: &egui::Context, sur_disque: &str, actions: &mut Vec<Action>) {
    egui::Window::new("Le fichier a changé sur le disque").collapsible(false).resizable(false).show(ctx, |ui| {
        ui.label("Le fichier a été modifié par un autre programme depuis sa lecture.");
        ui.weak(format!("{} lignes sur le disque.", sur_disque.lines().count()));
        ui.horizontal(|ui| {
            if ui.button("Relire (perdre mes modifications)").clicked() {
                actions.push(Action::Recharger);
            }
            if ui.button("Écraser").clicked() {
                actions.push(Action::Enregistrer(true));
            }
            if ui.button("Annuler").clicked() {
                actions.push(Action::FermerConflit);
            }
        });
    });
}
