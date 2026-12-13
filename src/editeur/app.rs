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
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiGlobalSettings, EguiPlugin, EguiPrimaryContextPass, PrimaryEguiContext, egui};

use crate::app::{EtapeImage, GlobeRes, Sous, StateRes, VueRes, jeu_ouvert, modele_de, sol, sous};
use crate::ciel::heure_du_jour;
use crate::ciel_rendu::HeureImposee;
use crate::constructions::{
    Accroche, Placement, PoseConstruction, PosesConstructions, Teinte, Vue as VueConstruction, placer, terrain_refuse,
};
use crate::extrapolation::Mouvement;
use crate::interface::{InterfaceExterne, charte};
use crate::selection::Textes;
use crate::state::ConnectionStatus;
use crate::terrain::Terrain;
use crate::vehicules::{PoseVehicule, PosesVehicules, SITE_ROUTE, VehiculesRes};
use beta1_common::affichage::GenreModele;
use beta1_common::catalogue::{Catalogue, Categorie, Gabarit, cap_scenario, degres_scenario};
use beta1_common::emprise::Emprise;
use beta1_common::formation::NORD;
use beta1_common::geo::{Pos, ZONES};
use beta1_common::piste;
use beta1_common::protocol::{BATIE, PhaseVol};

use super::document::{Detail, Document, Genre, Id, Lieu, Objet, Rectangle, lieu_de, pos_de};
use super::ensemble::{Copie, centre, chaine, coller, copier, tourner_autour};
use super::historique::Historique;
use super::placement::{ECART_FORMATION, places, plus_proche};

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
/// Marge (m) au-delà de laquelle deux constructions ne partagent aucune case de 2 m : la
/// diagonale d'une case, arrondie au-dessus.
const MARGE_CASES: f32 = 3.0;
/// Voisines examinées pour l'accroche, à moins de cette distance du curseur (m).
const RAYON_VOISINS: f32 = 40.0;
/// Écart de centre sous lequel un élément est sur un autre (m), comme au serveur.
const EMPILE: f32 = 0.1;

/// L'éditeur, avec le document du fichier ouvert ([`Edition::ouvrir`]).
pub struct EditeurPlugin;

impl Plugin for EditeurPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(EguiPlugin::default())
            // egui sur la caméra des traits (la dernière dessinée) : par-dessus le monde et les traits.
            .insert_resource(EguiGlobalSettings { auto_create_primary_context: false, ..default() })
            .init_resource::<Types>()
            .init_resource::<Jugement>()
            .add_systems(Update, (attacher_egui, connaitre_types))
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
    polices: Option<Res<crate::interface::charte::Polices>>,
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

/// Ce que fait le clic gauche.
#[derive(Debug, Clone, PartialEq)]
pub enum Outil {
    /// Choisir et glisser les objets.
    Choisir,
    /// Poser cet objet à chaque clic.
    Poser(Detail),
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

/// Écrit un fichier d'un coup : un fichier voisin, puis un renommage (pas de fichier à moitié écrit).
fn ecrire(chemin: &std::path::Path, texte: &str) -> std::io::Result<()> {
    let nom = chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = chemin.with_file_name(format!(".{nom}.editeur"));
    std::fs::write(&tmp, texte)?;
    std::fs::rename(&tmp, chemin)
}

/// Ce que l'éditeur sait d'un type d'unité du catalogue.
#[derive(Debug, Clone)]
struct TypeUnite {
    nom: String,
    vehicule: bool,
    /// Écart en formation (m).
    ecart: f32,
    /// Gabarit au sol (m) d'un véhicule.
    gabarit: [f32; 2],
    modele: Option<String>,
    /// Pièce d'artillerie : canon relevé au-dessus de la cabine, comme en route au jeu.
    artillerie: bool,
}

/// Ce que l'éditeur sait d'un type d'aéronef.
#[derive(Debug, Clone)]
struct TypeAeronef {
    nom: String,
    modele: Option<String>,
}

/// Ce que l'éditeur sait d'un type de navire.
#[derive(Debug, Clone)]
struct TypeNavire {
    nom: String,
    modele: Option<String>,
    longueur: f32,
    largeur: f32,
    /// Engin de débarquement : il peut être à bord d'un navire à radier.
    embarcation: bool,
    /// Il porte des embarcations (radier).
    radier: bool,
}

/// Ce que l'éditeur sait d'un type de construction.
#[derive(Debug, Clone)]
struct TypeConstruction {
    nom: String,
    /// Indice dans le catalogue.
    indice: u16,
    categorie: Categorie,
    niveaux: u8,
}

/// Types du catalogue reçu au handshake, par identifiant, et leurs noms.
#[derive(Resource, Default)]
struct Types {
    pret: bool,
    unites: BTreeMap<String, TypeUnite>,
    aeronefs: BTreeMap<String, TypeAeronef>,
    navires: BTreeMap<String, TypeNavire>,
    constructions: BTreeMap<String, TypeConstruction>,
    /// Ressources : (identifiant, nom), dans l'ordre du catalogue.
    ressources: Vec<(String, String)>,
}

impl Types {
    fn nom_unite<'a>(&'a self, id: &'a str) -> &'a str {
        self.unites.get(id).map_or(id, |t| t.nom.as_str())
    }

    fn nom_ressource<'a>(&'a self, id: &'a str) -> &'a str {
        self.ressources.iter().find(|(r, _)| r == id).map_or(id, |(_, n)| n.as_str())
    }

