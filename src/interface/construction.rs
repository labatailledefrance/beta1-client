//! Panneaux de l'affichage Construction (F2) : catégories, éléments du
//! catalogue, plans ([`super::plans`]), fiche de l'élément choisi (coût détaillé, d'une ligne entière pendant
//! un glisser, et stock des dépôts à sa portée des matériaux, remblai et sa coupe ([`coupe`]), bâtisseurs,
//! durée selon leur nombre, emprise, effet sur les zombies, ce que rend son démontage), l'outil Démonter, la
//! liste des chantiers, réparations et démontages proches avec le total de ce qui leur
//! manque, et l'étiquette qui suit le fantôme (accroche, remblai,
//! touches). Le fantôme lui-même et la pose sont dans [`crate::constructions`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::{Catalogue, Categorie, IdConstruction, IdRessource, TypeConstruction, TypeUnite};
use beta1_common::geo::Pos;
use beta1_common::protocol::DepotVue;

use super::defilement::{self, Borne, MARGE};
use super::renvois::mener;
use super::{Affichage, BARRE, PanneauDe, SourisSurInterface, SurBarre, coupe, panneau, plans};
use crate::apercus::{Sujet, vignette};
use crate::app::{SelectionRes, StateRes, VueRes};
use crate::charte::*;
use crate::constructions::{Accroche, Onglet, Outil, Pose, Prendre, face_aux_zombies};
use crate::encyclopedie::{Rubrique, entree};
use crate::nombres::nombre;
use crate::options::elements::Element;
use crate::textes::{Textes, minuscule};

#[derive(Component)]
pub(super) struct BoutonOnglet(Onglet);
/// Outil Déplacer ou Démonter, au bout des catégories.
#[derive(Component)]
pub(super) struct BoutonOutil(Outil);
#[derive(Component)]
pub(super) struct RangeeElements;
/// Carte d'un élément ou d'un plan : ce qu'elle met en main.
#[derive(Component)]
pub(super) struct BoutonElement(Outil);
#[derive(Component)]
pub(super) struct Fiche;
#[derive(Component)]
pub(super) struct EtiquetteFantome;
#[derive(Component)]
pub(super) struct ListeChantiers;

/// Largeur de la carte d'un élément (px) : quatre par rangée.
const CARTE: f32 = 132.0;
/// Image d'une carte (px) : aperçu 3D, ou vue de dessus d'un plan aux mêmes proportions.
const LARGEUR_IMAGE: f32 = CARTE - 14.0;
const HAUTEUR_IMAGE: f32 = 74.0;
/// Rayon autour du centre de la vue où l'on liste les chantiers (m).
const RAYON_LISTE: f32 = 2000.0;
/// Chantiers listés au plus, les bloqués d'abord, puis les plus proches.
const LIGNES_CHANTIERS: usize = 8;

/// Remblai (m³) à partir duquel on en parle.
pub(super) const REMBLAI_DIT: f32 = 0.05;

/// Une ligne de fiche ou de liste : texte de gauche, texte de droite, couleur.
pub(super) type Ligne = (String, String, Color);

/// Nom d'un onglet.
fn nom_onglet(o: Onglet) -> &'static str {
    match o {
        Onglet::Categorie(Categorie::Defenses) => "Défenses",
        Onglet::Categorie(Categorie::Franchissement) => "Franchissement",
        Onglet::Categorie(Categorie::Soutien) => "Soutien",
        Onglet::Plans => "Plans",
    }
}

/// Durée en mots : « ≈ 15 min », « ≈ 1 h 30 ».
pub(super) fn duree(secondes: f32) -> String {
    let min = (secondes / 60.0).round() as u32;
    match (min / 60, min % 60) {
        (0, m) => format!("≈ {} min", m.max(1)),
        (h, 0) => format!("≈ {h} h"),
        (h, m) => format!("≈ {h} h {m:02}"),
    }
}

/// Stock d'une ressource dans les dépôts ouverts à portée de `p` : dans leur rayon, ou à moins de
/// `portee` (la portée des matériaux d'un chantier : les bâtisseurs portent) ; ce qui est sur
/// palettes ne se distribue pas (D-05).
pub(super) fn a_portee(depots: &[DepotVue], p: Pos, portee: f32, ressource: IdRessource) -> Option<f32> {
    let mut total = None;
    for d in depots.iter().filter(|d| !d.ferme && d.pos.distance(p) <= d.rayon.max(portee)) {
        if let Some(q) = crate::emballage::disponible(d, ressource.0) {
            *total.get_or_insert(0.0) += q;
        }
    }
    total
}

