// Bâtiments vus de près (B-02, E-01) : extension du matériau standard ; chaque sommet dit sa
// matière et sa teinte, un seul matériau sert à tous les styles (`rendu::DetailExt`).
//
// Couleur du sommet : teinte linéaire, et en alpha la hauteur (m) au-dessus du rez-de-chaussée.
// uv : répétitions de la texture, v vers le bas ; uv_b : couche (`batiments::matiere::Mat`) plus
// 64 fois la part de salissure sur 15 (pour une vitre : sa pièce s'allume la nuit), et distance (m) sous l'égout.
// La texture ne porte que le dessin (texel ≈ 0,4 × texel / moyenne). Le temps s'y ajoute, au
// mètre près et sans texture : nuances larges, pied des murs verdi, coulures sous l'égout,
// mousses des toits.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    deferred::functions::deferred_output,
};
@else
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var couleurs: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var echantillon: sampler;
// Normales des matières opaques : x et y, +y vers le haut de la texture.
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var reliefs: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var ajours: texture_2d_array<f32>;

// Couches (`batiments::matiere::Mat`).
const ZINC: u32 = 22u;
const VITRAIL: u32 = 29u;
const VITRE: u32 = 30u;
const AJOUREES: u32 = 32u;
const LIERRE: u32 = 37u;
const TOUFFE: u32 = 39u;

// Lumière d'une pièce, la nuit (G-04) ; force pleine de l'étiquette du maillage (`rendu::FORCE_MAX`) : comme
// `facade.wesl`.
const LAMPE: vec3<f32> = vec3(0.95, 0.60, 0.26);
const FORCE_MAX: f32 = 15.0;

// Rugosité, métal, force du relief, part de mousses, par couche opaque.
var<private> SURFACES: array<vec4<f32>, 31> = array<vec4<f32>, 31>(
    vec4(0.90, 0.0, 1.2, 0.0),   // granite
    vec4(0.90, 0.0, 1.0, 0.0),   // pierre de taille
    vec4(0.90, 0.0, 1.3, 0.0),   // meulière
    vec4(0.90, 0.0, 1.2, 0.0),   // moellon
    vec4(0.90, 0.0, 1.0, 0.0),   // brique
    vec4(0.90, 0.0, 0.8, 0.0),   // enduit
    vec4(0.90, 0.0, 0.8, 0.0),   // enduit usé
    vec4(0.90, 0.0, 0.8, 0.0),   // béton
    vec4(0.90, 0.0, 0.8, 0.0),   // béton lisse
    vec4(0.90, 0.0, 0.8, 0.0),   // bardage
    vec4(0.90, 0.0, 0.8, 0.0),   // planches
    vec4(0.90, 0.0, 0.8, 0.0),   // planches peintes
    vec4(0.85, 0.0, 1.3, 0.35),  // tuile canal
    vec4(0.85, 0.0, 1.2, 0.5),   // tuile plate
    vec4(0.80, 0.0, 1.2, 0.5),   // tuile mécanique
    vec4(0.55, 0.0, 1.1, 0.35),  // ardoise
    vec4(0.45, 0.3, 0.8, 0.0),   // tôle
    vec4(0.80, 0.0, 0.8, 0.15),  // tôle rouillée
    vec4(0.50, 0.25, 0.8, 0.0),  // bac acier
    vec4(0.90, 0.0, 0.8, 0.35),  // gravier
    vec4(0.90, 0.0, 0.8, 0.0),   // pavés
    vec4(0.90, 0.0, 0.8, 0.0),   // parpaing
    vec4(0.42, 0.3, 0.8, 0.0),   // zinc
    vec4(0.90, 0.0, 0.8, 0.0),   // persienne
    vec4(0.50, 0.3, 0.8, 0.0),   // rideau de fer
    vec4(0.50, 0.0, 0.8, 0.0),   // panneau
    vec4(0.55, 0.0, 0.8, 0.0),   // uni
    vec4(0.60, 0.0, 0.8, 0.0),   // bronze patiné
    vec4(0.08, 0.0, 0.8, 0.0),   // verre sale
    vec4(0.25, 0.0, 0.8, 0.0),   // vitrail
    vec4(0.08, 0.0, 0.0, 0.0),   // vitre
);

// Tirage dans [0, 1[ d'un nœud de la grille du bruit (PCG 3D).
fn noeud(p: vec3<i32>) -> f32 {
    var v = bitcast<vec3<u32>>(p) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3(16u);
    v.x += v.y * v.z;
    return f32(v.x >> 16u) / 65536.0;
}

// Bruit de valeur, lissé entre les nœuds.
fn grain(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let bas = mix(
        mix(noeud(i), noeud(i + vec3(1, 0, 0)), u.x),
        mix(noeud(i + vec3(0, 1, 0)), noeud(i + vec3(1, 1, 0)), u.x),
        u.y,
    );
    let haut = mix(
        mix(noeud(i + vec3(0, 0, 1)), noeud(i + vec3(1, 0, 1)), u.x),
        mix(noeud(i + vec3(0, 1, 1)), noeud(i + vec3(1, 1, 1)), u.x),
        u.y,
    );
    return mix(bas, haut, u.z);
}

// Bruit de `n` octaves, dans [0, 1], centré sur 0,5.
fn bruit(p: vec3<f32>, n: i32) -> f32 {
    var somme = 0.0;
    var force = 1.0;
    var total = 0.0;
    var q = p;
    for (var k = 0; k < n; k++) {
        somme += force * grain(q);
        total += force;
        force *= 0.5;
        q = q * 2.03 + vec3(17.3, 9.1, 4.7);
    }
    return somme / total;
}

