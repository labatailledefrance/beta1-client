//! Passe pixel art plein écran (E-01), portée de P-24, adoucie : pixel de 1 (réglable),
//! palette de 57 couleurs écrites à la main appliquée à 30 % (le reste garde
//! ses nuances : à 60 %, l'herbe et les dégradés se tachaient), contours
//! d'après la profondeur assombris de 17 % et effacés par la brume, sans tramage. Shader `pixel.wesl`, adapté de
//! pixelart-gaussiansplat (Mert Cobanov, MIT).
//!
//! Elle porte aussi le voile du brouillard de guerre ([`crate::brouillard`], A-01) : elle a déjà la
//! couleur en OKLab et la profondeur, donc la tile de chaque pixel. L'option « Passe pixel art »
//! coupe la palette et les contours, pas ce voile ; sans aucun des trois, l'image passe telle quelle.
//!
//! Posée sur la caméra principale avec un `DepthPrepass`, sans MSAA ; elle
//! s'exécute après le tonemapping. `LBDF_PIXEL=0` la coupe (image brute).

use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::core_pipeline::{Core3dSystems, schedule::Core3d};
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin, UniformComponentPlugin};
use bevy::render::render_resource::ShaderType;

use crate::brouillard::Brouillard;
use crate::houle::Houle;
use crate::options::Graphismes;
use crate::plein_ecran::{self, PasseUnique};

/// Couleurs d'une palette au plus : un bit chacune dans une case de la grille.
const COULEURS: usize = 64;
/// Poids de chaque axe (L, a, b) dans l'écart de deux couleurs, comme `ecart` du shader.
const POIDS: Vec3 = Vec3::new(1.0, 1.7, 1.7);
/// Grille de l'espace OKLab, mis à l'échelle de [`POIDS`] : son premier coin, le dernier, et ses cases par axe. Toutes les
/// couleurs d'un écran y tiennent ; une autre, on la compare à toute la palette.
const COINS: [Vec3; 2] = [Vec3::new(-0.01, -0.42, -0.54), Vec3::new(1.01, 0.48, 0.35)];
const CASES: UVec3 = UVec3::new(16, 12, 12);
/// Vecteurs qui en portent les candidates : deux cases chacun.
const VECTEURS: usize = (CASES.x * CASES.y * CASES.z) as usize / 2;
/// Marge autour d'une case, et sur un écart au carré : plus que les arrondis du shader.
const MARGE: f32 = 1e-4;

/// Réglages de la passe, en uniformes.
#[derive(Component, Clone, Copy, ExtractComponent, ShaderType)]
#[extract_app(RenderApp)]
pub struct Pixel {
    /// Taille du pixel d'art, palette (0/1), contours (0..1), tramage (0..1).
    pub r: Vec4,
    /// Plan proche de la caméra (profondeur → distance), nombre de couleurs, force de la palette, niveau de la mer (m).
    pub s: Vec4,
    /// Palette en OKLab, et le tri de ses couleurs ([`trier`]) : l'un ne change pas sans l'autre ([`Pixel::peindre`]).
    lab: [Vec4; COULEURS],
    candidates: [UVec4; VECTEURS],
    /// Matrice clip → monde (repère du rendu).
    pub monde_de_clip: Mat4,
    /// Brouillard de guerre : coin sud-ouest de ses tiles (m, repère du rendu), force (0..1). Puis de combien la houle
    /// monte et descend (m) : dans cette tranche, une vague devant une autre n'a pas de contour.
    pub voile: Vec4,
    /// Tiles sous le brouillard, un bit chacune, d'ouest en est puis du sud au nord.
    pub grisees: [UVec4; 8],
    /// Brume de la caméra : début et fin (m), qui efface les contours ; puis demi-largeur et demi-hauteur de ce
    /// que la caméra voit à 1 m.
    pub brume: Vec4,
    /// Résolution du monde (%), le reste nul ([`crate::allegement`]).
    pub echelle: Vec4,
}

impl PasseUnique for Pixel {
    const NOM: &'static str = "pixel";
    const SHADER: &'static str = "embedded://beta1_client/shaders/pixel.wesl";
    const PROFONDEUR: bool = true;
    const ENTREES: &'static [&'static str] = &["fragment", "nue"];

    /// Sans palette ni contours, `nue` : un processeur qui fait office de carte graphique calcule toutes les branches d'un
    /// shader, prises ou non.
    fn entree(&self) -> usize {
        usize::from(self.r.y < 0.5 && self.r.z <= 0.0)
    }
}

