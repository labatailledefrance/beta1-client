//! Dissuasion (G-05, H-04) : armement des avions, frappes nucléaires et votes.
//!
//! - **Armement** : un avion qui a des chargements, choisi seul, montre son panneau ; un clic sur
//!   un chargement le lui fait prendre (ordre `Armer`), servi posé par un dépôt à portée ou par
//!   la soute du navire qui le porte. Le stock à portée de chacun est affiché.
//! - **Frappe nucléaire** : un avion qui porte un ASMP-A a un bouton « Frappe nucléaire » ; un
//!   clic dans le monde donne la cible, et la demande part au serveur, qui ouvre un vote.
//! - **Dissuasion** (onglet de la barre des affichages, F4 ; panneau en haut à gauche) : le CTM,
//!   les missiles de chaque SNLE, les tirs en cours ; « Tirer un M51 » attend une cible par tête
//!   (dix clics), puis demande le vote. Retour arrière (ou clic droit) ôte la dernière cible ; Échap abandonne.
//! - **Votes** (en haut, au milieu) : chaque vote ouvert, son compte, le temps qui reste, Pour et
//!   Contre ; un vote clos montre son issue un moment.
//!
//! Les cibles se dessinent au sol : en cours de saisie (numérotées par la couleur), et celles des
//! tirs et des votes en cours.

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::protocol::{
    AeronefVue, ClientMessage, Consigne, Demande, EtatVote, PhaseVol, RefusDemande, TICKS_PER_SECOND,
};

use super::defilement::{self, Borne, MARGE};
use super::gabarit::Gabarit;
use super::renvois::mener;
use super::{ACote, Affichage, BANDEAU, BARRE, PanneauDe, PanneauOrdres, SousBandeau, panneau};
use crate::annonces::{Annonce, Annoncer};
use crate::apercus::{Sujet, vignette};
use crate::app::{GlobeRes, SelectionRes, VueRes, sol};
use crate::carte_lieux::CarteLieux;
use crate::charte::*;
use crate::encyclopedie::{Entree, Rubrique, entree};
use crate::options::elements::Element;
use crate::reseau::Connection;
use crate::state::StateRes;
use crate::terrain::Terrain;
use crate::textes::Textes;

/// Saisie des cibles en cours.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub(crate) enum Ciblage {
    /// Rien.
    #[default]
    Aucun,
    /// La cible d'une frappe nucléaire de cet avion.
    Avion(u32),
    /// Les cibles d'un missile de ce SNLE, une par tête.
    Missile {
        /// Rang du SNLE dans le scénario.
        snle: u8,
        /// Têtes du missile.
        tetes: u8,
        /// Cibles déjà posées.
        cibles: Vec<Pos>,
    },
}

impl Ciblage {
    /// Une saisie est en cours : les clics dans le monde lui reviennent.
    pub(crate) fn actif(&self) -> bool {
        *self != Ciblage::Aucun
    }
}

/// Panneau d'armement d'un avion.
#[derive(Component)]
pub(super) struct PanneauArmement;
/// Contenu du panneau d'armement.
#[derive(Component)]
pub(super) struct ListeArmement;
/// Panneau de la dissuasion.
#[derive(Component)]
pub(super) struct PanneauDissuasion;
/// Contenu du panneau de la dissuasion.
#[derive(Component)]
pub(super) struct ListeDissuasion;
/// Panneau des votes.
#[derive(Component)]
pub(super) struct PanneauVotes;
/// Contenu du panneau des votes.
#[derive(Component)]
pub(super) struct ListeVotes;

/// Ce que fait un clic sur un bouton de ces panneaux.
#[derive(Component, Clone, Debug, PartialEq)]
pub(super) enum Bouton {
    /// Prendre ce chargement.
    Armer(u32, u8),
    /// Choisir la cible d'une frappe nucléaire de cet avion.
    Frapper(u32),
    /// Choisir les cibles d'un missile de ce SNLE.
    Tirer(u8, u8),
    /// Voter.
    Voter(u32, bool),
}

/// Hauteur que le panneau d'armement laisse aux ordres, sous lui (px) : trois rangées, et leur bulle.
const ORDRES: f32 = 348.0;
/// Hauteur que ce panneau garde, même si les ordres en prennent plus (px).
const ARMEMENT_MIN: f32 = 200.0;
/// Écart entre le bandeau et les votes, en plus de la marge (px).
const SOUS_LE_BANDEAU: f32 = 22.0;

