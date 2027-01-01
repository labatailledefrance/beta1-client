//! La scène d'une étape : un fond, des traits, des acteurs, des bulles, un curseur et des touches, qui bougent en boucle.
//! Posée une fois par page, à la taille de la place qu'elle a ; ensuite, chaque image ne fait que déplacer ses nœuds, sans
//! refaire la mise en page. Où est chacun à un instant : [`crate::tutoriels`].

use std::collections::HashMap;

use beta1_common::affichage::tutoriels::{Acteur, Etape, FORMES, Image as Vue};
use beta1_common::affichage::{Affichage, GenreModele};
use beta1_common::catalogue::{Catalogue, IdRessource};
use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::time::Real;
use bevy::ui::widget::NodeImageMode;

use super::lecture::Lecture;
use super::tutoriels as du_serveur;
use crate::accessibilite;
use crate::apercus::{Sujet, vignette};
use crate::app::StateRes;
use crate::charte::*;
use crate::commandement;
use crate::interface::acces::SansContraste;
use crate::options::Touches;
use crate::symboles::Symbole;
use crate::tutoriels::dessins::{self, CURSEUR, DESSINS};
use crate::tutoriels::{bulle, enfoncee, etat, fonds, fondu, nom_touche, phrase, pointeur, tenu, trace};

/// Proportions de la scène.
const FORMAT: f32 = 16.0 / 9.0;
/// Jaune du curseur et d'une touche enfoncée.
const JAUNE: Color = rgb(0xe8c547);
/// Ce que fait le curseur, dans l'ordre de `GESTES`.
const NOMS_DES_GESTES: [&str; 7] =
    ["", "Clic gauche", "Clic droit", "Double clic", "Glisser", "Bouton du milieu", "Molette"];
/// Combien de temps se voient l'onde d'un clic et le nom du geste (centièmes de seconde).
const ONDE: f32 = 50.0;
const NOM: f32 = 110.0;
/// Vitesse de la scène en mode épilepsie.
const LENTE: f32 = 0.6;
/// Angle des barbes d'une flèche avec son trait (rad).
const BARBE: f32 = 2.6;

/// Les couleurs d'une scène, dans l'ordre de `COULEURS`.
fn teinte(k: u8) -> Color {
    let toutes =
        [PAPIER, AMI, ZOMBIE, alerte(), DOUX, rgb(0x6fae4c), rgb(0x4a9ac8), rgb(0xff8a3c), ENCRE, CUIVRE, JAUNE];
    let c = toutes.get(usize::from(k)).copied().unwrap_or(PAPIER);
    if accessibilite::contraste() { texte_contraste(c) } else { c }
}

/// La place de la scène, et celle qu'elle montre : tutoriel, étape, largeur et hauteur (px).
#[derive(Component, Default)]
pub(in crate::interface) struct Cadre(Option<(usize, usize, UVec2)>);

/// Une image calculée par le client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Quoi {
    Fond(u8),
    Dessin(u8),
    /// Symbole de la carte, et sa couleur.
    Symbole(u8, u8),
    Curseur,
}

impl Quoi {
    /// Sa taille et ses pixels.
    fn pixels(self) -> ([u32; 2], Vec<u8>) {
        let dessin = |d| (dessins::taille(d), dessins::pixels(d));
        match self {
            Quoi::Fond(k) => (fonds::TAILLE, fonds::pixels(k)),
            Quoi::Dessin(k) => dessin(DESSINS.get(usize::from(k)).copied().unwrap_or(CURSEUR)),
            Quoi::Curseur => dessin(CURSEUR),
            Quoi::Symbole(k, couleur) => {
                let s = Symbole::TOUS.get(usize::from(k)).copied().unwrap_or(Symbole::Infanterie);
                // Comme sur la carte : bleu pour les unités de tous, signe sombre sur la couleur d'un joueur.
                let c = teinte(couleur);
                let du_joueur = [c, ENCRE].map(|c| c.to_srgba().to_u8_array());
                let teintes = if c == PAPIER || c == AMI { commandement::AMIE } else { du_joueur };
                ([40, 28], commandement::pixels(s, (40, 28), teintes))
            }
        }
    }
}

/// Images déjà faites.
#[derive(Resource, Default)]
pub(in crate::interface) struct Dessins(HashMap<Quoi, Handle<Image>>);

