// Matières (`crate::matieres`) : couleur, relief, rugosité et creux des murs, des toits, du sol et des chaussées, dans un
// seul jeu de textures que partagent leurs shaders. Chaque matière vient d'une seule carte de hauteurs : l'ombre d'un joint,
// son relief et sa rugosité tombent au même endroit. Avec `UNIES`, aucune ne se lit : la teinte du jeu, seule.

import bevy_pbr::render::pbr_types::PbrInput;
import beta1_client::shaders::effets::{effets, polir, relief};

@group(constants::MATERIAL_BIND_GROUP) @binding(112) var couleurs: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(113) var repete: sampler;
// x et y de la normale, +y vers le haut de l'image.
@group(constants::MATERIAL_BIND_GROUP) @binding(114) var reliefs: texture_2d_array<f32>;
// Rugosité, puis part du ciel que voit le point.
@group(constants::MATERIAL_BIND_GROUP) @binding(115) var surfaces: texture_2d_array<f32>;

// Couches du sol (`matieres::sols`).
const HERBE: u32 = 30u;
const TERRE: u32 = 31u;
const BALLAST: u32 = 36u;
const ENROBE: u32 = 37u;
const ENROBE_USE: u32 = 38u;
const DALLE: u32 = 39u;
const GRAVIER: u32 = 19u;
const BETON: u32 = 8u;

// Taille réelle (m) d'une répétition, par couche (`matieres::ECHELLES`).
var<private> ECHELLES: array<f32, 40> = array<f32, 40>(
    2.4, 2.4, 2.4, 2.4, 1.4, 3.6, 3.6, 2.4, 2.7, 1.6,
    1.8, 1.8, 2.5, 2.6, 3.5, 3.0, 1.14, 1.8, 2.0, 2.0,
    2.5, 2.0, 2.6, 0.5, 1.0, 2.0, 1.0, 1.5, 3.0, 1.0,
    2.5, 2.5, 2.5, 4.0, 4.0, 5.0, 2.5, 2.5, 4.0, 2.5,
);

// Un point d'une matière.
struct Texel {
    // Relative à la moyenne de la matière : la teinte vient du jeu.
    couleur: vec3<f32>,
    relief: vec2<f32>,
    rugosite: f32,
    creux: f32,
}

// Dérivées données : ces lectures se font dans des branches.
fn dessin(couche: u32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
@if(UNIES)
    return vec3(1.0);
    return textureSampleGrad(couleurs, repete, uv, couche, dx, dy).rgb / 0.4;
}

fn lire(couche: u32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> Texel {
    return habiller(dessin(couche, uv, dx, dy), couche, uv, dx, dy);
}

// La couleur `c`, avec le relief, la rugosité et les creux de la couche.
fn habiller(c: vec3<f32>, couche: u32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> Texel {
@if(UNIES)
    return Texel(c, vec2(0.0), 1.0, 1.0);
    let r = textureSampleGrad(reliefs, repete, uv, couche, dx, dy).rg * 2.0 - 1.0;
    let s = textureSampleGrad(surfaces, repete, uv, couche, dx, dy).rg;
    return Texel(c, r, s.r, s.g);
}

// La couche au point `p` (m) d'un sol vu d'en haut, le haut de l'image au nord.
fn lire_au_sol(couche: u32, p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> Texel {
    let k = vec2(1.0, -1.0) / ECHELLES[couche];
    return lire(couche, p * k, dx * k, dy * k);
}

fn meler(a: Texel, b: Texel, t: f32) -> Texel {
    return Texel(
        mix(a.couleur, b.couleur, t),
        mix(a.relief, b.relief, t),
        mix(a.rugosite, b.rugosite, t),
        mix(a.creux, b.creux, t),
    );
}

// Normale `n` creusée par le relief `r`, dans le repère que donnent les dérivées de la position et de l'uv : pas de
// tangente à ranger par sommet.
fn creuser(n: vec3<f32>, r: vec2<f32>, dpx: vec3<f32>, dpy: vec3<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
@if(UNIES)
    return n;
    let px = cross(n, dpx);
    let py = cross(dpy, n);
    let sens = sign(dot(dpx, py));
    let t = (py * dx.x + px * dy.x) * sens;
    let b = (py * dx.y + px * dy.y) * sens;
    let k = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
    let q = r * relief();
    // v descend quand on monte : +y de la texture est à l'opposé de b.
    return normalize((t * q.x - b * q.y) * k + n * sqrt(saturate(1.0 - dot(q, q))));
}

// Ce que la lumière fait de cette rugosité et de ces creux ; un creux garde aussi un peu d'ombre au soleil.
fn poser(pbr: ptr<function, PbrInput>, rugosite: f32, creux: f32) {
@if(UNIES)
    return;
    let c = mix(1.0, creux, relief());
    (*pbr).diffuse_occlusion *= c;
    (*pbr).specular_occlusion *= c;
    (*pbr).material.base_color = vec4((*pbr).material.base_color.rgb * mix(1.0, c, 0.5), (*pbr).material.base_color.a);
    polir(pbr, rugosite, 1.0);
}
