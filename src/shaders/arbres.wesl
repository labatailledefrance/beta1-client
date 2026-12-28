// Arbres pliés par le vent (A-11) : extension du matériau standard dont seul
// le vertex shader change ; lumière, ombres et brouillard restent ceux de Bevy.
// Même fichier pour la passe principale et la prépasse (ombres) : l'ombre d'un
// arbre plie avec lui.
//
// Chaque sommet porte (uv_b) son poids de flexion (0 au pied, 1 à la cime) et
// la phase de son arbre ; s'y ajoute une phase tirée de l'origine de l'instance
// (arbres proches : une instance par arbre, phase nulle dans le maillage).
// L'uv (uv_a) est celui de la texture. L'arbre penche dans le sens où va
// l'air, d'autant plus que le vent est fort (carré du poids : le tronc reste
// droit), et oscille autour de cette position avec les rafales.
//
// Une carte de feuillage arrive repliée sur son centre et se déplie ici face à qui la regarde, la caméra ou le soleil pour
// son ombre : le houppier est plein sous tous les angles. L'alpha de la couleur porte son demi-côté (`arbres::couleur`).

@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, decompress_vertex};
@else
import bevy_pbr::render::forward_io::{Vertex, decompress_vertex};

// L'heure (s, bornée à une heure) vient du rendu, pas du matériau : un matériau modifié à chaque image fait préparer de
// nouveau tous les arbres qui le portent, ombres comprises.
@if(PREPASS_PIPELINE)
import bevy_render::globals::Globals;
@else
import bevy_pbr::render::mesh_view_bindings::globals;

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

@if(PREPASS_PIPELINE)
@group(0) @binding(1) var<uniform> globals: Globals;

// Les `VertexOutput` de Bevy, mais à la position invariante : la même au bit près dans la prépasse et dans la passe
// principale, qui ne dessine que ce que la prépasse a retenu (`rendu::deja_decoupe`).
@if(PREPASS_PIPELINE)
struct Sortie {
    @invariant @builtin(position) position: vec4<f32>,
    @if(VERTEX_UVS_A)
    @location(0) uv: vec2<f32>,
    @if(VERTEX_UVS_B)
    @location(1) uv_b: vec2<f32>,
    @if(NORMAL_PREPASS_OR_DEFERRED_PREPASS)
    @location(2) world_normal: vec3<f32>,
    @location(4) world_position: vec4<f32>,
    @if(MOTION_VECTOR_PREPASS)
    @location(5) previous_world_position: vec4<f32>,
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    @location(6) unclipped_depth: f32,
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    @location(7) @interpolate(flat) instance_index: u32,
    @if(VERTEX_COLORS)
    @location(8) color: vec4<f32>,
    @if(VISIBILITY_RANGE_DITHER)
    @location(9) @interpolate(flat) visibility_range_dither: i32,
}
@else
struct Sortie {
    @invariant @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @if(VERTEX_UVS_A)
    @location(2) uv: vec2<f32>,
    @if(VERTEX_UVS_B)
    @location(3) uv_b: vec2<f32>,
    @if(VERTEX_COLORS)
    @location(5) color: vec4<f32>,
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    @location(6) @interpolate(flat) instance_index: u32,
    @if(VISIBILITY_RANGE_DITHER)
    @location(7) @interpolate(flat) visibility_range_dither: i32,
}

// xy : vent (m/s, repère du rendu, sens où va l'air) ; z : rafales (m/s) ; w : -.
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> vent: vec4<f32>;

