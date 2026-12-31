//! Alertes communes dans le HUD (D-04) : la liste du serveur (`Alertes`), la même
//! pour tous, en haut à droite : genre, unité, depuis quand. Comme une console
//! de supervision : ce qui presse d'abord ([`Priorite`]), puis le plus récent ; une alerte
//! critique le dit en toutes lettres, pas par la seule couleur (C-08). Un clic choisit l'unité et
//! la caméra la suit, ou va au lieu de l'alerte. Pas de résumé du front (D-04).
//!
//! Elles sont dans la colonne du haut à droite ; ses listes s'arrêtent au-dessus de ce qui monte
//! du bas de l'écran (minicarte, panneaux, menus de la barre) : autant de lignes que la place en
//! laisse, les autres comptées.
//!
//! **Journal des alertes** (accessibilité, C-08) : chaque alerte vue depuis l'arrivée dans
//! la partie, avec son heure de début et de fin, à relire à son rythme (bouton « Journal »
//! de la barre du bas ou F5), page par page ; comme le journal d'une console de supervision. Ouvert,
//! il prend la place de la liste des alertes en cours (il les montre aussi, « en cours »).
//! Gardé en mémoire le temps de la partie.

use std::cmp::Reverse;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::TypeLieu;
use beta1_common::communes::Communes;
use beta1_common::geo::Pos;
use beta1_common::protocol::{AlerteVue, EpaveVue, GenreAlerte, Priorite, RaisonPerdu, RefusVol, TICKS_PER_SECOND};

use super::{BANDEAU, BARRE, Suivi, Toast, panneau};
use crate::app::{SelectionRes, StateRes};
use crate::carte_lieux::CarteLieux;
use crate::charte::*;
use crate::communes::CommunesRes;
use crate::state::ClientState;
use crate::textes::Textes;

/// Alertes affichées au plus ; les autres sont comptées.
const MAX_LIGNES: usize = 6;
/// Entrées gardées au plus dans le journal (les plus anciennes partent).
const JOURNAL_MAX: usize = 500;
/// Entrées par page du journal, au plus.
const PAR_PAGE: usize = 10;
/// Écart entre deux colonnes, et marge au-dessus de ce qui monte du bas (px).
const MARGE: f32 = 12.0;
/// Écart entre deux lignes d'une liste (px).
const ECART: f32 = 3.0;

/// Pied du journal (pages, fermer).
#[derive(Component)]
pub(super) struct PiedJournal;

/// Lignes qui tiennent dans la colonne des alertes : alertes en cours, entrées par page du
/// journal ; mesurées sur la mise en page de l'image d'avant.
#[derive(Resource)]
pub struct Place {
    alertes: usize,
    journal: usize,
}

impl Default for Place {
    fn default() -> Place {
        Place { alertes: MAX_LIGNES, journal: PAR_PAGE }
    }
}
/// Panneau des alertes.
#[derive(Component)]
pub(super) struct PanneauAlertes;
/// Contenu du panneau.
#[derive(Component)]
pub(super) struct ListeAlertes;
/// Une alerte : où mène son clic.
#[derive(Component)]
pub(super) struct BoutonAlerte(Vers);

/// Où mène le clic sur une alerte, ou sur un endroit où il reste d'une ressource ([`super::recherche`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Vers {
    /// À une unité : choisie, la caméra la suit.
    Unite(u32),
    /// À un lieu : la vue y va.
    Lieu(Pos),
}

/// Ce qui change quand un clic mène quelque part.
#[derive(SystemParam)]
pub(super) struct Aller<'w> {
    vue: Res<'w, crate::app::VueRes>,
    suivi: ResMut<'w, Suivi>,
    choisir: MessageWriter<'w, crate::app::Choisir>,
    viser: MessageWriter<'w, crate::app::Viser>,
}

impl Aller<'_> {
    /// Y mène.
    pub(super) fn vers(&mut self, v: Vers) {
        match v {
            Vers::Lieu(p) if self.vue.0.is_some() => {
                self.suivi.0 = None;
                self.viser.write(crate::app::Viser::centre(p));
            }
            Vers::Lieu(_) => {}
            Vers::Unite(n) => {
                self.choisir.write(crate::app::Choisir { unites: [n].into(), oublier_edifice: false });
                self.suivi.0 = Some(vec![n]);
            }
        }
    }
}

/// Une alerte vue : son début et, une fois réglée, sa fin.
#[derive(Debug, Clone, PartialEq)]
pub struct Entree {
    pub unite: u32,
    pub genre: GenreAlerte,
    pub pos: Pos,
    /// Tick de début (celui du serveur), et de fin quand l'alerte a quitté la liste.
    pub depuis: u64,
    pub fin: Option<u64>,
    /// Ce qu'elle dit, dès qu'on sait nommer ce qu'elle vise : une fois morte, une unité n'a plus de nom.
    mots: Option<String>,
}

/// Journal des alertes de la partie, les plus anciennes d'abord.
#[derive(Resource, Default)]
pub struct Journal {
    pub entrees: Vec<Entree>,
    pub ouvert: bool,
    page: usize,
}

