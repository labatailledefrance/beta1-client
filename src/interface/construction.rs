//! Panneaux de l'affichage Construction (F2) : catégories, éléments du
//! catalogue, fiche de l'élément choisi (coût détaillé, d'une ligne entière pendant
//! un glisser, et stock des dépôts à sa portée des matériaux, remblai, bâtisseurs,
//! durée selon leur nombre, emprise, ce que rend son démontage), l'outil Démonter, la
//! liste des chantiers, réparations et démontages proches avec le total de ce qui leur
//! manque, et l'étiquette qui suit le fantôme (accroche, remblai,
//! touches). Le fantôme lui-même et la pose sont dans [`crate::constructions`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::{Catalogue, Categorie, IdRessource, TypeConstruction};
use beta1_common::geo::Pos;
use beta1_common::protocol::DepotVue;

use super::defilement::{self, Borne, MARGE};
use super::{Affichage, BARRE, PanneauDe, SourisSurInterface, panneau};
use crate::apercus::{Sujet, vignette};
use crate::app::{SelectionRes, StateRes, VueRes};
use crate::charte::*;
use crate::constructions::{Accroche, Placement, Pose};
use crate::nombres::nombre;
use crate::textes::Textes;

#[derive(Component)]
pub(super) struct BoutonCategorie(Categorie);
/// Outil Démonter, au bout des catégories.
#[derive(Component)]
pub(super) struct BoutonDemonter;
#[derive(Component)]
pub(super) struct RangeeElements;
#[derive(Component)]
pub(super) struct BoutonElement(u16);
#[derive(Component)]
pub(super) struct Fiche;
#[derive(Component)]
pub(super) struct EtiquetteFantome;
#[derive(Component)]
pub(super) struct ListeChantiers;

/// Largeur de la carte d'un élément (px) : quatre par rangée.
const CARTE: f32 = 132.0;
/// Rayon autour du centre de la vue où l'on liste les chantiers (m).
const RAYON_LISTE: f32 = 2000.0;
/// Chantiers listés au plus, les bloqués d'abord, puis les plus proches.
const LIGNES_CHANTIERS: usize = 8;

/// Nom d'une catégorie.
fn nom_categorie(c: Categorie) -> &'static str {
    match c {
        Categorie::Defenses => "Défenses",
        Categorie::Franchissement => "Franchissement",
        Categorie::Soutien => "Soutien",
    }
}

/// Durée en mots : « ≈ 15 min », « ≈ 1 h 30 ».
fn duree(secondes: f32) -> String {
    let min = (secondes / 60.0).round() as u32;
    match (min / 60, min % 60) {
        (0, m) => format!("≈ {} min", m.max(1)),
        (h, 0) => format!("≈ {h} h"),
        (h, m) => format!("≈ {h} h {m:02}"),
    }
}

