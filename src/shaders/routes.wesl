// Routes (C-09, porté de P-28) : chaussée, accotements, marquages de l'IISR 7e partie, surfaces
// des carrefours, béton des ouvrages ; pistes et aires des aérodromes (B-07). Leurs matières sont celles de
// `matieres.wesl` ; l'usure (ornières, réparations, longues fissures, bords rongés) se pose ici, au mètre près.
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
import beta1_client::shaders::{
    effets::{bosseler, bruit_du_monde, nuance, relief},
    matieres::{BALLAST, BETON, DALLE, ECHELLES, ENROBE, ENROBE_USE, GRAVIER, HERBE, TERRE as SOL_NU, Texel, lire, lire_au_sol, meler, poser},
};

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
const OUVRAGE: f32 = 10.0;
const PEINT: f32 = 11.0;
// Aérodrome : x, abscisse depuis le milieu de la piste ; couleur r : sa longueur, 0 sans marquages.
const PISTE: f32 = 12.0;

// Teinte de l'enrobé.
const BITUME = vec3(0.098, 0.097, 0.096);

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

// Un point de chaussée : sa matière, la hauteur (m) de ses larges creux (ornières, fissures), et ce que l'usure a pris à
// la peinture.
struct Chaussee {
    m: Texel,
    h: f32,
    usure: f32,
}

// Fente au point `q` entre deux plaques d'une unité de côté : 1 au fond, 0 à `large` du bord. Les plaques sont irrégulières,
// leurs bords tremblent, et certains tiennent encore.
fn fente(q: vec2<f32>, large: f32) -> f32 {
    let v = q + 0.16 * vec2(bruit(q * 5.0), bruit(q * 5.0 + 31.0)) + 0.05 * vec2(bruit(q * 19.0), bruit(q * 19.0 + 31.0));
    let n = floor(v);
    var a = 9.0;
    var b = 9.0;
    var ici = vec2(0.0);
    var autre = vec2(0.0);
    for (var k = 0; k < 9; k += 1) {
        let c = n + vec2(f32(k % 3), f32(k / 3)) - 1.0;
        let d = distance(v, c + vec2(hachage(c), hachage(c + 71.0)));
        if d < a {
            b = a;
            autre = ici;
            a = d;
            ici = c;
        } else if d < b {
            b = d;
            autre = c;
        }
    }
    let rompu = step(0.45, hachage(ici + autre));
    return rompu * (1.0 - smoothstep(0.3 * large, large, b - a));
}