/// Panneaux de l'affichage Construction (à la création de l'interface).
pub(super) fn poser(commands: &mut Commands) {
    let gauche = panneau(
        commands,
        Node {
            position_type: PositionType::Absolute,
            left: px(16),
            bottom: px(BARRE + MARGE),
            width: px(600),
            ..default()
        },
        (PanneauDe(Affichage::Construction), Element::Construction, SurBarre),
    );
    commands.entity(gauche).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 8.0)).with_children(|i| {
            i.spawn(titre("Construction", 26.0));
            let onglets = Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(6), ..default() };
            i.spawn(onglets).with_children(|r| {
                for o in Categorie::TOUTES.map(Onglet::Categorie).into_iter().chain([Onglet::Plans]) {
                    r.spawn((
                        BoutonOnglet(o),
                        RelativeCursorPosition::default(),
                        Node { padding: UiRect::axes(px(10), px(2)), border: UiRect::all(px(1)), ..default() },
                        BackgroundColor(CADRE),
                        BorderColor::all(TRAIT),
                        children![texte(nom_onglet(o), 19.0, PAPIER)],
                    ));
                }
                for (outil, nom, marge) in [(Outil::Deplacer, "Déplacer", auto()), (Outil::Demonter, "Démonter", px(0))] {
                    r.spawn((
                        BoutonOutil(outil),
                        RelativeCursorPosition::default(),
                        Node {
                            padding: UiRect::axes(px(10), px(2)),
                            border: UiRect::all(px(1)),
                            margin: UiRect::left(marge),
                            ..default()
                        },
                        BackgroundColor(CADRE),
                        BorderColor::all(TRAIT),
                        children![texte(nom, 19.0, PAPIER)],
                    ));
                }
            });
            let rangee = Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(8), ..default() };
            defilement::poser(i, gauche, rangee, RangeeElements);
            i.spawn(texte(
                "Clic : poser · glisser : une ligne · Maj : au-dessus · R : pivoter · Alt : pose libre · Échap : lâcher",
                17.0,
                DOUX,
            ));
        });
    });
    // À droite du catalogue, une colonne : les chantiers proches, puis la fiche de l'élément
    // choisi, en bas (assez étroit pour laisser la place à la minicarte en 1600 de large).
    let colonne = commands
        .spawn((
            Element::Construction,
            SurBarre,
            Node {
                position_type: PositionType::Absolute,
                left: px(628),
                bottom: px(BARRE + MARGE),
                flex_direction: FlexDirection::Column,
                row_gap: px(12),
                ..default()
            },
        ))
        .id();
    let chantiers = panneau(commands, Node { width: px(380), ..default() }, PanneauDe(Affichage::Construction));
    commands.entity(chantiers).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 0.0)).with_children(|i| {
            // La fiche passe d'abord : la liste défile dans ce qu'elle lui laisse de la colonne.
            let lignes = Node { flex_direction: FlexDirection::Column, row_gap: px(3), ..default() };
            defilement::poser_dans(i, chantiers, Borne::seul(colonne), lignes, ListeChantiers);
        });
    });
    let droite = panneau(commands, Node { width: px(380), ..default() }, PanneauDe(Affichage::Construction));
    commands.entity(droite).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 0.0)).with_children(|i| {
            let lignes = Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() };
            defilement::poser(i, droite, lignes, Fiche);
        });
    });
    commands.entity(colonne).add_children(&[chantiers, droite]);
    commands.spawn((
        EtiquetteFantome,
        Element::Bulles,
        Node {
            position_type: PositionType::Absolute,
            padding: UiRect::axes(px(8), px(3)),
            border: UiRect::all(px(2)),
            flex_direction: FlexDirection::Column,
            display: Display::None,
            ..default()
        },
        BackgroundColor(PANNEAU),
        BorderColor::all(AMI),
        GlobalZIndex(5),
    ));
}

/// Le premier de ce que montre un onglet, à prendre en main.
fn premier(c: &Catalogue, o: Onglet) -> Outil {
    match o {
        Onglet::Categorie(x) => {
            let k = c.constructions().iter().position(|t| t.categorie == x);
            k.map_or(Outil::Aucun, |k| Outil::Element(k as u16))
        }
        Onglet::Plans if c.plans().is_empty() => Outil::Aucun,
        Onglet::Plans => Outil::Plan(0),
    }
}