impl Journal {
    /// Note les alertes nouvelles de la liste `alertes` reçue au tick `tick`, et la fin de
    /// celles qui l'ont quittée ; vrai si le journal a changé.
    pub fn noter(&mut self, alertes: &[AlerteVue], tick: u64) -> bool {
        let mut change = false;
        for e in self.entrees.iter_mut().filter(|e| e.fin.is_none()) {
            if !alertes.iter().any(|a| (a.unite, a.genre, a.depuis) == (e.unite, e.genre, e.depuis)) {
                e.fin = Some(tick);
                change = true;
            }
        }
        for a in alertes {
            let vue = self.entrees.iter().rev().any(|e| (e.unite, e.genre, e.depuis) == (a.unite, a.genre, a.depuis));
            if !vue {
                let AlerteVue { unite, genre, pos, depuis } = *a;
                self.entrees.push(Entree { unite, genre, pos, depuis, fin: None, mots: None });
                change = true;
            }
        }
        if self.entrees.len() > JOURNAL_MAX {
            let trop = self.entrees.len() - JOURNAL_MAX;
            self.entrees.drain(..trop);
        }
        change
    }

    /// Retient ce que disent les alertes en cours, une fois pour toutes, dès que `nomme` le sait.
    fn nommer(&mut self, nomme: impl Fn(&Entree) -> Option<String>) {
        for e in self.entrees.iter_mut().filter(|e| e.fin.is_none() && e.mots.is_none()) {
            e.mots = nomme(e);
        }
    }

    /// Entrées de la page `page` (`par_page` par page), les plus récentes d'abord, et le
    /// nombre de pages.
    pub fn page(&self, page: usize, par_page: usize) -> (Vec<&Entree>, usize) {
        let par_page = par_page.max(1);
        let pages = self.entrees.len().div_ceil(par_page).max(1);
        let page = page.min(pages - 1);
        (self.entrees.iter().rev().skip(page * par_page).take(par_page).collect(), pages)
    }
}

/// Page du journal affichée : page, nombre de pages, lignes (texte, fin).
type PageFaite = (usize, usize, Vec<(String, String)>);

/// Bouton « Journal » du bandeau.
#[derive(Component)]
pub struct BoutonJournal;
/// Panneau du journal et son contenu.
#[derive(Component)]
pub(super) struct PanneauJournal;
#[derive(Component)]
pub(super) struct ListeJournal;
/// Ce qui se clique dans le journal : une entrée (son rang), une page, fermer.
#[derive(Component, Clone, Copy)]
pub(super) enum ClicJournal {
    Entree(usize),
    Page(bool),
    Fermer,
}

/// Genre en mots.
pub fn genre(g: GenreAlerte) -> &'static str {
    match g {
        GenreAlerte::MunitionsBasses => "Munitions basses",
        GenreAlerte::CarburantBas => "Carburant bas",
        GenreAlerte::PisteBloquee => "Piste bloquée",
        GenreAlerte::BlesseGrave => "Blessé grave",
        GenreAlerte::BlessePsychique => "Blessé psychique",
        GenreAlerte::Debandade => "Débandade",
        GenreAlerte::Releve => "Relève",
        GenreAlerte::Malade => "Malade",
        GenreAlerte::Vivres => "Faim, soif",
        GenreAlerte::Attaquee => "Unité attaquée",
        GenreAlerte::FeuRetenu => "Attaquée, cessez-le-feu en vigueur",
        GenreAlerte::ChantierBloque => "Chantier bloqué",
        GenreAlerte::ConstructionAttaquee => "Construction attaquée",
        GenreAlerte::ConstructionDetruite => "Construction détruite",
        GenreAlerte::ConstructionEnFeu => "Construction en feu",
        GenreAlerte::DepotEnFeu => "Dépôt en feu",
        GenreAlerte::FossePleine => "Fosse commune pleine",
        GenreAlerte::VehiculeImmobilise => "Véhicule immobilisé",
        GenreAlerte::NavireAvarie => "Navire avarié ou hors de combat",
        GenreAlerte::Maree => "Pris par la marée",
        GenreAlerte::Incendie => "Pris par le feu",
        GenreAlerte::Fumee => "Dans une fumée irrespirable",
        GenreAlerte::PontDetruit => "Pont détruit",
        GenreAlerte::Vote => "Vote ouvert",
        GenreAlerte::ExplosionNucleaire => "Explosion nucléaire",
        GenreAlerte::ColonieMenacee => "Colonie menacée",
        GenreAlerte::ColonieAffamee => "Colonie affamée",
        GenreAlerte::ColonieMalade => "Maladies dans une colonie",
        GenreAlerte::PocheABout => "Survivants à bout de vivres",
        GenreAlerte::InstructionFinie => "Instruction finie",
        GenreAlerte::CentraleEnMarche => "Centrale en marche",
        GenreAlerte::LieuSansCourant => "Lieu sans courant",
        GenreAlerte::UsineArretee => "Usine arrêtée, matières à livrer",
        GenreAlerte::EnginNeuf => "Engin neuf sorti d'usine",
        GenreAlerte::EnginEnAttente => "Engin neuf en attente, d'équipage ou de place",
        GenreAlerte::Arrivage => "Arrivage",
        GenreAlerte::FinDeTraversee => "Traversée finie",
        GenreAlerte::TraverseeSansCarburant => "Pas de quoi traverser, plein à faire",
        GenreAlerte::Rapatriement => "Blessés de guerre rapatriés",
        GenreAlerte::TrainArrete => "Train arrêté",
        GenreAlerte::GroupeASec => "À sec, carburant à livrer",
        GenreAlerte::PlafondBas => "Nuages trop bas, il attend",
        GenreAlerte::MerForte => "Mer trop forte, il attend",
        GenreAlerte::NavirePlein => "Navire plein, des unités attendent à terre",
        GenreAlerte::ColonsEnAttente => "Colons en attente, d'un port repris ou d'un logement",
        GenreAlerte::EquipageEjecte => "Équipage éjecté, à récupérer",
        GenreAlerte::EntretienDu => "Entretien dû",
        GenreAlerte::AeronefAvarie => "Aéronef avarié ou détruit",
        GenreAlerte::CommuneSure => "Commune sûre",
        GenreAlerte::HordeTropForte => "Horde trop nombreuse",
    }
}

