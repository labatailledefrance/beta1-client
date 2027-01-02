//! Relief lointain (B-01, E-01) : au-delà des tiles maillées, les montagnes et les côtes jusqu'à [`PORTEE`], que la brume
//! efface selon la visibilité.
//!
//! Rien de plus à télécharger ou presque : la pyramide de la carte de fond porte déjà une altitude tous les 320 m au
//! niveau 4 et tous les 640 m au niveau 5, et la nature du sol. Près du relief des tiles, le niveau 4 ; plus loin, le
//! niveau 5. Le plus fin remplace le plus grossier dès qu'il est là, comme une image qui se précise en chargeant.
//!
//! Un maillage par tuile, refait quand ce qu'il doit laisser aux autres change : les tiles autour de l'œil, et les tuiles
//! plus fines posées sur lui.

use std::collections::{HashMap, HashSet};

use beta1_common::carte::{self as c, H, N, Tuile};
use beta1_common::geo::{TILE_SIZE, TileId};
use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::carte::tuiles::{CarteRes, PaquetVoulu, paquet_connu, tuile_prechargee};
use crate::carte::{Cle, centre};
use crate::relief::{VISIBLE, niveaux};
use crate::sol::{CLASSES, classe};

/// Jusqu'où on voit le relief par temps clair (m).
pub const PORTEE: f32 = 128_000.0;
/// Niveaux de la pyramide, du plus fin au plus grossier, et jusqu'où chacun va (m).
const NIVEAUX: [(u32, f32); 2] = [(4, 40_000.0), (5, PORTEE)];
/// Au-delà, une altitude sur deux suffit (m).
const MOITIE: f32 = 64_000.0;
/// Le relief des tiles s'arrête au centre de la dernière : sa demi-diagonale, et une case de recouvrement (m).
const RECOUVREMENT: f32 = 1_200.0;
/// L'œil avance de cela avant qu'on retaille ce qui l'entoure (m).
const PAS_OEIL: f32 = 400.0;
/// Jupe sous les bords d'une tuile (m) : elle cache l'écart avec sa voisine d'un autre niveau.
const JUPE: f32 = 250.0;
/// Tuiles décodées, et maillées, par image au plus.
const DECODEES: usize = 1;
const MAILLEES: usize = 4;

/// Ce qu'une tuile laisse aux autres.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Coupe {
    /// Une altitude sur combien.
    saut: usize,
    /// Quarts couverts par une tuile plus fine (bit 0 : sud-ouest, 1 : sud-est, 2 : nord-ouest, 3 : nord-est).
    quarts: u8,
    /// Disque que couvre le relief des tiles : son milieu depuis celui de la tuile, son rayon (m).
    disque: Option<(IVec2, i32)>,
}

/// Une tuile du relief lointain.
struct Morceau {
    tuile: Tuile,
    materiau: Handle<StandardMaterial>,
    image: Handle<Image>,
    coupe: Option<Coupe>,
    pose: Option<(Entity, Handle<Mesh>)>,
}

#[derive(Resource, Default)]
struct Lointain {
    morceaux: HashMap<Cle, Morceau>,
    /// Tuiles sans terre, ou illisibles.
    vides: HashSet<Cle>,
}

/// Fin du rendu au sol (m) : au-delà du relief lointain ou, sans lui, de celui des tiles.
pub fn fin() -> f32 {
    if crate::options::lointain() { PORTEE + 14_000.0 } else { crate::relief::horizon() }
}

/// Côté d'une tuile du niveau `n` (m).
fn cote(n: u32) -> f32 {
    (1u32 << n) as f32 * TILE_SIZE
}

/// Couleur (sRGB) d'une classe de la carte : celle du sol des tiles.
fn couleur(cl: u8) -> [u8; 3] {
    let sol = match cl {
        c::MER => classe::MER,
        c::ESTRAN => classe::SABLE,
        c::BOIS => classe::FORET,
        c::EAU => classe::EAU,
        c::BATI => classe::PAVES,
        c::HORS => classe::ETRANGER,
        _ => classe::PRAIRIE,
    };
    CLASSES[usize::from(sol)].teinte
}

