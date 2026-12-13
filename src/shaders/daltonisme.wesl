// Filtre plein écran pour daltoniens (C-08) : la matrice de correction de
// `accessibilite::matrice`, calculée sur le CPU, appliquée à chaque pixel en RVB linéaire
// (la cible est en sRGB : lue et écrite décodée). Une ligne de la matrice par vec4.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

@group(0) @binding(0) var ecran: texture_2d<f32>;
struct Filtre {
    m0: vec4<f32>,
    m1: vec4<f32>,
    m2: vec4<f32>,
}
@group(0) @binding(1) var<uniform> f: Filtre;

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let c = textureLoad(ecran, vec2<i32>(in.position.xy), 0);
    let r = vec3(dot(f.m0.xyz, c.rgb), dot(f.m1.xyz, c.rgb), dot(f.m2.xyz, c.rgb));
    return vec4(max(r, vec3(0.0)), c.a);
}