/// Types des lieux que vise un genre d'alerte qui n'en dit que la place.
fn type_vise(g: GenreAlerte) -> Option<fn(&TypeLieu) -> bool> {
    match g {
        GenreAlerte::LieuSansCourant => Some(|t| t.groupes.is_some()),
        GenreAlerte::UsineArretee | GenreAlerte::EnginNeuf | GenreAlerte::EnginEnAttente => {
            Some(|t| !t.recettes.is_empty())
        }
        GenreAlerte::Arrivage => Some(|t| t.arrivages.is_some()),
        _ => None,
    }
}

/// Où mène le clic sur l'alerte `genre` de `n`, apparue en `pos`.
fn vers(genre: GenreAlerte, n: u32, pos: Pos) -> Vers {
    if genre.d_unite() { Vers::Unite(n) } else { Vers::Lieu(pos) }
}

/// D'où viennent les noms de ce que vise une alerte.
#[derive(Clone, Copy, Default)]
struct Noms<'a> {
    textes: Option<&'a Textes>,
    communes: Option<&'a Communes>,
    lieux: Option<&'a CarteLieux>,
}

/// Les communes et les lieux de la carte, au jeu.
type Carte<'w> = (Option<Res<'w, CommunesRes>>, Option<Res<'w, CarteLieux>>);

impl<'a> Noms<'a> {
    fn new(sel: &'a SelectionRes, (communes, lieux): &'a Carte) -> Noms<'a> {
        Noms {
            textes: sel.textes.as_ref(),
            communes: communes.as_ref().and_then(|c| c.lues()),
            lieux: lieux.as_deref(),
        }
    }
}

/// Nom de l'unité ou de la construction `n` que vise une alerte `g`, tant qu'on la connaît ; une construction, même
/// disparue il y a peu.
fn nom_vise(s: &ClientState, textes: Option<&Textes>, (g, n): (GenreAlerte, u32)) -> Option<String> {
    let textes = textes?;
    if g.de_construction() {
        let debout = s.constructions.values().flatten().find(|c| c.numero == n).map(|c| c.genre);
        let genre = debout.or_else(|| s.disparues.get(&n).copied())?;
        return Some(textes.nom_construction(s.catalogue.as_ref()?, genre));
    }
    if g.d_unite() { s.nom_de(textes, n) } else { None }
}

/// L'alerte en mots : son genre, puis ce qu'elle vise, le type de l'unité ou de la construction (son
/// numéro si on ne le connaît pas, ou plus), le numéro du vote, la commune d'une colonie ou d'un ordre de sécuriser, le nom d'une poche,
/// d'une centrale ou d'un lieu, celui-ci d'après sa place.
fn en_mots(s: &ClientState, Noms { textes, communes, lieux }: Noms, (g, n, pos): (GenreAlerte, u32, Pos)) -> String {
    let vise = if g.de_construction() {
        nom_vise(s, textes, (g, n)).unwrap_or_else(|| format!("n° {n}"))
    } else if g.d_unite() {
        nom_vise(s, textes, (g, n)).unwrap_or_else(|| format!("unité {n}"))
    } else if g == GenreAlerte::Vote {
        format!("n° {n}")
    } else if let (
        GenreAlerte::ColonieMenacee
        | GenreAlerte::ColonieAffamee
        | GenreAlerte::ColonieMalade
        | GenreAlerte::CommuneSure
        | GenreAlerte::HordeTropForte,
        Some(c),
    ) = (g, communes.and_then(|c| c.commune(n)))
    {
        c.nom.clone()
    } else if let (GenreAlerte::PocheABout, Some(p)) = (g, s.scenario().and_then(|x| x.poches.get(n as usize))) {
        p.site.nom.clone()
    } else if let (GenreAlerte::CentraleEnMarche, Some(c)) = (g, communes.and_then(|c| c.centrales().get(n as usize))) {
        c.nom.clone()
    } else if let Some(nom) = type_vise(g).and_then(|t| lieux?.nom_en(s, pos, t)) {
        nom.to_owned()
    } else {
        return genre(g).to_owned();
    };
    format!("{} · {vise}", genre(g))
}

/// Dit au joueur qu'un de ses ordres n'a pas été pris, et pourquoi (H-02).
pub(super) fn dire_perdu(mut lus: MessageReader<crate::app::OrdrePerdu>, mut toast: ResMut<Toast>) {
    let Some(crate::app::OrdrePerdu(raison)) = lus.read().last() else { return };
    let texte = match raison {
        RaisonPerdu::Debit => "Ordre refusé : trop d'ordres à la fois, réessayez dans quelques secondes",
        RaisonPerdu::Charge => "Ordre refusé : le serveur en reçoit trop, réessayez dans quelques secondes",
    };
    toast.montrer(texte.to_owned());
}