/// Palette écrite à la main (sRGB) : pierre, ardoise, sable, herbe, mer,
/// treillis, sang, feu (P-24).
const PALETTE: &[u32] = &[
    0x14141a, 0x22232b, 0x32343c, 0x464a52, 0x5c6168, 0x757a7f, 0x929594, 0xb3b3ac, 0xd3d0c4, 0xefece0, // gris
    0x2a2420, 0x3d342c, 0x52463a, 0x6a5b4a, 0x85735c, 0xa08c70, 0xbaa585, 0xd2bf9c, 0xe6d8b8, // pierre, sable
    0x1d2616, 0x2c3a1e, 0x3e4f27, 0x536432, 0x6b7a3d, 0x87914b, 0xa5a75f, 0xc2bd7c, // herbe
    0x3a3f2a, 0x525a3a, 0x6d7550, // treillis
    0x16262e, 0x1f3a44, 0x2d525c, 0x446d75, 0x638a8e, 0x8aa8a8, 0xb4c7c4, // mer
    0x5a7574, 0x6f8480, 0x7e948f, 0x9aada6, 0xa9b3a8, 0x27304a, 0x3b4a6b, 0x566a8c, // bleu
    0x7b8a6a, 0x98a484, // peau
    0x3a1210, 0x5e1a14, 0x86261a, 0xb03a22, // sang
    0x6b3a22, 0x8d5430, // rouille
    0xd9622b, 0xf2953c, 0xffc765, 0xfff0b0, // feu
];

/// Part de la palette dans l'image (le reste garde ses nuances).
const FORCE: f32 = 0.3;

#[allow(clippy::excessive_precision)]
fn oklab(h: u32) -> Vec4 {
    let l = |s: u32| (((h >> s) & 255) as f32 / 255.0).powf(2.2);
    let (r, g, b) = (l(16), l(8), l(0));
    let a = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    Vec4::new(
        0.2104542553 * a + 0.793617785 * m - 0.0040720468 * s,
        1.9779984951 * a - 2.428592205 * m + 0.4505937099 * s,
        0.0259040371 * a + 0.7827717662 * m - 0.808675766 * s,
        0.0,
    )
}

/// Pour chaque case de la grille, un bit par couleur de la palette `lab` qui peut être la plus proche d'un point de la case :
/// la passe n'essaie que celles-là, environ cinq au lieu de cinquante-sept.
///
/// Une couleur est écartée si une autre, la même pour toute la case, est plus proche de chacun de ses points. C'est exact,
/// sans rien échantillonner : la différence des deux écarts au carré est affine, son minimum sur la case est à un coin.
fn trier(lab: &[Vec4]) -> [UVec4; VECTEURS] {
    let couleurs: Vec<Vec3> = lab.iter().map(|c| c.truncate() * POIDS).collect();
    let cote = (COINS[1] - COINS[0]) / CASES.as_vec3();
    let case = |k: u32| {
        let (i, j, l) = (k % CASES.x, k / CASES.x % CASES.y, k / (CASES.x * CASES.y));
        let bas = COINS[0] + UVec3::new(i, j, l).as_vec3() * cote - MARGE;
        let haut = bas + cote + 2.0 * MARGE;
        // De combien `q` est plus proche que `p`, au moins, en tout point de la case.
        let avance = |p: Vec3, q: Vec3| {
            let pente = 2.0 * (q - p);
            p.length_squared() - q.length_squared() + (pente * bas).min(pente * haut).element_sum()
        };
        let gagne = |p: Vec3| couleurs.iter().all(|q| avance(p, *q) <= MARGE);
        couleurs.iter().enumerate().filter(|(_, p)| gagne(**p)).fold(0u64, |bits, (n, _)| bits | 1 << n)
    };
    // Deux cases par vecteur : les 32 premières couleurs, puis les autres.
    std::array::from_fn(|k| {
        let [a, b] = [2 * k as u32, 2 * k as u32 + 1].map(case);
        UVec4::new(a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32)
    })
}

