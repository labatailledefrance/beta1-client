// Feu (A-06) : flammes, fumée et braises, un quad par élément, animés ici.
//
// Chaque sommet porte le pied de son élément (repère de la tile), son coin
// (x de −1 à 1, y de 0 à 1), sa taille et sa phase, et son genre :
//   0 flamme : panneau vertical tourné vers la caméra, pied fixe, penché par le
//     vent (celui du ciel, et celui que crée une tempête de feu) ; il joue la planche
//     de flammes d'`effets.p24t` (couches 0 à N−1) ;
//   1 fumée : panneau face à la caméra, qui monte, grossit et dérive avec le
//     vent pendant sa vie, puis disparaît ; planche de fumée (couches N à 2N−1) ;
//   2 braise : petite étincelle qui monte en tourbillonnant et file au vent.
// Rien n'est animé sur le CPU : il ne refait le maillage d'une tile que quand
// son feu change. Comme un GIF joué par la carte graphique, chaque élément à sa phase.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Sommet {
    @builtin(instance_index) instance: u32,
    // Pied de l'élément (m, repère de la tile ; z : altitude).
    @location(0) pied: vec3<f32>,
    // Coin du quad : x de −1 à 1, y de 0 à 1.
    @location(1) coin: vec2<f32>,
    // Taille (m), phase (0 à 1).
    @location(2) taille_phase: vec2<f32>,
    // Genre, intensité (0 à 1), hauteur de montée (m), 1 si sa fumée est en volume au loin (grand incendie).
    @location(3) param: vec4<f32>,
    // Vent d'une tempête de feu à son pied (m/s), ajouté à celui du ciel.
    @location(4) tempete: vec2<f32>,
};

struct Sortie {
    @builtin(position) clip: vec4<f32>,
    // Coordonnées dans l'image de la planche.
    @location(0) uv: vec2<f32>,
    // x : position dans la boucle (image et fraction vers la suivante) ; y : opacité ;
    // z : première couche de la planche (0 flammes, N fumée ; −1 : braise, sans planche).
    @location(1) couche_alpha: vec3<f32>,
    // Coin, pour le disque des braises.
    @location(2) coin: vec2<f32>,
};

// xy : vent (m/s, repère du rendu, sens où va l'air) ; z : temps (s, borné sur le CPU) ; w : images par planche.
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> reglage: vec4<f32>;
// rgb : éclairage de la fumée (jour, nuit) ; w : force des flammes.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> lumiere: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var planches: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var echantillon: sampler;
// xy : centre de la vue (repère du rendu) ; z : 1 si les grands incendies ont leur fumée en volume
// (`crate::panaches`), qui remplace celle-ci au loin ; w : rayon des feux reçus (m), au bord duquel
// flammes et fumée s'estompent au lieu de s'arrêter au bord d'une tile.
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<uniform> portee: vec4<f32>;

// Images par seconde des planches.
const CADENCE: f32 = 18.0;
// Vie d'une bouffée de fumée et d'une braise (s).
const VIE_FUMEE: f32 = 26.0;
const VIE_BRAISE: f32 = 5.0;

// Position dans la boucle (images, fraction comprise) : chaque élément a sa phase et
// sa vitesse (±20 %), pour que les boucles ne se resynchronisent jamais.
fn image(phase: f32, n: f32) -> f32 {
    let vitesse = 0.8 + 0.4 * fract(phase * 7.13);
    return fract(reglage.z * CADENCE * vitesse / n + phase) * n;
}

