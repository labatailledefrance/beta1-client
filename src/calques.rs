//! Calques de la carte (C-02, LOCATIONS.md « Carte et calques ») : un
//! interrupteur par couche dynamique, au-dessus de ceux des catégories de lieux
//! (`carte_lieux`), dans le menu **Filtres** de la barre des affichages
//! ([`crate::interface::barre`], F6) ; gardés dans les préférences du joueur, rien côté serveur.
//! Comme les filtres d'une console de supervision : chacun choisit ce qu'il regarde, le monde ne
//! change pas.
//!
//! Couches : densité des zombies (population et densités, sur la carte et le
//! globe seulement : le territoire repris d'un coup d'œil), dépôts (rayon et
//! centre au sol, partout), alertes (un anneau sur chaque unité en alerte),
//! la **minicarte** du territoire courant : mer, terre, étranger, zombies de
//! chaque tile, rectangle de la vue ; un clic y porte la caméra ; et les **cercles** au
//! sol, sur le relief, sous nos unités et sous les zombies qui chassent (celui d'une unité
//! choisie reste : on voit toujours à qui l'on donne un ordre) ; et l'**avancement** des actions
//! en cours, en barres au-dessus de ceux qui les font ([`crate::avancement`]) ; et le **brouillard de
//! guerre**, qui ternit les tiles inactives ([`crate::brouillard`]) ; et les **coupures**, ponts touchés
//! et cratères qui arrêtent les convois ([`crate::coupures`]) ; et la **météo** du territoire
//! ([`crate::meteo_carte`]) et les **constructions** utiles ([`crate::installations`]), sur la carte. La vue contrôle et l'**électricité** des régions
//! peignent toutes deux les communes ([`crate::controle`]) : allumer l'une éteint l'autre.

use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, futures_lite::future};
use bevy::ui::RelativeCursorPosition;

use beta1_common::geo::Pos;

use crate::app::{CouchesPopulation, Extrapolees, GlobeRes, StateRes, VueRes, sol};
use crate::charte::{AMI, DOUX, PAPIER, TRAIT, alerte, case, interrupteur, ligne, texte};
use crate::cinema::Cinema;
use crate::interface::barre::{Contenu, MenuBarre};
use crate::interface::{BARRE, Bloque, ChangerSuivi, MINICARTE, SurBarre};
use crate::options::elements::Element;
use crate::population::Etendue;
use crate::terrain::Terrain;

/// Nom du fichier de préférence.
const CLE: &str = "couches.boutons";
/// Couches de la plus ancienne préférence gardée.
const ANCIENNES: usize = 4;
/// Repeinte de la minicarte au plus toutes les … (s) : les comptes changent souvent.
const REPEINTE: f32 = 4.0;
/// Rayon de l'anneau d'une unité en alerte (pixels).
const PIXELS_ALERTE: f32 = 9.0;

/// Couches dynamiques, dans l'ordre des boutons et de la préférence gardée : une nouvelle s'ajoute à la fin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Couche {
    Densite,
    /// Dépôts proches : rayon et centre au sol.
    Depots,
    Alertes,
    Minicarte,
    /// Vue contrôle (C-02) : la carte découpée par commune, à la couleur de son statut.
    Controle,
    /// Cercles au sol sous les unités et sous les zombies qui chassent, et étiquettes des bâtiments que des unités
    /// occupent ([`crate::occupes`]).
    Cercles,
    /// Barres de progression des actions en cours ([`crate::avancement`]).
    Avancement,
    /// Brouillard de guerre sur les tiles inactives ([`crate::brouillard`]).
    Brouillard,
    /// Ponts touchés, cratères et épaves qui coupent une route ([`crate::coupures`]).
    Coupures,
    /// Nombre de colons au-dessus des logements habités ([`crate::colons`]).
    Colons,
    /// Communes dont la région a le courant (G-04), à la place de la vue contrôle.
    Electricite,
    /// Vent, pluie, neige et brume de tout le territoire ([`crate::meteo_carte`]).
    Meteo,
    /// Constructions bâties qui ont un rôle, partout ([`crate::installations`]).
    Installations,
    /// Ce que chaque port peut recevoir à cette heure ([`crate::ports`]).
    Ports,
}