/// Clics sur les onglets et les cartes ; rangée des cartes de l'onglet.
#[allow(clippy::too_many_arguments)]
pub(super) fn choisir(
    mut commands: Commands,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    souris: Res<ButtonInput<MouseButton>>,
    a: Res<Affichage>,
    (pose, mut prendre): (Res<Pose>, MessageWriter<Prendre>),
    mut onglets: Query<(&BoutonOnglet, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor)>,
    mut cartes: Query<
        (&BoutonElement, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor),
        Without<BoutonOnglet>,
    >,
    rangee: Query<Entity, With<RangeeElements>>,
    mut images: ResMut<Assets<Image>>,
    mut faite: Local<Option<(Onglet, usize, usize, bool)>>,
) {
    let Some(c) = &state.0.catalogue else { return };
    let clic = *a == Affichage::Construction && souris.just_pressed(MouseButton::Left);
    for (b, r, mut fond, mut bord) in &mut onglets {
        if clic && r.cursor_over() && pose.onglet != b.0 {
            prendre.write(Prendre::Onglet(b.0, premier(c, b.0)));
        }
        let (f, t) = if pose.onglet == b.0 { (ACTIF, PAPIER) } else { (CADRE, TRAIT) };
        if fond.0 != f {
            fond.0 = f;
        }
        bord.set_if_neq(BorderColor::all(t));
    }
    for (b, r, mut fond, mut bord) in &mut cartes {
        if clic && r.cursor_over() {
            prendre.write(Prendre::Outil(b.0));
        }
        let (f, t) = match (pose.outil == b.0, r.cursor_over()) {
            (true, _) => (AMI_FOND, AMI),
            (false, true) => (ACTIF, PAPIER),
            (false, false) => (CADRE, TRAIT),
        };
        if fond.0 != f {
            fond.0 = f;
        }
        bord.set_if_neq(BorderColor::all(t));
    }
    // Rangée, au premier regard sur ce panneau : refaite quand l'onglet ou le catalogue change, ou que l'affichage (les
    // modèles) arrive.
    let voulue = (pose.onglet, c.constructions().len(), c.plans().len(), state.0.affichage.is_some());
    let (Some(textes), Ok(r)) = (&sel.textes, rangee.single()) else { return };
    if *a != Affichage::Construction || *faite == Some(voulue) {
        return;
    }
    *faite = Some(voulue);
    commands.entity(r).despawn_children();
    commands.entity(r).with_children(|g| match pose.onglet {
        Onglet::Categorie(x) => cartes_elements(g, c, textes, state.0.affichage.as_ref(), x),
        Onglet::Plans => cartes_plans(g, c, textes, &mut images),
    });
}

/// Une carte : ce qu'elle met en main, son image (posée par `image`), un nom et un détail.
fn carte(
    g: &mut ChildSpawnerCommands,
    outil: Outil,
    image: impl FnOnce(&mut ChildSpawnerCommands),
    (nom, detail): (String, String),
) {
    let fiche = match outil {
        Outil::Element(k) => Some(entree(Rubrique::Constructions, k)),
        _ => None,
    };
    let mut e = g.spawn((
        BoutonElement(outil),
        RelativeCursorPosition::default(),
        // Hauteur minimale seulement : un nom ou un coût sur deux lignes (police, échelle)
        // agrandit la carte, et toute sa rangée avec elle, au lieu de déborder.
        Node {
            width: px(CARTE),
            min_height: px(60),
            padding: UiRect::axes(px(6), px(4)),
            row_gap: px(4),
            border: UiRect::all(px(1)),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::SpaceBetween,
            ..default()
        },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
    ));
    mener(&mut e, fiche);
    e.with_children(|b| {
        image(b);
        b.spawn(texte(nom, 19.0, PAPIER));
        b.spawn(texte(detail, 15.0, DOUX));
    });
}