/// Pose dans le panneau `e` une liste de lignes qui défile, `reserve` px restant libres autour de lui.
fn poser_liste(commands: &mut Commands, e: Entity, reserve: f32, ecart: f32, liste: impl Bundle) {
    commands.entity(e).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 0.0)).with_children(|i| {
            let lignes = Node { flex_direction: FlexDirection::Column, row_gap: px(ecart), ..default() };
            defilement::poser_dans(i, e, Borne { cadre: e, reserve }, lignes, liste);
        });
    });
}

/// Pose les trois panneaux, cachés.
pub(super) fn poser(commands: &mut Commands) {
    let e = panneau(
        commands,
        Node {
            position_type: PositionType::Absolute,
            left: px(628),
            bottom: px(BARRE + MARGE + ORDRES),
            width: px(520),
            display: Display::None,
            ..default()
        },
        (PanneauDe(Affichage::Commandement), PanneauArmement, Element::Armement, ACote),
    );
    poser_liste(commands, e, 0.0, 6.0, ListeArmement);
    let e = panneau(
        commands,
        Node { position_type: PositionType::Absolute, left: px(12), top: px(48), width: px(400), ..default() },
        (PanneauDe(Affichage::Dissuasion), PanneauDissuasion, Element::Dissuasion, SousBandeau(0.0)),
    );
    poser_liste(commands, e, 0.0, 5.0, ListeDissuasion);
    let e = panneau(
        commands,
        Node {
            position_type: PositionType::Absolute,
            top: px(BANDEAU + MARGE + SOUS_LE_BANDEAU),
            left: percent(50),
            margin: UiRect::left(px(-260)),
            width: px(520),
            display: Display::None,
            ..default()
        },
        // Au-dessus des listes et des panneaux : un vote ne se cache ni ne se couvre.
        (PanneauVotes, Element::Votes, SousBandeau(SOUS_LE_BANDEAU), GlobalZIndex(6)),
    );
    // Plus bas que le bandeau : autant de moins pour la liste.
    poser_liste(commands, e, 2.0 * MARGE, 8.0, ListeVotes);
}

/// Pose le panneau d'armement au-dessus de celui des ordres, mesuré sur la mise en page de l'image d'avant.
pub(super) fn ranger(
    g: Res<Gabarit>,
    ordres: Query<&ComputedNode, With<PanneauOrdres>>,
    mut panneau: Query<&mut Node, With<PanneauArmement>>,
) {
    let (Ok(o), Ok(mut n)) = (ordres.single(), panneau.single_mut()) else { return };
    let bottom = px(bas_armement(&g, o.size().y * o.inverse_scale_factor()));
    if n.bottom != bottom {
        n.bottom = bottom;
    }
}

/// Bas du panneau d'armement (ses px) au-dessus d'ordres hauts de `ordres` (les leurs) ; sur la barre, s'ils sont cachés.
fn bas_armement(g: &Gabarit, ordres: f32) -> f32 {
    let (e, barre) = (Element::Armement, g.bas(Element::Armement));
    if !g.montre(Element::Ordres) {
        return barre;
    }
    let dessus = (g.bas(Element::Ordres) + ORDRES.max(ordres + MARGE)) * g.rapport(Element::Ordres, e);
    dessus.min(g.ecran(e).y - g.haut(e) - ARMEMENT_MIN).max(barre).round()
}

/// Largeur du modèle au début d'une ligne (px).
const VIGNETTE: f32 = 96.0;

/// Une ligne d'un panneau : modèle et fiche de l'encyclopédie éventuels, texte, couleur, boutons (leur action et s'ils
/// sont actifs).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Ligne {
    apercu: Option<Sujet>,
    fiche: Option<Entree>,
    texte: String,
    taille: f32,
    couleur: Color,
    boutons: Vec<(String, Bouton, bool)>,
}

fn ligne(texte: impl Into<String>, taille: f32, couleur: Color) -> Ligne {
    Ligne { apercu: None, fiche: None, texte: texte.into(), taille, couleur, boutons: Vec::new() }
}

