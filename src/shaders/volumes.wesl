// Moteur volumétrique (E-01, P-27), passe en basse résolution : lancer de rayons dans la boule
// de feu, le champignon (tore qui roule, chapeau, enclume, lobes irréguliers, penché par le vent
// en altitude), la colonne, la jupe de poussière, la fumée de l'éclair et les panaches des feux
// (au-dessus du sol local : carte du relief), le nuage de condensation, la couche nuageuse de la
// météo et la fumée des grands incendies (carte des feux, `crate::panaches`). Sortie : lumière (rgb, au-delà de 1 pour la boule de feu) et transmission (a), arrêtées
// à la profondeur de la scène.
//
// Intégration : à chaque pas, opacité a = 1 − exp(−σρ ds), lumière += T·a·S, T *= 1 − a, où S
// est la fonction source : émission du corps noir (boule chaude), lueur des feux, lumière
// diffusée (soleil à travers le volume vers lui, ciel) à l'exposition de l'œil.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct Volumes {
    monde_de_clip: mat4x4<f32>,
    camera: vec4<f32>,
    soleil: vec4<f32>,
    lumiere: vec4<f32>,
    ciel: vec4<f32>,
    horizon: vec4<f32>,
    pied: vec4<f32>,
    boule: vec4<f32>,
    tore: vec4<f32>,
    colonne: vec4<f32>,
    condensation: vec4<f32>,
    roule: vec4<f32>,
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
}

@group(0) @binding(0) var prof: texture_depth_2d;
@group(0) @binding(1) var bruit: texture_3d<f32>;
@group(0) @binding(2) var echant: sampler;
@group(0) @binding(3) var<uniform> u: Volumes;
@group(0) @binding(4) var carte: texture_2d<f32>;
@group(0) @binding(5) var carte_feux: texture_2d<f32>;

const PI: f32 = 3.14159265;
// Extinction (1/m) pour une densité de 1.
const SIGMA_TETE: f32 = 0.012;
const SIGMA_BOULE: f32 = 0.05;
const SIGMA_COLONNE: f32 = 0.004;
const SIGMA_JUPE: f32 = 0.003;
const SIGMA_CONDENSATION: f32 = 0.004;
const SIGMA_FUMEE: f32 = 0.0035;
const SIGMA_ECLAIR: f32 = 0.004;
const SIGMA_COUCHE: f32 = 0.015;
const SIGMA_PANACHE: f32 = 0.006;
const SIGMA_PYROCUMULUS: f32 = 0.012;

fn hache(p: vec2<u32>) -> f32 {
    var v = p.x * 747796405u + p.y * 2891336453u + 12345u;
    v = ((v >> ((v >> 28u) + 4u)) ^ v) * 277803737u;
    v = (v >> 22u) ^ v;
    return f32(v & 0xffffu) / 65536.0;
}

fn b(p: vec3<f32>) -> vec4<f32> {
    return textureSampleLevel(bruit, echant, p, 0.0);
}

