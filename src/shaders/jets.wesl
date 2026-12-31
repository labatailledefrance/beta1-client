// L'eau des pompiers et le jet d'un lance-flammes (A-06), les coups de feu (E-01) : rubans, voiles et nuages déjà tournés vers la
// caméra (`app/jets/rendu.rs`). Le motif est calculé, sans texture : du bruit qui coule avec l'eau.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Sommet {
    @builtin(instance_index) instance: u32,
    @location(0) position: vec3<f32>,
    // Jet : le long (m, moins ce qui a coulé) et en travers (-1 à 1). Voile, nuage : le coin, de -1 à 1.
    @location(1) motif: vec2<f32>,
    // x : part du chemin d'un jet, chute d'un voile, âge du reste, de 0 à 1 ; y : genre ; z : graine.
    @location(2) etat: vec3<f32>,
    // Teinte éclairée (linéaire), et opacité.
    @location(3) teinte: vec4<f32>,
};

struct Sortie {
    @builtin(position) clip: vec4<f32>,
    @location(0) motif: vec2<f32>,
    @location(1) etat: vec3<f32>,
    @location(2) teinte: vec4<f32>,
};

// x : éclat des flammes ; z, w : distances où le brouillard commence et cache tout (m).
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> reglage: vec4<f32>;

@vertex
fn vertex(s: Sommet) -> Sortie {
    var out: Sortie;
    let m = mesh_functions::get_world_from_local(s.instance);
    let p = (m * vec4(s.position, 1.0)).xyz;
    out.clip = position_world_to_clip(p);
    out.motif = s.motif;
    out.etat = s.etat;
    let clarte = 1.0 - smoothstep(reglage.z, reglage.w, distance(view.world_position, p));
    out.teinte = vec4(s.teinte.rgb, s.teinte.a * clarte);
    return out;
}

@fragment
fn fragment(e: Sortie) -> @location(0) vec4<f32> {
    let m = matiere(e.motif, e.etat);
    let a = m.x * e.teinte.a;
    if a <= 0.004 { discard; }
    if e.etat.y > 0.5 && e.etat.y < 1.5 {
        // Flammes, ajoutées à l'image : jaunes au cœur, rouges au bord.
        let c = vec3(1.0, mix(0.04, 0.62, m.y), mix(0.0, 0.1, m.y * m.y));
        return vec4(c * a * reglage.x, a * 0.3);
    }
    if e.etat.y > 3.5 && e.etat.y < 4.5 {
        // Éclair d'une bouche, ajouté à l'image : blanc au cœur, orange aux pointes.
        let c = mix(vec3(1.0, 0.5, 0.14), vec3(1.0, 0.92, 0.7), m.y);
        return vec4(c * a * reglage.x * 1.6, a * 0.25);
    }
    return vec4(e.teinte.rgb * mix(0.65, 1.05, m.y) * a, a);
}

// --- Motifs (vérifiés par un essai : aucun import ici)