/// Cartes des éléments d'une catégorie : aperçu 3D, nom, premier matériau.
fn cartes_elements(
    g: &mut ChildSpawnerCommands,
    c: &Catalogue,
    textes: &Textes,
    affichage: Option<&beta1_common::affichage::Affichage>,
    categorie: Categorie,
) {
    let elements = || c.constructions().iter().enumerate().filter(|(_, t)| t.categorie == categorie);
    for (k, t) in elements() {
        let k = k as u16;
        let cout = t.cout.first().map_or_else(|| "terre sur place".to_owned(), |(r, q)| textes.compte(c, *r, *q));
        let apercu = |b: &mut ChildSpawnerCommands| {
            if let Some(m) = Sujet::construction(c, affichage, k) {
                b.spawn(vignette(m, LARGEUR_IMAGE));
            }
        };
        carte(g, Outil::Element(k), apercu, (textes.nom_construction(c, k), cout));
    }
    if elements().next().is_none() {
        g.spawn(texte("Rien encore dans cette catégorie.", 18.0, DOUX));
    }
}

/// Cartes des plans : vue de dessus, nom, nombre d'éléments.
fn cartes_plans(g: &mut ChildSpawnerCommands, c: &Catalogue, textes: &Textes, images: &mut Assets<Image>) {
    // Deux pixels d'image par pixel d'interface : net jusqu'à l'échelle 2.
    let taille = (2 * LARGEUR_IMAGE as u32, 2 * HAUTEUR_IMAGE as u32);
    for (k, p) in c.plans().iter().enumerate() {
        let image = images.add(plans::vue_de_dessus(c, p, taille));
        let dessin = |b: &mut ChildSpawnerCommands| {
            let node = Node { width: px(LARGEUR_IMAGE), height: px(HAUTEUR_IMAGE), flex_shrink: 0.0, ..default() };
            b.spawn((ImageNode::new(image), node));
        };
        let detail = format!("{} éléments", p.elements.len());
        carte(g, Outil::Plan(k as u16), dessin, (textes.nom_plan(c, k as u16), detail));
    }
    if c.plans().is_empty() {
        g.spawn(texte("Aucun plan dans les mods de ce serveur.", 18.0, DOUX));
    }
}

/// Clic sur l'outil Déplacer ou Démonter : pris en main, ou rangé.
pub(super) fn outils(
    souris: Res<ButtonInput<MouseButton>>,
    a: Res<Affichage>,
    (pose, mut prendre): (Res<Pose>, MessageWriter<Prendre>),
    mut boutons: Query<(&BoutonOutil, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor)>,
) {
    let clic = *a == Affichage::Construction && souris.just_pressed(MouseButton::Left);
    if let Some((b, ..)) = boutons.iter().find(|x| clic && x.1.cursor_over()) {
        prendre.write(Prendre::Basculer(b.0));
    }
    for (b, r, mut fond, mut bord) in &mut boutons {
        let (f, t) = match (pose.outil == b.0, r.cursor_over()) {
            (true, _) => (AMI_FOND, AMI),
            (false, true) => (ACTIF, PAPIER),
            (false, false) => (CADRE, TRAIT),
        };
        if fond.0 != f {
            fond.0 = f;
        }
        bord.set_if_neq(BorderColor::all(t));
    }
}

/// Fiche de l'outil Déplacer.
fn lignes_deplacement() -> Vec<Ligne> {
    let l = |a: &str, b: &str| (a.to_owned(), b.to_owned(), PAPIER);
    vec![
        l("Déplacer", ""),
        l("Se déplace", "ce qui se relève sans perte"),
        l("Clic", "prendre tout ce qui se touche"),
        l("Maj + clic", "cet élément seulement"),
        l("R", "le pivoter"),
        l("Second clic", "le poser ici, relevé là-bas"),
        l("Échap", "ranger l'outil"),
    ]
}

/// Fiche de l'outil Démonter.
fn lignes_demontage() -> Vec<Ligne> {
    let l = |a: &str, b: &str| (a.to_owned(), b.to_owned(), PAPIER);
    vec![
        l("Démonter", ""),
        l("Clic", "la construction et ce qu'elle porte"),
        l("Maj + clic", "l'élément du haut seulement"),
        l("Sur une construction à démonter", "y renoncer"),
        l("Matériaux", "une part, laissée au sol"),
        l("Un chantier", "supprimé aussitôt"),
        l("Échap", "ranger l'outil"),
    ]
}

