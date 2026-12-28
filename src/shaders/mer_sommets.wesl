// Sommets de la mer (`crate::mer`) : à terre, le maillage donne l'altitude du sol ; ici, tous montent au niveau de la marée,
// et la houle les soulève (`houle.wesl`). Même fichier pour la passe principale et la prépasse, à la position invariante : la
// même au bit près dans l'une et dans l'autre.

@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, decompress_vertex};
@else
import bevy_pbr::render::forward_io::{Vertex, decompress_vertex};

@if(PREPASS_PIPELINE)
import bevy_render::globals::Globals;
@else
import bevy_pbr::render::mesh_view_bindings::globals;

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};
import beta1_client::shaders::{
    effets::calme,
    houle::{monter, niveau_de_la_mer},
};

// L'heure n'est pas à la même place dans la prépasse.
@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> globals: Globals;

// w : 1 pour la nappe.
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> teinte: vec4<f32>;
// w : altitude (m) du fond au large, pour la nappe.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> sable: vec4<f32>;

// Le ressac : la surface va et vient de quelques centimètres, et le bord de l'eau avec elle, sur une grève. Un nombre entier
// de vagues sur 1 000 m : aucune couture d'une tile à l'autre.
fn ressac(p: vec2<f32>) -> f32 {
    let t = globals.time * (1.0 - 0.6 * calme());
    let a = dot(p, vec2(9.0, 5.0) * 0.0062831853) - 0.8 * t;
    let b = dot(p, vec2(-6.0, 11.0) * 0.0062831853) - 0.53 * t;
    return 0.025 * (sin(a) + sin(b));
}

// Les `VertexOutput` de Bevy, à la position invariante.
@if(PREPASS_PIPELINE)
struct Sortie {
    @invariant @builtin(position) position: vec4<f32>,
    @if(VERTEX_UVS_A)
    @location(0) uv: vec2<f32>,
    @if(VERTEX_UVS_B)
    @location(1) uv_b: vec2<f32>,
    @if(NORMAL_PREPASS_OR_DEFERRED_PREPASS)
    @location(2) world_normal: vec3<f32>,
    @location(4) world_position: vec4<f32>,
    @if(MOTION_VECTOR_PREPASS)
    @location(5) previous_world_position: vec4<f32>,
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    @location(6) unclipped_depth: f32,
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    @location(7) @interpolate(flat) instance_index: u32,
    @if(VERTEX_COLORS)
    @location(8) color: vec4<f32>,
    @if(VISIBILITY_RANGE_DITHER)
    @location(9) @interpolate(flat) visibility_range_dither: i32,
}
@else
struct Sortie {
    @invariant @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @if(VERTEX_UVS_A)
    @location(2) uv: vec2<f32>,
    @if(VERTEX_UVS_B)
    @location(3) uv_b: vec2<f32>,
    @if(VERTEX_COLORS)
    @location(5) color: vec4<f32>,
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    @location(6) @interpolate(flat) instance_index: u32,
    @if(VISIBILITY_RANGE_DITHER)
    @location(7) @interpolate(flat) visibility_range_dither: i32,
}

@vertex
fn vertex(vertex_in: Vertex) -> Sortie {
    var out: Sortie;
    let v = decompress_vertex(vertex_in, vertex_in.instance_index);
    let m = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var wp = mesh_functions::mesh_position_local_to_world(m, vec4<f32>(v.position, 1.0));
    let sol = wp.z;
    let oeil = view.world_position.xyz;
    wp.z = niveau_de_la_mer();
    // Le miroir regarde la mer par en dessous : pour lui, elle reste plate.
    if oeil.z > wp.z {
        wp.z += ressac(wp.xy) + monter(wp.xy, distance(oeil, wp.xyz));
    }
    // Jupe d'un bord de tile.
    wp.z -= v.uv.x;
    out.world_position = wp;
    out.position = position_world_to_clip(wp.xyz);
    // La nappe se voit à son niveau, mais sa profondeur est celle du fond au large, plus loin sur le même rayon : tout ce qui
    // est entre les deux la cache.
    if teinte.w > 0.0 && oeil.z > wp.z {
        out.position.z *= (oeil.z - wp.z) / (oeil.z - sable.w);
    }
@if(PREPASS_PIPELINE && UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(VERTEX_UVS_A)
    out.uv = vec2(sol, 0.0);
@if(VERTEX_UVS_B)
    out.uv_b = v.uv_b;
@if(VERTEX_COLORS)
    out.color = v.color;
@if(!PREPASS_PIPELINE)
    out.world_normal = vec3(0.0, 0.0, 1.0);
@if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS)
    out.world_normal = vec3(0.0, 0.0, 1.0);
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS)
    out.previous_world_position = wp;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex_in.instance_index, m[3]);
    return out;
}