impl Dessins {
    fn image(&mut self, images: &mut Assets<Image>, q: Quoi) -> Handle<Image> {
        let faire = || {
            let ([width, height], pixels) = q.pixels();
            let mut i = Image::new(
                Extent3d { width, height, depth_or_array_layers: 1 },
                TextureDimension::D2,
                pixels,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::RENDER_WORLD,
            );
            i.sampler = ImageSampler::nearest();
            images.add(i)
        };
        self.0.entry(q).or_insert_with(faire).clone()
    }
}

/// La scène qu'on joue.
#[derive(Component)]
pub(in crate::interface) struct Scene {
    etape: Etape,
    /// Ses côtés (px).
    cote: Vec2,
    /// Côtés de chaque acteur (px), à l'échelle 1.
    tailles: Vec<Vec2>,
    /// Où en est la boucle (centièmes de seconde).
    t: f32,
    pause: bool,
}

/// Ce qui bouge dans une scène ; un rang est celui de l'acteur, du trait ou de la bulle de l'étape.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(in crate::interface) enum Anime {
    Corps(usize),
    Etiquette(usize),
    /// Ce que remplit une barre.
    Niveau(usize),
    Trait(usize),
    /// Une des deux barbes d'une flèche : son angle avec le trait.
    Barbe(usize, f32),
    Bulle(usize),
    /// Le losange qui l'attache à son acteur.
    Queue(usize),
    Curseur,
    Onde,
    /// Nom du geste de ce rang.
    Geste(u8),
    /// Une touche, à cette abscisse (px) : enfoncée ou non.
    Touche(u8, f32, bool),
    /// Le fondu du début et de la fin de la boucle.
    Voile,
    /// Où en est la boucle.
    Progres,
}

/// Couleurs d'un nœud quand il est opaque : son fond, son bord, son texte ou son image.
#[derive(Component, Clone, Copy)]
pub(in crate::interface) struct Peint {
    de: Anime,
    fond: Color,
    bord: Color,
    encre: Color,
    miroir: bool,
}

impl Peint {
    fn de(de: Anime) -> Peint {
        Peint { de, fond: Color::NONE, bord: Color::NONE, encre: Color::WHITE, miroir: false }
    }
}

/// Où va un nœud : son coin sans rotation ni échelle, qui se font autour de son milieu.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    coin: Val2,
    rotation: f32,
    echelle: Vec2,
}

impl Pose {
    fn coin(c: Vec2) -> Pose {
        Pose { coin: Val2::px(c.x, c.y), rotation: 0.0, echelle: Vec2::ONE }
    }

    /// Un nœud de cette taille, son milieu en `m`.
    fn milieu(m: Vec2, taille: Vec2) -> Pose {
        Pose::coin(m - taille / 2.0)
    }

    /// Une barre pleine à la part `k`, depuis sa gauche.
    fn rempli(k: f32) -> Pose {
        let coin = Val2::percent(-50.0 * (1.0 - k), 0.0);
        Pose { coin, rotation: 0.0, echelle: Vec2::new(k.max(0.001), 1.0) }
    }
}

impl Scene {
    fn px(&self, p: [f32; 2]) -> Vec2 {
        Vec2::from(p) * self.cote
    }

    fn milliemes(&self, p: [i16; 2]) -> Vec2 {
        self.px(p.map(|x| f32::from(x) / 1000.0))
    }

    /// Le même milieu, ramené pour qu'un nœud de cette taille tienne dans la scène.
    fn dedans(&self, m: Vec2, taille: Vec2) -> Vec2 {
        let demi = taille / 2.0 + Vec2::splat(4.0);
        m.clamp(demi.min(self.cote / 2.0), (self.cote - demi).max(self.cote / 2.0))
    }

    /// Milieu et côtés de l'acteur `k`.
    fn acteur(&self, k: usize) -> Option<(Vec2, Vec2)> {
        let e = etat(&self.etape.acteurs.get(k)?.cles, self.t)?;
        Some((self.px(e.place), *self.tailles.get(k)? * e.echelle))
    }

    /// Départ, pointe et angle du trait `k`, tel qu'il est tracé.
    fn trait_(&self, k: usize) -> Option<(Vec2, Vec2, f32)> {
        let x = self.etape.traits.get(k)?;
        let (de, a) = (self.milliemes(x.de), self.milliemes(x.a));
        Some((de, de.lerp(a, trace(x, self.t)?), (a - de).to_angle()))
    }