/// Temps pendant lequel les refus d'un même ordre se réunissent en une annonce (s) : ils n'arrivent pas tous du même coup.
const REUNION: f32 = 2.0;

/// Dit au joueur quels aéronefs n'exécutent pas son ordre, et pourquoi (B-07).
pub(super) fn dire_vols(
    mut lus: MessageReader<crate::app::VolsRefuses>,
    (state, sel, temps): (Res<StateRes>, Res<SelectionRes>, Res<Time>),
    mut recents: Local<Vec<(f32, (u32, RefusVol))>>,
    mut toast: ResMut<Toast>,
) {
    if lus.is_empty() {
        return;
    }
    let maintenant = temps.elapsed_secs();
    recents.retain(|x| maintenant - x.0 < REUNION);
    recents.extend(lus.read().flat_map(|m| m.0.iter().map(move |x| (maintenant, *x))));
    let s = &state.0;
    let (textes, aeronefs) = (sel.textes.clone().unwrap_or_default(), sel.connues.aeronefs(&s.aeronefs));
    let en_vue = |n: u32| aeronefs.iter().find(|a| a.numero == n).zip(s.catalogue.as_ref());
    let nom = |n: u32| {
        let de_pres = en_vue(n).map(|(a, c)| textes.nom_aeronef(c, a.genre));
        de_pres.or_else(|| s.nom_de(&textes, n)).unwrap_or_else(|| format!("aéronef {n}"))
    };
    let refus: Vec<(u32, RefusVol)> = recents.iter().map(|x| x.1).collect();
    if let Some(texte) = crate::pistes::dire_refus(&refus, nom) {
        toast.montrer(texte);
    }
}

/// Âge en mots : « à l'instant », « 40 s », « 3 min », « 2 h ».
pub fn age(secondes: u64) -> String {
    match secondes {
        0..10 => "à l'instant".to_owned(),
        10..60 => format!("{secondes} s"),
        60..3600 => format!("{} min", secondes / 60),
        _ => format!("{} h", secondes / 3600),
    }
}

/// Une ligne de la liste : où mène son clic, texte, âge, critique ou non.
#[derive(Debug, Clone, PartialEq)]
pub struct Ligne {
    vers: Vers,
    texte: String,
    age: String,
    critique: bool,
}

/// Lignes affichées, et le nombre des autres.
type Lignes = (Vec<Ligne>, usize);

/// Lignes à afficher, les plus pressantes d'abord, puis les plus récentes, et le nombre des
/// autres. `place` lignes tiennent ([`MAX_LIGNES`] au plus) : s'il y en a plus, la dernière
/// place va à « et N autres » (une au moins reste). `mots` dit une alerte en mots.
pub fn lignes(alertes: &[AlerteVue], tick: u64, place: usize, mots: impl Fn(&AlerteVue) -> String) -> Lignes {
    let mut a: Vec<&AlerteVue> = alertes.iter().collect();
    a.sort_by_key(|x| (Reverse((x.genre.priorite(), x.depuis)), x.unite, x.genre));
    let place = place.clamp(1, MAX_LIGNES);
    let montrees = if a.len() <= place { a.len() } else { (place - 1).max(1) };
    let autres = a.len() - montrees;
    let l = a
        .into_iter()
        .take(montrees)
        .map(|x| {
            let s = tick.saturating_sub(x.depuis) / u64::from(TICKS_PER_SECOND);
            let critique = x.genre.priorite() == Priorite::Critique;
            let texte = if critique { format!("Urgent · {}", mots(x)) } else { mots(x) };
            Ligne { vers: vers(x.genre, x.unite, x.pos), texte, age: age(s), critique }
        })
        .collect();
    (l, autres)
}

/// D'un aéronef qui n'est plus qu'une épave, il n'y a plus rien à suivre : le clic va là où elle est.
fn aller_aux_epaves(lignes: &mut [Ligne], epaves: &[EpaveVue]) {
    for l in lignes {
        if let Some(e) = epaves.iter().find(|e| l.vers == Vers::Unite(e.numero)) {
            l.vers = Vers::Lieu(e.pos);
        }
    }
}

/// Colonne du haut à droite, sous le bandeau : panneau des alertes,
/// caché sans alerte, et journal (à la création de l'interface).
pub(super) fn poser(commands: &mut Commands) {
    let colonne = commands
        .spawn((
            super::SousBandeau,
            Node {
                position_type: PositionType::Absolute,
                right: px(MARGE),
                top: px(BANDEAU + MARGE),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                row_gap: px(10),
                ..default()
            },
        ))
        .id();
    let e = panneau(commands, Node { width: px(380), display: Display::None, ..default() }, PanneauAlertes);
    commands.entity(colonne).add_child(e);
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(8)), FlexDirection::Column, 4.0)).with_children(|i| {
            i.spawn(titre("Alertes", 20.0));
            i.spawn((ListeAlertes, Node { flex_direction: FlexDirection::Column, row_gap: px(ECART), ..default() }));
        });
    });
    let j = panneau(commands, Node { width: px(460), display: Display::None, ..default() }, PanneauJournal);
    commands.entity(colonne).add_child(j);
    commands.entity(j).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(8)), FlexDirection::Column, 4.0)).with_children(|i| {
            i.spawn(titre("Journal des alertes", 20.0));
            i.spawn((ListeJournal, Node { flex_direction: FlexDirection::Column, row_gap: px(ECART), ..default() }));
        });
    });
}

