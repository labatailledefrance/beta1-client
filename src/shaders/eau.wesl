// Surface de l'eau, douce (`sol.wesl`) ou salée (`mer.wesl`) : petites vagues qui creusent la normale, houle (`houle.wesl`) et
// son écume, fond et caustiques là où l'eau est peu profonde, reflet du monde.

import bevy_pbr::render::{
    mesh_view_bindings::{globals, view},
    pbr_types::PbrInput,
};
import beta1_client::shaders::{
    effets::{bruit_du_monde, calme, force_des_caustiques, polir, reflets, relief},
    houle::Surface,
};

// Ce que l'eau renvoie, dessiné par une caméra renversée (`crate::reflets`) : même place à l'écran que l'eau qui le montre.
@group(constants::MATERIAL_BIND_GROUP) @binding(122) var miroir: texture_2d<f32>;

// Une petite vague au point `p` (m, repère du rendu) : sa pente (m par m). `tours` : ses crêtes sur 1 000 m, en nombres entiers,
// pour qu'elle passe d'une tile à l'autre sans couture ; `pas` : taille (m) d'un pixel, où une vague trop courte s'efface.
fn vaguelette(p: vec2<f32>, tours: vec2<f32>, pente: f32, t: f32, pas: f32) -> vec2<f32> {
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

// Pente des petites vagues au point `lieu` : six, de 16 à 1 m, plus ou moins fortes d'une plage à l'autre. Un bruit large tord
// leurs crêtes : droites, elles rayeraient toute une baie.
fn vagues(lieu: vec2<f32>, pas: f32) -> vec2<f32> {
    let t = heure();
    let p = lieu + 26.0 * vec2(bruit_du_monde(lieu, 50.0, 12), bruit_du_monde(lieu, 50.0, 13));
    let longues = vaguelette(p, vec2(37.0, 52.0), 0.05, t, pas) + vaguelette(p, vec2(-83.0, 61.0), 0.05, t, pas);
    let courtes = vaguelette(p, vec2(151.0, -97.0), 0.05, t, pas) + vaguelette(p, vec2(233.0, 201.0), 0.045, t, pas)
        + vaguelette(p, vec2(-407.0, 353.0), 0.04, t, pas) + vaguelette(p, vec2(689.0, -541.0), 0.03, t, pas);
    return longues * (0.25 + 1.3 * bruit_du_monde(lieu, 125.0, 14)) + courtes * (0.5 + bruit_du_monde(lieu, 40.0, 5));
}

// Part d'écume au point `p` de la houle `s` : quand la mer est forte, les crêtes blanchissent, et la mousse qu'elles laissent
// dérive en plaques. `pas` : taille (m) d'un pixel, où son grain se fond.
fn ecume(p: vec2<f32>, s: Surface, pas: f32) -> f32 {
    let mer = smoothstep(1.2, 4.0, s.force);
    if mer <= 0.0 {
        return 0.0;
    }
    let fin = 0.6 * bruit_du_monde(p, 2.0, 8) + 0.4 * bruit_du_monde(p, 0.5, 9);
    let grain = mix(fin, 0.5, smoothstep(0.4, 2.0, pas));
    let crete = smoothstep(0.75, 1.35, s.crete + 1.4 * (grain - 0.5));
    let plaque = smoothstep(0.55, 0.85, bruit_du_monde(p, 12.5, 10)) * smoothstep(0.5, 0.75, grain);
    return mer * max(crete, 0.45 * plaque);
}

// Écume du rivage au point `p`, sous `profondeur` m d'eau : un liseré au bord, et des rides qui viennent y mourir.
fn liseret(p: vec2<f32>, profondeur: f32, pas: f32) -> f32 {
    let grain = mix(bruit_du_monde(p, 0.5, 9), 0.5, smoothstep(0.4, 2.0, pas));
    let bord = (1.0 - smoothstep(0.0, 0.09, profondeur + 0.1 * (grain - 0.5))) * smoothstep(0.25, 0.7, grain);
    let onde = sin(18.0 * profondeur + 0.9 * heure() + 9.0 * bruit_du_monde(p, 12.5, 11));
    let ride = smoothstep(0.82, 1.0, onde) * (1.0 - smoothstep(0.1, 0.6, profondeur)) * smoothstep(0.35, 0.65, grain);
    return max(0.75 * bord, 0.6 * ride);
}

// Donne au matériau, pour la part `part` d'eau, la surface de l'eau au point `p`, que porte la houle `s` : `pas`, la taille
// d'un pixel (m) ; `bord` : son écume de rivage ; `ride` : force des petites vagues, moindre à l'abri. De loin, les vagues qu'on ne voit plus une à une étalent l'éclat du soleil.
// Rend la part d'écume, qui ne reflète rien.
fn mouiller(pbr: ptr<function, PbrInput>, p: vec2<f32>, pas: f32, part: f32, s: Surface, bord: f32, ride: f32) -> f32 {
    if part <= 0.0 {
        return 0.0;
    }
    let eau = normalize(vec3(-ride * vagues(p, pas) * relief() - s.pente, 1.0));
    (*pbr).N = normalize(mix((*pbr).N, eau, part * max(relief(), step(0.001, s.force))));
    let blanc = part * max(ecume(p, s, pas), bord);
    var lisse = *pbr;
    polir(&lisse, 0.16 + 0.3 * smoothstep(0.1, 3.0, pas) + 0.2 * calme(), 1.0);
    (*pbr).material.perceptual_roughness =
        mix(mix((*pbr).material.perceptual_roughness, lisse.material.perceptual_roughness, part), 1.0, blanc);
    (*pbr).material.reflectance = mix((*pbr).material.reflectance, lisse.material.reflectance, part);
    (*pbr).material.base_color = mix((*pbr).material.base_color, vec4(0.62, 0.68, 0.7, 1.0), 0.85 * blanc);
    return blanc;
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
// vue de près de l'horizon davantage ; ses vagues brouillent ce qu'elle renvoie. Une mer formée (`houle` : hauteur de ses
// vagues, m) n'est pas un miroir : au ras de l'eau, on en voit les faces tournées vers soi, qui montrent sa propre couleur.
// `s` : un échantillonneur du matériau, lissé (Metal n'en permet que seize par shader).
fn refleter(c: vec3<f32>, pbr: PbrInput, s: sampler, part: f32, houle: f32) -> vec3<f32> {
    let vue = 1.0 - saturate(dot(pbr.V, mix(vec3(0.0, 0.0, 1.0), pbr.N, 0.5)));
    let formee = smoothstep(0.1, 2.0, houle);
    let force = part * reflets() * (mix(0.1, 0.05, formee) + mix(0.5, 0.22, formee) * pow(vue, 2.5));
    let penche = (view.view_from_world * vec4(pbr.N.xy, 0.0, 0.0)).xy;
    let ecran = (pbr.frag_coord.xy - view.main_pass_viewport.xy) / view.main_pass_viewport.zw + vec2(penche.x, -penche.y) * 0.25;
    let reflet = textureSampleLevel(miroir, s, clamp(ecran, vec2(0.002), vec2(0.998)), 0.0).rgb;
    return mix(c, reflet, force);
}