fn sat(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

// Altitude du sol (m), part des cases allumées et part floutée (≈ 500 m) en `xy` (repère du
// rendu), filtrées par le matériel ; hors de la carte : le sol du point zéro, pas de feu.
fn sol_feu(xy: vec2<f32>) -> vec3<f32> {
    let demi = u.relief.x;
    let n = f32(textureDimensions(carte).x);
    let uv = (xy - u.pied.xy) / (2.0 * max(demi, 1.0)) + 0.5;
    if demi < 1.0 || uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0 {
        return vec3(u.pied.z, 0.0, 0.0);
    }
    let bord = 0.5 / n;
    return textureSampleLevel(carte, echant, clamp(uv, vec2(bord), vec2(1.0 - bord)), 0.0).rgb;
}

// Couleur (linéaire, maximum 1) d'un corps noir à `k` kelvins (approximation de Tanner Helland).
fn corps_noir(k: f32) -> vec3<f32> {
    let t = clamp(k, 1000.0, 40000.0) / 100.0;
    var r = 1.0;
    var g = 0.0;
    var bl = 1.0;
    if t <= 66.0 {
        g = sat(0.39008157 * log(t) - 0.63184144);
    } else {
        r = sat(1.29293618 * pow(t - 60.0, -0.1332047592));
        g = sat(1.12989086 * pow(t - 60.0, -0.0755148492));
    }
    if t < 66.0 {
        bl = select(sat(0.54320679 * log(t - 10.0) - 1.19625409), 0.0, t <= 19.0);
    }
    return pow(vec3(r, g, bl), vec3(2.2));
}

// Luminance émise par une surface à `k` kelvins, dans les unités de l'image : T⁴ et part
// visible du spectre (efficacité lumineuse, qui s'effondre sous 2 000 K).
fn emission(k: f32) -> vec3<f32> {
    if k < 700.0 {
        return vec3(0.0);
    }
    let x = k / 6500.0;
    let visible = exp(-1.6 * (6600.0 / k - 1.0));
    return corps_noir(k) * 200.0 * x * x * x * x * visible;
}

// Dérive du nuage avec l'altitude : le vent en altitude l'emporte, d'autant plus haut qu'il monte.
fn derive(z: f32) -> vec2<f32> {
    let haut = max(u.tore.x + u.tore.z, u.condensation.w + 1.0);
    return u.vent_haut.xy * u.pied.w * 0.6 * smoothstep(u.condensation.w * 0.5, haut, z);
}

// Tête du champignon (boule de feu, puis tore, chapeau, enclume) ; `q0` relatif au point zéro au sol.
// Rend (densité, distance normalisée au cœur).
fn tete(q0: vec3<f32>, detail: bool) -> vec2<f32> {
    let m = u.roule.y;
    var q = q0 - vec3(derive(q0.z), 0.0);
    let zc = mix(u.boule.x, u.tore.x, m);
    let r = max(mix(u.boule.y, u.tore.z, m), 1.0);
    let grand = u.tore.y * m;
    let e = u.tore.w;
    let sx = 1.0 + 0.6 * e;
    let sz = 1.0 - 0.2 * e;
    // Borne sans la déformation (qui déplace d'au plus ~0,9 r) : loin de la tête, rien à lire.
    let l0 = vec3(q.xy / sx, (q.z - zc) / sz);
    let d0 = length(vec2(length(l0.xy) - grand, l0.z)) / r;
    let dome0 = length(vec3(l0.xy / max(grand + 0.35 * r, 1.0), (l0.z - 0.2 * r) / (0.85 * r)));
    if min(d0, mix(d0, dome0, m)) > 2.4 {
        return vec2(0.0, 3.0);
    }
    // Déformation à grande échelle : lobes, asymétrie ; jamais un tore lisse.
    let w1 = b(q / (2.6 * r) + vec3(0.13, 0.71, 0.29));
    let w2 = b(q / (2.6 * r) + vec3(0.61, 0.07, 0.83));
    let dw = vec3(w1.r - 0.5, w2.r - 0.5, w1.g - 0.55);
    q += dw * r * (0.25 + 0.75 * m);
    let l = vec3(q.xy / sx, (q.z - zc) / sz);
    let rho = length(l.xy);
    let s = vec2(rho - grand, l.z);
    let dt = length(s) / r;
    // Chapeau : le centre du tore se remplit par le haut.
    let dome = length(vec3(l.xy / max(grand + 0.35 * r, 1.0), (l.z - 0.2 * r) / (0.85 * r)));
    let d = min(dt, mix(dt, dome, m));
    if d > 1.45 {
        return vec2(0.0, d);
    }
    // Roulement : le bruit suit la rotation du tore dans son plan méridien.
    let a = u.roule.x;
    let sr = vec2(cos(a) * s.x - sin(a) * s.y, sin(a) * s.x + cos(a) * s.y);
    let er = select(vec2(1.0, 0.0), l.xy / rho, rho > 1.0);
    let p = vec3(er * (grand + sr.x), sr.y);
    let n = b(p / (1.6 * r) + vec3(0.37, 0.11, 0.73));
    // Bosses en chou-fleur à deux échelles (Worley), creusées dans la forme.
    let bosses = 0.6 * n.g + 0.4 * n.b;
    let forme = smoothstep(1.2, 0.35, d);
    // Stabilisé, le nuage s'adoucit : moins de bosses, bords effilochés plutôt qu'en chou-fleur.
    let doux = smoothstep(150.0, 600.0, u.pied.w);
    var dens = sat((forme - (1.0 - n.r) * 0.3 - (1.0 - bosses) * 0.15 * (1.0 - 0.7 * doux)) / (0.35 + 0.25 * doux));
    if detail && dens > 0.0 {
        let h = b(p / (0.45 * r) + vec3(0.0, 0.0, -u.camera.w * 0.01));
        dens = sat(dens - (1.0 - h.g) * 0.3 * (1.0 - 0.6 * doux) * (1.0 - dens));
    }
    return vec2(dens, d);
}

// Colonne de poussière aspirée du sol : `h` hauteur au-dessus du sol local.
fn colonne(q: vec3<f32>, h: f32) -> f32 {
    let sommet = u.colonne.x;
    if sommet < 1.0 || q.z > sommet + 400.0 || h < -30.0 {
        return 0.0;
    }
    let rc = u.colonne.y * (1.0 + 1.8 * exp(-h / 300.0));
    let dr = derive(q.z);
    if length(q.xy - dr) > 2.0 * rc {
        return 0.0;
    }
    // Axe qui ondule à peine, et que le vent en altitude penche comme la tête.
    let ond = vec2(b(vec3(0.1, 0.2, q.z / 2500.0)).r, b(vec3(0.6, 0.9, q.z / 2500.0)).r) - vec2(0.5);
    let axe = ond * 0.35 * u.colonne.y + dr;
    let qa = vec3(q.xy - axe, q.z);
    let n = b(vec3(qa.xy, q.z - u.pied.w * 45.0) / (1.4 * u.colonne.y) + vec3(0.5, 0.2, 0.9));
    let d = length(qa.xy) / (rc * (0.8 + 0.4 * n.r));
    let haut = smoothstep(sommet + 400.0, sommet - 300.0, q.z);
    return sat(((1.0 - d) * 2.0) * haut * (0.3 + 0.9 * n.g) - 0.1);
}

// Jupe de poussière soulevée par le front de choc, au ras du sol local.
fn jupe(q: vec3<f32>, h: f32) -> f32 {
    let rs = u.colonne.z;
    let hs = u.colonne.w;
    if hs < 1.0 || u.roule.z < 0.01 || h > 4.0 * hs || h < -30.0 {
        return 0.0;
    }
    let rh = length(q.xy);
    let anneau = length(vec2((rh - rs) / (1.5 * hs), h / hs));
    // Derrière le front, la poussière retombe : un voile léger, en lambeaux.
    let voile = select(0.0, 0.07 * exp(-max(h, 0.0) / hs), rh < rs);
    let n = b(vec3(q.xy, h) / (3.0 * hs) + vec3(u.pied.w * 0.02, 0.0, 0.0));
    return (sat(sat(1.0 - anneau) * (0.3 + 0.9 * n.r) - 0.15) + sat(voile * (2.0 * n.g - 0.6))) * u.roule.z;
}

// Fumée de l'éclair : tout ce qui voit la boule fume en une ou deux secondes, en nappe basse.
fn fumee_eclair(q: vec3<f32>, h: f32) -> f32 {
    let r = u.relief.z;
    let t = u.pied.w;
    if r < 1.0 || h > 250.0 || h < -30.0 {
        return 0.0;
    }
    let apparition = smoothstep(0.3, 2.5, t) * (1.0 - smoothstep(40.0, 240.0, t));
    if apparition <= 0.0 {
        return 0.0;
    }
    let rh = length(q.xy);
    let n = b(vec3(q.xy / 260.0, h / 90.0 - t * 0.03) + vec3(0.7, 0.2, 0.5));
    let dens = smoothstep(r, 0.55 * r, rh) * exp(-max(h, 0.0) / 60.0);
    // Seulement là où le bruit dépasse un seuil : des volutes, l'air clair entre elles.
    return sat((n.r - 0.62) * 3.0) * dens * 0.35 * apparition;
}

// Panaches des feux allumés par l'éclair : montent de la carte des feux, dérivent sous le vent.
// Rend (densité, lueur des flammes à la base).
fn fumee(p: vec3<f32>, h: f32) -> vec2<f32> {
    let t = u.pied.w - 1.5;
    if u.relief.y < 0.5 || t <= 0.0 || h < -30.0 {
        return vec2(0.0);
    }
    let hmax = min(4500.0, 9.0 * t);
    if h > hmax + 400.0 {
        return vec2(0.0);
    }
    // Montée d'environ 6 m/s : la fumée à `h` vient d'un feu en amont du vent.
    let source = p.xy - u.vent_haut.xy * (max(h, 0.0) / 6.0) * 0.5;
    let sf = sol_feu(source);
    // Près du sol, les colonnes de chaque foyer ; plus haut, elles se fondent en une masse.
    let f = mix(sf.y, sf.z, smoothstep(0.0, 1500.0, h));
    if f < 0.003 {
        return vec2(0.0);
    }
    // Bruit étiré vers le haut : des colonnes qui montent, pas une nappe.
    let n = b(vec3(p.xy / 700.0, (p.z - u.pied.w * 6.0) / 2600.0) + vec3(0.3, 0.6, 0.1));
    let colonne = sat(f * 6.0);
    let profil = smoothstep(hmax + 400.0, hmax * 0.75, h) * (0.6 + 0.4 * exp(-max(h, 0.0) / 3000.0));
    let dens = sat(colonne * profil * (0.35 + 1.1 * n.r) - 0.08);
    // Lueur des flammes à la base : nette la nuit, discrète de jour.
    let lueur = sat(sf.y * 4.0) * exp(-max(h, 0.0) / 50.0) * smoothstep(0.0, 4.0, t) * (1.0 - 0.85 * u.soleil.w);
    return vec2(dens, lueur);
}

fn condensation(q: vec3<f32>) -> f32 {
    let op = u.condensation.z;
    if op < 0.01 {
        return 0.0;
    }
    let c = vec3(0.0, 0.0, u.condensation.w);
    let d = abs(length(q - c) - u.condensation.x) / max(u.condensation.y, 1.0);
    if d > 1.0 {
        return 0.0;
    }
    let n = b((q - c) / (0.6 * u.condensation.x));
    return sat(1.0 - d) * op * (0.4 + 0.8 * n.g);
}

// Densité de la couche nuageuse, sans détail ; `p` absolu (repère du rendu). Même code dans `volumes.wesl` et
// `volumes_compose.wesl` : l'ombre au sol est celle du nuage qu'on voit.
fn forme(p: vec3<f32>) -> f32 {
    let h = (p.z - u.couche.y) / max(u.couche.z - u.couche.y, 1.0);
    let profil = smoothstep(0.0, 0.12, h) * (1.0 - smoothstep(0.55, 1.0, h));
    let q = (p + vec3(u.defile.xy, 0.0)) / vec3(9000.0, 9000.0, 3000.0);
    let n = textureSampleLevel(bruit, echant, q, 0.0).r;
    return clamp((n * profil - u.couche.x) / 0.15, 0.0, 1.0);
}

// Part de la couche que voit ce rayon : vue de dessus, elle s'ouvre autour du point visé.
var<private> ouverte: f32 = 1.0;

fn ouverture(d: vec3<f32>, cible: vec3<f32>) -> f32 {
    if d.z >= 0.0 {
        return 1.0;
    }
    return smoothstep(0.8, 2.2, length(cible.xy - u.foyer.xy) / max(u.foyer.z, 1.0));
}

// Couche nuageuse de la météo ; `p` absolu (repère du rendu).
fn couche(p: vec3<f32>, detail: bool) -> f32 {
    if u.couche.w <= 0.0 || p.z < u.couche.y || p.z > u.couche.z {
        return 0.0;
    }
    // Estompée au loin : pas de bord à la fin de la marche (80 km).
    let loin = 1.0 - smoothstep(40000.0, 80000.0, length(p.xy - u.camera.xy));
    var dens = forme(p) * loin * ouverte;
    if detail && dens > 0.0 {
        let h2 = b((p + vec3(u.defile.xy, 0.0)) / 1100.0);
        dens = sat(dens - (1.0 - h2.g) * 0.4 * (1.0 - dens));
    }
    // Le champignon a percé la couche : trou autour de la colonne et de la tête.
    if u.pied.w >= 0.0 {
        let rh = length(p.xy - u.pied.xy - derive(p.z - u.pied.z));
        let trou = (u.tore.y + u.tore.z) * (1.0 + u.tore.w);
        dens *= smoothstep(0.7 * trou, 1.3 * trou, rh) + select(1.0, 0.0, u.tore.x + u.tore.z > p.z - u.pied.z);
    }
    return dens;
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
    let source = p.xy - u.vent_feux.xy * (s.h / u.vent_feux.z) + trouble * (60.0 + 0.22 * s.h);
    let ici = feux_en(source);
    s.feu = ici.r;
    // Près du sol, la fumée de chaque foyer ; plus haut, une seule masse, qui s'évase.
    let r = s.h / max(ici.b, 1.0);
    let f = mix(ici.r, ici.g, smoothstep(0.0, 900.0, s.h));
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

fn dans_les_fumees(p: vec3<f32>) -> bool {
    return u.feux.w > 0.0 && p.z > u.vent_feux.w && p.z < u.panache.w && distance(p.xy, u.panache.xy) < u.panache.z;
}

// Fumée des grands incendies : densité, part condensée, lueur des flammes à la base. Elle s'efface à l'approche : de
// près, les planches animées prennent le relais, et rien ne cache ce que l'on commande.
fn incendie(p: vec3<f32>, detail: bool) -> vec3<f32> {
    let loin = smoothstep(600.0, 1800.0, distance(p, u.camera.xyz));
    if loin <= 0.0 || !dans_les_fumees(p) {
        return vec3(0.0);
    }
    let q = p + u.volutes.xyz;
    let trouble = vec2(b(q / 2000.0 + vec3(0.13, 0.71, 0.29)).r, b(q / 2000.0 + vec3(0.61, 0.07, 0.83)).r) - 0.4;
    let s = panache(p, 2.0 * trouble);
    // Lueur des flammes sous la fumée : la nuit surtout.
    let lueur = sat(s.feu * 4.0) * exp(-max(s.h, 0.0) / 120.0) * (1.0 - 0.85 * u.soleil.w) * loin;
    if s.forme <= 0.0 {
        return vec3(0.0, 0.0, lueur);
    }
    let n = b(q / vec3(1000.0, 1000.0, 1500.0) + vec3(0.3, 0.6, 0.1));
    let bosses = 0.6 * n.g + 0.4 * n.b;
    var dens = sat((s.forme - (1.0 - n.r) * 0.35 - (1.0 - bosses) * 0.3) / 0.45);
    if detail && dens > 0.0 {
        dens = sat(dens - (1.0 - b(q / 250.0 + vec3(0.1, 0.4, 0.2)).g) * 0.45 * (1.0 - dens));
    }
    return vec3(dens * s.reste * smoothstep(20.0, 150.0, s.h) * loin, condensee(s.h), lueur);
}

// Un échantillon du volume.
struct Ech {
    ext: f32,
    albedo: vec3<f32>,
    kelvins: f32,
    lueur: f32,
}

fn echantillon(p: vec3<f32>, detail: bool) -> Ech {
    var e: Ech;
    e.ext = 0.0;
    e.albedo = vec3(0.0);
    e.kelvins = 0.0;
    e.lueur = 0.0;
    var poids = 0.0;
    if u.pied.w >= 0.0 {
        let q = p - u.pied.xyz;
        let t = u.pied.w;
        let td = tete(q, detail);
        if td.x > 0.0 {
            let x = td.x * mix(SIGMA_BOULE, SIGMA_TETE, u.roule.y);
            // Brun-rouge du dioxyde d'azote, puis gris clair quand l'eau se condense.
            let haut = sat((q.z - (u.tore.x - u.tore.z)) / max(2.0 * u.tore.z, 1.0));
            let a = mix(vec3(0.42, 0.22, 0.12), vec3(0.74, 0.68, 0.62), smoothstep(25.0, 400.0, t)) * mix(0.5, 1.0, haut);
            e.ext += x;
            e.albedo += a * x;
            poids += x;
            e.kelvins = u.boule.z * mix(1.0, 0.55, sat(td.y)) * u.roule.w;
        }
        let k = condensation(q);
        if k > 0.0 {
            let x = k * SIGMA_CONDENSATION;
            e.ext += x;
            e.albedo += vec3(0.95) * x;
            poids += x;
        }
        // Effets au ras du sol : hauteur au-dessus du sol local.
        if q.z < 6000.0 {
            let h = p.z - sol_feu(p.xy).x;
            // (la part allumée sous le point sert à la lueur des panaches, dans `fumee`)
            let c = colonne(q, h);
            if c > 0.0 {
                let x = c * SIGMA_COLONNE * 1.6;
                e.ext += x;
                e.albedo += vec3(0.42, 0.36, 0.3) * x;
                poids += x;
            }
            let j = jupe(q, h);
            if j > 0.0 {
                let x = j * SIGMA_JUPE;
                e.ext += x;
                e.albedo += vec3(0.55, 0.47, 0.37) * x;
                poids += x;
            }
            let fe = fumee_eclair(q, h);
            if fe > 0.0 {
                let x = fe * SIGMA_ECLAIR;
                e.ext += x;
                e.albedo += vec3(0.62, 0.6, 0.57) * x;
                poids += x;
            }
            let fu = fumee(p, h);
            if fu.x > 0.0 {
                let x = fu.x * SIGMA_FUMEE;
                e.ext += x;
                e.albedo += vec3(0.2, 0.18, 0.16) * x;
                poids += x;
            }
            e.lueur = fu.y;
        }
    }
    let i = incendie(p, detail);
    e.lueur = max(e.lueur, i.z);
    if i.x > 0.0 {
        let x = i.x * mix(SIGMA_PANACHE, SIGMA_PYROCUMULUS, i.y);
        // Brun sombre à la base, plus claire à mesure qu'elle se dilue, blanche où elle se condense.
        let brune = vec3(0.17, 0.145, 0.125) * (1.0 + 1.1 * smoothstep(0.0, 2500.0, p.z - u.vent_feux.w));
        e.ext += x;
        e.albedo += mix(brune, vec3(0.9, 0.9, 0.92), i.y) * x;
        poids += x;
    }
    let n = couche(p, detail);
    if n > 0.0 {
        let x = n * SIGMA_COUCHE;
        e.ext += x;
        e.albedo += vec3(0.92, 0.92, 0.94) * x;
        poids += x;
    }
    if poids > 0.0 {
        e.albedo /= poids;
    }
    return e;
}

// Extinction pour la lumière du soleil : la tête, la couche nuageuse et la fumée des incendies seulement (les effets au
// ras du sol s'ombrent peu eux-mêmes, et coûtent la carte du relief).
fn ext_ombre(p: vec3<f32>) -> f32 {
    var x = 0.0;
    if u.pied.w >= 0.0 {
        x += tete(p - u.pied.xyz, false).x * mix(SIGMA_BOULE, SIGMA_TETE, u.roule.y);
    }
    if dans_les_fumees(p) {
        let s = panache(p, vec2(0.0));
        x += s.forme * s.reste * 0.6 * mix(SIGMA_PANACHE, SIGMA_PYROCUMULUS, condensee(s.h));
    }
    return x + couche(p, false) * SIGMA_COUCHE;
}

// Henyey-Greenstein.
fn hg(c: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(1.0 + g2 - 2.0 * g * c, 1.5));
}

// Intervalle [entrée, sortie] du rayon dans un cylindre vertical (centre xy, rayon, z bas, z haut).
fn cylindre(o: vec3<f32>, d: vec3<f32>, c: vec2<f32>, r: f32, z0: f32, z1: f32) -> vec2<f32> {
    let oc = o.xy - c;
    let a = dot(d.xy, d.xy);
    let bb = dot(oc, d.xy);
    let cc = dot(oc, oc) - r * r;
    var t0 = -1e9;
    var t1 = 1e9;
    if a > 1e-8 {
        let disc = bb * bb - a * cc;
        if disc < 0.0 {
            return vec2(1.0, -1.0);
        }
        let s = sqrt(disc);
        t0 = (-bb - s) / a;
        t1 = (-bb + s) / a;
    } else if cc > 0.0 {
        return vec2(1.0, -1.0);
    }
    if abs(d.z) > 1e-6 {
        let a0 = (z0 - o.z) / d.z;
        let a1 = (z1 - o.z) / d.z;
        t0 = max(t0, min(a0, a1));
        t1 = min(t1, max(a0, a1));
    } else if o.z < z0 || o.z > z1 {
        return vec2(1.0, -1.0);
    }
    return vec2(max(t0, 0.0), t1);
}

fn dalle(o: vec3<f32>, d: vec3<f32>, z0: f32, z1: f32, loin: f32) -> vec2<f32> {
    if abs(d.z) < 1e-5 {
        if o.z < z0 || o.z > z1 {
            return vec2(1.0, -1.0);
        }
        return vec2(0.0, loin);
    }
    let a0 = (z0 - o.z) / d.z;
    let a1 = (z1 - o.z) / d.z;
    return vec2(max(min(a0, a1), 0.0), min(max(a0, a1), loin));
}

fn dedans(i: vec2<f32>, t: f32) -> bool {
    return i.y > i.x && t >= i.x && t < i.y;
}

struct Sortie {
    @location(0) couleur: vec4<f32>,
    @location(1) distance: vec4<f32>,
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> Sortie {
    var vide: Sortie;
    vide.couleur = vec4(0.0, 0.0, 0.0, 1.0);
    vide.distance = vec4(1.0e6);
    // Un pixel sur quatre par bloc de 2 × 2, tour à tour (sauf quand tout est à recalculer).
    var decalages = array<vec2<u32>, 4>(vec2(0u, 0u), vec2(1u, 1u), vec2(1u, 0u), vec2(0u, 1u));
    let decalage = decalages[u32(u.image.y) & 3u];
    let px = vec2<u32>(in.position.xy);
    if u.image.z < 0.5 && any((px & vec2(1u)) != decalage) {
        return vide;
    }
    let f = u.horizon.w;
    let pix = vec2<i32>(in.position.xy * f);
    let dims = vec2<i32>(textureDimensions(prof)) - 1;
    let profondeur = textureLoad(prof, clamp(pix, vec2(0), dims), 0);
    let ndc = vec2(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let w = u.monde_de_clip * vec4(ndc, max(profondeur, 1e-7), 1.0);
    let cible = w.xyz / w.w;
    let o = u.camera.xyz;
    let d = normalize(cible - o);
    let scene = select(length(cible - o), 1.0e7, profondeur <= 1e-7);

    // Intervalles : tête (et colonne, condensation), effets au sol, couche nuageuse, fumée des incendies.
    var e = vec2(1.0, -1.0);
    var s = vec2(1.0, -1.0);
    if u.pied.w >= 0.0 {
        let tete_r = (u.tore.y * u.roule.y + mix(u.boule.y, u.tore.z, u.roule.y)) * (1.0 + 1.3 * u.tore.w) * 1.6;
        let deriv = length(u.vent_haut.xy) * u.pied.w * 0.6;
        let r = max(tete_r + deriv, u.condensation.x + u.condensation.y) + 100.0;
        let haut = max(max(u.tore.x, u.boule.x) + 1.6 * max(u.tore.z, u.boule.y), u.condensation.w + u.condensation.x);
        e = cylindre(o, d, u.pied.xy, r, u.pied.z - 100.0, u.pied.z + haut + 300.0);
        let fumees = select(0.0, min(4500.0, 9.0 * max(u.pied.w - 1.5, 0.0)) + 500.0, u.relief.y > 0.5);
        let rs = max(max(u.colonne.z + 4.0 * u.colonne.w, select(0.0, u.relief.z, u.pied.w < 240.0)),
            select(0.0, 0.62 * u.relief.x + length(u.vent_haut.xy) * 800.0, u.relief.y > 0.5));
        let hs = max(max(4.0 * u.colonne.w, 300.0), fumees) + 600.0;
        s = cylindre(o, d, u.pied.xy, rs + 100.0, u.pied.z - 400.0, u.pied.z + hs);
    }
    var l = vec2(1.0, -1.0);
    ouverte = ouverture(d, cible);
    if u.couche.w > 0.0 && ouverte > 0.01 {
        l = dalle(o, d, u.couche.y, u.couche.z, 80000.0);
    }
    var i = vec2(1.0, -1.0);
    if u.feux.w > 0.0 {
        i = cylindre(o, d, u.panache.xy, u.panache.z, u.vent_feux.w, u.panache.w);
    }
    e.y = min(e.y, scene);
    s.y = min(s.y, scene);
    l.y = min(l.y, scene);
    i.y = min(i.y, scene);
    let e_ok = e.y > e.x;
    let s_ok = s.y > s.x;
    let l_ok = l.y > l.x;
    let i_ok = i.y > i.x;
    if !e_ok && !s_ok && !l_ok && !i_ok {
        return vide;
    }
    let debut = min(min(select(1e9, e.x, e_ok), select(1e9, s.x, s_ok)), min(select(1e9, l.x, l_ok), select(1e9, i.x, i_ok)));
    let fin = max(max(select(-1e9, e.y, e_ok), select(-1e9, s.y, s_ok)), max(select(-1e9, l.y, l_ok), select(-1e9, i.y, i_ok)));
    let pas_i = max((i.y - i.x) / 48.0, 20.0);
    let pas_e = max((e.y - e.x) / 80.0, 4.0);
    let pas_s = max((s.y - s.x) / 48.0, 20.0);
    let pas_l = max((l.y - l.x) / 40.0, 40.0);

    let sd = normalize(u.soleil.xyz);
    let cs = dot(d, sd);
    let phase = mix(hg(cs, 0.55), hg(cs, -0.25), 0.3) * 4.0 * PI;
    // Tirage du pas : change à chaque passage (l'historique le moyenne).
    let jitter = fract(52.9829189 * fract(dot(in.position.xy, vec2(0.06711056, 0.00583715))) + 0.618034 * floor(u.image.w));

    var lum = vec3(0.0);
    var tr = 1.0;
    var dist_moy = 0.0;
    var t = debut;
    var k = 0;
    loop {
        if t >= fin || k >= 200 || tr < 0.02 {
            break;
        }
        k += 1;
        let de = e_ok && dedans(e, t);
        let ds = s_ok && dedans(s, t);
        let dl = l_ok && dedans(l, t);
        let di = i_ok && dedans(i, t);
        if !de && !ds && !dl && !di {
            // Saut vers le prochain intervalle.
            var suivant = fin;
            if e_ok && e.x > t { suivant = min(suivant, e.x); }
            if s_ok && s.x > t { suivant = min(suivant, s.x); }
            if l_ok && l.x > t { suivant = min(suivant, l.x); }
            if i_ok && i.x > t { suivant = min(suivant, i.x); }
            t = suivant + 0.01;
            continue;
        }
        var pas = 1e9;
        if de { pas = min(pas, pas_e); }
        if ds { pas = min(pas, pas_s); }
        if dl { pas = min(pas, pas_l); }
        if di { pas = min(pas, pas_i); }
        let p = o + d * (t + pas * jitter);
        let ech = echantillon(p, true);
        if ech.ext > 1e-6 {
            // Lumière du soleil à travers le volume (quatre pas vers lui).
            var od = 0.0;
            var ls = 150.0;
            var ps = p;
            for (var j = 0; j < 3; j++) {
                ps += sd * ls;
                od += ext_ombre(ps) * ls;
                ls *= 3.5;
            }
            let ts = exp(-od);
            // Diffusion multiple, grossièrement : une part de la lumière passe quand même.
            let direct = u.lumiere.rgb * u.soleil.w * (1.25 * ts * phase + 0.12 * exp(-od * 0.3));
            let ambiant = u.ciel.rgb * (0.22 + 0.18 * sat((p.z - u.pied.z) / 8000.0));
            // Lumière diffusée à l'exposition de la scène (l'œil adapté à la boule de feu) ;
            // émission et lueur des feux non.
            var src = ech.albedo * (direct + ambiant) * u.eclair.x;
            if ech.kelvins > 0.0 {
                src += emission(ech.kelvins) * u.boule.w;
            }
            src += vec3(1.0, 0.36, 0.08) * ech.lueur * 1.2;
            // Brume entre la caméra et l'échantillon : son épaisseur décroît avec l'altitude
            // (hauteur d'échelle de 1,5 km) ; un regard qui monte vers la tête en sort vite.
            let dz = p.z - o.z;
            let epais = select(t * 1500.0 / dz * (1.0 - exp(-dz / 1500.0)), t, abs(dz) < 1.0) * exp(-max(o.z, 0.0) / 1500.0);
            let fb = exp(-u.ciel.w * max(epais, 0.0));
            let a = 1.0 - exp(-ech.ext * pas);
            lum += tr * a * (src * fb + u.horizon.rgb * (1.0 - fb) * u.eclair.x);
            dist_moy += tr * a * t;
            tr *= 1.0 - a;
        }
        t += pas;
    }
    var res: Sortie;
    res.couleur = vec4(lum, tr);
    res.distance = vec4(select(1.0e6, dist_moy / max(1.0 - tr, 1e-6), 1.0 - tr > 1e-3));
    return res;
}
