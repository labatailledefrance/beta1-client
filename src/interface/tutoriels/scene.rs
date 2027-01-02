//! La scène d'une étape : son film, et par-dessus ce que fait la souris, les touches et les bulles, qui suivent le temps
//! du film. Posée une fois par page, à la taille de la place qu'elle a ; ensuite, chaque image ne fait que changer celle du
//! film et déplacer les nœuds, sans refaire la mise en page. Ce qui se voit à un instant : [`crate::tutoriels`].

use beta1_common::affichage::tutoriels::{Etape, GESTES, Geste};
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::time::Real;
use bevy::ui::widget::NodeImageMode;

use super::films::{Etat, Films};
use super::lecture::Lecture;
use super::tutoriels as du_serveur;
use crate::accessibilite::Accessibilite;
use crate::app::StateRes;
use crate::charte::*;
use crate::interface::acces::SansContraste;
use crate::options::Touches;
use crate::tutoriels::film::{Lecteur, Photo};
use crate::tutoriels::{bulle, dernier_geste, enfoncee, fondu, nom_touche, phrase};

/// Proportions de la scène.
const FORMAT: f32 = 16.0 / 9.0;
/// Jaune d'un geste et d'une touche enfoncée.
const JAUNE: Color = rgb(0xe8c547);
/// Ce que fait la souris, dans l'ordre de `GESTES`.
const NOMS_DES_GESTES: [&str; GESTES.len()] =
    ["", "Clic gauche", "Clic droit", "Double clic", "Glisser", "Bouton du milieu", "Molette"];
/// Combien de temps se voient l'onde d'un clic et le nom du geste (centièmes de seconde).
const ONDE: f32 = 50.0;
const NOM: f32 = 90.0;
/// Vitesse de la scène en mode épilepsie.
const LENTE: f32 = 0.6;
/// Ce que dit la scène sans film.
const CHARGEMENT: &str = "Chargement…";
const ABSENT: &str = "Le film de cette étape n'a pas pu être chargé.";

/// La place de la scène, et celle qu'elle montre : tutoriel, étape, largeur et hauteur (px).
#[derive(Component, Default)]
pub(in crate::interface) struct Cadre(Option<(usize, usize, UVec2)>);

/// La scène qu'on joue.
#[derive(Component)]
pub(in crate::interface) struct Scene {
    etape: Etape,
    /// Ses côtés (px).
    cote: Vec2,
    /// Où en est la boucle, et combien on en a fini (centièmes de seconde).
    t: f32,
    tours: usize,
    pause: bool,
    projection: Projection,
    /// Où va l'image du film.
    image: Handle<Image>,
}

/// Où en est le film d'une scène.
enum Projection {
    /// Pas encore reçu, ou pas encore d'image.
    Attente(Option<Lecteur>),
    /// On le voit.
    Joue(Lecteur),
    /// Absent ou illisible.
    Absent,
}

/// Ce qui change dans une scène ; un rang est celui de la bulle de l'étape.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(in crate::interface) enum Anime {
    Film,
    /// Ce qu'on lit tant qu'il n'y a pas de film.
    Annonce,
    Bulle(usize),
    /// Le losange qui montre ce dont elle parle.
    Queue(usize),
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

/// Le texte de l'annonce.
#[derive(Component)]
pub(in crate::interface) struct Annonce;

/// Couleurs d'un nœud quand il est opaque : son fond, son bord, son texte ou son image.
#[derive(Component, Clone, Copy)]
pub(in crate::interface) struct Peint {
    de: Anime,
    fond: Color,
    bord: Color,
    encre: Color,
}

impl Peint {
    fn de(de: Anime) -> Peint {
        Peint { de, fond: Color::NONE, bord: Color::NONE, encre: Color::WHITE }
    }
}