    /// Où une bulle touche son acteur, et la direction où elle s'en écarte.
    fn attache(&self, k: usize) -> Option<(Vec2, Vec2)> {
        let b = self.etape.bulles.get(k)?;
        let (milieu, cotes) = self.acteur(b.acteur.into())?;
        let vers = [Vec2::NEG_Y, Vec2::Y, Vec2::NEG_X, Vec2::X].get(usize::from(b.cote)).copied()?;
        Some((milieu + vers * (cotes / 2.0 + Vec2::splat(self.cote.y * 0.03)), vers))
    }

    /// Opacité d'un nœud, de 0 à 1.
    fn opacite(&self, a: Anime) -> f32 {
        let acteur =
            |k: usize| self.etape.acteurs.get(k).and_then(|x| etat(&x.cles, self.t)).map_or(0.0, |e| e.opacite);
        match a {
            Anime::Corps(k) | Anime::Etiquette(k) | Anime::Niveau(k) => acteur(k),
            Anime::Bulle(k) | Anime::Queue(k) => self.etape.bulles.get(k).map_or(0.0, |b| bulle(b, self.t)),
            Anime::Onde => pointeur(&self.etape.curseur, self.t).map_or(0.0, |p| 1.0 - (p.depuis / ONDE).min(1.0)),
            Anime::Voile if self.pause => 0.0,
            Anime::Voile => fondu(self.t, self.etape.duree.into()),
            _ => 1.0,
        }
    }

    /// Où va un nœud de cette taille ; `None` : il ne se voit pas.
    fn pose(&self, a: Anime, taille: Vec2) -> Option<Pose> {
        if self.opacite(a) < 0.01 {
            return None;
        }
        let curseur = || pointeur(&self.etape.curseur, self.t).map(|p| (self.px(p.place), p));
        let h = self.cote.y;
        Some(match a {
            Anime::Corps(k) => {
                let e = etat(&self.etape.acteurs.get(k)?.cles, self.t)?;
                let echelle = Vec2::splat(e.echelle.max(0.001));
                Pose { rotation: e.rotation, echelle, ..Pose::milieu(self.px(e.place), taille) }
            }
            Anime::Etiquette(k) => {
                let (milieu, cotes) = self.acteur(k)?;
                let seule = self.etape.acteurs.get(k)?.image == Vue::Rien;
                let bas = if seule { 0.0 } else { cotes.y / 2.0 + h * 0.01 + taille.y / 2.0 };
                Pose::milieu(milieu + Vec2::Y * bas, taille)
            }
            Anime::Niveau(k) => Pose::rempli(etat(&self.etape.acteurs.get(k)?.cles, self.t)?.niveau),
            Anime::Trait(k) => {
                let (de, a, rotation) = self.trait_(k)?;
                let echelle = Vec2::new((de.distance(a) / taille.x.max(1.0)).max(0.001), 1.0);
                Pose { rotation, echelle, ..Pose::milieu(de.midpoint(a), taille) }
            }
            Anime::Barbe(k, angle) => {
                let (_, a, rotation) = self.trait_(k)?;
                let rotation = rotation + angle;
                Pose { rotation, ..Pose::milieu(a + Vec2::from_angle(rotation) * taille.x / 2.0, taille) }
            }
            Anime::Bulle(k) => {
                let (attache, vers) = self.attache(k)?;
                Pose::milieu(self.dedans(attache + vers * taille / 2.0, taille), taille)
            }
            Anime::Queue(k) => {
                Pose { rotation: std::f32::consts::FRAC_PI_4, ..Pose::milieu(self.attache(k)?.0, taille) }
            }
            Anime::Curseur => Pose::coin(curseur()?.0),
            Anime::Onde => {
                let (ou, p) = curseur().filter(|(_, p)| p.geste > 0 && !tenu(p.geste))?;
                let echelle = Vec2::splat(0.2 + 0.8 * (p.depuis / ONDE).min(1.0));
                Pose { echelle, ..Pose::milieu(ou, taille) }
            }
            Anime::Geste(g) => {
                let (ou, _) = curseur().filter(|(_, p)| p.geste == g && (tenu(g) || p.depuis < NOM))?;
                let vers = Vec2::new(h * 0.05 + taille.x / 2.0, h * 0.09);
                Pose::milieu(self.dedans(ou + vers, taille), taille)
            }
            Anime::Touche(k, x, enfoncee_) => {
                let bas = enfoncee(&self.etape.touches, k, self.t);
                let y = h * 0.91 + if bas { 2.0 } else { 0.0 };
                (bas == enfoncee_).then(|| Pose::milieu(Vec2::new(x, y), taille))?
            }
            Anime::Voile => Pose::coin(Vec2::ZERO),
            Anime::Progres => Pose::rempli(self.t / f32::from(self.etape.duree)),
        })
    }
}

