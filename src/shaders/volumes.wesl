// Moteur volumétrique (E-01, P-27), passe en basse résolution : lancer de rayons dans les boules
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

@group(0) @binding(0) var prof: texture_depth_2d;
@group(0) @binding(1) var bruit: texture_3d<f32>;
@group(0) @binding(2) var echant: sampler;
@group(0) @binding(3) var<uniform> u: Volumes;
@group(0) @binding(4) var carte: texture_2d<f32>;
@group(0) @binding(5) var carte_feux: texture_2d<f32>;
@group(0) @binding(6) var carte_nuages: texture_2d<f32>;

const PI: f32 = 3.14159265;
// Épaisseur optique qu'un pas ne dépasse guère, et part d'un grand pas que fait au moins un petit.
const OPACITE_DU_PAS: f32 = 0.6;
const PAS_FIN: f32 = 0.12;
// Ce qui reste de la fumée des incendies, vue de dessus, au-dessus du point visé : un voile.
const VOILE_DES_FUMEES: f32 = 0.06;
// Jusqu'où se voient les nuages (m) : dans le champ (`crate::nuages::champ`), d'où que l'on regarde.
const LOIN: f32 = 320000.0;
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
    let pied = u.nuees[0].pied;
    let uv = (xy - pied.xy) / (2.0 * max(demi, 1.0)) + 0.5;
    if demi < 1.0 || uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0 {
        return vec3(pied.z, 0.0, 0.0);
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

// Dérive du nuage avec l'altitude : le vent qu'il a trouvé en haut l'emporte, d'autant plus qu'on monte.
fn derive(e: Nuee, z: f32) -> vec2<f32> {
    let haut = max(e.tore.x + e.tore.z, e.condensation.w + 1.0);
    return e.vent.xy * smoothstep(e.condensation.w * 0.5, haut, z);
}

// Tête du champignon (boule de feu, puis tore, chapeau, enclume) ; `q0` relatif au point zéro au sol.
// Rend (densité, distance normalisée au cœur).
fn tete(c: Nuee, q0: vec3<f32>, detail: bool) -> vec2<f32> {
    let m = c.roule.y;
    var q = q0 - vec3(derive(c, q0.z), 0.0);
    let zc = mix(c.boule.x, c.tore.x, m);
    let r = max(mix(c.boule.y, c.tore.z, m), 1.0);
    let grand = c.tore.y * m;
    let e = c.tore.w;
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
    let a = c.roule.x;
    let sr = vec2(cos(a) * s.x - sin(a) * s.y, sin(a) * s.x + cos(a) * s.y);
    let er = select(vec2(1.0, 0.0), l.xy / rho, rho > 1.0);
    let p = vec3(er * (grand + sr.x), sr.y);
    let n = b(p / (1.6 * r) + vec3(0.37, 0.11, 0.73));
    // Bosses en chou-fleur à deux échelles (Worley), creusées dans la forme.
    let bosses = 0.6 * n.g + 0.4 * n.b;
    let forme = smoothstep(1.2, 0.35, d);
    // Stabilisé, le nuage s'adoucit : moins de bosses, bords effilochés plutôt qu'en chou-fleur.
    let doux = smoothstep(150.0, 600.0, c.pied.w);
    var dens = sat((forme - (1.0 - n.r) * 0.3 - (1.0 - bosses) * 0.15 * (1.0 - 0.7 * doux)) / (0.35 + 0.25 * doux));
    if detail && dens > 0.0 {
        let h = b(p / (0.45 * r) + vec3(0.0, 0.0, -u.camera.w * 0.01));
        dens = sat(dens - (1.0 - h.g) * 0.3 * (1.0 - 0.6 * doux) * (1.0 - dens));
    }
    return vec2(dens, d);
}

// Colonne de poussière aspirée du sol : `h` hauteur au-dessus du sol local.
fn colonne(c: Nuee, q: vec3<f32>, h: f32) -> f32 {
    let sommet = c.colonne.x;
    if sommet < 1.0 || q.z > sommet + 400.0 || h < -30.0 {
        return 0.0;
    }
    let rc = c.colonne.y * (1.0 + 1.8 * exp(-h / 300.0));
    let dr = derive(c, q.z);
    if length(q.xy - dr) > 2.0 * rc {
        return 0.0;
    }
    // Axe qui ondule à peine, et que le vent en altitude penche comme la tête.
    let ond = vec2(b(vec3(0.1, 0.2, q.z / 2500.0)).r, b(vec3(0.6, 0.9, q.z / 2500.0)).r) - vec2(0.5);
    let axe = ond * 0.35 * c.colonne.y + dr;
    let qa = vec3(q.xy - axe, q.z);
    let n = b(vec3(qa.xy, q.z - c.pied.w * 45.0) / (1.4 * c.colonne.y) + vec3(0.5, 0.2, 0.9));
    let d = length(qa.xy) / (rc * (0.8 + 0.4 * n.r));
    let haut = smoothstep(sommet + 400.0, sommet - 300.0, q.z);
    return sat(((1.0 - d) * 2.0) * haut * (0.3 + 0.9 * n.g) - 0.1);
}

// Jupe de poussière soulevée par le front de choc, au ras du sol local.
fn jupe(c: Nuee, q: vec3<f32>, h: f32) -> f32 {
    let rs = c.colonne.z;
    let hs = c.colonne.w;
    if hs < 1.0 || c.roule.z < 0.01 || h > 4.0 * hs || h < -30.0 {
        return 0.0;
    }
    let rh = length(q.xy);
    let anneau = length(vec2((rh - rs) / (1.5 * hs), h / hs));
    // Derrière le front, la poussière retombe : un voile léger, en lambeaux.
    let voile = select(0.0, 0.07 * exp(-max(h, 0.0) / hs), rh < rs);
    let n = b(vec3(q.xy, h) / (3.0 * hs) + vec3(c.pied.w * 0.02, 0.0, 0.0));
    return (sat(sat(1.0 - anneau) * (0.3 + 0.9 * n.r) - 0.15) + sat(voile * (2.0 * n.g - 0.6))) * c.roule.z;
}

// Fumée de l'éclair : tout ce qui voit la boule fume en une ou deux secondes, en nappe basse.
fn fumee_eclair(q: vec3<f32>, h: f32) -> f32 {
    let r = u.relief.z;
    let t = u.nuees[0].pied.w;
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

// Part de la couche et des fumées que voit ce rayon : vues de dessus, elles s'ouvrent autour du point visé.
var<private> ouverte: f32 = 1.0;
// De très haut, les fumées restent : elles disent où la région brûle, et ne cachent plus rien.
var<private> degagee: f32 = 1.0;

// Panaches des feux allumés par l'éclair : montent de la carte des feux, dérivent sous le vent.
// Rend (densité, lueur des flammes à la base).
fn fumee(p: vec3<f32>, h: f32) -> vec2<f32> {
    let t = u.nuees[0].pied.w - 1.5;
    if u.relief.y < 0.5 || t <= 0.0 || h < -30.0 {
        return vec2(0.0);
    }
    // Son sommet est fait de bosses, qui montent avec elle.
    let bosses = b(vec3(p.xy, p.z - 4.0 * t) / vec3(2400.0, 2400.0, 3600.0) + vec3(0.2, 0.5, 0.7)).g;
    let hmax = min(4500.0, 9.0 * t) * (0.45 + 0.55 * bosses);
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
    let n = b(vec3(p.xy / 700.0, (p.z - u.nuees[0].pied.w * 6.0) / 2600.0) + vec3(0.3, 0.6, 0.1));
    let colonne = sat(f * 6.0);
    let profil = smoothstep(hmax + 400.0, hmax * 0.75, h) * (0.6 + 0.4 * exp(-max(h, 0.0) / 3000.0));
    let dens = sat(colonne * profil * (0.35 + 1.1 * n.r) - 0.08);
    // Lueur des flammes à la base : nette la nuit, discrète de jour.
    let lueur = sat(sf.y * 4.0) * exp(-max(h, 0.0) / 50.0) * smoothstep(0.0, 4.0, t) * (1.0 - 0.85 * u.soleil.w);
    return vec2(dens * mix(VOILE_DES_FUMEES, 1.0, degagee), lueur);
}

fn condensation(e: Nuee, q: vec3<f32>) -> f32 {
    let op = e.condensation.z;
    if op < 0.01 {
        return 0.0;
    }
    let c = vec3(0.0, 0.0, e.condensation.w);
    let d = abs(length(q - c) - e.condensation.x) / max(e.condensation.y, 1.0);
    if d > 1.0 {
        return 0.0;
    }
    let n = b((q - c) / (0.6 * e.condensation.x));
    return sat(1.0 - d) * op * (0.4 + 0.8 * n.g);
}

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

// Explosions à dessiner : les premières de `u.nuees`.
var<private> nombre: u32 = 0u;
// Intervalles [entrée, sortie] du rayon (m) dans chaque volume : effets au sol, couche nuageuse, fumée des
// incendies, puis un par explosion ; vides : sortie avant l'entrée.
const DES_NUEES: u32 = 3u;
const TRANCHES: u32 = DES_NUEES + NUEES;
var<private> tranches: array<vec2<f32>, TRANCHES>;

fn ouverture(d: vec3<f32>, cible: vec3<f32>) -> f32 {
    if d.z >= 0.0 {
        return 1.0;
    }
    return smoothstep(0.8, 2.2, length(cible.xy - u.foyer.xy) / max(u.foyer.z, 1.0));
}

// Couche nuageuse de la météo ; `p` absolu (repère du rendu).
fn couche(p: vec3<f32>, detail: bool) -> f32 {
    if u.couche.w <= 0.0 {
        return 0.0;
    }
    // Estompée au loin : pas de bord à la fin de la marche.
    let loin = 1.0 - smoothstep(0.75 * LOIN, LOIN, length(p.xy - u.camera.xy));
    var m = masse(p);
    var dens = clamp(m / 0.15, 0.0, 1.0);
    if detail && m > -0.12 {
        // Le bord se gonfle en bourgeons, puis en volutes de près.
        let q = p + vec3(u.defile.xy, 0.0);
        let pres = 1.0 - smoothstep(5000.0, 14000.0, length(p - u.camera.xyz));
        m += (b(q / 1500.0).g - 0.55) * 0.42;
        if pres > 0.0 {
            m += (b(q.zxy / 500.0).b - 0.5) * 0.16 * pres;
        }
        dens = clamp(m / 0.09, 0.0, 1.0);
    }
    dens *= loin * ouverte;
    // Un champignon a percé la couche : trou autour de la colonne et de la tête.
    for (var k = 0u; k < nombre && dens > 0.0; k++) {
        let e = u.nuees[k];
        let h = p.z - e.pied.z;
        if e.tore.x + e.tore.z > h {
            let trou = (e.tore.y + e.tore.z) * (1.0 + e.tore.w);
            dens *= smoothstep(0.7 * trou, 1.3 * trou, length(p.xy - e.pied.xy - derive(e, h)));
        }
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

fn dans_les_fumees(p: vec3<f32>) -> bool {
    return u.feux.w > 0.0 && p.z > u.vent_feux.w && p.z < u.panache.w && distance(p.xy, u.panache.xy) < u.panache.z;
}

// Le même point, plus haut dans la colonne là où elle se creuse : le sommet d'une fumée est fait de bosses.
fn bosseler(p: vec3<f32>) -> vec3<f32> {
    let creux = 1.0 - b((p + u.volutes.xyz) / vec3(2000.0, 2000.0, 3000.0) + vec3(0.2, 0.5, 0.7)).g;
    return p + vec3(0.0, 0.0, 0.5 * creux * max(p.z - u.vent_feux.w, 0.0));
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
    let s = panache(bosseler(p), 2.0 * trouble);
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
    return vec3(dens * s.reste * smoothstep(20.0, 150.0, s.h) * loin * mix(VOILE_DES_FUMEES, 1.0, degagee), condensee(s.h), lueur);
}

// Un échantillon du volume.
struct Ech {
    ext: f32,
    // Couleur diffusée, pesée par l'extinction de chaque part.
    albedo: vec3<f32>,
    // Température de ce qui rayonne (K), et son éclat (0 à 1).
    kelvins: f32,
    eclat: f32,
    lueur: f32,
    // Part de l'extinction qui vient de la couche nuageuse.
    nuage: f32,
}

// Ajoute à `e` une matière de couleur `albedo`, d'extinction `x` (1/m).
fn ajouter(e: ptr<function, Ech>, albedo: vec3<f32>, x: f32) {
    if x > 0.0 {
        (*e).ext += x;
        (*e).albedo += albedo * x;
    }
}

// Tête, nuage de condensation et colonne d'une explosion ; `h` : hauteur au-dessus du sol local.
fn champignon(e: ptr<function, Ech>, c: Nuee, q: vec3<f32>, h: f32, detail: bool) {
    let vu = c.vent.z;
    let td = tete(c, q, detail) * vec2(vu, 1.0);
    if td.x > 0.0 {
        // Brun-rouge du dioxyde d'azote, puis gris clair quand l'eau se condense.
        let haut = sat((q.z - (c.tore.x - c.tore.z)) / max(2.0 * c.tore.z, 1.0));
        let teinte = mix(vec3(0.42, 0.22, 0.12), vec3(0.74, 0.68, 0.62), smoothstep(25.0, 400.0, c.pied.w));
        ajouter(e, teinte * mix(0.5, 1.0, haut), td.x * mix(SIGMA_BOULE, SIGMA_TETE, c.roule.y));
        let k = c.boule.z * mix(1.0, 0.55, sat(td.y)) * c.roule.w;
        if k > (*e).kelvins {
            (*e).kelvins = k;
            (*e).eclat = c.boule.w;
        }
    }
    ajouter(e, vec3(0.95), condensation(c, q) * SIGMA_CONDENSATION);
    ajouter(e, vec3(0.42, 0.36, 0.3), colonne(c, q, h) * vu * SIGMA_COLONNE * 1.6);
}

// Ce qu'il y a en `p`, à `t` m de la caméra.
fn echantillon(p: vec3<f32>, t: f32, detail: bool) -> Ech {
    var e: Ech;
    if nombre > 0u {
        let c = u.nuees[0];
        let q = p - c.pied.xyz;
        // Au ras du sol, la première explosion a tous ses effets : hauteur au-dessus du sol local.
        let bas = q.z < 6000.0;
        let h = select(q.z, p.z - sol_feu(p.xy).x, bas);
        champignon(&e, c, q, h, detail);
        if bas {
            ajouter(&e, vec3(0.55, 0.47, 0.37), jupe(c, q, h) * SIGMA_JUPE);
            ajouter(&e, vec3(0.62, 0.6, 0.57), fumee_eclair(q, h) * SIGMA_ECLAIR);
            // (la part allumée sous le point sert à la lueur des panaches, dans `fumee`)
            let fu = fumee(p, h);
            ajouter(&e, vec3(0.2, 0.18, 0.16), fu.x * SIGMA_FUMEE);
            e.lueur = fu.y;
        }
    }
    // Les autres : le champignon seul, sur un sol plat.
    for (var k = 1u; k < nombre; k++) {
        if dedans(tranches[DES_NUEES + k], t) {
            let q = p - u.nuees[k].pied.xyz;
            champignon(&e, u.nuees[k], q, max(q.z, 0.0), detail);
        }
    }
    let i = incendie(p, detail);
    e.lueur = max(e.lueur, i.z);
    // Brun sombre à la base, plus claire à mesure qu'elle se dilue, blanche où elle se condense.
    let brune = vec3(0.17, 0.145, 0.125) * (1.0 + 1.1 * smoothstep(0.0, 2500.0, p.z - u.vent_feux.w));
    ajouter(&e, mix(brune, vec3(0.9, 0.9, 0.92), i.y), i.x * mix(SIGMA_PANACHE, SIGMA_PYROCUMULUS, i.y));
    let nuage = couche(p, detail) * SIGMA_COUCHE;
    ajouter(&e, vec3(0.92, 0.92, 0.94), nuage);
    if e.ext > 0.0 {
        e.albedo /= e.ext;
        e.nuage = nuage / e.ext;
    }
    return e;
}

// Extinction pour la lumière du soleil : les têtes, la couche nuageuse et la fumée des incendies seulement (les effets au
// ras du sol s'ombrent peu eux-mêmes, et coûtent la carte du relief).
fn ext_ombre(p: vec3<f32>) -> f32 {
    var x = 0.0;
    for (var k = 0u; k < nombre; k++) {
        let c = u.nuees[k];
        x += tete(c, p - c.pied.xyz, false).x * mix(SIGMA_BOULE, SIGMA_TETE, c.roule.y);
    }
    if dans_les_fumees(p) {
        let s = panache(bosseler(p), vec2(0.0));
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

// Distance où un rayon, qui part à la hauteur `h` et monte de `m` par mètre, passe la hauteur `z` au-dessus de la Terre
// ronde (`k` : sa courbure) : la première fois en descendant, ou la dernière en montant ; -1 : jamais.
fn passage(h: f32, m: f32, k: f32, z: f32, montant: bool) -> f32 {
    let disc = m * m + 4.0 * k * (z - h);
    if disc < 0.0 {
        return -1.0;
    }
    let s = sqrt(disc);
    if montant {
        return select((s - m) / (2.0 * k), 2.0 * (z - h) / (m + s), m > 0.0);
    }
    return select(-1.0, 2.0 * (h - z) / (s - m), m < 0.0);
}

// Intervalle du rayon entre les altitudes `z0` et `z1`, jusqu'à la fin du ciel ou jusqu'au sol sous l'horizon.
fn calotte(o: vec3<f32>, d: vec3<f32>, z0: f32, z1: f32) -> vec2<f32> {
    let k = max(dot(d.xy, d.xy), 1e-4) / 14.8e6;
    var i = vec2(0.0, LOIN);
    if o.z < z0 {
        i.x = passage(o.z, d.z, k, z0, true);
    } else if o.z > z1 {
        i.x = passage(o.z, d.z, k, z1, false);
        if i.x < 0.0 {
            return vec2(1.0, -1.0);
        }
    }
    i.y = min(LOIN, passage(o.z, d.z, k, z1, true));
    let sol = passage(o.z, d.z, k, u.champ.w, false);
    if sol > 0.0 {
        i.y = min(i.y, sol);
    }
    return i;
}

fn dedans(i: vec2<f32>, t: f32) -> bool {
    return i.y > i.x && t >= i.x && t < i.y;
}

// Intervalle du rayon dans le champignon d'une explosion : tête, colonne et nuage de condensation.
fn etendue(o: vec3<f32>, d: vec3<f32>, c: Nuee) -> vec2<f32> {
    let tete_r = (c.tore.y * c.roule.y + mix(c.boule.y, c.tore.z, c.roule.y)) * (1.0 + 1.3 * c.tore.w) * 1.6;
    let deriv = length(c.vent.xy);
    let r = max(tete_r + deriv, c.condensation.x + c.condensation.y) + 100.0;
    let haut = max(max(c.tore.x, c.boule.x) + 1.6 * max(c.tore.z, c.boule.y), c.condensation.w + c.condensation.x);
    return cylindre(o, d, c.pied.xy, r, c.pied.z - 100.0, c.pied.z + haut + 300.0);
}

// Intervalle du rayon dans les effets au sol de la première explosion : jupe de poussière, fumée de l'éclair, panaches.
fn etendue_au_sol(o: vec3<f32>, d: vec3<f32>) -> vec2<f32> {
    let c = u.nuees[0];
    let fumees = select(0.0, min(4500.0, 9.0 * max(c.pied.w - 1.5, 0.0)) + 500.0, u.relief.y > 0.5);
    let rs = max(max(c.colonne.z + 4.0 * c.colonne.w, select(0.0, u.relief.z, c.pied.w < 240.0)),
        select(0.0, 0.62 * u.relief.x + length(u.vent_haut.xy) * 800.0, u.relief.y > 0.5));
    let hs = max(max(4.0 * c.colonne.w, 300.0), fumees) + 600.0;
    return cylindre(o, d, c.pied.xy, rs + 100.0, c.pied.z - 400.0, c.pied.z + hs);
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
    // Cette image a un pixel par bloc de 2 × 2 de l'historique : l'un des quatre, tour à tour. (Les sauter dans une image
    // entière ne coûterait pas moins : la carte graphique calcule les pixels par blocs de 2 × 2.)
    var decalages = array<vec2<u32>, 4>(vec2(0u, 0u), vec2(1u, 1u), vec2(1u, 0u), vec2(0u, 1u));
    let place = vec2<f32>(vec2<u32>(in.position.xy) * 2u + decalages[u32(u.image.y) & 3u]) + 0.5;
    let f = u.horizon.w;
    let entiere = vec2<f32>(textureDimensions(prof));
    let uv = place / ceil(entiere / f);
    let profondeur = textureLoad(prof, clamp(vec2<i32>(place * f), vec2(0), vec2<i32>(entiere) - 1), 0);
    let ndc = vec2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let w = u.monde_de_clip * vec4(ndc, max(profondeur, 1e-7), 1.0);
    let cible = w.xyz / w.w;
    let o = u.camera.xyz;
    let d = normalize(cible - o);
    let scene = select(length(cible - o), 1.0e7, profondeur <= 1e-7);

    // Intervalles, et longueur du pas dans chacun.
    var pas_de: array<f32, TRANCHES>;
    for (var k = 0u; k < TRANCHES; k++) {
        tranches[k] = vec2(1.0, -1.0);
    }
    while nombre < NUEES && u.nuees[nombre].pied.w >= 0.0 {
        tranches[DES_NUEES + nombre] = etendue(o, d, u.nuees[nombre]);
        nombre += 1u;
    }
    if nombre > 0u {
        tranches[0] = etendue_au_sol(o, d);
    }
    ouverte = ouverture(d, cible);
    degagee = max(ouverte, smoothstep(20000.0, 50000.0, u.foyer.z));
    if u.couche.w > 0.0 && ouverte > 0.01 {
        tranches[1] = calotte(o, d, u.couche.y, u.couche.z);
    }
    if u.feux.w > 0.0 {
        tranches[2] = cylindre(o, d, u.panache.xy, u.panache.z, u.vent_feux.w, u.panache.w);
    }
    var debut = 1e9;
    var fin = -1e9;
    for (var k = 0u; k < TRANCHES; k++) {
        tranches[k].y = min(tranches[k].y, scene);
        let i = tranches[k];
        let l = i.y - i.x;
        if l <= 0.0 {
            continue;
        }
        debut = min(debut, i.x);
        fin = max(fin, i.y);
        // La première explosion a le pas le plus fin.
        var n = vec2(48.0, 20.0);
        if k == 1u {
            n = vec2(40.0, 40.0);
        } else if k == DES_NUEES {
            n = vec2(80.0, 4.0);
        } else if k > DES_NUEES {
            n = vec2(48.0, 8.0);
        }
        pas_de[k] = max(l / n.x, n.y);
    }
    if fin <= debut {
        return vide;
    }

    let sd = normalize(u.soleil.xyz);
    let cs = dot(d, sd);
    let phase = mix(hg(cs, 0.55), hg(cs, -0.25), 0.3) * 4.0 * PI;
    // Tirage du pas : change à chaque passage (l'historique le moyenne).
    let jitter = fract(52.9829189 * fract(dot(in.position.xy, vec2(0.06711056, 0.00583715))) + 0.618034 * floor(u.image.w));

    var lum = vec3(0.0);
    var tr = 1.0;
    var dist_moy = 0.0;
    var t = debut;
    let pas_max = 280 + 24 * i32(max(nombre, 1u) - 1u);
    // Pas (m) que permet la matière du dernier échantillon : à grands pas, un seul traverserait un nuage, tantôt par sa
    // face éclairée, tantôt par son cœur, et ce qui se superpose ne serait que du grain.
    var permis = 1e9;
    for (var n = 0; n < pas_max && t < fin && tr >= 0.02; n++) {
        // Le pas du volume le plus fin où l'on est, sinon un saut vers le prochain.
        var pas = 1e9;
        var suivant = fin;
        for (var k = 0u; k < DES_NUEES + nombre; k++) {
            if dedans(tranches[k], t) {
                // La couche et les fumées se traversent jusqu'à l'horizon : un pas de plus en plus long, autant de pixels partout.
                pas = min(pas, select(pas_de[k], clamp(0.026 * t + 0.03 * max(t - 40000.0, 0.0), 60.0, select(1800.0, 9000.0, k == 1u)), k == 1u || (k == 2u && pas_de[k] > 60.0)));
            } else if tranches[k].y > tranches[k].x && tranches[k].x > t {
                suivant = min(suivant, tranches[k].x);
            }
        }
        if pas > 1e8 {
            t = suivant + 0.01;
            continue;
        }
        pas = min(pas, suivant - t + 0.01);
        let grand = pas;
        pas = clamp(permis, grand * PAS_FIN, grand);
        let p = o + d * (t + pas * jitter);
        let ech = echantillon(p, t, true);
        let voulu = max(OPACITE_DU_PAS / max(ech.ext, 1e-6), grand * PAS_FIN);
        if pas > 2.0 * voulu {
            // La matière commence dans ce grand pas : on le refait en petits.
            permis = voulu;
            continue;
        }
        permis = max(voulu, 1.5 * pas);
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
            var part = 1.25 * ts * phase + 0.12 * exp(-od * 0.3);
            var du_ciel = 0.22 + 0.18 * sat((p.z - u.nuees[0].pied.z) / 8000.0);
            if ech.nuage > 0.0 {
                // Un nuage est blanc : la lumière y rebondit, de plus en plus loin et de plus en plus faible, et son dessous
                // garde le modelé de ce qu'il a au-dessus de lui.
                let rebonds = 0.75 * ts * phase + 0.38 * exp(-od * 0.22) + 0.2 * exp(-od * 0.05);
                let haut = sat((hauteur(p) - 600.0) / 2500.0);
                part = mix(part, rebonds, ech.nuage);
                du_ciel = mix(du_ciel, 0.2 + 0.3 * haut, ech.nuage);
            }
            let direct = u.lumiere.rgb * u.soleil.w * part;
            let ambiant = u.ciel.rgb * du_ciel;
            // Lumière diffusée à l'exposition de la scène (l'œil adapté à la boule de feu) ;
            // émission et lueur des feux non.
            var src = ech.albedo * (direct + ambiant) * u.eclair.x;
            if ech.kelvins > 0.0 {
                src += emission(ech.kelvins) * ech.eclat;
            }
            src += vec3(1.0, 0.36, 0.08) * ech.lueur * 1.2;
            if u.foudre.z > 0.0 {
                // Un éclair illumine son nuage de l'intérieur.
                let r = (p.xy - u.foudre.xy) / 7000.0;
                src += vec3(2.4, 2.6, 3.2) * u.foudre.z * ech.nuage * exp(-dot(r, r));
            }
            // Brume entre la caméra et l'échantillon : son épaisseur décroît avec l'altitude
            // (hauteur d'échelle de 1,5 km) ; un regard qui monte vers la tête en sort vite.
            let dz = p.z - o.z;
            let epais = select(t * 1500.0 / dz * (1.0 - exp(-dz / 1500.0)), t, abs(dz) < 1.0) * exp(-max(o.z, 0.0) / 1500.0);
            let fb = exp(-mix(u.ciel.w, u.foudre.w, ech.nuage) * max(epais, 0.0));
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
