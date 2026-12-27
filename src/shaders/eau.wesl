// Surface de l'eau, la même pour les tiles (`sol.wesl`) et la mer au large (`mer.wesl`) : vagues qui creusent la normale,
// fond et caustiques là où l'eau est peu profonde, reflet du monde.

import bevy_pbr::render::{
    mesh_view_bindings::{globals, view},
    pbr_types::PbrInput,
};
import beta1_client::shaders::effets::{bruit_du_monde, calme, force_des_caustiques, polir, reflets, relief};

// Ce que l'eau renvoie, dessiné par une caméra renversée (`crate::reflets`) : même place à l'écran que l'eau qui le montre.
@group(constants::MATERIAL_BIND_GROUP) @binding(122) var miroir: texture_2d<f32>;

// Une houle au point `p` (m, repère du rendu) : sa pente (m par m). `tours` : ses crêtes sur 1 000 m, en nombres entiers,
// pour qu'elle passe d'une tile à l'autre sans couture ; `pas` : taille (m) d'un pixel, où une vague trop courte s'efface.
fn houle(p: vec2<f32>, tours: vec2<f32>, pente: f32, t: f32, pas: f32) -> vec2<f32> {
    let n = tours * 0.0062831853;
    let l = length(n);
    let vue = 1.0 - smoothstep(0.5, 1.8, pas * l);
    // Vitesse d'une vague en eau profonde.
    return n / l * pente * vue * cos(dot(n, p) - sqrt(9.81 * l) * t);
}

// Heure des vagues (s), ralentie par le mode épilepsie.
fn heure() -> f32 {
    return globals.time * (1.0 - 0.6 * calme());
}

// Pente de la surface au point `p` : six houles de 16 à 1 m, plus ou moins fortes d'une plage à l'autre.
fn vagues(p: vec2<f32>, pas: f32) -> vec2<f32> {
    let t = heure();
    let longues = houle(p, vec2(37.0, 52.0), 0.05, t, pas) + houle(p, vec2(-83.0, 61.0), 0.05, t, pas);
    let courtes = houle(p, vec2(151.0, -97.0), 0.05, t, pas) + houle(p, vec2(233.0, 201.0), 0.045, t, pas)
        + houle(p, vec2(-407.0, 353.0), 0.04, t, pas) + houle(p, vec2(689.0, -541.0), 0.03, t, pas);
    return longues + courtes * (0.5 + bruit_du_monde(p, 40.0, 5));
}

// Donne au matériau, pour la part `part` d'eau, la surface de l'eau au point `p` : `pas`, la taille d'un pixel (m). De loin,
// les vagues qu'on ne voit plus une à une étalent l'éclat du soleil.
fn mouiller(pbr: ptr<function, PbrInput>, p: vec2<f32>, pas: f32, part: f32) {
    if part <= 0.0 {
        return;
    }
    let eau = normalize(vec3(-vagues(p, pas), 1.0));
    (*pbr).N = normalize(mix((*pbr).N, eau, part * relief()));
    var lisse = *pbr;
    polir(&lisse, 0.16 + 0.3 * smoothstep(0.1, 3.0, pas) + 0.2 * calme(), 1.0);
    (*pbr).material.perceptual_roughness =
        mix((*pbr).material.perceptual_roughness, lisse.material.perceptual_roughness, part);
    (*pbr).material.reflectance = mix((*pbr).material.reflectance, lisse.material.reflectance, part);
}

// Lumière que les vagues concentrent sur le fond, en filets qui bougent : 0 entre eux, 1 au plus vif.
fn caustiques(p: vec2<f32>) -> f32 {
    let t = heure();
    let q = p + 0.5 * vec2(bruit_du_monde(p + vec2(0.2 * t, 0.0), 1.25, 6), bruit_du_monde(p - vec2(0.0, 0.2 * t), 1.25, 7));
    let a = 1.0 - abs(2.0 * bruit_du_monde(q + vec2(0.35, 0.2) * t, 2.5, 3) - 1.0);
    let b = 1.0 - abs(2.0 * bruit_du_monde(q - vec2(0.25, 0.4) * t, 2.0, 4) - 1.0);
    return saturate(pow(a, 12.0) + pow(b, 12.0)) * (1.0 - 0.6 * calme());
}

// Part du fond qui se voit sous `profondeur` m d'eau.
fn transparence(profondeur: f32) -> f32 {
    return force_des_caustiques() * 0.85 * exp(-1.1 * max(profondeur, 0.0)) * smoothstep(0.0, 0.05, profondeur);
}

// Teinte d'un fond clair `c` sous `profondeur` m d'eau, au point `p` : verdie par l'eau, éclairée par les caustiques.
fn fond(c: vec3<f32>, p: vec2<f32>, profondeur: f32) -> vec3<f32> {
    let filets = caustiques(p) * exp(-0.5 * profondeur);
    return c * vec3(0.55, 0.78, 0.72) * (0.75 + 0.9 * filets);
}

// Couleur affichée `c` d'un point d'eau, le monde reflété par-dessus pour la part `part`. Une eau vue de haut renvoie peu,
// vue de près de l'horizon presque tout ; ses vagues brouillent ce qu'elle renvoie. `s` : un échantillonneur du matériau,
// lissé (Metal n'en permet que seize par shader).
fn refleter(c: vec3<f32>, pbr: PbrInput, s: sampler, part: f32) -> vec3<f32> {
    let vue = 1.0 - saturate(dot(pbr.V, mix(vec3(0.0, 0.0, 1.0), pbr.N, 0.5)));
    let force = part * reflets() * (0.12 + 0.68 * pow(vue, 2.5));
    let penche = (view.view_from_world * vec4(pbr.N.xy, 0.0, 0.0)).xy;
    let ecran = (pbr.frag_coord.xy - view.viewport.xy) / view.viewport.zw + vec2(penche.x, -penche.y) * 0.25;
    let reflet = textureSampleLevel(miroir, s, clamp(ecran, vec2(0.002), vec2(0.998)), 0.0).rgb;
    return mix(c, reflet, force);
}
