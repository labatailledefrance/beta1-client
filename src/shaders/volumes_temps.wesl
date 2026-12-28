// Moteur volumétrique (P-27), reprojection temporelle : la passe de volume n'a calculé qu'un
// pixel sur quatre, par bloc de 2 × 2 (son image a un pixel par bloc) ; les autres reprennent l'historique, là où ce point du
// volume (à sa distance moyenne) était à l'image précédente, borné par les voisins frais (pas de
// traînée quand le nuage change) ; sinon, le voisin frais. Les pixels frais se mêlent peu à peu à
// l'historique (le grain du tirage du pas se moyenne). Quand tout change d'un coup (éclair, saut de
// caméra), l'image nouvelle passe seule, agrandie.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

const NUEES: u32 = 10u;

struct Nuee {
    pied: vec4<f32>,
    boule: vec4<f32>,
    tore: vec4<f32>,
    colonne: vec4<f32>,
    condensation: vec4<f32>,
    roule: vec4<f32>,
    vent: vec4<f32>,
}

struct Volumes {
    monde_de_clip: mat4x4<f32>,
    camera: vec4<f32>,
    soleil: vec4<f32>,
    lumiere: vec4<f32>,
    ciel: vec4<f32>,
    horizon: vec4<f32>,
    nuees: array<Nuee, NUEES>,
    eclair: vec4<f32>,
    couche: vec4<f32>,
    defile: vec4<f32>,
    relief: vec4<f32>,
    vent_haut: vec4<f32>,
    clip_avant: mat4x4<f32>,
    image: vec4<f32>,
    foyer: vec4<f32>,
    feux: vec4<f32>,
    panache: vec4<f32>,
    volutes: vec4<f32>,
    vent_feux: vec4<f32>,
    champ: vec4<f32>,
    foudre: vec4<f32>,
}

@group(0) @binding(0) var nouveau: texture_2d<f32>;
@group(0) @binding(1) var nouveau_d: texture_2d<f32>;
@group(0) @binding(2) var avant: texture_2d<f32>;
@group(0) @binding(3) var avant_d: texture_2d<f32>;
@group(0) @binding(4) var echant: sampler;
@group(0) @binding(5) var<uniform> u: Volumes;

struct Sortie {
    @location(0) couleur: vec4<f32>,
    @location(1) distance: vec4<f32>,
}

fn sortie(c: vec4<f32>, d: f32) -> Sortie {
    var s: Sortie;
    s.couleur = c;
    s.distance = vec4(d);
    return s;
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> Sortie {
    let px = vec2<i32>(in.position.xy);
    let dims = vec2<i32>(textureDimensions(avant));
    let m = dims - vec2(1);
    // Le bloc de 2 × 2 de ce pixel : un pixel de l'image nouvelle, calculé à l'une de ses quatre places.
    let petite = vec2<i32>(textureDimensions(nouveau)) - vec2(1);
    let bloc = px / 2;
    if u.image.z > 0.5 {
        let uv = in.position.xy * 0.5 / vec2<f32>(petite + 1);
        return sortie(textureSampleLevel(nouveau, echant, uv, 0.0), textureLoad(nouveau_d, bloc, 0).x);
    }
    var decalages = array<vec2<i32>, 4>(vec2(0, 0), vec2(1, 1), vec2(1, 0), vec2(0, 1));
    let ecart = (px & vec2(1)) - decalages[u32(u.image.y) & 3u];
    let frais = all(ecart == vec2(0));
    // Les pixels frais qui entourent celui-ci, de tous les côtés : bornes.
    var mini = vec4(1.0e9);
    var maxi = vec4(-1.0e9);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            // Hors de sa ligne ou de sa colonne, les frais sont d'un côté dans ce bloc, de l'autre dans le voisin.
            if (ecart.x != 0 && i == -ecart.x) || (ecart.y != 0 && j == -ecart.y) {
                continue;
            }
            let c = textureLoad(nouveau, clamp(bloc + vec2(i, j), vec2(0), petite), 0);
            mini = min(mini, c);
            maxi = max(maxi, c);
        }
    }
    let c_ici = textureLoad(nouveau, bloc, 0);
    let d_ici = textureLoad(nouveau_d, bloc, 0).x;
    // Le point du volume vu par ce pixel, à sa distance moyenne, à l'image précédente.
    let ndc = vec2(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let w = u.monde_de_clip * vec4(ndc, 0.5, 1.0);
    let dir = normalize(w.xyz / w.w - u.camera.xyz);
    let d = min(d_ici, 200000.0);
    let c = u.clip_avant * vec4(u.camera.xyz + dir * d, 1.0);
    var ok = false;
    var hist = vec4(0.0);
    var d_hist = d;
    if c.w > 0.0 {
        let n = c.xy / c.w;
        let uvp = vec2(n.x * 0.5 + 0.5, 0.5 - n.y * 0.5);
        if all(uvp >= vec2(0.0)) && all(uvp <= vec2(1.0)) {
            hist = textureSampleLevel(avant, echant, uvp, 0.0);
            d_hist = textureLoad(avant_d, clamp(vec2<i32>(uvp * vec2<f32>(dims)), vec2(0), m), 0).x;
            ok = true;
        }
    }
    // Bornée par les voisins frais : rien de ce qui a disparu ne reste. La marge suit leur lumière : fixe, elle
    // cernerait les nuages de tirets la nuit.
    let marge = (maxi - mini) * 0.1 + maxi * 0.02;
    hist = clamp(hist, mini - marge, maxi + marge);
    if frais {
        return sortie(select(c_ici, mix(hist, c_ici, 0.12), ok), d_ici);
    }
    if ok {
        return sortie(hist, d_hist);
    }
    return sortie(c_ici, d_ici);
}