/// Le modèle d'un type du catalogue ; `None` : ce serveur ne l'a pas.
fn sujet(c: &Catalogue, a: Option<&Affichage>, genre: GenreModele, id: &str) -> Option<Sujet> {
    fn rang<T>(v: &[T], id: impl Fn(&T) -> bool) -> Option<u16> {
        u16::try_from(v.iter().position(id)?).ok()
    }
    match genre {
        GenreModele::Unite => Sujet::unite(c, a, rang(c.unites(), |t| t.id == id)?),
        GenreModele::Aeronef => Sujet::aeronef(c, a, rang(c.aeronefs(), |t| t.id == id)?),
        GenreModele::Construction => Sujet::construction(c, a, rang(c.constructions(), |t| t.id == id)?),
        GenreModele::Navire => Sujet::navire(c, a, rang(c.navires(), |t| t.id == id)?),
        GenreModele::Ressource => Sujet::ressource(c, a, IdRessource(rang(c.ressources(), |t| t.id == id)?)),
        GenreModele::Arme => Sujet::arme(c, a, rang(c.armes(), |t| t.id == id)?),
    }
}

/// Hauteur d'une image, en part de sa largeur.
fn proportion(v: &Vue) -> f32 {
    match v {
        Vue::Dessin(k) => {
            let [l, h] = DESSINS.get(usize::from(*k)).map_or([1, 1], |d| dessins::taille(d));
            h as f32 / l.max(1) as f32
        }
        Vue::Symbole(_) => 0.7,
        Vue::Forme(k) => match FORMES.get(usize::from(*k)) {
            Some(&"bouton") => 0.36,
            Some(&"barre") => 0.14,
            _ => 1.0,
        },
        Vue::Modele { .. } => 1.0 / 1.6,
        Vue::Rien | Vue::Icone { .. } => 1.0,
    }
}

/// Côtés d'un acteur à l'échelle 1, dans une scène de ces côtés (px).
fn cotes(a: &Acteur, cote: Vec2) -> Vec2 {
    let l = f32::from(a.taille) / 1000.0 * cote.x;
    let h = if a.hauteur > 0 { f32::from(a.hauteur) / 1000.0 * cote.y } else { l * proportion(&a.image) };
    Vec2::new(l, h)
}

/// La plus grande scène qui tient dans cette place.
fn ajuster(place: Vec2) -> UVec2 {
    let l = place.x.min(place.y * FORMAT).floor().max(0.0);
    UVec2::new(l as u32, (l / FORMAT).round() as u32)
}

/// Un nœud posé au coin de la scène : sa pose l'y déplace.
fn libre(taille: Vec2) -> Node {
    Node { width: px(taille.x), height: px(taille.y), ..flottant() }
}

fn flottant() -> Node {
    Node { position_type: PositionType::Absolute, left: px(0), top: px(0), ..default() }
}

/// Ce que porte tout nœud qui bouge et se peint.
fn mobile(a: Anime, peint: Peint, n: Node) -> impl Bundle {
    (a, colore(peint), n, UiTransform::default(), Visibility::Hidden)
}

fn colore(peint: Peint) -> impl Bundle {
    (peint, BackgroundColor(peint.fond), BorderColor::all(peint.bord), SansContraste)
}

/// Un texte qui suit l'opacité de ce qui le porte.
fn mots_de(de: Anime, t: String, taille: f32, encre: Color) -> impl Bundle {
    (texte(t, taille.round(), encre), Peint { encre, ..Peint::de(de) })
}

/// De quoi poser une scène.
struct Atelier<'a> {
    images: &'a mut Assets<Image>,
    dessins: &'a mut Dessins,
    touches: &'a Touches,
    monde: Option<(&'a Catalogue, Option<&'a Affichage>)>,
}

