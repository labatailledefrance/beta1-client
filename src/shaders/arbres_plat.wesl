// Arbres (B-04, E-01) : textures peintes du modèle (`arbres.p24t`). Chaque
// sommet porte son uv et sa couche (alpha de la couleur) : écorce opaque ou
// feuillage découpé (transparence en tout ou rien). Les normales sont celles du
// modèle, lisses : tubes des branches, enveloppe arrondie du feuillage. Le
// reste est la lumière de Bevy.

import bevy_pbr::render::pbr_fragment::pbr_input_from_standard_material;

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

@group(constants::MATERIAL_BIND_GROUP) @binding(101) var textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var echantillon: sampler;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let texel = textureSample(textures, echantillon, in.uv, i32(in.color.a + 0.5));
    if texel.a < 0.5 {
        discard;
    }
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = vec4(texel.rgb, 1.0);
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
