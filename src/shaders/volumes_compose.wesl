// Moteur volumétrique (P-27), composition en pleine résolution : la scène vue à travers le
// volume (transmission), à l'exposition de l'œil, plus sa lumière, comprimée au-delà de 0,8 (la
// boule de feu va au blanc) ; puis le halo de la boule de feu.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct Volumes {
    monde_de_clip: mat4x4<f32>,
    camera: vec4<f32>,
    soleil: vec4<f32>,
    lumiere: vec4<f32>,
    ciel: vec4<f32>,
    horizon: vec4<f32>,
    pied: vec4<f32>,
    boule: vec4<f32>,
    tore: vec4<f32>,
    colonne: vec4<f32>,
    condensation: vec4<f32>,
    roule: vec4<f32>,
    eclair: vec4<f32>,
    couche: vec4<f32>,
    defile: vec4<f32>,
    relief: vec4<f32>,
    vent_haut: vec4<f32>,
    clip_avant: mat4x4<f32>,
    image: vec4<f32>,
}

@group(0) @binding(0) var ecran: texture_2d<f32>;
@group(0) @binding(1) var vol: texture_2d<f32>;
@group(0) @binding(2) var echant: sampler;
@group(0) @binding(3) var<uniform> u: Volumes;

fn compresser(c: vec3<f32>) -> vec3<f32> {
    let m = max(max(c.r, c.g), c.b);
    if m <= 0.8 {
        return c;
    }
    let k = (0.8 + 0.2 * (1.0 - exp(-(m - 0.8) / 0.2))) / m;
    // Très lumineux : vers le blanc.
    return mix(c * k, vec3(1.0), clamp((m - 1.0) / 12.0, 0.0, 1.0));
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(ecran));
    let scene = textureLoad(ecran, vec2<i32>(in.position.xy), 0).rgb;
    let v = textureSampleLevel(vol, echant, in.uv, 0.0);
    // Exposition (x) : la scène s'assombrit quand l'œil s'adapte à la boule de feu ; le volume
    // l'a déjà appliquée à sa lumière diffusée, pas à l'émission de la boule.
    var c = scene * v.a * u.eclair.x + compresser(v.rgb);
    // Halo de la boule de feu (éblouissement), si elle est devant la caméra.
    if u.eclair.y > 0.0 {
        let dp = (in.uv - u.eclair.zw) * vec2(dims.x / dims.y, 1.0);
        let r = length(dp);
        let halo = u.eclair.y * (0.35 / (1.0 + pow(r / 0.04, 2.0)) + 0.25 * exp(-r / 0.25));
        c += vec3(1.0, 0.93, 0.82) * halo;
    }
    // Léger tramage : pas d'anneaux dans les dégradés (halo, ciel) après la palette.
    let tr = fract(52.9829189 * fract(dot(in.position.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
    return vec4(clamp(c + vec3(tr * 3.0 / 255.0), vec3(0.0), vec3(1.0)), 1.0);
}
