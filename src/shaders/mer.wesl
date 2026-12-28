// Mer au large (module `mer`) : une nappe sous le relief, au niveau des cases de
// mer des tiles (relief::MER), qui prolonge l'eau côtière là où il n'y a pas de
// tile : même teinte et même grain que la classe « mer » du sol (`sol.wesl`),
// répétés dans le repère du monde, et mêmes vagues (`eau.wesl`) ; lumière et brouillard de Bevy.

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
import beta1_client::shaders::{
    effets::nuance,
    eau::{mouiller, refleter},
};

// Teinte linéaire (rgb), force du grain (a).
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> teinte: vec4<f32>;
// x : couche du grain ; y : répétition (m). Le repère du rendu a son origine au centre
// d'une tile, comme l'uv des tiles, et 1 000 m est un multiple de la répétition : le
// grain se raccorde à celui des tiles sans couture.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> reglage: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var grain: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var echantillon: sampler;

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.world_position.xy;
    let texel = textureSample(grain, echantillon, p / reglage.y, i32(reglage.x)).rgb / 0.4;
    pbr_input.material.base_color = vec4(teinte.rgb * mix(vec3(1.0), texel, teinte.a) * nuance(p, 0.4), 1.0);
    mouiller(&pbr_input, p, max(length(dpdx(p)), length(dpdy(p))), 1.0);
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
@if(!PREPASS_PIPELINE)
    out.color = vec4(refleter(out.color.rgb, pbr_input, echantillon, 1.0), out.color.a);
    return out;
}
