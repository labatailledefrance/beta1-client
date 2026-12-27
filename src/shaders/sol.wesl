// Sol du relief (E-01) : chaque case de 2 m a une classe (`sol::classes` :
// prairie, forêt, routes, pavés, roche…) ; on mélange les teintes et les
// grains des quatre cases voisines, en bilinéaire (une transition resserrée
// dessine l'escalier des cases de 2 m le long des côtes). Extension du
// matériau standard : lumière, ombres et brouillard de Bevy.
//
// Le repère (uv) est la position locale dans la tile (m) ; la carte des
// classes a sa ligne 0 au sud, comme l'occupation.
//
// Bord de l'eau d'une tile côtière : là où la mer touche la terre, l'eau va
// jusqu'où le relief passe sous la marée (courbe de niveau), au lieu de suivre
// l'escalier des cases de 2 m.
//
// Opacité du sommet : ce qu'il reste du sol d'avant ; 0, la terre nue d'un cratère (B-05).
//
// Trace d'un éclair (G-05) : part de roussi de chaque case, ombres des bâtiments comprises (`point_zero`).
//
// Un grain se répète tous les 2 à 12 m : chaque plage de sol le lit décalé au hasard, et ses motifs ne s'alignent pas
// en grille sur une prairie.
//
// Relief de 1 m (B-01) : de près, les pentes qu'il ajoute au maillage de 4 m gravent la normale (`relief_fin`).
//
// Effets (`effets.wesl`, `eau.wesl`) : grandes plages d'une teinte, grain en creux et en bosses, rugosité par classe,
// vagues, et le fond de l'eau peu profonde.

import bevy_pbr::render::{
    mesh_view_bindings::view,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    deferred::functions::deferred_output,
};
@else
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};
import beta1_client::shaders::{
    effets::{LUMINANCE, bosseler, nuance, polir},
    eau::{fond, mouiller, refleter, transparence},
};

// x : 1 si un éclair a marqué la tile ; y : classe de la mer ; z : force du grain (0 sans le tableau) ;
// w : niveau de l'eau (m), marée sur une tile côtière, sinon très bas.
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> reglage: vec4<f32>;
// Par classe : teinte linéaire, force du grain.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> teintes: array<vec4<f32>, 16>;
// Par classe : couche du grain, répétition (m), rugosité, hauteur (m) de ce que le grain dessine.
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> couches: array<vec4<f32>, 16>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var classes: texture_2d<u32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var grain: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var echantillon: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var trace: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var echantillon_trace: sampler;
// x : pente (m par m) d'un texel plein, 0 sans la carte ; y, z : distances où la gravure s'efface, puis disparaît ;
// w : altitude (m) du plancher de la mer des tiles, qui ne dit rien de sa profondeur.
@group(constants::MATERIAL_BIND_GROUP) @binding(108) var<uniform> fin: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(109) var pentes: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(110) var echantillon_pentes: sampler;

fn classe(i: vec2<i32>) -> u32 {
    return min(textureLoad(classes, clamp(i, vec2(0), vec2(499)), 0).r, 15u);
}

// Classes que le shader pose lui-même (`sol::classe`).
const SABLE: u32 = 4u;
const ROCHE: u32 = 5u;
const TERRE: u32 = 8u;
const EAU: u32 = 10u;

// Taille d'une plage où le grain garde son décalage, en répétitions, et nombre de décalages.
const PLAGE: f32 = 2.0;
const DECALAGES: f32 = 8.0;

// Tirage de 0 à 1 du nœud `n`.
fn tirage(n: vec2<f32>) -> f32 {
    return fract(sin(dot(n, vec2(127.1, 311.7))) * 43758.547);
}

// Bruit lisse de 0 à 1, un nœud par unité.
fn bruit(p: vec2<f32>) -> f32 {
    let n = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let bas = mix(tirage(n), tirage(n + vec2(1.0, 0.0)), u.x);
    let haut = mix(tirage(n + vec2(0.0, 1.0)), tirage(n + vec2(1.0, 1.0)), u.x);
    return mix(bas, haut, u.y);
}

