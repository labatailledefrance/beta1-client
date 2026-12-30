// Effets du rendu, chacun allumé ou éteint au menu « Effets » (`crate::effets`), que partagent les shaders des matériaux.
// Un effet éteint vaut zéro et rend la matière telle qu'elle lui arrive.
//
// Avec `UNIES` (`crate::allegement`), les matières n'ont ni grain ni relief, et la lumière est simple : ce qu'il faut à une
// machine sans carte graphique.

import bevy_pbr::render::{
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings::{lights, view},
    mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    pbr_types::{PbrInput, STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT, pbr_input_new},
    shadow_sampling::sample_shadow_map_hardware,
    shadows::{get_cascade_index, world_to_directional_light_local},
};

struct Effets {
    // Bruit, relief, rugosité, liserés.
    surfaces: vec4<f32>,
    // Lumière diffusée, reflets de l'eau, caustiques, mode épilepsie.
    lumieres: vec4<f32>,
}
// Le même tampon pour tous les matériaux : changer un effet n'en prépare aucun de nouveau.
@group(constants::MATERIAL_BIND_GROUP) @binding(120) var<storage> effets: Effets;

const LUMINANCE: vec3<f32> = vec3(0.2126, 0.7152, 0.0722);

fn reflets() -> f32 { return effets.lumieres.y; }
fn force_des_caustiques() -> f32 { return effets.lumieres.z; }
// Mode épilepsie : 1, sinon 0.
fn calme() -> f32 { return effets.lumieres.w; }
fn relief() -> f32 { return effets.surfaces.y; }

// Tirage dans [0, 1[ d'un nœud de la grille du bruit (PCG 3D).
fn noeud(p: vec3<i32>) -> f32 {
    var v = bitcast<vec3<u32>>(p) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3(16u);
    v.x += v.y * v.z;
    return f32(v.x >> 16u) / 65536.0;
}

// Bruit de valeur, lissé entre les nœuds.
fn grain(p: vec3<f32>) -> f32 {
@if(UNIES)
    return 0.5;
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let bas = mix(
        mix(noeud(i), noeud(i + vec3(1, 0, 0)), u.x),
        mix(noeud(i + vec3(0, 1, 0)), noeud(i + vec3(1, 1, 0)), u.x),
        u.y,
    );
    let haut = mix(
        mix(noeud(i + vec3(0, 0, 1)), noeud(i + vec3(1, 0, 1)), u.x),
        mix(noeud(i + vec3(0, 1, 1)), noeud(i + vec3(1, 1, 1)), u.x),
        u.y,
    );
    return mix(bas, haut, u.z);
}

// Bruit de 0 à 1 au point `p` (m, repère du rendu), un nœud tous les `maille` m, une division de 1 000. Il se répète tous
// les 1 000 m, le côté d'une tile : recaler l'origine du rendu ne le déplace pas.
fn bruit_du_monde(p: vec2<f32>, maille: f32, rang: i32) -> f32 {
    let tour = vec2(i32(round(1000.0 / maille)));
    let q = p / maille;
    let f = fract(q);
    let u = f * f * (3.0 - 2.0 * f);
    let a = ((vec2<i32>(floor(q)) % tour) + tour) % tour;
    let b = (a + vec2(1)) % tour;
    let bas = mix(noeud(vec3(a, rang)), noeud(vec3(b.x, a.y, rang)), u.x);
    let haut = mix(noeud(vec3(a.x, b.y, rang)), noeud(vec3(b, rang)), u.x);
    return mix(bas, haut, u.y);
}

// Ce qui multiplie la teinte d'un sol au point `p` (m, repère du rendu) : de grandes plages, plus claires et plus sèches ou
// plus sombres, et des taches. `force` : 1 pour une prairie.
fn nuance(p: vec2<f32>, force: f32) -> vec3<f32> {
@if(UNIES)
    return vec3(1.0);
    let f = force * effets.surfaces.x;
    if f <= 0.0 {
        return vec3(1.0);
    }
    let plage = bruit_du_monde(p, 40.0, 1) - 0.5;
    let tache = bruit_du_monde(p, 8.0, 2) - 0.5;
    return (1.0 + f * (0.45 * plage + 0.3 * tache)) * vec3(1.0 + 0.25 * f * plage, 1.0, 1.0 - 0.25 * f * plage);
}