// Un nombre de 0 à 1 par case ; il se répète toutes les 256 cases en x : un jet coule sans fin.
fn hasard(c: vec2<f32>) -> f32 {
    let x = c.x - 256.0 * floor(c.x / 256.0);
    var p = fract(vec3(x, c.y, x) * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

fn grain(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let bas = mix(hasard(i), hasard(i + vec2(1.0, 0.0)), u.x);
    let haut = mix(hasard(i + vec2(0.0, 1.0)), hasard(i + vec2(1.0, 1.0)), u.x);
    return mix(bas, haut, u.y);
}

// Eau : pleine à la lance, déchirée en gerbes au bout.
fn jet(m: vec2<f32>, part: f32) -> vec2<f32> {
    let n = 0.6 * grain(m * vec2(1.5, 2.2) + vec2(0.0, 7.0)) + 0.4 * grain(m * vec2(4.0, 5.0));
    let coeur = 1.0 - pow(min(abs(m.y), 1.0), mix(4.0, 1.4, part));
    let plein = smoothstep(mix(-0.4, 0.42, part), mix(0.1, 0.85, part), 0.75 * n + 0.25 * coeur);
    return vec2(coeur * plein, n);
}

// Carburant en feu ; y : sa chaleur.
fn feu(m: vec2<f32>, part: f32) -> vec2<f32> {
    let n = 0.6 * grain(m * vec2(0.75, 1.6) + vec2(0.0, 3.0)) + 0.4 * grain(m * vec2(2.0, 3.7));
    let coeur = 1.0 - pow(min(abs(m.y), 1.0), mix(3.0, 1.6, part));
    let a = coeur * smoothstep(mix(-0.3, 0.35, part), mix(0.2, 0.8, part), 0.7 * n + 0.3 * coeur);
    return vec2(a, clamp(0.75 * coeur + 0.6 * n - 0.45 * part, 0.0, 1.0));
}

// Eau qui tombe d'un avion : des filets, que le vent de la chute effiloche derrière elle.
fn voile(m: vec2<f32>, chute: f32, graine: f32) -> vec2<f32> {
    let n = 0.55 * grain(vec2(m.x * 7.0 + graine, m.y * 1.6 + chute * 5.0 + graine))
        + 0.45 * grain(vec2(m.x * 17.0 - graine, m.y * 3.5 + chute * 9.0));
    let bas = smoothstep(-1.0, -0.72, m.y + 0.18 * (n - 0.5));
    let haut = 1.0 - smoothstep(mix(0.1, -0.1, chute), 1.0, m.y + 0.5 * (n - 0.5));
    let cote = 1.0 - pow(min(abs(m.x) + 0.3 * abs(n - 0.5), 1.0), 2.2);
    let d = cote * bas * haut;
    return vec2(d * smoothstep(0.12, 0.62, 0.65 * n + 0.35 * d), n);
}

// Gouttes en l'air, là où l'eau frappe.
fn nuage(m: vec2<f32>, age: f32, graine: f32) -> vec2<f32> {
    let n = 0.6 * grain(m * 2.2 + vec2(graine, graine - 1.5 * age))
        + 0.4 * grain(m * 5.5 - vec2(graine, graine + 3.0 * age));
    let d = max(1.0 - dot(m, m), 0.0);
    let vie = smoothstep(0.0, 0.1, age) * (1.0 - age);
    return vec2(d * smoothstep(mix(0.15, 0.5, age), mix(0.6, 1.0, age), 0.6 * n + 0.5 * d) * vie, n);
}

// Éclair à la bouche d'une arme : un cœur, et des pointes que la graine change d'un coup à l'autre.
fn eclair(m: vec2<f32>, age: f32, graine: f32) -> vec2<f32> {
    let r = length(m);
    let tour = atan2(m.y, m.x + 0.0001);
    let branches = 4.0 + floor(3.0 * fract(graine * 0.37));
    let pointes = pow(0.5 + 0.5 * cos(tour * branches + graine * 6.0), 3.0);
    let bord = mix(0.35, 1.0, pointes);
    let coeur = 1.0 - smoothstep(0.0, 0.4, r);
    let a = min(1.4 * clamp(1.0 - r / bord, 0.0, 1.0) + coeur, 1.0);
    return vec2(a * (1.0 - age * age), clamp(0.4 + coeur, 0.0, 1.0));
}

// Gouttes qui s'écartent : une par case, ou aucune.
fn gouttes(m: vec2<f32>, age: f32, graine: f32) -> vec2<f32> {
    let q = m * mix(7.0, 3.2, age) + vec2(graine, graine * 0.7);
    let c = floor(q);
    let h = hasard(c);
    let milieu = 0.2 + 0.6 * vec2(hasard(c + vec2(3.0, 11.0)), hasard(c + vec2(17.0, 5.0)));
    let goutte = 1.0 - smoothstep(0.04, 0.08 + 0.16 * h, distance(q - c, milieu));
    let bord = smoothstep(0.0, 0.35, 1.0 - dot(m, m));
    return vec2(goutte * step(0.4, h) * bord * (1.0 - age), 0.7);
}

// Flaque au sol, au bord irrégulier.
fn flaque(m: vec2<f32>, efface: f32, graine: f32) -> vec2<f32> {
    let n = 0.65 * grain(m * 2.6 + vec2(graine, 0.0)) + 0.35 * grain(m * 7.0 - vec2(0.0, graine));
    let a = 1.0 - smoothstep(0.6, 0.72, length(m) + 0.7 * (n - 0.5));
    return vec2(a * (1.0 - efface), n);
}

// x : opacité ; y : clarté, ou chaleur, de 0 à 1. Genres : 0 eau, 1 feu, 2 voile, 3 nuage, 4 éclair, 5 gouttes, 6 plein, 7 flaque.
fn matiere(m: vec2<f32>, etat: vec3<f32>) -> vec2<f32> {
    if etat.y < 0.5 { return jet(m, etat.x); }
    if etat.y < 1.5 { return feu(m, etat.x); }
    if etat.y < 2.5 { return voile(m, etat.x, etat.z); }
    if etat.y < 3.5 { return nuage(m, etat.x, etat.z); }
    if etat.y < 4.5 { return eclair(m, etat.x, etat.z); }
    if etat.y < 5.5 { return gouttes(m, etat.x, etat.z); }
    if etat.y < 6.5 { return vec2(1.0, 1.0); }
    return flaque(m, etat.x, etat.z);
}
