// Sol du relief (E-01) : chaque case de 2 m a une classe (`sol::classes` :
// prairie, forêt, routes, pavés, roche…) ; on mélange les teintes et les
// grains des quatre cases voisines, en bilinéaire (une transition resserrée
// dessine l'escalier des cases de 2 m le long des côtes). Extension du
// matériau standard : lumière, ombres et brouillard de Bevy.
//
// Le repère (uv) est la position locale dans la tile (m) ; la carte des
// classes a sa ligne 0 au sud, comme l'occupation.

import bevy_pbr::render::{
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

// z : force du grain (0 sans le tableau).
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> reglage: vec4<f32>;
// Par classe : teinte linéaire, force du grain.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> teintes: array<vec4<f32>, 16>;
// Par classe : couche du grain, répétition (m).
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> couches: array<vec4<f32>, 16>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var classes: texture_2d<u32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var grain: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var echantillon: sampler;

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

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.uv;
    // Centres des cases : (i + 0,5) × 2 m - 500 m.
    let g = (p + vec2(500.0)) / 2.0 - vec2(0.5);
    let i = vec2<i32>(floor(g));
    let f = fract(g);
    // Quatre échantillons hors de toute branche (dérivées en contrôle uniforme).
    let c00 = couleur(classe(i), p);
    let c10 = couleur(classe(i + vec2(1, 0)), p);
    let c01 = couleur(classe(i + vec2(0, 1)), p);
    let c11 = couleur(classe(i + vec2(1, 1)), p);
    // Roche des fortes pentes : selon l'inclinaison (normale), continue.
    let roche = couleur(5u, p);
    let pente = 1.0 - smoothstep(0.55, 0.75, normalize(in.world_normal).z);
    let c = mix(mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y), roche, pente);
    pbr_input.material.base_color = vec4(c, 1.0);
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
