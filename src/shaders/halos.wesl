// Halos des lampadaires allumés, la nuit (G-04) : un carré par lampe, tourné vers la caméra dans le
// vertex shader, ajouté à l'image. De loin, il garde un pixel ou deux et pâlit : une ville se voit à
// ses points de lumière. Le brouillard les éteint avec la distance, comme il cache le reste.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Sommet {
    @builtin(instance_index) instance: u32,
    // La lampe, dans le repère de la tile : la même aux quatre coins.
    @location(0) position: vec3<f32>,
    // Coin du carré, de -1 à 1.
    @location(1) coin: vec2<f32>,
    // Teinte de la lampe (linéaire).
    @location(2) couleur: vec4<f32>,
};

struct Sortie {
    @builtin(position) clip: vec4<f32>,
    @location(0) coin: vec2<f32>,
    @location(1) couleur: vec3<f32>,
};

// x : force, de 0 à 1 ; y : rayon d'un halo (m) ; z, w : distances où le brouillard commence et cache tout (m).
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> reglage: vec4<f32>;

// Rayon au moins, en part de la distance à la caméra : environ un pixel et demi.
const RAYON_MIN: f32 = 0.0012;

@vertex
fn vertex(s: Sommet) -> Sortie {
    var out: Sortie;
    let m = mesh_functions::get_world_from_local(s.instance);
    let lampe = (m * vec4(s.position, 1.0)).xyz;
    let d = distance(view.world_position, lampe);
    let rayon = max(reglage.y, d * RAYON_MIN);
    let droite = view.world_from_view[0].xyz;
    let haut = view.world_from_view[1].xyz;
    // Un peu vers la caméra : la lanterne ne coupe pas son halo.
    let vers = (view.world_position - lampe) / max(d, 1e-3);
    let p = lampe + (droite * s.coin.x + haut * s.coin.y) * rayon + vers * min(0.4, 0.5 * d);
    out.clip = position_world_to_clip(p);
    out.coin = s.coin;
    let clarte = 1.0 - smoothstep(reglage.z, reglage.w, d);
    // Agrandi pour rester visible, il pâlit, sans s'éteindre.
    let pale = mix(1.0, reglage.y / rayon, 0.6);
    out.couleur = s.couleur.rgb * reglage.x * clarte * pale;
    return out;
}

@fragment
fn fragment(e: Sortie) -> @location(0) vec4<f32> {
    let r = length(e.coin);
    if r >= 1.0 {
        discard;
    }
    // Une lanterne nette dans une lueur qui s'estompe jusqu'au bord.
    let lueur = 0.35 * (1.0 - r) * (1.0 - r);
    let lanterne = 0.65 * (1.0 - smoothstep(0.08, 0.28, r));
    let a = lueur + lanterne;
    return vec4(e.couleur * a, a);
}