/// Ce qui se lève demande une grue parmi ses bâtisseurs ; `choisie` : la sélection en a une.
pub(super) fn ligne_grue(choisie: bool) -> Ligne {
    let (dit, couleur) = if choisie {
        ("dans la sélection", PAPIER)
    } else {
        ("indispensable, à envoyer avec les bâtisseurs", CUIVRE)
    };
    ("Grue".to_owned(), dit.to_owned(), couleur)
}

/// Lignes de la fiche de l'élément `t` (`n` éléments d'une ligne), sur `terre` m³ de remblai en tout.
#[allow(clippy::too_many_arguments)]
fn lignes_fiche(
    t: &TypeConstruction,
    c: &Catalogue,
    textes: &Textes,
    terre: f32,
    depots: &[DepotVue],
    ici: Pos,
    batisseurs_choisis: &[&TypeUnite],
    n: usize,
) -> Vec<Ligne> {
    let mut l = Vec::new();
    if n > 1 {
        l.push((format!("Ligne de {n} éléments"), String::new(), PAPIER));
    }
    l.push(("Coût".to_owned(), "qté · à portée".to_owned(), DOUX));
    let mut manque = Vec::new();
    for (r, q) in &t.cout {
        let q = &(q * n as f32);
        let nom = textes.nom_ressource(c, *r);
        let dispo = a_portee(depots, ici, t.portee_materiaux, *r);
        let (txt, couleur) = match dispo {
            Some(d) if d >= *q => (nombre(d), PAPIER),
            Some(d) => {
                manque.push(textes.compte(c, *r, q - d));
                (nombre(d), KO)
            }
            None => {
                manque.push(textes.compte(c, *r, *q));
                ("aucun dépôt".to_owned(), KO)
            }
        };
        l.push((nom, format!("{} · {txt}", nombre(*q)), couleur));
    }
    // Une ligne : la durée d'un élément moyen.
    let travail = t.duree_sur(terre / n as f32);
    if terre > REMBLAI_DIT {
        let plus = duree(travail - t.duree);
        l.push(("Terre de remblai".to_owned(), format!("{} m³ · {plus} de plus", nombre(terre)), PAPIER));
    }
    if !manque.is_empty() {
        l.push((format!("Manque {} : le chantier attendra une livraison.", manque.join(", ")), String::new(), CUIVRE));
    }
    let types: Vec<String> = t.batisseurs.iter().map(|b| minuscule(&textes.nom_unite(c, b.0))).collect();
    l.push(("Bâtisseurs".to_owned(), format!("{} au moins · {}", t.batisseurs_min, types.join(", ")), PAPIER));
    if !t.regiments.is_empty() {
        l.push(("Réservé à".to_owned(), textes.noms_regiments(c, &t.regiments), PAPIER));
    }
    // Un engin du génie vaut plusieurs bâtisseurs.
    let bras: u32 = batisseurs_choisis.iter().map(|u| u32::from(u.bras())).sum();
    let choisis = match batisseurs_choisis.len() {
        0 => ("aucun : il attendra qu'on en envoie".to_owned(), CUIVRE),
        n if bras as usize == n => (format!("{n} dans la sélection"), PAPIER),
        n => (format!("{n} dans la sélection, qui en valent {bras}"), PAPIER),
    };
    l.push(("Choisis".to_owned(), choisis.0, choisis.1));
    if t.levage {
        l.push(ligne_grue(batisseurs_choisis.iter().any(|u| u.vehicule.is_some())));
    }
    l.push((
        "Durée".to_owned(),
        format!("{} à {} · {} à {}", duree(travail), t.batisseurs_min, duree(travail / 2.0), 2 * t.batisseurs_min),
        PAPIER,
    ));
    l.push(("Matériaux".to_owned(), format!("dépôts à {} m", nombre(t.portee_materiaux)), PAPIER));
    let sens = if t.terrassement.is_some_and(|x| x.creuse) { "prof." } else { "haut." };
    l.push((
        "Emprise".to_owned(),
        format!("{} × {} m, {sens} {} m", nombre(t.longueur), nombre(t.largeur), nombre(t.hauteur)),
        PAPIER,
    ));
    if t.niveaux > 1 {
        l.push(("Empilable".to_owned(), format!("{} niveaux", t.niveaux), PAPIER));
    }
    if let Some(f) = c.zombies().first().and_then(|z| face_aux_zombies(t, z)) {
        l.push(("Zombies".to_owned(), f, PAPIER));
    }
    if let Some(rayon) = t.depot {
        l.push(("Dépôt".to_owned(), format!("sert les unités à {} m", nombre(rayon)), PAPIER));
    }
    let rendu = nombre((t.solidite.recuperation * 100.0).round());
    let demontage = format!("{} · rend {rendu} % des matériaux", duree(travail * t.solidite.demontage));
    l.push(("Démontage".to_owned(), demontage, PAPIER));
    l
}