// P-27 : souffle d'une explosion nucléaire. pied : point zéro (xy), âge (z, s), actif (w) ;
// reglage : distance de la dernière ligne (x), durée de la phase négative (y, s), distance sous
// laquelle les arbres restent debout (z, m), échelle des surpressions (w, psi) ; ligne k à
// (k/63)² × reglage.x : arrivée du choc (s), vent de crête (m/s), phase positive (s), et en w le
// vent de retour (m/s, partie entière) plus la surpression de crête (partie décimale, × reglage.w).
struct Souffle {
    pied: vec4<f32>,
    reglage: vec4<f32>,
    table: array<vec4<f32>, 64>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> souffle: Souffle;

// Position d'un sommet de poids `poids` (0 au pied, 1 à la cime) d'un arbre de `hauteur` m et
// de tirage `alea` (0 à 1), au passage du souffle : plié vers l'extérieur par le front, ramené
// vers le point zéro par la phase négative ; abattu selon la tenue de son essence, couché en
// éventail depuis le point zéro. `tenue` : part abattue à surpression nulle et par psi d'un souffle
// qui dure, temps de réponse (s) ; la même loi que le serveur (`beta1_common::arbres`), qui donne
// ensuite les arbres couchés pour de bon.
fn souffle_nucleaire(wp: vec3<f32>, poids: f32, hauteur: f32, alea: f32, tenue: vec3<f32>) -> vec3<f32> {
    if souffle.pied.w < 0.5 || poids <= 0.0 {
        return wp;
    }
    let d = wp.xy - souffle.pied.xy;
    let r = length(d);
    let rmax = souffle.reglage.x;
    if r >= rmax {
        return wp;
    }
    let x = sqrt(r / rmax) * 63.0;
    let k = min(u32(x), 62u);
    let f = x - f32(k);
    let s = mix(souffle.table[k], souffle.table[k + 1u], f);
    let t = souffle.pied.z - s.x;
    if t <= 0.0 {
        return wp;
    }
    let sens = select(vec2(1.0, 0.0), d / r, r > 0.5);
    let zrel = poids * hauteur;
    let wa = souffle.table[k].w;
    let wb = souffle.table[k + 1u].w;
    let psi = mix(fract(wa), fract(wb), f) * souffle.reglage.w;
    let abattus = tenue.x + tenue.y * psi / (1.0 + tenue.z / max(s.z, 0.0001));
    if r >= souffle.reglage.z && alea < abattus {
        // Abattu : bascule en une seconde et demie autour de son pied, cime vers l'extérieur.
        let a = (1.45 + 0.08 * alea) * smoothstep(0.0, 1.2 + alea, t);
        let pied = wp.z - zrel;
        return vec3(wp.xy + sens * zrel * sin(a), pied + zrel * cos(a) + 0.15 * poids);
    }
    var v = 0.0;
    let tau = t / max(s.z, 0.05);
    if tau < 1.0 {
        v = s.y * (1.0 - tau) * exp(-tau);
    } else {
        let tn = (t - s.z) / max(souffle.reglage.y, 0.1);
        if tn < 1.0 {
            v = -mix(floor(wa), floor(wb), f) * sin(3.14159265 * tn);
        }
    }
    let penche = clamp(0.006 * v * abs(v) + 0.02 * v, -0.45 * hauteur, 0.45 * hauteur);
    let dxy = sens * penche * poids * poids;
    return vec3(wp.xy + dxy, wp.z - 0.2 * length(dxy) * poids);
}

// Déplacement d'un sommet de poids `poids` et de phase `phase` (0 à 1).
fn flexion(poids: f32, phase: f32) -> vec3<f32> {
    let v = vent.xy;
    let vitesse = length(v);
    if vitesse < 0.05 || poids <= 0.0 {
        return vec3(0.0);
    }
    let sens = v / vitesse;
    let travers = vec2(-sens.y, sens.x);
    let t = globals.time;
    let p = phase * 6.2831853;
    // Inclinaison moyenne (m à la cime), puis balancement et frémissement.
    let penche = clamp(0.006 * vitesse * vitesse + 0.02 * vitesse, 0.0, 2.5);
    let rafale = clamp((vent.z - vitesse) / max(vitesse, 1.0), 0.0, 1.5);
    let balance = sin(t * (1.1 + 0.4 * phase) + p) * (0.25 + 0.35 * rafale) + 0.15 * sin(t * 0.37 + p * 0.5);
    let fremit = sin(t * 4.3 + p * 3.0) * 0.04 * min(vitesse, 15.0);
    let w = poids * poids;
    let d = sens * penche * w * (1.0 + balance) + travers * fremit * w;
    // La cime descend un peu quand elle penche.
    return vec3(d, -0.2 * length(d) * poids);
}

// Un arbre couché (son axe, `axe`, n'est plus vertical) ne plie plus : 0, sinon 1.
fn debout(axe: vec3<f32>) -> f32 {
    return smoothstep(0.8, 0.95, axe.z / max(length(axe), 0.000001));
}

// Tirage d'un arbre (0 à 1) : son orientation, celle de l'instance (`x`, axe X de sa matrice) ou, fusionné, la phase qui la
// porte (`arbres::alea_souffle`) : stable quand l'origine du rendu est recalée, le même de près et de loin.
fn tirage(phase: f32, x: vec2<f32>) -> f32 {
    let angle = atan2(x.y, x.x);
    return fract(select(fract(phase), fract(angle / 6.2831853 + 1.0), abs(angle) > 1e-5) * 7.31);
}

// Côté d'une carte par rapport au modèle, fait pour des cartes vues de biais.
const CARTE: f32 = 0.85;
// Part de son orientation qu'une carte garde pour elle : elles se croisent, et suivent moins la caméra.
const PENCHE: f32 = 0.55;
// Roulis d'une carte au plus (rad) : sa grappe est peinte la lumière en haut.
const ROULIS: f32 = 0.6;
// Bombé d'une carte : ses bords s'éclairent comme ceux d'une touffe.
const BOMBE: f32 = 0.8;

// Demi-côté apparent d'une carte au moins (rad) : plus petite, elle grandit et ses voisines disparaissent.
const FINESSE: f32 = 0.007;
// Demi-côté d'une carte grandie au plus : par rapport à elle, et à la hauteur de l'arbre.
const GRANDIE: f32 = 1.8;
const GRANDIE_ARBRE: f32 = 0.2;
// La même, pour une lumière, qui ne sait pas d'où l'on regarde.
const GRANDIE_OMBRE: f32 = 1.4;

// Trois tirages (-1 à 1) d'une carte, d'après les bits de son centre : les mêmes dans toutes les passes.
fn tirages(p: vec3<f32>) -> vec3<f32> {
    var v = bitcast<vec3<u32>>(p) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v >> vec3(16u)) / 32768.0 - 1.0;
}

