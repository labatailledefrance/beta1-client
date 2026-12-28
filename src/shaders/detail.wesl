// Bâtiments vus de près (B-02, E-01) : extension du matériau standard ; chaque sommet dit sa
// matière et sa teinte, un seul matériau sert à tous les styles (`rendu::DetailExt`).
//
// Couleur du sommet : teinte linéaire, et en alpha la hauteur (m) au-dessus du rez-de-chaussée.
// uv : répétitions de la texture, v vers le bas ; uv_b : couche (`batiments::matiere::Mat`) plus
// 64 fois la part de salissure sur 15 (pour une vitre : sa pièce s'allume la nuit), et distance (m) sous l'égout.
// La matière (`matieres.wesl`) ne porte que le dessin, le relief et la rugosité. Le temps s'y ajoute, au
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
import beta1_client::shaders::{
    effets::{grain, lisser, relief},
    matieres::{Texel, creuser, lire, repete},
};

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

// Part de métal des tôles et du zinc, part de mousses des toits.
fn metal(couche: u32) -> f32 {
    switch couche {
        case 16u, 22u, 24u: { return 0.3; }
        case 18u: { return 0.25; }
        default: { return 0.0; }
    }
}

fn mousses(couche: u32) -> f32 {
    switch couche {
        case 13u, 14u: { return 0.4; }
        case 12u, 15u, 19u: { return 0.3; }
        case 17u: { return 0.15; }
        default: { return 0.0; }
    }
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
        let texel = textureSampleGrad(ajours, repete, in.uv, couche - AJOUREES, dx, dy);
        c *= texel.rgb / 0.4;
        alpha = texel.a;
        pbr_input.material.perceptual_roughness = 0.8;
        reflet = select(0.25, 0.1, couche >= LIERRE && couche <= TOUFFE);
    } else {
        // Une vitre n'a pas de texture.
        var m = Texel(vec3(1.0), vec2(0.0), 0.08, 1.0);
        if couche < VITRE {
            m = lire(couche, in.uv, dx, dy);
            m.creux = mix(1.0, m.creux, relief());
            c *= m.couleur * mix(1.0, m.creux, 0.5);
            pbr_input.N = creuser(pbr_input.N, m.relief, dpx, dpy, dx, dy);
            pbr_input.diffuse_occlusion *= m.creux;
            pbr_input.specular_occlusion *= m.creux;
        }
        if couche < VITRAIL {
            // Repère de la tile : le même quand l'origine du rendu est recalée.
            let p = in.world_position.xyz - mesh_functions::get_world_from_local(in.instance_index)[3].xyz;
            c = patine(c, couche, mousses(couche), p, hauteur, in.uv_b.y, sale);
        } else {
            reflet = 0.6;
        }
        if couche == VITRE {
            // Alpha nul : la lumière ne dépend pas de l'exposition.
            let force = f32(mesh_functions::get_tag(in.instance_index)) / FORCE_MAX;
            pbr_input.material.emissive = vec4(LAMPE * sale * force * 0.8, 0.0);
        }
        // Les vitres gardent leur éclat ; le reste, mat sans les cartes de rugosité.
        pbr_input.material.perceptual_roughness = lisser(select(0.9, m.rugosite, couche >= VITRAIL), m.rugosite, 1.0);
        pbr_input.material.metallic = metal(couche);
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