/// Où va un nœud : son coin sans échelle, qui se fait autour de son milieu.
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
    fn milliemes(&self, p: [i16; 2]) -> Vec2 {
        Vec2::from(p.map(|x| f32::from(x) / 1000.0)) * self.cote
    }

    /// Le même milieu, ramené pour qu'un nœud de cette taille tienne dans la scène.
    fn dedans(&self, m: Vec2, taille: Vec2) -> Vec2 {
        let demi = taille / 2.0 + Vec2::splat(4.0);
        m.clamp(demi.min(self.cote / 2.0), (self.cote - demi).max(self.cote / 2.0))
    }

    /// Durée d'une boucle (centièmes) : celle du film, dès qu'on l'a.
    fn duree(&self) -> f32 {
        match &self.projection {
            Projection::Joue(l) => l.film().duree(),
            _ => self.etape.duree.into(),
        }
    }

    /// Où est la pointe d'une bulle, et la direction où la bulle s'en écarte.
    fn attache(&self, k: usize) -> Option<(Vec2, Vec2)> {
        let b = self.etape.bulles.get(k)?;
        let vers = [Vec2::NEG_Y, Vec2::Y, Vec2::NEG_X, Vec2::X].get(usize::from(b.cote)).copied()?;
        Some((self.milliemes(b.place) + vers * self.cote.y * 0.03, vers))
    }

    /// Le dernier geste, s'il y en a un à montrer.
    fn geste(&self) -> Option<(Geste, f32)> {
        dernier_geste(&self.etape.gestes, self.t).filter(|(g, _)| g.geste > 0)
    }

    /// Opacité d'un nœud, de 0 à 1.
    fn opacite(&self, a: Anime) -> f32 {
        let joue = matches!(self.projection, Projection::Joue(_));
        match a {
            Anime::Annonce => f32::from(u8::from(!joue)),
            _ if !joue => 0.0,
            Anime::Bulle(k) | Anime::Queue(k) => self.etape.bulles.get(k).map_or(0.0, |b| bulle(b, self.t)),
            Anime::Onde => self.geste().map_or(0.0, |(_, depuis)| 1.0 - (depuis / ONDE).min(1.0)),
            Anime::Voile if self.pause => 0.0,
            Anime::Voile => fondu(self.t, self.duree()),
            _ => 1.0,
        }
    }

    /// Où va un nœud de cette taille ; `None` : il ne se voit pas.
    fn pose(&self, a: Anime, taille: Vec2) -> Option<Pose> {
        if self.opacite(a) < 0.01 {
            return None;
        }
        let h = self.cote.y;
        Some(match a {
            Anime::Film | Anime::Annonce | Anime::Voile => Pose::coin(Vec2::ZERO),
            Anime::Bulle(k) => {
                let (attache, vers) = self.attache(k)?;
                Pose::milieu(self.dedans(attache + vers * taille / 2.0, taille), taille)
            }
            Anime::Queue(k) => {
                Pose { rotation: std::f32::consts::FRAC_PI_4, ..Pose::milieu(self.attache(k)?.0, taille) }
            }
            Anime::Onde => {
                let (g, depuis) = self.geste()?;
                let echelle = Vec2::splat(0.2 + 0.8 * (depuis / ONDE).min(1.0));
                Pose { echelle, ..Pose::milieu(self.milliemes(g.place), taille) }
            }
            Anime::Geste(rang) => {
                let (g, _) = self.geste().filter(|(g, depuis)| g.geste == rang && *depuis < NOM)?;
                let vers = Vec2::new(h * 0.05 + taille.x / 2.0, h * 0.09);
                Pose::milieu(self.dedans(self.milliemes(g.place) + vers, taille), taille)
            }
            Anime::Touche(k, x, enfoncee_) => {
                let bas = enfoncee(&self.etape.touches, k, self.t);
                let y = h * 0.91 + if bas { 2.0 } else { 0.0 };
                (bas == enfoncee_).then(|| Pose::milieu(Vec2::new(x, y), taille))?
            }
            Anime::Progres => Pose::rempli(self.t / self.duree().max(1.0)),
        })
    }

    /// Avance de `dt` centièmes, si le film suit : il attend son image, et tout l'attend. Rend celle qu'il faut montrer.
    fn avancer(&mut self, dt: f32, recu: Option<&Etat>) -> Option<Photo> {
        let projection = std::mem::replace(&mut self.projection, Projection::Absent);
        let mut lecteur = match (projection, recu) {
            (Projection::Absent, _) | (Projection::Attente(None), Some(Etat::Absent)) => return None,
            (Projection::Attente(None), Some(Etat::Recu(film))) => Lecteur::lancer(film.clone()),
            (Projection::Attente(None), _) => {
                self.projection = Projection::Attente(None);
                return None;
            }
            (Projection::Attente(Some(l)) | Projection::Joue(l), _) => l,
        };
        let (images, duree) = (lecteur.film().images(), lecteur.film().duree());
        let fini = self.t + dt >= duree;
        let (t, tours) = if fini { (0.0, self.tours + 1) } else { (self.t + dt, self.tours) };
        let rang = (t / duree * images as f32) as usize;
        let photo = match lecteur.image(tours * images + rang.min(images - 1)) {
            Ok((photo, a_l_heure)) => {
                if a_l_heure {
                    (self.t, self.tours) = (t, tours);
                }
                photo
            }
            Err(e) => {
                warn!("film « {} » : {e}", self.etape.film);
                return None;
            }
        };
        let vu = photo.is_some() || lecteur.commence();
        self.projection = if vu { Projection::Joue(lecteur) } else { Projection::Attente(Some(lecteur)) };
        photo
    }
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
    touches: &'a Touches,
}

