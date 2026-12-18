// Ciel (A-11) : dôme autour de la caméra, posé au plan lointain (il ne cache
// jamais rien). Dégradé de l'horizon au zénith, soleil, lune et sa phase,
// étoiles la nuit, nuages qui défilent avec le vent. Toutes les couleurs sont
// calculées sur le CPU (`ciel::eclairage`) ; ici, seulement leur mélange.
import bevy_pbr::render::{
    mesh_functions,
    view_transformations::position_world_to_clip,
};

struct Sommet {
    @builtin(instance_index) instance: u32,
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
// Horizon ; w : inutilisé.
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<uniform> horizon: vec4<f32>;
// Teinte des nuages ; w : couverture (0 à 1).
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> nuages: vec4<f32>;
// xy : défilement des nuages (phase, bornée sur le CPU).
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<uniform> defile: vec4<f32>;

@vertex
fn vertex(s: Sommet) -> Sortie {
    var out: Sortie;
    let m = mesh_functions::get_world_from_local(s.instance);
    let w = mesh_functions::mesh_position_local_to_world(m, vec4(s.position, 1.0));
    var c = position_world_to_clip(w.xyz);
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

@fragment
fn fragment(e: Sortie) -> @location(0) vec4<f32> {
    let d = normalize(e.direction);
    let h = d.z;
    let t = pow(clamp(h, 0.0, 1.0), 0.45);
    var c = mix(horizon.rgb, zenith.rgb, t);
    if h < 0.0 {
        c = horizon.rgb * mix(1.0, 0.55, clamp(-h * 4.0, 0.0, 1.0));
    }
    // Halo du soleil, plus large près de l'horizon.
    let cs = max(dot(d, normalize(soleil.xyz)), 0.0);
    c += horizon.rgb * (0.5 * pow(cs, 6.0) + 0.6 * pow(cs, 60.0)) * (1.0 - 0.5 * t);
    // Étoiles : une case sur 400 d'une grille de directions.
    let nuit = zenith.w;
    if nuit > 0.0 && h > 0.0 {
        let r = hache3(vec3<i32>(floor(d * 420.0)));
        if r > 0.9975 {
            c += vec3((r - 0.9975) / 0.0025 * 0.9 * nuit);
        }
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
        c = mix(c, vec3(1.0, 0.96, 0.88), smoothstep(cos(0.014), cos(0.011), cs));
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
    return vec4(c, 1.0);
}
