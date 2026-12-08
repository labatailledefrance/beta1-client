//! Panneaux de l'affichage Construction (F2) : catégories, éléments du
//! catalogue, fiche de l'élément choisi (coût détaillé et stock à portée des
//! dépôts, remblai, bâtisseurs, durée, emprise), et l'étiquette qui suit le
//! fantôme (accroche, remblai, touches). Le fantôme lui-même et la pose sont
//! dans [`crate::constructions`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::{Catalogue, Categorie, IdRessource, TypeConstruction};
use beta1_common::geo::Pos;
use beta1_common::protocol::DepotVue;

use super::charte::*;
use super::{Affichage, BARRE, PanneauDe, SourisSurInterface, panneau};
use crate::app::{SelectionRes, StateRes, VueRes};
use crate::constructions::{Accroche, Placement, Pose};
use crate::selection::Textes;

#[derive(Component)]
pub(super) struct BoutonCategorie(Categorie);
#[derive(Component)]
pub(super) struct RangeeElements;
#[derive(Component)]
pub(super) struct BoutonElement(u16);
#[derive(Component)]
pub(super) struct Fiche;
#[derive(Component)]
pub(super) struct EtiquetteFantome;

/// Nom d'une catégorie.
fn nom_categorie(c: Categorie) -> &'static str {
    match c {
        Categorie::Defenses => "Défenses",
        Categorie::Franchissement => "Franchissement",
        Categorie::Soutien => "Soutien",
    }
}

/// Nombre à la française : une décimale au plus, virgule.
fn nombre(x: f32) -> String {
    let r = (x * 10.0).round() / 10.0;
    if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r:.1}").replace('.', ",") }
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

/// Stock d'une ressource dans les dépôts dont le rayon couvre `p`.
fn a_portee(depots: &[DepotVue], p: Pos, ressource: IdRessource) -> Option<f32> {
    let mut total = None;
    for d in depots.iter().filter(|d| d.pos.distance(p) <= d.rayon) {
        if let Some((_, q)) = d.stocks.iter().find(|(r, _)| *r == ressource.0) {
            *total.get_or_insert(0.0) += *q;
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
            bottom: px(BARRE + 12.0),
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
            });
            i.spawn((RangeeElements, Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(8), ..default() }));
            i.spawn(texte(
                "Clic : poser le chantier · R : pivoter · Alt : pose libre · Échap : lâcher · glisser : déplacer la vue",
                17.0,
                DOUX,
            ));
        });
    });
    let droite = panneau(
        commands,
        Node {
            position_type: PositionType::Absolute,
            left: px(628),
            bottom: px(BARRE + 12.0),
            width: px(360),
            ..default()
        },
        PanneauDe(Affichage::Construction),
    );
    commands.entity(droite).with_children(|p| {
        p.spawn((Fiche, interieur(UiRect::all(px(10)), FlexDirection::Column, 4.0)));
    });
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
    mut faite: Local<Option<(Categorie, usize)>>,
) {
    let Some(c) = &state.0.catalogue else { return };
    let clic = *a == Affichage::Construction && souris.just_pressed(MouseButton::Left);
    for (b, r, mut fond, mut bord) in &mut categories {
        if clic && r.cursor_over() && pose.categorie != b.0 {
            pose.categorie = b.0;
            pose.choisi = c.constructions().iter().position(|t| t.categorie == b.0).map(|k| k as u16);
        }
        let (f, t) = if pose.categorie == b.0 { (ACTIF, PAPIER) } else { (CADRE, TRAIT) };
        if fond.0 != f {
            fond.0 = f;
        }
        *bord = BorderColor::all(t);
    }
    for (b, r, mut fond, mut bord) in &mut elements {
        if clic && r.cursor_over() {
            pose.choisi = Some(b.0);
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
    // Rangée : refaite quand la catégorie ou le catalogue change.
    let voulue = (pose.categorie, c.constructions().len());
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
            g.spawn((
                BoutonElement(k as u16),
                RelativeCursorPosition::default(),
                Node {
                    width: px(136),
                    height: px(60),
                    padding: UiRect::axes(px(6), px(4)),
                    border: UiRect::all(px(1)),
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                },
                BackgroundColor(CADRE),
                BorderColor::all(TRAIT),
                children![texte(nom, 19.0, PAPIER), texte(cout, 15.0, DOUX)],
            ));
        }
        if aucun {
            g.spawn(texte("Rien encore dans cette catégorie.", 18.0, DOUX));
        }
    });
}

/// Lignes de la fiche de l'élément `t` : (texte de gauche, texte de droite, couleur).
fn lignes_fiche(
    t: &TypeConstruction,
    c: &Catalogue,
    textes: &Textes,
    placement: Option<&Placement>,
    depots: &[DepotVue],
    ici: Pos,
    batisseurs_choisis: usize,
) -> Vec<(String, String, Color)> {
    let mut l = vec![("Coût".to_owned(), "qté · à portée".to_owned(), DOUX)];
    let mut manque = Vec::new();
    for (r, q) in &t.cout {
        let nom = textes.nom_ressource(c, *r);
        let dispo = a_portee(depots, ici, *r);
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
    l.push(("Durée".to_owned(), duree(t.duree), PAPIER));
    l.push((
        "Emprise".to_owned(),
        format!("{} × {} m, haut. {} m", nombre(t.longueur), nombre(t.largeur), nombre(t.hauteur)),
        PAPIER,
    ));
    if t.niveaux > 1 {
        l.push(("Empilable".to_owned(), format!("{} niveaux", t.niveaux), PAPIER));
    }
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
            l.extend(lignes_fiche(t, c, textes, pose.placement.as_ref(), &state.0.depots, ici, choisis));
            l
        }
        None => vec![("Choisissez un élément à construire.".to_owned(), String::new(), DOUX)],
    };
    if *faite == voulue {
        return;
    }
    commands.entity(f).despawn_children();
    commands.entity(f).with_children(|i| {
        for (k, (gauche, droite, couleur)) in voulue.iter().enumerate() {
            if k == 0 && pose.choisi.is_some() {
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
    n.left = px(curseur.x + 24.0);
    n.top = px(curseur.y - 64.0);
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
        i.spawn(texte("R pivoter · Alt pose libre · clic pour poser", 16.0, DOUX));
    });
    *faite = Some(voulue);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_et_durees() {
        assert_eq!(nombre(2.0), "2");
        assert_eq!(nombre(0.44), "0,4");
        assert_eq!(nombre(1.18), "1,2");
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
            mairie: false,
        };
        let depots = [d(0, 100.0, 40.0), d(1, 500.0, 8.0), d(2, 900.0, 100.0)];
        assert_eq!(a_portee(&depots, ici, IdRessource(3)), Some(48.0));
        assert_eq!(a_portee(&depots, ici, IdRessource(0)), None);
    }
}
