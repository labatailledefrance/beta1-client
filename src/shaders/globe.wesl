// Globe (C-03) : mer, terres du monde en gris (hors du jeu), graticule de 10°.
import bevy_pbr::render::forward_io::VertexOutput;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> reglage: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var terres: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var lineaire: sampler;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let t = textureSampleLevel(terres, lineaire, in.uv, 0.0).r;
    let d = max(fwidth(t), 0.02);
    let k = smoothstep(0.5 - d, 0.5 + d, t);
    // Mer et terres, dans les teintes de la carte d'état-major (linéaires).
    var col = mix(vec3(0.045, 0.085, 0.11), vec3(0.11), k);
    let g = in.uv * vec2(36.0, 18.0);
    let w = fwidth(g);
    let l = min(abs(fract(g - 0.5) - 0.5) / max(w, vec2(1e-6)), vec2(1.0));
    col *= mix(1.0, 0.85, 1.0 - min(l.x, l.y));
    return vec4(col, reglage.x);
}
