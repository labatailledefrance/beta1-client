// Sol du relief (E-01) : chaque case de 2 m a une classe (`sol::classes` :
// prairie, forêt, routes, pavés, roche…) ; on mélange les teintes et les
// grains des quatre cases voisines, en bilinéaire (une transition resserrée
// dessine l'escalier des cases de 2 m le long des côtes). Extension du
// matériau standard : lumière, ombres et brouillard de Bevy.
//
// Le repère (uv) est la position locale dans la tile (m) ; la carte des
// classes a sa ligne 0 au sud, comme l'occupation.
//
// La mer n'est pas ici : elle a sa surface (`mer.wesl`), que ce sol perce. Une case de mer en est le fond : du sable à
// plat, de la roche dès qu'il penche ; ce qui vient d'en sortir est mouillé. L'eau douce, elle, est peinte, et
// seulement à plat : sur une pente, ce serait sa berge.
//
// Opacité du sommet : ce qu'il reste du sol d'avant ; 0, la terre nue d'un cratère (B-05).
//
// Trace d'un éclair (G-05) : part de roussi de chaque case, ombres des bâtiments comprises (`point_zero`).
//
// Une matière (`matieres.wesl`) se répète tous les 2 à 5 m : chaque plage de sol la lit décalée au hasard, et ses motifs
// ne s'alignent pas en grille sur une prairie. Entre deux classes, la limite ondule : elle ne suit pas les cases.
//
// Relief de 1 m (B-01) : de près, les pentes qu'il ajoute au maillage de 4 m gravent la normale (`relief_fin`).
//
// Effets (`effets.wesl`, `eau.wesl`) : grandes plages d'une teinte, relief et rugosité des matières, vagues.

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
    effets::{bruit_du_monde, montrer_unie, nuance, relief},
    matieres::{ECHELLES, Texel, dessin, habiller, lire, poser},
    eau::mouiller,
    houle::{Surface, niveau_de_la_mer},
};

// x : 1 si un éclair a marqué la tile ; y : classe de la mer.
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> reglage: vec4<f32>;
// Par classe : teinte linéaire, force du dessin (0 : un aplat).
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> teintes: array<vec4<f32>, 16>;
// Par classe : couche de la matière, rugosité d'un aplat, 1 si ses motifs sont appareillés (des pavés).
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> couches: array<vec4<f32>, 16>;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var classes: texture_2d<u32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var trace: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var echantillon_trace: sampler;
// x : pente (m par m) d'un texel plein, 0 sans la carte ; y, z : distances où la gravure s'efface, puis disparaît.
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

