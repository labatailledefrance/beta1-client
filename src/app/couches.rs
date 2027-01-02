//! Couches plates de la carte : tuiles de fond, contrôle, densités, population ; territoires.

#[allow(unused_imports)]
use super::*;
use crate::carte::tuiles::{CarteRes, N_DRAPE, TuileOubliee};
use crate::charte::{PAPIER, ligne, texte};
use crate::communes::ParCommune;
use crate::densite::ECHELLE_FOULE;
use crate::interface::barre::{Contenu, FermeLeMenu, MenuBarre};
use crate::interface::options::touche_action;
use crate::options::Action;
use crate::population::couche::CouchesPopulation;
use crate::rendu::couche::{Couche, Quad, couche, image, opacite, oublier};
use crate::rendu::mesh;
use crate::state::StateRes;
use crate::state::liaison::OUBLI_DENSITES;

/// Couche de densité : une couche par tile reçue.
#[derive(Resource, Default)]
pub(super) struct Couches {
    pub(super) tiles: BTreeMap<TileId, Couche>,
    /// (version des densités, centre, rayon masqué) de la dernière peinture.
    pub(super) peinte: Option<(u64, Pos, f32)>,
}

/// Maillage d'une couche drapée sur le globe, et son centre : fait la première fois.
#[derive(Component)]
pub(super) struct Drape(Handle<Mesh>, DVec3);

/// Couche de la vue contrôle de chaque tuile de la carte, et ce qu'elle montre.
#[derive(Resource, Default)]
pub(super) struct Controles(BTreeMap<carte::Cle, (Couche, Peinture)>);

/// Ce que montre une couche par commune : laquelle, et la version de ce dont elle est peinte.
type Peinture = (ParCommune, u64);

/// Distance (m) de la caméra au point visé où la densité et les couches par commune ont toute leur force.
const PLEINES: f32 = 10_000.0;

/// Tuiles de la vue contrôle repeintes par image au plus.
pub(super) const CONTROLE_PAR_IMAGE: usize = 6;

/// Bouton d'un territoire de la liste.
#[derive(Component)]
pub(super) struct BoutonTerritoire(pub(super) Territoire);

/// Touches des territoires, dans l'ordre de la liste.
const TOUCHES_TERRITOIRES: [Action; 6] = [
    Action::Territoire1,
    Action::Territoire2,
    Action::Territoire3,
    Action::Territoire4,
    Action::Territoire5,
    Action::Territoire6,
];

/// Fond des boutons de territoire : courant, autre.
pub(super) const FOND_COURANT: Color = crate::charte::AMI_FOND;

pub(super) const FOND_AUTRE: Color = crate::charte::CADRE;

/// Vue contrôle ou électricité (C-02) : peint, au-dessus de chaque tuile de la carte, ses
/// communes à leur teinte ; repeint quand l'état des communes change, quelques tuiles par
/// image. Interrupteurs éteints : rien (les couches déjà peintes sont cachées au placement).
#[allow(clippy::too_many_arguments)]
pub(super) fn peindre_controle(
    mut commands: Commands,
    quad: Res<Quad>,
    state: Res<StateRes>,
    (calques, communes): (Res<crate::calques::Calques>, Option<Res<crate::communes::CommunesRes>>),
    (carte_res, mut oubliees): (Res<CarteRes>, MessageReader<TuileOubliee>),
    mut controles: ResMut<Controles>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    for TuileOubliee(k) in oubliees.read() {
        if let Some((c, _)) = controles.0.remove(k) {
            oublier(&mut commands, &mut images, c);
        }
    }
    let Some(par) = calques.par_commune() else { return };
    let communes = communes.as_ref().and_then(|c| c.lues());
    // L'électricité se peint avec les communes : pas avant de les avoir lues.
    if par == ParCommune::Electricite && communes.is_none() {
        return;
    }
    let version = match par {
        ParCommune::Controle => (par, state.0.version_communes),
        ParCommune::Electricite => (par, state.0.energie.version),
    };
    let teinte = |code: u32| crate::controle::teinte_de(par, &state.0, communes, code);
    let cote = beta1_common::carte::N as u32;
    let mut faites = 0;
    for (&k, t) in carte_res.tuiles.iter() {
        if faites >= CONTROLE_PAR_IMAGE {
            break;
        }
        let posee = controles.0.get_mut(&k);
        if posee.as_ref().is_some_and(|(_, v)| *v == version) {
            continue;
        }
        let px = crate::controle::pixels(&t.communes, teinte);
        match posee {
            Some((c, v)) => {
                let _ = images.insert(c.image.id(), image(cote, cote, px, false));
                // Le matériau est repréparé avec la nouvelle image.
                let _ = mats.get_mut(&c.materiau);
                *v = version;
            }
            None => {
                let h = images.add(image(cote, cote, px, false));
                let c = couche(&mut commands, &quad, &mut mats, h, rendu::ordre_controle(k.0));
                controles.0.insert(k, (c, version));
            }
        }
        faites += 1;
    }
}