/// Fiche de l'élément choisi, refaite quand ce qu'elle montre change.
pub(super) fn fiche(
    mut commands: Commands,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    vue: Res<VueRes>,
    pose: Res<Pose>,
    fiche: Query<Entity, With<Fiche>>,
    mut faite: Local<(Vec<Ligne>, Option<coupe::Coupe>)>,
) {
    let (Some(c), Some(textes), Some(v)) = (&state.0.catalogue, &sel.textes, &vue.0) else { return };
    let Ok(f) = fiche.single() else { return };
    let mut en_coupe = None;
    let choisies = || state.0.unites.iter().filter(|u| sel.selection.0.contains(&u.numero));
    let depots = &state.0.depots;
    let voulue = match pose.outil {
        Outil::Element(g) => {
            let Some(t) = c.constructions().get(usize::from(g)) else { return };
            let ici = pose.placement.as_ref().map_or(v.centre, |p| p.pos);
            let sait = choisies().filter(|u| state.0.sait_batir(t, u));
            let choisis: Vec<&TypeUnite> = sait.filter_map(|u| c.unites().get(usize::from(u.genre))).collect();
            let mut l = vec![(textes.nom_construction(c, g), String::new(), PAPIER)];
            let retenus = || pose.ligne.iter().flat_map(|x| &x.elements).filter(|e| e.refus.is_none());
            let (n, terre) = match &pose.placement {
                Some(p) if retenus().next().is_none() => (1, p.remblai),
                _ => (retenus().count().max(1), retenus().map(|e| e.remblai).sum()),
            };
            l.extend(lignes_fiche(t, c, textes, terre, depots, ici, &choisis, n));
            en_coupe = pose.placement.as_ref().and_then(|p| coupe::Coupe::de(t, p));
            l
        }
        Outil::Plan(k) => {
            let ici = pose.plan.as_ref().map_or(v.centre, |p| p.pivot);
            // Types des unités choisies, un par unité.
            let genres: Vec<u16> = choisies().map(|u| u.genre).collect();
            plans::lignes_plan((c, textes), k, pose.plan.as_ref(), depots, ici, &genres)
        }
        Outil::Demonter => lignes_demontage(),
        Outil::Deplacer => lignes_deplacement(),
        Outil::Aucun => vec![("Choisissez un élément ou un plan à construire.".to_owned(), String::new(), DOUX)],
    };
    let voulue = (voulue, en_coupe);
    if *faite == voulue {
        return;
    }
    commands.entity(f).despawn_children();
    commands.entity(f).with_children(|i| {
        for (k, (gauche, droite, couleur)) in voulue.0.iter().enumerate() {
            if k == 0 && pose.outil != Outil::Aucun {
                i.spawn(titre(gauche, 24.0));
                continue;
            }
            i.spawn(Node { justify_content: JustifyContent::SpaceBetween, column_gap: px(12), ..default() })
                .with_children(|r| {
                    r.spawn(texte(gauche.clone(), 18.0, if droite.is_empty() { *couleur } else { DOUX }));
                    if !droite.is_empty() {
                        r.spawn(texte(droite.clone(), 18.0, *couleur));
                    }
                });
        }
        if let Some(x) = &voulue.1 {
            coupe::poser(i, x);
        }
    });
    *faite = voulue;
}