impl Pixel {
    /// Prend cette palette (sRGB), et trie ses couleurs.
    fn peindre(&mut self, palette: &[u32]) {
        assert!(palette.len() <= COULEURS, "{} couleurs", palette.len());
        for (lab, c) in self.lab.iter_mut().zip(palette) {
            *lab = oklab(*c);
        }
        self.s.y = palette.len() as f32;
        self.candidates = trier(&self.lab[..palette.len()]);
    }

    /// Réglages retenus (E-01) : palette, pixel de 1, contours à moitié, sans tramage.
    pub fn retenu(proche: f32) -> Pixel {
        let mut p = Pixel {
            r: Vec4::X,
            s: Vec4::new(proche, 0.0, FORCE, 0.0),
            lab: [Vec4::ZERO; COULEURS],
            candidates: [UVec4::ZERO; VECTEURS],
            monde_de_clip: Mat4::IDENTITY,
            voile: Vec4::ZERO,
            grisees: [UVec4::ZERO; 8],
            brume: Vec4::ZERO,
            echelle: Vec4::X * 100.0,
        };
        p.peindre(PALETTE);
        p.embrumer(None, &Mat4::IDENTITY);
        p.choisir(true, 1);
        p
    }

    /// Avec ou sans la palette, les contours et des pixels de `taille` (options « Passe pixel art » et « Taille du
    /// pixel »).
    fn choisir(&mut self, art: bool, taille: u8) {
        (self.r.x, self.r.y, self.r.z) = if art { (f32::from(taille.max(1)), 1.0, 0.5) } else { (1.0, 0.0, 0.0) };
    }

    /// La brume de la caméra, de projection `clip_de_vue` : les contours s'effacent avec ce qu'elle cache.
    fn embrumer(&mut self, brume: Option<&DistanceFog>, clip_de_vue: &Mat4) {
        let (debut, fin) = crate::lumieres::brume(brume);
        self.brume = Vec4::new(debut, fin, clip_de_vue.x_axis.x.recip(), clip_de_vue.y_axis.y.recip());
    }
}

/// La passe est-elle voulue (`LBDF_PIXEL=0` la coupe) ?
pub fn active() -> bool {
    std::env::var("LBDF_PIXEL").map_or(true, |v| v != "0")
}

/// À chaque image, une fois la caméra placée : l'option du joueur, le brouillard de guerre, la brume, le
/// plan proche (la profondeur s'y rapporte) et la matrice qui rend sa place à chaque pixel.
fn suivre(
    g: Res<Graphismes>,
    (brouillard, houle): (Res<Brouillard>, Res<Houle>),
    mut cameras: Query<(&mut Pixel, &Projection, &Transform, Option<&DistanceFog>)>,
) {
    for (mut p, projection, camera, brume) in &mut cameras {
        p.choisir(g.pixel, g.taille_pixel);
        p.echelle.x = f32::from(g.echelle_du_monde());
        (p.voile, p.grisees) = (brouillard.voile, brouillard.grisees);
        [p.s.w, p.voile.w] = houle.tranche();
        let clip_de_vue = projection.get_clip_from_view();
        p.monde_de_clip = camera.to_matrix() * clip_de_vue.inverse();
        p.embrumer(brume, &clip_de_vue);
        if let Projection::Perspective(pp) = projection {
            p.s.x = pp.near;
        }
    }
}

pub struct PixelPlugin;

impl Plugin for PixelPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/pixel.wesl");
        app.add_plugins((ExtractComponentPlugin::<Pixel>::default(), UniformComponentPlugin::<Pixel>::default()))
            .add_systems(PostUpdate, suivre);
        plein_ecran::brancher::<Pixel>(app);
        let Some(r) = app.get_sub_app_mut(RenderApp) else { return };
        r.add_systems(
            Core3d,
            plein_ecran::passe::<Pixel>
                .in_set(Core3dSystems::PostProcess)
                .after(tonemapping)
                .after(crate::volumes::passe),
        );
    }
}

/// Pose sur la caméra principale le tonemapping de P-24 et la passe pixel art (si active).
pub fn poser(camera: &mut EntityCommands) {
    // Prépasse de profondeur : la passe pixel art la lit (contours), réglage du menu compris.
    camera.insert((bevy::core_pipeline::tonemapping::Tonemapping::AcesFitted, Msaa::Off, DepthPrepass));
    if active() {
        camera.insert(Pixel::retenu(0.5));
    }
}

