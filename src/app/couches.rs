//! Couches plates de la carte : tuiles de fond, contrôle, densités, population ; territoires.

use bevy::camera::visibility::RenderLayers;

#[allow(unused_imports)]
use super::*;
use crate::calques::ParCommune;
use crate::charte::{PAPIER, ligne, texte};
use crate::interface::barre::{Contenu, FermeLeMenu, MenuBarre};
use crate::interface::options::touche_action;
use crate::options::Action;

/// Une couche plate : entité, image, matériau, et maillage drapé (s'il a été fait).
pub(super) struct Couche {
    pub(super) entite: Entity,
    pub(super) image: Handle<Image>,
    pub(super) materiau: Handle<MatPlat>,
    pub(super) drape: Option<(Handle<Mesh>, DVec3)>,
}

/// Couche de densité : une couche par tile reçue.
#[derive(Resource, Default)]
pub(super) struct Couches {
    pub(super) tiles: BTreeMap<TileId, Couche>,
    /// (version des densités, centre, rayon masqué) de la dernière peinture.
    pub(super) peinte: Option<(u64, Pos, f32)>,
}

/// Pixels de la population de chaque zone : (zone, pixels RGBA).
pub(super) type PixelsZones = Vec<(u8, Vec<u8>)>;

/// Population de toutes les tiles : une couche par zone de projection.
#[derive(Resource, Default)]
pub(crate) struct CouchesPopulation {
    /// Partagée avec les peintures en tâche de fond (index national compris).
    pub(crate) population: Option<Arc<Population>>,
    pub(super) zones: BTreeMap<u8, Couche>,
    /// (version des comptes, version des densités) de la dernière peinture posée.
    pub(super) peinte: Option<(u64, u64)>,
    /// Peinture en cours, en tâche de fond, et les versions qu'elle peint.
    pub(super) peinture: Option<((u64, u64), Task<PixelsZones>)>,
}

/// Carré unité (1 × 1 m dans le plan XY, tourné vers +Z), partagé par les couches à plat.
#[derive(Resource)]
pub(super) struct Quad(pub(super) Handle<Mesh>);

/// Densités gardées jusqu'à cette distance de la caméra (m).
pub(super) const OUBLI_DENSITES: f32 = 12_000.0;

/// Premier niveau de la carte drapé sur le globe (32 km) : en dessous, il serait trop fin pour la vue.
pub(super) const N_DRAPE: u32 = 5;

/// Requêtes HTTP en cours.
#[derive(Clone, Copy)]
pub(super) enum Requete {
    Publications,
    ManifesteTiles,
    ManifesteAssets,
    Index,
    Monde,
    /// Index d'un paquet de la carte (niveau, bx, by).
    PaquetCarte(u32, i32, i32),
    /// Tuile de la carte (niveau, x, y).
    TuileCarte(u32, i32, i32),
    /// Paquet entier de la carte (niveau, bx, by), préchargé au démarrage.
    PaquetComplet(u32, i32, i32),
    /// Plage regroupant plusieurs tuiles d'un paquet (numéro dans `CarteRes::plages`).
    PlageCarte(u32),
    /// Police de l'interface : 0 DotGothic16 (repli), 1 texte, 2 titres. Par nos requêtes,
    /// comme le reste : bornées, réessayées après un 429, gardées dans le cache disque.
    Police(u8),
}

/// Index d'un paquet de la carte : demandé, absent, ou (x, y) → (décalage, taille).
pub(super) enum IndexPaquet {
    Demande,
    Absent,
    Pret(BTreeMap<(i32, i32), (u64, u64)>),
}