/// La couleur du sol de `t`, et ses réductions : sans elles, le lointain scintillerait.
fn image(t: &Tuile) -> Image {
    let mut px: Vec<[u8; 4]> = t.classe.iter().map(|&k| couleur(k)).map(|[r, v, b]| [r, v, b, 255]).collect();
    let (mut n, mut niveaux) = (N, 1);
    let mut donnees: Vec<u8> = px.as_flattened().to_vec();
    while n > 1 {
        let moitie = n / 2;
        px = (0..moitie * moitie)
            .map(|k| {
                let (i, j) = (k % moitie * 2, k / moitie * 2);
                let quatre = [j * n + i, j * n + i + 1, (j + 1) * n + i, (j + 1) * n + i + 1];
                std::array::from_fn(|q| (quatre.iter().map(|&p| u32::from(px[p][q])).sum::<u32>() / 4) as u8)
            })
            .collect();
        donnees.extend_from_slice(px.as_flattened());
        (n, niveaux) = (moitie, niveaux + 1);
    }
    let taille = Extent3d { width: N as u32, height: N as u32, depth_or_array_layers: 1 };
    let mut image =
        Image::new_uninit(taille, TextureDimension::D2, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD);
    image.texture_descriptor.mip_level_count = niveaux;
    image.data = Some(donnees);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 4,
        ..default()
    });
    image
}

/// Altitude (m) du nœud (i, j), depuis le sud-ouest.
fn altitude(t: &Tuile, i: usize, j: usize) -> f32 {
    f32::from(t.alt[j * H + i]) / 10.0
}

/// Classe du sol au nœud (i, j).
fn nature(t: &Tuile, i: usize, j: usize) -> u8 {
    let px = |k: usize| (k * N / (H - 1)).min(N - 1);
    t.classe[(N - 1 - px(j)) * N + px(i)]
}