    /// Nom d'un objet dans les listes.
    fn nom(&self, o: &Objet) -> String {
        match &o.detail {
            Detail::Groupe { membres, .. } => match membres.as_slice() {
                [] => "Groupe vide".to_owned(),
                [m] => self.nom_unite(m).to_owned(),
                [m, reste @ ..] => format!("{} + {}", self.nom_unite(m), reste.len()),
            },
            Detail::Aeronef { genre, .. } => self.aeronefs.get(genre).map_or(genre.as_str(), |t| &t.nom).to_owned(),
            Detail::Depot { stocks, .. } => format!("Dépôt ({} ressources)", stocks.len()),
            Detail::Construction { genre, niveau } => {
                let nom = self.constructions.get(genre).map_or(genre.as_str(), |t| &t.nom);
                if *niveau > 0 { format!("{nom} (niveau {niveau})") } else { nom.to_owned() }
            }
            Detail::Navire { genre, nom, .. } => {
                let t = self.navires.get(genre).map_or(genre.as_str(), |t| &t.nom);
                match nom {
                    Some(n) => format!("{t} « {n} »"),
                    None => t.to_owned(),
                }
            }
        }
    }

    /// Identifiants inconnus du catalogue dans un objet.
    fn inconnus(&self, o: &Objet) -> Vec<String> {
        if !self.pret {
            return Vec::new();
        }
        match &o.detail {
            Detail::Groupe { membres, .. } => {
                membres.iter().filter(|m| !self.unites.contains_key(*m)).map(|m| format!("unité « {m} »")).collect()
            }
            Detail::Aeronef { genre, .. } => {
                (!self.aeronefs.contains_key(genre)).then(|| format!("aéronef « {genre} »")).into_iter().collect()
            }
            Detail::Depot { stocks, .. } => stocks
                .iter()
                .filter(|(r, _)| !self.ressources.iter().any(|(x, _)| x == r))
                .map(|(r, _)| format!("ressource « {r} »"))
                .collect(),
            Detail::Construction { genre, niveau } => match self.constructions.get(genre) {
                None => vec![format!("construction « {genre} »")],
                Some(t) if *niveau >= t.niveaux => vec![format!("niveau {niveau} (« {genre} » en a {})", t.niveaux)],
                Some(_) => Vec::new(),
            },
            Detail::Navire { genre, .. } => {
                (!self.navires.contains_key(genre)).then(|| format!("navire « {genre} »")).into_iter().collect()
            }
        }
    }
}

/// Les constructions du document, comme le client les voit (indice = rang parmi elles).
fn vues_constructions(doc: &Document, types: &Types) -> Vec<(Id, VueConstruction)> {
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
                drapeaux: 0,
            };
            Some((o.id, vue))
        })
        .collect()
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
            let mut r = refus(c, &vues, &terrain);
            let avions = avions_sans_emplacement(c, &ed.doc, &vues, &r);
            r.extend(avions);
            r.extend(refus_flotte(&ed.doc, &types, &terrain));
            r
        })
        .unwrap_or_default();
    j.vues = vues;
}

/// Avions du document qui n'auraient pas d'emplacement (comme le serveur les pose au
/// démarrage) : dans l'ordre du fichier, chacun prend l'emplacement libre le plus proche, à
/// moins de sa portée ; un emplacement refusé ne compte pas.
fn avions_sans_emplacement(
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
/// (le serveur l'accepte, mais il n'en bougera pas).
fn refus_flotte(doc: &Document, types: &Types, terrain: &Terrain) -> Vec<(Id, &'static str)> {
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
            if terrain.constructible(p.tile, case(p.local[1]) * 500 + case(p.local[0])) == Some(true) {
                r.push((o.id, "À terre : un navire se pose sur l'eau"));
            }
        }
    }
    r
}

/// Pourquoi le serveur refuserait chaque construction du document au démarrage (comme
/// `constructions::deployer`) : case occupée (eau, bâtiment), rien dessous, emprise prise.
/// Chaque construction n'est comparée qu'à ses voisines assez proches pour la recouvrir ou
/// partager une case de 2 m avec elle : les autres ne changent rien au jugement.
fn refus(catalogue: &Catalogue, vues: &[(Id, VueConstruction)], terrain: &Terrain) -> BTreeMap<Id, &'static str> {
    let emprise =
        |v: &VueConstruction| catalogue.constructions().get(usize::from(v.genre)).map(|t| Emprise::de(t, v.pos, v.cap));
    // Demi-diagonale de chaque emprise : tout son contour est à moins de cette distance du centre.
    let rayons: Vec<f32> = vues.iter().map(|(_, v)| emprise(v).map_or(0.0, |e| e.demi[0].hypot(e.demi[1]))).collect();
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
            sols: [0.0; 4],
            remblai: 0.0,
            refus: None,
        };
        let raison = if v.niveau == 0 {
            terrain_refuse(catalogue, &place, &autres, |t, c| terrain.constructible(t, c))
                .then_some("Sur l'eau, un bâtiment ou hors de la zone")
        } else {
            let dessous = autres.iter().any(|w| {
                w.genre == v.genre && w.cap == v.cap && w.niveau + 1 == v.niveau && w.pos.distance(v.pos) < EMPILE
            });
            (!dessous).then_some("Rien dessous (même type, même cap, même centre, un niveau plus bas)")
        };
        let prise = emprise(v).is_some_and(|e| {
            autres.iter().filter(|w| w.niveau == v.niveau).any(|w| emprise(w).is_some_and(|o| o.recouvre(&e)))
        });
        // Emplacement d'avion : une piste en dur à portée (tiles pas chargées : on ne sait pas).
        let sans_piste =
            catalogue.constructions().get(usize::from(v.genre)).and_then(|t| t.emplacement).is_some_and(|e| {
                terrain
                    .pistes_autour(v.pos)
                    .is_some_and(|p| piste::rattacher(p.iter().map(|(r, x)| (*r, x)), v.pos, e.portee).is_none())
            });
        let raison = raison
            .or(prise.then_some("Emprise prise par une autre construction"))
            .or(sans_piste.then_some("Aucune piste en dur à portée"));
        if let Some(x) = raison {
            r.insert(*id, x);
        }
    }
    r
}