impl Couche {
    /// Elle pose des repères dans le monde, sur ce qu'on y voit.
    fn repere(self) -> bool {
        use Couche::*;
        matches!(self, Depots | Alertes | Cercles | Avancement | Coupures | Colons | Installations | Ports)
    }
}

/// Une couche : elle, son nom, l'icône de son bouton (`icones/<categorie>/<id>.png` de la publication d'assets), et si
/// elle est allumée par défaut.
type Bouton = (Couche, &'static str, Option<(&'static str, &'static str)>, bool);

/// Boutons, un par couche, dans l'ordre de [`Couche`].
const BOUTONS: [Bouton; 14] = [
    (Couche::Densite, "Densité", Some(("couches", "densite-zombies")), true),
    (Couche::Depots, "Dépôts", Some(("ordres", "ravitailler-groupe")), true),
    (Couche::Alertes, "Alertes", Some(("alertes", "unite-attaquee")), true),
    (Couche::Minicarte, "Minicarte", None, true),
    (Couche::Controle, "Contrôle", Some(("couches", "vue-controle")), false),
    (Couche::Cercles, "Cercles", None, true),
    (Couche::Avancement, "Avancement", None, true),
    (Couche::Brouillard, "Brouillard", None, true),
    (Couche::Coupures, "Coupures", Some(("couches", "route-coupee")), true),
    (Couche::Colons, "Colons", None, true),
    (Couche::Electricite, "Électricité", Some(("lieux", "cnpe")), false),
    (Couche::Meteo, "Météo", Some(("couches", "meteo-vent")), false),
    (Couche::Installations, "Constructions", Some(("couches", "constructions")), true),
    (Couche::Ports, "Ports", Some(("lieux", "port")), false),
];

/// Couches allumées, dans l'ordre de [`Couche`].
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Calques {
    allumees: [bool; BOUTONS.len()],
    /// Mode cinéma : l'image du monde seule, sans ses repères.
    film: bool,
}

/// Couche qui peint la carte commune par commune.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParCommune {
    /// Qui tient la commune : la vue contrôle.
    Controle,
    /// Le courant de sa région.
    Electricite,
}

impl Default for Calques {
    fn default() -> Calques {
        Calques { allumees: BOUTONS.map(|(.., allumee)| allumee), film: false }
    }
}

impl Calques {
    /// La couche est allumée ; en mode cinéma, celles qui posent des repères dans le monde ne se montrent pas.
    pub fn montre(self, c: Couche) -> bool {
        self.allumees[c as usize] && !(self.film && c.repere())
    }

    /// Le joueur l'a allumée, qu'elle se montre ou non en mode cinéma.
    pub fn allumee(self, c: Couche) -> bool {
        self.allumees[c as usize]
    }

    /// L'image du monde seule : ni anneau ni itinéraire, même de ce qui est choisi.
    pub fn film(self) -> bool {
        self.film
    }

    /// Allume ou éteint une couche ; des deux qui peignent les communes, une seule reste allumée.
    fn basculer(&mut self, c: Couche) {
        self.allumees[c as usize] ^= true;
        let autre = match c {
            Couche::Controle => Couche::Electricite,
            Couche::Electricite => Couche::Controle,
            _ => return,
        };
        self.allumees[autre as usize] &= !self.allumees[c as usize];
    }

    /// Couche qui peint les communes, s'il y en a une d'allumée.
    pub fn par_commune(self) -> Option<ParCommune> {
        match (self.montre(Couche::Controle), self.montre(Couche::Electricite)) {
            (true, _) => Some(ParCommune::Controle),
            (_, true) => Some(ParCommune::Electricite),
            _ => None,
        }
    }

    /// Depuis le texte gardé (`1` ou `0` par couche) ; une préférence plus ancienne, plus courte, laisse les couches
    /// venues depuis à leur défaut. Tout au défaut si illisible.
    pub fn lire(s: &str) -> Calques {
        let b = s.trim().as_bytes();
        if !(ANCIENNES..=BOUTONS.len()).contains(&b.len()) || !b.iter().all(|o| matches!(o, b'0' | b'1')) {
            return Calques::default();
        }
        let mut c = Calques::default();
        for (allumee, o) in c.allumees.iter_mut().zip(b) {
            *allumee = *o == b'1';
        }
        c
    }

