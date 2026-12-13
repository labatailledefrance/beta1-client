//! Lieux d'intérêt sur la carte et le globe : `lieux.bin` de la
//! publication, un symbole par lieu (disque face à la caméra), le nom des lieux
//! uniques (FOB, CTM, poches de survivants), un bouton par catégorie en bas à
//! droite, gardé dans les préférences du joueur. Couleurs pour daltoniens : une paire
//! (couleur, forme) par catégorie ; contraste élevé : symboles cernés de noir. Logique
//! pure dans [`crate::lieux`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::geodesie;
use beta1_common::lieux::Lieux;

use crate::app::{CameraPrincipale, ChargementRes, DonneesRes, GlobeRes, VueRes};
use crate::calques::SectionLieux;
use crate::chargement::Etape;
use crate::donnees;
use crate::lieux::{Boutons, ECHELLE_NOMS, Forme, ICONES, NOMS, nommee};
use crate::reseau::Requetes;
use crate::terrain::Terrain;

/// Nom du fichier de préférence.
const CLE: &str = "lieux.boutons";
/// Rayon d'un symbole (pixels).
const PIXELS: f32 = 5.0;

#[derive(Clone, Copy)]
struct Req;

/// Lieux et boutons.
#[derive(Resource, Default)]
pub(crate) struct CarteLieux {
    lieux: Option<Lieux>,
    demande: bool,
    boutons: Boutons,
    panneau: bool,
    /// Étiquettes : entité du texte, rang du lieu.
    etiquettes: Vec<(Entity, usize)>,
}

impl CarteLieux {
    /// Nom d'un dépôt dans les listes ([`crate::lieux::nom_depot`]).
    pub(crate) fn nom_depot(&self, d: &beta1_common::protocol::DepotVue) -> String {
        crate::lieux::nom_depot(d, self.lieux.as_ref())
    }
}

#[derive(Component)]
struct BoutonCategorie(u8);

/// Texte à la couleur d'une catégorie (nom d'un lieu, bouton) : suit les couleurs pour daltoniens.
#[derive(Component)]
struct EtiquetteLieu(u8);

/// Lieux d'intérêt.
pub struct CarteLieuxPlugin;

impl Plugin for CarteLieuxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CarteLieux>()
            .insert_non_send(Requetes::<Req>::new())
            .add_systems(Startup, lire_boutons)
            .add_systems(
                Update,
                (charger, panneau, recolorer, cliquer.run_if(crate::app::jeu_ouvert), dessiner)
                    .chain()
                    .after(crate::app::placer_camera),
            );
    }
}

/// Préférence gardée : fichier `cle` du dossier des préférences ([`crate::dossiers::configuration`]).
fn fichier_pref(cle: &str) -> Option<std::path::PathBuf> {
    Some(crate::dossiers::configuration()?.join(cle))
}

/// Préférence `cle`, si elle est gardée.
pub(crate) fn lire_pref(cle: &str) -> Option<String> {
    std::fs::read_to_string(fichier_pref(cle)?).ok()
}

/// Garde la préférence `cle`.
pub(crate) fn ecrire_pref(cle: &str, v: &str) {
    if let Some(f) = fichier_pref(cle) {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, v);
    }
}

fn lire_boutons(mut c: ResMut<CarteLieux>) {
    if let Some(s) = lire_pref(CLE) {
        c.boutons = Boutons::lire(&s);
    }
}

/// Demande `lieux.bin`, puis le lit (empreinte du MANIFESTE).
fn charger(
    requetes: NonSend<Requetes<Req>>,
    mut donnees: ResMut<DonneesRes>,
    mut c: ResMut<CarteLieux>,
    mut chargement: ResMut<ChargementRes>,
) {
    // Écran de chargement : rien à attendre si la publication n'a pas de lieux.
    if donnees.0.departements.is_some() {
        match donnees.0.empreinte_lieux {
            Some(_) => chargement.0.noter(Etape::Lieux, u32::from(c.lieux.is_some()), 1),
            None => chargement.0.noter(Etape::Lieux, 0, 0),
        }
    }
    if !c.demande
        && let (Some(p), Some(_)) = (&donnees.0.publications, &donnees.0.empreinte_lieux)
    {
        requetes.get_essentiel(Req, &p.url_tiles("lieux.bin"));
        c.demande = true;
    }
    for (_, r) in requetes.drain() {
        let e = donnees.0.empreinte_lieux.clone().unwrap_or_default();
        match r.map_err(|e| e.to_string()).and_then(|rep| {
            donnees::verifier("lieux.bin", &rep.octets, &e)?;
            Lieux::decode(&rep.octets).map_err(|_| "lieux.bin illisible".to_owned())
        }) {
            Ok(l) => {
                info!("lieux : {}", l.lieux().len());
                c.lieux = Some(l);
            }
            Err(e) => donnees.0.erreur = Some(e),
        }
    }
}

