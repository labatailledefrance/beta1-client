// Moteur volumétrique (P-27), composition en pleine résolution : la scène, à l'ombre des nuages
// au-dessus d'elle, vue à travers le volume (transmission), à l'exposition de l'œil, plus sa lumière,
// comprimée au-delà de 0,8 (la boule de feu va au blanc) ; puis le halo de la boule de feu.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

const NUEES: u32 = 10u;

struct Nuee {
    pied: vec4<f32>,
    boule: vec4<f32>,
    tore: vec4<f32>,
    colonne: vec4<f32>,
    condensation: vec4<f32>,
    roule: vec4<f32>,
}

struct Volumes {
    monde_de_clip: mat4x4<f32>,
    camera: vec4<f32>,
    soleil: vec4<f32>,
    lumiere: vec4<f32>,
    ciel: vec4<f32>,
    horizon: vec4<f32>,
    nuees: array<Nuee, NUEES>,
    eclair: vec4<f32>,
    couche: vec4<f32>,
    defile: vec4<f32>,
    relief: vec4<f32>,
    vent_haut: vec4<f32>,
    clip_avant: mat4x4<f32>,
    image: vec4<f32>,
    foyer: vec4<f32>,
    feux: vec4<f32>,
    panache: vec4<f32>,
    volutes: vec4<f32>,
    vent_feux: vec4<f32>,
}

@group(0) @binding(0) var ecran: texture_2d<f32>;
@group(0) @binding(1) var vol: texture_2d<f32>;
@group(0) @binding(2) var lisse: sampler;
@group(0) @binding(3) var<uniform> u: Volumes;
@group(0) @binding(4) var prof: texture_depth_2d;
@group(0) @binding(5) var bruit: texture_3d<f32>;
@group(0) @binding(6) var echant: sampler;

// Densité de la couche nuageuse, sans détail ; `p` absolu (repère du rendu). Même code dans `volumes.wesl` et
// `volumes_compose.wesl` : l'ombre au sol est celle du nuage qu'on voit.
fn forme(p: vec3<f32>) -> f32 {
    let h = (p.z - u.couche.y) / max(u.couche.z - u.couche.y, 1.0);
    let profil = smoothstep(0.0, 0.12, h) * (1.0 - smoothstep(0.55, 1.0, h));
    let q = (p + vec3(u.defile.xy, 0.0)) / vec3(9000.0, 9000.0, 3000.0);
    let n = textureSampleLevel(bruit, echant, q, 0.0).r;
    return clamp((n * profil - u.couche.x) / 0.15, 0.0, 1.0);
}

// Part de la lumière du soleil que la couche arrête au-dessus de ce point de la scène.
fn ombre(p: vec3<f32>) -> f32 {
    let bas = max(u.couche.y, p.z);
    if u.couche.w <= 0.0 || bas >= u.couche.z {
        return 0.0;
    }
    // Un soleil rasant ferait des ombres sans fin : sa pente est bornée.
    let s = normalize(u.soleil.xyz);
    let pente = s.xy / max(s.z, 0.25);
    var d = 0.0;
    for (var k = 0; k < 4; k++) {
        let z = mix(bas, u.couche.z, (f32(k) + 0.5) / 4.0);
        d += forme(vec3(p.xy + pente * (z - p.z), z));
    }
    return 1.0 - exp(-d / 4.0 * (u.couche.z - bas) * 0.015 * 0.5);
}

// Ce que l'ombre des nuages laisse de la scène à ce pixel : rien ne change au ciel, ni dans la brume.
fn eclaire(pixel: vec2<i32>, uv: vec2<f32>) -> f32 {
    let z = textureLoad(prof, pixel, 0);
    if u.foyer.w <= 0.0 || z <= 1e-7 {
        return 1.0;
    }
    let w = u.monde_de_clip * vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, z, 1.0);
    let p = w.xyz / w.w;
    return 1.0 - u.foyer.w * ombre(p) * exp(-u.ciel.w * length(p - u.camera.xyz));
}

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
    let v = textureSampleLevel(vol, lisse, in.uv, 0.0);
    // Exposition (x) : la scène s'assombrit quand l'œil s'adapte à la boule de feu ; le volume
    // l'a déjà appliquée à sa lumière diffusée, pas à l'émission de la boule.
    let sol = scene * eclaire(vec2<i32>(in.position.xy), in.uv);
    var c = sol * v.a * u.eclair.x + compresser(v.rgb);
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