    /// Texte à garder.
    pub fn ecrire(self) -> String {
        self.allumees.map(|x| if x { '1' } else { '0' }).iter().collect()
    }
}

/// Section des catégories de lieux, sous les couches, dans le menu Filtres.
#[derive(Component)]
pub struct SectionLieux;
#[derive(Component)]
struct BoutonCouche(Couche);
#[derive(Component)]
struct MiniCarte;
#[derive(Component)]
struct CadreVue;

/// Image de la minicarte : zone peinte, heure de la dernière peinture lancée,
/// peinture en cours (zone, pixels calculés en tâche de fond).
#[derive(Resource, Default)]
struct Mini {
    zone: Option<u8>,
    image: Option<Handle<Image>>,
    peinte: f32,
    tache: Option<(u8, Task<Vec<u8>>)>,
}

/// Allume ou éteint une couche d'ailleurs que de son bouton (options de l'interface) : elle est gardée de même.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allumer(pub Couche, pub bool);

/// Calques : boutons et minicarte au jeu ; l'éditeur n'en garde que les couches peintes.
pub struct CalquesPlugin {
    pub jeu: bool,
}

impl Plugin for CalquesPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(crate::dossiers::lire_pref(CLE).map_or_else(Calques::default, |s| Calques::lire(&s)))
            .init_resource::<Mini>()
            .add_message::<Allumer>()
            .add_systems(PreUpdate, (filmer, allumer.in_set(crate::options::reglages::Application)));
        if !self.jeu {
            app.add_systems(Update, (alertes, peindre).in_set(crate::etapes::EtapeImage::Scene));
            return;
        }
        // Après l'interface, qui pose les menus à la création.
        app.add_systems(PostStartup, poser).add_systems(
            Update,
            (cliquer.run_if(crate::app::jeu_ouvert), alertes, peindre, minicarte.run_if(crate::app::jeu_ouvert))
                .in_set(crate::etapes::EtapeImage::Scene),
        );
    }
}

/// Minicarte, en bas à droite, et interrupteurs des couches, dans le menu Filtres ; les
/// catégories de lieux viennent dessous, une fois `lieux.bin` lu.
fn poser(mut commands: Commands, menus: Query<(Entity, &Contenu)>) {
    commands
        .spawn((
            MiniCarte,
            Element::Minicarte,
            SurBarre,
            Bloque,
            crate::interface::Encombre,
            RelativeCursorPosition::default(),
            ImageNode::default(),
            BorderColor::all(TRAIT),
            Node {
                position_type: PositionType::Absolute,
                bottom: px(BARRE + 12.0),
                right: px(12),
                border: UiRect::all(px(1)),
                display: Display::None,
                ..default()
            },
        ))
        .with_child((
            CadreVue,
            BorderColor::all(AMI),
            Node { position_type: PositionType::Absolute, border: UiRect::all(px(1)), ..default() },
        ));
    let Some((menu, _)) = menus.iter().find(|(_, c)| c.0 == MenuBarre::Filtres) else { return };
    let rangee = || Node { flex_wrap: FlexWrap::Wrap, row_gap: px(3), column_gap: percent(1), ..default() };
    commands.entity(menu).with_children(|m| {
        m.spawn(texte("Couches", 18.0, DOUX));
        m.spawn(rangee()).with_children(|r| {
            for (couche, nom, icone, _) in BOUTONS {
                r.spawn((ligne(COLONNE), BoutonCouche(couche))).with_children(|b| {
                    b.spawn(case());
                    if let Some((c, i)) = icone {
                        b.spawn(crate::icones::noeud(c, i, 16.0));
                    }
                    b.spawn(texte(nom, 20.0, PAPIER));
                });
            }
        });
        m.spawn(texte("Lieux", 18.0, DOUX));
        m.spawn((SectionLieux, rangee()));
    });
}

/// Part (%) du menu Filtres que prend un interrupteur : deux par rang.
pub const COLONNE: f32 = 49.5;