/// Stock de la munition `r` à portée de l'avion : la soute du navire qui le porte, ou les dépôts
/// au sol dont il est dans le rayon et les camions logistiques arrêtés près de lui.
fn a_portee(s: &crate::state::ClientState, a: &AeronefVue, r: u16) -> f32 {
    let q = |d: &beta1_common::protocol::DepotVue| crate::emballage::disponible(d, r).unwrap_or(0.0);
    match a.pont {
        Some(n) => s.soutes.iter().filter(|d| d.navire == Some(n)).map(q).sum(),
        None => {
            let depots = s.depots.iter().filter(|d| !d.mairie && !d.ferme && d.pos.distance(a.pos) <= d.rayon).map(q);
            let camions = crate::transport::armuriers(s, a).filter_map(|u| s.cargaisons.get(&u.numero));
            depots.chain(camions.map(|x| crate::emballage::disponible_a_bord(x, r))).sum()
        }
    }
}

/// Ligne du chargement `k` sans bombe de l'avion `a` : sa soute aux passagers et au fret.
fn ligne_transport(a: &AeronefVue, k: u8, nom: &str) -> Ligne {
    let pose = a.phase == PhaseVol::Pose;
    let (etat, couleur) = match (k == a.chargement, a.emport > 0) {
        (true, true) if pose => ("sa soute se vide ; un dépôt à portée reprend le retardant", AMI),
        (true, true) => ("pris au prochain poser", AMI),
        (true, false) => ("en place : des passagers ou du fret", AMI),
        (false, _) if pose => ("des passagers ou du fret, sans eau ni retardant", PAPIER),
        (false, _) => ("en vol : choisi pour le prochain poser", DOUX),
    };
    let mut l = ligne(format!("{nom} : {etat}"), 18.0, couleur);
    if k != a.chargement {
        l.boutons.push(("Prendre".into(), Bouton::Armer(a.numero, k), true));
    }
    l
}

/// Lignes du panneau d'armement d'un avion.
fn lignes_armement(s: &crate::state::ClientState, a: &AeronefVue, c: &Catalogue, t: &Textes) -> Vec<Ligne> {
    let Some(ty) = c.aeronefs().get(usize::from(a.genre)) else { return Vec::new() };
    let mut v = vec![ligne(format!("Armement · {}", t.nom_aeronef(c, a.genre)), 22.0, PAPIER)];
    v[0].fiche = Some(entree(Rubrique::Aeronefs, a.genre));
    let pose = a.phase == PhaseVol::Pose;
    for (k, ch) in ty.chargements.iter().enumerate() {
        let k = k as u8;
        let nom = t.texte(&format!("chargement-{}", ch.id));
        let Some(bombe) = ch.bombe else {
            v.push(ligne_transport(a, k, &nom));
            continue;
        };
        let munition = c.bombe(bombe).map(|b| b.munition.0);
        // Une soute de transport ne se reprend que vide.
        let occupe = !ty.transporte(k) && crate::transport::occupe(s, a);
        let (etat, actif, couleur) = if occupe {
            ("pas avec des passagers ou du fret à bord".into(), false, DOUX)
        } else if k == a.chargement && a.emport > 0 {
            (format!("à bord : {}/{}", a.emport, ch.nombre), false, AMI)
        } else if k == a.chargement {
            let stock = munition.map_or(0.0, |r| a_portee(s, a, r));
            let ou =
                if pose { format!("en cours, {} à portée", stock.round()) } else { "pris au prochain poser".into() };
            (ou, false, AMI)
        } else {
            let stock = munition.map_or(0.0, |r| a_portee(s, a, r));
            if stock >= 1.0 {
                (format!("{} à portée", stock.round()), true, PAPIER)
            } else if pose {
                ("aucun à portée".into(), false, DOUX)
            } else {
                ("en vol : choisi pour le prochain poser".into(), true, DOUX)
            }
        };
        let mut l = ligne(format!("{nom} : {etat}"), 18.0, couleur);
        l.apercu = Sujet::bombe(c, bombe);
        l.fiche = Some(entree(Rubrique::Munitions, bombe.0));
        if actif {
            l.boutons.push(("Prendre".into(), Bouton::Armer(a.numero, k), true));
        }
        v.push(l);
    }
    // Une arme nucléaire à bord : la frappe se demande, sur un vote.
    if crate::commandement::arme_nucleaire(Some(c), a) {
        let mut l = ligne("Arme nucléaire à bord : la frappe passe par un vote des joueurs.", 17.0, CUIVRE);
        l.boutons.push(("Frappe nucléaire…".into(), Bouton::Frapper(a.numero), true));
        v.push(l);
    } else if pose {
        v.push(ligne(
            "Posé, il change d'armement près d'un dépôt ou d'un camion logistique, ou sur son navire.",
            16.0,
            DOUX,
        ));
    }
    v
}