/// Sommets et triangles d'une tuile du niveau `n`, sans ce qu'elle laisse aux autres (`coupe`), ni la mer, ni l'étranger.
#[derive(Default)]
struct Surface {
    positions: Vec<[f32; 3]>,
    normales: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Surface {
    fn sommet(&mut self, t: &Tuile, n: u32, (i, j): (usize, usize), sous: f32) -> u32 {
        let (l, pas) = (cote(n), cote(n) / (H - 1) as f32);
        let (x, y) = (i as f32 * pas, j as f32 * pas);
        self.positions.push([x - l / 2.0, y - l / 2.0, altitude(t, i, j) - sous]);
        let pente = |a: (usize, usize), b: (usize, usize)| {
            (altitude(t, b.0, b.1) - altitude(t, a.0, a.1)) / ((b.0 - a.0 + b.1 - a.1) as f32 * pas)
        };
        let (gauche, droite) = (i.saturating_sub(1), (i + 1).min(H - 1));
        let (bas, haut) = (j.saturating_sub(1), (j + 1).min(H - 1));
        let normale = Vec3::new(-pente((gauche, j), (droite, j)), -pente((i, bas), (i, haut)), 1.0).normalize();
        self.normales.push(normale.into());
        self.uv.push([x / l, 1.0 - y / l]);
        self.positions.len() as u32 - 1
    }

    fn mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normales)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// La surface de la tuile `t` du niveau `n`, taillée selon `coupe`.
fn mailler(t: &Tuile, n: u32, coupe: Coupe) -> Surface {
    let (pas, dernier) = (cote(n) / (H - 1) as f32, H - 1);
    let mut s = Surface::default();
    let mut rangs = vec![None; H * H];
    // Une découpe ne tombe juste que sur les cases les plus fines.
    let saut = if coupe.disque.is_some() || coupe.quarts != 0 { 1 } else { coupe.saut.max(1) };
    for (i, j) in (0..dernier).step_by(saut).flat_map(|j| (0..dernier).step_by(saut).map(move |i| (i, j))) {
        let quart = usize::from(i >= dernier / 2) + 2 * usize::from(j >= dernier / 2);
        if coupe.quarts & (1 << quart) != 0 {
            continue;
        }
        let milieu = (Vec2::new(i as f32, j as f32) + saut as f32 / 2.0 - dernier as f32 / 2.0) * pas;
        if coupe.disque.is_some_and(|(o, r)| milieu.distance(o.as_vec2()) < r as f32) {
            continue;
        }
        let coins = [(i, j), (i + saut, j), (i + saut, j + saut), (i, j + saut)];
        let ailleurs =
            |&(i, j): &(usize, usize)| matches!(nature(t, i, j), c::MER | c::HORS) && altitude(t, i, j) <= 0.0;
        if coins.iter().all(ailleurs) {
            continue;
        }
        let [a, b, d, e] = coins.map(|(i, j)| *rangs[j * H + i].get_or_insert_with(|| s.sommet(t, n, (i, j), 0.0)));
        s.indices.extend_from_slice(&[a, b, d, a, d, e]);
        let bords = [(j == 0, 0, 1), (i + saut == dernier, 1, 2), (j + saut == dernier, 2, 3), (i == 0, 3, 0)];
        for (_, de, a) in bords.into_iter().filter(|b| b.0) {
            let haut = [de, a].map(|k| rangs[coins[k].1 * H + coins[k].0].unwrap_or_default());
            let bas = [de, a].map(|k| s.sommet(t, n, coins[k], JUPE));
            s.indices.extend_from_slice(&[haut[0], bas[0], bas[1], haut[0], bas[1], haut[1]]);
        }
    }
    s
}

/// Distance (m) du point `p` au carré de côté `l` centré en `m`.
fn ecart(p: Vec2, m: Vec2, l: f32) -> f32 {
    ((p - m).abs() - l / 2.0).max(Vec2::ZERO).length()
}

/// Tuiles du niveau `n` à moins de `portee` du point visé, dans son territoire, de la plus proche à la plus lointaine.
fn voulues(v: &crate::vue::Vue, n: u32, portee: f32) -> Vec<(f32, Cle)> {
    let ici = v.centre.tile;
    let (x, y) = c::repere(ici.ix, ici.iy, n);
    let autour = (portee / cote(n)).ceil() as i32 + 1;
    let p = Vec2::from(v.monde(v.centre));
    let mut l: Vec<(f32, Cle)> = (-autour..=autour)
        .flat_map(|dy| (-autour..=autour).map(move |dx| (n, x + dx, y + dy)))
        .filter(|&(n, x, _)| TileId { ix: x << n, iy: ici.iy }.zone() == ici.zone())
        .map(|k| (ecart(p, Vec2::from(v.monde(centre(k))), cote(n)), k))
        .filter(|(d, _)| *d < portee)
        .collect();
    l.sort_by(|a, b| a.0.total_cmp(&b.0));
    l
}

/// Ce qu'il faut pour poser le relief lointain.
#[derive(SystemParam)]
struct Atelier<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    images: ResMut<'w, Assets<Image>>,
    mats: ResMut<'w, Assets<StandardMaterial>>,
    paquets: MessageWriter<'w, PaquetVoulu>,
    poses: Query<'w, 's, (&'static mut Transform, &'static mut Visibility), Without<CameraPrincipale>>,
}

impl Atelier<'_, '_> {
    /// Retire le maillage posé.
    fn retirer(&mut self, m: &mut Morceau) {
        if let Some((e, mesh)) = m.pose.take() {
            self.commands.entity(e).despawn();
            self.meshes.remove(&mesh);
        }
    }

    /// La tuile, avec son image et son matériau, à mailler.
    fn preparer(&mut self, tuile: Tuile) -> Morceau {
        let image = self.images.add(image(&tuile));
        let materiau = self.mats.add(StandardMaterial {
            base_color_texture: Some(image.clone()),
            perceptual_roughness: 1.0,
            reflectance: 0.0,
            ..default()
        });
        Morceau { tuile, materiau, image, coupe: None, pose: None }
    }

    /// Refait le maillage de la tuile, de niveau `n`, posée en `milieu`.
    fn tailler(&mut self, m: &mut Morceau, n: u32, coupe: Coupe, milieu: Vec2) {
        self.retirer(m);
        m.coupe = Some(coupe);
        let s = mailler(&m.tuile, n, coupe);
        if s.indices.is_empty() {
            return;
        }
        let mesh = self.meshes.add(s.mesh());
        let objet = (Mesh3d(mesh.clone()), MeshMaterial3d(m.materiau.clone()), NotShadowCaster, NotShadowReceiver);
        let e = self.commands.spawn((objet, Transform::from_translation(milieu.extend(0.0)))).id();
        m.pose = Some((e, mesh));
    }
}