@vertex
fn vertex(s: Sommet) -> Sortie {
    var out: Sortie;
    let m = mesh_functions::get_world_from_local(s.instance);
    let pied = (m * vec4(s.pied, 1.0)).xyz;
    let cam = view.world_position;
    let t = reglage.z;
    let vent = reglage.xy + s.tempete;
    let n = reglage.w;
    let taille = s.taille_phase.x;
    let phase = s.taille_phase.y;
    let genre = s.param.x;
    // Repère de la caméra : droite et haut de l'écran.
    let droite_cam = normalize(view.world_from_view[0].xyz);
    let haut_cam = normalize(view.world_from_view[1].xyz);
    out.coin = s.coin;
    out.uv = vec2(s.coin.x * 0.5 + 0.5, 1.0 - s.coin.y);
    var pos: vec3<f32>;
    if genre < 0.5 {
        // Flamme : panneau vertical face à la caméra, penché sous le vent, qui respire.
        let horizontal = vec3(cam.xy - pied.xy, 0.0);
        let face = select(vec3(0.0, -1.0, 0.0), normalize(horizontal), length(horizontal) > 0.01);
        let droite = normalize(cross(vec3(0.0, 0.0, 1.0), face));
        let respire = 1.0 + 0.12 * sin(t * 2.1 + phase * 37.0) + 0.06 * sin(t * 5.3 + phase * 11.0);
        let h = taille * respire;
        let penche = vec3(vent * clamp(0.05 * length(vent), 0.0, 0.6) / max(length(vent), 0.01), 0.0);
        pos = pied + droite * s.coin.x * taille * 0.5 + (vec3(0.0, 0.0, 1.0) + penche) * s.coin.y * h;
        out.couche_alpha = vec3(image(phase, n), s.param.y, 0.0);
    } else if genre < 1.5 {
        // Fumée : monte, grossit, dérive au vent, s'efface.
        let a = fract(t / VIE_FUMEE + phase);
        // Elle part au-dessus des cimes (25 m : DEPART_FUMEE de feux.rs) et monte vite au début (la
        // chaleur la porte).
        let centre = pied + vec3(0.0, 0.0, 25.0 + sqrt(a) * s.param.z) + vec3(vent * a * VIE_FUMEE * 0.85, 0.0);
        let tl = taille * (0.8 + 2.4 * a);
        pos = centre + (droite_cam * s.coin.x * 0.5 + haut_cam * (s.coin.y - 0.5)) * tl;
        let au_loin = s.param.w * portee.z * smoothstep(1200.0, 2600.0, distance(cam, pied));
        let alpha = s.param.y * smoothstep(0.0, 0.1, a) * (1.0 - a) * (1.0 - a) * (1.0 - au_loin);
        out.couche_alpha = vec3(image(fract(phase * 3.0), n), alpha, n);
    } else {
        // Braise : monte en tourbillonnant, file avec le vent, s'éteint.
        let a = fract(t / VIE_BRAISE + phase);
        let tourbillon = vec3(sin(t * 3.1 + phase * 50.0), cos(t * 2.7 + phase * 31.0), 0.0) * 2.0 * a;
        let centre = pied + vec3(0.0, 0.0, a * s.param.z) + vec3(vent * a * VIE_BRAISE, 0.0) + tourbillon;
        pos = centre + (droite_cam * s.coin.x * 0.5 + haut_cam * (s.coin.y - 0.5)) * taille;
        let clignote = 0.75 + 0.25 * sin(t * 17.0 + phase * 90.0);
        out.couche_alpha = vec3(0.0, s.param.y * (1.0 - a) * clignote, -1.0);
    }
    out.couche_alpha.y *= 1.0 - smoothstep(portee.w * 0.75, portee.w, distance(pied.xy, portee.xy));
    out.clip = position_world_to_clip(pos);
    return out;
}

@fragment
fn fragment(e: Sortie) -> @location(0) vec4<f32> {
    let alpha = e.couche_alpha.y;
    let base = e.couche_alpha.z;
    if base < 0.0 {
        // Braise : disque lumineux, additif.
        let q = vec2(e.coin.x, e.coin.y * 2.0 - 1.0);
        let g = smoothstep(1.0, 0.0, length(q)) * alpha;
        if g <= 0.004 { discard; }
        return vec4(vec3(1.0, 0.5, 0.12) * g * 3.0 * lumiere.w, g);
    }
    // Fondu entre l'image courante et la suivante : pas de saut d'une image à l'autre.
    let n = reglage.w;
    let k = floor(e.couche_alpha.x);
    let suivante = select(k + 1.0, 0.0, k + 1.0 >= n);
    let c = mix(
        textureSample(planches, echantillon, e.uv, i32(base + k)),
        textureSample(planches, echantillon, e.uv, i32(base + suivante)),
        e.couche_alpha.x - k,
    );
    if base < 0.5 {
        // Flamme : seuil sur l'intensité (le bruit du rendu, additionné par des milliers
        // de panneaux, ferait un voile), puis ajoutée à l'image.
        let a = clamp((c.a - 0.08) / 0.92, 0.0, 1.0) * alpha;
        if a <= 0.004 { discard; }
        // Le cœur de la planche est blanc : doré et moins vif, il reste du feu une fois l'image comprimée, et à travers la
        // fumée, qui griserait ce blanc.
        let coeur = smoothstep(0.05, 0.6, c.b);
        return vec4(c.rgb * mix(vec3(1.6), vec3(1.15, 0.52, 0.1), coeur) * a * lumiere.w, a);
    }
    // Fumée : bord doux (la planche touche le cadre), teinte gris-brun, éclairée par le jour.
    let q = vec2(e.coin.x, e.coin.y * 2.0 - 1.0);
    let bord = smoothstep(1.0, 0.45, length(q));
    let a = c.a * alpha * bord;
    if a <= 0.004 { discard; }
    return vec4(c.rgb * vec3(0.62, 0.58, 0.54) * lumiere.rgb, a);
}