/// Lignes de la liste des chantiers (réparations et démontages compris) à moins de
/// [`RAYON_LISTE`] de `centre` : le compte (et des
/// bloqués), les [`LIGNES_CHANTIERS`] premiers (bloqués d'abord, puis les plus proches), et le
/// total de ce qui manque à tous ceux de la liste, qu'aucun dépôt à leur portée n'a.
fn lignes_chantiers(state: &crate::state::ClientState, c: &Catalogue, textes: &Textes, centre: Pos) -> Vec<Ligne> {
    let mut chantiers: Vec<(bool, f32, beta1_common::geo::TileId, &beta1_common::protocol::ConstructionVue)> = state
        .constructions
        .iter()
        .flat_map(|(t, l)| l.iter().map(move |x| (*t, x)))
        .filter(|(_, x)| x.ouverte())
        .map(|(t, x)| {
            (crate::constructions::cause_blocage(x).is_some(), Pos { tile: t, local: x.local }.distance(centre), t, x)
        })
        .filter(|x| x.1 <= RAYON_LISTE)
        .collect();
    if chantiers.is_empty() {
        return vec![("Aucun chantier à moins de 2 km.".to_owned(), String::new(), DOUX)];
    }
    chantiers.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
    let bloques = chantiers.iter().filter(|x| x.0).count();
    let mut l = vec![(
        format!("Chantiers · {}", chantiers.len()),
        if bloques > 0 { format!("{bloques} bloqués") } else { String::new() },
        PAPIER,
    )];
    for (bloque, d, _, x) in chantiers.iter().take(LIGNES_CHANTIERS) {
        let levage = c.construction(IdConstruction(x.genre)).is_some_and(|t| t.levage);
        let etat = crate::constructions::etat_ouvrage(x, levage);
        let etat = etat.strip_prefix("Chantier · ").unwrap_or(&etat).to_owned();
        l.push((
            format!("{} · {etat}", textes.nom_construction(c, x.genre)),
            format!("{} m", nombre(*d)),
            if *bloque { KO } else { DOUX },
        ));
    }
    if chantiers.len() > LIGNES_CHANTIERS {
        l.push((format!("et {} autres", chantiers.len() - LIGNES_CHANTIERS), String::new(), DOUX));
    }
    // Ce qui manque, à livrer : total par ressource sur les chantiers de la liste.
    let mut total: std::collections::BTreeMap<u16, f32> = std::collections::BTreeMap::new();
    for (_, _, t, x) in &chantiers {
        for m in state.manques.get(t).into_iter().flatten().filter(|m| m.numero == x.numero) {
            *total.entry(m.ressource).or_insert(0.0) += m.quantite;
        }
    }
    if total.is_empty() {
        l.push(("Rien ne manque à livrer.".to_owned(), String::new(), DOUX));
    } else {
        l.push(("Manque, à livrer".to_owned(), String::new(), CUIVRE));
        for (r, q) in total {
            l.push((textes.nom_ressource(c, IdRessource(r)), nombre(q), CUIVRE));
        }
    }
    l
}

/// Liste des chantiers proches, refaite quand elle change.
pub(super) fn liste_chantiers(
    mut commands: Commands,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    vue: Res<VueRes>,
    a: Res<Affichage>,
    liste: Query<Entity, With<ListeChantiers>>,
    mut faite: Local<Vec<Ligne>>,
) {
    let (Some(c), Some(textes), Some(v), true) =
        (&state.0.catalogue, &sel.textes, &vue.0, *a == Affichage::Construction)
    else {
        return;
    };
    let Ok(e) = liste.single() else { return };
    let voulue = lignes_chantiers(&state.0, c, textes, v.centre);
    if *faite == voulue {
        return;
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|i| {
        for (k, (gauche, droite, couleur)) in voulue.iter().enumerate() {
            if k == 0 {
                i.spawn(Node { justify_content: JustifyContent::SpaceBetween, column_gap: px(12), ..default() })
                    .with_children(|r| {
                        r.spawn(titre(gauche, 22.0));
                        r.spawn(texte(droite.clone(), 18.0, KO));
                    });
                continue;
            }
            i.spawn(Node { justify_content: JustifyContent::SpaceBetween, column_gap: px(12), ..default() })
                .with_children(|r| {
                    r.spawn(texte(gauche.clone(), 17.0, *couleur));
                    if !droite.is_empty() {
                        r.spawn(texte(droite.clone(), 17.0, *couleur));
                    }
                });
        }
    });
    *faite = voulue;
}

