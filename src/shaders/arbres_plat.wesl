// Arbres (B-04, E-01) : textures peintes du modèle (`arbres.p24t`). Chaque
// sommet porte son uv et sa couche (alpha de la couleur) : écorce opaque ou
// feuillage découpé (transparence en tout ou rien), de la couleur de la saison. Les normales sont celles du
// modèle, lisses : tubes des branches, enveloppe arrondie du feuillage. Le
// reste est la lumière de Bevy.

import bevy_pbr::render::pbr_fragment::pbr_input_from_standard_material;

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

@group(constants::MATERIAL_BIND_GROUP) @binding(101) var textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var echantillon: sampler;

// Saisons (A-11, `crate::saisons`), une ligne par couche de texture ; le même code dans `arbres_plat.wesl` et
// `arbres_prepasse.wesl` (un essai le vérifie). teinte : couleur d'automne (rgb), part des feuilles qui l'ont prise (w) ;
// chute : part des feuilles tombées (x), couche de leurs rameaux nus (y), et celle de la houppe nue des silhouettes
// lointaines (z) ; y négatif : elles ne tombent pas. Une part déborde de 0 à 1, chaque arbre a son retard.
struct Saison {
    teinte: vec4<f32>,
    chute: vec4<f32>,
}
struct Saisons {
    couches: array<Saison, 128>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var<uniform> saisons: Saisons;

const RETARD: f32 = 0.5;
const RAMEAU: vec3<f32> = vec3(0.22, 0.18, 0.145);

// Couleur et découpe d'un point : `couche`, l'alpha de la couleur du sommet (couche de texture, plus un quart pour le
// feuillage d'une silhouette) ; `alea`, le tirage de l'arbre (0 à 1). Couche d'hiver : clarté du rameau (r), tirage de la
// feuille qui était là (g), rameau (a) ; une feuille colore puis tombe entière, selon son tirage.
fn feuillage(uv: vec2<f32>, couche: f32, alea: f32) -> vec4<f32> {
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let k = i32(couche + 0.5);
    let texel = textureSample(textures, echantillon, uv, k);
    let s = saisons.couches[clamp(k, 0, 127)];
    let retard = (alea - 0.5) * RETARD;
    let prises = s.teinte.w + retard;
    let tombees = s.chute.x + retard;
    if s.chute.y < 0.0 || max(prises, tombees) <= 0.0 {
        return texel;
    }
    let nue = select(s.chute.y, s.chute.z, fract(couche + 0.5) > 0.6);
    let hiver = textureSampleGrad(textures, echantillon, uv, i32(nue + 0.5), dx, dy);
    if hiver.g < tombees * 1.01 {
        return vec4(RAMEAU * hiver.r, hiver.a);
    }
    // Teinte d'une feuille de luminance moyenne (0,2), éclaircie ou assombrie comme elle.
    let automne = s.teinte.rgb * dot(texel.rgb, vec3(0.2126, 0.7152, 0.0722)) * 5.0;
    return vec4(mix(texel.rgb, automne, smoothstep(0.0, 0.6, prises * 1.6 - hiver.g)), texel.a);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    // Tirage de l'arbre, posé par `arbres.wesl`.
    var alea = 0.5;
@if(VERTEX_UVS_B)
    alea = in.uv_b.y;
    let texel = feuillage(in.uv, in.color.a, alea);
    if texel.a < 0.5 {
        discard;
    }
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = vec4(texel.rgb, 1.0);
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
