// Sol du relief (E-01) : chaque case de 2 m a une classe (`sol::classes` :
// prairie, forêt, routes, pavés, roche…) ; on mélange les teintes et les
// grains des quatre cases voisines, en bilinéaire (une transition resserrée
// dessine l'escalier des cases de 2 m le long des côtes). Extension du
// matériau standard : lumière, ombres et brouillard de Bevy.
//
// Le repère (uv) est la position locale dans la tile (m) ; la carte des
// classes a sa ligne 0 au sud, comme l'occupation.
//
// Bord de l'eau d'une tile côtière : là où la mer touche la terre, l'eau va
// jusqu'où le relief passe sous la marée (courbe de niveau), au lieu de suivre
// l'escalier des cases de 2 m.
//
// Opacité du sommet : ce qu'il reste du sol d'avant ; 0, la terre nue d'un cratère (B-05).
//
// Trace d'un éclair (G-05) : part de roussi de chaque case, ombres des bâtiments comprises (`point_zero`).
//
// Relief de 1 m (B-01) : de près, les pentes qu'il ajoute au maillage de 4 m gravent la normale (`relief_fin`).

import bevy_pbr::render::{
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

// x : 1 si un éclair a marqué la tile ; y : classe de la mer ; z : force du grain (0 sans le tableau) ;
// w : niveau de l'eau (m), marée sur une tile côtière, sinon très bas.
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> reglage: vec4<f32>;
// Par classe : teinte linéaire, force du grain.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> teintes: array<vec4<f32>, 16>;
// Par classe : couche du grain, répétition (m).
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> couches: array<vec4<f32>, 16>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var classes: texture_2d<u32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var grain: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var echantillon: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var trace: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var echantillon_trace: sampler;
// x : pente (m par m) d'un texel plein, 0 sans la carte ; y, z : distances où la gravure s'efface, puis disparaît.
@group(constants::MATERIAL_BIND_GROUP) @binding(108) var<uniform> fin: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(109) var pentes: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(110) var echantillon_pentes: sampler;

fn classe(i: vec2<i32>) -> u32 {
    return min(textureLoad(classes, clamp(i, vec2(0), vec2(499)), 0).r, 15u);
}

// Teinte et grain d'une classe au point `p` (m) ; texel ≈ 0,4 × (texel / moyenne).
fn couleur(k: u32, p: vec2<f32>) -> vec3<f32> {
    let t = teintes[k];
    let c = couches[k];
    let texel = textureSample(grain, echantillon, p / c.y, i32(c.x)).rgb / 0.4;
    return t.rgb * mix(vec3(1.0), texel, t.a * reglage.z);
}

// Normale `n` du sol au point `p` (m), gravée du relief de 1 m, vue à la distance `d` (m) ; `part` : ce qu'il reste
// du sol d'avant.
fn graver(n: vec3<f32>, p: vec2<f32>, d: f32, part: f32) -> vec3<f32> {
    let pente = textureSample(pentes, echantillon_pentes, (p + vec2(500.0)) / 1000.0).rg * fin.x;
    let force = part * (1.0 - smoothstep(fin.y, fin.z, d));
    return normalize(vec3(n.xy / max(n.z, 0.05) - pente * force, 1.0));
}

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.uv;
    // Centres des cases : (i + 0,5) × 2 m - 500 m.
    let g = (p + vec2(500.0)) / 2.0 - vec2(0.5);
    let i = vec2<i32>(floor(g));
    let f = fract(g);
    // Échantillons hors de toute branche (dérivées en contrôle uniforme).
    let k = vec4(classe(i), classe(i + vec2(1, 0)), classe(i + vec2(0, 1)), classe(i + vec2(1, 1)));
    let c00 = couleur(k.x, p);
    let c10 = couleur(k.y, p);
    let c01 = couleur(k.z, p);
    let c11 = couleur(k.w, p);
    let mer = u32(reglage.y);
    let cm = couleur(mer, p);
    // Poids bilinéaires des quatre cases, et part de la mer.
    let w = vec4((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y);
    let m = select(vec4(0.0), vec4(1.0), k == vec4(mer));
    let wm = dot(w, m);
    let bilin = c00 * w.x + c10 * w.y + c01 * w.z + c11 * w.w;
    // Bord de l'eau : la terre (cases qui ne sont pas de la mer) jusqu'au niveau de l'eau.
    let wt = w * (vec4(1.0) - m);
    let terre = (c00 * wt.x + c10 * wt.y + c01 * wt.z + c11 * wt.w) / max(dot(wt, vec4(1.0)), 1e-4);
    let eau = 1.0 - smoothstep(reglage.w - 0.04, reglage.w + 0.04, in.world_position.z);
    let bord = select(0.0, 1.0, reglage.w > -1000.0 && wm > 0.0 && wm < 1.0);
    let sol = mix(bilin, mix(terre, cm, eau), bord);
    // Roche des fortes pentes : selon l'inclinaison (normale), continue.
    let roche = couleur(5u, p);
    let pente = 1.0 - smoothstep(0.55, 0.75, normalize(in.world_normal).z);
    // Terre retournée, plus sombre que celle d'un chemin.
    let terre_nue = couleur(8u, p);
    let retournee = terre_nue * 0.6;
    let intact = mix(mix(sol, roche, pente), retournee, 1.0 - in.color.a);
    // Roussi : la végétation partie en cendre, la terre cuite dessous.
    let part = textureSample(trace, echantillon_trace, (p + vec2(500.0)) / 1000.0).r * reglage.x;
    let c = mix(intact, intact * 0.12 + terre_nue * vec3(0.24, 0.17, 0.13), part);
    pbr_input.material.base_color = vec4(c, 1.0);
    pbr_input.N = graver(pbr_input.N, p, distance(view.world_position, in.world_position.xyz), in.color.a);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color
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
