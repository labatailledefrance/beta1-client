// Halo des lumières vives (`crate::bloom`), une entrée par passe : `rayonner` garde de l'image ce qui est très clair, au
// quart de sa taille ; `reduire` étale en divisant encore par deux ; `composer` rend le halo à l'image.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct Reglages {
    // Clarté où un pixel commence à rayonner, force du halo, -, -.
    r: vec4<f32>,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var lineaire: sampler;
@group(0) @binding(2) var<uniform> u: Reglages;
@group(0) @binding(3) var quart: texture_2d<f32>;
@group(0) @binding(4) var huitieme: texture_2d<f32>;
@group(0) @binding(5) var seizieme: texture_2d<f32>;

const COINS: array<vec2<f32>, 4> = array<vec2<f32>, 4>(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0), vec2(1.0, 1.0));

// Moyenne de quatre points de `t`, à `ecart` texels de `uv` en diagonale.
fn autour(t: texture_2d<f32>, uv: vec2<f32>, ecart: f32) -> vec3<f32> {
    let pas = ecart / vec2<f32>(textureDimensions(t));
    var coins = COINS;
    var somme = vec3(0.0);
    for (var k = 0; k < 4; k += 1) {
        somme += textureSampleLevel(t, lineaire, uv + coins[k] * pas, 0.0).rgb;
    }
    return somme / 4.0;
}

@fragment
fn rayonner(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pas = 1.0 / vec2<f32>(textureDimensions(source));
    var coins = COINS;
    var somme = vec3(0.0);
    for (var k = 0; k < 4; k += 1) {
        let c = textureSampleLevel(source, lineaire, in.uv + coins[k] * pas, 0.0).rgb;
        somme += c * smoothstep(u.r.x, 1.0, max(c.r, max(c.g, c.b)));
    }
    return vec4(somme / 4.0, 1.0);
}

@fragment
fn reduire(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let milieu = textureSampleLevel(source, lineaire, in.uv, 0.0).rgb;
    return vec4(mix(milieu, autour(source, in.uv, 1.0), 0.5), 1.0);
}

@fragment
fn composer(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let image = textureSampleLevel(source, lineaire, in.uv, 0.0);
    let halo = 0.4 * autour(quart, in.uv, 0.75) + 0.4 * autour(huitieme, in.uv, 0.75) + 0.5 * autour(seizieme, in.uv, 0.75);
    // Les deux clartés s'ajoutent sans jamais dépasser le blanc.
    return vec4(1.0 - (1.0 - image.rgb) * (1.0 - saturate(u.r.y * halo)), image.a);
}
