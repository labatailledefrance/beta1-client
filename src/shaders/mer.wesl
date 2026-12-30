// Mer (module `mer`) : une surface plate au niveau de la marée, que la houle soulève (`mer_sommets.wesl`) et que le relief
// perce ; petites vagues, écume et reflet (`eau.wesl`), et son fond là où il est peu profond.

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
import beta1_client::shaders::{
    effets::{montrer_unie, nuance},
    eau::{fond, liseret, mouiller, refleter, transparence},
    houle::{hauteur_de_la_mer, surface},
};

// Teinte linéaire de l'eau (rgb).
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> teinte: vec4<f32>;
// Teinte linéaire du fond (rgb).
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> sable: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var echantillon: sampler;

// Altitude du fond des tiles (`relief::MER`), qui ne dit rien de sa profondeur.
const PLANCHER: f32 = -3.0;

// Eau unie, plus claire où elle est peu profonde.
@if(UNIES)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let profondeur = max(in.world_position.z - in.uv.x, 0.0);
    let vu = 0.6 * exp(-1.1 * profondeur) * smoothstep(PLANCHER + 0.05, PLANCHER + 0.5, in.uv.x);
    var out: FragmentOutput;
    out.color = montrer_unie(mix(teinte.rgb, sable.rgb, vu), vec3(0.0, 0.0, 1.0), in.world_position, in.position);
    return out;
}

@if(!UNIES)
@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.world_position.xy;
    let pas = max(length(dpdx(p)), length(dpdy(p)));
    // Altitude du sol sous ce point : la même que celle du relief dessiné.
    let sol = in.uv.x;
    let profondeur = max(in.world_position.z - sol, 0.0);
    let vu = transparence(profondeur) * smoothstep(PLANCHER + 0.05, PLANCHER + 0.5, sol);
    var c = teinte.rgb * nuance(p, 0.4);
    if vu > 0.0 { c = mix(c, fond(sable.rgb * nuance(p, 1.0), p, profondeur), vu); }
    pbr_input.material.base_color = vec4(c, 1.0);
    let s = surface(p, distance(view.world_position, in.world_position.xyz), pas);
    var bord = 0.0;
    if profondeur < 0.6 { bord = liseret(p, profondeur, pas); }
    let ecume = mouiller(&pbr_input, p, pas, 1.0, s, bord, 1.0);
    // Ses vagues, trop petites ou trop loin pour qu'on les voie, l'empêchent encore de luire comme une vitre.
    let houle = hauteur_de_la_mer(p);
    pbr_input.material.perceptual_roughness = max(pbr_input.material.perceptual_roughness, 0.62 * smoothstep(0.1, 2.0, houle));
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
    out.color = vec4(refleter(out.color.rgb, pbr_input, echantillon, (1.0 - ecume) * (1.0 - vu), houle), out.color.a);
    return out;
}
