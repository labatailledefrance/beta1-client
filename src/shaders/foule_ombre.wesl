// Zombies, prépasse (profondeur, ombres) : la même position que `foule.wesl`.
import bevy_pbr::render::{mesh_functions, view_transformations::position_world_to_clip};
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var vat: texture_2d<f32>;

@vertex
fn vertex(v0: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let v = decompress_vertex(v0, v0.instance_index);
    let tag = mesh_functions::get_tag(v0.instance_index);
    let t = textureLoad(vat, vec2<i32>(i32(round(v.uv.x)), i32(tag & 0xffffu)), 0);
    let M = mesh_functions::get_world_from_local(v0.instance_index);
    out.world_position = M * vec4(t.xyz, 1.0);
    out.position = position_world_to_clip(out.world_position.xyz);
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