/// Une fois le catalogue et l'affichage reçus : les types, leurs noms et leurs modèles.
fn connaitre_types(state: Res<StateRes>, mut types: ResMut<Types>) {
    let s = &state.0;
    let (false, Some(c), Some(_)) = (types.pret, &s.catalogue, &s.affichage) else { return };
    let textes = Textes::new(c);
    for (k, u) in c.unites().iter().enumerate() {
        let v = u.vehicule.as_ref();
        types.unites.insert(
            u.id.clone(),
            TypeUnite {
                nom: textes.texte(&format!("unite-{}", u.id)),
                vehicule: v.is_some(),
                ecart: v.map_or(ECART_FORMATION, |v| v.ecart),
                gabarit: v.map_or([0.6, 0.6], |v| [v.longueur, v.largeur]),
                // Un fantassin nomme un personnage (`.vat`), pas un modèle de véhicule.
                modele: v.and_then(|_| modele_de(s, GenreModele::Unite, Some(&u.id))),
                artillerie: crate::state::artillerie(c, k as u16),
            },
        );
    }
    for a in c.aeronefs() {
        types.aeronefs.insert(
            a.id.clone(),
            TypeAeronef {
                nom: textes.texte(&format!("aeronef-{}", a.id)),
                modele: modele_de(s, GenreModele::Aeronef, Some(&a.id)),
            },
        );
    }
    for n in c.navires() {
        types.navires.insert(
            n.id.clone(),
            TypeNavire {
                nom: textes.texte(&format!("navire-{}", n.id)),
                modele: modele_de(s, GenreModele::Navire, Some(&n.id)),
                longueur: n.longueur,
                largeur: n.largeur,
                embarcation: n.embarcation,
                radier: n.embarcations > 0,
            },
        );
    }
    for (k, t) in c.constructions().iter().enumerate() {
        types.constructions.insert(
            t.id.clone(),
            TypeConstruction {
                nom: textes.texte(&format!("construction-{}", t.id)),
                indice: k as u16,
                categorie: t.categorie,
                niveaux: t.niveaux,
            },
        );
    }
    types.ressources =
        c.ressources().iter().map(|r| (r.id.clone(), textes.texte(&format!("ressource-{}", r.id)))).collect();
    types.pret = true;
    info!(
        "catalogue : {} unités, {} aéronefs, {} navires, {} constructions, {} ressources",
        types.unites.len(),
        types.aeronefs.len(),
        types.navires.len(),
        types.constructions.len(),
        types.ressources.len()
    );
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

/// Points où l'on attrape un objet : le sien, et ceux des membres d'un groupe ; rien de
/// ce qui est à bord d'un navire (on attrape le navire).
fn prises(doc: &Document, types: &Types) -> Vec<(Id, Pos)> {
    let mut v = Vec::new();
    for o in doc.objets() {
        if doc.porteur(o).is_some() {
            continue;
        }
        let Some(p) = pos_de(o.lieu) else { continue };
        v.push((o.id, p));
        if let Detail::Groupe { membres, .. } = &o.detail {
            v.extend(membres_places(types, p, membres, cap_scenario(o.cap)).into_iter().map(|q| (o.id, q)));
        }
    }
    v
}

/// Places des membres d'un groupe, comme le serveur sur un sol dégagé, la formation
/// tournée du cap `cap` (1/256 de tour depuis l'est).
fn membres_places(types: &Types, centre: Pos, membres: &[String], cap: u8) -> Vec<Pos> {
    let ecart = membres.iter().map(|m| types.unites.get(m).map_or(ECART_FORMATION, |t| t.ecart)).fold(0.0f32, f32::max);
    places(centre, membres.len(), ecart, cap)
}

/// Clic, glisser, pose : ce que fait la souris dans le monde.
#[allow(clippy::too_many_arguments)]
fn souris(
    mut ed: ResMut<Edition>,
    types: Res<Types>,
    (vue, globe, terrain, state): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>, Res<StateRes>),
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
    // Construction à poser : accrochée à ses voisines sous le curseur (Alt : librement).
    let placement = match (&ed.outil, p, &state.0.catalogue) {
        (Outil::Poser(Detail::Construction { genre, .. }), Some(p), Some(c)) => {
            types.constructions.get(genre).and_then(|t| {
                let voisins: Vec<VueConstruction> = vues_constructions(&ed.doc, &types)
                    .into_iter()
                    .map(|(_, v)| v)
                    .filter(|v| v.pos.distance(p) < RAYON_VOISINS)
                    .collect();
                let libre = clavier.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
                let mut x = placer(c, t.indice, p, ed.cap_pose, libre, &voisins, &[], |q| terrain.altitude(q))?;
                if x.refus.is_none() && terrain_refuse(c, &x, &voisins, |t, k| terrain.constructible(t, k)) {
                    x.refus = Some("Sur l'eau, un bâtiment ou hors de la zone");
                }
                if x.refus.is_none()
                    && let Some(e) = c.constructions().get(usize::from(x.genre)).and_then(|t| t.emplacement)
                    && let Some(pistes) = terrain.pistes_autour(x.pos)
                    && piste::rattacher(pistes.iter().map(|(r, q)| (*r, q)), x.pos, e.portee).is_none()
                {
                    x.refus = Some("Aucune piste en dur à portée");
                }
                Some(x)
            })
        }
        _ => None,
    };
    if ed.placement != placement {
        ed.placement = placement;
    }
    let rayon = (PIXELS_CLIC * v.echelle).max(RAYON_CLIC_MIN);
    ed.survol = match (&ed.outil, &ed.glisse, p) {
        (Outil::Choisir, None, Some(p)) if ed.boite.is_none() => plus_proche(prises(&ed.doc, &types), p, rayon),
        (_, Some(g), _) => Some(g.id),
        _ => None,
    };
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
        ed.appui = curseur.map(|c| (c, false));
        match (&ed.outil, ed.survol, p) {
            // Sur un objet : il est choisi (avec la sélection, s'il en est) ; un glisser emmène la sélection.
            (Outil::Choisir, Some(id), Some(p)) if !maj => {
                if !ed.choisi(id) {
                    ed.selection = vec![id];
                }
                let depart: Vec<(Id, Lieu)> = ed.objets_choisis().iter().map(|o| (o.id, o.lieu)).collect();
                if let Some(q) = ed.doc.objet(id).and_then(|o| pos_de(o.lieu)) {
                    ed.glisse = Some(Glisse { id, decalage: p.vector_to(q), depart });
                }
            }
            // Maj + glisser ailleurs : un rectangle de sélection.
            (Outil::Choisir, None, _) if maj => ed.boite = curseur.map(|c| [c, c]),
            // Une construction : le premier élément d'une chaîne, si l'on glisse.
            (Outil::Poser(Detail::Construction { .. }), _, Some(_)) => {
                ed.chaine =
                    ed.placement.clone().map(|premier| Chaine { premier, centres: Vec::new(), elements: Vec::new() });
            }
            _ => {}
        }
    }
    if let (Some((debut, bouge)), Some(c)) = (ed.appui.as_mut(), curseur) {
        *bouge |= debut.distance(c) > GLISSER;
    }
    if boutons.pressed(MouseButton::Left) && ed.appui.is_some_and(|(_, bouge)| bouge) {
        // Glisser la sélection : elle suit le curseur ; un seul pas dans l'historique.
        if let (Some(g), Some(p)) = (&ed.glisse, p) {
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
                ed.appliquer(Some(&cle), t, |d| d.deplacer_plusieurs(&lieux));
            }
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
                        crate::constructions::valider_ligne(cat, &ch.premier, &centres, &voisins, &[], &terrain);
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
            match (ed.outil.clone(), p) {
                (Outil::Poser(d), Some(p)) => {
                    // Une construction se pose là où elle s'accroche, à son niveau et à son cap.
                    let (lieu, d, cap) = match (&d, &ed.placement) {
                        (Detail::Construction { .. }, Some(Placement { refus: Some(r), .. })) => {
                            ed.message = Some(((*r).to_owned(), true));
                            return;
                        }
                        (Detail::Construction { genre, .. }, Some(x)) => (
                            lieu_de(x.pos),
                            Detail::Construction { genre: genre.clone(), niveau: x.niveau },
                            degres_scenario(x.cap),
                        ),
                        _ => (lieu_de(p), d.clone(), degres_scenario(ed.cap_pose)),
                    };
                    ed.poser_objets(t, &[(lieu, cap, d)]);
                }
                // Maj + clic : l'objet entre dans la sélection ou en sort ; clic : lui seul ; ailleurs : plus rien.
                (Outil::Choisir, _) => match ed.survol {
                    Some(id) if maj => match ed.selection.iter().position(|s| *s == id) {
                        Some(k) => {
                            ed.selection.remove(k);
                        }
                        None => ed.selection.push(id),
                    },
                    Some(id) => ed.selection = vec![id],
                    None if !maj => ed.selection.clear(),
                    None => {}
                },
                _ => {}
            }
        }
    }
}