/// Lignes du panneau de la dissuasion ; `ctm` : le nom du centre de transmissions, s'il est connu.
fn lignes_dissuasion(
    s: &crate::state::ClientState,
    ctm: Option<&str>,
    c: &Catalogue,
    scenario: Option<&beta1_common::catalogue::Scenario>,
    t: &Textes,
) -> Vec<Ligne> {
    let d = &s.dissuasion;
    let snle = scenario.map(|x| x.snle.as_slice()).unwrap_or_default();
    let mut v = vec![ligne("Dissuasion", 22.0, PAPIER)];
    if snle.is_empty() && d.tirs.is_empty() {
        v.push(ligne("Pas de SNLE dans ce scénario.", 17.0, DOUX));
        return v;
    }
    let ctm = ctm.unwrap_or("CTM");
    if d.ctm.is_some() {
        let garnison = crate::garnisons::exigee(c, "ctm");
        let pret = d.garnison >= garnison && d.courant;
        v.push(ligne(
            format!(
                "{ctm} : {}, garnison du génie {}/{garnison}, {}",
                if pret { "en état d'émettre" } else { "ne peut pas émettre" },
                d.garnison,
                if d.courant { "alimenté" } else { "sans courant" },
            ),
            17.0,
            if pret { AMI } else { CUIVRE },
        ));
    } else {
        v.push(ligne(format!("{ctm} : hors des données de ce serveur"), 17.0, DOUX));
    }
    for (k, x) in snle.iter().enumerate() {
        let reste = d.missiles.get(k).copied().unwrap_or(0);
        let tetes = c.bombe(x.missile).and_then(|b| b.nucleaire.as_ref()).map_or(1, |n| n.tetes);
        let nom = t.nom_bombe(c, x.missile.0);
        let mut l = ligne(format!("{} : {reste} {nom}", x.nom), 18.0, PAPIER);
        l.apercu = Sujet::bombe(c, x.missile);
        l.fiche = Some(entree(Rubrique::Munitions, x.missile.0));
        if reste > 0 {
            l.boutons.push((format!("Tirer ({tetes} cibles)…"), Bouton::Tirer(k as u8, tetes), true));
        }
        v.push(l);
    }
    if snle.is_empty() {
        v.push(ligne("Aucun SNLE dans ce scénario", 17.0, DOUX));
    }
    let tick = s.tick.unwrap_or(0);
    for tir in &d.tirs {
        let nom = snle.get(usize::from(tir.snle)).map_or("SNLE", |x| x.nom.as_str());
        let (quoi, quand) = if tick < tir.depart {
            ("transmission de l'ordre", tir.depart)
        } else {
            ("missile en vol, arrivée", tir.arrivee)
        };
        let reste = quand.saturating_sub(tick) / u64::from(TICKS_PER_SECOND);
        v.push(ligne(format!("{nom} : {quoi} dans {}", duree(reste)), 17.0, CUIVRE));
    }
    v
}

fn duree(s: u64) -> String {
    format!("{} min {:02} s", s / 60, s % 60)
}