/// Lignes de pas `pas` qui tiennent de `haut` à `bas`, `reste` pris par ce qui les entoure.
pub fn tiennent(haut: f32, bas: f32, pas: f32, reste: f32) -> usize {
    if pas <= 0.0 {
        return 0;
    }
    ((bas - haut - reste) / pas).floor().max(0.0) as usize
}

/// Range la colonne du haut à droite : dans chaque panneau (alertes, journal), autant de lignes que la place en laisse
/// au-dessus de ce qui monte du bas de l'écran (minicarte, panneaux de l'affichage) et qui
/// le croise. Mesuré sur la mise en page de l'image d'avant (pixels physiques).
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn ranger(
    mut place: ResMut<Place>,
    fenetres: Query<&Window>,
    bas: Query<
        (&ComputedNode, &UiGlobalTransform, &InheritedVisibility),
        Or<(With<super::PanneauDe>, With<super::Encombre>)>,
    >,
    panneaux: Query<
        (&ComputedNode, &UiGlobalTransform, Has<PanneauJournal>),
        Or<(With<PanneauAlertes>, With<PanneauJournal>)>,
    >,
    listes: Query<(&ComputedNode, &UiGlobalTransform, Has<ListeJournal>), Or<(With<ListeAlertes>, With<ListeJournal>)>>,
    lignes: Query<(&ComputedNode, Option<&ClicJournal>), Or<(With<BoutonAlerte>, With<ClicJournal>)>>,
    pied: Query<&ComputedNode, With<PiedJournal>>,
) {
    let Ok(f) = fenetres.single() else { return };
    let rect = |n: &ComputedNode, t: &UiGlobalTransform| Rect::from_center_size(t.translation, n.size());
    for (n, t, journal) in &panneaux {
        let (p, inv) = (rect(n, t), n.inverse_scale_factor());
        let Some(l) = listes.iter().find(|(_, _, j)| *j == journal).map(|(n, t, _)| rect(n, t)) else { continue };
        if p.height() <= 0.0 || inv <= 0.0 {
            continue;
        }
        // Haut de ce qui monte du bas et croise le panneau ; sinon, la barre des onglets.
        let fond = bas
            .iter()
            .filter(|(n, _, v)| v.get() && n.size().y > 0.0)
            .map(|(n, t, _)| rect(n, t))
            .filter(|r| r.min.x < p.max.x && r.max.x > p.min.x)
            .map(|r| r.min.y)
            .fold(f.physical_height() as f32 - BARRE / inv, f32::min)
            - MARGE / inv;
        let ecart = ECART / inv;
        let apres = p.max.y - l.max.y;
        // Pas d'une ligne : la plus haute affichée ; rien d'affiché, rien de mesuré.
        let haute = lignes
            .iter()
            .filter(|(_, c)| if journal { matches!(c, Some(ClicJournal::Entree(_))) } else { c.is_none() })
            .map(|(n, _)| n.size().y)
            .fold(0.0, f32::max);
        if haute <= 0.0 {
            continue;
        }
        let (voulue, actuelle) = if journal {
            let pied = pied.iter().map(|n| n.size().y).fold(0.0, f32::max);
            (tiennent(l.min.y, fond, haute + ecart, pied + apres).clamp(1, PAR_PAGE), &mut place.journal)
        } else {
            (tiennent(l.min.y, fond, haute + ecart, apres - ecart).clamp(1, MAX_LIGNES), &mut place.alertes)
        };
        if *actuelle != voulue {
            *actuelle = voulue;
        }
    }
}

/// Heure légale « 14:05:12 » d'un tick, dans la zone `zone` ; `None` avant l'horloge du serveur.
fn heure_du_tick(s: &crate::state::ClientState, zone: u8, tick: u64) -> Option<String> {
    let (t0, h0) = s.horloge?;
    let ms = h0 + (tick as i64 - t0 as i64) * 1000 / i64::from(TICKS_PER_SECOND);
    let secondes = ms.div_euclid(1000).rem_euclid(60);
    Some(format!("{}:{secondes:02}", crate::ciel::heure_locale(zone, ms).replace(" h ", ":")))
}