fn couleur(cat: u8) -> Color {
    let [r, g, b] = crate::lieux::couleur(cat, crate::accessibilite::daltonisme());
    Color::srgb_u8(r, g, b)
}

/// Couleurs pour daltoniens prises ou quittées : noms et boutons repeints.
fn recolorer(
    acces: Res<crate::accessibilite::Accessibilite>,
    mut textes: Query<(&EtiquetteLieu, &mut TextColor)>,
    mut avant: Local<Option<bool>>,
) {
    let daltonisme = acces.daltonisme != crate::accessibilite::Daltonisme::Aucun;
    if *avant == Some(daltonisme) {
        return;
    }
    *avant = Some(daltonisme);
    for (e, mut c) in &mut textes {
        let voulu = couleur(e.0);
        if c.0 != voulu {
            c.0 = voulu;
        }
    }
}

/// Symbole d'un lieu : sa forme au centre d'un cercle `r`, face à la caméra (`q`), en `p`.
fn symbole(gizmos: &mut Gizmos, p: Vec3, q: Quat, r: f32, forme: Forme, c: Color) {
    gizmos.circle(Isometry3d::new(p, q), r, c).resolution(10);
    let r = r * 0.45;
    match crate::lieux::sommets(forme) {
        None => {
            gizmos.circle(Isometry3d::new(p, q), r, c).resolution(8);
        }
        Some(s) => {
            let point = |x: [f32; 2]| p + q * Vec3::new(x[0] * r, x[1] * r, 0.0);
            if matches!(forme, Forme::Plus | Forme::Sautoir) {
                gizmos.line(point(s[0]), point(s[1]), c);
                gizmos.line(point(s[3]), point(s[4]), c);
            } else {
                gizmos.linestrip(s.into_iter().map(point), c);
            }
        }
    }
}