// Le grain `c` (couche, répétition), lu au point `p` (m) avec le décalage de rang `rang`. Dérivées données : on le lit
// dans une branche.
fn texel(c: vec4<f32>, p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, rang: f32) -> vec3<f32> {
    let decalage = vec2(tirage(vec2(rang, 3.0)), tirage(vec2(rang, 7.0)));
    return textureSampleGrad(grain, echantillon, p / c.y + decalage, i32(c.x), dx / c.y, dy / c.y).rgb;
}

// Teinte et grain d'une classe au point `p` (m), de dérivées `dx` et `dy`, et la hauteur (m) de son grain ;
// texel ≈ 0,4 × (texel / moyenne). D'une plage à l'autre, les deux grains se fondent là où ils se ressemblent.
fn couleur(k: u32, p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    let t = teintes[k];
    let c = couches[k];
    let plage = bruit(p / (c.y * PLAGE)) * DECALAGES;
    let a = texel(c, p, dx, dy, floor(plage));
    let b = texel(c, p, dx, dy, floor(plage) + 1.0);
    let fondu = smoothstep(0.2, 0.8, fract(plage) - 0.1 * dot(a - b, vec3(1.0)));
    let motif = mix(a, b, fondu) / 0.4;
    return vec4(t.rgb * mix(vec3(1.0), motif, t.a * reglage.z), dot(motif, LUMINANCE) * c.w * reglage.z);
}