/// Allure d'un interrupteur (couche ou catégorie de lieux), allumé ou non : sa ligne, et sa case
/// (premier enfant).
pub fn peindre_interrupteur(allume: bool, ligne: Entity, enfants: &Children, fonds: &mut Query<&mut BackgroundColor>) {
    let (fond, case) = interrupteur(allume);
    for (e, f) in enfants.first().map(|c| (*c, case)).into_iter().chain([(ligne, fond)]) {
        if let Ok(mut x) = fonds.get_mut(e)
            && x.0 != f
        {
            x.0 = f;
        }
    }
}

/// Le mode cinéma ôte les repères du monde, et les rend.
fn filmer(cinema: Option<Res<Cinema>>, mut c: ResMut<Calques>) {
    let film = cinema.is_some_and(|x| x.actif);
    if c.film != film {
        c.film = film;
    }
}

/// Couches allumées ou éteintes d'ailleurs ([`Allumer`]).
fn allumer(mut lus: MessageReader<Allumer>, mut c: ResMut<Calques>) {
    let mut change = false;
    for &Allumer(couche, voulu) in lus.read() {
        if c.allumee(couche) != voulu {
            c.basculer(couche);
            change = true;
        }
    }
    if change {
        crate::dossiers::ecrire_pref(CLE, &c.ecrire());
    }
}

/// Clic sur un interrupteur : la couche est allumée ou éteinte, et gardée.
fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    mut c: ResMut<Calques>,
    boutons: Query<(&BoutonCouche, &RelativeCursorPosition, Entity, &Children)>,
    mut fonds: Query<&mut BackgroundColor>,
) {
    let clic = souris.just_pressed(MouseButton::Left);
    let mut change = false;
    for (b, curseur, ligne, enfants) in &boutons {
        if clic && curseur.cursor_over() {
            c.basculer(b.0);
            change = true;
        }
        peindre_interrupteur(c.montre(b.0), ligne, enfants, &mut fonds);
    }
    if change {
        crate::dossiers::ecrire_pref(CLE, &c.ecrire());
    }
}

/// Couche « Alertes » : un anneau cuivre sur chaque unité en alerte, à plat ou sur le relief ;
/// pour daltoniens, jaune et cerné d'un triangle (la forme dit l'alerte sans la couleur) ; en
/// contraste élevé, cerné de noir.
#[allow(clippy::too_many_arguments)]
fn alertes(
    c: Res<Calques>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    ex: Res<Extrapolees>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    mut gizmos: Gizmos,
) {
    let (true, Some(v), Ok(f), false) = (c.montre(Couche::Alertes), &vue.0, fenetres.single(), globe.actif()) else {
        return;
    };
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let r = (PIXELS_ALERTE * v.echelle).max(3.0);
    let (couleur, daltonisme, contraste) =
        (alerte(), crate::accessibilite::daltonisme(), crate::accessibilite::contraste());
    for a in &state.0.alertes {
        // Une unité a bougé depuis ; un lieu, non.
        let unite = a.genre.d_unite().then(|| ex.position(a.unite)).flatten();
        let p = unite.unwrap_or(a.pos);
        let c = sol(v, relief, p);
        if contraste {
            gizmos.circle(Isometry3d::from_translation(c), r * 0.85, Color::BLACK).resolution(16);
            gizmos.circle(Isometry3d::from_translation(c), r * 1.15, Color::BLACK).resolution(16);
        }
        gizmos.circle(Isometry3d::from_translation(c), r, couleur).resolution(16);
        if daltonisme {
            let triangle = crate::lieux::sommets(crate::lieux::Forme::Triangle).unwrap_or_default();
            gizmos.linestrip(triangle.into_iter().map(|s| c + Vec3::new(s[0], s[1], 0.0) * r * 2.0), couleur);
        } else {
            gizmos.circle(Isometry3d::from_translation(c), r * 1.4, couleur.with_alpha(0.5)).resolution(16);
        }
    }
}

/// Coin sud-ouest (bord) d'une étendue.
fn coin(e: &Etendue) -> Pos {
    Pos { tile: e.sud_ouest, local: [-500.0, -500.0] }
}

/// Place de `p` dans la minicarte de l'étendue `e` : (x, y) de 0 à 1, y vers le bas.
pub fn place(e: &Etendue, p: Pos) -> [f32; 2] {
    let d = coin(e).vector_to(p);
    [d[0] / (e.taille[0] as f32 * 1_000.0), 1.0 - d[1] / (e.taille[1] as f32 * 1_000.0)]
}

