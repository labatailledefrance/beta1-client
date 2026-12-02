// Façades, prépasse (profondeur, ombres) : les mêmes trous que `facade.wesl`
// (C-06), sinon la profondeur écrite cacherait encore l'unité derrière le mur.
// Le matériau est en `AlphaMode::Mask` pour que Bevy fasse tourner ce fragment.

import bevy_pbr::prepass::io::VertexOutput;
@if(PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;
import bevy_pbr::render::mesh_view_bindings::view;

// Trous (C-06, module `transparence`) : position dans le rendu (xyz) et rayon (w)
// des unités devant lesquelles les bâtiments sont tramés ; nombre_trous.x : combien.
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var<uniform> trous: array<vec4<f32>, 16>;
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var<uniform> nombre_trous: vec4<f32>;

// Vrai si le fragment en `p` (pixel `ecran`) est dans le tube d'un trou, devant
// son unité, et tombe sur un des trois pixels sur quatre écartés par la trame.
// Jamais en projection orthographique (ombres du soleil) : les ombres restent.
fn troue(p: vec3<f32>, ecran: vec2<f32>) -> bool {
    let px = vec2<u32>(ecran);
    if (px.x & 1u) == 0u && (px.y & 1u) == 0u {
        return false;
    }
    if view.clip_from_view[3][3] == 1.0 {
        return false;
    }
    let c = view.world_position;
    let n = u32(nombre_trous.x);
    for (var i = 0u; i < n; i++) {
        let u = trous[i].xyz - c;
        let l = length(u);
        let t = dot(p - c, u) / max(l, 1e-3);
        // Devant l'unité (à plus d'un rayon), dans un tube de son rayon.
        if t > 0.0 && t < l - trous[i].w && length(p - c - u * (t / max(l, 1e-3))) < trous[i].w {
            return true;
        }
    }
    return false;
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if troue(in.world_position.xyz, in.position.xy) {
        discard;
    }
    var out: FragmentOutput;
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
    return out;
}

@if(!PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    if troue(in.world_position.xyz, in.position.xy) {
        discard;
    }
}