#[cfg(test)]
mod tests {
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    use super::*;

    /// Un shader refusé ne se verrait qu'à l'écran : la passe disparaît, sans erreur du jeu.
    #[test]
    fn le_shader_est_valide_et_lit_les_memes_uniformes() {
        let (_, corps) = include_str!("shaders/pixel.wesl").split_once("::FullscreenVertexOutput;\n").unwrap();
        // Ce qu'il importe de Bevy.
        let source = format!(
            "struct FullscreenVertexOutput {{ @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }}\n{corps}"
        );
        let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let mut v = Validator::new(ValidationFlags::all(), Capabilities::empty());
        if let Err(e) = v.validate(&module) {
            panic!("{}", e.emit_to_string(&source));
        }
        let reglages = module.types.iter().find(|(_, t)| t.name.as_deref() == Some("Reglages")).unwrap().1;
        let naga::TypeInner::Struct { span, .. } = reglages.inner else { panic!("{reglages:?}") };
        assert_eq!(u64::from(span), Pixel::min_size().get());
    }

    /// `ecart` du shader.
    fn ecart(p: &Pixel, c: Vec3, i: usize) -> f32 {
        let e = (c - p.lab[i].truncate()) * POIDS;
        e.dot(e)
    }

    /// La couleur la plus proche parmi toutes : la première de la palette, à égalité (`proches` du shader).
    fn de_toutes(p: &Pixel, c: Vec3) -> usize {
        (1..p.s.y as usize).fold(0, |b, i| if ecart(p, c, i) < ecart(p, c, b) { i } else { b })
    }

    /// Place de la couleur `c` (OKLab) dans la grille, en cases.
    fn place(c: Vec3) -> Vec3 {
        (c * POIDS - COINS[0]) / (COINS[1] - COINS[0]) * CASES.as_vec3()
    }

    /// Parmi les candidates de sa case (`proche` du shader) ; `None` hors de la grille. Puis leur nombre.
    fn des_candidates(p: &Pixel, c: Vec3) -> Option<(usize, u32)> {
        let q = place(c);
        if q.min_element() < 0.0 || q.cmpge(CASES.as_vec3()).any() {
            return None;
        }
        let q = q.as_uvec3();
        let k = (q.z * CASES.y + q.y) * CASES.x + q.x;
        let v = p.candidates[k as usize / 2];
        let [a, b] = if k.is_multiple_of(2) { [v.x, v.y] } else { [v.z, v.w] };
        let bits = u64::from(a) | u64::from(b) << 32;
        let mut essayees = (0..COULEURS).filter(|i| bits >> i & 1 == 1);
        let premiere = essayees.next().unwrap_or_else(|| panic!("case {q} vide"));
        let proche = essayees.fold(premiere, |b, i| if ecart(p, c, i) < ecart(p, c, b) { i } else { b });
        Some((proche, bits.count_ones()))
    }