// La roche au point `p` (m, altitude comprise) d'une pente de normale `n`, lue par ses trois faces : vue d'en haut
// seulement, elle s'étirerait en longues rayures sur une falaise.
fn roche(p: vec3<f32>, n: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> vec4<f32> {
    let w = pow(abs(n), vec3(4.0));
    let dessus = couleur(ROCHE, p.xy, dx.xy, dy.xy) * w.z;
    let est = couleur(ROCHE, p.yz, dx.yz, dy.yz) * w.x;
    let nord = couleur(ROCHE, p.xz, dx.xz, dy.xz) * w.y;
    return (dessus + est + nord) / (w.x + w.y + w.z);
}

// Normale `n` du sol au point `p` (m), gravée du relief de 1 m, vue à la distance `d` (m) ; `part` : ce qu'il reste
// du sol d'avant.
fn graver(n: vec3<f32>, p: vec2<f32>, d: f32, part: f32) -> vec3<f32> {
    let pente = textureSample(pentes, echantillon_pentes, (p + vec2(500.0)) / 1000.0).rg * fin.x;
    let force = part * (1.0 - smoothstep(fin.y, fin.z, d));
    return normalize(vec3(n.xy / max(n.z, 0.05) - pente * force, 1.0));
}

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.uv;
    // Centres des cases : (i + 0,5) × 2 m - 500 m.
    let g = (p + vec2(500.0)) / 2.0 - vec2(0.5);
    let i = vec2<i32>(floor(g));
    let f = fract(g);
    // Dérivées hors de toute branche (contrôle uniforme) ; loin d'une limite, les quatre cases n'ont qu'une classe à lire.
    let q = vec3(p, in.world_position.z);
    let dq_x = dpdx(q);
    let dq_y = dpdy(q);
    let dx = dq_x.xy;
    let dy = dq_y.xy;
    let k = vec4(classe(i), classe(i + vec2(1, 0)), classe(i + vec2(0, 1)), classe(i + vec2(1, 1)));
    let c00 = couleur(k.x, p, dx, dy);
    var c10 = c00;
    if k.y != k.x { c10 = couleur(k.y, p, dx, dy); }
    var c01 = c00;
    if k.z != k.x { c01 = couleur(k.z, p, dx, dy); }
    var c11 = c00;
    if k.w != k.x { c11 = couleur(k.w, p, dx, dy); }
    let mer = u32(reglage.y);
    // Poids bilinéaires des quatre cases, et part de la mer.
    let w = vec4((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y);
    let m = select(vec4(0.0), vec4(1.0), k == vec4(mer));
    let wm = dot(w, m);
    let bilin = c00 * w.x + c10 * w.y + c01 * w.z + c11 * w.w;
    // Bord de l'eau : la terre (cases qui ne sont pas de la mer) jusqu'au niveau de l'eau.
    let wt = w * (vec4(1.0) - m);
    let terre = (c00 * wt.x + c10 * wt.y + c01 * wt.z + c11 * wt.w) / max(dot(wt, vec4(1.0)), 1e-4);
    let eau = 1.0 - smoothstep(reglage.w - 0.04, reglage.w + 0.04, in.world_position.z);
    let bord = select(0.0, 1.0, reglage.w > -1000.0 && wm > 0.0 && wm < 1.0);
    var sol = bilin;
    if bord > 0.0 { sol = mix(terre, couleur(mer, p, dx, dy), eau); }
    let salee = select(wm, eau, bord > 0.0);
    // Peu profonde, la mer laisse voir son fond.
    let monde = in.world_position.xyz;
    let profondeur = reglage.w - monde.z;
    var vu = 0.0;
    if reglage.w > -1000.0 { vu = salee * smoothstep(fin.w + 0.05, fin.w + 0.5, monde.z) * transparence(profondeur); }
    if vu > 0.0 { sol = mix(sol, vec4(fond(couleur(SABLE, p, dx, dy).rgb, monde.xy, profondeur), 0.0), vu); }
    let mouille = saturate(salee + dot(w, select(vec4(0.0), vec4(1.0), k == vec4(EAU))));
    var rugosite = dot(w, vec4(couches[k.x].z, couches[k.y].z, couches[k.z].z, couches[k.w].z));
    // Roche des fortes pentes : selon l'inclinaison (normale), continue.
    let n = normalize(in.world_normal);
    let pente = 1.0 - smoothstep(0.55, 0.75, n.z);
    if pente > 0.0 { sol = mix(sol, roche(q, n, dq_x, dq_y), pente); }
    rugosite = mix(rugosite, couches[ROCHE].z, pente);
    // Roussi : la végétation partie en cendre, la terre cuite dessous.
    let part = textureSample(trace, echantillon_trace, (p + vec2(500.0)) / 1000.0).r * reglage.x;
    // Terre retournée, plus sombre que celle d'un chemin.
    var terre_nue = vec4(0.0);
    if part > 0.0 || in.color.a < 1.0 { terre_nue = couleur(TERRE, p, dx, dy); }
    let intact = mix(sol.rgb * nuance(monde.xy, 1.0 - 0.6 * mouille), terre_nue.rgb * 0.6, 1.0 - in.color.a);
    let c = mix(intact, intact * 0.12 + terre_nue.rgb * vec3(0.24, 0.17, 0.13), part);
    pbr_input.material.base_color = vec4(c, 1.0);
    pbr_input.N = graver(pbr_input.N, p, distance(view.world_position, monde), in.color.a);
    let hauteur = mix(sol.a, terre_nue.a, 1.0 - in.color.a) * (1.0 - mouille);
    pbr_input.N = bosseler(pbr_input.N, monde, hauteur);
    polir(&pbr_input, mix(rugosite, 1.0, max(part, 1.0 - in.color.a)), 1.0);
    mouiller(&pbr_input, monde.xy, max(length(dx), length(dy)), mouille * (1.0 - pente));
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color
    );
@if(PREPASS_PIPELINE)
    let out = deferred_output(in, pbr_input);
@if(!PREPASS_PIPELINE)
    var out: FragmentOutput;
@if(!PREPASS_PIPELINE)
    out.color = apply_pbr_lighting(pbr_input);
@if(!PREPASS_PIPELINE)
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
@if(!PREPASS_PIPELINE)
    out.color = vec4(refleter(out.color.rgb, pbr_input, echantillon, salee * (1.0 - vu) * (1.0 - pente)), out.color.a);
    return out;
}