// Couleurs passées au soleil : les teintes vives s'éteignent, les pâles ne bougent pas.
fn passer(c: vec3<f32>) -> vec3<f32> {
    return mix(vec3(max(c.r, max(c.g, c.b))), c, 0.86);
}

// Le temps passé sur une matière : `p` en mètres dans la tile, `h` au-dessus du rez-de-chaussée,
// `egout` sous le bord du toit, `sale` part de salissure.
fn patine(c: vec3<f32>, couche: u32, mousses: f32, p: vec3<f32>, h: f32, egout: f32, sale: f32) -> vec3<f32> {
    let large = bruit(p * 0.35, 3);
    var out = c * (0.75 + 0.5 * large);
    // Pied humide, verdi ; coulures sous l'égout.
    let pied = saturate(pow(saturate(1.0 - h / 1.3), 1.6) * (1.4 * large - 0.15));
    var coulures = 0.0;
    if egout < 3.2 {
        let fin = bruit(p * vec3(1.7, 1.7, 0.1), 3);
        coulures = saturate(1.5 * saturate(1.0 - egout / 3.2) * saturate((fin - 0.47) * 3.2));
    }
    out = mix(out, out * vec3(0.34, 0.35, 0.27), saturate((0.75 * pied + 0.55 * coulures) * sale));
    if couche == ZINC {
        // Patine grise, moins bleue.
        out *= vec3(1.0, 0.94, 0.86);
    }
    if mousses > 0.0 {
        if couche >= 12u && couche <= 14u {
            // Terre cuite passée : moins de rouge, plus de brun.
            out *= vec3(0.90, 0.86, 0.62);
        }
        let plaques = saturate((bruit(p * 0.9, 4) - 0.5) * 3.4);
        out = mix(out, vec3(0.085, 0.088, 0.050), plaques * mousses);
        let valeur = max(out.r, max(out.g, out.b));
        out = 0.92 * mix(vec3(valeur), out, 0.84);
    }
    return out;
}

// Normale `n` creusée par le relief `r` (x, y de la texture), dans le repère que donnent les
// dérivées de la position et de l'uv : pas de tangente à ranger par sommet.
fn creuser(n: vec3<f32>, r: vec2<f32>, force: f32, dpx: vec3<f32>, dpy: vec3<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    let px = cross(n, dpx);
    let py = cross(dpy, n);
    let sens = sign(dot(dpx, py));
    let t = (py * dx.x + px * dy.x) * sens;
    let b = (py * dx.y + px * dy.y) * sens;
    let k = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
    let z = mix(1.0, sqrt(saturate(1.0 - dot(r, r))), saturate(force));
    // v descend quand on monte : +y de la texture est à l'opposé de b.
    return normalize((t * r.x - b * r.y) * k * force + n * z);
}

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var in = vertex_output;
    let hauteur = in.color.a;
    in.color.a = 1.0;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    // Dérivées hors de toute branche.
    let dx = dpdx(in.uv);
    let dy = dpdy(in.uv);
    let dpx = dpdx(in.world_position.xyz);
    let dpy = dpdy(in.world_position.xyz);
    // Constants sur le triangle, mais interpolés : arrondis.
    let code = u32(round(in.uv_b.x));
    let couche = code & 63u;
    let sale = f32(code >> 6u) / 15.0;
    var c = pbr_input.material.base_color.rgb;
    var alpha = 1.0;
    var reflet = 0.25;
    if couche >= AJOUREES {
        let texel = textureSampleGrad(ajours, echantillon, in.uv, couche - AJOUREES, dx, dy);
        c *= texel.rgb / 0.4;
        alpha = texel.a;
        pbr_input.material.perceptual_roughness = 0.8;
        reflet = select(0.25, 0.1, couche >= LIERRE && couche <= TOUFFE);
    } else {
        let s = SURFACES[min(couche, VITRE)];
        if couche < VITRE {
            c *= textureSampleGrad(couleurs, echantillon, in.uv, couche, dx, dy).rgb / 0.4;
            let r = textureSampleGrad(reliefs, echantillon, in.uv, couche, dx, dy).rg * 2.0 - 1.0;
            pbr_input.N = creuser(pbr_input.N, r, s.z, dpx, dpy, dx, dy);
        }
        if couche < VITRAIL {
            // Repère de la tile : le même quand l'origine du rendu est recalée.
            let p = in.world_position.xyz - mesh_functions::get_world_from_local(in.instance_index)[3].xyz;
            c = patine(c, couche, s.w, p, hauteur, in.uv_b.y, sale);
        } else {
            reflet = 0.6;
        }
        if couche == VITRE {
            // Alpha nul : la lumière ne dépend pas de l'exposition.
            let force = f32(mesh_functions::get_tag(in.instance_index)) / FORCE_MAX;
            pbr_input.material.emissive = vec4(LAMPE * sale * force * 0.8, 0.0);
        }
        pbr_input.material.perceptual_roughness = s.x;
        pbr_input.material.metallic = s.y;
    }
    c = passer(c);
    pbr_input.material.reflectance = vec3(reflet);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        vec4(c, alpha)
    );
@if(PREPASS_PIPELINE)
    let out = deferred_output(in, pbr_input);
@if(!PREPASS_PIPELINE)
    var out: FragmentOutput;
@if(!PREPASS_PIPELINE)
    out.color = apply_pbr_lighting(pbr_input);
@if(!PREPASS_PIPELINE)
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
