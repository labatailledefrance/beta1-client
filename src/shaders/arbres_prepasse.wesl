// Arbres, prépasse (profondeur, ombres) : le feuillage découpé comme dans
// `arbres_plat.wesl`, sinon les cartes de feuillage feraient des ombres
// carrées. Le matériau est en `AlphaMode::Mask` pour que Bevy fasse tourner ce
// fragment.

import bevy_pbr::prepass::io::VertexOutput;
@if(PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;

@group(constants::MATERIAL_BIND_GROUP) @binding(101) var textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var echantillon: sampler;

// Vrai si le fragment tombe dans un trou du feuillage.
fn decoupe(in: VertexOutput) -> bool {
    return textureSample(textures, echantillon, in.uv, i32(in.color.a + 0.5)).a < 0.5;
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if decoupe(in) {
        discard;
    }
    var out: FragmentOutput;
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
@if(NORMAL_PREPASS)
    out.normal = vec4(normalize(in.world_normal) * 0.5 + vec3(0.5), 1.0);
    return out;
}

@if(!PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    if decoupe(in) {
        discard;
    }
}