/// Lignes du panneau des votes.
fn lignes_votes(
    s: &crate::state::ClientState,
    c: &Catalogue,
    scenario: Option<&beta1_common::catalogue::Scenario>,
    t: &Textes,
) -> Vec<Ligne> {
    let tick = s.tick.unwrap_or(s.tick_votes);
    let mut v = Vec::new();
    for x in &s.votes {
        let quoi = match &x.demande {
            Demande::FrappeNucleaire { avion, cible } => {
                let nom = s
                    .aeronefs
                    .iter()
                    .find(|a| a.numero == *avion)
                    .map_or_else(|| format!("avion {avion}"), |a| t.nom_aeronef(c, a.genre));
                format!("Frappe nucléaire : {nom} (n° {avion}), cible {}", lieu(*cible))
            }
            Demande::TirBalistique { snle, cibles } => {
                let nom = scenario.and_then(|x| x.snle.get(usize::from(*snle))).map_or("un SNLE", |x| x.nom.as_str());
                format!("Tir de missile balistique : {nom}, {} têtes", cibles.len())
            }
        };
        let compte = format!("pour {} · contre {} · {} joueur(s) connecté(s)", x.pour, x.contre, x.votants);
        match x.etat {
            EtatVote::EnCours => {
                let reste = x.fin.saturating_sub(tick) / u64::from(TICKS_PER_SECOND);
                v.push(ligne(format!("Vote n° {} : {quoi}", x.numero), 19.0, PAPIER));
                let ma_voix = match x.voix {
                    Some(true) => "vous avez voté pour",
                    Some(false) => "vous avez voté contre",
                    None => "vous n'avez pas voté",
                };
                let mut l = ligne(format!("{compte} · {} · {ma_voix}", duree(reste)), 17.0, DOUX);
                l.boutons.push(("Pour".into(), Bouton::Voter(x.numero, true), x.voix != Some(true)));
                l.boutons.push(("Contre".into(), Bouton::Voter(x.numero, false), x.voix != Some(false)));
                v.push(l);
            }
            etat => {
                let (issue, couleur) = match etat {
                    EtatVote::Acquis => ("acquis : l'ordre est donné", CUIVRE),
                    EtatVote::Refuse => ("refusé", DOUX),
                    _ => ("sans suite : l'arme ou le CTM n'est plus disponible", DOUX),
                };
                v.push(ligne(format!("Vote n° {} ({quoi}) {issue}. {compte}", x.numero), 17.0, couleur));
            }
        }
    }
    v
}

/// Position en coordonnées de projection, en kilomètres.
fn lieu(p: Pos) -> String {
    let p = p.normalized();
    format!(
        "({:.1} ; {:.1} km)",
        p.tile.ix as f32 + (p.local[0] + 500.0) / 1000.0,
        p.tile.iy as f32 + (p.local[1] + 500.0) / 1000.0
    )
}

/// Refait le contenu d'un panneau s'il a changé.
fn refaire(commands: &mut Commands, racine: Entity, lignes: &[Ligne]) {
    commands.entity(racine).despawn_children();
    commands.entity(racine).with_children(|p| {
        for l in lignes {
            // Le modèle tourne quand le curseur est sur la ligne.
            let rangee =
                Node { column_gap: px(8), align_items: AlignItems::Center, flex_wrap: FlexWrap::Wrap, ..default() };
            let mut e = p.spawn((rangee, RelativeCursorPosition::default()));
            mener(&mut e, l.fiche);
            e.with_children(|r| {
                if let Some(s) = &l.apercu {
                    r.spawn(vignette(s.clone(), VIGNETTE));
                }
                r.spawn((texte(l.texte.clone(), l.taille, l.couleur), Node { flex_shrink: 1.0, ..default() }));
                r.spawn(Node { flex_grow: 1.0, ..default() });
                for (nom, b, actif) in &l.boutons {
                    r.spawn((
                        b.clone(),
                        RelativeCursorPosition::default(),
                        Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..default() },
                        BackgroundColor(CADRE),
                        BorderColor::all(if *actif { TRAIT_CLAIR } else { TRAIT }),
                        children![texte(nom.clone(), 17.0, if *actif { PAPIER } else { ETEINT })],
                    ));
                }
            });
        }
    });
}

