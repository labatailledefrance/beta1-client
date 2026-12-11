// Explosions et départs de coup : la planche d'explosion d'`effets.p24t` (boule de feu,
// puis fumée qui monte), jouée une fois sur un panneau face à la caméra, le pied au sol.
// Deux panneaux par explosion : les flammes, ajoutées à l'image, et la fumée, mélangée.
// Le CPU choisit les deux images entre lesquelles fondre (`reglage`) ; le côté du panneau
// est l'échelle de l'entité.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Sommet {
    @builtin(instance_index) instance: u32,
    // Coin du quad : x de −1 à 1, y de 0 à 1.
    @location(0) coin: vec2<f32>,
};

struct Sortie {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) coin: vec2<f32>,
};

// x, y : couches des deux images ; z : fondu de la première vers la seconde ; w : opacité.
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> reglage: vec4<f32>;
// rgb : teinte (couleur des flammes, ou éclairage de la fumée) ; w : 1 flammes, 0 fumée.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> teinte: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var planches: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var echantillon: sampler;

@vertex
fn vertex(s: Sommet) -> Sortie {
    var out: Sortie;
    let m = mesh_functions::get_world_from_local(s.instance);
    let pied = (m * vec4(0.0, 0.0, 0.0, 1.0)).xyz;
    let cote = length(m[0].xyz);
    // Panneau face à la caméra, le pied au sol : la planche, vue de côté, reste entière à
    // l'écran même vue de haut (un panneau vertical s'y écraserait en une fente).
    let droite = normalize(view.world_from_view[0].xyz);
    let haut = normalize(view.world_from_view[1].xyz);
    let pos = pied + droite * s.coin.x * cote * 0.5 + haut * s.coin.y * cote;
    out.clip = position_world_to_clip(pos);
    out.uv = vec2(s.coin.x * 0.5 + 0.5, 1.0 - s.coin.y);
    out.coin = s.coin;
    return out;
}

@fragment
fn fragment(e: Sortie) -> @location(0) vec4<f32> {
    let c = mix(
        textureSample(planches, echantillon, e.uv, i32(reglage.x)),
        textureSample(planches, echantillon, e.uv, i32(reglage.y)),
        reglage.z,
    );
    if teinte.w > 0.5 {
        // Flammes : intensité dans l'alpha, ajoutées à l'image.
        let a = clamp((c.a - 0.05) / 0.95, 0.0, 1.0) * reglage.w;
        if a <= 0.004 { discard; }
        return vec4(c.rgb * teinte.rgb * a * 1.6, a);
    }
    // Fumée : bords doux (en fin de planche, elle touche le cadre).
    let bord = smoothstep(1.0, 0.8, abs(e.coin.x)) * smoothstep(1.0, 0.85, e.coin.y);
    let a = c.a * reglage.w * bord;
    if a <= 0.004 { discard; }
    return vec4(c.rgb * teinte.rgb, a);
}
