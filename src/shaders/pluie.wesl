// Pluie et neige (A-11) : quelques milliers de traits ou de flocons dans une
// boîte autour de la caméra. Chaque particule a une graine (position dans la
// boîte) ; elle tombe avec le vent, et sa position est ramenée dans la boîte
// centrée sur la caméra : la pluie paraît infinie pour un coût fixe. La part
// de particules visibles suit l'intensité reçue du serveur.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};

struct Sommet {
    // xy : coin du quad (x de −1 à 1, y de 0 à 1).
    @location(0) coin: vec3<f32>,
    // Graine : position dans la boîte (0 à 1) et rang de visibilité (0 à 1).
    @location(1) graine_a: vec2<f32>,
    @location(2) graine_b: vec2<f32>,
};

struct Sortie {
    @builtin(position) clip: vec4<f32>,
    @location(0) coin: vec2<f32>,
};

// x : part visible ; y : 1 pour la neige ; z : temps (s, borné sur le CPU) ; w : côté de la boîte (m).
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> reglage: vec4<f32>;
// Vitesse de l'eau (m/s, repère du rendu) : vent et chute ; w : longueur d'un trait (m).
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> chute: vec4<f32>;
// Teinte ; w : opacité.
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> teinte: vec4<f32>;

@vertex
fn vertex(s: Sommet) -> Sortie {
    var out: Sortie;
    out.coin = s.coin.xy;
    if s.graine_b.y > reglage.x {
        // Particule éteinte : hors de l'écran.
        out.clip = vec4(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    let cam = view.world_position;
    let boite = reglage.w;
    let v = chute.xyz;
    // Flocons : un peu de dérive propre à chacun.
    let derive = reglage.y * vec3(sin(reglage.z * 0.7 + s.graine_a.x * 40.0), cos(reglage.z * 0.6 + s.graine_a.y * 40.0), 0.0) * 0.6;
    let p = vec3(s.graine_a, s.graine_b.x) * boite + v * reglage.z + derive;
    var r = p - cam;
    r = r - boite * floor(r / boite + 0.5);
    let centre = cam + r;
    let axe = normalize(v);
    let vers_cam = normalize(cam - centre);
    let cote = normalize(cross(axe, vers_cam));
    let largeur = mix(0.012, 0.035, reglage.y);
    let longueur = chute.w;
    // Pluie : trait le long de la chute ; neige : petit carré face à la caméra.
    let haut = normalize(cross(cote, vers_cam));
    let long = mix(axe * longueur, haut * largeur * 2.0, reglage.y);
    let pos = centre + cote * s.coin.x * largeur + long * (s.coin.y - 0.5);
    out.clip = position_world_to_clip(pos);
    return out;
}

@fragment
fn fragment(e: Sortie) -> @location(0) vec4<f32> {
    var a = teinte.w;
    if reglage.y > 0.5 {
        // Flocon : disque doux.
        let q = vec2(e.coin.x, e.coin.y * 2.0 - 1.0);
        a *= smoothstep(1.0, 0.4, length(q));
    } else {
        // Trait : bords doux, extrémités effacées.
        a *= (1.0 - abs(e.coin.x)) * sin(e.coin.y * 3.14159);
    }
    if a <= 0.004 { discard; }
    return vec4(teinte.rgb, a);
}
