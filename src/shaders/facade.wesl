// Façades des bâtiments (B-02) : fenêtres, portes et vitrines dessinées ici,
// sans géométrie ni texture par bâtiment. Extension du matériau standard :
// seule la couleur de base change, la lumière, les ombres et le brouillard
// restent ceux de Bevy.
//
// Chaque mur porte un repère (uv) : x en travées (nombre entier par mur),
// y en niveaux de 3 m depuis le rez-de-chaussée ; et un code (uv_b) : graine
// du bâtiment et drapeaux, cellule de la porte et gouttière (`batiments::facade`),
// petits entiers arrondis ici (interpolés, ils dérivent un peu).
// La façade est découpée en cases (une travée × un niveau) ; la graine et le
// rang de la cellule tirent la forme et l'état de la fenêtre, toujours les mêmes.
// De loin, quand une cellule tient en quelques pixels, la façade se fond vers sa
// teinte moyenne (sinon, moiré).

import bevy_pbr::render::{
    mesh_functions,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
    mesh_view_bindings::view,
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
import beta1_client::shaders::effets::{LUMINANCE, bosseler, polir};

// Paramètres du style régional (un matériau par style, `rendu::Facade`).
// x, y : début et fin du fondu (taille d'une cellule à l'écran, en pixels).
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> reglage: vec4<f32>;
// Parts : volets fermés, vitres brisées, fenêtres murées, bâtiments à balcons filants.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> parts: vec4<f32>;
// x, y : largeur et hauteur moyennes d'une fenêtre (part de la cellule) ; z : couleurs de volets ;
// w : part des pièces allumées la nuit.
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> fenetre: vec4<f32>;
// Couleurs des volets (linéaires).
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> volets: array<vec4<f32>, 4>;
// Grain des matériaux (`batiments.p24t`) : texel ≈ 0,4 × (texel / moyenne) ;
// reglage.z = 1 s'il est chargé, reglage.w = largeur d'une travée (m).
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var grain: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var echantillon: sampler;

// Taille réelle (m) d'une répétition de chaque couche du grain : pierre, meulière,
// enduit, briques, bois, tuiles, ardoises, tôle, béton.
var<private> ECHELLES: array<f32, 9> = array<f32, 9>(2.5, 2.5, 2.2, 3.0, 2.0, 2.5, 2.5, 1.2, 4.0);

// Rugosité des mêmes matériaux.
var<private> RUGOSITES: array<f32, 9> = array<f32, 9>(0.9, 0.9, 0.92, 0.9, 0.8, 0.85, 0.6, 0.5, 0.88);
// Hauteur (m) de ce que dessine leur grain : joints, tuiles, planches.
const CREUX: f32 = 0.012;

const FENETRES: u32 = 1u;
const COMMERCE: u32 = 2u;
const PORTE: u32 = 4u;
// Vitres soufflées (P-27) : toutes les fenêtres et vitrines brisées.
const BRISEES: u32 = 8u;

// Lumière d'une pièce, la nuit (G-04) ; force pleine de l'étiquette du maillage (`rendu::FORCE_MAX`).
const LAMPE: vec3<f32> = vec3(0.95, 0.60, 0.26);
const FORCE_MAX: f32 = 15.0;

// Ce que montre un point de façade : couleur, part de verre (rugosité), lumière des pièces.
struct Point {
    couleur: vec3<f32>,
    verre: f32,
    lampe: vec3<f32>,
};

// Hachage entier (PCG) : même tirage sur toutes les machines.
fn hache(x: u32) -> u32 {
    let v = x * 747796405u + 2891336453u;
    let w = ((v >> ((v >> 28u) + 4u)) ^ v) * 277803737u;
    return (w >> 22u) ^ w;
}

// Tirage dans [0, 1[ pour une graine et une cellule.
fn tirage(graine: u32, i: i32, j: i32, k: u32) -> f32 {
    let h = hache(graine ^ hache((bitcast<u32>(i) * 73856093u) ^ (bitcast<u32>(j) * 19349663u) ^ (k * 83492791u)));
    return f32(h & 0xFFFFu) / 65536.0;
}

// 1 dans le rectangle [a, b] de la cellule, 0 dehors ; bords adoucis sur `aa`.
fn rect(f: vec2<f32>, a: vec2<f32>, b: vec2<f32>, aa: vec2<f32>) -> f32 {
    let dedans = smoothstep(a - aa, a + aa, f) * (vec2(1.0) - smoothstep(b - aa, b + aa, f));
    return dedans.x * dedans.y;
}

// Couleur de la façade au point `uv` ; `d` : fwidth(uv), calculé hors des
// branches (dérivées en contrôle uniforme).
fn facade(uv: vec2<f32>, d: vec2<f32>, graine: u32, drapeaux: u32, y: u32, mur: vec3<f32>) -> Point {
    let porte = i32(y & 255u);
    let niveaux = f32(y >> 8u) * 0.5;
    let cellule = vec2<i32>(floor(uv));
    let f = fract(uv);
    let aa = max(d * 0.75, vec2(1e-4));
    let verre = vec3(0.025, 0.03, 0.04);
    let cadre = mur * 1.22 + vec3(0.02);
    var c = mur;
    var part_verre = 0.0;
    var lampe = vec3(0.0);
    // Soubassement plus sombre.
    c = mix(c, mur * 0.72, 1.0 - smoothstep(0.2 - aa.y, 0.2 + aa.y, uv.y));
    // Pas de fenêtre sous le sol, ni au-dessus de la gouttière (pignons).
    let haut = f32(cellule.y + 1) <= niveaux + 0.15;
    if cellule.y >= 0 && haut {
        let r = tirage(graine, cellule.x, cellule.y, 1u);
        // Une pièce allumée luit derrière sa vitre, plus ou moins.
        let allumee = step(tirage(graine, cellule.x, cellule.y, 7u), fenetre.w);
        lampe = LAMPE * allumee * (0.55 + 0.45 * tirage(graine, cellule.x, cellule.y, 8u));
        if cellule.y == 0 && (drapeaux & PORTE) != 0u && cellule.x == porte {
            // Porte : bois sombre, encadrement.
            let p = rect(f, vec2(0.32, 0.0), vec2(0.68, 0.72), aa);
            let e = rect(f, vec2(0.28, 0.0), vec2(0.72, 0.76), aa);
            c = mix(c, cadre, e);
            c = mix(c, vec3(0.06, 0.04, 0.03) + mur * 0.15, p);
        } else if cellule.y == 0 && (drapeaux & COMMERCE) != 0u {
            // Vitrine : large baie, rideau de fer baissé une fois sur trois.
            let v = rect(f, vec2(0.08, 0.06), vec2(0.92, 0.78), aa);
            let e = rect(f, vec2(0.05, 0.03), vec2(0.95, 0.82), aa);
            c = mix(c, cadre * 0.8, e);
            if (drapeaux & BRISEES) != 0u {
                // Vitrine soufflée : trou noir, éclats restés dans le bas.
                let eclats = 1.0 - smoothstep(0.12 - aa.y, 0.12 + aa.y, f.y - 0.05 * sin(f.x * 37.0));
                c = mix(c, mix(vec3(0.01), verre * 3.0, eclats), v);
            } else if r < 0.33 {
                // Rideau de fer gris, coffre plus sombre en haut.
                let coffre = rect(f, vec2(0.08, 0.68), vec2(0.92, 0.78), aa);
                c = mix(c, mix(vec3(0.32, 0.33, 0.34), vec3(0.2, 0.2, 0.21), coffre), v);
            } else {
                c = mix(c, verre, v);
                part_verre = v;
            }
        } else {
            // Fenêtre : taille du style, variée par bâtiment ; état propre à la cellule.
            let lg = clamp(fenetre.x + 0.12 * (tirage(graine, 0, 0, 2u) - 0.5), 0.12, 0.84);
            let ht = clamp(fenetre.y + 0.12 * (tirage(graine, 0, 0, 3u) - 0.5), 0.18, 0.7);
            // Couleur des volets du bâtiment, parmi celles du style.
            let k = min(u32(tirage(graine, 0, 0, 4u) * fenetre.z), 3u);
            let teinte_volet = volets[k].rgb;
            // Balcon filant : au deuxième et au dernier étage des bâtiments qui en ont.
            let dernier = i32(floor(niveaux + 0.15)) - 1;
            let balcon = tirage(graine, 0, 0, 5u) < parts.w && cellule.y >= 2 && (cellule.y == 2 || cellule.y == dernier);
            let a = vec2(0.5 - lg * 0.5, 0.22);
            let b = vec2(0.5 + lg * 0.5, 0.22 + ht);
            let fen = rect(f, a, b, aa);
            let encadre = rect(f, a - vec2(0.04), b + vec2(0.04, 0.04), aa);
            let appui = rect(f, vec2(a.x - 0.06, a.y - 0.06), vec2(b.x + 0.06, a.y - 0.01), aa);
            c = mix(c, cadre, max(encadre, appui));
            if (drapeaux & BRISEES) != 0u {
                // Soufflée : trou noir, un éclat resté dans un coin, tiré par cellule.
                let g = (f - a) / (b - a);
                let coin = select(g.x, 1.0 - g.x, r < 0.5);
                let eclat = 1.0 - smoothstep(0.25 - aa.x * 3.0, 0.25 + aa.x * 3.0, coin + (1.0 - g.y) * 0.8);
                c = mix(c, mix(vec3(0.006), verre * 3.0, eclat * step(0.4, r)), fen);
            } else if r < parts.x {
                // Volets fermés : deux battants, le second un peu plus sombre.
                let battant = smoothstep(0.5 - aa.x, 0.5 + aa.x, f.x);
                c = mix(c, teinte_volet * (1.0 - 0.12 * battant), fen);
            } else if r < parts.x + parts.y {
                // Vitre brisée : trou noir, un éclat de verre resté dans un coin.
                let g = (f - a) / (b - a);
                let eclat = 1.0 - smoothstep(0.3 - aa.x * 3.0, 0.3 + aa.x * 3.0, g.x + (1.0 - g.y) * 0.8);
                c = mix(c, mix(vec3(0.008), verre * 3.0, eclat), fen);
            } else if r < parts.x + parts.y + parts.z {
                // Fenêtre murée : parpaings gris.
                c = mix(c, vec3(0.36, 0.36, 0.34), fen);
            } else {
                // Vitre, croisée au milieu.
                let croisee = max(rect(f, vec2(0.49, a.y), vec2(0.51, b.y), aa), rect(f, vec2(a.x, 0.22 + ht * 0.62), vec2(b.x, 0.24 + ht * 0.62), aa));
                c = mix(c, mix(verre, cadre, croisee), fen);
                part_verre = fen * (1.0 - croisee);
                // Volets ouverts, rabattus de part et d'autre (sept bâtiments sur dix en ont).
                if tirage(graine, 0, 0, 6u) < 0.7 {
                    let lv = min(lg * 0.5, a.x - 0.03);
                    let ouverts = max(rect(f, vec2(a.x - 0.03 - lv, a.y), vec2(a.x - 0.03, b.y), aa), rect(f, vec2(b.x + 0.03, a.y), vec2(b.x + 0.03 + lv, b.y), aa));
                    c = mix(c, teinte_volet * 0.95, ouverts);
                }
            }
            if balcon {
                // Dalle claire et garde-corps sombre sur toute la largeur.
                let dalle = rect(f, vec2(-1.0, 0.16), vec2(2.0, 0.2), aa);
                let garde = rect(f, vec2(-1.0, 0.2), vec2(2.0, 0.36), aa);
                c = mix(c, vec3(0.05, 0.05, 0.055), garde * 0.85);
                c = mix(c, cadre, dalle);
            }
        }
    }
    // Fondu vers la teinte moyenne quand une cellule devient trop petite à l'écran.
    let pixels = 1.0 / max(max(d.x, d.y), 1e-5);
    let fondu = smoothstep(reglage.x, reglage.y, pixels);
    let moyenne = mur * 0.78;
    // De loin, la lumière des pièces allumées se répand sur tout le mur : un cinquième en est vitré.
    let lointaine = LAMPE * fenetre.w * select(0.0, 0.2, cellule.y >= 0 && haut && (drapeaux & BRISEES) == 0u);
    return Point(mix(moyenne, c, fondu), part_verre * fondu, mix(lointaine, lampe * part_verre, fondu));
}

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let d = fwidth(in.uv);
    // Grain : couche et genre (mur, toit) dans l'alpha de la couleur du sommet
    // (`grain::alpha`) ; repère en mètres : travées et niveaux sur un mur, la
    // tile sur un toit. Échantillonné hors de toute branche (dérivées).
    let code = u32(floor(in.color.a * 32.0));
    let couche = code & 15u;
    let toit = code >= 16u;
    let metres = select(vec2(in.uv.x * reglage.w, in.uv.y * 3.0), in.uv, toit);
    let texel = textureSample(grain, echantillon, metres / ECHELLES[min(couche, 8u)], couche).rgb / 0.4;
    let teinte = pbr_input.material.base_color.rgb * mix(vec3(1.0), texel, reglage.z * 0.85);
    pbr_input.material.base_color = vec4(teinte, 1.0);
    let motif = mix(1.0, dot(texel, LUMINANCE), reglage.z);
    let creusee = bosseler(pbr_input.N, in.world_position.xyz, motif * CREUX);
    var verre = 0.0;
    let x = u32(round(in.uv_b.x));
    let y = u32(round(in.uv_b.y));
    let drapeaux = x >> 11u;
    if (drapeaux & FENETRES) != 0u {
        let graine = hache(x & 2047u);
        let f = facade(in.uv, d, graine, drapeaux, y, pbr_input.material.base_color.rgb);
        pbr_input.material.base_color = vec4(f.couleur, pbr_input.material.base_color.a);
        pbr_input.material.perceptual_roughness = mix(pbr_input.material.perceptual_roughness, 0.2, f.verre);
        verre = f.verre;
        // Alpha nul : la lumière ne dépend pas de l'exposition.
        let force = f32(mesh_functions::get_tag(in.instance_index)) / FORCE_MAX;
        pbr_input.material.emissive = vec4(f.lampe * force, 0.0);
    }
    // Une vitre est plane et lisse, le mur autour non.
    pbr_input.N = normalize(mix(creusee, pbr_input.N, verre));
    polir(&pbr_input, mix(RUGOSITES[min(couche, 8u)], 0.12, verre), mix(motif, 1.0, verre));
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