impl Atelier<'_> {
    fn image(&mut self, q: Quoi) -> ImageNode {
        ImageNode { image_mode: NodeImageMode::Stretch, ..ImageNode::new(self.dessins.image(self.images, q)) }
    }

    fn remplir(&mut self, p: &mut ChildSpawnerCommands, s: &Scene) {
        let fond = Node { width: percent(100), height: percent(100), ..flottant() };
        p.spawn((self.image(Quoi::Fond(s.etape.fond)), fond.clone()));
        traits(p, s);
        for (k, a) in s.etape.acteurs.iter().enumerate() {
            self.acteur(p, (k, a), s);
        }
        self.bulles(p, s);
        self.curseur(p, s);
        self.touches(p, s);
        p.spawn(mobile(Anime::Voile, Peint { fond: ENCRE, ..Peint::de(Anime::Voile) }, fond));
        let bas = Node { top: Val::Auto, bottom: px(0), width: percent(100), height: px(4), ..flottant() };
        p.spawn(mobile(Anime::Progres, Peint { fond: TOUCHE, ..Peint::de(Anime::Progres) }, bas));
    }

    fn acteur(&mut self, p: &mut ChildSpawnerCommands, (k, a): (usize, &Acteur), s: &Scene) {
        let (de, couleur, police) = (Anime::Corps(k), teinte(a.couleur), s.cote.y * 0.05);
        let taille = s.tailles[k];
        let bouton = matches!(a.image, Vue::Forme(f) if FORMES.get(usize::from(f)) == Some(&"bouton"));
        if a.image != Vue::Rien {
            let (peint, n) = allure(&a.image, couleur, taille);
            let peint = Peint { miroir: a.miroir, ..Peint { de, ..peint } };
            let mut corps = p.spawn(mobile(de, peint, n));
            match &a.image {
                Vue::Dessin(d) => {
                    corps.insert(self.image(Quoi::Dessin(*d)));
                }
                Vue::Symbole(x) => {
                    corps.insert(self.image(Quoi::Symbole(*x, a.couleur)));
                }
                Vue::Modele { genre, id } => {
                    if let Some(x) = self.monde.and_then(|(c, aff)| sujet(c, aff, *genre, id)) {
                        let peint = Peint { miroir: a.miroir, ..Peint::de(de) };
                        corps.with_child((vignette(x, taille.x - 4.0), peint));
                    }
                }
                Vue::Icone { categorie, id } => {
                    corps.with_child((crate::icones::noeud(categorie, id, taille.x), Peint::de(de)));
                }
                Vue::Forme(_) if bouton => {
                    corps.with_child(mots_de(de, a.etiquette.clone(), police, couleur));
                }
                Vue::Forme(f) if FORMES.get(usize::from(*f)) == Some(&"barre") => {
                    let plein = Node { width: percent(100), height: percent(100), ..default() };
                    corps.with_child(mobile(Anime::Niveau(k), Peint { fond: couleur, ..Peint::de(de) }, plein));
                }
                Vue::Forme(_) | Vue::Rien => {}
            }
        }
        if !a.etiquette.is_empty() && !bouton {
            let de = Anime::Etiquette(k);
            let encre = if a.image == Vue::Rien { couleur } else { PAPIER };
            let n = Node { padding: UiRect::axes(px(6), px(1)), border_radius: BorderRadius::all(px(3)), ..flottant() };
            p.spawn(mobile(de, Peint { fond: ENCRE.with_alpha(0.8), ..Peint::de(de) }, n)).with_child(mots_de(
                de,
                a.etiquette.clone(),
                police,
                encre,
            ));
        }
    }

    fn bulles(&self, p: &mut ChildSpawnerCommands, s: &Scene) {
        for (k, b) in s.etape.bulles.iter().enumerate() {
            let queue = Anime::Queue(k);
            p.spawn(mobile(queue, Peint { fond: PAPIER, ..Peint::de(queue) }, libre(Vec2::splat(s.cote.y * 0.03))));
            let de = Anime::Bulle(k);
            let n = Node {
                max_width: px(s.cote.x * 0.3),
                padding: UiRect::axes(px(8), px(3)),
                border_radius: BorderRadius::all(px(4)),
                ..flottant()
            };
            p.spawn(mobile(de, Peint { fond: PAPIER, ..Peint::de(de) }, n)).with_child(mots_de(
                de,
                phrase(&b.texte, self.touches),
                s.cote.y * 0.055,
                ENCRE,
            ));
        }
    }

    fn curseur(&mut self, p: &mut ChildSpawnerCommands, s: &Scene) {
        if s.etape.curseur.is_empty() {
            return;
        }
        let onde = Node {
            border: UiRect::all(px(3)),
            border_radius: BorderRadius::MAX,
            ..libre(Vec2::splat(s.cote.y * 0.13))
        };
        p.spawn(mobile(Anime::Onde, Peint { bord: Color::WHITE, ..Peint::de(Anime::Onde) }, onde));
        let fleche = libre(Vec2::new(11.0, 15.0) * (s.cote.y * 0.005));
        p.spawn(mobile(Anime::Curseur, Peint::de(Anime::Curseur), fleche)).insert(self.image(Quoi::Curseur));
        for (g, nom) in (0u8..).zip(NOMS_DES_GESTES).skip(1).filter(|x| s.etape.curseur.iter().any(|y| y.geste == x.0))
        {
            let de = Anime::Geste(g);
            let n = Node { padding: UiRect::axes(px(6), px(1)), ..flottant() };
            p.spawn(mobile(de, Peint { fond: JAUNE, ..Peint::de(de) }, n)).with_child(mots_de(
                de,
                nom.to_owned(),
                s.cote.y * 0.05,
                ENCRE,
            ));
        }
    }

    /// Les touches, en bas ; chacune deux fois, relâchée et enfoncée, dont une seule se voit.
    fn touches(&self, p: &mut ChildSpawnerCommands, s: &Scene) {
        let mut montrees: Vec<u8> = Vec::new();
        for a in &s.etape.touches {
            if !montrees.contains(&a.touche) {
                montrees.push(a.touche);
            }
        }
        let milieu = (montrees.len() as f32 - 1.0) / 2.0;
        for (k, &t) in montrees.iter().enumerate() {
            let x = s.cote.x * (0.5 + 0.12 * (k as f32 - milieu));
            for (enfoncee, fond, bord) in [(false, TOUCHE, ENCRE), (true, JAUNE, PAPIER)] {
                let de = Anime::Touche(t, x, enfoncee);
                let n = Node {
                    padding: UiRect::axes(px(12), px(2)),
                    border: UiRect::all(px(2)),
                    border_radius: BorderRadius::all(px(4)),
                    ..flottant()
                };
                p.spawn(mobile(de, Peint { fond, bord, ..Peint::de(de) }, n)).with_child(mots_de(
                    de,
                    nom_touche(t, self.touches),
                    s.cote.y * 0.08,
                    ENCRE,
                ));
            }
        }
    }
}