impl Lointain {
    fn cacher(&self, a: &mut Atelier) {
        for (e, _) in self.morceaux.values().filter_map(|m| m.pose.as_ref()) {
            if let Ok((_, mut vis)) = a.poses.get_mut(*e) {
                vis.set_if_neq(Visibility::Hidden);
            }
        }
    }

    /// Oublie les tuiles qui ne sont plus `voulues`.
    fn oublier(&mut self, a: &mut Atelier, voulues: &[(f32, Cle)]) {
        let gardes: HashSet<Cle> = voulues.iter().map(|x| x.1).collect();
        self.morceaux.retain(|k, m| {
            let garde = gardes.contains(k);
            if !garde {
                a.retirer(m);
                a.images.remove(&m.image);
                a.mats.remove(&m.materiau);
            }
            garde
        });
    }

    /// Décode les premières des tuiles `voulues` qui manquent et dont le paquet est là.
    fn decoder(&mut self, a: &mut Atelier, carte_res: &CarteRes, voulues: &[(f32, Cle)]) {
        let mut reste = DECODEES;
        for &(_, k) in voulues {
            if reste == 0 {
                return;
            }
            if self.morceaux.contains_key(&k) || self.vides.contains(&k) {
                continue;
            }
            if !paquet_connu(carte_res, k) {
                a.paquets.write(PaquetVoulu(k));
                continue;
            }
            reste -= 1;
            let terre = |t: &Tuile| t.classe.iter().any(|k| !matches!(*k, c::HORS | c::MER));
            let coin = TileId { ix: k.1 << k.0, iy: k.2 << k.0 };
            match tuile_prechargee(carte_res, k.0, coin).filter(terre) {
                Some(t) => {
                    self.morceaux.insert(k, a.preparer(t));
                }
                None => {
                    self.vides.insert(k);
                }
            }
        }
    }

    /// Quarts de la tuile `k` couverts par une plus fine.
    fn quarts(&self, (n, x, y): Cle) -> u8 {
        let fine = |q: &i32| self.morceaux.contains_key(&(n - 1, 2 * x + q % 2, 2 * y + q / 2));
        if n == NIVEAUX[0].0 { 0 } else { (0..4).filter(fine).fold(0, |s, q| s | 1 << q) }
    }
}

/// Oublie ce qui est trop loin, décode et maille ce qui manque, et garde le tout sous la caméra.
fn poser(
    (vue, globe): (Res<VueRes>, Res<GlobeRes>),
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    carte_res: Res<CarteRes>,
    mut lointain: ResMut<Lointain>,
    mut atelier: Atelier,
) {
    let (Some(v), Ok(f), Ok(camera)) = (&vue.0, fenetres.single(), cameras.single()) else { return };
    if !crate::options::lointain() || globe.actif() || v.distance(f.height()) > VISIBLE {
        return lointain.cacher(&mut atelier);
    }
    let voulues: Vec<(f32, Cle)> = NIVEAUX.iter().flat_map(|&(n, portee)| voulues(v, n, portee)).collect();
    lointain.oublier(&mut atelier, &voulues);
    lointain.decoder(&mut atelier, &carte_res, &voulues);
    // Le disque que couvre le relief des tiles, vu de l'œil.
    let oeil = camera.translation;
    let rayon = (niveaux()[3].powi(2) - oeil.z.powi(2)).max(0.0).sqrt() - RECOUVREMENT;
    // Des pas tenus au sol, pas à l'origine du rendu, qui se recale.
    let [ox, oy] = v.origine_modulo(PAS_OEIL as i64);
    let decalage = Vec2::new(ox, oy);
    let place = ((oeil.truncate() + decalage) / PAS_OEIL).round() * PAS_OEIL - decalage;
    let mut reste = MAILLEES;
    for (d, k) in voulues {
        let quarts = lointain.quarts(k);
        let Some(m) = lointain.morceaux.get_mut(&k) else { continue };
        let milieu = Vec2::from(v.monde(centre(k)));
        let touche = rayon > 0.0 && ecart(place, milieu, cote(k.0)) < rayon;
        let disque = touche.then(|| ((place - milieu).round().as_ivec2(), (rayon / 100.0) as i32 * 100));
        let coupe = Coupe { saut: if d > MOITIE { 2 } else { 1 }, quarts, disque };
        if m.coupe != Some(coupe) && reste > 0 {
            reste -= 1;
            atelier.tailler(m, k.0, coupe, milieu);
        } else if let Some((e, _)) = &m.pose
            && let Ok((mut t, mut vis)) = atelier.poses.get_mut(*e)
        {
            t.set_if_neq(Transform::from_translation(milieu.extend(0.0)));
            vis.set_if_neq(Visibility::Inherited);
        }
    }
}