/// Ce que dit l'étiquette près du fantôme d'un élément (accroche, remblai ou refus) ou d'un plan
/// (chantiers, impossibles), les touches, et si rien ne peut se poser là ; `None` sans fantôme.
fn textes_etiquette(pose: &Pose, nom: impl Fn(u16) -> String) -> Option<(String, &'static str, bool)> {
    if let Some(p) = &pose.plan {
        let total = p.elements.len();
        let quoi = if p.plan.is_some() { "chantiers" } else { "à déplacer" };
        let t = match p.impossibles() {
            (0, _) => format!("{total} {quoi}"),
            (n, raison) => format!("{} {quoi} · {n} impossibles : {}", total - n, raison.unwrap_or_default()),
        };
        return Some((t, "clic : tout poser · R pivoter · Échap lâcher", p.impossibles().0 == total));
    }
    let p = pose.placement.as_ref()?;
    let haut = match (p.refus, p.accroche) {
        (Some(r), _) => r.to_owned(),
        (None, Accroche::Libre) => "Pose libre".to_owned(),
        (None, Accroche::Cote(g)) => format!("Accroché au {} voisin", minuscule(&nom(g))),
        (None, Accroche::Dessus) => format!("Empilé sur le {} (niveau {})", minuscule(&nom(p.genre)), p.niveau + 1),
    };
    let haut = if p.remblai > REMBLAI_DIT { format!("{haut} · remblai {} m³", nombre(p.remblai)) } else { haut };
    let touches = "clic : poser · glisser : une ligne · Maj : dessus · R pivoter · Alt pose libre";
    Some((haut, touches, p.refus.is_some()))
}

/// Étiquette près du fantôme ([`textes_etiquette`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn etiquette(
    mut commands: Commands,
    a: Res<Affichage>,
    pose: Res<Pose>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    interface: Res<SourisSurInterface>,
    fenetres: Query<&Window>,
    mut etiquette: Query<(Entity, &mut Node, &mut BorderColor), With<EtiquetteFantome>>,
    mut faite: Local<Option<(String, &'static str, bool)>>,
) {
    let Ok((e, mut n, mut bord)) = etiquette.single_mut() else { return };
    let curseur = fenetres.single().ok().and_then(|f| f.cursor_position());
    let nom = |g: u16| match (&sel.textes, &state.0.catalogue) {
        (Some(t), Some(c)) => t.nom_construction(c, g),
        _ => format!("{g}"),
    };
    let voulue = textes_etiquette(&pose, nom).filter(|_| *a == Affichage::Construction && !interface.0);
    let (Some(voulue), Some(curseur)) = (voulue, curseur) else {
        crate::charte::cacher(&mut n);
        return;
    };
    crate::charte::placer(&mut n, curseur / crate::accessibilite::echelle_de(Element::Bulles) + Vec2::new(24.0, -64.0));
    if faite.as_ref() == Some(&voulue) {
        return;
    }
    *bord = BorderColor::all(if voulue.2 { ZOMBIE } else { AMI });
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|i| {
        i.spawn(texte(voulue.0.clone(), 18.0, PAPIER));
        i.spawn(texte(voulue.1, 16.0, DOUX));
    });
    *faite = Some(voulue);
}

#[cfg(test)]
mod essai;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durees() {
        assert_eq!(duree(900.0), "≈ 15 min");
        assert_eq!(duree(10.0), "≈ 1 min");
        assert_eq!(duree(5400.0), "≈ 1 h 30");
        assert_eq!(duree(7200.0), "≈ 2 h");
    }

    #[test]
    fn stock_a_portee() {
        let ici = Pos { tile: beta1_common::geo::TileId { ix: 396, iy: 6931 }, local: [0.0; 2] };
        let d = |numero, x: f32, q| DepotVue {
            numero,
            pos: ici.offset([x, 0.0]),
            rayon: 600.0,
            stocks: vec![(3, q)],
            emballes: vec![],
            conteneurs: vec![],
            mairie: false,
            ferme: false,
            navire: None,
            fosse: None,
            ruine: None,
        };
        let depots = [d(0, 100.0, 40.0), d(1, 500.0, 8.0), d(2, 900.0, 100.0)];
        assert_eq!(a_portee(&depots, ici, 0.0, IdRessource(3)), Some(48.0));
        assert_eq!(a_portee(&depots, ici, 0.0, IdRessource(0)), None);
        // La portée des matériaux d'un chantier : les bâtisseurs portent depuis plus loin.
        assert_eq!(a_portee(&depots, ici, 1000.0, IdRessource(3)), Some(148.0));
        // Un lieu sans sa garnison ne donne rien.
        let ferme = [DepotVue { ferme: true, ..d(0, 100.0, 40.0) }];
        assert_eq!(a_portee(&ferme, ici, 0.0, IdRessource(3)), None);
    }
}