// La matière d'une classe au point `p` (m), de dérivées `dx` et `dy` ; le haut de l'image va au nord, ou vers le
// haut d'une falaise. D'une plage à l'autre, les deux dessins se fondent là où ils se ressemblent ; un seul relief se lit, celui du plus visible.
fn matiere(k: u32, p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> Texel {
    let t = teintes[k];
    if t.a <= 0.0 { return Texel(t.rgb, vec2(0.0), couches[k].y, 1.0); }
    let couche = u32(couches[k].x);
    let e = vec2(1.0, -1.0) / ECHELLES[couche];
    // Des pavés décalés d'une plage à l'autre ne se raccorderaient pas.
    if couches[k].z > 0.0 {
        var m = lire(couche, p * e, dx * e, dy * e);
        m.couleur = t.rgb * mix(vec3(1.0), m.couleur, t.a);
        return m;
    }
    let plage = bruit(p * abs(e) / PLAGE) * DECALAGES;
    let a = p * e + decalage(floor(plage));
    let b = p * e + decalage(floor(plage) + 1.0);
    let ca = dessin(couche, a, dx * e, dy * e);
    let cb = dessin(couche, b, dx * e, dy * e);
    let fondu = smoothstep(0.35, 0.65, fract(plage) - 0.12 * dot(ca - cb, vec3(1.0)));
    let c = t.rgb * mix(vec3(1.0), mix(ca, cb, fondu), t.a);
    var m = habiller(c, couche, select(a, b, fondu > 0.5), dx * e, dy * e);
    m.relief *= abs(2.0 * fondu - 1.0);
    return m;
}

// Où une plage de rang `rang` lit sa matière.
fn decalage(rang: f32) -> vec2<f32> {
    return vec2(tirage(vec2(rang, 3.0)), tirage(vec2(rang, 7.0)));
}

// Un point du sol : sa matière, et la bosse de son relief dans le repère du monde.
struct Sol {
    m: Texel,
    bosse: vec3<f32>,
}

fn a_plat(m: Texel) -> Sol {
    return Sol(m, vec3(m.relief, 0.0));
}

fn ajouter(a: Sol, b: Sol, wa: f32, wb: f32) -> Sol {
    let m = Texel(
        a.m.couleur * wa + b.m.couleur * wb,
        a.m.relief * wa + b.m.relief * wb,
        a.m.rugosite * wa + b.m.rugosite * wb,
        a.m.creux * wa + b.m.creux * wb,
    );
    return Sol(m, a.bosse * wa + b.bosse * wb);
}

// La roche au point `p` (m, altitude comprise) d'une pente de normale `n`, lue par ses trois faces : vue d'en haut
// seulement, elle s'étirerait en longues rayures sur une falaise.
fn roche(p: vec3<f32>, n: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> Sol {
    let q = pow(abs(n), vec3(4.0));
    let w = q / (q.x + q.y + q.z);
    let dessus = a_plat(matiere(ROCHE, p.xy, dx.xy, dy.xy));
    let mx = matiere(ROCHE, p.yz, dx.yz, dy.yz);
    let my = matiere(ROCHE, p.xz, dx.xz, dy.xz);
    let faces = ajouter(Sol(mx, vec3(0.0, mx.relief)), Sol(my, vec3(my.relief.x, 0.0, my.relief.y)), w.x, w.y);
    return ajouter(dessus, faces, w.z, 1.0);
}

// Normale `n` du sol au point `p` (m), gravée du relief de 1 m, vue à la distance `d` (m) ; `part` : ce qu'il reste
// du sol d'avant.
fn graver(n: vec3<f32>, p: vec2<f32>, d: f32, part: f32) -> vec3<f32> {
    let pente = textureSample(pentes, echantillon_pentes, (p + vec2(500.0)) / 1000.0).rg * fin.x;
    let force = part * (1.0 - smoothstep(fin.y, fin.z, d));
    return normalize(vec3(n.xy / max(n.z, 0.05) - pente * force, 1.0));
}

// Part de la classe `c` parmi les quatre cases `k`, de poids `w`.
fn part_de(w: vec4<f32>, k: vec4<u32>, c: u32) -> f32 {
    return dot(w, select(vec4(0.0), vec4(1.0), k == vec4(c)));
}

// Sol uni : la teinte des quatre cases voisines, la roche des fortes pentes, la terre des cratères et les traces d'un éclair.
@if(UNIES)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let g = (in.uv + vec2(500.0)) / 2.0 - vec2(0.5);
    let i = vec2<i32>(floor(g));
    let f = fract(g);
    let sud = mix(teintes[classe(i)].rgb, teintes[classe(i + vec2(1, 0))].rgb, f.x);
    let nord = mix(teintes[classe(i + vec2(0, 1))].rgb, teintes[classe(i + vec2(1, 1))].rgb, f.x);
    let n = normalize(in.world_normal);
    var c = mix(teintes[ROCHE].rgb, mix(sud, nord, f.y), smoothstep(0.55, 0.75, n.z));
    c = mix(teintes[TERRE].rgb * 0.6, c, in.color.a);
    if reglage.x > 0.0 {
        let part = textureSampleLevel(trace, echantillon_trace, (in.uv + vec2(500.0)) / 1000.0, 0.0).r;
        c = mix(c, c * 0.12 + teintes[TERRE].rgb * vec3(0.24, 0.17, 0.13), part);
    }
    var out: FragmentOutput;
    out.color = montrer_unie(c, n, in.world_position, in.position);
    return out;
}

@if(!UNIES)
@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let p = in.uv;
    // Centres des cases : (i + 0,5) × 2 m - 500 m. La limite entre deux classes ondule d'un demi-mètre.
    // Le repère du rendu a son origine au centre d'une tile : ondes et matières se raccordent d'une tile à l'autre.
    let q = in.world_position.xyz;
    let m2 = q.xy;
    let onde = vec2(bruit(m2 * 0.8), bruit(m2 * 0.8 + 37.0)) + 0.4 * vec2(bruit(m2 * 3.1), bruit(m2 * 3.1 + 53.0)) - 0.7;
    let g = (p + vec2(500.0)) / 2.0 - vec2(0.5) + 0.45 * onde;
    let i = vec2<i32>(floor(g));
    let f = fract(g);
    // Dérivées hors de toute branche (contrôle uniforme) ; loin d'une limite, les quatre cases n'ont qu'une classe à lire.
    let dq_x = dpdx(q);
    let dq_y = dpdy(q);
    let dx = dq_x.xy;
    let dy = dq_y.xy;
    let k = vec4(classe(i), classe(i + vec2(1, 0)), classe(i + vec2(0, 1)), classe(i + vec2(1, 1)));
    let c00 = a_plat(matiere(k.x, m2, dx, dy));
    var c10 = c00;
    if k.y != k.x { c10 = a_plat(matiere(k.y, m2, dx, dy)); }
    var c01 = c00;
    if k.z != k.x { c01 = a_plat(matiere(k.z, m2, dx, dy)); }
    var c11 = c00;
    if k.w != k.x { c11 = a_plat(matiere(k.w, m2, dx, dy)); }
    let mer = u32(reglage.y);
    // Poids bilinéaires des quatre cases, et part de la mer.
    // L'herbe et la terre gagnent d'abord les joints des pavés : à la limite, le plus haut l'emporte.
    let haut = exp(4.0 * vec4(c00.m.creux, c10.m.creux, c01.m.creux, c11.m.creux));
    var w = vec4((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y) * haut;
    w /= dot(w, vec4(1.0));
    var sol = ajouter(ajouter(c00, c10, w.x, w.y), ajouter(c01, c11, w.z, w.w), 1.0, 1.0);
    let monde = in.world_position.xyz;
    let n = normalize(in.world_normal);
    // L'eau douce tient à plat ; ce qui penche est sa berge.
    let douce = part_de(w, k, EAU);
    let mouille = douce * smoothstep(0.90, 0.97, n.z);
    if douce > mouille { sol = ajouter(sol, a_plat(matiere(TERRE, m2, dx, dy)), 1.0 - douce + mouille, douce - mouille); }
    // Roche des fortes pentes, selon l'inclinaison (normale), continue. L'estran et le fond de la mer en sont faits dès qu'ils
    // penchent d'un dixième environ, et là où ils dépassent les plus hautes eaux : une plage est presque plate.
    let marin = part_de(w, k, mer);
    let inegal = 1.0 - n.z + 0.012 * (bruit_du_monde(m2, 20.0, 15) + 0.5 * bruit_du_monde(m2, 5.0, 16) - 0.75);
    let recif = (marin + part_de(w, k, SABLE)) * max(smoothstep(0.004, 0.02, inegal), smoothstep(4.0, 6.0, monde.z));
    let pente = max(1.0 - smoothstep(0.55, 0.75, n.z), recif);
    if pente > 0.0 { sol = ajouter(sol, roche(q, n, dq_x, dq_y), 1.0 - pente, pente); }
    // Ce que la mer vient de découvrir, ou qu'elle éclabousse.
    let greve = marin + part_de(w, k, SABLE) + part_de(w, k, ROCHE);
    let humide = greve * (1.0 - smoothstep(0.1, 0.7, monde.z - niveau_de_la_mer()));
    sol.m.couleur *= 1.0 - 0.4 * humide;
    sol.m.rugosite *= 1.0 - 0.45 * humide;
    // Roussi : la végétation partie en cendre, la terre cuite dessous.
    let part = textureSample(trace, echantillon_trace, (p + vec2(500.0)) / 1000.0).r * reglage.x;
    // Terre retournée, plus sombre que celle d'un chemin.
    var terre_nue = c00;
    if part > 0.0 || in.color.a < 1.0 { terre_nue = a_plat(matiere(TERRE, m2, dx, dy)); }
    let reste = in.color.a;
    let intact = mix(terre_nue.m.couleur * 0.6, sol.m.couleur * nuance(monde.xy, 1.0 - 0.6 * mouille), reste);
    let c = mix(intact, intact * 0.12 + terre_nue.m.couleur * vec3(0.24, 0.17, 0.13), part);
    pbr_input.material.base_color = vec4(c, 1.0);
    pbr_input.N = graver(pbr_input.N, p, distance(view.world_position, monde), in.color.a);
    let bosse = mix(terre_nue.bosse, sol.bosse, reste) * (1.0 - mouille) * relief();
    pbr_input.N = normalize(pbr_input.N + bosse);
    poser(&pbr_input, mix(1.0, sol.m.rugosite, min(1.0 - part, reste)), mix(terre_nue.m.creux, sol.m.creux, reste));
    _ = mouiller(&pbr_input, monde.xy, max(length(dx), length(dy)), mouille, Surface(vec2(0.0), 0.0, 0.0), 0.0, 0.4);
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
    return out;
}