// L'enrobé au point `p` (m), à l'écart `t` de l'axe et à l'abscisse `s` : neuf ou vieux par tronçons,
// poli par les roues, rapiécé, fendu. `trame` : le même point dans la trame des plaques ; `px` : taille d'un pixel (m).
fn enrobe(p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, s: f32, t: f32, demi: f32, trame: vec2<f32>, px: f32) -> Chaussee {
    let vieux = smoothstep(0.38, 0.62, 0.7 * bruit_du_monde(p, 25.0, 11) + 0.3 * bruit_du_monde(p, 4.0, 12));
    var m = lire_au_sol(ENROBE, p, dx, dy);
    if vieux > 0.0 { m = meler(m, lire_au_sol(ENROBE_USE, p, dx, dy), vieux); }
    // Les roues passent à 80 cm du milieu de chaque voie.
    let voie = abs(abs(t) - 0.5 * demi);
    let orniere = exp(-pow((voie - 0.8) / 0.38, 2.0));
    // Réparations : des rectangles d'un enrobé plus récent, bordés de bitume.
    let place = vec2(s / 11.0, (t + demi) / max(demi, 1.0));
    let piece = floor(place);
    let dans = fract(place) - vec2(0.5);
    let taille = 0.12 + 0.28 * hachage(piece + 5.0);
    let bord = max(abs(dans.x) * 11.0 - 11.0 * taille, (abs(dans.y) - 0.34) * demi) + 0.05 * bruit(p * 5.0);
    let refaite = step(0.83, hachage(piece)) * vieux;
    let rapiece = refaite * (1.0 - smoothstep(-0.02 - 0.5 * px, 0.02 + 0.5 * px, bord));
    // De loin, le cordon s'élargit au pixel et pâlit d'autant : une réparation n'est pas un cadre.
    let cordon = refaite * (1.0 - smoothstep(0.02, 0.05 + px, abs(bord))) * 0.05 / (0.05 + px);
    // Refaite l'an dernier, ou il y a dix ans : plus ou moins noire.
    let noire = mix(0.92, 0.68, hachage(piece + 9.0));
    // Longues fissures, là où la chaussée travaille.
    // Plus longues dans le sens de la route ; au loin, elles se perdent dans l'enrobé.
    let usee = vieux * smoothstep(0.38, 0.55, bruit_du_monde(p, 10.0, 13)) * (1.0 - rapiece) * (1.0 - smoothstep(0.04, 0.12, px));
    var fissure = 0.0;
    if usee > 0.0 { fissure = usee * fente(trame, 0.014 + 0.8 * px); }
    m.couleur *= (1.0 - 0.14 * orniere) * mix(1.0, noire, rapiece) * (1.0 - 0.62 * max(cordon, fissure));
    m.relief *= 1.0 - 0.5 * orniere;
    m.rugosite = clamp(m.rugosite - 0.16 * orniere - 0.20 * cordon, 0.3, 1.0);
    let h = -0.010 * orniere - 0.008 * fissure + 0.005 * rapiece + 0.003 * cordon;
    return Chaussee(m, h, 0.55 * orniere * (0.5 + bruit(p * 2.7)) + 0.8 * fissure);
}

// Le bord d'une route : terre et gravier contre la chaussée, puis l'herbe.
fn accotement(p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, ecart: f32) -> Texel {
    let herbe = smoothstep(0.35, 0.65, 0.6 * bruit(p * 2.3) + 0.4 * bruit(p * 7.0) + 0.5 * ecart);
    var a = Texel(vec3(0.0), vec2(0.0), 1.0, 1.0);
    if herbe < 1.0 {
        a = meler(lire_au_sol(SOL_NU, p, dx, dy), lire_au_sol(GRAVIER, p, dx, dy), smoothstep(0.35, 0.6, bruit(p * 1.1 + 7.0)));
        a.couleur *= vec3(0.25, 0.22, 0.17);
    }
    if herbe > 0.0 {
        var b = lire_au_sol(HERBE, p, dx, dy);
        b.couleur *= vec3(0.14, 0.18, 0.09);
        a = meler(a, b, herbe);
    }
    return a;
}