/// Numéro d'un modèle posé : stable tant que l'objet, son rang et son modèle ne changent
/// pas ; bit de poids fort mis, loin des numéros du serveur.
fn numero(cle: impl Hash) -> u32 {
    let mut h = DefaultHasher::new();
    cle.hash(&mut h);
    (h.finish() as u32) | 0x8000_0000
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
    (vehicules, jugement): (Res<VehiculesRes>, Res<Jugement>),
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
    let mut d = Dessin { v, relief, types: &types, vehicules: &vehicules, poses: &mut poses.0, gizmos: &mut gizmos };
    for o in ed.doc.objets() {
        // À bord : dans son navire, qui seul se dessine.
        if ed.doc.porteur(o).is_some() {
            continue;
        }
        let Some(p) = pos_de(o.lieu) else { continue };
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
        let x = vues.iter().find(|(id, _)| *id == o.id).and_then(|(_, x)| emprise(x.genre, x.pos, x.cap));
        d.objet(&(o.id.genre as u8, o.id.rang), p, cap_scenario(o.cap), &o.detail, x, couleur, choisi);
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

/// Ce qu'il faut pour dessiner un objet.
struct Dessin<'a, 'g, 'w, 's> {
    v: &'a crate::vue::Vue,
    relief: Option<&'a Terrain>,
    types: &'a Types,
    vehicules: &'a VehiculesRes,
    poses: &'a mut Vec<PoseVehicule>,
    gizmos: &'g mut Gizmos<'w, 's>,
}

impl Dessin<'_, '_, '_, '_> {
    fn sol(&self, p: Pos) -> Vec3 {
        sol(self.v, self.relief, p)
    }

    /// Un modèle prêt et visible (sur le relief) : son nom.
    fn modele(&self, m: Option<&String>) -> Option<String> {
        m.filter(|m| self.relief.is_some() && self.vehicules.a_modele(m)).cloned()
    }

    /// Contour d'une emprise, posé sur le sol.
    fn emprise(&mut self, e: &Emprise, couleur: Color) {
        let [ax, ay] = e.axe;
        let [l, w] = e.demi;
        let coin = |a: f32, b: f32| self.sol(e.centre.offset([a * ax - b * ay, a * ay + b * ax])) + Vec3::Z * 0.2;
        let coins = [coin(l, w), coin(-l, w), coin(-l, -w), coin(l, -w), coin(l, w)];
        self.gizmos.linestrip(coins, couleur);
    }

    /// Un objet du document au cap `cap` (1/256 de tour depuis l'est) ; `emprise` : celle d'une construction.
    #[allow(clippy::too_many_arguments)]
    fn objet(
        &mut self,
        cle: &impl Hash,
        p: Pos,
        cap: u8,
        detail: &Detail,
        emprise: Option<Emprise>,
        couleur: Color,
        choisi: bool,
    ) {
        let c = self.sol(p);
        // Taille minimale à l'écran : quelques pixels.
        let px = self.v.echelle;
        let radians = f32::from(cap) / 256.0 * std::f32::consts::TAU;
        let (sa, ca) = radians.sin_cos();
        let tourne = |x: f32, y: f32| Vec3::new(x * ca - y * sa, x * sa + y * ca, 0.0);
        match detail {
            Detail::Groupe { membres, rayon_degage, .. } => {
                let places = membres_places(self.types, p, membres, cap);
                for (k, (m, q)) in membres.iter().zip(&places).enumerate() {
                    let pied = self.sol(*q);
                    let t = self.types.unites.get(m);
                    if let Some(modele) = self.modele(t.and_then(|t| t.modele.as_ref())) {
                        self.poses.push(PoseVehicule {
                            numero: numero((cle, k, &modele)),
                            modele,
                            centre: pied,
                            cap: radians,
                            echelle: 1.0,
                            vol: None,
                            tourelle: None,
                            site: t.filter(|t| t.artillerie).map(|_| SITE_ROUTE),
                            orientation: None,
                        });
                    } else if let Some(t) = t.filter(|t| t.vehicule) {
                        // Gabarit au sol, au cap du groupe (comme au déploiement).
                        let [l, w] = t.gabarit.map(|x| x.max(4.0 * px) / 2.0);
                        let coins = [[l, w], [-l, w], [-l, -w], [l, -w], [l, w]];
                        self.gizmos.linestrip(coins.map(|[x, y]| pied + tourne(x, y)), couleur);
                        self.gizmos.line(pied, pied + tourne(l * 1.4, 0.0), couleur);
                    } else {
                        self.gizmos
                            .circle(Isometry3d::from_translation(pied), (3.0 * px).max(0.5), couleur)
                            .resolution(10);
                    }
                }
                // Centre du groupe : une croix ; choisi, l'enveloppe et le rayon dégagé.
                let r = (4.0 * px).max(1.0);
                self.gizmos.line(c - Vec3::X * r, c + Vec3::X * r, couleur);
                self.gizmos.line(c - Vec3::Y * r, c + Vec3::Y * r, couleur);
                if choisi {
                    let e = places.iter().map(|q| q.distance(p)).fold(0.0f32, f32::max) + 4.0;
                    self.gizmos.circle(Isometry3d::from_translation(c), e, couleur).resolution(32);
                    let degage = rayon_degage.unwrap_or(50.0) as f32;
                    self.gizmos
                        .circle(Isometry3d::from_translation(c), degage, couleur.with_alpha(0.35))
                        .resolution(64);
                }
            }
            Detail::Aeronef { genre, .. } => {
                let t = self.types.aeronefs.get(genre);
                if let Some(modele) = self.modele(t.and_then(|t| t.modele.as_ref())) {
                    self.poses.push(PoseVehicule {
                        numero: numero((cle, &modele)),
                        modele,
                        centre: c,
                        cap: radians,
                        echelle: 1.0,
                        vol: Some((PhaseVol::Pose, Mouvement::default())),
                        tourelle: None,
                        site: None,
                        orientation: None,
                    });
                } else {
                    let r = (6.0 * px).max(7.0);
                    self.gizmos.circle(Isometry3d::from_translation(c), r, couleur).resolution(24);
                    self.gizmos.line(c, c + tourne(r * 1.6, 0.0), couleur);
                }
                if choisi {
                    self.gizmos.circle(Isometry3d::from_translation(c), (8.0 * px).max(10.0), couleur).resolution(32);
                }
            }
            Detail::Construction { .. } => {
                // Le modèle est dessiné par le client (PosesConstructions) ; ici, le contour,
                // visible aussi de loin, et le sens de l'axe.
                if let Some(e) = emprise {
                    self.emprise(&e, couleur);
                    if choisi {
                        let [l, _] = e.demi;
                        self.gizmos.line(c + Vec3::Z * 0.2, c + Vec3::Z * 0.2 + tourne(l + 1.0, 0.0), couleur);
                    }
                } else {
                    let r = (4.0 * px).max(1.0);
                    self.gizmos.line(c - tourne(r, r), c + tourne(r, r), couleur);
                    self.gizmos.line(c - tourne(r, -r), c + tourne(r, -r), couleur);
                }
            }
            Detail::Navire { genre, .. } => {
                // À flot, au niveau de la mer dessinée, comme au jeu : le modèle, sinon la coque.
                let t = self.types.navires.get(genre);
                let (longueur, largeur) = t.map_or((20.0, 6.0), |t| (t.longueur, t.largeur));
                if let Some(modele) = self.modele(t.and_then(|t| t.modele.as_ref())) {
                    self.poses.push(PoseVehicule {
                        numero: numero((cle, &modele)),
                        modele,
                        centre: c,
                        cap: radians,
                        echelle: 1.0,
                        vol: None,
                        tourelle: None,
                        site: None,
                        orientation: None,
                    });
                }
                let (l, b) = ((longueur / 2.0).max(4.0 * px), (largeur / 2.0).max(2.0 * px));
                let coque = [(l, 0.0), (l * 0.7, b), (-l, b), (-l, -b), (l * 0.7, -b), (l, 0.0)];
                self.gizmos.linestrip(coque.map(|(x, y)| c + tourne(x, y)), couleur);
                if choisi {
                    self.gizmos.circle(Isometry3d::from_translation(c), l.max(10.0) * 1.1, couleur).resolution(48);
                }
            }
            Detail::Depot { rayon, .. } => {
                let r = (5.0 * px).max(3.0);
                let coins = [[r, r], [-r, r], [-r, -r], [r, -r], [r, r]];
                self.gizmos.linestrip(coins.map(|[x, y]| c + Vec3::new(x, y, 0.0)), couleur);
                let alpha = if choisi { 0.8 } else { 0.35 };
                self.gizmos
                    .circle(Isometry3d::from_translation(c), *rayon as f32, couleur.with_alpha(alpha))
                    .resolution(64);
            }
        }
    }
}

/// Bord d'un rectangle de tiles, posé sur le sol tous les 100 m.
fn rectangle(v: &crate::vue::Vue, relief: Option<&Terrain>, r: &Rectangle, couleur: Color, gizmos: &mut Gizmos) {
    if v.zone() != r.zone {
        return;
    }
    let (x0, x1) = (f64::from(r.x[0]) * 1000.0, f64::from(r.x[1] + 1) * 1000.0);
    let (y0, y1) = (f64::from(r.y[0]) * 1000.0, f64::from(r.y[1] + 1) * 1000.0);
    let coins = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)];
    let mut points = Vec::new();
    for w in coins.windows(2) {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        let n = (((bx - ax).abs() + (by - ay).abs()) / 100.0).ceil().max(1.0) as usize;
        for k in 0..n {
            let f = k as f64 / n as f64;
            let l = Lieu { zone: r.zone, x: ax + (bx - ax) * f, y: ay + (by - ay) * f };
            if let Some(p) = pos_de(l) {
                points.push(sol(v, relief, p));
            }
        }
    }
    if let Some(&premier) = points.first() {
        points.push(premier);
    }
    gizmos.linestrip(points, couleur);
}