    /// La même couleur que la recherche complète, sur toute la grille, aux bords et aux coins de ses cases, à un arrondi près
    /// de part et d'autre, et sur un échantillon serré des couleurs de l'écran.
    #[test]
    fn les_candidates_donnent_la_couleur_de_la_recherche_complete() {
        let mut p = Pixel::retenu(0.5);
        let mut graine = 1u32;
        let mut tirer = || {
            graine = graine.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (graine >> 8) as f32 / (1 << 24) as f32
        };
        let point = |q: Vec3| (COINS[0] + q / CASES.as_vec3() * (COINS[1] - COINS[0])) / POIDS;
        let verifier = |p: &Pixel, c: Vec3| {
            let essayee = des_candidates(p, c);
            assert!(essayee.is_none_or(|(i, _)| i == de_toutes(p, c)), "{c} : {essayee:?}, {}", de_toutes(p, c));
            essayee.map(|(_, n)| n)
        };
        // Les couleurs de l'écran, une sur quatre par canal : toutes dans la grille.
        let (mut essais, mut n) = (0, 0);
        for k in 0..64u32.pow(3) {
            let h = [k % 64, k / 64 % 64, k / 4096].map(|x| x * 255 / 63);
            let c = oklab(h[0] << 16 | h[1] << 8 | h[2]).truncate();
            essais += verifier(&p, c).unwrap_or_else(|| panic!("{h:?} hors de la grille"));
            n += 1;
        }
        assert!(essais < 6 * n, "{} candidates par couleur", essais as f32 / n as f32);
        // Partout dans la grille, puis à ses bords : un axe, deux ou trois sur la limite de deux cases.
        for _ in 0..200_000 {
            verifier(&p, point(Vec3::new(tirer(), tirer(), tirer()) * CASES.as_vec3()));
        }
        for k in 0..100_000 {
            let q = Vec3::new(tirer(), tirer(), tirer()) * CASES.as_vec3();
            let bord = |axe: u32, x: f32| if (k % 7 + 1) >> axe & 1 == 1 { x.round() } else { x };
            let c = point(Vec3::new(bord(0, q.x), bord(1, q.y), bord(2, q.z)));
            for c in [c, c.map(f32::next_up), c.map(f32::next_down)] {
                verifier(&p, c);
            }
        }
        // Une couleur à égale distance de deux autres garde le même départage.
        for k in 0..PALETTE.len() * PALETTE.len() {
            let (a, b) = (p.lab[k % PALETTE.len()], p.lab[k / PALETTE.len()]);
            verifier(&p, ((a + b) / 2.0).truncate());
        }
        // Une autre palette : ses candidates la suivent.
        p.peindre(&[0x000000, 0xffffff, 0xff0000, 0xff0000, 0x00ff00]);
        for _ in 0..20_000 {
            verifier(&p, point(Vec3::new(tirer(), tirer(), tirer()) * CASES.as_vec3()));
        }
    }

    /// Les nombres de la grille, écrits aussi dans le shader.
    #[test]
    fn le_shader_lit_la_meme_grille() {
        let source = include_str!("shaders/pixel.wesl");
        let v = |v: Vec3| format!("vec3<f32>({:?}, {:?}, {:?})", v.x, v.y, v.z);
        for x in [
            format!("const POIDS = {};", v(POIDS)),
            format!("const COIN = {};", v(COINS[0])),
            format!("const BOUT = {};", v(COINS[1])),
            format!("const CASES = {};", v(CASES.as_vec3())),
            format!("candidates: array<vec4<u32>, {VECTEURS}>,"),
        ] {
            assert!(source.contains(&x), "{x}");
        }
    }

    #[test]
    fn l_option_ne_coupe_que_la_palette_et_les_contours() {
        let mut p = Pixel::retenu(0.5);
        assert_eq!((p.r.y, p.r.z, p.entree()), (1.0, 0.5, 0));
        p.voile.z = 1.0;
        p.choisir(true, 3);
        assert_eq!(p.r, Vec4::new(3.0, 1.0, 0.5, 0.0));
        // Coupée, elle rend l'image telle quelle : ses gros pixels aussi s'en vont.
        p.choisir(false, 3);
        assert_eq!((p.r, p.voile.z, p.entree()), (Vec4::X, 1.0, 1));
    }

    /// Ce que laisse voir la brume, comme `visible` du shader : le contour s'efface avec ce qu'il entoure.
    #[test]
    fn la_brume_efface_les_contours() {
        let visible = |p: &Pixel, d: f32| ((p.brume.y - d) / (p.brume.y - p.brume.x)).clamp(0.0, 1.0);
        let vue = bevy::math::proj::perspective_infinite_reverse(std::f32::consts::FRAC_PI_2, 2.0, 0.5);
        let mut p = Pixel::retenu(0.5);
        assert_eq!(visible(&p, 2500.0), 1.0, "sans brume, ils restent");
        let falloff = FogFalloff::Linear { start: 100.0, end: 300.0 };
        p.embrumer(Some(&DistanceFog { falloff, ..default() }), &vue);
        assert_eq!([50.0, 200.0, 400.0].map(|d| visible(&p, d)), [1.0, 0.5, 0.0]);
        // Champ de 90° en hauteur, image deux fois plus large que haute.
        assert!((p.brume.z - 2.0).abs() < 1e-5 && (p.brume.w - 1.0).abs() < 1e-5, "{:?}", p.brume);
    }
}
