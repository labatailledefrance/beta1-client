// Zombies (`foule`) : position et normale de chaque sommet lues dans la texture
// d'animation, une ligne par image (repris de P-26). Le sommet porte son numéro
// dans uv.x ; le MeshTag de l'instance porte l'image (16 bits bas), une teinte
// (8 bits) et le bit 24 qui l'active. Le fragment est celui des modèles (`modele.wesl`).
import bevy_pbr::render::{mesh_functions, view_transformations::position_world_to_clip};
import bevy_pbr::render::forward_io::{Vertex, VertexOutput, decompress_vertex};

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
    out.world_normal = mesh_functions::mesh_normal_local_to_world(normale(t.w), v0.instance_index);
    out.world_position = M * vec4(t.xyz, 1.0);
    out.position = position_world_to_clip(out.world_position.xyz);
    out.uv = v.uv;
    // Teinte propre au zombie : la même tenue ne se répète pas à l'identique.
    let c = f32((tag >> 16u) & 0xffu) / 255.0;
    let teinte = vec3(0.72) + vec3(0.5, 0.42, 0.38) * vec3(fract(c * 7.3), fract(c * 13.7), fract(c * 23.1));
    out.color = vec4(v.color.rgb * mix(vec3(1.0), teinte, f32((tag >> 24u) & 1u)), 1.0);
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = v0.instance_index;
    return out;
}