// Ce qui va du centre `c` d'une carte à son coin `coin` (-1 à 1), pour un mètre de demi-côté : dans le plan de la carte, et
// son recul vers le fond. Une lumière voit les cartes reculées, sinon chacune se ferait de l'ombre à elle-même.
fn deplier(c: vec3<f32>, coin: vec2<f32>, t: vec3<f32>) -> mat2x3<f32> {
    let lumiere = view.clip_from_view[3].w == 1.0;
    let face = select(normalize(view.world_position.xyz - c), normalize(view.world_from_view[2].xyz), lumiere);
    let vers = normalize(face + PENCHE * t / max(length(t), 1.0));
    let droite = normalize(cross(view.world_from_view[1].xyz, vers));
    let haut = cross(vers, droite);
    let a = ROULIS * t.x;
    let q = vec2(coin.x * cos(a) - coin.y * sin(a), coin.x * sin(a) + coin.y * cos(a));
    return mat2x3(droite * q.x + haut * q.y, select(vec3(0.0), -face, lumiere));
}

// Demi-côté (m) de la carte de centre `c`, qui en a `demi`, d'un arbre de `hauteur` m : loin, un houppier se couvre d'autant
// moins de cartes qu'elles sont plus grandes. Chacune disparaît à son tour, en rapetissant.
fn elaguer(c: vec3<f32>, demi: f32, hauteur: f32, t: vec3<f32>) -> f32 {
    let lumiere = view.clip_from_view[3].w == 1.0;
    let voulue = select(FINESSE * distance(view.world_position.xyz, c) / demi, GRANDIE_OMBRE, lumiere);
    let taille = clamp(voulue, 1.0, clamp(GRANDIE_ARBRE * hauteur / demi, 1.0, GRANDIE));
    let gardees = 1.0 / (taille * taille);
    return demi * taille * saturate((gardees * 1.15 - fract((t.x + t.y + t.z) * 7.31)) / 0.15);
}

