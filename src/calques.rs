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
//! et cratères qui arrêtent les convois ([`crate::coupures`]). La vue contrôle et l'**électricité** des régions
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
use crate::interface::barre::{Contenu, MenuBarre};
use crate::interface::{BARRE, Bloque, ChangerSuivi};
use crate::population::Etendue;
use crate::terrain::Terrain;

/// Nom du fichier de préférence.
const CLE: &str = "couches.boutons";
/// Côté le plus long de la minicarte (pixels).
const MINI: f32 = 240.0;
/// Repeinte de la minicarte au plus toutes les … (s) : les comptes changent souvent.
const REPEINTE: f32 = 4.0;
/// Rayon de l'anneau d'une unité en alerte (pixels).
const PIXELS_ALERTE: f32 = 9.0;

/// Couches dynamiques affichées.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Calques {
    pub zombies: bool,
    pub depots: bool,
    pub alertes: bool,
    pub minicarte: bool,
    /// Vue contrôle (C-02) : la carte découpée par commune, à la couleur de son statut.
    pub controle: bool,
    /// Cercles au sol sous les unités et sous les zombies qui chassent.
    pub cercles: bool,
    /// Barres de progression des actions en cours ([`crate::avancement`]).
    pub avancement: bool,
    /// Brouillard de guerre sur les tiles inactives ([`crate::brouillard`]).
    pub brouillard: bool,
    /// Ponts touchés, cratères et épaves qui coupent une route ([`crate::coupures`]).
    pub coupures: bool,
    /// Nombre de colons au-dessus des logements habités ([`crate::colons`]).
    pub colons: bool,
    /// Communes dont la région a le courant (G-04), à la place de la vue contrôle.
    pub electricite: bool,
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
        Calques {
            zombies: true,
            depots: true,
            alertes: true,
            minicarte: true,
            controle: false,
            cercles: true,
            avancement: true,
            brouillard: true,
            coupures: true,
            colons: true,
            electricite: false,
        }
    }
}

/// Couches, dans l'ordre des boutons : nom.
const NOMS: [&str; 11] = [
    "Densité",
    "Dépôts",
    "Alertes",
    "Minicarte",
    "Contrôle",
    "Cercles",
    "Avancement",
    "Brouillard",
    "Coupures",
    "Colons",
    "Électricité",
];
/// Rangs des deux couches qui peignent les communes.
const CONTROLE: usize = 4;
const ELECTRICITE: usize = 10;
/// Icône de chaque bouton (`icones/<categorie>/<id>.png` de la publication d'assets).
const ICONES: [Option<(&str, &str)>; 11] = [
    Some(("couches", "densite-zombies")),
    Some(("couches", "constructions")),
    Some(("alertes", "unite-attaquee")),
    None,
    Some(("couches", "vue-controle")),
    None,
    None,
    None,
    Some(("couches", "route-coupee")),
    None,
    Some(("lieux", "cnpe")),
];

impl Calques {
    fn champ(&mut self, k: usize) -> Option<&mut bool> {
        match k {
            0 => Some(&mut self.zombies),
            1 => Some(&mut self.depots),
            2 => Some(&mut self.alertes),
            3 => Some(&mut self.minicarte),
            CONTROLE => Some(&mut self.controle),
            5 => Some(&mut self.cercles),
            6 => Some(&mut self.avancement),
            7 => Some(&mut self.brouillard),
            8 => Some(&mut self.coupures),
            9 => Some(&mut self.colons),
            ELECTRICITE => Some(&mut self.electricite),
            _ => None,
        }
    }

    fn valeur(self, k: usize) -> bool {
        let c = self;
        let etats = [
            c.zombies,
            c.depots,
            c.alertes,
            c.minicarte,
            c.controle,
            c.cercles,
            c.avancement,
            c.brouillard,
            c.coupures,
            c.colons,
            c.electricite,
        ];
        etats.get(k).copied().unwrap_or(false)
    }

    /// Allume ou éteint une couche ; des deux qui peignent les communes, une seule reste allumée.
    fn basculer(&mut self, k: usize) {
        if let Some(v) = self.champ(k) {
            *v = !*v;
        }
        match k {
            CONTROLE => self.electricite &= !self.controle,
            ELECTRICITE => self.controle &= !self.electricite,
            _ => {}
        }
    }

    /// Couche qui peint les communes, s'il y en a une d'allumée.
    pub fn par_commune(self) -> Option<ParCommune> {
        match (self.controle, self.electricite) {
            (true, _) => Some(ParCommune::Controle),
            (_, true) => Some(ParCommune::Electricite),
            _ => None,
        }
    }

    /// Depuis le texte gardé (`1` ou `0` par couche) ; défaut si illisible.
    pub fn lire(s: &str) -> Calques {
        let b: Vec<bool> = s.trim().bytes().map(|o| o == b'1').collect();
        // Une préférence d'avant la vue contrôle (4 couches), les cercles (5), l'avancement (6), le
        // brouillard (7), les coupures (8), les colons (9) ou l'électricité (10) reste lue : contrôle et
        // électricité éteints, les autres allumés.
        if !(4..=NOMS.len()).contains(&b.len()) || !s.trim().bytes().all(|o| o == b'0' || o == b'1') {
            return Calques::default();
        }
        Calques {
            zombies: b[0],
            depots: b[1],
            alertes: b[2],
            minicarte: b[3],
            controle: b.get(4) == Some(&true),
            cercles: b.get(5) != Some(&false),
            avancement: b.get(6) != Some(&false),
            brouillard: b.get(7) != Some(&false),
            coupures: b.get(8) != Some(&false),
            colons: b.get(9) != Some(&false),
            electricite: b.get(ELECTRICITE) == Some(&true),
        }
    }