/// Contenu des trois panneaux, refait quand il change.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn panneaux(
    mut commands: Commands,
    a: Res<Affichage>,
    state: Res<StateRes>,
    (sel, saisie, lieux): (Res<SelectionRes>, Res<super::saisie::SaisieOrdre>, Res<CarteLieux>),
    mut noeuds: ParamSet<(
        Query<&mut Node, With<PanneauArmement>>,
        Query<&mut Node, With<PanneauDissuasion>>,
        Query<&mut Node, With<PanneauVotes>>,
    )>,
    listes: Query<
        (Entity, Has<ListeArmement>, Has<ListeDissuasion>),
        Or<(With<ListeArmement>, With<ListeDissuasion>, With<ListeVotes>)>,
    >,
    mut faites: Local<[Vec<Ligne>; 3]>,
) {
    let change = a.is_changed() || state.is_changed() || sel.is_changed() || saisie.is_changed() || lieux.is_changed();
    let s = &state.0;
    let Some(c) = s.catalogue.as_ref().filter(|_| change) else { return };
    let t = s.textes.clone().unwrap_or_default();
    let scenario = s.scenario();
    // Armement : un seul avion choisi, qui a des chargements ; pas pendant la liste des lots.
    let aeronefs = sel.connues.aeronefs(&s.aeronefs);
    let seul =
        (sel.selection.0.len() == 1).then(|| aeronefs.iter().find(|x| sel.selection.0.contains(&x.numero))).flatten();
    let armement = seul
        .filter(|x| c.aeronefs().get(usize::from(x.genre)).is_some_and(|ty| !ty.chargements.is_empty()))
        .filter(|_| !saisie.choisir_lot && *a == Affichage::Commandement)
        .map(|x| lignes_armement(s, x, c, &t))
        .unwrap_or_default();
    let ctm = s.dissuasion.ctm.and_then(|p| lieux.nom_en(s, p, |t| t.id == "ctm"));
    let dissuasion = lignes_dissuasion(s, ctm, c, scenario, &t);
    let votes = lignes_votes(s, c, scenario, &t);
    let montrer = |n: &mut Mut<Node>, oui: bool| {
        let d = if oui { Display::Flex } else { Display::None };
        if n.display != d {
            n.display = d;
        }
    };
    for mut n in &mut noeuds.p0() {
        montrer(&mut n, !armement.is_empty());
    }
    for mut n in &mut noeuds.p1() {
        montrer(&mut n, !dissuasion.is_empty());
    }
    for mut n in &mut noeuds.p2() {
        montrer(&mut n, !votes.is_empty());
    }
    for (e, arm, dis) in &listes {
        let (k, l) = if arm {
            (0, &armement)
        } else if dis {
            (1, &dissuasion)
        } else {
            (2, &votes)
        };
        if faites[k] != *l {
            refaire(&mut commands, e, l);
            faites[k] = l.clone();
        }
    }
}

/// Clics sur les boutons des panneaux.
#[allow(clippy::too_many_arguments)]
pub(super) fn cliquer(
    connection: Option<NonSend<Connection>>,
    souris: Res<ButtonInput<MouseButton>>,
    mut boutons: Query<(&Bouton, &RelativeCursorPosition, &mut BackgroundColor)>,
    mut ciblage: ResMut<Ciblage>,
    mut annonces: MessageWriter<Annonce>,
) {
    let mut clic = None;
    for (b, r, mut fond) in &mut boutons {
        let dessus = r.cursor_over();
        let f = if dessus { ACTIF } else { CADRE };
        if fond.0 != f {
            fond.0 = f;
        }
        if dessus && souris.just_pressed(MouseButton::Left) {
            clic = Some(b.clone());
        }
    }
    let envoyer = |m: ClientMessage| connection.as_ref().is_some_and(|c| c.send(&m.encode()));
    match clic {
        Some(Bouton::Armer(avion, k)) => {
            if envoyer(ClientMessage::Ordre { unites: vec![avion], consigne: Consigne::Armer { chargement: k } }) {
                annonces.montrer(
                    "Armement : à prendre posé, près d'un dépôt ou d'un camion logistique, ou sur son navire".into(),
                );
            }
        }
        Some(Bouton::Frapper(avion)) => {
            *ciblage = Ciblage::Avion(avion);
            annonces.montrer("Frappe nucléaire : clic sur la cible (Échap : annuler)".into());
        }
        Some(Bouton::Tirer(snle, tetes)) => {
            *ciblage = Ciblage::Missile { snle, tetes, cibles: Vec::new() };
            annonces
                .montrer(format!("{tetes} cibles, une par clic (Retour arrière : ôter la dernière, Échap : annuler)"));
        }
        Some(Bouton::Voter(vote, pour)) if envoyer(ClientMessage::Voter { vote, pour }) => {
            annonces.montrer(format!("Vote n° {vote} : voix {} envoyée", if pour { "pour" } else { "contre" }));
        }
        Some(Bouton::Voter(..)) | None => {}
    }
}

