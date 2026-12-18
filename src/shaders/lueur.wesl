// Lueur du feu (P-27) : la braise et les flammes d'une étendue en feu, vues de loin.
//
// Un maillage par tile, en mailles de 8 m posées sur le relief (dans les houppiers d'une
// forêt) ; chaque sommet porte la part de cases en feu autour de lui. La lueur suit donc la
// forme réelle du feu, sans point ni bord de tile ; ajoutée à l'image. De près, les flammes
// font le feu : la lueur s'efface sous quelques centaines de mètres de l'œil. Au bord des
// feux reçus du serveur, elle s'estompe au lieu de s'arrêter net.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Sommet {
    @builtin(instance_index) instance: u32,
    // Repère de la tile ; z : altitude.
    @location(0) position: vec3<f32>,
    // x : part des cases en feu (0 à 1).
    @location(1) couleur: vec4<f32>,
};

struct Sortie {
    @builtin(position) clip: vec4<f32>,
    @location(0) monde: vec3<f32>,
    @location(1) part: f32,
};

// x : temps (s, borné sur le CPU) ; y : force (plus forte la nuit) ; z : 1 sans vacillement
// (mode épilepsie, C-08) ; w : rayon des feux reçus autour du centre de la vue (m).
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> reglage: vec4<f32>;
// xy : centre de la vue (repère du rendu) ; z, w : distances de l'œil où la lueur paraît (m).
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> portee: vec4<f32>;

@vertex
fn vertex(s: Sommet) -> Sortie {
    var out: Sortie;
    let m = mesh_functions::get_world_from_local(s.instance);
    let p = (m * vec4(s.position, 1.0)).xyz;
    out.clip = position_world_to_clip(p);
    out.monde = p;
    out.part = s.couleur.x;
    return out;
}

@fragment
fn fragment(e: Sortie) -> @location(0) vec4<f32> {
    let pres = smoothstep(portee.z, portee.w, distance(view.world_position, e.monde));
    let bord = 1.0 - smoothstep(reglage.w * 0.75, reglage.w, distance(e.monde.xy, portee.xy));
    // Vacillement lent et ample, par plaques d'une centaine de mètres qui dérivent.
    let t = reglage.x;
    let q = e.monde.xy / 90.0;
    let onde = sin(q.x * 1.3 + t * 1.1) * sin(q.y * 1.7 - t * 0.8) + 0.5 * sin((q.x + q.y) * 2.9 + t * 2.3);
    let vacille = mix(0.8 + 0.2 * onde, 1.0, reglage.z);
    // Une part faible (lisière, foyers épars) luit à peine ; le cœur du feu, pleinement.
    let a = pow(e.part, 0.7) * pres * bord * vacille * reglage.y;
    if a <= 0.002 {
        discard;
    }
    return vec4(vec3(1.0, 0.34, 0.07) * a, a);
}