/// Point de l'étendue `e` à la place (x, y) de la minicarte (inverse de [`place`]).
pub fn point(e: &Etendue, xy: [f32; 2]) -> Pos {
    coin(e).offset([xy[0] * e.taille[0] as f32 * 1_000.0, (1.0 - xy[1]) * e.taille[1] as f32 * 1_000.0])
}

/// Repeint l'image de la minicarte : au changement de territoire, puis toutes les
/// [`REPEINTE`] s. Les pixels se calculent en tâche de fond (toutes les tiles du
/// territoire), puis sont posés ; une peinture à la fois.
fn peindre(
    c: Res<Calques>,
    vue: Res<VueRes>,
    state: Res<StateRes>,
    temps: Res<Time>,
    population: Res<CouchesPopulation>,
    mut mini: ResMut<Mini>,
    mut images: ResMut<Assets<Image>>,
) {
    let (true, Some(v), Some(pop)) = (c.montre(Couche::Minicarte), &vue.0, &population.population) else { return };
    // Peinture finie : posée.
    if let Some((zone, tache)) = mini.tache.as_mut()
        && let Some(px) = block_on(future::poll_once(tache))
    {
        let zone = *zone;
        mini.tache = None;
        if let Some(e) = pop.etendues.get(&zone) {
            let mut img = Image::new(
                Extent3d { width: e.taille[0], height: e.taille[1], depth_or_array_layers: 1 },
                TextureDimension::D2,
                px,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
            );
            img.sampler = bevy::image::ImageSampler::linear();
            match mini.image.clone().filter(|_| mini.zone == Some(zone)) {
                Some(h) => {
                    if let Some(mut i) = images.get_mut(&h) {
                        *i = img;
                    }
                }
                None => mini.image = Some(images.add(img)),
            }
            mini.zone = Some(zone);
        }
    }
    let zone = v.centre.tile.zone();
    let t = temps.elapsed_secs();
    if mini.tache.is_some() || (mini.zone == Some(zone) && t - mini.peinte < REPEINTE) {
        return;
    }
    if !pop.etendues.contains_key(&zone) {
        return;
    }
    let (pop, comptes) = (Arc::clone(pop), Arc::clone(&state.0.comptes));
    mini.tache = Some((zone, AsyncComputeTaskPool::get().spawn(async move { pop.minicarte(zone, &comptes) })));
    mini.peinte = t;
}

/// Minicarte : taille selon le territoire, rectangle de la vue, clic pour y aller.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn minicarte(
    c: Res<Calques>,
    (vue, mut viser): (Res<VueRes>, MessageWriter<crate::app::Viser>),
    globe: Res<GlobeRes>,
    population: Res<CouchesPopulation>,
    mini: Res<Mini>,
    souris: Res<ButtonInput<MouseButton>>,
    fenetres: Query<&Window>,
    mut suivi: MessageWriter<ChangerSuivi>,
    mut carte: Query<(&mut Node, &mut ImageNode, &RelativeCursorPosition), (With<MiniCarte>, Without<CadreVue>)>,
    mut cadre: Query<&mut Node, (With<CadreVue>, Without<MiniCarte>)>,
) {
    let Ok((mut n, mut image, curseur)) = carte.single_mut() else { return };
    let zone = vue.0.as_ref().map(|v| v.centre.tile.zone());
    let e = population.population.as_ref().zip(zone).and_then(|(p, z)| p.etendues.get(&z).copied());
    let (true, Some(e), Some(h), false) = (c.montre(Couche::Minicarte), e, mini.image.clone(), globe.actif()) else {
        crate::charte::cacher(&mut n);
        return;
    };
    if n.display != Display::Flex {
        n.display = Display::Flex;
    }
    if image.image != h {
        image.image = h;
    }
    let k = MINICARTE / e.taille[0].max(e.taille[1]) as f32;
    let (l, ht) = (e.taille[0] as f32 * k, e.taille[1] as f32 * k);
    if n.width != px(l) || n.height != px(ht) {
        n.width = px(l);
        n.height = px(ht);
    }
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    // Clic : la caméra va au point choisi (et ne suit plus personne).
    if souris.just_pressed(MouseButton::Left)
        && curseur.cursor_over()
        && let Some(r) = curseur.normalized
    {
        suivi.write(ChangerSuivi(None));
        viser.write(crate::app::Viser::centre(point(&e, [r.x + 0.5, r.y + 0.5])));
    }
    // Rectangle de la vue : l'écran posé à plat autour du point visé.
    let [x, y] = place(&e, v.centre);
    let part = |pixels: f32, km: u32| pixels * v.echelle / (km as f32 * 1_000.0);
    let [gauche, large] = dedans(x * l, part(f.width(), e.taille[0]) * l, l);
    let [haut, hauteur] = dedans(y * ht, part(f.height(), e.taille[1]) * ht, ht);
    if let Ok(mut cn) = cadre.single_mut() {
        let voulu = (px(gauche), px(large), px(haut), px(hauteur));
        if (cn.left, cn.width, cn.top, cn.height) != voulu {
            (cn.left, cn.width, cn.top, cn.height) = voulu;
        }
    }
}