/// Carte de fond : paquets connus, tuiles en cache (une couche chacune).
#[derive(Resource, Default)]
pub(crate) struct CarteRes {
    /// Paquets qui existent (depuis l'index national) ; `None` tant qu'il n'est pas lu.
    pub(super) existants: Option<std::collections::BTreeSet<(u32, i32, i32)>>,
    pub(super) paquets: BTreeMap<(u32, i32, i32), IndexPaquet>,
    pub(super) tuiles: carte::Cache<TuileCarte>,
    pub(super) en_cours: std::collections::BTreeSet<carte::Cle>,
    pub(super) absentes: std::collections::BTreeSet<carte::Cle>,
    /// Réponses reçues, traitées par `carte_recevoir`.
    pub(super) recues: Vec<(Requete, Reponse)>,
    /// Paquets entiers des niveaux de 32 km et plus (15 Mo pour la France),
    /// préchargés au démarrage : leurs tuiles se lisent ici, sans requête.
    pub(super) complets: BTreeMap<(u32, i32, i32), Vec<u8>>,
    /// Paquets entiers demandés, et reçus (ou absents) ; `None` avant le lancement.
    pub(super) nationaux: Option<(u32, u32)>,
    /// Paquets entiers encore à demander (les plus grossiers à la fin, pris d'abord), et demandés.
    pub(super) a_precharger: Vec<(u32, i32, i32)>,
    pub(super) lances: u32,
    /// Paquets plus fins demandés entiers, pour le relief lointain.
    pub(super) demandes: BTreeSet<(u32, i32, i32)>,
    /// Tuiles prêtes sur les tuiles voulues, tant que l'écran de chargement est ouvert.
    pub(super) depart: Option<(u32, u32)>,
    /// Requêtes HTTP en vol (index de paquets et plages).
    pub(super) en_vol: usize,
    /// Plages en vol : numéro → (tuile, décalage, taille) de chaque tuile couverte.
    pub(super) plages: BTreeMap<u32, Morceaux>,
    pub(super) prochaine: u32,
}

/// Une tuile de la carte posée : sa couche, la commune de chaque pixel (vue contrôle) et la
/// couche de la vue contrôle, avec la version des communes à laquelle elle a été peinte.
pub(super) struct TuileCarte {
    pub(super) base: Couche,
    pub(super) communes: Arc<crate::controle::CommunesTuile>,
    pub(super) controle: Option<(Couche, Peinture)>,
    /// La même, qui paraît sur le relief quand on s'éloigne ([`super::fondu`]) ; faite la première fois.
    pub(super) fondu: Option<Couche>,
}

/// Ce que montre une couche par commune : laquelle, et la version de ce dont elle est peinte.
type Peinture = (ParCommune, u64);

/// Distance (m) de la caméra au point visé où la densité et les couches par commune ont toute leur force.
const PLEINES: f32 = 10_000.0;

/// Tuiles de la vue contrôle repeintes par image au plus.
pub(super) const CONTROLE_PAR_IMAGE: usize = 6;

/// Tuiles lues dans les paquets entiers par image au plus (décodage et image chacune).
pub(super) const LOCALES_PAR_IMAGE: usize = 8;

/// Tuiles d'une plage : (tuile, décalage, taille).
pub(super) type Morceaux = Vec<(carte::Cle, u64, u64)>;

/// Tuiles de la carte gardées (≈ 250 ko de mémoire graphique chacune).
pub(super) const TUILES_MAX: usize = 300;

/// Requêtes de la carte en vol au plus (index de paquets et plages).
pub(super) const EN_VOL_MAX: usize = 6;

/// Paquets entiers en vol au plus : avec la carte, le relief et les fichiers
/// nationaux, 16 requêtes au plus, la limite du serveur de données par adresse IP.
pub(super) const COMPLETS_EN_VOL: usize = 3;

/// Tuiles manquantes examinées par image au plus, avant d'être regroupées en plages.
pub(super) const TUILES_PAR_PASSE: usize = 64;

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

/// Image RGBA (sRGB) d'une couche.
pub(super) fn image(largeur: u32, hauteur: u32, px: Vec<u8>, garder: bool) -> Image {
    let usage = if garder {
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD
    } else {
        // Envoyée au GPU puis oubliée côté CPU.
        RenderAssetUsages::RENDER_WORLD
    };
    let mut img = Image::new(
        Extent3d { width: largeur, height: hauteur, depth_or_array_layers: 1 },
        TextureDimension::D2,
        px,
        TextureFormat::Rgba8UnormSrgb,
        usage,
    );
    img.sampler = ImageSampler::nearest();
    img
}

/// Crée une couche plate (cachée jusqu'à ce que `placer_couches` la pose).
pub(super) fn couche(
    commands: &mut Commands,
    quad: &Quad,
    mats: &mut Assets<MatPlat>,
    image: Handle<Image>,
    ordre: f32,
) -> Couche {
    let materiau = mats.add(MatPlat::new(image.clone(), ordre));
    let entite = commands
        .spawn((
            Mesh3d(quad.0.clone()),
            MeshMaterial3d(materiau.clone()),
            Transform::default(),
            Visibility::Hidden,
            RenderLayers::layer(CALQUE_SANS_REFLET),
        ))
        .id();
    Couche { entite, image, materiau, drape: None }
}