// Teinte `c` plus claire ou plus sombre de la part `usure`.
fn user(c: vec3<f32>, usure: f32) -> vec3<f32> {
    return c * (1.0 + usure * effets.surfaces.x);
}

// Normale `n` du point `p` (m) creusée par la hauteur `h` (m), dont la pente se lit d'un pixel à l'autre : ni tangente, ni
// texture de relief. Hors de toute branche (dérivées). Un détail plus fin qu'un pixel ne creuse plus rien.
fn bosseler(n: vec3<f32>, p: vec3<f32>, h: f32) -> vec3<f32> {
@if(UNIES)
    return n;
    let dx = dpdx(p);
    let dy = dpdy(p);
    let ax = cross(dy, n);
    let ay = cross(n, dx);
    let surface = dot(dx, ax);
    let creux = (dpdx(h) * ax + dpdy(h) * ay) * sign(surface) / max(abs(surface), 1e-10);
    let borne = min(1.0, 0.8 / max(length(creux), 1e-4));
    let pres = 1.0 - smoothstep(0.05, 0.3, sqrt(abs(surface)));
    return normalize(n - creux * borne * pres * effets.surfaces.y);
}

// Rugosité d'une matière : `sans`, l'effet éteint ; sinon `rugosite`, que varie `motif`, sa clarté relative (1, la
// moyenne) : les creux, sombres, restent mats, les bosses se polissent.
fn lisser(sans: f32, rugosite: f32, motif: f32) -> f32 {
    return mix(sans, clamp(rugosite + 0.2 * (1.0 - motif), 0.08, 1.0), effets.surfaces.z);
}

// Donne au matériau cette rugosité ; plus il est lisse, plus il renvoie de lumière.
fn polir(pbr: ptr<function, PbrInput>, rugosite: f32, motif: f32) {
    let r = lisser((*pbr).material.perceptual_roughness, rugosite, motif);
    (*pbr).material.perceptual_roughness = r;
    let reflet = vec3(clamp(1.1 - r, 0.1, 0.5));
    (*pbr).material.reflectance = mix((*pbr).material.reflectance, reflet, effets.surfaces.z);
}

// Ce qu'une matière fait de la lumière, en plus du matériau standard.
struct Matiere {
    // Force du liseré de Fresnel sur les contours.
    lisere: f32,
    // Part de la lumière qui la traverse, par couleur : une feuille, une toile, une peau.
    traverse: vec3<f32>,
    // Débord de la lumière au-delà du bord de l'ombre propre (0 à 1).
    debord: f32,
    // Épaisseur (m) : l'ombre s'y lit d'autant plus près du soleil, sinon la matière se cacherait de lui.
    epaisseur: f32,
}

// Ombre d'une lumière directionnelle au point du matériau, avancé de `epaisseur` m vers elle : une seule lecture, sans
// pénombre. Celle de Bevy en fait des dizaines, qui ne se verraient pas dans une lumière diffuse.
fn ombre(i: u32, pbr: PbrInput, vers: vec3<f32>, epaisseur: f32) -> f32 {
    if (pbr.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) == 0u {
        return 1.0;
    }
    return ombre_au_point(i, pbr.world_position.xyz, pbr.N, vers, epaisseur);
}

// La même, au point `p` d'une surface de normale `n`.
fn ombre_au_point(i: u32, p: vec3<f32>, n: vec3<f32>, vers: vec3<f32>, epaisseur: f32) -> f32 {
    if (lights.directional_lights[i].flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) == 0u {
        return 1.0;
    }
    let v = view.view_from_world;
    let k = get_cascade_index(i, dot(vec4(v[0].z, v[1].z, v[2].z, v[3].z), vec4(p, 1.0)));
    if k >= lights.directional_lights[i].num_cascades {
        return 1.0;
    }
    let bord = lights.directional_lights[i].shadow_normal_bias * lights.directional_lights[i].cascades[k].texel_size;
    let recul = lights.directional_lights[i].shadow_depth_bias + epaisseur;
    let lu = world_to_directional_light_local(i, k, vec4(p + n * bord + vers * recul, 1.0));
    if lu.w == 0.0 {
        return 1.0;
    }
    return sample_shadow_map_hardware(lu.xy, lu.z, i32(lights.directional_lights[i].depth_texture_base_index + k));
}