/// Couleurs et disposition du nœud d'une image.
fn allure(v: &Vue, couleur: Color, taille: Vec2) -> (Peint, Node) {
    let (vide, n) = (Peint::de(Anime::Voile), libre(taille));
    let borde = |e: f32| Node { border: UiRect::all(px(e)), ..n.clone() };
    let centre = |n: Node| Node { align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..n };
    let forme = match v {
        Vue::Forme(k) => FORMES.get(usize::from(*k)).copied().unwrap_or_default(),
        Vue::Modele { .. } => {
            let n = Node { border_radius: BorderRadius::all(px(6)), overflow: Overflow::clip(), ..centre(borde(2.0)) };
            return (Peint { fond: TRAIT, bord: couleur, ..vide }, n);
        }
        _ => return (vide, n),
    };
    match forme {
        "disque" => (Peint { fond: couleur, ..vide }, Node { border_radius: BorderRadius::MAX, ..n }),
        "cercle" => (Peint { bord: couleur, ..vide }, Node { border_radius: BorderRadius::MAX, ..borde(3.0) }),
        "cadre" => (Peint { bord: couleur, ..vide }, borde(3.0)),
        "bouton" => (Peint { fond: CADRE, bord: couleur, ..vide }, centre(borde(2.0))),
        "barre" => (Peint { fond: ENCRE, bord: TRAIT_CLAIR, ..vide }, borde(1.0)),
        _ => (Peint { fond: couleur, ..vide }, n),
    }
}

