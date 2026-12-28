// Moteur volumétrique (P-27), composition en pleine résolution : la scène, à l'ombre des nuages et des fumées
// au-dessus d'elle, vue à travers le volume (transmission), à l'exposition de l'œil, plus sa lumière,
// comprimée au-delà de 0,8 (la boule de feu va au blanc) ; puis le halo de la boule de feu.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

const NUEES: u32 = 10u;
// Extinction (1/m) de la fumée des incendies et de leur tête condensée : celles de `volumes.wesl`.
const SIGMA_PANACHE: f32 = 0.006;
const SIGMA_PYROCUMULUS: f32 = 0.012;
// Échantillons de fumée entre un point de la scène et le soleil.
const PAS_FUMEES: i32 = 10;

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

@group(0) @binding(0) var ecran: texture_2d<f32>;
@group(0) @binding(1) var vol: texture_2d<f32>;
@group(0) @binding(2) var lisse: sampler;
@group(0) @binding(3) var<uniform> u: Volumes;
@group(0) @binding(4) var prof: texture_depth_2d;
@group(0) @binding(5) var bruit: texture_3d<f32>;
@group(0) @binding(6) var echant: sampler;
@group(0) @binding(7) var carte_feux: texture_2d<f32>;
@group(0) @binding(8) var carte_nuages: texture_2d<f32>;

// Densité de la couche nuageuse, sans détail ; `p` absolu (repère du rendu). Même code dans `volumes.wesl` et
// `volumes_compose.wesl` : l'ombre au sol est celle du nuage qu'on voit.
fn forme(p: vec3<f32>) -> f32 {
    return clamp(masse(p) / 0.15, 0.0, 1.0);
}

// Hauteur au-dessus du sol de la vue : la Terre est ronde, ce qui est loin s'enfonce sous l'horizon (rayon un peu
// agrandi, l'air courbe la lumière).
fn hauteur(p: vec3<f32>) -> f32 {
    let r = p.xy - u.camera.xy;
    return p.z - u.champ.w + dot(r, r) / 14.8e6;
}

// Le temps qu'il fait en `xy` (`crate::nuages::champ`) : seuil du bruit, base et sommet des nuages au-dessus du sol (m),
// force de l'orage.
fn temps_en(xy: vec2<f32>) -> vec4<f32> {
    let uv = (xy - u.champ.xy) / (2.0 * u.champ.z) + 0.5;
    return textureSampleLevel(carte_nuages, echant, clamp(uv, vec2(0.01), vec2(0.99)), 0.0);
}

// Ce que le nuage a de matière en `p` : négatif, il n'y en a pas. Le motif change de maille en maille : deux bruits de
// périodes différentes, choisis par un troisième, bien plus large, qui fait aussi des bancs et des trouées.
fn masse(p: vec3<f32>) -> f32 {
    let c = temps_en(p.xy);
    let z = hauteur(p);
    if c.x > 0.8 || z < c.y || z > max(c.z, 11500.0 * ceil(c.w)) {
        return -1.0;
    }
    let q = p + vec3(u.defile.xy, 0.0);
    let large = textureSampleLevel(bruit, echant, vec3(q.xy / 33000.0, 0.37), 0.0);
    // Un orage : des tours, dans une couche, dont la tête s'étale ; leurs flancs bourgeonnent.
    var tours = 0.0;
    var cime = 0.0;
    // Le relief des flancs ne se lit que là où il peut changer quelque chose : ni loin d'une tour, ni dans son cœur.
    let pied = 0.62 - 0.34 * c.w;
    if c.w > 0.0 && large.r > pied - 0.37 {
        let flanc = textureSampleLevel(bruit, echant, vec3(q.yx / 11000.0, z / 9000.0), 0.0).g;
        var n = large.r + 0.22 * (flanc - 0.5);
        if n > pied - 0.26 && n < pied + 0.32 {
            n += 0.2 * (textureSampleLevel(bruit, echant, vec3(q.xy, z * 1.2) / 4300.0, 0.0).r - 0.5);
        }
        let t = tour(n, z, pied, c.w);
        tours = t.x;
        cime = t.y;
    }
    if z > c.z && tours <= 0.0 {
        return -1.0;
    }
    let sommet = mix(c.z, cime, tours);
    let h = (z - c.y) / max(sommet - c.y, 1.0);
    let profil = smoothstep(0.0, 0.12, h) * (1.0 - smoothstep(0.55, 1.0, mix(h, 0.7 * h, tours)));
    let a = textureSampleLevel(bruit, echant, vec3(q.xy / 9000.0, z / 3000.0), 0.0).r;
    let b = textureSampleLevel(bruit, echant, vec3(q.yx / 11000.0, z / 3000.0 + 0.5), 0.0).r;
    let n = mix(a, b, smoothstep(0.4, 0.6, large.g));
    let couvert = clamp((0.45 - c.x) / 0.45, 0.0, 1.0);
    let banc = (0.5 - large.b) * 0.5 * couvert * (1.0 - couvert);
    return n * profil - mix(c.x + banc, 0.12, tours) + 0.25 * tours * profil;
}