    /// Texte à garder.
    pub fn ecrire(self) -> String {
        (0..NOMS.len()).map(|k| if self.valeur(k) { '1' } else { '0' }).collect()
    }
}

/// Section des catégories de lieux, sous les couches, dans le menu Filtres.
#[derive(Component)]
pub struct SectionLieux;
#[derive(Component)]
struct BoutonCouche(usize);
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

/// Calques : boutons et minicarte au jeu ; l'éditeur n'en garde que les couches peintes.
pub struct CalquesPlugin {
    pub jeu: bool,
}

impl Plugin for CalquesPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(crate::dossiers::lire_pref(CLE).map_or_else(Calques::default, |s| Calques::lire(&s)))
            .init_resource::<Mini>();
        if !self.jeu {
            app.add_systems(Update, (alertes, peindre).after(crate::app::placer_camera));
            return;
        }
        // Après l'interface, qui pose les menus à la création.
        app.add_systems(PostStartup, poser).add_systems(
            Update,
            (cliquer.run_if(crate::app::jeu_ouvert), alertes, peindre, minicarte.run_if(crate::app::jeu_ouvert))
                .after(crate::app::placer_camera),
        );
    }
}

/// Minicarte, en bas à droite, et interrupteurs des couches, dans le menu Filtres ; les
/// catégories de lieux viennent dessous, une fois `lieux.bin` lu.
fn poser(mut commands: Commands, menus: Query<(Entity, &Contenu)>) {
    commands
        .spawn((
            MiniCarte,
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
            for (k, nom) in NOMS.iter().enumerate() {
                r.spawn((ligne(COLONNE), BoutonCouche(k))).with_children(|b| {
                    b.spawn(case());
                    if let Some((c, i)) = ICONES[k] {
                        b.spawn(crate::icones::noeud(c, i, 16.0));
                    }
                    b.spawn(texte(*nom, 20.0, PAPIER));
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
        peindre_interrupteur(c.valeur(b.0), ligne, enfants, &mut fonds);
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
    let (true, Some(v), Ok(f), false) = (c.alertes, &vue.0, fenetres.single(), globe.actif()) else { return };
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
    let (true, Some(v), Some(pop)) = (c.minicarte, &vue.0, &population.population) else { return };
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
    let (true, Some(e), Some(h), false) = (c.minicarte, e, mini.image.clone(), globe.actif()) else {
        if n.display != Display::None {
            n.display = Display::None;
        }
        return;
    };
    if n.display != Display::Flex {
        n.display = Display::Flex;
    }
    if image.image != h {
        image.image = h;
    }
    let k = MINI / e.taille[0].max(e.taille[1]) as f32;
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
    // Rectangle de la vue : l'écran posé à plat autour du point visé, 4 pixels au moins.
    let [x, y] = place(&e, v.centre);
    let w = (f.width() * v.echelle / (e.taille[0] as f32 * 1_000.0) * l).max(4.0);
    let hv = (f.height() * v.echelle / (e.taille[1] as f32 * 1_000.0) * ht).max(4.0);
    if let Ok(mut cn) = cadre.single_mut() {
        cn.left = px(x * l - w / 2.0);
        cn.top = px(y * ht - hv / 2.0);
        cn.width = px(w);
        cn.height = px(hv);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use beta1_common::geo::TileId;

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
        let mut pleines = [None; NOMS.len()];
        for (b, enfants) in w.query::<(&BoutonCouche, &Children)>().iter(&w) {
            pleines[b.0] = enfants.first().and_then(|c| w.get::<BackgroundColor>(*c)).map(|f| f.0 != Color::NONE);
        }
        // Tout est allumé par défaut, sauf ce qui peint les communes.
        let attendues: [bool; NOMS.len()] = std::array::from_fn(|k| ![CONTROLE, ELECTRICITE].contains(&k));
        assert_eq!(pleines, attendues.map(Some));
    }

    #[test]
    fn preferences() {
        let mut c = Calques::default();
        assert_eq!(c.ecrire(), "11110111110");
        c.depots = false;
        assert_eq!(Calques::lire(&c.ecrire()), c);
        assert_eq!(Calques::lire("10x1"), Calques::default(), "illisible : défaut");
        assert!(!Calques::lire("0000\n").zombies);
        assert!(!Calques::lire("1111").controle, "préférence d'avant la vue contrôle");
        assert!(Calques::lire("11111").controle);
        assert!(Calques::lire("11110").cercles, "préférence d'avant les cercles");
        assert!(!Calques::lire("111100").cercles);
        assert!(Calques::lire("111100").avancement, "préférence d'avant l'avancement");
        assert!(!Calques::lire("1111010").avancement);
        assert!(Calques::lire("1111010").brouillard, "préférence d'avant le brouillard");
        assert!(!Calques::lire("11110110").brouillard);
        assert!(Calques::lire("11110110").coupures, "préférence d'avant les coupures");
        assert!(!Calques::lire("111101110").coupures);
        assert!(Calques::lire("111101110").colons, "préférence d'avant les colons");
        assert!(!Calques::lire("1111011110").colons);
        assert!(!Calques::lire("1111011111").electricite, "préférence d'avant l'électricité");
        assert!(Calques::lire("11110111111").electricite);
    }

    #[test]
    fn une_seule_couche_peint_les_communes() {
        let mut c = Calques::default();
        assert_eq!(c.par_commune(), None);
        c.basculer(CONTROLE);
        assert_eq!(c.par_commune(), Some(ParCommune::Controle));
        c.basculer(ELECTRICITE);
        assert_eq!((c.par_commune(), c.controle), (Some(ParCommune::Electricite), false));
        c.basculer(CONTROLE);
        assert_eq!((c.par_commune(), c.electricite), (Some(ParCommune::Controle), false));
        c.basculer(CONTROLE);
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
