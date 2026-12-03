// Passe pixel art (E-01, portée de P-24), adaptée de pixelart-gaussiansplat (Mert Cobanov, MIT) aux
// maillages : grille fixe à l'écran, vote de palette sur 4 échantillons par
// pixel d'art (un seul pour un pixel d'art de 1), contours d'après la profondeur.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

@group(0) @binding(0) var ecran: texture_2d<f32>;
@group(0) @binding(1) var prof: texture_depth_2d;
struct Reglages {
    // taille du pixel d'art, palette (0/1), contours (0..1), tramage (0..1)
    r: vec4<f32>,
    // proche, nombre de couleurs, force de la palette, -
    s: vec4<f32>,
    lab: array<vec4<f32>, 64>,
}
@group(0) @binding(2) var<uniform> u: Reglages;

fn oklab(c: vec3<f32>) -> vec3<f32> {
    let l = pow(max(vec3(dot(c, vec3(0.4122214708, 0.5363325363, 0.0514459929)), dot(c, vec3(0.2119034982, 0.6806995451, 0.1073969566)), dot(c, vec3(0.0883024619, 0.2817188376, 0.6299787005))), vec3(0.0)), vec3(1.0 / 3.0));
    return vec3(dot(l, vec3(0.2104542553, 0.793617785, -0.0040720468)), dot(l, vec3(1.9779984951, -2.428592205, 0.4505937099)), dot(l, vec3(0.0259040371, 0.7827717662, -0.808675766)));
}
fn rgb(c: vec3<f32>) -> vec3<f32> {
    let l0 = vec3(c.x + 0.3963377774 * c.y + 0.2158037573 * c.z, c.x - 0.1055613458 * c.y - 0.0638541728 * c.z, c.x - 0.0894841775 * c.y - 1.291485548 * c.z);
    let l = l0 * l0 * l0;
    return vec3(dot(l, vec3(4.0767416621, -3.3077115913, 0.2309699292)), dot(l, vec3(-1.2684380046, 2.6097574011, -0.3413193965)), dot(l, vec3(-0.0041960863, -0.7034186147, 1.7076147010)));
}
// Les deux couleurs de palette les plus proches.
fn proches(c: vec3<f32>) -> vec4<f32> {
    var b1 = 0; var b2 = 0; var d1 = 1e9; var d2 = 1e9;
    for (var i = 0; i < i32(u.s.y); i++) {
        let e = (c - u.lab[i].xyz) * vec3(1.0, 1.7, 1.7);
        let d = dot(e, e);
        if d < d1 { d2 = d1; b2 = b1; d1 = d; b1 = i; } else if d < d2 { d2 = d; b2 = i; }
    }
    return vec4(f32(b1), f32(b2), sqrt(d1), sqrt(d2));
}
fn dist(p: vec2<i32>) -> f32 {
    let t = vec2<i32>(textureDimensions(prof)) - 1;
    return u.s.x / max(textureLoad(prof, clamp(p, vec2(0), t), 0), 1e-6);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let n = i32(u.r.x);
    let cel = vec2<i32>(in.position.xy) / n;
    let base = cel * n;
    let q = max(n / 4, 0);
    let lim = vec2<i32>(textureDimensions(ecran)) - 1;
    // Échantillons distincts : un seul quand le pixel d'art fait un pixel (réglage retenu),
    // les quatre tomberaient sur le même (couleur et vote de palette faits quatre fois).
    let m = select(4, 1, n == 1);
    var e: array<vec3<f32>, 4>;
    var moy = vec3(0.0);
    for (var i = 0; i < m; i++) {
        let o = vec2(i & 1, i >> 1) * max((n + 1) / 2, 1) + vec2(q);
        e[i] = oklab(textureLoad(ecran, min(base + min(o, vec2(n - 1)), lim), 0).rgb);
        moy += e[i];
    }
    moy /= f32(m);
    var c = moy;
    if u.r.y > 0.5 {
        if u.r.w > 0.0 {
            let p = proches(moy);
            var bayer = array<f32, 16>(0., 8., 2., 10., 12., 4., 14., 6., 3., 11., 1., 9., 15., 7., 13., 5.);
            let seuil = (bayer[(cel.x & 3) + (cel.y & 3) * 4] + 0.5) / 16.0;
            c = u.lab[select(i32(p.x), i32(p.y), seuil < u.r.w * p.z / max(p.z + p.w, 1e-5))].xyz;
        } else {
            var id: array<i32, 4>;
            for (var i = 0; i < m; i++) { id[i] = i32(proches(e[i]).x); }
            var best = id[0]; var score = 0;
            for (var i = 0; i < m; i++) {
                var k = 0;
                for (var j = 0; j < m; j++) { if id[i] == id[j] { k++; } }
                if k > score { score = k; best = id[i]; }
            }
            c = u.lab[best].xyz;
        }
    }
    c = mix(moy, c, u.s.z);
    // Contour : ce pixel est nettement devant un voisin.
    if u.r.z > 0.0 {
        let ce = base + vec2(n / 2);
        let d = dist(ce);
        var saut = 0.0;
        for (var i = 0; i < 4; i++) {
            let s = vec2(select(0, select(-n, n, i == 0), i < 2), select(0, select(-n, n, i == 2), i >= 2));
            let a = dist(ce + s); let b = dist(ce - s);
            // Courbure : une pente régulière ne fait pas de contour.
            saut = max(saut, min(a - d, a + b - 2.0 * d));
        }
        let bord = smoothstep(0.012, 0.03, saut / d) * step(d, 2500.0);
        c = vec3(c.x * (1.0 - 0.34 * bord * u.r.z), c.yz);
    }
    return vec4(max(rgb(c), vec3(0.0)), 1.0);
}
