// Ciel (A-11) : dôme autour de l'œil, celui du reflet de la mer compris, posé au plan lointain (il ne cache
// jamais rien). Couleur de l'air sous ce soleil, soleil, lune et sa phase,
// étoiles la nuit, nuages qui défilent avec le vent. Les couleurs sont
// calculées sur le CPU (`atmosphere`, `ciel::eclairage`), telles qu'à l'écran : ici, seulement leur mélange. La brume, elle,
// compense la courbe de la caméra pour se fondre dans le ciel (`effets::avant_la_courbe`).
import bevy_pbr::render::{
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Sommet {
    @location(0) position: vec3<f32>,
};

struct Sortie {
    @builtin(position) clip: vec4<f32>,
    @location(0) direction: vec3<f32>,
};

// Direction du soleil (vers lui) ; w : jour (0 à 1).
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> soleil: vec4<f32>;
// Direction de la lune ; w : part éclairée.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> lune: vec4<f32>;
// Zénith ; w : étoiles (0 à 1).
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> zenith: vec4<f32>;
// Horizon ; w : part du ciel que cachent les nuages ou un éclair.
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<uniform> horizon: vec4<f32>;
// Teinte des nuages ; w : couverture (0 à 1).
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> nuages: vec4<f32>;
// xy : défilement des nuages (phase, bornée sur le CPU).
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<uniform> defile: vec4<f32>;

// Ciel sans nuage (`atmosphere::Ciel::carte`) : hauteur en ligne, écart d'azimut au soleil en colonne.
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var carte: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var echantillon: sampler;

@vertex
fn vertex(s: Sommet) -> Sortie {
    var out: Sortie;
    var c = position_world_to_clip(view.world_position + s.position);
    // Profondeur inversée : 0 est le plan lointain.
    c.z = 0.0;
    out.clip = c;
    out.direction = s.position;
    return out;
}

// Hachage entier (PCG) : mêmes étoiles sur toutes les machines.
fn hache(x: u32) -> u32 {
    let v = x * 747796405u + 2891336453u;
    let w = ((v >> ((v >> 28u) + 4u)) ^ v) * 277803737u;
    return (w >> 22u) ^ w;
}

fn hache3(p: vec3<i32>) -> f32 {
    let h = hache(u32(p.x) ^ hache(u32(p.y) ^ hache(u32(p.z))));
    return f32(h & 0xffffffu) / 16777216.0;
}

fn hache2(p: vec2<f32>) -> f32 {
    let q = vec2<i32>(floor(p));
    return f32(hache(u32(q.x) ^ hache(u32(q.y))) & 0xffffu) / 65536.0;
}

// Bruit de valeur lissé, puis cinq octaves.
fn bruit(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hache2(i);
    let b = hache2(i + vec2(1.0, 0.0));
    let c = hache2(i + vec2(0.0, 1.0));
    let d = hache2(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p0: vec2<f32>) -> f32 {
    var p = p0;
    var v = 0.0;
    var a = 0.5;
    for (var i = 0; i < 5; i++) {
        v += a * bruit(p);
        p = p * 2.03 + vec2(17.3, 9.1);
        a *= 0.5;
    }
    return v / 0.97;
}

// Couleur de l'air vers `d`.
fn air(d: vec3<f32>) -> vec3<f32> {
    let ecart = dot(d.xy, soleil.xy) / max(length(d.xy) * length(soleil.xy), 1e-5);
    let part = sqrt(vec2(acos(clamp(ecart, -1.0, 1.0)) / 3.14159265, asin(clamp(d.z, 0.0, 1.0)) / 1.57079633));
    let taille = vec2<f32>(textureDimensions(carte));
    return textureSampleLevel(carte, echantillon, (part * (taille - 1.0) + 0.5) / taille, 0.0).rgb;
}

// Étoiles vers `d`, dont un pixel couvre `pixel` : des points ronds, peu de brillants, du bleuté à l'orangé.
fn etoiles(d: vec3<f32>, pixel: f32) -> vec3<f32> {
    let q = d * 150.0;
    let i = vec3<i32>(floor(q));
    let r = hache3(i);
    if r < 0.955 {
        return vec3(0.0);
    }
    let place = vec3(hache3(i + 71), hache3(i + 137), hache3(i + 211));
    let ecart = length(d - normalize(vec3<f32>(i) + 0.3 + 0.4 * place));
    let eclat = pow((r - 0.955) / 0.045, 6.0);
    let taille = pixel * (0.75 + 0.75 * eclat);
    let teinte = mix(vec3(0.72, 0.82, 1.0), vec3(1.0, 0.82, 0.62), place.x * place.y * 1.6);
    return teinte * (0.12 + 1.3 * eclat) * exp(-pow(ecart / taille, 2.0));
}

// Voie lactée : une bande pâle et tachée.
fn voie_lactee(d: vec3<f32>) -> vec3<f32> {
    let l = dot(d, vec3(0.46, -0.62, 0.635));
    let q = vec2(atan2(d.y, d.x) * 3.0, l * 9.0);
    let taches = fbm(q + vec2(40.0, 11.0));
    return vec3(0.8, 0.85, 1.0) * 0.035 * exp(-pow(l / 0.2, 2.0)) * smoothstep(0.25, 0.85, taches);
}

// Ciel uni : un dégradé, que les nuages couvrent d'une seule teinte.
@if(UNIES)
@fragment
fn fragment(e: Sortie) -> @location(0) vec4<f32> {
    let h = normalize(e.direction).z;
    let c = mix(horizon.rgb, zenith.rgb, sqrt(saturate(h)));
    return vec4(mix(c, nuages.rgb, 0.6 * nuages.w * smoothstep(0.0, 0.3, h)), 1.0);
}

@if(!UNIES)
@fragment
fn fragment(e: Sortie) -> @location(0) vec4<f32> {
    let d = normalize(e.direction);
    let h = d.z;
    let pixel = length(fwidth(d));
    let voile = horizon.w;
    let t = pow(clamp(h, 0.0, 1.0), 0.45);
    // Sous des nuages, un dégradé ; au ras de l'horizon, la couleur de la brume, qui est la même de tous côtés.
    var c = mix(air(d), mix(horizon.rgb, zenith.rgb, t), max(voile, 0.6 * (1.0 - smoothstep(0.0, 0.05, h))));
    if h < 0.0 {
        c = horizon.rgb * mix(1.0, 0.55, clamp(-h * 4.0, 0.0, 1.0));
    }
    // Éblouissement autour du soleil, qui ne déborde pas.
    let cs = max(dot(d, normalize(soleil.xyz)), 0.0);
    let bas = smoothstep(0.0, 0.35, soleil.z);
    let or = vec3(1.0, 0.58 + 0.38 * bas, 0.28 + 0.6 * bas);
    c += (1.0 - c) * or * (0.55 * pow(cs, 900.0) + 0.18 * pow(cs, 60.0)) * soleil.w * (1.0 - voile);
    let nuit = zenith.w;
    if nuit > 0.0 && h > 0.0 {
        c += (etoiles(d, pixel) + voie_lactee(d)) * nuit * smoothstep(0.0, 0.25, h);
    }
    // Lune : disque grossi trois fois (lisible), côté éclairé tourné vers le soleil.
    let l = normalize(lune.xyz);
    let cl = dot(d, l);
    let rayon = 0.014;
    if cl > cos(rayon) && l.z > -0.05 {
        let p = (d - l * cl) / rayon;
        let n = p - l * sqrt(max(1.0 - dot(p, p), 0.0));
        let eclaire = smoothstep(-0.08, 0.08, dot(n, normalize(soleil.xyz)));
        // Face non éclairée : sombre la nuit, la couleur du ciel le jour (P-27 : un disque noir
        // apparaissait en plein jour).
        let teinte = mix(mix(vec3(0.05, 0.055, 0.07), c, soleil.w), vec3(0.85, 0.85, 0.8), eclaire);
        c = mix(c, teinte, smoothstep(1.0, 0.92, length(p)));
    }
    // Soleil : disque.
    if cs > cos(0.014) {
        c = mix(c, or * 3.0, smoothstep(cos(0.014), cos(0.011), cs) * (1.0 - voile));
    }
    // Nuages : couche plane projetée, défilant avec le vent ; couverture du modèle.
    let couverture = nuages.w;
    if h > 0.0 && couverture > 0.01 {
        let p = d.xy / (h + 0.08) * 1.2 + defile.xy;
        let n = fbm(p);
        let seuil = 1.0 - couverture;
        let densite = smoothstep(seuil - 0.08, seuil + 0.3, n) * smoothstep(0.0, 0.1, h);
        let eclaire = nuages.rgb * (0.85 + 0.35 * pow(cs, 4.0) * soleil.w);
        // Bord des nuages plus clair que leur cœur (lumière qui les traverse).
        let ombre = mix(1.0, 0.75, smoothstep(seuil + 0.2, seuil + 0.6, n));
        c = mix(c, eclaire * ombre, densite * 0.95);
    }
    // Un grain d'un demi-niveau : le dégradé est trop doux pour des couleurs sur huit bits.
    let grain = fract(52.9829189 * fract(dot(e.clip.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
    return vec4(max(c + grain * (0.25 + sqrt(max(c, vec3(0.0)))) / 160.0, vec3(0.0)), 1.0);
}
