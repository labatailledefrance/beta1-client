// Routes et ponts, prépasse (profondeur, ombres) : percés comme dans `routes.wesl`, sinon la chaussée
// disparue cacherait encore le fond du cratère et ferait de l'ombre. Bevy ne fait tourner ce fragment
// que pour le matériau en `AlphaMode::Mask`, donc quand il y a des trous (`rendu::percer`), ou pour les normales de
// l'occlusion ambiante.

import bevy_pbr::prepass::io::VertexOutput;
@if(PREPASS_FRAGMENT)
import bevy_pbr::prepass::io::FragmentOutput;

@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> rails: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var<uniform> trous: array<vec4<f32>, 64>;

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

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if perce(in.world_position.xyz) {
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
    if perce(in.world_position.xyz) {
        discard;
    }
}