/// Ce que l'interface demande, appliqué après son dessin.
enum Action {
    Choisir(Id),
    Centrer(Lieu),
    Outil(Outil),
    Modifier(Id, Detail, String),
    Deplacer(Id, Lieu, String),
    /// Donner un cap (degrés) à un objet.
    Orienter(Id, f64, String),
    /// R (1) ou Maj+R (-1) : tourner l'objet choisi, ou celui qu'on pose.
    Tourner(i8),
    /// Ajouter un objet à la sélection, ou l'en retirer (Maj + clic dans la liste).
    Basculer(Id),
    ToutChoisir,
    /// Supprimer, dupliquer, copier, couper les objets choisis ; coller sous le curseur.
    Supprimer,
    Dupliquer,
    Copier,
    Couper,
    Coller,
    Enregistrer(bool),
    Recharger,
    Annuler,
    Retablir,
    FermerConflit,
    /// Retour au menu principal (`true` : sans enregistrer les modifications).
    Menu(bool),
    FermerQuitter,
}

/// Panneaux : barre du haut, palette à gauche, objets et propriétés à droite, aide en bas.
#[allow(clippy::too_many_arguments)]
fn interface(
    mut contexts: EguiContexts,
    mut ed: ResMut<Edition>,
    types: Res<Types>,
    state: Res<StateRes>,
    mut externe: ResMut<InterfaceExterne>,
    mut vue: ResMut<VueRes>,
    temps: Res<Time>,
    mut heure: ResMut<HeureImposee>,
    (terrain, fenetres, cameras): (Res<Terrain>, Query<&Window>, Query<(&Camera, &GlobalTransform)>),
    jugement: Res<Jugement>,
    mut sortie: MessageWriter<AppExit>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let mut actions = Vec::new();
    raccourcis(ctx, &ed, &mut actions);
    let refusees = &jugement.refusees;
    // Racine des panneaux : tout l'écran, sur la couche du fond.
    let racine = egui::UiBuilder::new().layer_id(egui::LayerId::background()).max_rect(ctx.viewport_rect());
    let mut ui = egui::Ui::new(ctx.clone(), "racine".into(), racine);
    // Heure du serveur dans le territoire de la vue : celle que le curseur montre sans heure imposée.
    let maintenant = vue.0.as_ref().map(|v| v.centre.tile.zone()).zip(state.0.heure(0.0));
    let panneaux = [
        barre(&mut ui, &ed, &state, (&mut heure, maintenant), &mut actions),
        aide(&mut ui, &ed),
        palette(&mut ui, &mut ed, &types, &mut actions),
        objets(&mut ui, &ed, &types, refusees, &mut actions),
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
    if let Some([a, b]) = ed.boite {
        let r = egui::Rect::from_two_pos(egui::pos2(a.x, a.y), egui::pos2(b.x, b.y));
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, "boite".into()));
        p.rect_filled(r, 0.0, egui::Color32::from_rgba_unmultiplied(0x86, 0xa3, 0xc9, 30));
        p.rect_stroke(
            r,
            0.0,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(0x86, 0xa3, 0xc9)),
            egui::StrokeKind::Inside,
        );
    }
    // Un champ de saisie, ou Ctrl enfoncé (Ctrl+S, Ctrl+D…) : les lettres ne bougent pas la caméra.
    let clavier = ctx.egui_wants_keyboard_input() || ctx.input(|i| i.modifiers.command);
    if externe.souris != souris || externe.clavier != clavier {
        *externe = InterfaceExterne { souris, clavier };
    }
    let t = temps.elapsed_secs_f64();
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
                if let (Some(v), Some(p)) = (&mut vue.0, pos_de(l)) {
                    v.centre = p;
                    v.echelle = v.echelle.min(0.6);
                }
            }
            Action::Outil(o) => {
                ed.outil = o;
                ed.selection.clear();
            }
            Action::Modifier(id, d, cle) => {
                ed.appliquer(Some(&cle), t, |doc| doc.modifier(id, &d));
            }
            Action::Deplacer(id, l, cle) => {
                ed.appliquer(Some(&cle), t, |doc| doc.deplacer(id, l));
            }
            Action::Orienter(id, cap, cle) => {
                ed.appliquer(Some(&cle), t, |doc| doc.tourner(id, cap));
            }
            Action::Tourner(sens) => {
                // R : un seizième de tour dans le sens direct (comme au jeu), Maj+R en arrière.
                let tourner = |cap: u8, pas: u8| if sens > 0 { cap.wrapping_add(pas) } else { cap.wrapping_sub(pas) };
                match (&ed.outil, ed.seul()) {
                    (Outil::Poser(_), _) => {
                        // Accrochée sur le côté d'une voisine : un quart de tour depuis l'orientation montrée.
                        ed.cap_pose = match &ed.placement {
                            Some(x) if matches!(x.accroche, Accroche::Cote(_)) => tourner(x.cap, QUART),
                            _ => tourner(ed.cap_pose, PAS_ROTATION),
                        };
                    }
                    (Outil::Choisir, Some(id)) if id.genre.a_un_cap() => {
                        let Some(o) = ed.doc.objet(id) else { continue };
                        let cap = degres_scenario(tourner(cap_scenario(o.cap), PAS_ROTATION));
                        ed.appliquer(None, t, |doc| doc.tourner(id, cap));
                    }
                    // Plusieurs : la sélection tourne d'un bloc autour de son centre.
                    (Outil::Choisir, None) if ed.selection.len() > 1 => {
                        let objets: Vec<Objet> = ed.objets_choisis().into_iter().cloned().collect();
                        let lieux: Vec<Lieu> = objets.iter().map(|o| o.lieu).collect();
                        let Some(c) = centre(&lieux) else { continue };
                        let degres = -f64::from(sens) * f64::from(PAS_ROTATION) * 360.0 / 256.0;
                        ed.appliquer(None, t, |doc| {
                            for o in objets.iter().filter(|o| o.lieu.zone == c.zone) {
                                doc.deplacer(o.id, tourner_autour(o.lieu, c, degres))?;
                                if o.id.genre.a_un_cap() {
                                    doc.tourner(o.id, degres_scenario(tourner(cap_scenario(o.cap), PAS_ROTATION)))?;
                                }
                            }
                            Ok(())
                        });
                    }
                    _ => {}
                }
            }
            Action::Supprimer => ed.supprimer_choisis(t),
            Action::Dupliquer => {
                let copies = copier(&ed.objets_choisis());
                let lieux: Vec<Lieu> = ed.objets_choisis().iter().map(|o| o.lieu).collect();
                if let Some(c) = centre(&lieux) {
                    let ailleurs = Lieu { x: c.x + f64::from(DECALAGE_DOUBLE), ..c };
                    ed.poser_objets(t, &coller(&copies, ailleurs));
                }
            }
            Action::Copier => {
                let copies = copier(&ed.objets_choisis());
                if !copies.is_empty() {
                    ed.message = Some((format!("{} objet(s) copié(s)", copies.len()), false));
                    ed.presse_papiers = copies;
                }
            }
            Action::Couper => {
                let copies = copier(&ed.objets_choisis());
                if !copies.is_empty() {
                    ed.message = Some((format!("{} objet(s) coupé(s)", copies.len()), false));
                    ed.presse_papiers = copies;
                    ed.supprimer_choisis(t);
                }
            }
            Action::Coller => {
                // Sous le curseur, sinon au centre de la vue.
                let ici = ed.curseur.or(vue.0.as_ref().map(|v| v.centre)).map(lieu_de);
                if let (Some(ici), false) = (ici, ed.presse_papiers.is_empty()) {
                    let objets = coller(&ed.presse_papiers, ici);
                    let n = ed.poser_objets(t, &objets);
                    ed.message = Some((format!("{n} objet(s) collé(s)"), false));
                }
            }
            Action::Enregistrer(forcer) => ed.enregistrer(forcer, refusees.len()),
            Action::Recharger => ed.recharger(),
            Action::Annuler => ed.annuler(),
            Action::Retablir => ed.retablir(),
            Action::FermerConflit => ed.conflit = None,
            Action::Menu(forcer) => {
                if ed.modifie() && !forcer {
                    ed.quitter = true;
                } else {
                    crate::app::relancer(&crate::lancement::Relance::vers_menu(None), &mut sortie);
                }
            }
            Action::FermerQuitter => ed.quitter = false,
        }
    }
    Ok(())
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