/// Journal des alertes : tenu à chaque image ; ouvert par F5 ou son bouton de la barre des affichages ; un
/// clic sur une entrée y porte la caméra (et suit l'unité), comme une alerte en cours.
#[allow(clippy::too_many_arguments)]
pub(super) fn journal(
    mut commands: Commands,
    state: Res<StateRes>,
    souris: Res<ButtonInput<MouseButton>>,
    clavier: Res<ButtonInput<KeyCode>>,
    touches: Res<crate::options::Touches>,
    mut j: ResMut<Journal>,
    (sel, mut choisir, mut suivi): (Res<SelectionRes>, MessageWriter<crate::app::Choisir>, ResMut<Suivi>),
    (vue, mut viser): (Res<crate::app::VueRes>, MessageWriter<crate::app::Viser>),
    bouton: Query<&RelativeCursorPosition, With<BoutonJournal>>,
    clics: Query<(&ClicJournal, &RelativeCursorPosition)>,
    mut panneau: Query<&mut Node, With<PanneauJournal>>,
    contenu: Query<Entity, With<ListeJournal>>,
    menu: Res<super::options::Menu>,
    (place, carte): (Res<Place>, Carte),
    mut fait: Local<Option<PageFaite>>,
) {
    let s = &state.0;
    let noms = Noms::new(&sel, &carte);
    let tenu = j.bypass_change_detection();
    tenu.noter(&s.alertes, s.tick_unites);
    tenu.nommer(|e| nom_vise(s, noms.textes, (e.genre, e.unite)).map(|nom| format!("{} · {nom}", genre(e.genre))));
    // Menu d'options ouvert : ses clics ne vont pas au journal dessous.
    let clic = souris.just_pressed(MouseButton::Left) && !menu.ouvert;
    if touches.juste(crate::options::Action::JournalAlertes, &clavier)
        || (clic && bouton.iter().any(RelativeCursorPosition::cursor_over))
    {
        j.ouvert = !j.ouvert;
        j.page = 0;
    }
    if clic
        && j.ouvert
        && let Some((c, _)) = clics.iter().find(|(_, r)| r.cursor_over())
    {
        match *c {
            ClicJournal::Fermer => j.ouvert = false,
            ClicJournal::Page(suivante) => j.page = if suivante { j.page + 1 } else { j.page.saturating_sub(1) },
            ClicJournal::Entree(k) => {
                if let Some(e) = j.entrees.get(k) {
                    // L'unité, si elle est encore là ; sinon le lieu de l'alerte.
                    if e.genre.d_unite() && s.unites.iter().any(|u| u.numero == e.unite) {
                        choisir.write(crate::app::Choisir { unites: [e.unite].into(), oublier_edifice: false });
                        suivi.0 = Some(vec![e.unite]);
                    } else if vue.0.is_some() {
                        suivi.0 = None;
                        viser.write(crate::app::Viser::centre(e.pos));
                    }
                }
            }
        }
    }
    if let Ok(mut n) = panneau.single_mut() {
        let d = if j.ouvert { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    }
    if !j.ouvert {
        *fait = None;
        return;
    }
    let zone = vue.0.as_ref().map_or(0, |v| v.zone());
    let (entrees, pages) = j.page(j.page, place.journal);
    let page = j.page.min(pages - 1);
    let total = j.entrees.len();
    let lignes: Vec<(String, String)> = entrees
        .iter()
        .map(|e| {
            let debut = heure_du_tick(s, zone, e.depuis).unwrap_or_default();
            let fin = match e.fin.and_then(|f| heure_du_tick(s, zone, f)) {
                Some(h) => format!("réglée à {h}"),
                None => "en cours".to_owned(),
            };
            let mots = e.mots.clone().unwrap_or_else(|| en_mots(s, noms, (e.genre, e.unite, e.pos)));
            (format!("{debut} · {mots}"), fin)
        })
        .collect();
    let voulu = (page, pages, lignes);
    if fait.as_ref() == Some(&voulu) {
        return;
    }
    let Ok(c) = contenu.single() else { return };
    commands.entity(c).despawn_children();
    commands.entity(c).with_children(|l| {
        if total == 0 {
            l.spawn(texte("Aucune alerte depuis l'arrivée dans la partie.", 17.0, DOUX));
        }
        for (k, (t, fin)) in voulu.2.iter().enumerate() {
            // Rang dans le journal : les plus récentes d'abord.
            let rang = total - 1 - (page * place.journal.max(1) + k);
            let en_cours = fin == "en cours";
            l.spawn((
                ClicJournal::Entree(rang),
                RelativeCursorPosition::default(),
                Node {
                    width: percent(100),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::axes(px(6), px(2)),
                    border: UiRect::all(px(1)),
                    ..default()
                },
                BackgroundColor(CADRE),
                BorderColor::all(if en_cours { alerte() } else { TRAIT }),
                children![
                    texte(t.clone(), 17.0, if en_cours { alerte() } else { PAPIER }),
                    texte(fin.clone(), 16.0, DOUX)
                ],
            ));
        }
        l.spawn((PiedJournal, Node { column_gap: px(8), align_items: AlignItems::Center, ..default() })).with_children(
            |b| {
                for (c, t) in [(ClicJournal::Page(false), "‹"), (ClicJournal::Page(true), "›")] {
                    b.spawn((
                        c,
                        RelativeCursorPosition::default(),
                        Node {
                            width: px(30),
                            justify_content: JustifyContent::Center,
                            border: UiRect::all(px(1)),
                            ..default()
                        },
                        BackgroundColor(CADRE),
                        BorderColor::all(TRAIT),
                        children![texte(t, 18.0, PAPIER)],
                    ));
                }
                b.spawn(texte(format!("page {} / {pages} · {total} alertes", page + 1), 16.0, DOUX));
                b.spawn(Node { flex_grow: 1.0, ..default() });
                b.spawn((
                    ClicJournal::Fermer,
                    RelativeCursorPosition::default(),
                    Node { padding: UiRect::axes(px(8), px(0)), border: UiRect::all(px(1)), ..default() },
                    BackgroundColor(CADRE),
                    BorderColor::all(TRAIT),
                    children![texte("Fermer", 17.0, PAPIER)],
                ));
            },
        );
    });
    *fait = Some(voulu);
}

/// Liste refaite quand elle change (l'âge compris, à la seconde) ; clic sur une alerte.
#[allow(clippy::too_many_arguments)]
pub(super) fn liste(
    mut commands: Commands,
    state: Res<StateRes>,
    souris: Res<ButtonInput<MouseButton>>,
    sel: Res<SelectionRes>,
    mut aller: Aller,
    boutons: Query<(&BoutonAlerte, &RelativeCursorPosition)>,
    mut panneau: Query<&mut Node, With<PanneauAlertes>>,
    contenu: Query<Entity, With<ListeAlertes>>,
    (place, journal, carte): (Res<Place>, Res<Journal>, Carte),
    mut faite: Local<Lignes>,
) {
    let s = &state.0;
    if souris.just_pressed(MouseButton::Left)
        && let Some((b, _)) = boutons.iter().find(|(_, r)| r.cursor_over())
    {
        aller.vers(b.0);
    }
    let noms = Noms::new(&sel, &carte);
    let mots = |a: &AlerteVue| en_mots(s, noms, (a.genre, a.unite, a.pos));
    let mut voulues = lignes(&s.alertes, s.tick_unites, place.alertes, mots);
    aller_aux_epaves(&mut voulues.0, &s.epaves);
    if let Ok(mut n) = panneau.single_mut() {
        // Le journal ouvert en tient lieu.
        let d = if voulues.0.is_empty() || journal.ouvert { Display::None } else { Display::Flex };
        if n.display != d {
            n.display = d;
        }
    }
    let Ok(e) = contenu.single() else { return };
    if *faite == voulues {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| {
        for x in &voulues.0 {
            l.spawn((
                BoutonAlerte(x.vers),
                RelativeCursorPosition::default(),
                Node {
                    width: percent(100),
                    justify_content: JustifyContent::SpaceBetween,
                    column_gap: px(10),
                    padding: UiRect::axes(px(6), px(2)),
                    border: UiRect::all(px(if x.critique { 2 } else { 1 })),
                    ..default()
                },
                BackgroundColor(CADRE),
                BorderColor::all(alerte()),
                children![
                    texte(x.texte.clone(), 17.0, alerte()),
                    (texte(x.age.clone(), 17.0, DOUX), TextLayout::no_wrap())
                ],
            ));
        }
        if voulues.1 > 0 {
            l.spawn(texte(format!("et {} autres", voulues.1), 16.0, DOUX));
        }
    });
    *faite = voulues;
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    fn alerte(unite: u32, depuis: u64) -> AlerteVue {
        AlerteVue {
            unite,
            genre: GenreAlerte::MunitionsBasses,
            pos: Pos { tile: TileId { ix: 396, iy: 6931 }, local: [0.0; 2] },
            depuis,
        }
    }

    #[test]
    fn une_construction_disparue_garde_son_numero() {
        let s = ClientState::default();
        let mots = |g| en_mots(&s, Noms::default(), (g, 5, alerte(5, 0).pos));
        assert_eq!(mots(GenreAlerte::ConstructionDetruite), "Construction détruite · n° 5");
        assert_eq!(mots(GenreAlerte::GroupeASec), "À sec, carburant à livrer · n° 5");
        assert_eq!(mots(GenreAlerte::Attaquee), "Unité attaquée · unité 5");
        // Le numéro d'une traversée ou d'une explosion ne dit rien au joueur.
        assert_eq!(mots(GenreAlerte::PontDetruit), "Pont détruit");
        assert_eq!(mots(GenreAlerte::Vote), "Vote ouvert · n° 5");
        assert_eq!(mots(GenreAlerte::ColonieAffamee), "Colonie affamée", "communes pas encore reçues");
        assert_eq!(mots(GenreAlerte::ColonieMalade), "Maladies dans une colonie");
        assert_eq!(mots(GenreAlerte::PocheABout), "Survivants à bout de vivres", "scénario pas encore connu");
        assert_eq!(mots(GenreAlerte::LieuSansCourant), "Lieu sans courant", "lieux pas encore reçus");
        let communes = crate::energie::tests::communes();
        let noms = Noms { communes: Some(&communes), ..Noms::default() };
        assert_eq!(
            en_mots(&s, noms, (GenreAlerte::CentraleEnMarche, 0, alerte(0, 0).pos)),
            "Centrale en marche · Brennilis"
        );
    }

    #[test]
    fn ce_qui_a_disparu_garde_son_nom() {
        use crate::constructions::tests::{catalogue_de, types};
        let (c, textes) = (catalogue_de(types()), Textes::default());
        let hesco = textes.nom_construction(&c, 1);
        let s = ClientState { catalogue: Some(c), disparues: [(5, 1)].into(), ..ClientState::default() };
        let noms = Noms { textes: Some(&textes), ..Noms::default() };
        let mots = |n| en_mots(&s, noms, (GenreAlerte::ConstructionDetruite, n, alerte(n, 0).pos));
        assert_eq!(
            [mots(5), mots(6)],
            [format!("Construction détruite · {hesco}"), "Construction détruite · n° 6".into()]
        );
        // Le journal retient le nom d'une unité tant qu'elle vit, puis n'y touche plus.
        let mut j = Journal::default();
        j.noter(&[alerte(1, 100), alerte(2, 100)], 100);
        j.nommer(|e| (e.unite == 1).then(|| "Munitions basses · Fusilier".into()));
        j.noter(&[], 200);
        j.nommer(|_| Some("autre chose".into()));
        let mots: Vec<_> = j.entrees.iter().map(|e| e.mots.as_deref()).collect();
        assert_eq!(mots, [Some("Munitions basses · Fusilier"), None]);
    }

    #[test]
    fn le_clic_va_a_l_unite_ou_au_lieu() {
        let p = alerte(1, 0).pos;
        for g in GenreAlerte::TOUS {
            let v = vers(g, 7, p);
            assert_eq!(v == Vers::Unite(7), g.d_unite(), "{g:?}");
        }
        // Le numéro d'un vote n'est pas celui d'une unité.
        assert_eq!(vers(GenreAlerte::Vote, 7, p), Vers::Lieu(p));
        assert_eq!(vers(GenreAlerte::ChantierBloque, 7, p), Vers::Lieu(p));
        assert_eq!(vers(GenreAlerte::VehiculeImmobilise, 7, p), Vers::Unite(7));
    }

    #[test]
    fn le_clic_va_a_l_epave() {
        let ligne = |n| Ligne { vers: Vers::Unite(n), texte: String::new(), age: String::new(), critique: false };
        let mut l = [ligne(7), ligne(8)];
        let pos = Pos::new(100, 6800, 5.0, 0.0);
        aller_aux_epaves(&mut l, &[EpaveVue { numero: 7, genre: 0, pos, cap: 0 }]);
        assert_eq!(l.map(|x| x.vers), [Vers::Lieu(pos), Vers::Unite(8)]);
    }

    #[test]
    fn les_plus_pressantes_d_abord() {
        let a = |genre, depuis| AlerteVue { genre, ..alerte(1, depuis) };
        let v = [a(GenreAlerte::Releve, 900), a(GenreAlerte::MunitionsBasses, 500), a(GenreAlerte::Vote, 100)];
        let (l, _) = lignes(&v, 1_000, MAX_LIGNES, |a| genre(a.genre).to_owned());
        let textes: Vec<&str> = l.iter().map(|x| x.texte.as_str()).collect();
        assert_eq!(textes, ["Urgent · Vote ouvert", "Munitions basses", "Relève"]);
        assert_eq!(l.iter().map(|x| x.critique).collect::<Vec<_>>(), [true, false, false]);
    }

    #[test]
    fn journal_debut_et_fin() {
        let mut j = Journal::default();
        let a = alerte(1, 100);
        let b = alerte(2, 140);
        assert!(j.noter(&[a], 120));
        assert!(!j.noter(&[a], 130), "déjà notée");
        assert!(j.noter(&[a, b], 150));
        assert!(j.noter(&[b], 200), "la première est réglée");
        assert_eq!(j.entrees[0].fin, Some(200));
        assert_eq!(j.entrees[1].fin, None);
        // La même unité, une nouvelle alerte du même genre : une nouvelle entrée.
        assert!(j.noter(&[b, alerte(1, 300)], 310));
        assert_eq!(j.entrees.len(), 3);
        let (page, pages) = j.page(0, PAR_PAGE);
        assert_eq!((page[0].depuis, pages), (300, 1), "les plus récentes d'abord");
        assert_eq!(j.page(0, 2).1, 2, "deux par page : deux pages");
        // Borné : les plus anciennes partent.
        for k in 0..(JOURNAL_MAX as u64 + 20) {
            j.noter(&[alerte(9, 1_000 + k)], 1_000 + k);
        }
        assert_eq!(j.entrees.len(), JOURNAL_MAX);
        assert_eq!(j.page(999, PAR_PAGE).0.len(), PAR_PAGE, "page au-delà : la dernière");
        assert_eq!(j.page(0, 0).0.len(), 1, "une par page au moins");
    }

    #[test]
    fn plus_recentes_d_abord_et_bornees() {
        let t = u64::from(TICKS_PER_SECOND);
        let a: Vec<AlerteVue> = (0..9).map(|k| alerte(k, k as u64 * 60 * t)).collect();
        let (l, autres) = lignes(&a, 8 * 60 * t + 5 * t, MAX_LIGNES, |a| format!("u{}", a.unite));
        assert_eq!((l.len(), autres), (MAX_LIGNES - 1, 4), "la dernière place : « et 4 autres »");
        let premiere =
            Ligne { vers: Vers::Unite(8), texte: "u8".to_owned(), age: "à l'instant".to_owned(), critique: false };
        assert_eq!(l[0], premiere);
        assert_eq!(l[1].age, "1 min");
        let vide = |_: &AlerteVue| String::new();
        assert_eq!(lignes(&a[..MAX_LIGNES], 0, MAX_LIGNES, vide).0.len(), MAX_LIGNES, "toutes tiennent");
        assert_eq!(lignes(&a, 0, 3, vide).0.len(), 2, "peu de place");
        assert_eq!(lignes(&a, 0, 0, vide).0.len(), 1, "une au moins");
        assert_eq!(age(45), "45 s");
        assert_eq!(age(7_300), "2 h");
    }

    #[test]
    fn lignes_qui_tiennent() {
        // 100 px de haut, des lignes de 20 px, 10 px pris autour : quatre.
        assert_eq!(tiennent(0.0, 100.0, 20.0, 10.0), 4);
        assert_eq!(tiennent(50.0, 40.0, 20.0, 0.0), 0, "rien au-dessus du bas");
        assert_eq!(tiennent(0.0, 100.0, 0.0, 0.0), 0, "pas inconnu");
    }
}