/// Glissé de plus que cela (px), un clic déplace la caméra : il ne vise rien.
const GLISSE: f32 = 4.0;

/// Saisie des cibles : clic gauche dans le monde, retour arrière ou clic droit, Échap ; la
/// demande part quand les cibles sont toutes posées. Réponses du serveur en message.
#[allow(clippy::too_many_arguments)]
pub(super) fn cibler(
    connection: Option<NonSend<Connection>>,
    (souris, clavier): (Res<ButtonInput<MouseButton>>, Res<ButtonInput<KeyCode>>),
    interface: Res<super::SourisSurInterface>,
    (vue, globe, terrain): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    mut reponses: MessageReader<crate::state::liaison::ReponseDemande>,
    mut ciblage: ResMut<Ciblage>,
    mut annonces: MessageWriter<Annonce>,
    mut appui: Local<Option<Vec2>>,
) {
    for crate::state::liaison::ReponseDemande(r) in reponses.read() {
        annonces.montrer(match *r {
            Ok(n) => format!("Vote n° {n} ouvert : les joueurs connectés décident (2 min au plus)"),
            Err(x) => refus(x).to_owned(),
        });
    }
    if !ciblage.actif() {
        *appui = None;
        return;
    }
    if clavier.just_pressed(KeyCode::Escape) {
        *ciblage = Ciblage::Aucun;
        annonces.montrer("Ciblage abandonné".into());
        return;
    }
    if let Ciblage::Missile { cibles, .. } = &mut *ciblage
        && (clavier.just_pressed(KeyCode::Backspace) || souris.just_pressed(MouseButton::Right) && !interface.0)
    {
        cibles.pop();
    }
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    let Some(c) = f.cursor_position() else { return };
    // La cible se pose au relâché : on déplace la caméra entre deux sans rien viser.
    if souris.just_pressed(MouseButton::Left) && !interface.0 {
        *appui = Some(c);
    }
    if !souris.just_released(MouseButton::Left) || !appui.take().is_some_and(|a| a.distance(c) <= GLISSE) {
        return;
    }
    let Some(p) = crate::app::point_sous(c, v, &globe, &terrain, &cameras) else { return };
    let envoyer = |d: Demande| connection.as_ref().is_some_and(|c| c.send(&ClientMessage::Demander(d).encode()));
    match &mut *ciblage {
        Ciblage::Aucun => {}
        Ciblage::Avion(avion) => {
            if envoyer(Demande::FrappeNucleaire { avion: *avion, cible: p.normalized() }) {
                annonces.montrer("Frappe nucléaire demandée : vote des joueurs".into());
            }
            *ciblage = Ciblage::Aucun;
        }
        Ciblage::Missile { snle, tetes, cibles } => {
            cibles.push(p.normalized());
            if cibles.len() >= usize::from(*tetes) {
                if envoyer(Demande::TirBalistique { snle: *snle, cibles: cibles.clone() }) {
                    annonces.montrer("Tir de missile demandé : vote des joueurs".into());
                }
                *ciblage = Ciblage::Aucun;
            } else {
                annonces.montrer(format!("Cible {} sur {tetes} posée", cibles.len()));
            }
        }
    }
}

/// Raison d'un refus, en mots.
fn refus(r: RefusDemande) -> &'static str {
    match r {
        RefusDemande::SansArme => "Refusé : cet avion ne porte pas d'arme nucléaire",
        RefusDemande::HorsMonde => "Refusé : cible hors du monde du jeu",
        RefusDemande::DejaEnVote => "Refusé : un vote est déjà ouvert pour cette arme",
        RefusDemande::TropDeVotes => "Refusé : trop de votes ouverts",
        RefusDemande::SansMissile => "Refusé : plus de missile à bord",
        RefusDemande::Cibles => "Refusé : il faut une cible par tête",
        RefusDemande::SansCtm => "Refusé : pas de CTM sur ce serveur",
        RefusDemande::CtmSansGarnison => "Refusé : le CTM n'a pas sa garnison du génie",
        RefusDemande::CtmSansCourant => "Refusé : le CTM n'a pas de courant",
    }
}

