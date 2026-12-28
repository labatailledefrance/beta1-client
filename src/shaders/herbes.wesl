// Hautes herbes (E-01, `crate::herbes`) : chaque sommet est sur l'axe d'un brin ; il s'en écarte ici de sa demi-largeur, face
// à la caméra, jamais plus fin qu'un pixel. Le vent couche les brins : les risées parcourent le pré à sa vitesse, comme une
// houle. Au loin, les touffes rentrent dans le sol une à une.
//
// uv : bord du brin (-1, 1, ou 0 à la pointe), hauteur du sommet au-dessus du pied (m) ; uv_b : demi-largeur et hauteur du
// brin (m) ; couleur : teinte, tirage de la touffe en alpha.

import bevy_pbr::render::{
    forward_io::{FragmentOutput, Vertex, VertexOutput, decompress_vertex},
    mesh_functions,
    mesh_view_bindings::{globals, view},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::main_pass_post_lighting_processing,
    view_transformations::position_world_to_clip,
};
import beta1_client::shaders::effets::{Matiere, bruit_du_monde, eclairer_feuillage, nuance};

// xy : vent (m/s, repère du rendu, sens où va l'air) ; z : rafales (m/s) ; w : distance (m) où l'herbe disparaît.
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> vent: vec4<f32>;

// Angle (rad) dont ploie, au point `p`, un brin de tirage `alea`.
fn ploie(p: vec2<f32>, alea: f32) -> f32 {
    let vitesse = length(vent.xy);
    let q = p - vent.xy * globals.time * 0.8;
    let risee = smoothstep(0.25, 0.75, 0.65 * bruit_du_monde(q, 12.5, 21) + 0.35 * bruit_du_monde(q, 4.0, 22));
    let pointe = max(vent.z, vitesse);
    let couche = 1.15 * (1.0 - exp(-mix(0.4 * vitesse, pointe, risee) / 9.0));
    let fremit = 0.05 * min(vitesse, 12.0) / 4.0 * sin(globals.time * (4.0 + 3.0 * alea) + 40.0 * alea + 0.6 * p.x);
    return couche + fremit;
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let v = decompress_vertex(vertex_in, vertex_in.instance_index);
    let m = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var p = mesh_functions::mesh_position_local_to_world(m, vec4(v.position, 1.0)).xyz;
    let vitesse = length(vent.xy);
    let s = v.uv.y;
    let alea = v.color.a;
    // Plus haut sur le brin, plus il ploie ; il ne s'allonge pas.
    var axe = normalize(vec3(v.normal.xy * 1.2, 1.0));
    if vitesse > 0.05 {
        let sens = vent.xy / vitesse;
        let a = ploie(p.xy, alea) * min(s / 0.7, 1.4);
        p += vec3(sens * s * sin(a), -s * (1.0 - cos(a)));
        axe = normalize(axe + vec3(sens * sin(a), cos(a) - 1.0));
    }
    let vers = view.world_position.xyz - p;
    let d = length(vers);
    // Au loin, une touffe après l'autre rentre dans le sol.
    let reste = saturate((1.0 - smoothstep(0.55 * vent.w, vent.w, d) * 1.1 - alea) / 0.1 + 1.0);
    p.z -= s * (1.0 - reste);
    let pixel = 2.0 * d / (view.clip_from_view[1].y * view.viewport.w);
    let large = select(0.0, max(v.uv_b.x, 0.6 * pixel), v.uv.x != 0.0);
    p += normalize(cross(vers / d, axe) + vec3(1e-5, 0.0, 0.0)) * v.uv.x * large;
    out.world_position = vec4(p, 1.0);
    out.position = position_world_to_clip(p);
    out.world_normal = normalize(v.normal + 0.5 * vec3(axe.xy, 0.0));
    out.uv = v.uv;
    out.uv_b = v.uv_b;
    out.color = v.color;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
    return out;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = vec4(in.color.rgb * nuance(in.world_position.xy, 1.0), 1.0);
    // Le soleil traverse les brins ; leur pied reste dans l'ombre des autres.
    pbr_input.diffuse_occlusion *= mix(0.45, 1.0, saturate(in.uv.y / max(in.uv_b.y, 0.05)));
    var out: FragmentOutput;
    out.color = eclairer_feuillage(pbr_input, Matiere(0.08, vec3(0.5, 0.55, 0.14), 0.3, 0.4));
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