fn traits(p: &mut ChildSpawnerCommands, s: &Scene) {
    let epais = (s.cote.y * 0.011).max(2.0);
    for (k, x) in s.etape.traits.iter().enumerate() {
        let longueur = s.milliemes(x.de).distance(s.milliemes(x.a));
        let barre = |de, l| mobile(de, Peint { fond: teinte(x.couleur), ..Peint::de(de) }, libre(Vec2::new(l, epais)));
        p.spawn(barre(Anime::Trait(k), longueur));
        if x.fleche {
            for angle in [BARBE, -BARBE] {
                p.spawn(barre(Anime::Barbe(k, angle), s.cote.x * 0.022));
            }
        }
    }
}

/// Pose la scène de la page, quand la page ou la place change.
pub(in crate::interface) fn poser(
    mut commands: Commands,
    (lecture, state, touches): (Res<Lecture>, Res<StateRes>, Res<Touches>),
    (mut images, mut dessins): (ResMut<Assets<Image>>, ResMut<Dessins>),
    mut cadres: Query<(Entity, &ComputedNode, &mut Cadre)>,
) {
    let Ok((e, n, mut cadre)) = cadres.single_mut() else { return };
    let cote = ajuster(n.size() * n.inverse_scale_factor());
    let page = Some((lecture.tutoriel, lecture.etape, cote));
    if cadre.0 == page || cote.y == 0 {
        return;
    }
    cadre.0 = page;
    let s = &state.0;
    let Some(etape) = du_serveur(s).get(lecture.tutoriel).and_then(|t| t.etapes.get(lecture.etape)).cloned() else {
        return;
    };
    let cote = cote.as_vec2();
    let tailles = etape.acteurs.iter().map(|a| cotes(a, cote)).collect();
    let scene = Scene { etape, cote, tailles, t: 0.0, pause: lecture.pause };
    let monde = s.catalogue.as_ref().map(|c| (c, s.affichage.as_ref()));
    let mut atelier = Atelier { images: &mut images, dessins: &mut dessins, touches: &touches, monde };
    commands.entity(e).despawn_children().with_children(|p| {
        let n =
            Node { overflow: Overflow::clip(), flex_shrink: 0.0, position_type: PositionType::Relative, ..libre(cote) };
        let mut noeud = p.spawn((n, BackgroundColor(ENCRE)));
        noeud.with_children(|p| atelier.remplir(p, &scene));
        noeud.insert(scene);
    });
}

