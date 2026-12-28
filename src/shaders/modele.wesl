// Modèles : véhicules, aéronefs, constructions, monuments (`rendu::ModeleExt`) et personnages (`rendu::FouleExt`). Le
// matériau standard, plus ce que les effets y ajoutent (`effets.wesl`) : usure, peinture plus ou moins lisse, liseré des
// contours, lumière qui entre dans la toile et la peau.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_functions,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, main_pass_post_lighting_processing},
};
@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;
import beta1_client::shaders::effets::{Matiere, bosseler, eclairer, grain, polir, user};

// Liseré, débord de la lumière sur l'ombre propre, part qui traverse, usure (`rendu::MATIERE_*`).
@group(constants::MATERIAL_BIND_GROUP) @binding(121) var<uniform> matiere: vec4<f32>;

// Épaisseur (m) d'un corps ou d'une toile : son ombre sur lui-même ne le cache pas du soleil.
const EPAISSEUR: f32 = 0.35;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    // Place sur le modèle (m) : l'usure le suit quand il roule.
    let p = (mesh_functions::get_local_from_world(in.instance_index) * in.world_position).xyz;
    let fin = grain(p * 14.0);
    let usure = (0.7 * grain(p * 2.7) + 0.3 * fin - 0.5) * matiere.w;
    let peinte = pbr_input.material.base_color;
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        vec4(user(peinte.rgb, 0.25 * usure), peinte.a)
    );
    pbr_input.N = bosseler(pbr_input.N, in.world_position.xyz, 0.003 * matiere.w * fin);
    polir(&pbr_input, pbr_input.material.perceptual_roughness - (0.05 + 0.25 * usure) * matiere.w, 1.0);
    // La peau, plus rouge que la toile, rougit la lumière qui en sort.
    let c = pbr_input.material.base_color.rgb;
    let chair = saturate(3.0 * (c.r - c.g) / (c.r + 0.01));
    let traverse = matiere.z * mix(vec3(1.0), vec3(1.4, 0.5, 0.35), chair);
    var out: FragmentOutput;
    out.color = eclairer(pbr_input, Matiere(matiere.x, traverse, matiere.y, EPAISSEUR));
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