/// Oublie une couche : entité et image.
pub(super) fn oublier(commands: &mut Commands, images: &mut Assets<Image>, meshes: &mut Assets<Mesh>, c: Couche) {
    commands.entity(c.entite).despawn();
    images.remove(&c.image);
    if let Some((m, _)) = c.drape {
        meshes.remove(&m);
    }
}

/// Vue contrôle ou électricité (C-02) : peint, au-dessus de chaque tuile de la carte, ses
/// communes à leur teinte ; repeint quand l'état des communes change, quelques tuiles par
/// image. Interrupteurs éteints : rien (les couches déjà peintes sont cachées au placement).
#[allow(clippy::too_many_arguments)]
pub(super) fn peindre_controle(
    mut commands: Commands,
    quad: Res<Quad>,
    state: Res<StateRes>,
    (calques, communes): (Res<crate::calques::Calques>, Option<Res<crate::communes::CommunesRes>>),
    mut carte_res: ResMut<CarteRes>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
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
    for (&k, t) in carte_res.tuiles.iter_mut() {
        if faites >= CONTROLE_PAR_IMAGE {
            break;
        }
        if t.controle.as_ref().is_some_and(|(_, v)| *v == version) {
            continue;
        }
        let px = crate::controle::pixels(&t.communes, teinte);
        match &mut t.controle {
            Some((c, v)) => {
                let _ = images.insert(c.image.id(), image(cote, cote, px, false));
                // Le matériau est repréparé avec la nouvelle image.
                let _ = mats.get_mut(&c.materiau);
                *v = version;
            }
            None => {
                let h = images.add(image(cote, cote, px, false));
                let c = couche(&mut commands, &quad, &mut mats, h, rendu::ordre_controle(k.0));
                t.controle = Some((c, version));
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
    mut state: ResMut<StateRes>,
    vue: Res<VueRes>,
    quad: Res<Quad>,
    mut couches: ResMut<Couches>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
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
    // `bypass_change_detection` : oublier les tiles lointaines ne doit pas repeindre la ligne d'état.
    state.bypass_change_detection().0.oublier_densites(v.centre, OUBLI_DENSITES);
    let parties: Vec<TileId> = couches.tiles.keys().filter(|t| !state.0.densites.contains_key(t)).copied().collect();
    for t in parties {
        if let Some(c) = couches.tiles.remove(&t) {
            oublier(&mut commands, &mut images, &mut meshes, c);
        }
    }
    let cote = CASES_DENSITE as u32;
    for (t, niveaux) in &state.0.densites {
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

/// Repeint la population de toutes les tiles quand des comptes arrivent, ou
/// quand les tiles à densité de 50 m (qui la masquent) changent. Les pixels se
/// calculent en tâche de fond (tout l'index national : quelques dizaines de
/// millisecondes), puis sont posés ; une peinture à la fois, la suivante part
/// avec les dernières versions.
#[allow(clippy::too_many_arguments)]
pub(super) fn peindre_population(
    mut commands: Commands,
    state: Res<StateRes>,
    quad: Res<Quad>,
    mut donnees: ResMut<DonneesRes>,
    mut couches: ResMut<CouchesPopulation>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    if couches.population.is_none() {
        let (Some(depart), Some(index), Some(p)) = (&state.0.depart, &donnees.0.index, &donnees.0.publications) else {
            return;
        };
        if depart.publication != p.id_tiles() {
            // Pendant une mise à jour, le serveur peut jouer une autre publication que celle des données.
            donnees.0.erreur = Some(format!(
                "le serveur joue la publication {}, les données sont {} : redémarrez le jeu",
                depart.publication,
                p.id_tiles()
            ));
            return;
        }
        let pop = Population::new(index.clone(), depart.clone());
        info!("population : {} zombies au départ, {} zones", pop.total_depart(), pop.etendues.len());
        couches.population = Some(Arc::new(pop));
    }
    let CouchesPopulation { population: Some(pop), zones, peinte, peinture } = &mut *couches else { return };
    // Peinture finie : posée.
    if let Some((versions, tache)) = peinture.as_mut()
        && let Some(pixels) = block_on(future::poll_once(tache))
    {
        *peinte = Some(*versions);
        *peinture = None;
        for (zone, px) in pixels {
            let Some(e) = pop.etendues.get(&zone) else { continue };
            match zones.get(&zone) {
                Some(c) => {
                    if let Some(mut img) = images.get_mut(&c.image) {
                        img.data = Some(px);
                    }
                }
                None => {
                    let h = images.add(image(e.taille[0], e.taille[1], px, true));
                    let c = couche(&mut commands, &quad, &mut mats, h, rendu::ORDRE_POPULATION);
                    zones.insert(zone, c);
                }
            }
        }
    }
    let versions = (state.0.version_comptes, state.0.version_densites);
    if peinture.is_some() || *peinte == Some(versions) {
        return;
    }
    let (pop, comptes) = (Arc::clone(pop), Arc::clone(&state.0.comptes));
    let masque: BTreeSet<TileId> = state.0.densites.keys().copied().collect();
    let tache = AsyncComputeTaskPool::get().spawn(async move {
        pop.etendues.keys().map(|&zone| (zone, pop.pixels(zone, &comptes, |t| masque.contains(&t)))).collect()
    });
    *peinture = Some((versions, tache));
}

/// Tuiles de la carte voulues sur le globe : par territoire tourné vers la
/// caméra, le niveau le plus fin qui tient en `TUILES_GLOBE` tuiles.
pub(super) fn voulues_globe(v: &Vue, g: &Globe, pop: &Population, oeil: DVec3) -> Vec<carte::Cle> {
    let mut out = Vec::new();
    for e in pop.etendues.values() {
        let Some(centre) = geodesie::geo_de(e.centre()) else { continue };
        let demi = f64::from(e.taille[0]).hypot(f64::from(e.taille[1])) * 500.0;
        // Face cachée (au-delà d'un quart de tour) : rien.
        if !g.face(centre, oeil) && geodesie::distance(centre, g.g) > demi {
            continue;
        }
        let mut n = carte::niveau(v.echelle).max(N_DRAPE);
        let mut k = carte::couvrant(e.sud_ouest, e.taille, n);
        while k.len() > TUILES_GLOBE && n + 1 < beta1_common::carte::NIVEAUX {
            n += 1;
            k = carte::couvrant(e.sud_ouest, e.taille, n);
        }
        out.extend(k);
    }
    out
}

/// Tuiles de la carte sous une vue à plat. Inclinée, elle voit plus loin que le rectangle de l'écran : marge selon
/// l'inclinaison.
fn voulues_carte(v: &Vue, f: &Window) -> Vec<carte::Cle> {
    let (_, p) = v.angles(v.distance(f.height()));
    let k = 0.5 * v.echelle / p.sin().max(0.35);
    carte::visibles(v.centre, [f.width() * k, f.height() * k], carte::niveau(v.echelle))
}

/// Demande les tuiles de la carte qui manquent à l'écran (niveau selon
/// l'échelle), les plus proches du centre d'abord ; sur le globe, celles des
/// territoires visibles.
#[allow(clippy::too_many_arguments)]
pub(super) fn carte_demander(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    population: Res<CouchesPopulation>,
    donnees: Res<DonneesRes>,
    fenetres: Query<&Window>,
    cameras: Query<&GlobalTransform, With<CameraPrincipale>>,
    requetes: NonSend<Requetes<Requete>>,
    chargement: Res<ChargementRes>,
    mut carte_res: ResMut<CarteRes>,
) {
    let Some(p) = &donnees.0.publications else { return };
    if !donnees.0.carte {
        return;
    }
    precharger(&mut carte_res, &requetes, p);
    let Some(v) = &vue.0 else { return };
    if carte_res.existants.is_none() {
        return;
    }
    let Ok(f) = fenetres.single() else { return };
    let voulues = match (&globe.globe, &population.population, cameras.single()) {
        (Some(g), Some(pop), Ok(cam)) if g.actif => voulues_globe(v, g, pop, cam.translation().as_dvec3()),
        (Some(g), _, _) if g.actif => return,
        _ => voulues_carte(v, f),
    };
    let CarteRes {
        existants: Some(existants),
        paquets,
        tuiles,
        en_cours,
        absentes,
        recues,
        complets,
        depart,
        en_vol,
        plages,
        prochaine,
        ..
    } = &mut *carte_res
    else {
        return;
    };
    // Écran de chargement : tuiles voulues déjà là, ou qui n'existent pas.
    if !chargement.0.ferme {
        let pretes = voulues.iter().filter(|&&k| prete(k, tuiles, absentes, existants, paquets)).count();
        *depart = Some((pretes as u32, voulues.len() as u32));
    }
    let mut locales = 0;
    // Pause du repli (429) : rien de nouveau sur le réseau ; les tuiles
    // préchargées restent servies, et le niveau grossier reste affiché.
    let pause = crate::reseau::en_pause();
    // Tuiles à lire sur le réseau, par paquet, dans l'ordre de priorité.
    let mut a_lire: Vec<((u32, i32, i32), Morceaux)> = Vec::new();
    let mut examinees = 0;
    for k in voulues {
        if tuiles.toucher(&k) || en_cours.contains(&k) || absentes.contains(&k) {
            continue;
        }
        if examinees >= TUILES_PAR_PASSE {
            break;
        }
        examinees += 1;
        let pq = carte::paquet(k);
        match source(k, existants, paquets) {
            Source::EnRoute => {}
            Source::Inexistante => {
                absentes.insert(k);
            }
            Source::SansIndex => {
                if pause || *en_vol >= crate::reseau::permises(EN_VOL_MAX) {
                    continue;
                }
                let fin = beta1_common::tile::pack_index_len((carte::BLOC * carte::BLOC) as usize) as u64;
                requetes.get_plage(Requete::PaquetCarte(pq.0, pq.1, pq.2), &p.url_tiles(&carte::chemin(pq)), 0, fin);
                paquets.insert(pq, IndexPaquet::Demande);
                *en_vol += 1;
            }
            Source::Paquet(o, l) => match (complets.get(&pq), a_lire.iter_mut().find(|(q, _)| *q == pq)) {
                // Paquet préchargé : la tuile est déjà là, décodée par `carte_recevoir`.
                (Some(b), _) if locales < LOCALES_PAR_IMAGE => {
                    locales += 1;
                    let octets = b.get(o as usize..(o + l) as usize).map(<[u8]>::to_vec).unwrap_or_default();
                    recues.push((Requete::TuileCarte(k.0, k.1, k.2), Reponse { debut: o, octets }));
                    en_cours.insert(k);
                }
                (Some(_), _) => {}
                (None, Some((_, v))) => v.push((k, o, l)),
                (None, None) => a_lire.push((pq, vec![(k, o, l)])),
            },
        }
    }
    // Une requête par plage de tuiles voisines dans le fichier du paquet.
    'paquets: for (pq, morceaux) in a_lire {
        for plage in plages::regrouper(morceaux, plages::ECART, plages::MAX) {
            if pause || *en_vol >= crate::reseau::permises(EN_VOL_MAX) {
                break 'paquets;
            }
            let id = *prochaine;
            *prochaine = prochaine.wrapping_add(1);
            let m = plage.morceaux.iter().map(|&(_, o, l)| (o, l)).collect();
            requetes.get_morceaux(Requete::PlageCarte(id), &p.url_tiles(&carte::chemin(pq)), plage.debut, plage.fin, m);
            en_cours.extend(plage.morceaux.iter().map(|m| m.0));
            plages.insert(id, plage.morceaux);
            *en_vol += 1;
        }
    }
}

/// Dès l'index connu : les paquets de 32 km et plus, entiers (une requête chacun, sans
/// plages), pour le pays et le globe ; trois à la fois, les plus grossiers d'abord (le globe
/// et le pays entier).
fn precharger(carte_res: &mut CarteRes, requetes: &Requetes<Requete>, p: &Publications) {
    if carte_res.nationaux.is_none()
        && let Some(existants) = &carte_res.existants
    {
        let complets: Vec<_> = existants.iter().filter(|pq| pq.0 >= N_DRAPE).copied().collect();
        for &pq in &complets {
            carte_res.paquets.insert(pq, IndexPaquet::Demande);
        }
        info!("carte : {} paquets de 32 km et plus à demander", complets.len());
        carte_res.nationaux = Some((complets.len() as u32, 0));
        carte_res.a_precharger = complets;
    }
    if let Some((_, recus)) = carte_res.nationaux {
        while carte_res.lances.saturating_sub(recus) < crate::reseau::permises(COMPLETS_EN_VOL) as u32
            && let Some(pq) = carte_res.a_precharger.pop()
        {
            requetes.get_essentiel(Requete::PaquetComplet(pq.0, pq.1, pq.2), &p.url_tiles(&carte::chemin(pq)));
            carte_res.lances += 1;
        }
    }
}

/// Où se lit une tuile de la carte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// Nulle part : ni elle, ni peut-être son paquet.
    Inexistante,
    /// L'index de son paquet est à demander.
    SansIndex,
    /// L'index de son paquet est demandé.
    EnRoute,
    /// Dans son paquet : décalage et taille.
    Paquet(u64, u64),
}

/// Où se lit la tuile `k`, d'après les paquets qui existent et les index reçus.
fn source(
    k: carte::Cle,
    existants: &std::collections::BTreeSet<(u32, i32, i32)>,
    paquets: &BTreeMap<(u32, i32, i32), IndexPaquet>,
) -> Source {
    let pq = carte::paquet(k);
    if !existants.contains(&pq) {
        return Source::Inexistante;
    }
    match paquets.get(&pq) {
        None => Source::SansIndex,
        Some(IndexPaquet::Demande) => Source::EnRoute,
        Some(IndexPaquet::Absent) => Source::Inexistante,
        Some(IndexPaquet::Pret(m)) => m.get(&(k.1, k.2)).map_or(Source::Inexistante, |&(o, l)| Source::Paquet(o, l)),
    }
}

/// La tuile `k` est prête pour l'écran de chargement : déjà là, ou elle n'existe pas.
fn prete(
    k: carte::Cle,
    tuiles: &mut carte::Cache<TuileCarte>,
    absentes: &std::collections::BTreeSet<carte::Cle>,
    existants: &std::collections::BTreeSet<(u32, i32, i32)>,
    paquets: &BTreeMap<(u32, i32, i32), IndexPaquet>,
) -> bool {
    tuiles.toucher(&k) || absentes.contains(&k) || matches!(source(k, existants, paquets), Source::Inexistante)
}

/// Paquet entier voulu pour ses tuiles : celui de la tuile donnée. La carte le demande une fois.
#[derive(Message, Debug, Clone, Copy)]
pub(crate) struct PaquetVoulu(pub(crate) carte::Cle);

/// Vrai quand on sait ce que contient le paquet entier de la tuile `k` : il est là, ou il n'existe pas.
pub(crate) fn paquet_connu(carte_res: &CarteRes, k: carte::Cle) -> bool {
    let pq = carte::paquet(k);
    let absent = || matches!(carte_res.paquets.get(&pq), Some(IndexPaquet::Absent));
    let existants = carte_res.existants.as_ref();
    existants.is_some_and(|e| carte_res.complets.contains_key(&pq) || !e.contains(&pq) || absent())
}

/// Ajoute les paquets voulus à ceux à demander.
pub(super) fn demander_paquets(mut voulus: MessageReader<PaquetVoulu>, mut carte_res: ResMut<CarteRes>) {
    for &PaquetVoulu(k) in voulus.read() {
        let (pq, c) = (carte::paquet(k), &mut *carte_res);
        if let Some((demandes, _)) = &mut c.nationaux
            && pq.0 < N_DRAPE
            && c.demandes.insert(pq)
        {
            *demandes += 1;
            c.a_precharger.push(pq);
        }
    }
}

/// Tuile de la carte du niveau `n` (32 km et plus : préchargée) qui contient la tile `t`, décodée.
pub(crate) fn tuile_prechargee(carte_res: &CarteRes, n: u32, t: TileId) -> Option<beta1_common::carte::Tuile> {
    let (x, y) = beta1_common::carte::repere(t.ix, t.iy, n);
    let pq = carte::paquet((n, x, y));
    let b = carte_res.complets.get(&pq)?;
    let Some(IndexPaquet::Pret(m)) = carte_res.paquets.get(&pq) else { return None };
    let &(o, l) = m.get(&(x, y))?;
    beta1_common::carte::Tuile::decode(b.get(o as usize..(o + l) as usize)?).ok()
}

/// Index de paquets et tuiles reçus : décodés, peints, mis en cache.
#[allow(clippy::too_many_arguments)]
pub(super) fn carte_recevoir(
    mut commands: Commands,
    quad: Res<Quad>,
    mut carte_res: ResMut<CarteRes>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatPlat>>,
) {
    for (cle, rep) in std::mem::take(&mut carte_res.recues) {
        match cle {
            Requete::PaquetCarte(n, bx, by) => {
                let e = beta1_common::tile::decode_pack_index(
                    rep.plage(0, rep.debut + rep.octets.len() as u64).unwrap_or(&[]),
                );
                let etat = match e {
                    Ok(e) => {
                        IndexPaquet::Pret(e.into_iter().map(|p| ((p.ix, p.iy), (p.offset, u64::from(p.len)))).collect())
                    }
                    Err(_) => IndexPaquet::Absent,
                };
                carte_res.paquets.insert((n, bx, by), etat);
            }
            Requete::PaquetComplet(n, bx, by) => {
                // Fichier entier (requête sans plage) : index en tête, décalages absolus.
                let pq = (n, bx, by);
                let etat = match (rep.debut, beta1_common::tile::decode_pack_index(&rep.octets)) {
                    (0, Ok(e)) => {
                        let m = e.into_iter().map(|p| ((p.ix, p.iy), (p.offset, u64::from(p.len)))).collect();
                        carte_res.complets.insert(pq, rep.octets);
                        IndexPaquet::Pret(m)
                    }
                    _ => {
                        warn!("carte : paquet ({n}, {bx}, {by}) illisible");
                        IndexPaquet::Absent
                    }
                };
                carte_res.paquets.insert(pq, etat);
                if let Some((_, recus)) = &mut carte_res.nationaux {
                    *recus += 1;
                }
            }
            Requete::TuileCarte(n, x, y) => {
                let k = (n, x, y);
                carte_res.en_cours.remove(&k);
                let pq = carte::paquet(k);
                let Some(IndexPaquet::Pret(m)) = carte_res.paquets.get(&pq) else { continue };
                let Some(&(o, l)) = m.get(&(x, y)) else { continue };
                let tuile = rep.plage(o, o + l).and_then(|b| beta1_common::carte::Tuile::decode(b).ok());
                let Some(tuile) = tuile else {
                    warn!("carte : tuile ({n}, {x}, {y}) illisible");
                    carte_res.absentes.insert(k);
                    continue;
                };
                let cote = beta1_common::carte::N as u32;
                let h = images.add(image(cote, cote, carte::pixels(&tuile, n), false));
                let base = couche(&mut commands, &quad, &mut mats, h, rendu::ordre_carte(n));
                let communes = Arc::new(crate::controle::CommunesTuile::de(&tuile));
                let tuile = TuileCarte { base, communes, controle: None, fondu: None };
                for t in carte_res.tuiles.garder(k, tuile, TUILES_MAX) {
                    let couches = [Some(t.base), t.controle.map(|c| c.0), t.fondu];
                    for c in couches.into_iter().flatten() {
                        oublier(&mut commands, &mut images, &mut meshes, c);
                    }
                }
            }
            _ => {}
        }
    }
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

/// Pose une couche : à plat dans le territoire de la caméra, ou drapée sur le
/// globe en `subdiv × subdiv` cases (maillage fait la première fois ; 0 : pas
/// sur le globe) ; cachée sinon.
#[allow(clippy::too_many_arguments)]
pub(super) fn poser_couche(
    c: &mut Couche,
    rect: (u8, f64, f64, f64, f64),
    subdiv: u32,
    v: &Vue,
    g: Option<&Globe>,
    quad: &Quad,
    meshes: &mut Assets<Mesh>,
    q: &mut Query<(&mut Transform, &mut Visibility, &mut Mesh3d)>,
) {
    let Ok((mut tr, mut vis, mut mesh3d)) = q.get_mut(c.entite) else { return };
    let (zone, x0, y0, l, h) = rect;
    let voulue = match g {
        Some(g) if g.actif => {
            if subdiv == 0 {
                Visibility::Hidden
            } else {
                if c.drape.is_none()
                    && let Some(b) = maillage::draper(zone, x0, y0, l, h, subdiv)
                {
                    let ce = b.centre;
                    c.drape = Some((meshes.add(mesh(b)), ce));
                }
                match &c.drape {
                    Some((m, ce)) => {
                        let (t, r, k) = g.pose(*ce);
                        *tr = Transform { translation: t, rotation: r, scale: Vec3::splat(k) };
                        if mesh3d.0 != *m {
                            mesh3d.0 = m.clone();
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
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    quad: Res<Quad>,
    fenetres: Query<&Window>,
    mut couches: ResMut<Couches>,
    mut population: ResMut<CouchesPopulation>,
    mut carte_res: ResMut<CarteRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<MatPlat>>,
    mut q: Query<(&mut Transform, &mut Visibility, &mut Mesh3d)>,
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
    let paraitre = if actif { 1.0 } else { crate::vue::lisse(crate::relief::VISIBLE, PLEINES, dist) };
    let cacher = |q: &mut Query<(&mut Transform, &mut Visibility, &mut Mesh3d)>, e: Entity| {
        if !montrer
            && let Ok((_, mut vis, _)) = q.get_mut(e)
            && *vis != Visibility::Hidden
        {
            *vis = Visibility::Hidden;
        }
    };
    // Globe : derrière tout, à partir de quelques dizaines de kilomètres.
    for &(e, ce) in &globe.morceaux {
        let Ok((mut tr, mut vis, _)) = q.get_mut(e) else { continue };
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
    for (t, c) in &mut couches.tiles {
        let rect = (t.zone(), f64::from(t.zone_ix()) * 1000.0, f64::from(t.iy) * 1000.0, 1000.0, 1000.0);
        poser_couche(c, rect, 0, v, g, &quad, &mut meshes, &mut q);
        cacher(&mut q, c.entite);
        opacite(&mut mats, c, paraitre);
    }
    // Carte de fond : les niveaux fins sur le territoire, à partir de 32 km sur le globe.
    for (&k, t) in carte_res.tuiles.iter_mut() {
        let (zone, x0, y0, l) = carte::emprise(k);
        let subdiv = if k.0 >= N_DRAPE { 16 } else { 0 };
        // Vue contrôle : au-dessus de sa tuile, quand l'interrupteur est allumé.
        if let Some((c, _)) = &mut t.controle {
            poser_couche(c, (zone, x0, y0, l, l), subdiv, v, g, &quad, &mut meshes, &mut q);
            opacite(&mut mats, c, paraitre);
            if calques.par_commune().is_none()
                && let Ok((_, mut vis, _)) = q.get_mut(c.entite)
                && *vis != Visibility::Hidden
            {
                *vis = Visibility::Hidden;
            }
        }
        let c = &mut t.base;
        poser_couche(c, (zone, x0, y0, l, l), subdiv, v, g, &quad, &mut meshes, &mut q);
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
    let CouchesPopulation { population: Some(pop), zones, .. } = &mut *population else { return };
    for (zone, c) in zones.iter_mut() {
        let Some(e) = pop.etendues.get(zone) else { continue };
        let rect = (
            *zone,
            f64::from(e.sud_ouest.zone_ix()) * 1000.0,
            f64::from(e.sud_ouest.iy) * 1000.0,
            f64::from(e.taille[0]) * 1000.0,
            f64::from(e.taille[1]) * 1000.0,
        );
        poser_couche(c, rect, 48, v, g, &quad, &mut meshes, &mut q);
        cacher(&mut q, c.entite);
        opacite(&mut mats, c, paraitre);
    }
}

/// Donne à une couche cette opacité (0 à 1), si elle ne l'a pas.
pub(super) fn opacite(mats: &mut Assets<MatPlat>, c: &Couche, x: f32) {
    if mats.get(&c.materiau).is_some_and(|m| m.reglage.x != x)
        && let Some(mut m) = mats.get_mut(&c.materiau)
    {
        m.reglage.x = x;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_tuile_se_lit_dans_son_paquet() {
        let k: carte::Cle = (5, 3, 4);
        let pq = carte::paquet(k);
        let existants = std::collections::BTreeSet::from([pq]);
        let ou = |index: Option<IndexPaquet>| source(k, &existants, &index.map(|i| (pq, i)).into_iter().collect());
        assert_eq!(ou(None), Source::SansIndex);
        assert_eq!(ou(Some(IndexPaquet::Demande)), Source::EnRoute);
        assert_eq!(ou(Some(IndexPaquet::Absent)), Source::Inexistante);
        assert_eq!(ou(Some(IndexPaquet::Pret([((9, 9), (0, 1))].into()))), Source::Inexistante, "une autre");
        assert_eq!(ou(Some(IndexPaquet::Pret([((3, 4), (70, 12))].into()))), Source::Paquet(70, 12));
        assert_eq!(source(k, &Default::default(), &BTreeMap::new()), Source::Inexistante, "pas de paquet");
    }
}