/// Boutons des catégories présentes, en bas à droite, sous ceux des couches (`calques`) ;
/// étiquettes des lieux nommés.
fn panneau(mut commands: Commands, mut c: ResMut<CarteLieux>, section: Query<Entity, With<SectionLieux>>) {
    let (Some(l), Ok(section)) = (&c.lieux, section.single()) else { return };
    if c.panneau {
        return;
    }
    let mut presentes: Vec<u8> = l.lieux().iter().map(|l| l.categorie).collect();
    presentes.sort_unstable();
    presentes.dedup();
    let etiquettes: Vec<(usize, String, u8)> = l
        .lieux()
        .iter()
        .enumerate()
        .filter(|(_, l)| nommee(l.categorie) && !l.nom.is_empty())
        .map(|(k, l)| (k, l.nom.clone(), l.categorie))
        .collect();
    commands.entity(section).with_children(|p| {
        for cat in presentes {
            p.spawn((
                RelativeCursorPosition::default(),
                crate::interface::Bloque,
                BoutonCategorie(cat),
                BackgroundColor(crate::interface::charte::PANNEAU),
                BorderColor::all(crate::interface::charte::TRAIT),
                Node {
                    padding: UiRect::axes(px(8), px(1)),
                    border: UiRect::all(px(1)),
                    column_gap: px(6),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .with_children(|b| {
                b.spawn(crate::icones::noeud("lieux", ICONES[usize::from(cat).min(ICONES.len() - 1)], 16.0));
                b.spawn((Text::new(NOMS[usize::from(cat)]), TextColor(couleur(cat)), EtiquetteLieu(cat)));
            });
        }
    });
    for (k, nom, cat) in etiquettes {
        let e = commands
            .spawn((
                Text::new(nom),
                TextColor(couleur(cat)),
                Node { position_type: PositionType::Absolute, ..default() },
                Visibility::Hidden,
                // Fond uni en contraste élevé (transparent sinon).
                BackgroundColor(Color::NONE),
                crate::interface::acces::EtiquetteCarte,
                EtiquetteLieu(cat),
            ))
            .id();
        c.etiquettes.push((e, k));
    }
    c.panneau = true;
}

/// Clic sur un bouton : la catégorie est affichée ou masquée, et gardée.
fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    mut c: ResMut<CarteLieux>,
    mut boutons: Query<(&BoutonCategorie, &RelativeCursorPosition, &mut BackgroundColor)>,
) {
    let clic = souris.just_pressed(MouseButton::Left);
    let mut change = false;
    for (b, curseur, mut fond) in &mut boutons {
        let k = usize::from(b.0);
        if clic && curseur.cursor_over() {
            c.boutons.0[k] = !c.boutons.0[k];
            change = true;
        }
        let f = crate::calques::bouton(c.boutons.0[k]);
        if fond.0 != f {
            fond.0 = f;
        }
    }
    if change {
        ecrire_pref(CLE, &c.boutons.ecrire());
    }
}

/// Symboles et étiquettes : à plat dans le territoire de la caméra, ou sur le globe (face visible).
#[allow(clippy::too_many_arguments)]
fn dessiner(
    c: Res<CarteLieux>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<CameraPrincipale>>,
    mut textes: Query<(&mut Node, &mut Visibility), With<Text>>,
    mut gizmos: Gizmos,
) {
    let (Some(l), Some(v), Ok((cam, gt))) = (&c.lieux, &vue.0, cameras.single()) else { return };
    let h = fenetres.single().map_or(720.0, |f| f.height());
    let oeil = gt.translation();
    let pixel = 2.0 * (crate::vue::FOV / 2.0).tan() / h.max(1.0);
    let actif = globe.globe.as_ref().filter(|g| g.actif);
    // À plat, seulement les lieux proches de l'écran : de près, les catégories
    // denses comptent des milliers de lieux sur le territoire.
    let largeur = fenetres.single().map_or(1280.0, |f| f.width().max(f.height()));
    let portee = largeur * v.echelle * 2.0;
    let ou = |k: usize| -> Option<Vec3> {
        let lieu = &l.lieux()[k];
        if !c.boutons.affiche(lieu.categorie, v.echelle) {
            return None;
        }
        match actif {
            Some(g) => {
                let geo = geodesie::geo_de(lieu.pos)?;
                g.face(geo, oeil.as_dvec3()).then(|| g.scene(geodesie::ecef(geo)).as_vec3())
            }
            None if lieu.pos.tile.zone() == v.zone() && lieu.pos.distance(v.centre) <= portee => {
                let m = v.monde(lieu.pos);
                Some(Vec3::new(m[0], m[1], terrain.altitude(lieu.pos).unwrap_or(0.0)))
            }
            None => None,
        }
    };
    let (daltonisme, contraste) = (crate::accessibilite::daltonisme(), crate::accessibilite::contraste());
    for (k, lieu) in l.lieux().iter().enumerate() {
        let Some(p) = ou(k) else { continue };
        let d = (oeil - p).length();
        let r = PIXELS * pixel * d;
        let q = Quat::from_rotation_arc(Vec3::Z, (oeil - p).normalize_or(Vec3::Z));
        // Contraste élevé : cerné de noir, lisible sur tous les fonds.
        if contraste {
            gizmos.circle(Isometry3d::new(p, q), r * 1.2, Color::BLACK).resolution(10);
            gizmos.circle(Isometry3d::new(p, q), r * 0.8, Color::BLACK).resolution(10);
        }
        symbole(&mut gizmos, p, q, r, crate::lieux::forme(lieu.categorie, daltonisme), couleur(lieu.categorie));
    }
    for &(e, k) in &c.etiquettes {
        let Ok((mut n, mut vis)) = textes.get_mut(e) else { continue };
        // Pas de nom sur le globe entier : ils s'y recouvrent tous.
        let ecran = ou(k).filter(|_| v.echelle <= ECHELLE_NOMS).and_then(|p| cam.world_to_viewport(gt, p).ok());
        match ecran {
            Some(s) => {
                let k = crate::accessibilite::echelle_ui();
                n.left = px(s.x / k + 8.0);
                n.top = px(s.y / k - 9.0);
                if *vis != Visibility::Inherited {
                    *vis = Visibility::Inherited;
                }
            }
            None => {
                if *vis != Visibility::Hidden {
                    *vis = Visibility::Hidden;
                }
            }
        }
    }
}