fn barre(
    racine: &mut egui::Ui,
    ed: &Edition,
    state: &StateRes,
    (heure, maintenant): (&mut HeureImposee, Option<(u8, i64)>),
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
fn curseur_heure(ui: &mut egui::Ui, heure: &mut HeureImposee, serveur: f32) {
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
        heure.0 = Some(h);
    }
    if ui
        .add_enabled(heure.0.is_some(), egui::Button::new("Heure du serveur"))
        .on_hover_text("Reprendre l'heure réelle de la partie")
        .clicked()
    {
        heure.0 = None;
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
                        let d = Detail::Groupe { membres: vec![id.clone()], rayon_degage: None, a_bord: None };
                        item(ui, d, &t.nom, id);
                    }
                });
            }
            egui::CollapsingHeader::new("Aéronefs").default_open(true).show(ui, |ui| {
                for (id, t) in types.aeronefs.iter().filter(|(id, t)| garde(id, &t.nom)) {
                    item(ui, Detail::Aeronef { genre: id.clone(), carburant: None }, &t.nom, id);
                }
            });
            egui::CollapsingHeader::new("Navires").default_open(true).show(ui, |ui| {
                for (id, t) in types.navires.iter().filter(|(id, t)| garde(id, &t.nom)) {
                    item(ui, Detail::Navire { genre: id.clone(), nom: None, a_bord: None }, &t.nom, id);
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
        ui.separator();
        match (ed.seul().and_then(|id| ed.doc.objet(id)), ed.selection.len()) {
            (Some(o), _) => proprietes(ui, &ed.doc, o, types, refusees.get(&o.id).copied(), actions),
            (None, 0) => {
                ui.weak("Aucun objet choisi.");
            }
            (None, n) => plusieurs(ui, ed, n, refusees, actions),
        }
    });
    r.response.rect
}