/// Repeint la couche de densité quand des densités arrivent, ou quand la vue
/// ou la zone des zombies individuels a bougé.
#[allow(clippy::too_many_arguments)]
pub(super) fn peindre_densites(
    mut commands: Commands,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    quad: Res<Quad>,
    mut couches: ResMut<Couches>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    let Some(v) = &vue.0 else { return };
    let masque = if v.echelle > ECHELLE_FOULE { 0.0 } else { state.0.rayon_individuel(v.centre) };
    let version = state.0.version_densites;
    if let Some((ver, centre, m)) = couches.peinte
        && ver == version
        && centre.distance(v.centre) < 25.0
        && (m - masque).abs() < 10.0
    {
        return;
    }
    let proches = state.0.densites_proches(v.centre, OUBLI_DENSITES);
    let parties: Vec<TileId> = couches.tiles.keys().filter(|t| !proches.contains_key(t)).copied().collect();
    for t in parties {
        if let Some(c) = couches.tiles.remove(&t) {
            oublier(&mut commands, &mut images, c);
        }
    }
    let cote = CASES_DENSITE as u32;
    for (t, niveaux) in &proches {
        let px = densite::pixels(*t, niveaux, v.centre, masque);
        match couches.tiles.get(t) {
            Some(c) => {
                if let Some(mut img) = images.get_mut(&c.image) {
                    img.data = Some(px);
                }
            }
            None => {
                let h = images.add(image(cote, cote, px, true));
                let c = couche(&mut commands, &quad, &mut mats, h, rendu::ORDRE_DENSITES);
                couches.tiles.insert(*t, c);
            }
        }
    }
    couches.peinte = Some((version, v.centre, masque));
}

/// Liste des territoires (métropole et outre-mer), dans leur menu de la barre des affichages, dès
/// que la population est connue : chacun avec sa touche.
pub(super) fn liste_territoires(
    mut commands: Commands,
    couches: Res<CouchesPopulation>,
    menus: Query<(Entity, &Contenu)>,
    touches: Res<crate::options::Touches>,
    mut faite: Local<bool>,
) {
    let (false, Some(pop)) = (*faite, &couches.population) else { return };
    let liste = territoires::territoires(&pop.etendues);
    let Some((menu, _)) = menus.iter().find(|(_, c)| c.0 == MenuBarre::Territoires) else { return };
    commands.entity(menu).with_children(|m| {
        for (k, t) in liste.into_iter().enumerate() {
            m.spawn((ligne(100.0), BoutonTerritoire(t), FermeLeMenu)).with_children(|b| {
                if let Some(a) = TOUCHES_TERRITOIRES.get(k) {
                    b.spawn(touche_action(*a, &touches.texte(*a)));
                }
                b.spawn(texte(t.nom, 20.0, PAPIER));
            });
        }
    });
    *faite = true;
}

/// Clic sur un territoire, ou touches 1 à 6 : la caméra y vole, par le globe, et le cadre.
#[allow(clippy::too_many_arguments)]
pub(super) fn choisir_territoire(
    (vue, globe, mut voler): (Res<VueRes>, Res<GlobeRes>, MessageWriter<crate::app::Voler>),
    clavier: Res<ButtonInput<KeyCode>>,
    souris: Res<ButtonInput<MouseButton>>,
    fenetres: Query<&Window>,
    mut boutons: Query<(&BoutonTerritoire, &RelativeCursorPosition, &mut BackgroundColor)>,
    externe: Res<crate::interface::InterfaceExterne>,
    reglees: Res<crate::options::Touches>,
) {
    let Some(v) = &vue.0 else { return };
    let mut choisi = None;
    let clic = souris.just_pressed(MouseButton::Left);
    for (k, (b, curseur, _)) in boutons.iter().enumerate() {
        let touche = !externe.clavier && TOUCHES_TERRITOIRES.get(k).is_some_and(|t| reglees.juste(*t, &clavier));
        if (clic && curseur.cursor_over()) || touche {
            choisi = Some(b.0);
        }
    }
    if let Some(t) = choisi {
        let fenetre = fenetres.single().map_or([1280.0, 720.0], |f| [f.width(), f.height()]);
        let h = fenetre[1];
        let de = match &globe.globe {
            Some(g) if g.actif => Some(g.g),
            _ => geodesie::geo_de(v.centre),
        };
        let mut arrivee = v.clone();
        arrivee.echelle = t.echelle(fenetre);
        let d1 = arrivee.distance(h);
        if let Some(de) = de {
            voler.write(crate::app::Voler(Vol::new(de, v.distance(h), t.centre, d1)));
        }
    }
    for (b, _, mut fond) in &mut boutons {
        let f = if b.0.zone == v.zone() { FOND_COURANT } else { FOND_AUTRE };
        if fond.0 != f {
            fond.0 = f;
        }
    }
}

