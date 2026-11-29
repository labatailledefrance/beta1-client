// Couches plates (carte d'état-major, population, densités) : une image par
// quad, à plat sur le territoire ou drapée sur le globe, avec une opacité.
import bevy_pbr::render::forward_io::VertexOutput;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> reglage: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var image: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var echantillon: sampler;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = textureSample(image, echantillon, in.uv);
    let a = c.a * reglage.x;
    if a <= 0.0 { discard; }
    return vec4(c.rgb, a);
}