// Part de tour d'orage (0 à 1) là où le bruit large vaut `n`, à la hauteur `z`, sous un orage de force `force`, dont
// le bruit passe `pied` au pied des tours ; puis la hauteur (m) où elle monte, moindre sur ses bords : une tête ronde.
fn tour(n: f32, z: f32, pied: f32, force: f32) -> vec2<f32> {
    let enclume = 0.16 * smoothstep(7000.0, 9500.0, z);
    let bord = pied + 0.08 * smoothstep(1500.0, 6500.0, z) - enclume;
    let cime = 8000.0 + 3500.0 * sqrt(saturate((n - pied + 0.08) / 0.3));
    return vec2(smoothstep(bord, bord + 0.06, n) * smoothstep(0.0, 0.25, force), cime);
}

// Part de la lumière du soleil que la couche arrête au-dessus de ce point de la scène.
fn ombre(p: vec3<f32>) -> f32 {
    let c = temps_en(p.xy);
    let bas = max(u.champ.w + c.y, p.z);
    let haut = u.champ.w + mix(c.z, 11500.0, ceil(c.w));
    if u.couche.w <= 0.0 || c.x > 0.8 || bas >= haut {
        return 0.0;
    }
    // Un soleil rasant ferait des ombres sans fin : sa pente est bornée.
    let s = normalize(u.soleil.xyz);
    let pente = s.xy / max(s.z, 0.25);
    var d = 0.0;
    for (var k = 0; k < 4; k++) {
        let z = mix(bas, haut, (f32(k) + 0.5) / 4.0);
        d += forme(vec3(p.xy + pente * (z - p.z), z));
    }
    return 1.0 - exp(-d / 4.0 * (haut - bas) * 0.015 * 0.5);
}

fn sat(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

// Carte des feux en `xy` (repère du rendu) : part en feu, part alentour, hauteur que la fumée a atteinte (m),
// altitude du sol (m).
fn feux_en(xy: vec2<f32>) -> vec4<f32> {
    let uv = (xy - u.feux.xy) / (2.0 * u.feux.z) + 0.5;
    let bord = 0.5 / f32(textureDimensions(carte_feux).x);
    return textureSampleLevel(carte_feux, echant, clamp(uv, vec2(bord), vec2(1.0 - bord)), 0.0);
}

// Fumée des grands incendies, sans bruit : celle qui est à la hauteur `h` vient d'un feu en amont du vent, et n'est pas
// plus haut que la carte ne le dit ; `trouble` (0 à 1, signé) déforme la colonne, de plus en plus en montant.
struct Panache {
    // Forme (0 à 1), ce qu'il en reste une fois diluée dans la traîne, hauteur au-dessus du sol (m), part en feu dessous.
    forme: f32,
    reste: f32,
    h: f32,
    feu: f32,
}

fn panache(p: vec3<f32>, trouble: vec2<f32>) -> Panache {
    var s: Panache;
    s.h = p.z - feux_en(p.xy).a;
    s.reste = 1.0;
    if s.h < 0.0 {
        return s;
    }
    let source = p.xy - u.vent_feux.xy * (s.h / u.vent_feux.z) + trouble * (150.0 + 0.22 * s.h);
    let ici = feux_en(source);
    s.feu = ici.r;
    // Près du sol, la fumée de chaque foyer ; plus haut, une seule masse, qui s'évase.
    let r = s.h / max(ici.b, 1.0);
    let f = mix(ici.r, ici.g, smoothstep(-400.0, 900.0, s.h));
    s.forme = sat(f * (5.0 + 22.0 * sat(r))) * (1.0 - smoothstep(0.8, 1.12, r));
    // Traîne : ce qui a fini de monter plus tôt, en amont, glisse à la hauteur atteinte.
    let pas = u.vent_feux.xy / max(length(u.vent_feux.xy), 0.1) * u.feux.w / 5.0;
    for (var k = 1; k <= 5; k++) {
        let a = feux_en(source - pas * f32(k));
        let e = (s.h / max(a.b, 1.0) - 0.86) / (0.18 + 0.04 * f32(k));
        let q = sat(a.g * 20.0) * sat(1.3 - 1.3 * e * e);
        if q > s.forme {
            s.forme = q;
            s.reste = 1.0 - 0.16 * f32(k);
        }
    }
    return s;
}

// Part de cette fumée qui s'est condensée : la tête blanche du pyrocumulus.
fn condensee(h: f32) -> f32 {
    return smoothstep(u.volutes.w, u.volutes.w + 500.0, h);
}

// Part de la lumière du soleil que la fumée des grands incendies arrête au-dessus de ce point de la scène.
fn ombre_des_fumees(p: vec3<f32>) -> f32 {
    let bas = max(p.z, u.vent_feux.w);
    if u.feux.w <= 0.0 || bas >= u.panache.w {
        return 0.0;
    }
    // La même pente bornée que pour les nuages. Le long du rayon, on compte en mètres montés.
    let s = normalize(u.soleil.xyz);
    let pente = s.xy / max(s.z, 0.25);
    let depart = p.xy + pente * (bas - p.z);
    // Ce que le rayon parcourt du cylindre où elles tiennent.
    let e = depart - u.panache.xy;
    let a = max(dot(pente, pente), 1e-4);
    let demi_b = dot(e, pente);
    let disc = demi_b * demi_b - a * (dot(e, e) - u.panache.z * u.panache.z);
    if disc <= 0.0 {
        return 0.0;
    }
    let entree = max((-demi_b - sqrt(disc)) / a, 0.0);
    let sortie = min((-demi_b + sqrt(disc)) / a, u.panache.w - bas);
    if sortie <= entree {
        return 0.0;
    }
    var d = 0.0;
    for (var k = 0; k < PAS_FUMEES; k++) {
        let monte = mix(entree, sortie, (f32(k) + 0.5) / f32(PAS_FUMEES));
        let f = panache(vec3(depart + pente * monte, bas + monte), vec2(0.0));
        d += f.forme * f.reste * 0.6 * mix(SIGMA_PANACHE, SIGMA_PYROCUMULUS, condensee(f.h));
    }
    return 1.0 - exp(-d / f32(PAS_FUMEES) * (sortie - entree) * sqrt(1.0 + a));
}

// Ce que l'ombre des nuages et des fumées laisse de la scène, de couleur `scene` à ce pixel : rien ne change au ciel, ni
// dans la brume ; sous leur fumée, les flammes (orange vif) gardent leur éclat.
fn eclaire(pixel: vec2<i32>, uv: vec2<f32>, scene: vec3<f32>) -> f32 {
    let z = textureLoad(prof, pixel, 0);
    if max(u.foyer.w, u.defile.z) <= 0.0 || z <= 1e-7 {
        return 1.0;
    }
    let w = u.monde_de_clip * vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, z, 1.0);
    let p = w.xyz / w.w;
    let clarte = exp(-u.ciel.w * length(p - u.camera.xyz));
    var reste = 1.0;
    if u.foyer.w > 0.0 {
        reste *= 1.0 - u.foyer.w * ombre(p) * clarte;
    }
    if u.defile.z > 0.0 {
        let flamme = smoothstep(0.35, 0.7, scene.r - scene.b);
        reste *= 1.0 - u.defile.z * ombre_des_fumees(p) * clarte * (1.0 - flamme);
    }
    return reste;
}