/// Où sont posées les couches et le globe.
type Poses<'w, 's> =
    Query<'w, 's, (&'static mut Transform, &'static mut Visibility, &'static mut Mesh3d, Option<&'static Drape>)>;

/// Pose une couche : à plat dans le territoire de la caméra, ou drapée sur le
/// globe en `subdiv × subdiv` cases (maillage fait la première fois ; 0 : pas
/// sur le globe) ; cachée sinon.
#[allow(clippy::too_many_arguments)]
pub(super) fn poser_couche(
    c: &Couche,
    rect: (u8, f64, f64, f64, f64),
    subdiv: u32,
    v: &Vue,
    g: Option<&Globe>,
    quad: &Quad,
    (commands, meshes): (&mut Commands, &mut Assets<Mesh>),
    q: &mut Poses,
) {
    let Ok((mut tr, mut vis, mut mesh3d, drape)) = q.get_mut(c.entite) else { return };
    let (zone, x0, y0, l, h) = rect;
    let voulue = match g {
        Some(g) if g.actif => {
            if subdiv == 0 {
                Visibility::Hidden
            } else {
                let drape = drape.map(|d| (d.0.clone(), d.1)).or_else(|| {
                    let b = maillage::draper(zone, x0, y0, l, h, subdiv)?;
                    let ce = b.centre;
                    let m = meshes.add(mesh(b));
                    commands.entity(c.entite).insert(Drape(m.clone(), ce));
                    Some((m, ce))
                });
                match drape {
                    Some((m, ce)) => {
                        let (t, r, k) = g.pose(ce);
                        *tr = Transform { translation: t, rotation: r, scale: Vec3::splat(k) };
                        if mesh3d.0 != m {
                            mesh3d.0 = m;
                        }
                        Visibility::Inherited
                    }
                    None => Visibility::Hidden,
                }
            }
        }
        _ if zone != v.zone() => Visibility::Hidden,
        _ => {
            // Centre du rectangle, en position de jeu de la zone.
            let t = TileId::from_zone(zone, 0, 0).unwrap_or(v.origine);
            let centre =
                Pos { tile: t, local: [-500.0, -500.0] }.offset([(x0 + l / 2.0) as f32, (y0 + h / 2.0) as f32]);
            let m = v.monde(centre);
            *tr = Transform::from_xyz(m[0], m[1], 0.0).with_scale(Vec3::new(l as f32, h as f32, 1.0));
            if mesh3d.0 != quad.0 {
                mesh3d.0 = quad.0.clone();
            }
            Visibility::Inherited
        }
    };
    if *vis != voulue {
        *vis = voulue;
    }
}

