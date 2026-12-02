// Silhouettes des véhicules (C-06) : position comme le vertex shader de Bevy ;
// world_normal porte la profondeur de vue de l'origine de la pièce (x) et son
// échelle (y), lues par `silhouette.wesl`. Le matériau est sans lumière : la
// normale ne sert à rien d'autre.
import bevy_pbr::render::{mesh_functions, view_transformations::{position_world_to_clip, position_world_to_view}};
import bevy_pbr::render::forward_io::{Vertex, VertexOutput, decompress_vertex};

@vertex
fn vertex(v0: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let v = decompress_vertex(v0, v0.instance_index);
    let M = mesh_functions::get_world_from_local(v0.instance_index);
    out.world_position = M * vec4(v.position, 1.0);
    out.position = position_world_to_clip(out.world_position.xyz);
    out.world_normal = vec3(-position_world_to_view(M[3].xyz).z, length(M[0].xyz), 0.0);
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = v0.instance_index;
    return out;
}
