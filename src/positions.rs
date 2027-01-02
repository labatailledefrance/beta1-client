//! Toutes les unités, tous les aéronefs et tous les navires sur la carte et le globe
//! (C-02) : la position de chacun, reçue toutes les 2 s
//! ([`beta1_common::protocol::ServerMessage::Positions`]), en icône APP-6 de taille fixe
//! à l'écran (le symbole du panneau de sélection), qu'on choisit d'un clic. Comme un
//! tableau de supervision qui montre tous les nœuds du parc, pas seulement ceux du rack
//! devant soi. Celles qui sont proches de la vue (`Unites`, 5 km) sont à leur position à
//! l'estime, sans à-coups. Les navires en haute mer ([`crate::haute_mer`]) s'y ajoutent, sur leur route.
//!
//! Des icônes qui se chevauchent à l'écran sont **réunies** en une seule ([`Amas`]) :
//! celle de l'unité la plus marquante (navire, puis avion, hélicoptère, blindé…), avec
//! le nombre d'unités réunies ; un clic les choisit toutes. Avant cela, le curseur d'échelon
//! ([`echelons`]) peut n'en montrer qu'une par formation, par commandement ou par groupement tactique, avec son nom.
//! Rien sur le relief, où les unités proches ont leurs modèles. Logique pure ([`regrouper`],
//! [`sous`]) testée en natif.

use std::collections::HashMap;

use bevy::prelude::*;

use beta1_common::affichage::Affichage;
use beta1_common::catalogue::Catalogue;
use beta1_common::geo::Pos;
use beta1_common::geodesie::{self, Geo};
use beta1_common::protocol::{PositionVue, Sorte, U_MORDUE};

use crate::app::{CameraPrincipale, Extrapolees, GlobeRes, SelectionRes, StateRes, VueRes};
use crate::charte::{CUIVRE, PAPIER, texte};
use crate::globe::Globe;
use crate::interface::echelons::{Cran, Reunion};
use crate::options::elements::{Element, facteur};
use crate::symboles::{Symbole, Symboles};
use crate::vue::Vue;

pub mod echelons;

/// Taille d'une icône à l'écran (pixels logiques) : le symbole du panneau (40 × 28), réduit.
pub const LARGEUR: f32 = 30.0;
/// Hauteur d'une icône.
pub const HAUTEUR: f32 = 21.0;
/// Deux icônes plus proches que cela à l'écran sont réunies (pixels) : un peu plus
/// qu'une icône, elles ne se chevauchent pas.
const REUNION: f32 = 32.0;
/// Entre l'icône et ce qui se lit à sa droite, et ce que prend un chiffre d'un nombre seul, bords compris, ou une lettre
/// d'un nom (px d'interface).
const ECART_NOMBRE: f32 = 4.0;
const CHIFFRE: f32 = 9.0;
const LETTRE: f32 = 7.0;
/// Icônes affichées au plus (les amas au-delà ne sont pas posés).
const ICONES_MAX: usize = 2000;

/// Une icône de la carte ou du globe et les unités qu'elle réunit.
#[derive(Debug, Clone, PartialEq)]
pub struct Amas {
    /// Centre à l'écran (pixels logiques, depuis le coin haut gauche de la fenêtre).
    pub centre: Vec2,
    /// Numéros des unités réunies, croissants.
    pub numeros: Vec<u32>,
    /// Symbole montré : celui de l'unité la plus marquante.
    pub symbole: Symbole,
    /// Au moins une unité mordue.
    pub mordue: bool,
    /// Nom de la formation, du commandement ou du groupement qu'elle montre ([`echelons`]) ; vide : des unités.
    pub nom: String,
}

impl Amas {
    /// Ce qui se lit à droite de l'icône : le nom et l'effectif de ce qu'elle montre, ou le nombre d'unités réunies ;
    /// vide : une seule.
    pub fn etiquette(&self) -> String {
        match (self.nom.as_str(), self.numeros.len()) {
            ("", 0 | 1) => String::new(),
            ("", n) => n.to_string(),
            (nom, n) => format!("{nom} · {}", crate::nombres::milliers(n as u64)),
        }
    }