/// Place les couches (l'origine peut avoir été recalée, le globe tourne) et le globe.
#[allow(clippy::too_many_arguments)]
pub(super) fn placer_couches(
    mut commands: Commands,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    quad: Res<Quad>,
    fenetres: Query<&Window>,
    couches: Res<Couches>,
    population: Res<CouchesPopulation>,
    (carte_res, controles): (Res<CarteRes>, Res<Controles>),
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatPlat>>,
    mut q: Poses,
    lumiere: Res<crate::ciel_rendu::LumiereCarte>,
    calques: Res<crate::calques::Calques>,
) {
    let Some(v) = &vue.0 else { return };
    let g = globe.globe.as_ref();
    let dist = v.distance(hauteur(&fenetres));
    let actif = g.is_some_and(|g| g.actif);
    // Densités et population : sur la carte et le globe seulement, pour voir d'un coup d'œil le
    // territoire repris ; cachées au sol (posées à z = 0, elles ne se voyaient que sur l'eau)
    // et quand la couche « Densité » est éteinte (C-02).
    // La vue contrôle, opaque, remplace la densité tant qu'elle est allumée (on ne verrait que
    // ses carrés au bord de la mer, là où la carte n'a pas de commune).
    let montrer = calques.montre(crate::calques::Couche::Densite)
        && calques.par_commune().is_none()
        && (actif || dist > crate::relief::VISIBLE);
    // Elles paraissent peu à peu sur la carte, comme la carte sur le relief ([`super::fondu`]).
    let paraitre = if actif { 1.0 } else { crate::nombres::lisse(crate::relief::VISIBLE, PLEINES, dist) };
    let cacher = |q: &mut Poses, e: Entity| {
        if !montrer
            && let Ok((_, mut vis, ..)) = q.get_mut(e)
            && *vis != Visibility::Hidden
        {
            *vis = Visibility::Hidden;
        }
    };
    // Globe : derrière tout, à partir de quelques dizaines de kilomètres.
    for &(e, ce) in &globe.morceaux {
        let Ok((mut tr, mut vis, ..)) = q.get_mut(e) else { continue };
        let voulue = match g {
            Some(g) if dist > GLOBE_MIN => {
                let (t, r, k) = g.pose(ce);
                *tr = Transform { translation: t, rotation: r, scale: Vec3::splat(k) };
                Visibility::Inherited
            }
            _ => Visibility::Hidden,
        };
        if *vis != voulue {
            *vis = voulue;
        }
    }
    // Densités : à plat seulement (5 km autour de la vue).
    for (t, c) in &couches.tiles {
        let rect = (t.zone(), f64::from(t.zone_ix()) * 1000.0, f64::from(t.iy) * 1000.0, 1000.0, 1000.0);
        poser_couche(c, rect, 0, v, g, &quad, (&mut commands, &mut meshes), &mut q);
        cacher(&mut q, c.entite);
        opacite(&mut mats, c, paraitre);
    }
    // Carte de fond : les niveaux fins sur le territoire, à partir de 32 km sur le globe.
    for (&k, t) in carte_res.tuiles.iter() {
        let (zone, x0, y0, l) = carte::emprise(k);
        let subdiv = if k.0 >= N_DRAPE { 16 } else { 0 };
        // Vue contrôle : au-dessus de sa tuile, quand l'interrupteur est allumé.
        if let Some((c, _)) = controles.0.get(&k) {
            poser_couche(c, (zone, x0, y0, l, l), subdiv, v, g, &quad, (&mut commands, &mut meshes), &mut q);
            opacite(&mut mats, c, paraitre);
            if calques.par_commune().is_none()
                && let Ok((_, mut vis, ..)) = q.get_mut(c.entite)
                && *vis != Visibility::Hidden
            {
                *vis = Visibility::Hidden;
            }
        }
        let c = &t.base;
        poser_couche(c, (zone, x0, y0, l, l), subdiv, v, g, &quad, (&mut commands, &mut meshes), &mut q);
        // Hors du globe, la mer de la carte s'efface devant la mer au large (module `mer`).
        let mer = if actif { 0.0 } else { 1.0 };
        if mats.get(&c.materiau).is_some_and(|m| m.reglage.y != mer)
            && let Some(mut m) = mats.get_mut(&c.materiau)
        {
            m.reglage.y = mer;
        }
        // Éclairage et brouillard du relief, en vue au sol (neutres ailleurs).
        if mats.get(&c.materiau).is_some_and(|m| m.teinte != lumiere.teinte || m.brume != lumiere.brume)
            && let Some(mut m) = mats.get_mut(&c.materiau)
        {
            m.teinte = lumiere.teinte;
            m.brume = lumiere.brume;
        }
    }
    // Population : opaque là où sont les zombies (`population::couleur`).
    let CouchesPopulation { population: Some(pop), zones, .. } = &*population else { return };
    for (zone, c) in zones {
        let Some(e) = pop.etendues.get(zone) else { continue };
        let rect = (
            *zone,
            f64::from(e.sud_ouest.zone_ix()) * 1000.0,
            f64::from(e.sud_ouest.iy) * 1000.0,
            f64::from(e.taille[0]) * 1000.0,
            f64::from(e.taille[1]) * 1000.0,
        );
        poser_couche(c, rect, 48, v, g, &quad, (&mut commands, &mut meshes), &mut q);
        cacher(&mut q, c.entite);
        opacite(&mut mats, c, paraitre);
    }
}
