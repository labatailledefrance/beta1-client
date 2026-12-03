// Arbres pliés par le vent (A-11) : extension du matériau standard dont seul
// le vertex shader change ; lumière, ombres et brouillard restent ceux de Bevy.
// Même fichier pour la passe principale et la prépasse (ombres) : l'ombre d'un
// arbre plie avec lui.
//
// Chaque sommet porte (uv_b) son poids de flexion (0 au pied, 1 à la cime) et
// la phase de son arbre ; s'y ajoute une phase tirée de l'origine de l'instance
// (arbres proches : une instance par arbre, phase nulle dans le maillage).
// L'uv (uv_a) est celui de la texture. L'arbre penche dans le sens où va
// l'air, d'autant plus que le vent est fort (carré du poids : le tronc reste
// droit), et oscille autour de cette position avec les rafales.

@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@else
import bevy_pbr::render::forward_io::{Vertex, VertexOutput, decompress_vertex};

import bevy_pbr::render::{
    mesh_functions,
    view_transformations::position_world_to_clip,
};

// xy : vent (m/s, repère du rendu, sens où va l'air) ; z : rafales (m/s) ; w : temps (s, borné sur le CPU).
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> vent: vec4<f32>;

// Déplacement d'un sommet de poids `poids` et de phase `phase` (0 à 1).
fn flexion(poids: f32, phase: f32) -> vec3<f32> {
    let v = vent.xy;
    let vitesse = length(v);
    if vitesse < 0.05 || poids <= 0.0 {
        return vec3(0.0);
    }
    let sens = v / vitesse;
    let travers = vec2(-sens.y, sens.x);
    let t = vent.w;
    let p = phase * 6.2831853;
    // Inclinaison moyenne (m à la cime), puis balancement et frémissement.
    let penche = clamp(0.006 * vitesse * vitesse + 0.02 * vitesse, 0.0, 2.5);
    let rafale = clamp((vent.z - vitesse) / max(vitesse, 1.0), 0.0, 1.5);
    let balance = sin(t * (1.1 + 0.4 * phase) + p) * (0.25 + 0.35 * rafale) + 0.15 * sin(t * 0.37 + p * 0.5);
    let fremit = sin(t * 4.3 + p * 3.0) * 0.04 * min(vitesse, 15.0);
    let w = poids * poids;
    let d = sens * penche * w * (1.0 + balance) + travers * fremit * w;
    // La cime descend un peu quand elle penche.
    return vec3(d, -0.2 * length(d) * poids);
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let v = decompress_vertex(vertex_in, vertex_in.instance_index);
    let m = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var wp = mesh_functions::mesh_position_local_to_world(m, vec4<f32>(v.position, 1.0));
    // `@if` ne garde que l'instruction qui suit : une seule, sinon la variante
    // sans uv_b (maillage vide) ne compile pas.
@if(VERTEX_UVS_B)
    wp = vec4(wp.xyz + flexion(v.uv_b.x, fract(v.uv_b.y + fract(sin(dot(m[3].xy, vec2(12.9898, 78.233))) * 43758.5453))), 1.0);
    out.world_position = wp;
    out.position = position_world_to_clip(wp.xyz);
@if(PREPASS_PIPELINE && UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(VERTEX_UVS_A)
    out.uv = v.uv;
@if(VERTEX_UVS_B)
    out.uv_b = v.uv_b;
@if(!PREPASS_PIPELINE && VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, vertex_in.instance_index);
@if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, vertex_in.instance_index);
@if(VERTEX_COLORS)
    out.color = v.color;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS)
    out.previous_world_position = wp;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex_in.instance_index, m[3]);
    return out;
}