    /// Ce que l'icône et son étiquette prennent à l'écran (px d'interface, à l'échelle générale).
    pub fn cadre(&self) -> Rect {
        let taille = Vec2::new(LARGEUR, HAUTEUR);
        let coin = self.centre / crate::accessibilite::echelle_ui() - taille * facteur(Element::Icones) / 2.0;
        let nombre = match self.numeros.len() {
            _ if !self.nom.is_empty() => ECART_NOMBRE + LETTRE * self.etiquette().chars().count() as f32,
            0 | 1 => 0.0,
            n => ECART_NOMBRE + CHIFFRE * (n.ilog10() + 1) as f32,
        };
        Rect::from_corners(coin, coin + (taille + Vec2::X * nombre) * facteur(Element::Icones))
    }
}

/// Icônes de la carte et du globe, recalculées à chaque image.
#[derive(Resource, Debug, Default)]
pub struct IconesCarte {
    /// Les icônes sont montrées (carte ou globe, pas le relief) : le clic les vise.
    pub actives: bool,
    /// Amas à l'écran.
    pub amas: Vec<Amas>,
}

/// Rang d'un symbole : le plus marquant représente un amas.
fn rang(s: Symbole) -> u8 {
    match s {
        Symbole::Navire => 9,
        Symbole::Train => 8,
        Symbole::Avion => 7,
        Symbole::Helicoptere => 6,
        Symbole::Drone => 5,
        Symbole::Chenilles => 4,
        Symbole::Roues => 3,
        Symbole::Chef => 2,
        Symbole::Mitrailleur => 1,
        Symbole::Infanterie | Symbole::Munition => 0,
    }
}

/// Symbole d'une position, d'après le catalogue et l'affichage du serveur.
pub fn symbole(catalogue: Option<&Catalogue>, affichage: Option<&Affichage>, p: &PositionVue) -> Symbole {
    match p.sorte {
        Sorte::Navire => Symbole::Navire,
        Sorte::Train => Symbole::Train,
        Sorte::Aeronef => Symbole::aeronef(catalogue, affichage, p.genre),
        Sorte::Unite => Symbole::unite(catalogue, affichage, p.genre),
    }
}

/// Réunit les points (numéro, position à l'écran, symbole, mordue) plus proches que
/// `reunion` pixels du premier point d'un amas, dans l'ordre des numéros : le même écran
/// donne les mêmes icônes.
pub fn regrouper(points: &mut [(u32, Vec2, Symbole, bool)], reunion: f32) -> Vec<Amas> {
    points.sort_unstable_by_key(|p| p.0);
    let mut amas: Vec<Amas> = Vec::new();
    // Grille de `reunion` pixels : un amas est cherché dans les 9 cases autour du point.
    let mut grille: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    let case = |p: Vec2| ((p.x / reunion).floor() as i32, (p.y / reunion).floor() as i32);
    for &(numero, p, s, mordue) in points.iter() {
        let (cx, cy) = case(p);
        let proche = (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| (cx + dx, cy + dy)))
            .filter_map(|k| grille.get(&k))
            .flatten()
            .copied()
            .filter(|&k| amas[k].centre.distance(p) < reunion)
            .min();
        match proche {
            Some(k) => {
                let a = &mut amas[k];
                a.numeros.push(numero);
                a.mordue |= mordue;
                if rang(s) > rang(a.symbole) {
                    a.symbole = s;
                }
            }
            None => {
                grille.entry((cx, cy)).or_default().push(amas.len());
                amas.push(Amas { centre: p, numeros: vec![numero], symbole: s, mordue, nom: String::new() });
            }
        }
    }
    amas
}

/// L'amas dont l'icône est sous le point `p` de l'écran (le plus proche de son centre) ;
/// les icônes suivent l'échelle de l'interface.
pub fn sous(amas: &[Amas], p: Vec2) -> Option<&Amas> {
    let k = crate::accessibilite::echelle_de(Element::Icones);
    amas.iter()
        .filter(|a| (a.centre.x - p.x).abs() <= LARGEUR * k / 2.0 && (a.centre.y - p.y).abs() <= HAUTEUR * k / 2.0)
        .min_by(|a, b| a.centre.distance_squared(p).total_cmp(&b.centre.distance_squared(p)))
}

