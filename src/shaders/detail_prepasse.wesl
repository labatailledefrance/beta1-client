// Bâtiments vus de près, prépasse (profondeur, ombres) : ferronneries et feuillages découpés
// comme dans `detail.wesl`, sinon ils feraient des ombres pleines. Bevy ne fait tourner ce
// fragment que pour le matériau en `AlphaMode::Mask` : les pièces pleines n'en ont pas besoin, sauf pour les normales de
// l'occlusion ambiante.

import bevy_pbr::prepass::io::VertexOutput;
@if(PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;

@group(constants::MATERIAL_BIND_GROUP) @binding(101) var echantillon: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var ajours: texture_2d_array<f32>;

const AJOUREES: u32 = 32u;

// Vrai si le fragment tombe dans un jour ; une couche pleine n'en a pas. La texture se lit comme dans
// `detail.wesl`, dérivées comprises : un fragment gardé ici et écarté là-bas laisserait un trou noir.
fn jour(in: VertexOutput) -> bool {
    let couche = u32(round(in.uv_b.x)) & 63u;
    let a = textureSampleGrad(ajours, echantillon, in.uv, max(couche, AJOUREES) - AJOUREES, dpdx(in.uv), dpdy(in.uv)).a;
    return couche >= AJOUREES && a < 0.5;
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if jour(in) {
        discard;
    }
    var out: FragmentOutput;
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
@if(NORMAL_PREPASS)
    out.normal = vec4(normalize(in.world_normal) * 0.5 + vec3(0.5), 1.0);
    return out;
}

@if(!PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    if jour(in) {
        discard;
    }
}