/// Côté le plus court du cadre de la vue (pixels).
const CADRE_MIN: f32 = 4.0;

/// Début et longueur, sur un côté de la minicarte long de `cote` pixels, de ce qu'on voit : `vue` pixels autour de
/// `centre`. Le cadre ne déborde pas de la minicarte et garde [`CADRE_MIN`] pixels, au bord si l'on regarde au-delà.
fn dedans(centre: f32, vue: f32, cote: f32) -> [f32; 2] {
    let demi = (vue / 2.0).max(CADRE_MIN / 2.0);
    let debut = (centre - demi).clamp(0.0, (cote - CADRE_MIN).max(0.0));
    let fin = (centre + demi).clamp(debut + CADRE_MIN, cote.max(debut + CADRE_MIN));
    [debut, fin - debut]
}

#[cfg(test)]
pub(crate) mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use beta1_common::geo::TileId;

    /// Les couches du départ, celle-là allumée ou éteinte.
    pub(crate) fn regles(c: Couche, montre: bool) -> Calques {
        let mut v = Calques::default();
        if v.montre(c) != montre {
            v.basculer(c);
        }
        v
    }

    #[test]
    fn le_menu_filtres_montre_chaque_couche_et_son_etat() {
        let mut w = World::new();
        w.init_resource::<ButtonInput<MouseButton>>();
        w.insert_resource(Calques::default());
        w.spawn((Contenu(MenuBarre::Territoires), Node::default()));
        let menu = w.spawn((Contenu(MenuBarre::Filtres), Node::default())).id();
        w.run_system_once(poser).unwrap();
        w.run_system_once(cliquer).unwrap();
        // Deux titres, la rangée des couches et celle des lieux, remplie plus tard.
        assert_eq!(w.get::<Children>(menu).map(|c| c.len()), Some(4));
        assert_eq!(w.query::<&SectionLieux>().iter(&w).count(), 1);
        let mut pleines = [None; BOUTONS.len()];
        for (b, enfants) in w.query::<(&BoutonCouche, &Children)>().iter(&w) {
            pleines[b.0 as usize] =
                enfants.first().and_then(|c| w.get::<BackgroundColor>(*c)).map(|f| f.0 != Color::NONE);
        }
        // Tout est allumé par défaut, sauf ce qui peint les communes, la météo et les ports.
        let eteintes = [Couche::Controle, Couche::Electricite, Couche::Meteo, Couche::Ports];
        assert_eq!(pleines, BOUTONS.map(|(c, ..)| Some(!eteintes.contains(&c))));
    }

    #[test]
    fn le_cadre_de_la_vue_reste_dans_la_minicarte() {
        assert_eq!(dedans(120.0, 40.0, 240.0), [100.0, 40.0]);
        assert_eq!(dedans(120.0, 1.0, 240.0), [118.0, 4.0], "encore visible de tout près");
        assert_eq!(dedans(230.0, 60.0, 240.0), [200.0, 40.0], "coupé au bord");
        assert_eq!(dedans(200.0, 2_000.0, 240.0), [0.0, 240.0], "tout le territoire est à l'écran");
        assert_eq!([dedans(-50.0, 20.0, 240.0), dedans(900.0, 20.0, 240.0)], [[0.0, 4.0], [236.0, 4.0]], "au-delà");
    }

    #[test]
    fn le_mode_cinema_ote_les_reperes_et_les_rend() {
        let mut w = World::new();
        w.insert_resource(Calques::default());
        w.init_resource::<Cinema>();
        let montre = |w: &mut World, actif| {
            w.resource_mut::<Cinema>().actif = actif;
            w.run_system_once(filmer).unwrap();
            let c = *w.resource::<Calques>();
            [Couche::Cercles, Couche::Alertes, Couche::Brouillard].map(|x| c.montre(x))
        };
        assert_eq!([montre(&mut w, true), montre(&mut w, false)], [[false, false, true], [true; 3]]);
        assert_eq!(w.resource::<Calques>().ecrire(), Calques::default().ecrire(), "la préférence ne bouge pas");
    }

    #[test]
    fn un_bouton_par_couche_dans_l_ordre() {
        assert!(BOUTONS.iter().enumerate().all(|(k, (c, ..))| *c as usize == k));
    }

    #[test]
    fn preferences() {
        let mut c = Calques::default();
        assert_eq!(c.ecrire(), "11110111110010");
        c.basculer(Couche::Depots);
        c.basculer(Couche::Meteo);
        assert_eq!(c.ecrire(), "10110111110110");
        assert_eq!(Calques::lire(&c.ecrire()), c);
        for illisible in ["10x1", "111", "111111111111111"] {
            assert_eq!(Calques::lire(illisible), Calques::default());
        }
        assert!(!Calques::lire("0000\n").montre(Couche::Densite));
        // Une préférence d'avant une couche la laisse à son défaut.
        let ancienne = Calques::lire("11110");
        assert!(ancienne.montre(Couche::Cercles) && ancienne.montre(Couche::Installations));
        assert!(!ancienne.montre(Couche::Electricite) && !ancienne.montre(Couche::Meteo));
        assert!(Calques::lire("11111").montre(Couche::Controle));
        assert!(!Calques::lire("111100").montre(Couche::Cercles));
    }

    #[test]
    fn une_couche_s_allume_d_ailleurs() {
        let mut w = World::new();
        w.init_resource::<Messages<Allumer>>();
        w.insert_resource(Calques::default());
        // Déjà allumée : rien ne change ; l'autre s'éteint.
        w.write_message(Allumer(Couche::Avancement, true));
        w.write_message(Allumer(Couche::Minicarte, false));
        w.run_system_once(allumer).unwrap();
        let c = *w.resource::<Calques>();
        assert!(c.allumee(Couche::Avancement) && !c.allumee(Couche::Minicarte));
        assert_eq!(c, regles(Couche::Minicarte, false));
    }

    #[test]
    fn une_seule_couche_peint_les_communes() {
        let mut c = Calques::default();
        assert_eq!(c.par_commune(), None);
        c.basculer(Couche::Controle);
        assert_eq!(c.par_commune(), Some(ParCommune::Controle));
        c.basculer(Couche::Electricite);
        assert_eq!((c.par_commune(), c.montre(Couche::Controle)), (Some(ParCommune::Electricite), false));
        c.basculer(Couche::Controle);
        assert_eq!((c.par_commune(), c.montre(Couche::Electricite)), (Some(ParCommune::Controle), false));
        c.basculer(Couche::Controle);
        assert_eq!(c.par_commune(), None, "éteinte, elle ne rallume pas l'autre");
    }

    #[test]
    fn place_et_point_se_repondent() {
        let e = Etendue { sud_ouest: TileId { ix: 100, iy: 6000 }, taille: [1000, 1100] };
        let p = Pos { tile: TileId { ix: 600, iy: 6550 }, local: [0.0, 0.0] };
        let [x, y] = place(&e, p);
        assert!((x - 0.5005).abs() < 1e-4 && (y - (1.0 - 550.5 / 1100.0)).abs() < 1e-4);
        assert!(point(&e, [x, y]).distance(p) < 1.0);
        assert_eq!(place(&e, coin(&e)), [0.0, 1.0], "coin sud-ouest : en bas à gauche");
    }
}