pub(crate) struct LointainPlugin;

impl Plugin for LointainPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Lointain>().add_systems(Update, poser.in_set(crate::etapes::EtapeImage::Scene));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une pente de 1 000 m d'ouest en est, en bois ; de la mer dans le quart nord-ouest.
    fn cote_montagneuse() -> Tuile {
        let mut t = Tuile::vide();
        for (k, a) in t.alt.iter_mut().enumerate() {
            let (i, j) = (k % H, k / H);
            *a = if i < H / 2 && j > H / 2 { 0 } else { (i * 200) as i16 };
        }
        for (k, cl) in t.classe.iter_mut().enumerate() {
            *cl = if k % N < N / 2 && k / N < N / 2 { c::MER } else { c::BOIS };
        }
        t
    }

    /// Aire vue de dessus (m²) : les jupes n'en ont pas.
    fn aire(s: &Surface) -> f32 {
        let aire = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|k| Vec3::from(s.positions[k as usize]).truncate());
            (b - a).perp_dot(c - a) / 2.0
        };
        let aires: Vec<f32> = s.indices.as_chunks::<3>().0.iter().map(aire).collect();
        assert!(aires.iter().all(|a| *a > -1.0), "tournés vers le ciel");
        aires.iter().sum()
    }

    #[test]
    fn la_mer_reste_a_la_mer() {
        let (t, toute) = (cote_montagneuse(), cote(5).powi(2));
        for saut in [1, 2] {
            let part = aire(&mailler(&t, 5, Coupe { saut, ..default() })) / toute;
            assert!((0.74..0.80).contains(&part), "{saut} : {part}");
        }
        assert!(mailler(&Tuile::vide(), 5, Coupe::default()).indices.is_empty());
        let s = mailler(&t, 5, Coupe::default());
        // La falaise au bord de la mer monte de 500 m en deux cases : 0,88 à son coin.
        assert!(s.normales.iter().all(|n| n[2] > 0.85) && s.normales.iter().any(|n| n[0] < -0.02));
        assert_eq!(s.positions.iter().map(|p| p[2]).fold(0.0, f32::max), 1000.0);
    }

    #[test]
    fn elle_cede_la_place_au_plus_fin() {
        let (t, quart) = (cote_montagneuse(), cote(5).powi(2) / 4.0);
        let sans = |coupe: Coupe| aire(&mailler(&t, 5, Coupe { saut: 1, ..coupe }));
        let entiere = sans(Coupe::default());
        assert!((entiere - sans(Coupe { quarts: 0b0010, ..default() }) - quart).abs() < 10.0);
        // Le disque des tiles, au milieu du quart sud-est.
        let disque = Some((IVec2::new(8000, -8000), 6000));
        let ote = entiere - sans(Coupe { disque, ..default() });
        assert!((ote / (std::f32::consts::PI * 6000.0f32.powi(2)) - 1.0).abs() < 0.05, "{ote}");
    }

    #[test]
    fn toutes_les_tuiles_autour_et_elles_seules() {
        let brest = beta1_common::geo::Pos { tile: TileId { ix: 147, iy: 6836 }, local: [0.0; 2] };
        let v = crate::vue::Vue::new(brest);
        let l = voulues(&v, 5, PORTEE);
        assert_eq!(l[0].0, 0.0, "d'abord celle où l'on est");
        assert!((50..110).contains(&l.len()), "{}", l.len());
        assert!(l.windows(2).all(|w| w[0].0 <= w[1].0) && l.iter().all(|x| x.0 < PORTEE));
    }

    #[test]
    fn l_image_a_toutes_ses_reductions() {
        let i = image(&cote_montagneuse());
        let attendu: usize = [250usize, 125, 62, 31, 15, 7, 3, 1].iter().map(|n| n * n * 4).sum();
        assert_eq!((i.texture_descriptor.mip_level_count, i.data.map(|d| d.len())), (8, Some(attendu)));
    }
}
