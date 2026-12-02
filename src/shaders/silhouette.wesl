// Silhouettes à travers les murs (C-06, module `silhouettes`) : chaque véhicule
// et chaque zombie est dessiné une seconde fois, après les objets opaques, avec
// ce fragment. Il ne garde un pixel que si la prépasse de profondeur y voit un
// obstacle (mur, toit, relief) nettement devant l'objet ; sinon l'objet est déjà
// visible et le pixel est écarté. Trame d'un pixel sur deux, comme le tramage
// des bâtiments : cohérent avec le pixel art.
//
// Profondeur de référence : celle du fragment (zombies, minces), ou celle de
// l'origine de la pièce, écrite par `silhouette_vehicule.wesl` dans
// world_normal.x (véhicules : leurs propres faces avant ne doivent pas compter
// comme un obstacle) ; world_normal.y porte alors l'échelle de la pièce.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::view_transformations::{position_world_to_view, depth_ndc_to_view_z};
@if(DEPTH_PREPASS)
import bevy_pbr::prepass::utils::prepass_depth;

// Couleur (linéaire, alpha compris).
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> couleur: vec4<f32>;
// x : marge (m) ; y : 1 si la référence vient du vertex shader (véhicules).
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> reglage: vec4<f32>;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    var cache = false;
@if(DEPTH_PREPASS) {
        let origine = reglage.y > 0.5;
        let ici = -position_world_to_view(in.world_position.xyz).z;
        let reference = select(ici, in.world_normal.x, origine);
        let marge = reglage.x * select(1.0, in.world_normal.y, origine);
        let obstacle = -depth_ndc_to_view_z(prepass_depth(in.position, 0u));
        cache = obstacle < reference - marge;
    }
    let px = vec2<u32>(in.position.xy);
    if !cache || ((px.x + px.y) & 1u) == 1u {
        discard;
    }
    return couleur;
}