fn compresser(c: vec3<f32>) -> vec3<f32> {
    let m = max(max(c.r, c.g), c.b);
    if m <= 0.8 {
        return c;
    }
    let k = (0.8 + 0.2 * (1.0 - exp(-(m - 0.8) / 0.2))) / m;
    // Très lumineux : vers le blanc.
    return mix(c * k, vec3(1.0), clamp((m - 1.0) / 12.0, 0.0, 1.0));
}

// Le volume à ce pixel. Sur le ciel, la moyenne de ce qui l'entoure : le grain du tirage du pas s'y fond ; sur un objet,
// non, le ciel derrière lui en baverait.
fn volume(uv: vec2<f32>, pixel: vec2<i32>) -> vec4<f32> {
    if textureLoad(prof, pixel, 0) > 1e-7 {
        return textureSampleLevel(vol, lisse, uv, 0.0);
    }
    let d = 1.0 / vec2<f32>(textureDimensions(vol));
    return 0.25 * (textureSampleLevel(vol, lisse, uv + d * vec2(0.4, 1.0), 0.0)
        + textureSampleLevel(vol, lisse, uv + d * vec2(-1.0, 0.4), 0.0)
        + textureSampleLevel(vol, lisse, uv + d * vec2(-0.4, -1.0), 0.0)
        + textureSampleLevel(vol, lisse, uv + d * vec2(1.0, -0.4), 0.0));
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(ecran));
    let scene = textureLoad(ecran, vec2<i32>(in.position.xy), 0).rgb;
    let v = volume(in.uv, vec2<i32>(in.position.xy));
    // Exposition (x) : la scène s'assombrit quand l'œil s'adapte à la boule de feu ; le volume
    // l'a déjà appliquée à sa lumière diffusée, pas à l'émission de la boule.
    let sol = scene * eclaire(vec2<i32>(in.position.xy), in.uv, scene);
    var c = sol * v.a * u.eclair.x + compresser(v.rgb);
    // Halo de la boule de feu (éblouissement), si elle est devant la caméra.
    if u.eclair.y > 0.0 {
        let dp = (in.uv - u.eclair.zw) * vec2(dims.x / dims.y, 1.0);
        let r = length(dp);
        let halo = u.eclair.y * (0.35 / (1.0 + pow(r / 0.04, 2.0)) + 0.25 * exp(-r / 0.25));
        c += vec3(1.0, 0.93, 0.82) * halo;
    }
    // Léger tramage : pas d'anneaux dans les dégradés (halo, ciel) après la palette.
    let tr = fract(52.9829189 * fract(dot(in.position.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
    // L'alpha dit à la passe pixel art ce que ce pixel montre encore de la scène.
    return vec4(clamp(c + vec3(tr * 3.0 / 255.0), vec3(0.0), vec3(1.0)), v.a);
}