/// Cibles au sol : celles de la saisie, des votes ouverts et des tirs en cours.
pub(super) fn dessiner(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    terrain: Res<Terrain>,
    ciblage: Res<Ciblage>,
    fenetres: Query<&Window>,
    mut gizmos: Gizmos,
) {
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    if globe.actif() {
        return;
    }
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    // Taille à l'écran : quelques dizaines de pixels, au moins 300 m.
    let r = (24.0 * v.echelle).max(300.0);
    let croix = |gizmos: &mut Gizmos, p: Pos, couleur: Color| {
        let c = sol(v, relief, p);
        gizmos.line(c - (Vec3::X + Vec3::Y) * r, c + (Vec3::X + Vec3::Y) * r, couleur);
        gizmos.line(c - (Vec3::X - Vec3::Y) * r, c + (Vec3::X - Vec3::Y) * r, couleur);
        super::monde::cercle_au_sol(gizmos, v, relief, p, r, couleur);
    };
    if let Ciblage::Missile { cibles, .. } = &*ciblage {
        for p in cibles {
            croix(&mut gizmos, *p, CUIVRE);
        }
    }
    for x in state.0.votes.iter().filter(|x| x.etat == EtatVote::EnCours) {
        match &x.demande {
            Demande::FrappeNucleaire { cible, .. } => croix(&mut gizmos, *cible, KO),
            Demande::TirBalistique { cibles, .. } => {
                for p in cibles {
                    croix(&mut gizmos, *p, KO);
                }
            }
        }
    }
    for t in &state.0.dissuasion.tirs {
        for p in &t.cibles {
            croix(&mut gizmos, *p, ZOMBIE);
        }
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::protocol::{Attelage, CargaisonVue, EmballeVue, EtatVehicule, UniteVue};

    use super::*;
    use crate::transport::tests::bombardier_d_eau;

    /// Loin de tout dépôt, le camion arrêté près de lui arme l'avion : le bouton « Prendre » s'allume.
    #[test]
    fn un_camion_logistique_arme_l_avion() {
        let mut s = bombardier_d_eau();
        let a = AeronefVue { emport: 0, chargement: 1, ..s.aeronefs[0] };
        let etat =
            EtatVehicule { carburant: 255, passagers: 0, perte: 0, attelage: Attelage::Libre, sans_conducteur: false };
        let camion = crate::commandement::tests::u(9, 4, [0.0, 0.0]);
        s.unites = vec![UniteVue { vehicule: Some(etat), pos: a.pos.offset([20.0, 0.0]), ..camion }];
        let premiere = |s: &crate::state::ClientState| {
            let c = s.catalogue.as_ref().unwrap();
            let l = lignes_armement(s, &a, c, &Textes::new(c)).swap_remove(1);
            (l.texte.split_once(" : ").unwrap().1.to_owned(), !l.boutons.is_empty())
        };
        assert_eq!(premiere(&s), ("aucun à portée".to_owned(), false), "cargaison pas encore reçue");
        // Ce qui est sur palettes ne se distribue pas.
        let emballes = vec![EmballeVue { ressource: 0, caisses: 5.0, palettes: 40.0 }];
        s.cargaisons.insert(9, CargaisonVue { numero: 9, lots: vec![(0, 60.0)], emballes, conteneurs: vec![] });
        assert_eq!(premiere(&s), ("20 à portée".to_owned(), true));
    }

    #[test]
    fn l_armement_d_un_bombardier_d_eau_dit_quand_il_transporte() {
        let s = bombardier_d_eau();
        let c = s.catalogue.as_ref().unwrap();
        let t = Textes::new(c);
        // Texte de chaque chargement, et s'il se prend.
        let lignes = |a: AeronefVue| -> Vec<(String, bool)> {
            let v = lignes_armement(&s, &a, c, &t);
            v[1..3].iter().map(|l| (l.texte.split_once(" : ").unwrap().1.to_owned(), !l.boutons.is_empty())).collect()
        };
        let plein = s.aeronefs[0];
        assert_eq!(
            lignes(plein),
            [
                ("à bord : 20/20".to_owned(), false),
                ("des passagers ou du fret, sans eau ni retardant".to_owned(), true)
            ]
        );
        let charge = AeronefVue { emport: 0, chargement: 1, passagers: 8, ..plein };
        assert_eq!(
            lignes(charge),
            [
                ("pas avec des passagers ou du fret à bord".to_owned(), false),
                ("en place : des passagers ou du fret".to_owned(), false)
            ]
        );
    }
}