// Chemin : deux traces de roues tassées, du gravier et de l'herbe entre elles.
fn chemin(p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, t: f32) -> Texel {
    let trace = exp(-pow((abs(t) - 0.8) / 0.35, 2.0));
    var m = meler(lire_au_sol(GRAVIER, p, dx, dy), lire_au_sol(SOL_NU, p, dx, dy), saturate(0.35 + 0.5 * trace + 0.6 * (bruit(p * 0.9) - 0.5)));
    m.couleur *= vec3(0.30, 0.26, 0.20) * (1.0 - 0.18 * trace);
    m.relief *= 1.0 - 0.5 * trace;
    return m;
}

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let in = vertex_output;
    // Les couleurs des sommets sont les réglages du marquage : Bevy en teinterait l'occlusion ambiante.
    var neutre = in;
    neutre.color = vec4(BITUME, 1.0);
    var pbr_input = pbr_input_from_standard_material(neutre, is_front);
    let s = in.uv.x;
    let t = in.uv.y;
    let profil = in.uv_b.x;
    let u = floor(in.uv_b.y / 100.0) / 1000.0;
    let demi = in.uv_b.y - 100.0 * floor(in.uv_b.y / 100.0);
    // Dérivées en contrôle uniforme, avant toute branche.
    let aa = max(fwidth(t), 0.005);
    let aas = max(fwidth(s), 0.005);
    // La route est l'enfant du relief de sa tile, à la même place : sa position moins celle du modèle est locale.
    let dq_x = dpdx(in.world_position.xyz);
    let dq_y = dpdy(in.world_position.xyz);
    let locale = in.world_position.xy - mesh_functions::get_world_from_local(in.instance_index)[3].xy;
    let part = textureSample(trace, echantillon_trace, (locale + vec2(500.0)) / 1000.0).r * rails.z;
    if perce(in.world_position.xyz) {
        discard;
    }
    // Le repère du rendu a son origine au centre d'une tile : les matières se raccordent d'une tile à l'autre.
    let p = in.world_position.xy;
    let dx = dpdx(p);
    let dy = dpdy(p);
    let px = max(length(dx), length(dy));
    let grain = 0.75 * bruit(p * 1.7) + 0.25 * bruit(p * 9.0);
    // Aplat par défaut : peinture d'un grand ouvrage, métal d'un rail.
    var m = Texel(vec3(0.85 + 0.3 * grain), vec2(0.0), 0.88, 1.0);
    var bosse = vec3(0.0);
    var h = 0.0;
    if abs(profil - RAIL) < 0.5 {
        // Ballast, traverses de béton, rails d'acier ; voies centrées sur l'axe.
        let voies = round(u * 1000.0);
        let k = clamp(round(t / rails.x + 0.5 * (voies - 1.0)), 0.0, voies - 1.0);
        let d = t - (k - 0.5 * (voies - 1.0)) * rails.x;
        let sur_traverse = step(abs(d), TRAVERSE.x) * step(fract(s / TRAVERSE.y), 0.42);
        let rail = 1.0 - smoothstep(-aa, aa, abs(abs(d) - DEMI_ECARTEMENT) - 0.5 * RAIL_LARGEUR);
        let bord = smoothstep(demi - aa, demi + aa, abs(t) + 0.3 * (bruit(p * 2.0) - 0.5));
        m = lire_au_sol(BALLAST, p, dx, dy);
        // Plus sombre et plus gras entre les rails.
        m.couleur *= vec3(0.17, 0.155, 0.14) * (1.0 - 0.25 * (1.0 - smoothstep(0.5, 1.0, abs(d))));
        let traverse = Texel(vec3(0.30, 0.29, 0.27) * (0.85 + 0.3 * grain), 0.2 * m.relief, 0.88, 1.0);
        m = meler(m, traverse, sur_traverse);
        m = meler(m, accotement(p, dx, dy, abs(t) - demi), bord);
        m = meler(m, Texel(vec3(0.55, 0.55, 0.57), vec2(0.0), 0.35, 1.0), rail * (1.0 - bord));
        h = 0.03 * sur_traverse * (1.0 - bord);
        bosse = vec3(m.relief, 0.0);
    } else if profil > PISTE - 0.5 {
        // Aérodrome : un enrobé plus clair que celui des routes.
        let longueur = in.color.r;
        let d = 0.5 * longueur - abs(s);
        let x = abs(t);
        m = meler(lire_au_sol(ENROBE, p, dx, dy), lire_au_sol(ENROBE_USE, p, dx, dy), smoothstep(0.35, 0.65, bruit_du_monde(p, 25.0, 11)));
        m.couleur *= vec3(0.125, 0.126, 0.13);
        if d > 0.0 && x < demi {
            // La piste : posée en bandes de 5 m, noircie de gomme là où les roues touchent.
            let gomme = smoothstep(80.0, 250.0, d) * (1.0 - smoothstep(500.0, 900.0, d)) * (1.0 - smoothstep(2.0, 9.0, x));
            m.couleur *= (0.93 + 0.14 * hachage(vec2(floor(t / 5.0), 3.0))) * (1.0 - 0.45 * gomme * (0.6 + 0.4 * bruit(vec2(s * 0.05, t * 1.5))));
            let peinte = marquages_piste(d, x, demi, longueur, aa, aas) * (0.80 + 0.20 * grain);
            m.couleur = mix(m.couleur, vec3(0.78, 0.78, 0.74), peinte);
            m.rugosite = mix(m.rugosite, 0.65, peinte) - 0.15 * gomme;
        }
        bosse = vec3(m.relief, 0.0);
    } else if profil > PEINT - 0.5 {
        // Grand ouvrage : la teinte de la pièce, un peu salie.
        m.couleur *= in.color.rgb;
    } else if profil > OUVRAGE - 0.5 {
        // Béton d'un ouvrage, lu par la face la plus proche de la sienne : une pile est debout.
        let q = vec3(p, in.world_position.z);
        let n = abs(in.world_normal);
        let k = vec2(1.0, -1.0) / ECHELLES[BETON];
        if n.z > max(n.x, n.y) {
            m = lire_au_sol(DALLE, p, dx, dy);
            bosse = vec3(m.relief, 0.0);
        } else if n.x > n.y {
            m = lire(BETON, q.yz * k, dq_x.yz * k, dq_y.yz * k);
            bosse = vec3(0.0, m.relief);
        } else {
            m = lire(BETON, q.xz * k, dq_x.xz * k, dq_y.xz * k);
            bosse = vec3(m.relief.x, 0.0, m.relief.y);
        }
        m.couleur *= vec3(0.42, 0.41, 0.39) * (0.9 + 0.2 * grain);
    } else if abs(profil - CARREFOUR) < 0.5 {
        // Surface d'un carrefour : chaussée sans marquage, ou gravier au croisement de chemins (uv_b.y à 1).
        if in.uv_b.y > 0.5 {
            m = chemin(p, dx, dy, 9.0);
        } else {
            m = enrobe(p, dx, dy, 0.0, 100.0, 3.0, 0.5 * p, px).m;
            m.couleur *= BITUME;
        }
        bosse = vec3(m.relief, 0.0);
    } else {
        // Le bord de la chaussée est rongé, plus ou moins.
        let ronge = demi + 0.08 - 0.16 * bruit(p * 1.4) - 0.09 * bruit(p * 7.0);
        let hors = smoothstep(ronge - aa, ronge + aa, abs(t));
        if profil < TERRE + 0.5 {
            m = chemin(p, dx, dy, t);
        } else {
            let e = enrobe(p, dx, dy, s, t, demi, vec2(s * 0.38, t * 0.75), px);
            let peinte = marquages(profil, s, t, demi, u, aa, aas, in.color.r, in.color.g, in.color.b, in.color.a);
            // La peinture s'use sous les roues et laisse voir les gravillons.
            let reste = peinte * saturate(1.15 - e.usure - 0.35 * grain);
            m = e.m;
            m.couleur = mix(m.couleur * BITUME, vec3(0.72, 0.72, 0.68) * mix(vec3(1.0), m.couleur, 0.25), reste);
            m.rugosite = mix(m.rugosite, 0.6, reste);
            h = e.h + 0.002 * reste;
        }
        if hors > 0.0 {
            m = meler(m, accotement(p, dx, dy, abs(t) - demi), hors);
            h = mix(h, -0.02, hors);
        }
        bosse = vec3(m.relief, 0.0);
    }
    var c = m.couleur;
    // Bitume et peinture brûlés, sauf dans les ombres de l'éclair.
    c = mix(c, vec3(0.030, 0.026, 0.023) * (0.7 + 0.6 * grain), 0.8 * part);
    pbr_input.material.base_color = vec4(c * nuance(p, 0.5), 1.0);
    pbr_input.material.perceptual_roughness = 0.92;
    pbr_input.N = normalize(bosseler(pbr_input.N, in.world_position.xyz, h) + bosse * relief());
    poser(&pbr_input, mix(m.rugosite, 1.0, part), m.creux);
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
