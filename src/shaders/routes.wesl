// Routes (C-09, porté de P-28) : chaussée, accotements, marquages de l'IISR 7e partie, surfaces
// des carrefours, béton des ouvrages ; pistes et aires des aérodromes (B-07).
//
// Repère du ruban (uv) : x = abscisse sur le tronçon entier (m), y = écart à l'axe (m, + à gauche
// du sens de circulation). uv_b : x = profil (`routes::profil`), y = unité u (mm) × 100 +
// demi-largeur de la chaussée (m). Couleur du sommet : r = longueur du tronçon (m), g et b =
// longueur sans marquage au début et à la fin (carrefours, calculée par la chaîne) + 1000 ×
// marques du bout (bits `MARK_*` des tiles), a = ligne axiale (0 discontinue, 1 continue,
// 2 annonce). Les nombres de l'IISR sont des uniformes (`rendu::RouteExt`, mod `base`).

import bevy_pbr::render::{
    mesh_functions,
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
import beta1_client::shaders::effets::{bosseler, nuance, polir};

// Modulations (trait, vide) en m, art. 113-1 B : T1 et T'1, T2 et T3, T'3 et T4, T'2 puis largeur
// sans axe (art. 114) et retrait des rives.
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> modulations: array<vec4<f32>, 4>;
// Largeur d'une voie, axe continu en amont d'un STOP (art. 117-4), lignes de STOP et de cédez.
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> lignes: vec4<f32>;
// Ligne des feux ; passage piéton (art. 118) : longueur, bande, vide.
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> passage: vec4<f32>;
// Voies ferrées : entraxe de deux voies (x) ; nombre de trous (y) ; 1 si un éclair a marqué la tile (z).
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> rails: vec4<f32>;
// Trous (B-05), deux vecteurs chacun : centre, rayon et demi-longueur (xyzw) ; altitudes entre lesquelles il
// perce (xy) et direction de sa longueur (zw). Rond, sa demi-longueur est nulle.
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var<uniform> trous: array<vec4<f32>, 64>;
// Trace de l'éclair sur la tile (G-05), au matériau de ses seules routes.
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var trace: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var echantillon_trace: sampler;

// Profils (routes::profil).
const TERRE: f32 = 0.0;
const RUE: f32 = 1.0;
const ROUTE: f32 = 2.0;
const SEPAREE: f32 = 3.0;
const BRETELLE: f32 = 4.0;
const GIRATOIRE: f32 = 5.0;
const SENS_UNIQUE: f32 = 6.0;
const AUTOROUTE: f32 = 7.0;
const RAIL: f32 = 8.0;
const CARREFOUR: f32 = 9.0;
// Voie ferrée : demi-écartement des rails (écartement normal 1,435 m), largeur d'un champignon de
// rail, demi-longueur et pas des traverses (m).
const DEMI_ECARTEMENT: f32 = 0.7175;
const RAIL_LARGEUR: f32 = 0.072;
const TRAVERSE = vec2(1.3, 0.6);
const BETON: f32 = 10.0;
const PEINT: f32 = 11.0;
// Aérodrome : x, abscisse depuis le milieu de la piste ; couleur r : sa longueur, 0 sans marquages.
const PISTE: f32 = 12.0;

const CONTINUE = vec2(1.0, 0.0);
// Marques d'un bout (`tile::codes::MARK_*`).
const CEDEZ: u32 = 1u;
const STOP: u32 = 2u;
const PIETONS: u32 = 4u;
const FEUX: u32 = 8u;

fn t1() -> vec2<f32> { return modulations[0].xy; }
fn t1p() -> vec2<f32> { return modulations[0].zw; }
fn t2() -> vec2<f32> { return modulations[1].xy; }
fn t3() -> vec2<f32> { return modulations[1].zw; }
fn t3p() -> vec2<f32> { return modulations[2].xy; }
fn t4() -> vec2<f32> { return modulations[2].zw; }
fn t2p() -> vec2<f32> { return modulations[3].xy; }

fn hachage(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

fn bruit(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hachage(i);
    let b = hachage(i + vec2(1.0, 0.0));
    let c = hachage(i + vec2(0.0, 1.0));
    let d = hachage(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Le béton casse net, pas en rond : le bord d'un trou ondule de ± 60 cm.
const CASSE: f32 = 1.2;

// Vrai si le fragment tombe dans un trou : cratère sous une chaussée, tranchée, travée tombée (B-05).
fn perce(p: vec3<f32>) -> bool {
    let bord = CASSE * (bruit(p.xy * 1.3) - 0.5);
    for (var k = 0; k < i32(rails.y); k += 1) {
        let c = trous[2 * k];
        let z = trous[2 * k + 1];
        let d = p.xy - c.xy;
        let ecart = d - z.zw * clamp(dot(d, z.zw), -c.w, c.w);
        if p.z > z.x && p.z < z.y && length(ecart) < c.z + bord {
            return true;
        }
    }
    return false;
}

// Dans le trait d'une modulation (trait, vide), à l'abscisse s.
fn tiret(s: f32, m: vec2<f32>) -> f32 {
    if m.y <= 0.0 {
        return 1.0;
    }
    let p = s - floor(s / (m.x + m.y)) * (m.x + m.y);
    return select(0.0, 1.0, p < m.x);
}

// Couverture d'une ligne de largeur `l` centrée en `c` (écart à l'axe), adoucie sur `aa`.
fn ligne(t: f32, c: f32, l: f32, aa: f32) -> f32 {
    return 1.0 - smoothstep(-aa, aa, abs(t - c) - 0.5 * l);
}

// Marques transversales d'un bout, à la distance `d` (m) du bord du carrefour, vers l'amont ;
// `cote` : la moitié de chaussée des véhicules qui arrivent (+1 à gauche de l'axe, -1 à droite,
// 0 toute la chaussée).
fn bout_de(code: u32, d: f32, t: f32, demi: f32, cote: f32, aa: f32, aas: f32) -> f32 {
    var m = 0.0;
    let dedans = select(step(0.0, t * cote), 1.0, cote == 0.0) * (1.0 - smoothstep(demi - 0.3 - aa, demi - 0.3 + aa, abs(t)));
    var recul = 0.0;
    if (code & PIETONS) != 0u {
        // Passage piéton : bandes parallèles à l'axe, sur toute la chaussée.
        let l = passage.y;
        let dans = smoothstep(0.5 - aas, 0.5 + aas, d) * (1.0 - smoothstep(0.5 + l - aas, 0.5 + l + aas, d));
        let bandes = tiret(t + demi, passage.zw);
        m = max(m, dans * bandes * (1.0 - smoothstep(demi - 0.3 - aa, demi - 0.3 + aa, abs(t))));
        recul = 0.5 + l + 2.0;
    }
    if (code & FEUX) != 0u {
        m = max(m, ligne(d, recul + 0.5 * passage.x, passage.x, aas) * tiret(t + demi, t2p()) * dedans);
    }
    if (code & STOP) != 0u {
        m = max(m, ligne(d, 0.5 * lignes.z, lignes.z, aas) * dedans);
    }
    if (code & CEDEZ) != 0u {
        m = max(m, ligne(d, 0.5 * lignes.w, lignes.w, aas) * tiret(t + demi, t2p()) * dedans);
    }
    return m;
}

// Marquages d'un profil en (s, t).
fn marquages(profil: f32, s: f32, t: f32, demi: f32, u: f32, aa: f32, aas: f32, longueur: f32, g: f32, b: f32, axe: f32) -> f32 {
    let c0 = u32(floor(g / 1000.0));
    let c1 = u32(floor(b / 1000.0));
    let m0 = g - 1000.0 * floor(g / 1000.0);
    let m1 = b - 1000.0 * floor(b / 1000.0);
    let double = abs(profil - ROUTE) < 0.5 || abs(profil - RUE) < 0.5;
    // Marques des bouts : dans la marge du carrefour, ou juste en amont.
    var m = 0.0;
    if c0 != 0u {
        // Au début, on arrive vers s décroissant : à droite du conducteur, t > 0.
        m = max(m, bout_de(c0, s - m0, t, demi, select(0.0, 1.0, double), aa, aas));
    }
    if c1 != 0u {
        m = max(m, bout_de(c1, longueur - m1 - s, t, demi, select(0.0, -1.0, double), aa, aas));
    }
    // Lignes longitudinales : hors des carrefours et des passages piétons.
    let p0 = m0 + select(0.0, passage.y + 1.0, (c0 & PIETONS) != 0u);
    let p1 = m1 + select(0.0, passage.y + 1.0, (c1 & PIETONS) != 0u);
    if s < p0 || s > longueur - p1 {
        return m;
    }
    let largeur = 2.0 * demi;
    let rive = demi - modulations[3].w - 1.5 * u;
    // En amont d'un STOP ou d'un cédez-le-passage : axe continu.
    let arret0 = (c0 & (STOP | CEDEZ)) != 0u && s < p0 + lignes.y;
    let arret1 = (c1 & (STOP | CEDEZ)) != 0u && s > longueur - p1 - lignes.y;
    let axe_min = modulations[3].z;
    if abs(profil - ROUTE) < 0.5 {
        if largeur >= axe_min {
            var modulation = t1();
            if round(axe) == 2.0 {
                modulation = t3();
            }
            if round(axe) == 1.0 || arret0 || arret1 {
                modulation = CONTINUE;
            }
            m = max(m, ligne(t, 0.0, 2.0 * u, aa) * tiret(s, modulation));
            if largeur >= 6.0 {
                m = max(m, ligne(abs(t), rive, 3.0 * u, aa) * tiret(s, t2()));
            }
        }
    } else if abs(profil - RUE) < 0.5 {
        if largeur >= axe_min {
            let modulation = select(t1p(), CONTINUE, arret0 || arret1);
            m = max(m, ligne(t, 0.0, 2.0 * u, aa) * tiret(s, modulation));
        }
    } else if abs(profil - SEPAREE) < 0.5 || abs(profil - AUTOROUTE) < 0.5 {
        // Gauche (terre-plein central) : continue 3u ; droite : T4 3u le long d'une BAU,
        // continue 3u sans BAU ; voies : T1 2u.
        m = max(m, ligne(t, rive, 3.0 * u, aa));
        let droite = select(CONTINUE, t4(), abs(profil - AUTOROUTE) < 0.5);
        m = max(m, ligne(t, -rive, 3.0 * u, aa) * tiret(s, droite));
        let n = max(1.0, round(largeur / lignes.x));
        for (var k = 1.0; k < n; k += 1.0) {
            m = max(m, ligne(t, -demi + k * largeur / n, 2.0 * u, aa) * tiret(s, t1()));
        }
    } else if abs(profil - BRETELLE) < 0.5 {
        m = max(m, ligne(abs(t), rive, 3.0 * u, aa) * tiret(s, t3p()));
    } else if abs(profil - GIRATOIRE) < 0.5 {
        m = max(m, ligne(abs(t), rive, 3.0 * u, aa));
    }
    return m;
}

// Entre `a` et `b`, bords adoucis sur `aas`.
fn entre(d: f32, a: f32, b: f32, aas: f32) -> f32 {
    return smoothstep(a - aas, a + aas, d) * (1.0 - smoothstep(b - aas, b + aas, d));
}

// Marquages d'une piste d'aviation (règlement européen des aérodromes, CS-ADR-DSN, chapitre L), les mêmes depuis chaque
// bout : `d`, distance au bout le plus proche ; `x`, à l'axe (m). Sans numéro : il se lit sur une boussole, que la carte
// ne donne pas.
fn marquages_piste(d: f32, x: f32, demi: f32, longueur: f32, aa: f32, aas: f32) -> f32 {
    // Rives.
    let rive = select(0.45, 0.9, demi >= 15.0);
    var m = ligne(x, demi - rive, rive, aa);
    // Seuil : à 6 m du bout, des bandes de 30 m sur 1,8 m, écartées d'autant, du double au milieu.
    let bandes = max(1.0, floor(demi / 3.6));
    let k = clamp(round((x - 2.7) / 3.6), 0.0, bandes - 1.0);
    m = max(m, entre(d, 6.0, 36.0, aas) * ligne(x, 2.7 + 3.6 * k, 1.8, aa));
    // Axe : des traits de 30 m tous les 50 m.
    m = max(m, step(60.0, d) * tiret(d - 60.0, vec2(30.0, 20.0)) * ligne(x, 0.0, 0.45, aa));
    // Point de visée : distance au bout, longueur, largeur, écart à l'axe.
    var visee = vec4(150.0, 30.0, 4.0, 3.0);
    if longueur >= 2400.0 {
        visee = vec4(400.0, 60.0, 8.0, 9.0);
    } else if longueur >= 1200.0 {
        visee = vec4(300.0, 45.0, 6.0, 9.0);
    } else if longueur >= 800.0 {
        visee = vec4(250.0, 30.0, 6.0, 4.5);
    }
    let bord = min(visee.w, 0.4 * demi);
    let large = min(visee.z, demi - bord - 3.0);
    m = max(m, entre(d, visee.x, visee.x + visee.y, aas) * ligne(x, bord + 0.5 * large, large, aa));
    // Zone de toucher : une paire de marques tous les 150 m, sauf au point de visée.
    var paires = 0.0;
    if longueur >= 1200.0 { paires = 3.0; }
    if longueur >= 1500.0 { paires = 4.0; }
    if longueur >= 2400.0 { paires = 6.0; }
    let rang = clamp(floor(d / 150.0), 1.0, max(paires, 1.0));
    if rang <= paires && abs(150.0 * rang - visee.x) > 60.0 {
        m = max(m, entre(d, 150.0 * rang, 150.0 * rang + 22.5, aas) * ligne(x, bord + 1.5, 3.0, aa));
    }
    return m;
}

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var in = vertex_output;
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let s = in.uv.x;
    let t = in.uv.y;
    let profil = in.uv_b.x;
    let u = floor(in.uv_b.y / 100.0) / 1000.0;
    let demi = in.uv_b.y - 100.0 * floor(in.uv_b.y / 100.0);
    // Dérivées en contrôle uniforme, avant toute branche.
    let aa = max(fwidth(t), 0.005);
    let aas = max(fwidth(s), 0.005);
    // La route est l'enfant du relief de sa tile, à la même place : sa position moins celle du modèle est locale.
    let locale = in.world_position.xy - mesh_functions::get_world_from_local(in.instance_index)[3].xy;
    let part = textureSample(trace, echantillon_trace, (locale + vec2(500.0)) / 1000.0).r * rails.z;
    if perce(in.world_position.xyz) {
        discard;
    }
    let p = in.world_position.xy;
    let fin = bruit(p * 9.0);
    let grain = 0.75 * bruit(p * 1.7) + 0.25 * fin;
    var c: vec3<f32>;
    // Hauteur (m) des graviers, et rugosité : la peinture et l'acier sont plus lisses que ce qui les porte.
    var gravillons = 0.004;
    var rugosite = 0.88;
    if abs(profil - RAIL) < 0.5 {
        // Ballast, traverses de béton, rails d'acier ; voies centrées sur l'axe.
        let voies = round(u * 1000.0);
        let k = clamp(round(t / rails.x + 0.5 * (voies - 1.0)), 0.0, voies - 1.0);
        let d = t - (k - 0.5 * (voies - 1.0)) * rails.x;
        let ballast = vec3(0.17, 0.155, 0.14) * (0.75 + 0.5 * grain);
        let sur_traverse = step(abs(d), TRAVERSE.x) * step(fract(s / TRAVERSE.y), 0.42);
        let traverse = vec3(0.30, 0.29, 0.27) * (0.9 + 0.2 * grain);
        let rail = 1.0 - smoothstep(-aa, aa, abs(abs(d) - DEMI_ECARTEMENT) - 0.5 * RAIL_LARGEUR);
        let bord = smoothstep(demi - aa, demi + aa, abs(t));
        c = mix(mix(ballast, traverse, sur_traverse), vec3(0.55, 0.55, 0.57), rail);
        c = mix(c, vec3(0.20, 0.21, 0.14) * (0.7 + 0.6 * grain), bord);
        gravillons = 0.03 * (1.0 - rail) * (1.0 - 0.8 * sur_traverse);
        rugosite = mix(0.95, 0.35, rail * (1.0 - bord));
    } else if profil > PISTE - 0.5 {
        // Aérodrome : un enrobé plus clair que celui des routes.
        let longueur = in.color.r;
        let d = 0.5 * longueur - abs(s);
        let x = abs(t);
        c = vec3(0.115, 0.116, 0.12) * (0.8 + 0.4 * grain);
        if d > 0.0 && x < demi {
            // La piste : posée en bandes de 5 m, noircie de gomme là où les roues touchent.
            let gomme = smoothstep(80.0, 250.0, d) * (1.0 - smoothstep(500.0, 900.0, d)) * (1.0 - smoothstep(2.0, 9.0, x));
            c *= (0.93 + 0.14 * hachage(vec2(floor(t / 5.0), 3.0))) * (1.0 - 0.45 * gomme * (0.6 + 0.4 * bruit(vec2(s * 0.05, t * 1.5))));
            let m = marquages_piste(d, x, demi, longueur, aa, aas);
            c = mix(c, vec3(0.78, 0.78, 0.74), m * (0.75 + 0.25 * grain));
            rugosite = mix(rugosite, 0.65, m) - 0.15 * gomme;
        }
    } else if profil > PEINT - 0.5 {
        // Grand ouvrage : la teinte de la pièce, un peu salie.
        c = in.color.rgb * (0.85 + 0.3 * grain);
    } else if profil > BETON - 0.5 {
        c = vec3(0.42, 0.41, 0.39) * (0.85 + 0.3 * grain);
    } else if abs(profil - CARREFOUR) < 0.5 {
        // Surface d'un carrefour : chaussée sans marquage, ou gravier au croisement de chemins (uv_b.y à 1).
        c = select(vec3(0.075, 0.076, 0.08) * (0.8 + 0.4 * grain), vec3(0.30, 0.27, 0.22) * (0.75 + 0.5 * grain), in.uv_b.y > 0.5);
    } else {
        let asphalte = vec3(0.075, 0.076, 0.08) * (0.8 + 0.4 * grain);
        let gravier = vec3(0.30, 0.27, 0.22) * (0.75 + 0.5 * grain);
        let accotement = vec3(0.20, 0.21, 0.14) * (0.7 + 0.6 * grain);
        let chaussee = select(asphalte, gravier, profil < TERRE + 0.5);
        let hors = smoothstep(demi - aa, demi + aa, abs(t));
        c = mix(chaussee, accotement, hors);
        let m = marquages(profil, s, t, demi, u, aa, aas, in.color.r, in.color.g, in.color.b, in.color.a);
        // Peinture un peu usée.
        c = mix(c, vec3(0.78, 0.78, 0.74), m * (0.75 + 0.25 * grain));
        let brut = max(hors, select(0.0, 1.0, profil < TERRE + 0.5));
        gravillons = mix(gravillons, 0.02, brut);
        // L'enrobé se polit par plaques.
        rugosite = mix(mix(0.86 - 0.12 * grain, 0.65, m), 0.97, brut);
    }
    // Bitume et peinture brûlés, sauf dans les ombres de l'éclair.
    c = mix(c, vec3(0.030, 0.026, 0.023) * (0.7 + 0.6 * grain), 0.8 * part);
    pbr_input.material.base_color = vec4(c * nuance(p, 0.5), 1.0);
    pbr_input.material.perceptual_roughness = 0.92;
    pbr_input.N = bosseler(pbr_input.N, in.world_position.xyz, gravillons * (0.6 * fin + 0.4 * bruit(p * 31.0)));
    polir(&pbr_input, mix(rugosite, 1.0, part), 1.0);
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