impl Atelier<'_> {
    fn remplir(&self, p: &mut ChildSpawnerCommands, s: &Scene) {
        let plein = Node { width: percent(100), height: percent(100), ..flottant() };
        let film = ImageNode { image_mode: NodeImageMode::Stretch, ..ImageNode::new(s.image.clone()) };
        p.spawn(mobile(Anime::Film, Peint::de(Anime::Film), plein.clone())).insert(film);
        let centre = Node { align_items: AlignItems::Center, justify_content: JustifyContent::Center, ..plein.clone() };
        p.spawn(mobile(Anime::Annonce, Peint { fond: CADRE, ..Peint::de(Anime::Annonce) }, centre))
            .with_child((Annonce, texte(CHARGEMENT, 24.0, DOUX)));
        self.bulles(p, s);
        self.gestes(p, s);
        self.touches(p, s);
        p.spawn(mobile(Anime::Voile, Peint { fond: ENCRE, ..Peint::de(Anime::Voile) }, plein));
        let bas = Node { top: Val::Auto, bottom: px(0), width: percent(100), height: px(4), ..flottant() };
        p.spawn(mobile(Anime::Progres, Peint { fond: TOUCHE, ..Peint::de(Anime::Progres) }, bas));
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

    fn gestes(&self, p: &mut ChildSpawnerCommands, s: &Scene) {
        let onde = Node {
            border: UiRect::all(px(3)),
            border_radius: BorderRadius::MAX,
            ..libre(Vec2::splat(s.cote.y * 0.13))
        };
        p.spawn(mobile(Anime::Onde, Peint { bord: JAUNE, ..Peint::de(Anime::Onde) }, onde));
        for (g, nom) in (0u8..).zip(NOMS_DES_GESTES).skip(1).filter(|x| s.etape.gestes.iter().any(|y| y.geste == x.0)) {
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

/// L'image d'un film, pour la carte graphique.
fn texture(p: Photo) -> Image {
    let [width, height] = p.cotes;
    Image::new(
        Extent3d { width, height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        p.pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// Pose la scène de la page, quand la page ou la place change.
pub(in crate::interface) fn poser(
    mut commands: Commands,
    (lecture, state, touches): (Res<Lecture>, Res<StateRes>, Res<Touches>),
    images: Res<Assets<Image>>,
    mut cadres: Query<(Entity, &ComputedNode, &mut Cadre)>,
) {
    let Ok((e, n, mut cadre)) = cadres.single_mut() else { return };
    let cote = ajuster(n.size() * n.inverse_scale_factor());
    let page = Some((lecture.tutoriel, lecture.etape, cote));
    if cadre.0 == page || cote.y == 0 {
        return;
    }
    cadre.0 = page;
    let Some(etape) = du_serveur(&state.0).get(lecture.tutoriel).and_then(|t| t.etapes.get(lecture.etape)).cloned()
    else {
        return;
    };
    let cote = cote.as_vec2();
    let (projection, image) = (Projection::Attente(None), images.reserve_handle());
    let scene = Scene { etape, cote, t: 0.0, tours: 0, pause: lecture.pause, projection, image };
    let atelier = Atelier { touches: &touches };
    commands.entity(e).despawn_children().with_children(|p| {
        let n =
            Node { overflow: Overflow::clip(), flex_shrink: 0.0, position_type: PositionType::Relative, ..libre(cote) };
        let mut noeud = p.spawn((n, BackgroundColor(ENCRE)));
        noeud.with_children(|p| atelier.remplir(p, &scene));
        noeud.insert(scene);
    });
}

/// Avance le film et la scène, et met chaque nœud à sa place et à ses couleurs.
#[allow(clippy::type_complexity)]
pub(in crate::interface) fn animer(
    temps: Res<Time<Real>>,
    (lecture, films, acces): (Res<Lecture>, Res<Films>, Res<Accessibilite>),
    mut images: ResMut<Assets<Image>>,
    mut scenes: Query<&mut Scene>,
    mut annonces: Query<&mut Text, With<Annonce>>,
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
    // Une image très longue ne saute pas la scène.
    let vitesse = if acces.epilepsie { LENTE } else { 1.0 };
    let dt = if s.pause { 0.0 } else { temps.delta_secs().min(0.1) * 100.0 * vitesse };
    let recu = films.etat(&s.etape.film);
    if let Some(photo) = s.avancer(dt, recu) {
        let _ = images.insert(s.image.id(), texture(photo));
    }
    for mut t in annonces.iter_mut().filter(|_| matches!(s.projection, Projection::Absent)) {
        t.set_if_neq(Text::new(ABSENT));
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
            if i.color != c {
                i.color = c;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::tutoriels::du_menu;
    use crate::tutoriels::film::tests::film;
    use crate::tutoriels::tests::exemples;

    /// La première étape d'essai, son film reçu, à cet instant.
    fn scene(t: f32) -> Scene {
        let (etape, cote) = (du_menu(&exemples())[0].etapes[0].clone(), Vec2::new(1600.0, 900.0));
        let projection = Projection::Joue(Lecteur::lancer(Arc::new(film())));
        Scene { etape, cote, t, tours: 0, pause: false, projection, image: Handle::default() }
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
        let mut s = scene(0.0);
        for t in (0u16..200).step_by(10).map(f32::from) {
            s.t = t;
            let fixes = [
                Anime::Film,
                Anime::Annonce,
                Anime::Onde,
                Anime::Geste(1),
                Anime::Geste(4),
                Anime::Voile,
                Anime::Progres,
            ];
            for a in (0..4).flat_map(|k| [Anime::Bulle(k), Anime::Queue(k)]).chain(fixes) {
                assert!((0.0..=1.0).contains(&s.opacite(a)), "{a:?} à {t}");
                let Some(p) = s.pose(a, Vec2::new(40.0, 20.0)) else { continue };
                let (Val::Px(x) | Val::Percent(x), Val::Px(y) | Val::Percent(y)) = (p.coin.x, p.coin.y) else {
                    panic!("{a:?} à {t} : {p:?}")
                };
                assert!([x, y, p.rotation, p.echelle.x, p.echelle.y].iter().all(|v| v.is_finite()), "{a:?} à {t}");
                assert!(p.echelle.min_element() > 0.0, "{a:?} à {t}");
            }
        }
        s.t = 0.0;
        assert_eq!(s.opacite(Anime::Voile), 1.0);
        s.pause = true;
        assert_eq!(s.opacite(Anime::Voile), 0.0);
    }

    #[test]
    fn un_geste_se_voit_puis_s_efface() {
        let mut s = scene(0.0);
        let g = s.etape.gestes[1];
        let mut nom = |t: f32| {
            s.t = f32::from(g.t) + t;
            s.pose(Anime::Geste(g.geste), Vec2::splat(20.0)).is_some()
        };
        assert_eq!([-5.0, 0.0, 80.0, 95.0].map(&mut nom), [false, true, true, false]);
    }

    #[test]
    fn une_touche_se_voit_une_fois() {
        let mut s = scene(0.0);
        let touche = s.etape.touches[0];
        for t in [0, touche.debut, touche.fin] {
            s.t = f32::from(t);
            let vues =
                [false, true].map(|e| s.pose(Anime::Touche(touche.touche, 800.0, e), Vec2::splat(20.0)).is_some());
            assert_eq!(vues, [t != touche.debut, t == touche.debut], "à {t}");
        }
    }

    #[test]
    fn la_scene_attend_son_film() {
        let mut s = Scene { projection: Projection::Attente(None), ..scene(0.0) };
        assert!(s.avancer(10.0, None).is_none() && s.avancer(10.0, Some(&Etat::Demande(0))).is_none());
        assert_eq!((s.t, s.opacite(Anime::Annonce), s.opacite(Anime::Film)), (0.0, 1.0, 0.0));
        let recu = Etat::Recu(Arc::new(film()));
        let debut = Instant::now();
        while s.tours == 0 {
            let avant = s.t;
            let photo = s.avancer(10.0, Some(&recu));
            assert!(s.t == avant || s.t == avant + 10.0 || (s.t == 0.0 && s.tours == 1), "de {avant} à {}", s.t);
            assert!(photo.is_none_or(|p| p.cotes == [320, 180]));
            assert!(debut.elapsed() < Duration::from_secs(30), "le film ne vient pas");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!((s.opacite(Anime::Annonce), s.opacite(Anime::Film)), (0.0, 1.0));
    }

    #[test]
    fn sans_film_elle_le_dit() {
        let mut s = Scene { projection: Projection::Attente(None), ..scene(0.0) };
        assert!(s.avancer(10.0, Some(&Etat::Absent)).is_none());
        assert!(matches!(s.projection, Projection::Absent) && s.opacite(Anime::Annonce) == 1.0);
        assert!((0..4).all(|k| s.opacite(Anime::Bulle(k)) == 0.0) && s.opacite(Anime::Voile) == 0.0);
    }
}
