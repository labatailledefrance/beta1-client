// Zombies, prépasse (profondeur, ombres, normales de l'occlusion ambiante) : comme `foule.wesl`.
import bevy_pbr::render::{mesh_functions, view_transformations::position_world_to_clip};
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var vat: texture_2d<f32>;

// Normale en octaèdre, deux fois 12 bits dans `w`.
fn normale(w: f32) -> vec3<f32> {
    let o = vec2(floor(w / 4096.0), w % 4096.0) / 4095.0 * 2.0 - 1.0;
    let n = vec3(o, 1.0 - abs(o.x) - abs(o.y));
    let s = select(vec2(-1.0), vec2(1.0), o >= vec2(0.0));
    return normalize(select(n, vec3((1.0 - abs(n.yx)) * s, n.z), n.z < 0.0));
}

@vertex
fn vertex(v0: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let v = decompress_vertex(v0, v0.instance_index);
    let tag = mesh_functions::get_tag(v0.instance_index);
    let t = textureLoad(vat, vec2<i32>(i32(round(v.uv.x)), i32(tag & 0xffffu)), 0);
    let M = mesh_functions::get_world_from_local(v0.instance_index);
    out.world_position = M * vec4(t.xyz, 1.0);
    out.position = position_world_to_clip(out.world_position.xyz);
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(normale(t.w), v0.instance_index);
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(VERTEX_UVS_A)
    out.uv = v.uv;
@if(VERTEX_COLORS)
    out.color = v.color;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = v0.instance_index;
    return out;
}