/// Avance la scène, et met chaque nœud à sa place et à ses couleurs.
#[allow(clippy::type_complexity)]
pub(in crate::interface) fn animer(
    temps: Res<Time<Real>>,
    lecture: Res<Lecture>,
    mut scenes: Query<&mut Scene>,
    mut noeuds: Query<(&Anime, &ComputedNode, &mut UiTransform, &mut Visibility)>,
    mut peints: Query<(
        &Peint,
        Option<&mut BackgroundColor>,
        Option<&mut BorderColor>,
        Option<&mut TextColor>,
        Option<&mut ImageNode>,
    )>,
) {
    let Ok(mut s) = scenes.single_mut() else { return };
    s.pause = lecture.pause;
    if !s.pause {
        let vitesse = if accessibilite::epilepsie() { LENTE } else { 1.0 };
        // Une image très longue ne saute pas la scène.
        s.t = (s.t + temps.delta_secs().min(0.1) * 100.0 * vitesse) % f32::from(s.etape.duree).max(1.0);
    }
    for (a, n, mut place, mut vu) in &mut noeuds {
        let Some(pose) = s.pose(*a, n.size() * n.inverse_scale_factor()) else {
            vu.set_if_neq(Visibility::Hidden);
            continue;
        };
        vu.set_if_neq(Visibility::Inherited);
        place.set_if_neq(UiTransform {
            translation: pose.coin,
            scale: pose.echelle,
            rotation: Rot2::radians(pose.rotation),
        });
    }
    for (p, fond, bord, encre, image) in &mut peints {
        let o = s.opacite(p.de);
        let voile = |c: Color| c.with_alpha(c.alpha() * o);
        if let Some(mut f) = fond {
            f.set_if_neq(BackgroundColor(voile(p.fond)));
        }
        if let Some(mut b) = bord {
            b.set_if_neq(BorderColor::all(voile(p.bord)));
        }
        if let Some(mut e) = encre {
            e.set_if_neq(TextColor(voile(p.encre)));
        }
        if let Some(mut i) = image {
            let c = voile(p.encre);
            if i.color != c || i.flip_x != p.miroir {
                (i.color, i.flip_x) = (c, p.miroir);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::affichage::tutoriels::{COULEURS, GESTES, SYMBOLES};

    use super::*;
    use crate::tutoriels::tests::exemples;

    /// La première étape d'essai, à cet instant.
    fn scene(t: f32) -> Scene {
        let (etape, cote) = (exemples()[0].etapes[0].clone(), Vec2::new(1600.0, 900.0));
        let tailles = etape.acteurs.iter().map(|a| cotes(a, cote)).collect();
        Scene { etape, cote, tailles, t, pause: false }
    }

    #[test]
    fn chaque_nom_du_serveur_a_son_dessin() {
        assert_eq!(NOMS_DES_GESTES.len(), GESTES.len());
        assert_eq!(Symbole::TOUS.len(), SYMBOLES.len());
        let teintes: Vec<Color> = (0..COULEURS.len() as u8).map(teinte).collect();
        assert_eq!(teintes.last(), Some(&JAUNE));
        for q in [Quoi::Fond(0), Quoi::Dessin(0), Quoi::Symbole(0, 1), Quoi::Symbole(0, 10), Quoi::Curseur] {
            let ([l, h], pixels) = q.pixels();
            assert_eq!(pixels.len(), (l * h * 4) as usize, "{q:?}");
        }
        assert_ne!(Quoi::Symbole(0, 1).pixels(), Quoi::Symbole(0, 10).pixels(), "la couleur d'un joueur");
    }

    #[test]
    fn la_scene_tient_dans_sa_place() {
        assert_eq!(ajuster(Vec2::new(1600.0, 2000.0)), UVec2::new(1600, 900));
        assert_eq!(ajuster(Vec2::new(3000.0, 900.0)), UVec2::new(1600, 900));
        assert_eq!(ajuster(Vec2::ZERO), UVec2::ZERO);
        let s = scene(0.0);
        let bulle = Vec2::new(300.0, 80.0);
        let m = s.dedans(Vec2::new(-50.0, 2000.0), bulle);
        assert!(m.x >= 150.0 && m.y <= 860.0, "{m}");
        // Plus grande que la scène : au milieu, sans s'arrêter.
        assert_eq!(s.dedans(Vec2::ZERO, Vec2::splat(5000.0)), Vec2::new(800.0, 450.0));
    }

    #[test]
    fn tout_ce_qui_bouge_est_quelque_part() {
        let duree = scene(0.0).etape.duree;
        for t in (0..duree).step_by(10).map(f32::from) {
            let s = scene(t);
            let n = s.etape.acteurs.len();
            let acteurs = (0..n).flat_map(|k| [Anime::Corps(k), Anime::Etiquette(k), Anime::Niveau(k)]);
            let autres = [
                Anime::Trait(0),
                Anime::Barbe(0, BARBE),
                Anime::Bulle(0),
                Anime::Queue(0),
                Anime::Curseur,
                Anime::Onde,
                Anime::Geste(1),
                Anime::Voile,
                Anime::Progres,
            ];
            for a in acteurs.chain(autres) {
                assert!((0.0..=1.0).contains(&s.opacite(a)), "{a:?} à {t}");
                let Some(p) = s.pose(a, Vec2::new(40.0, 20.0)) else { continue };
                let (Val::Px(x) | Val::Percent(x), Val::Px(y) | Val::Percent(y)) = (p.coin.x, p.coin.y) else {
                    panic!("{a:?} à {t} : {p:?}")
                };
                assert!([x, y, p.rotation, p.echelle.x, p.echelle.y].iter().all(|v| v.is_finite()), "{a:?} à {t}");
                assert!(p.echelle.min_element() > 0.0, "{a:?} à {t}");
            }
        }
        let arretee = Scene { pause: true, ..scene(0.0) };
        assert_eq!((scene(0.0).opacite(Anime::Voile), arretee.opacite(Anime::Voile)), (1.0, 0.0));
    }

    #[test]
    fn une_touche_se_voit_une_fois() {
        let touche = scene(0.0).etape.touches[0];
        for t in [0, touche.debut, touche.fin] {
            let s = scene(f32::from(t));
            let vues =
                [false, true].map(|e| s.pose(Anime::Touche(touche.touche, 800.0, e), Vec2::splat(20.0)).is_some());
            assert_eq!(vues, [t != touche.debut, t == touche.debut], "à {t}");
        }
    }
}