/// Stock d'une ressource dans les dépôts à portée de `p` : dans leur rayon, ou à moins de
/// `portee` (la portée des matériaux d'un chantier : les bâtisseurs portent) ; ce qui est sur
/// palettes ne se distribue pas (D-05).
fn a_portee(depots: &[DepotVue], p: Pos, portee: f32, ressource: IdRessource) -> Option<f32> {
    let mut total = None;
    for d in depots.iter().filter(|d| d.pos.distance(p) <= d.rayon.max(portee)) {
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
        PanneauDe(Affichage::Construction),
    );
    commands.entity(gauche).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 8.0)).with_children(|i| {
            i.spawn(titre("Construction", 26.0));
            i.spawn(Node { column_gap: px(8), ..default() }).with_children(|r| {
                for c in Categorie::TOUTES {
                    r.spawn((
                        BoutonCategorie(c),
                        RelativeCursorPosition::default(),
                        Node { padding: UiRect::axes(px(10), px(2)), border: UiRect::all(px(1)), ..default() },
                        BackgroundColor(CADRE),
                        BorderColor::all(TRAIT),
                        children![texte(nom_categorie(c), 19.0, PAPIER)],
                    ));
                }
                r.spawn((
                    BoutonDemonter,
                    RelativeCursorPosition::default(),
                    Node {
                        padding: UiRect::axes(px(10), px(2)),
                        border: UiRect::all(px(1)),
                        margin: UiRect::left(auto()),
                        ..default()
                    },
                    BackgroundColor(CADRE),
                    BorderColor::all(TRAIT),
                    children![texte("Démonter", 19.0, PAPIER)],
                ));
            });
            let rangee = Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(8), ..default() };
            defilement::poser(i, gauche, rangee, RangeeElements);
            i.spawn(texte(
                "Clic : poser le chantier · glisser : une ligne · Maj : au niveau du dessus · R : pivoter · Alt : pose libre · Échap : lâcher",
                17.0,
                DOUX,
            ));
        });
    });
    // À droite du catalogue, une colonne : les chantiers proches, puis la fiche de l'élément
    // choisi, en bas (assez étroit pour laisser la place à la minicarte en 1600 de large).
    let colonne = commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            left: px(628),
            bottom: px(BARRE + MARGE),
            flex_direction: FlexDirection::Column,
            row_gap: px(12),
            ..default()
        })
        .id();
    let chantiers = panneau(commands, Node { width: px(380), ..default() }, PanneauDe(Affichage::Construction));
    commands.entity(chantiers).with_children(|p| {
        p.spawn(interieur(UiRect::all(px(10)), FlexDirection::Column, 0.0)).with_children(|i| {
            // La fiche passe d'abord : la liste défile dans ce qu'elle lui laisse de la colonne.
            let lignes = Node { flex_direction: FlexDirection::Column, row_gap: px(3), ..default() };
            defilement::poser_dans(i, chantiers, Borne::barre(colonne), lignes, ListeChantiers);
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

/// Clics sur les catégories et les éléments ; rangée des éléments de la catégorie.
#[allow(clippy::too_many_arguments)]
pub(super) fn choisir(
    mut commands: Commands,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    souris: Res<ButtonInput<MouseButton>>,
    a: Res<Affichage>,
    mut pose: ResMut<Pose>,
    mut categories: Query<(&BoutonCategorie, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor)>,
    mut elements: Query<
        (&BoutonElement, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor),
        Without<BoutonCategorie>,
    >,
    rangee: Query<Entity, With<RangeeElements>>,
    mut faite: Local<Option<(Categorie, usize, bool)>>,
) {
    let Some(c) = &state.0.catalogue else { return };
    let clic = *a == Affichage::Construction && souris.just_pressed(MouseButton::Left);
    for (b, r, mut fond, mut bord) in &mut categories {
        if clic && r.cursor_over() && pose.categorie != b.0 {
            pose.categorie = b.0;
            pose.choisir(c.constructions().iter().position(|t| t.categorie == b.0).map(|k| k as u16));
        }
        let (f, t) = if pose.categorie == b.0 { (ACTIF, PAPIER) } else { (CADRE, TRAIT) };
        if fond.0 != f {
            fond.0 = f;
        }
        *bord = BorderColor::all(t);
    }
    for (b, r, mut fond, mut bord) in &mut elements {
        if clic && r.cursor_over() {
            pose.choisir(Some(b.0));
        }
        let choisi = pose.choisi == Some(b.0);
        let (f, t) = match (choisi, r.cursor_over()) {
            (true, _) => (AMI_FOND, AMI),
            (false, true) => (ACTIF, PAPIER),
            (false, false) => (CADRE, TRAIT),
        };
        if fond.0 != f {
            fond.0 = f;
        }
        *bord = BorderColor::all(t);
    }
    // Rangée : refaite quand la catégorie ou le catalogue change, ou que l'affichage (les modèles)
    // arrive.
    let affichage = state.0.affichage.as_ref();
    let voulue = (pose.categorie, c.constructions().len(), affichage.is_some());
    if *faite == Some(voulue) || sel.textes.is_none() {
        return;
    }
    *faite = Some(voulue);
    let Ok(r) = rangee.single() else { return };
    commands.entity(r).despawn_children();
    let textes = sel.textes.as_ref();
    commands.entity(r).with_children(|g| {
        let mut aucun = true;
        for (k, t) in c.constructions().iter().enumerate().filter(|(_, t)| t.categorie == pose.categorie) {
            aucun = false;
            let nom = textes.map_or_else(|| t.id.clone(), |x| x.nom_construction(c, k as u16));
            let cout = t.cout.first().map_or_else(
                || "terre sur place".to_owned(),
                |(r, q)| {
                    let nom = textes.map_or_else(|| format!("ressource {}", r.0), |x| x.nom_ressource(c, *r));
                    format!("{} {}", nombre(*q), nom.to_lowercase())
                },
            );
            let modele = Sujet::construction(c, affichage, k as u16);
            g.spawn((
                BoutonElement(k as u16),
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
            ))
            .with_children(|b| {
                if let Some(m) = modele {
                    b.spawn(vignette(m, CARTE - 14.0));
                }
                b.spawn(texte(nom, 19.0, PAPIER));
                b.spawn(texte(cout, 15.0, DOUX));
            });
        }
        if aucun {
            g.spawn(texte("Rien encore dans cette catégorie.", 18.0, DOUX));
        }
    });
}

/// Clic sur l'outil Démonter : pris en main, ou rangé.
pub(super) fn outil_demonter(
    souris: Res<ButtonInput<MouseButton>>,
    a: Res<Affichage>,
    mut pose: ResMut<Pose>,
    mut bouton: Query<(&RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor), With<BoutonDemonter>>,
) {
    let Ok((r, mut fond, mut bord)) = bouton.single_mut() else { return };
    if *a == Affichage::Construction && r.cursor_over() && souris.just_pressed(MouseButton::Left) {
        pose.basculer_demontage();
    }
    let (f, t) = match (pose.demonter, r.cursor_over()) {
        (true, _) => (AMI_FOND, AMI),
        (false, true) => (ACTIF, PAPIER),
        (false, false) => (CADRE, TRAIT),
    };
    if fond.0 != f {
        fond.0 = f;
        *bord = BorderColor::all(t);
    }
}

/// Fiche de l'outil Démonter.
fn lignes_demontage() -> Vec<(String, String, Color)> {
    let l = |a: &str, b: &str| (a.to_owned(), b.to_owned(), PAPIER);
    vec![
        l("Démonter", ""),
        l("Clic", "la construction et ce qu'elle porte"),
        l("Maj + clic", "l'élément du haut seulement"),
        l("Sur une construction à démonter", "y renoncer"),
        l("Matériaux", "une part, laissée au sol"),
        l("Échap", "ranger l'outil"),
    ]
}

/// Lignes de la fiche de l'élément `t` (`n` éléments d'une ligne) : (texte de gauche, texte de
/// droite, couleur).
#[allow(clippy::too_many_arguments)]
fn lignes_fiche(
    t: &TypeConstruction,
    c: &Catalogue,
    textes: &Textes,
    placement: Option<&Placement>,
    depots: &[DepotVue],
    ici: Pos,
    batisseurs_choisis: usize,
    n: usize,
) -> Vec<(String, String, Color)> {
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
                manque.push(format!("{} {}", nombre(q - d), nom.to_lowercase()));
                (nombre(d), KO)
            }
            None => {
                manque.push(format!("{} {}", nombre(*q), nom.to_lowercase()));
                ("aucun dépôt".to_owned(), KO)
            }
        };
        l.push((nom, format!("{} · {txt}", nombre(*q)), couleur));
    }
    if let Some(p) = placement.filter(|p| p.remblai > 0.05) {
        l.push(("Terre de remblai".to_owned(), format!("{} m³ · sur place", nombre(p.remblai)), PAPIER));
    }
    if !manque.is_empty() {
        l.push((format!("Manque {} : le chantier attendra une livraison.", manque.join(", ")), String::new(), CUIVRE));
    }
    let types: Vec<String> = t.batisseurs.iter().map(|b| textes.nom_unite(c, b.0).to_lowercase()).collect();
    l.push(("Bâtisseurs".to_owned(), format!("{} au moins · {}", t.batisseurs_min, types.join(", ")), PAPIER));
    let choisis = match batisseurs_choisis {
        0 => ("aucun : il attendra qu'on en envoie".to_owned(), CUIVRE),
        n => (format!("{n} dans la sélection"), PAPIER),
    };
    l.push(("Choisis".to_owned(), choisis.0, choisis.1));
    l.push((
        "Durée".to_owned(),
        format!("{} à {} · {} à {}", duree(t.duree), t.batisseurs_min, duree(t.duree / 2.0), 2 * t.batisseurs_min),
        PAPIER,
    ));
    l.push(("Matériaux".to_owned(), format!("dépôts à {} m", nombre(t.portee_materiaux)), PAPIER));
    l.push((
        "Emprise".to_owned(),
        format!("{} × {} m, haut. {} m", nombre(t.longueur), nombre(t.largeur), nombre(t.hauteur)),
        PAPIER,
    ));
    if t.niveaux > 1 {
        l.push(("Empilable".to_owned(), format!("{} niveaux", t.niveaux), PAPIER));
    }
    let rendu = nombre((t.solidite.recuperation * 100.0).round());
    let demontage = format!("{} · rend {rendu} % des matériaux", duree(t.duree * t.solidite.demontage));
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
    mut faite: Local<Vec<(String, String, Color)>>,
) {
    let (Some(c), Some(textes), Some(v)) = (&state.0.catalogue, &sel.textes, &vue.0) else { return };
    let Ok(f) = fiche.single() else { return };
    let voulue = match pose.choisi.and_then(|g| c.constructions().get(usize::from(g)).map(|t| (g, t))) {
        Some((g, t)) => {
            let ici = pose.placement.as_ref().map_or(v.centre, |p| p.pos);
            let choisis = state
                .0
                .unites
                .iter()
                .filter(|u| sel.selection.0.contains(&u.numero) && t.batisseurs.iter().any(|b| b.0 == u.genre))
                .count();
            let mut l = vec![(textes.nom_construction(c, g), String::new(), PAPIER)];
            let n = pose.ligne.as_ref().map_or(1, |x| x.elements.iter().filter(|e| e.refus.is_none()).count().max(1));
            l.extend(lignes_fiche(t, c, textes, pose.placement.as_ref(), &state.0.depots, ici, choisis, n));
            l
        }
        None if pose.demonter => lignes_demontage(),
        None => vec![("Choisissez un élément à construire.".to_owned(), String::new(), DOUX)],
    };
    if *faite == voulue {
        return;
    }
    commands.entity(f).despawn_children();
    commands.entity(f).with_children(|i| {
        for (k, (gauche, droite, couleur)) in voulue.iter().enumerate() {
            if k == 0 && (pose.choisi.is_some() || pose.demonter) {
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
    });
    *faite = voulue;
}

/// Lignes de la liste des chantiers (réparations et démontages compris) à moins de
/// [`RAYON_LISTE`] de `centre` : le compte (et des
/// bloqués), les [`LIGNES_CHANTIERS`] premiers (bloqués d'abord, puis les plus proches), et le
/// total de ce qui manque à tous ceux de la liste, qu'aucun dépôt à leur portée n'a.
fn lignes_chantiers(
    state: &crate::state::ClientState,
    c: &Catalogue,
    textes: &Textes,
    centre: Pos,
) -> Vec<(String, String, Color)> {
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
        let etat = crate::constructions::etat_ouvrage(x);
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
    mut faite: Local<Vec<(String, String, Color)>>,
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

/// Étiquette près du fantôme : accroche, remblai ou refus, et les touches.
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
    mut faite: Local<Option<(String, bool)>>,
) {
    let Ok((e, mut n, mut bord)) = etiquette.single_mut() else { return };
    let curseur = fenetres.single().ok().and_then(|f| f.cursor_position());
    let (Some(p), Some(c), true, false, Some(curseur)) =
        (&pose.placement, &state.0.catalogue, *a == Affichage::Construction, interface.0, curseur)
    else {
        if n.display != Display::None {
            n.display = Display::None;
        }
        return;
    };
    n.display = Display::Flex;
    let k = crate::accessibilite::echelle_ui();
    n.left = px(curseur.x / k + 24.0);
    n.top = px(curseur.y / k - 64.0);
    let nom = |g: u16| sel.textes.as_ref().map_or_else(|| format!("{g}"), |x| x.nom_construction(c, g));
    let texte_haut = match (p.refus, p.accroche) {
        (Some(r), _) => r.to_owned(),
        (None, Accroche::Libre) => "Pose libre".to_owned(),
        (None, Accroche::Cote(g)) => format!("Accroché au {} voisin", nom(g).to_lowercase()),
        (None, Accroche::Dessus) => format!("Empilé sur le {} (niveau {})", nom(p.genre).to_lowercase(), p.niveau + 1),
    };
    let texte_haut =
        if p.remblai > 0.05 { format!("{texte_haut} · remblai {} m³", nombre(p.remblai)) } else { texte_haut };
    let voulue = (texte_haut, p.refus.is_some());
    if faite.as_ref() == Some(&voulue) {
        return;
    }
    *bord = BorderColor::all(if voulue.1 { ZOMBIE } else { AMI });
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|i| {
        i.spawn(texte(voulue.0.clone(), 18.0, PAPIER));
        i.spawn(texte("clic : poser · glisser : une ligne · Maj : dessus · R pivoter · Alt pose libre", 16.0, DOUX));
    });
    *faite = Some(voulue);
}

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
            navire: None,
        };
        let depots = [d(0, 100.0, 40.0), d(1, 500.0, 8.0), d(2, 900.0, 100.0)];
        assert_eq!(a_portee(&depots, ici, 0.0, IdRessource(3)), Some(48.0));
        assert_eq!(a_portee(&depots, ici, 0.0, IdRessource(0)), None);
        // La portée des matériaux d'un chantier : les bâtisseurs portent depuis plus loin.
        assert_eq!(a_portee(&depots, ici, 1000.0, IdRessource(3)), Some(148.0));
    }
}