/// Où se dessine un point du monde : à plat sur la carte du territoire de la vue, ou sur la face visible du globe.
pub struct Planche<'a> {
    vue: &'a Vue,
    globe: Option<&'a Globe>,
    oeil: Vec3,
}

impl<'a> Planche<'a> {
    pub fn new(vue: &'a Vue, globe: &'a GlobeRes, oeil: Vec3) -> Planche<'a> {
        Planche { vue, globe: globe.globe.as_ref().filter(|g| g.actif), oeil }
    }

    /// Un point d'un territoire, à moins de `portee` mètres du centre de la carte.
    pub fn pos(&self, p: Pos, portee: f32) -> Option<Vec3> {
        match self.globe {
            Some(_) => self.geo(geodesie::geo_de(p)?, portee),
            None if p.tile.zone() == self.vue.zone() && p.distance(self.vue.centre) <= portee => {
                let m = self.vue.monde(p);
                Some(Vec3::new(m[0], m[1], 0.0))
            }
            None => None,
        }
    }

    /// Un point du globe, en haute mer peut-être.
    pub fn geo(&self, g: Geo, portee: f32) -> Option<Vec3> {
        match self.globe {
            Some(globe) => globe.face(g, self.oeil.as_dvec3()).then(|| globe.scene(geodesie::ecef(g)).as_vec3()),
            None => self.pos(geodesie::dans_zone(self.vue.zone(), g)?, portee),
        }
    }
}

/// Icônes sur la carte et le globe.
pub struct PositionsPlugin;

impl Plugin for PositionsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<IconesCarte>().init_resource::<echelons::Echelons>().add_systems(
            Update,
            (calculer, afficher).chain().in_set(crate::etapes::EtapeImage::Scene).run_if(crate::app::jeu_ouvert),
        );
    }
}

/// Amas de l'écran : chaque position, chaque navire en haute mer, ou ce que le curseur d'échelon en réunit, sur la carte
/// ou le globe ([`Planche`]) ; aucun sur le relief.
#[allow(clippy::too_many_arguments)]
pub fn calculer(
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    ex: Res<Extrapolees>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<CameraPrincipale>>,
    (sel, cran, par, temps): (Res<SelectionRes>, Res<Cran>, Res<Reunion>, Res<Time>),
    mut echelons: ResMut<echelons::Echelons>,
    mut icones: ResMut<IconesCarte>,
) {
    let (Some(v), Ok(f), Ok((cam, gt))) = (&vue.0, fenetres.single(), cameras.single()) else {
        icones.actives = false;
        return;
    };
    icones.actives = globe.actif() || v.distance(f.height()) > crate::relief::VISIBLE;
    icones.amas.clear();
    let s = &state.0;
    // Cachées par le joueur : rien à viser non plus.
    if !icones.actives || !crate::options::elements::montre(Element::Icones) {
        return;
    }
    let planche = Planche::new(v, &globe, gt.translation());
    // Sur la carte, seulement ce qui est près de l'écran.
    let portee = f.width().max(f.height()) * v.echelle * 2.0;
    let a_l_ecran = |point: Vec3| {
        let e = cam.world_to_viewport(gt, point).ok()?;
        let dedans =
            (-LARGEUR..=f.width() + LARGEUR).contains(&e.x) && (-HAUTEUR..=f.height() + HAUTEUR).contains(&e.y);
        dedans.then_some(e)
    };
    let tick = s.tick.unwrap_or_default();
    let reunion = REUNION * crate::accessibilite::echelle_de(Element::Icones);
    echelons.tenir(s, sel.textes.as_ref(), (cran.0, par.0), temps.elapsed_secs());
    if echelons.reunissent() {
        let ou = |a: &echelons::Ancre| {
            a_l_ecran(match *a {
                echelons::Ancre::Position(p) => planche.pos(ex.position(p.numero).unwrap_or(p.pos()), portee)?,
                echelons::Ancre::AuLarge(n) => {
                    planche.geo(s.haute_mer.avancee(s.haute_mer.traversee(n)?, tick).pos, portee)?
                }
            })
        };
        let mordues: Vec<u32> = s.unites.iter().filter(|u| u.drapeaux & U_MORDUE != 0).map(|u| u.numero).collect();
        let mordue = |v: &[u32]| mordues.iter().any(|n| v.binary_search(n).is_ok());
        icones.amas = echelons.amas(ou, mordue, reunion);
        return;
    }
    let au_large = s.haute_mer.au_large().filter_map(|t| {
        let ecran = a_l_ecran(planche.geo(s.haute_mer.avancee(t, tick).pos, portee)?)?;
        Some((t.numero, ecran, Symbole::Navire, false))
    });
    let mut points: Vec<_> = au_large.collect();
    let partis: Vec<u32> = s.haute_mer.au_large().map(|t| t.numero).collect();
    for p in s.positions.iter().filter(|p| !partis.contains(&p.numero)) {
        // Proche de la vue : la position à l'estime, celle du dessin précis.
        let pos = ex.position(p.numero).unwrap_or(p.pos());
        let Some(ecran) = planche.pos(pos, portee).and_then(a_l_ecran) else { continue };
        let mordue = p.sorte == Sorte::Unite
            && s.unites
                .binary_search_by_key(&p.numero, |u| u.numero)
                .is_ok_and(|i| s.unites[i].drapeaux & U_MORDUE != 0);
        points.push((p.numero, ecran, symbole(s.catalogue.as_ref(), s.affichage.as_ref(), p), mordue));
    }
    // Les unités qu'un joueur commande seul ne se réunissent qu'entre elles : leur icône garde sa couleur.
    points.sort_by_key(|p| s.verrous.couleur(p.0));
    let par_joueur = points.chunk_by_mut(|a, b| s.verrous.couleur(a.0) == s.verrous.couleur(b.0));
    icones.amas = par_joueur.flat_map(|p| regrouper(p, reunion)).collect();
}

