// Houle (module `houle`) : la même surface que celle où flottent les navires. Ses nombres viennent du processeur ; ici, il
// n'y a que leur somme. Le vertex shader de la mer (`mer_sommets.wesl`) la monte, `mer.wesl` en penche la normale et en
// fait blanchir les crêtes.

struct Houle {
    // xy : premier nœud de la carte de l'agitation (m, repère du rendu) ; z : nombre de vagues ; w : hauteur de la mer (m).
    cadre: vec4<f32>,
    // x : pointe des crêtes (par m) ; y : variance de la surface (m²) ; zw : distances (m) de l'œil où elle devient plate.
    forme: vec4<f32>,
    // x : niveau de la mer (m), que donne la marée.
    mer: vec4<f32>,
    // Par vague : nombre d'onde (rad par m), amplitude (m), phase (rad).
    ondes: array<vec4<f32>, 16>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(123) var<storage> houle: Houle;
// Agitation (0 contre la côte, 255 en pleine mer), quatre nœuds par mot, ligne 0 au sud.
@group(constants::MATERIAL_BIND_GROUP) @binding(124) var<storage> agitation: array<u32>;

// Carte de l'agitation : `houle::PAS` et `houle::COTE`.
const PAS: f32 = 20.0;
const COTE: i32 = 288;
// Au-delà des distances de `forme`, la lumière montre encore les vagues sur cette distance (m).
const LUEUR: f32 = 500.0;

// Niveau de la mer au repos (m), le même pour toute la vue.
fn niveau_de_la_mer() -> f32 {
    return houle.mer.x;
}

fn noeud(i: vec2<i32>) -> f32 {
    let k = u32(i.x + COTE * i.y);
    return f32((agitation[k >> 2u] >> (8u * (k & 3u))) & 255u) / 255.0;
}

// Agitation au point `p` (m, repère du rendu) ; 0 hors de la carte.
fn agitee(p: vec2<f32>) -> f32 {
    let q = (p - houle.cadre.xy) / PAS;
    let i = vec2<i32>(floor(q));
    if any(i < vec2(0)) || any(i >= vec2(COTE - 1)) {
        return 0.0;
    }
    let f = fract(q);
    let bas = mix(noeud(i), noeud(i + vec2(1, 0)), f.x);
    let haut = mix(noeud(i + vec2(0, 1)), noeud(i + vec2(1, 1)), f.x);
    return mix(bas, haut, f.y);
}

// Hauteur de la mer (m) au point `p`, même là où la distance efface ses vagues ; hors de la carte, celle du large.
fn hauteur_de_la_mer(p: vec2<f32>) -> f32 {
    let q = p - houle.cadre.xy;
    let bord = min(q, vec2(PAS * f32(COTE - 1)) - q);
    return houle.cadre.w * mix(1.0, agitee(p), smoothstep(0.0, 600.0, min(bord.x, bord.y)));
}

// De combien monte la surface (m) au point `p`, vu à la distance `d` (m).
fn monter(p: vec2<f32>, d: f32) -> f32 {
    if houle.cadre.z < 1.0 || d >= houle.forme.w {
        return 0.0;
    }
    let part = agitee(p) * (1.0 - smoothstep(houle.forme.z, houle.forme.w, d));
    if part <= 0.0 {
        return 0.0;
    }
    var h = 0.0;
    for (var k = 0u; k < u32(houle.cadre.z); k += 1u) {
        let o = houle.ondes[k];
        h += o.z * cos(dot(o.xy, p) - o.w);
    }
    return part * (h + houle.forme.x * (h * h - houle.forme.y));
}

struct Surface {
    // Pente (m par m).
    pente: vec2<f32>,
    // Hauteur, en demi-hauteurs de la mer : 1 sur une crête.
    crete: f32,
    // Hauteur de la mer ici (m) : 0 à l'abri.
    force: f32,
}

// La surface au point `p`, vue à la distance `d` ; `pas` : taille (m) d'un pixel, où une vague trop courte s'efface.
fn surface(p: vec2<f32>, d: f32, pas: f32) -> Surface {
    if houle.cadre.z < 1.0 || d >= houle.forme.w + LUEUR {
        return Surface(vec2(0.0), 0.0, 0.0);
    }
    let part = agitee(p) * (1.0 - smoothstep(houle.forme.z + LUEUR, houle.forme.w + LUEUR, d));
    if part <= 0.0 {
        return Surface(vec2(0.0), 0.0, 0.0);
    }
    var h = 0.0;
    var pente = vec2(0.0);
    for (var k = 0u; k < u32(houle.cadre.z); k += 1u) {
        let o = houle.ondes[k];
        let a = dot(o.xy, p) - o.w;
        h += o.z * cos(a);
        pente -= o.z * sin(a) * o.xy * (1.0 - smoothstep(0.5, 1.8, pas * length(o.xy)));
    }
    let pointe = houle.forme.x * (h * h - houle.forme.y);
    return Surface(
        part * pente * (1.0 + 2.0 * houle.forme.x * h),
        (h + pointe) / (0.5 * houle.cadre.w),
        part * houle.cadre.w,
    );
}