@vertex
fn vertex(vertex_in: Vertex) -> Sortie {
    var out: Sortie;
    let v = decompress_vertex(vertex_in, vertex_in.instance_index);
    let m = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var wp = mesh_functions::mesh_position_local_to_world(m, vec4<f32>(v.position, 1.0));
    // `@if` ne garde que l'instruction qui suit : une seule, sinon la variante
    // sans uv_b (maillage vide) ne compile pas.
@if(VERTEX_UVS_B)
    wp = vec4(wp.xyz + flexion(v.uv_b.x * debout(m[2].xyz), fract(v.uv_b.y + fract(sin(dot(m[3].xy, vec2(12.9898, 78.233))) * 43758.5453))), 1.0);
    // P-27 : hauteur de l'arbre dans la partie entière de la phase (arbres fusionnés), sinon
    // l'échelle verticale de l'instance (modèle de hauteur 1). La tenue de son essence est dans sa
    // couleur (`arbres::couleur`).
@if(VERTEX_UVS_B && VERTEX_COLORS)
    wp = vec4(souffle_nucleaire(wp.xyz, v.uv_b.x * debout(m[2].xyz), max(floor(v.uv_b.y), length(m[2].xyz)), tirage(v.uv_b.y, m[0].xy), v.color.rgb), 1.0);
    // La carte et sa touffe, une fois son centre plié par le vent.
    var touffe = vec3(0.0);
@if(VERTEX_UVS_A && VERTEX_UVS_B && VERTEX_COLORS) {
    let code = u32(v.color.a);
    let hauteur = max(floor(v.uv_b.y), length(m[2].xyz));
    let carte = f32((code >> 7u) & 255u) / 340.0 * hauteur * CARTE;
    let t = tirages(v.position);
    if carte > 0.0 {
        let d = deplier(wp.xyz, vec2(v.uv.x * 2.0 - 1.0, 1.0 - v.uv.y * 2.0), t);
        wp = vec4(wp.xyz + (d[0] + 0.7 * d[1]) * elaguer(wp.xyz, carte, hauteur, t), 1.0);
        touffe = BOMBE * d[0];
    }
    // Pour le fragment : lumière prise par le houppier, tirage de la carte, couche de texture.
    out.color = vec4(f32(code >> 15u) / 31.0, t.y, 0.0, f32(code & 127u) + fract(v.color.a));
}
    out.world_position = wp;
    out.position = position_world_to_clip(wp.xyz);
@if(PREPASS_PIPELINE && UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.unclipped_depth = out.position.z;
    out.position.z = min(out.position.z, 1.0);
}
@if(VERTEX_UVS_A)
    out.uv = v.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vec2(v.uv_b.x, tirage(v.uv_b.y, m[0].xy));
@if(!PREPASS_PIPELINE && VERTEX_NORMALS)
    out.world_normal = normalize(mesh_functions::mesh_normal_local_to_world(v.normal, vertex_in.instance_index) + touffe);
@if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS)
    out.world_normal = normalize(mesh_functions::mesh_normal_local_to_world(v.normal, vertex_in.instance_index) + touffe);
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS)
    out.previous_world_position = wp;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(vertex_in.instance_index, m[3]);
    return out;
}