// Lumière d'une surface unie de teinte `c` et de normale `n`, au point `p` : le ciel et le soleil, rien d'autre.
fn lumiere_unie(c: vec3<f32>, n: vec3<f32>, p: vec3<f32>) -> vec3<f32> {
    var recue = lights.ambient_color.rgb;
    for (var i = 0u; i < lights.n_directional_lights; i += 1u) {
        let vers = lights.directional_lights[i].direction_to_light.xyz;
        let face = saturate(dot(n, vers));
        if face > 0.0 {
            recue += lights.directional_lights[i].color.rgb * (0.318 * face * ombre_au_point(i, p, n, vers, 0.0));
        }
    }
    return c * recue * view.exposure;
}

// Ce que montre une surface unie, brume et courbe de la caméra comprises ; `ecran` : sa place à l'image.
fn montrer_unie(c: vec3<f32>, n: vec3<f32>, p: vec4<f32>, ecran: vec4<f32>) -> vec4<f32> {
    var pbr = pbr_input_new();
    pbr.world_position = p;
    pbr.frag_coord = ecran;
    pbr.material.flags |= STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT;
    return main_pass_post_lighting_processing(pbr, vec4(lumiere_unie(c, n, p.xyz), 1.0));
}

// Lumière d'un matériau : celle de Bevy, ou la simple. Une lampe s'ajoute telle quelle.
fn lumiere(pbr: PbrInput) -> vec4<f32> {
@if(UNIES) {
    let c = pbr.material.base_color;
    return vec4(lumiere_unie(c.rgb * pbr.diffuse_occlusion, pbr.N, pbr.world_position.xyz) + pbr.material.emissive.rgb, c.a);
}
@if(!UNIES)
    return apply_pbr_lighting(pbr);
}

// Lumière de Bevy, plus le liseré des contours et la lumière qui entre dans la matière. La caméra regarde de haut : le
// contre-jour compte dès que le soleil est devant elle, sans qu'elle ait à le viser.
fn eclairer(pbr: PbrInput, m: Matiere) -> vec4<f32> {
@if(UNIES)
    return lumiere(pbr);
    return completer(pbr, m, apply_pbr_lighting(pbr), 0.0);
}

// La même, pour un feuillage : il couvre l'écran de bien des couches, et son ombre se lit une fois pour toutes, sans
// pénombre. La lumière de Bevy arrive sans ombre, on en ôte ce que l'ombre cache.
fn eclairer_feuillage(pbr: PbrInput, m: Matiere) -> vec4<f32> {
@if(UNIES)
    return lumiere(pbr);
    var clair = pbr;
    clair.flags &= ~MESH_FLAGS_SHADOW_RECEIVER_BIT;
    return completer(pbr, m, apply_pbr_lighting(clair), 1.0);
}

// Ajoute à `lumiere` ce que la matière en fait ; `ombrer` : 1 si les ombres y manquent encore.
fn completer(pbr: PbrInput, m: Matiere, lumiere: vec4<f32>, ombrer: f32) -> vec4<f32> {
    let diffusion = effets.lumieres.x;
    let contour = pow(1.0 - saturate(dot(pbr.N, pbr.V)), 4.0) * m.lisere * effets.surfaces.w;
    var ajout = 0.3 * contour * lights.ambient_color.rgb * pbr.diffuse_occlusion;
    for (var i = 0u; i < lights.n_directional_lights; i += 1u) {
        let vers = lights.directional_lights[i].direction_to_light.xyz;
        let face = dot(pbr.N, vers);
        let contre = pow(saturate(0.35 + 0.65 * dot(-pbr.V, vers)), 2.0);
        let debord = max(saturate((face + m.debord) / (1.0 + m.debord)) - saturate(face), 0.0);
        let entree = vec3(debord) + m.traverse * (0.35 * saturate(-face) + 0.65 * contre);
        let part = vec3(contour * contre * saturate(face + 0.4)) + diffusion * pbr.material.base_color.rgb * entree;
        let directe = ombrer * saturate(face) * pbr.material.base_color.rgb;
        if max(max(part.r, max(part.g, part.b)), directe.g) > 0.002 {
            let jour = ombre(i, pbr, vers, m.epaisseur);
            ajout += (part * jour - directe * (1.0 - jour)) * lights.directional_lights[i].color.rgb * 0.318;
        }
    }
    return vec4(max(lumiere.rgb + ajout * view.exposure, vec3(0.0)), lumiere.a);
}