/// Une icône posée à l'écran (rang dans la réserve) et son compte.
#[derive(Component)]
struct Icone;
#[derive(Component)]
struct Compte;

/// Réserve d'icônes : une par amas, les autres cachées.
#[derive(Default)]
struct Reserve(Vec<(Entity, Entity)>);

/// Pose les icônes des amas : symbole, cadre blanc (cuivre si une unité est mordue, papier
/// épais si l'une est choisie), nom ou nombre d'unités réunies. Sous les panneaux, sans bloquer
/// le clic (le monde le reçoit, et vise l'amas).
#[allow(clippy::type_complexity)]
fn afficher(
    mut commands: Commands,
    icones: Res<IconesCarte>,
    (symboles, sel, state): (Res<Symboles>, Res<SelectionRes>, Res<StateRes>),
    mut reserve: Local<Reserve>,
    mut noeuds: Query<(&mut Node, &mut ImageNode, &mut BorderColor), (With<Icone>, Without<Compte>)>,
    mut textes: Query<(&mut Text, &mut Node), (With<Compte>, Without<Icone>)>,
) {
    let n = icones.amas.len().min(ICONES_MAX);
    while reserve.0.len() < n {
        // Le nombre d'unités réunies, ou leur nom, à droite de l'icône, sur un fond sombre.
        let compte = commands
            .spawn((
                Compte,
                texte("", 16.0, PAPIER),
                TextLayout::no_wrap(),
                Node {
                    position_type: PositionType::Absolute,
                    left: px(LARGEUR + ECART_NOMBRE),
                    top: px(0),
                    padding: UiRect::axes(px(2), px(0)),
                    ..default()
                },
                BackgroundColor(crate::charte::PANNEAU),
            ))
            .id();
        let icone = commands
            .spawn((
                Icone,
                Element::Icones,
                Node {
                    position_type: PositionType::Absolute,
                    width: px(LARGEUR),
                    height: px(HAUTEUR),
                    border: UiRect::all(px(1)),
                    display: Display::None,
                    ..default()
                },
                ImageNode::default(),
                BorderColor::all(Color::WHITE),
                // Sous les panneaux de l'interface.
                GlobalZIndex(-1),
            ))
            .add_child(compte)
            .id();
        reserve.0.push((icone, compte));
    }
    for (k, &(icone, compte)) in reserve.0.iter().enumerate() {
        let Ok((mut node, mut image, mut bord)) = noeuds.get_mut(icone) else { continue };
        let Some(a) = icones.amas.get(k).filter(|_| k < n) else {
            crate::charte::cacher(&mut node);
            continue;
        };
        let choisie = a.numeros.iter().any(|x| sel.selection.0.contains(x));
        let epaisseur = if choisie { 2.0 } else { 1.0 };
        let taille = Vec2::new(LARGEUR, HAUTEUR) + 2.0 * epaisseur;
        crate::charte::placer(&mut node, a.centre / crate::accessibilite::echelle_de(Element::Icones) - taille / 2.0);
        let voulu = (px(taille.x), px(taille.y), UiRect::all(px(epaisseur)));
        if (node.width, node.height, node.border) != voulu {
            (node.width, node.height, node.border) = voulu;
        }
        if let Some(h) = symboles.de(a.symbole, state.0.verrous.couleur_commune(&a.numeros))
            && image.image != *h
        {
            image.image = h.clone();
        }
        bord.set_if_neq(BorderColor::all(if choisie {
            PAPIER
        } else if a.mordue {
            CUIVRE
        } else {
            Color::WHITE
        }));
        if let Ok((mut t, mut n)) = textes.get_mut(compte) {
            let v = a.etiquette();
            let d = if v.is_empty() { Display::None } else { Display::Flex };
            if t.0 != v {
                t.0 = v;
            }
            if n.display != d {
                n.display = d;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    #[test]
    fn symboles_par_sorte() {
        let p = PositionVue::new(1, 0, Sorte::Unite, BREST);
        assert_eq!(symbole(None, None, &p), Symbole::Infanterie);
        assert_eq!(symbole(None, None, &PositionVue { sorte: Sorte::Aeronef, ..p }), Symbole::Helicoptere);
        assert_eq!(symbole(None, None, &PositionVue { sorte: Sorte::Navire, ..p }), Symbole::Navire);
        assert_eq!(symbole(None, None, &PositionVue { sorte: Sorte::Train, ..p }), Symbole::Train);
    }

    #[test]
    fn le_cadre_d_un_amas_tient_son_nombre() {
        let large = |n: u32| {
            let numeros = (0..n).collect();
            let centre = Vec2::new(100.0, 100.0);
            let mut a = Amas { centre, numeros, symbole: Symbole::Infanterie, mordue: false, nom: String::new() };
            let c = a.cadre();
            assert_eq!(c.min, centre - Vec2::new(LARGEUR, HAUTEUR) / 2.0);
            a.nom = "9e BIMa".to_owned();
            assert!(a.etiquette().starts_with("9e BIMa · ") && a.cadre().width() > c.width() + 60.0);
            c.width()
        };
        assert_eq!(large(1), LARGEUR);
        assert_eq!([9, 10, 143].map(|n| large(n) - LARGEUR - ECART_NOMBRE), [1.0, 2.0, 3.0].map(|n| n * CHIFFRE));
    }

    #[test]
    fn amas_et_clic() {
        let mut points = vec![
            (5, Vec2::new(100.0, 100.0), Symbole::Infanterie, false),
            (2, Vec2::new(108.0, 104.0), Symbole::Roues, true),
            (9, Vec2::new(300.0, 100.0), Symbole::Navire, false),
            (7, Vec2::new(115.0, 98.0), Symbole::Chef, false),
        ];
        let amas = regrouper(&mut points, 20.0);
        assert_eq!(amas.len(), 2);
        // Le premier point (numéro 2) ancre l'amas ; le blindé le représente ; une mordue.
        assert_eq!(amas[0].numeros, vec![2, 5, 7]);
        assert_eq!((amas[0].symbole, amas[0].mordue, amas[0].centre), (Symbole::Roues, true, Vec2::new(108.0, 104.0)));
        assert_eq!((amas[1].numeros.clone(), amas[1].symbole), (vec![9], Symbole::Navire));
        // Clic : dans l'icône seulement.
        assert_eq!(sous(&amas, Vec2::new(110.0, 110.0)).map(|a| a.numeros.len()), Some(3));
        assert_eq!(sous(&amas, Vec2::new(300.0, 112.0)), None, "sous l'icône du navire");
        assert_eq!(sous(&amas, Vec2::new(200.0, 100.0)), None);
    }
}