/// Propriétés de l'objet choisi, modifiables.
fn proprietes(
    ui: &mut egui::Ui,
    doc: &Document,
    o: &Objet,
    types: &Types,
    refus: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let id = o.id;
    ui.heading(types.nom(o));
    let alerte = egui::Color32::from_rgb(0xff, 0x9a, 0x85);
    for i in types.inconnus(o) {
        ui.colored_label(alerte, format!("⚠ inconnu du catalogue du serveur : {i}"));
    }
    if let Some(r) = refus {
        ui.colored_label(alerte, format!("⚠ le serveur la refusera au démarrage : {r}"));
    }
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
    ui.separator();
    let mut d = o.detail.clone();
    let mut change = false;
    match &mut d {
        Detail::Groupe { membres, rayon_degage, a_bord } => {
            change |= choisir_porteur(ui, doc, o, types, a_bord, "À terre");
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
            let mut defini = rayon_degage.is_some();
            let mut r = rayon_degage.unwrap_or(50.0);
            ui.horizontal(|ui| {
                change |= ui.checkbox(&mut defini, "Rayon dégagé (m)").changed();
                change |= ui.add_enabled(defini, egui::DragValue::new(&mut r).range(0.0..=1000.0).speed(1.0)).changed();
            });
            *rayon_degage = defini.then_some(r);
        }
        Detail::Aeronef { genre, carburant } => {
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
        }
        Detail::Construction { genre, niveau } => {
            egui::ComboBox::from_label("Type")
                .selected_text(types.constructions.get(genre.as_str()).map_or(genre.as_str(), |t| t.nom.as_str()))
                .show_ui(ui, |ui| {
                    for (cid, t) in &types.constructions {
                        change |= ui.selectable_value(genre, cid.clone(), &t.nom).changed();
                    }
                });
            let max = types.constructions.get(genre.as_str()).map_or(0, |t| t.niveaux.saturating_sub(1));
            ui.horizontal(|ui| {
                ui.label("Niveau")
                    .on_hover_text("0 au sol ; 1 sur un élément du même type, au même centre et au même cap");
                change |= ui.add(egui::DragValue::new(niveau).range(0..=max)).changed();
            });
        }
        Detail::Navire { genre, nom, a_bord } => {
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
            let mut saisie: String =
                ui.data_mut(|d| d.get_temp(cle)).unwrap_or_else(|| nom.clone().unwrap_or_default());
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
        }
        Detail::Depot { rayon, stocks } => {
            ui.label("Sans modèle : un point, un rayon, des stocks.");
            ui.horizontal(|ui| {
                ui.label("Rayon (m)");
                change |= ui.add(egui::DragValue::new(rayon).range(0.0..=5000.0).speed(1.0)).changed();
            });
            ui.label("Stocks");
            let mut retirer = None;
            egui::Grid::new("stocks").num_columns(3).show(ui, |ui| {
                for (k, (r, q)) in stocks.iter_mut().enumerate() {
                    if ui.small_button("✕").clicked() {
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
            egui::ComboBox::from_id_salt("ajouter-stock").selected_text("Ajouter une ressource…").show_ui(ui, |ui| {
                for (rid, nom) in libres {
                    if ui.selectable_label(false, nom).on_hover_text(rid.as_str()).clicked() {
                        stocks.push((rid.clone(), 0.0));
                        change = true;
                    }
                }
            });
        }
    }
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

/// Le navire à bord duquel est l'objet `o` : `libre` (à terre, à flot) ou un navire nommé
/// qui peut le porter (pour une embarcation : un navire à radier, avant elle). Rend vrai
/// s'il a changé.
fn choisir_porteur(
    ui: &mut egui::Ui,
    doc: &Document,
    o: &Objet,
    types: &Types,
    a_bord: &mut Option<String>,
    libre: &str,
) -> bool {
    let embarcation = o.id.genre == Genre::Navire;
    let porteurs: Vec<(&str, String)> = doc
        .objets()
        .iter()
        .filter(|n| n.id != o.id)
        .filter(|n| !embarcation || n.id.rang < o.id.rang)
        .filter_map(|n| match &n.detail {
            Detail::Navire { genre, nom: Some(nom), .. }
                if !embarcation || types.navires.get(genre).is_some_and(|t| t.radier) =>
            {
                Some((nom.as_str(), types.nom(n)))
            }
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
                    "Clic : choisir · Maj+clic : ajouter, retirer · Maj+glisser : rectangle · Glisser un objet : déplacer la sélection · R, Maj+R : tourner · Glisser ailleurs : la carte · Suppr · Ctrl+C, X, V : copier, couper, coller · Ctrl+D : dupliquer · Ctrl+A : tout · Ctrl+Z, Ctrl+Maj+Z · Ctrl+S"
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
        ui.label("Le scénario a changé depuis le dernier enregistrement.");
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
