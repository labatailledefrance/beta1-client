// Passe pixel art (E-01, portée de P-24), adaptée de pixelart-gaussiansplat (Mert Cobanov, MIT) aux
// maillages : grille fixe à l'écran, vote de palette sur 4 échantillons par
// pixel d'art (un seul pour un pixel d'art de 1), contours d'après la profondeur, que la brume efface ;
// puis le voile du brouillard de guerre (A-01).
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

@group(0) @binding(0) var ecran: texture_2d<f32>;
@group(0) @binding(1) var prof: texture_depth_2d;
struct Reglages {
    // taille du pixel d'art, palette (0/1), contours (0..1), tramage (0..1)
    r: vec4<f32>,
    // proche, nombre de couleurs, force de la palette, niveau de la mer (m)
    s: vec4<f32>,
    lab: array<vec4<f32>, 64>,
    // par case de la grille, un bit par couleur qui peut être la plus proche (`pixel::trier`) ; deux cases par vecteur
    candidates: array<vec4<u32>, 1152>,
    // clip → monde (repère du rendu)
    monde_de_clip: mat4x4<f32>,
    // brouillard de guerre : coin sud-ouest de ses tiles (m), force (0..1) ; hauteur de la houle (m), 0 si la mer est plate
    voile: vec4<f32>,
    // tiles sous le brouillard : 32 × 32 bits, d'ouest en est puis du sud au nord
    grisees: array<vec4<u32>, 8>,
    // brume de la caméra : début et fin (m) ; puis demi-largeur et demi-hauteur de la vue à 1 m
    brume: vec4<f32>,
    // résolution du monde (% de celle de l'image, dont il occupe le coin)
    echelle: vec4<f32>,
}
@group(0) @binding(2) var<uniform> u: Reglages;

fn oklab(c: vec3<f32>) -> vec3<f32> {
    let l = pow(max(vec3(dot(c, vec3(0.4122214708, 0.5363325363, 0.0514459929)), dot(c, vec3(0.2119034982, 0.6806995451, 0.1073969566)), dot(c, vec3(0.0883024619, 0.2817188376, 0.6299787005))), vec3(0.0)), vec3(1.0 / 3.0));
    return vec3(dot(l, vec3(0.2104542553, 0.793617785, -0.0040720468)), dot(l, vec3(1.9779984951, -2.428592205, 0.4505937099)), dot(l, vec3(0.0259040371, 0.7827717662, -0.808675766)));
}
fn rgb(c: vec3<f32>) -> vec3<f32> {
    let l0 = vec3(c.x + 0.3963377774 * c.y + 0.2158037573 * c.z, c.x - 0.1055613458 * c.y - 0.0638541728 * c.z, c.x - 0.0894841775 * c.y - 1.291485548 * c.z);
    let l = l0 * l0 * l0;
    return vec3(dot(l, vec3(4.0767416621, -3.3077115913, 0.2309699292)), dot(l, vec3(-1.2684380046, 2.6097574011, -0.3413193965)), dot(l, vec3(-0.0041960863, -0.7034186147, 1.7076147010)));
}
// Poids de chaque axe (L, a, b) dans l'écart de deux couleurs ; grille de cet espace mis à l'échelle (`pixel.rs`).
const POIDS = vec3<f32>(1.0, 1.7, 1.7);
const COIN = vec3<f32>(-0.01, -0.42, -0.54);
const BOUT = vec3<f32>(1.01, 0.48, 0.35);
const CASES = vec3<f32>(16.0, 12.0, 12.0);

// Écart au carré de la couleur `c` à celle de rang `i` dans la palette.
fn ecart(c: vec3<f32>, i: i32) -> f32 {
    let e = (c - u.lab[i].xyz) * POIDS;
    return dot(e, e);
}
// Les deux couleurs de palette les plus proches.
fn proches(c: vec3<f32>) -> vec4<f32> {
    var b1 = 0; var b2 = 0; var d1 = 1e9; var d2 = 1e9;
    for (var i = 0; i < i32(u.s.y); i++) {
        let d = ecart(c, i);
        if d < d1 { d2 = d1; b2 = b1; d1 = d; b1 = i; } else if d < d2 { d2 = d; b2 = i; }
    }
    return vec4(f32(b1), f32(b2), sqrt(d1), sqrt(d2));
}
// La couleur de palette la plus proche, la même que `proches` : seules celles qui peuvent l'être dans la case de `c` sont
// essayées, dans l'ordre de la palette.
fn proche(c: vec3<f32>) -> i32 {
    let q = (c * POIDS - COIN) / (BOUT - COIN) * CASES;
    if !(all(q >= vec3(0.0)) && all(q < CASES)) { return i32(proches(c).x); }
    let n = vec3<u32>(q);
    let k = (n.z * u32(CASES.y) + n.y) * u32(CASES.x) + n.x;
    let deux = u.candidates[k / 2u];
    let bits = select(deux.zw, deux.xy, (k & 1u) == 0u);
    var b = 0; var d = 1e9;
    for (var moitie = 0; moitie < 2; moitie++) {
        var reste = bits[moitie];
        while reste != 0u {
            let i = moitie * 32 + i32(firstTrailingBit(reste));
            reste &= reste - 1u;
            let e = ecart(c, i);
            if e < d { d = e; b = i; }
        }
    }
    return b;
}
// Taille (px) du monde dans l'image.
fn monde() -> vec2<i32> {
    return max(vec2<i32>(textureDimensions(ecran)) * i32(u.echelle.x) / 100, vec2(1));
}
fn dist(p: vec2<i32>) -> f32 {
    let t = monde() - 1;
    return u.s.x / max(textureLoad(prof, clamp(p, vec2(0), t), 0), 1e-6);
}
// Ce que montre le pixel `p` est à la hauteur des vagues.
fn vague(p: vec2<i32>) -> bool {
    let taille = monde();
    let q = clamp(p, vec2(0), taille - 1);
    let uv = (vec2<f32>(q) + 0.5) / vec2<f32>(taille);
    let m = u.monde_de_clip * vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, max(textureLoad(prof, q, 0), 1e-6), 1.0);
    return abs(m.z / m.w - u.s.w) < u.voile.w;
}
// Ce que la brume laisse voir (1 : tout, 0 : rien) au pixel `p`, à `d` m le long de l'axe de la vue. La
// même droite que le brouillard linéaire de Bevy, qui compte la distance à l'œil et non la profondeur.
fn visible(p: vec2<i32>, d: f32) -> f32 {
    let coin = (vec2<f32>(p) + 0.5) / vec2<f32>(monde()) * 2.0 - 1.0;
    let loin = d * length(vec3(coin * u.brume.zw, 1.0));
    return clamp((u.brume.y - loin) / max(u.brume.y - u.brume.x, 1e-3), 0.0, 1.0);
}

// La tile `t` du carré est sous le brouillard (0 ou 1) ; au-delà du carré, personne n'y voit : `terre`, 1 sauf en mer.
fn grisee(t: vec2<i32>, terre: f32) -> f32 {
    if any(t < vec2(0)) || any(t > vec2(31)) { return terre; }
    let k = u32(t.y * 32 + t.x);
    return f32((u.grisees[k / 128u][(k / 32u) % 4u] >> (k % 32u)) & 1u);
}
// Force du brouillard (0..1) au point que montre le pixel `p`, fondue sur 300 m entre deux tiles ;
// aucune sur le ciel, ni sur ce que la brume lui a rendu semblable.
fn brouillard(p: vec2<i32>) -> f32 {
    if u.voile.z <= 0.0 { return 0.0; }
    let taille = monde();
    let q = clamp(p, vec2(0), taille - 1);
    let z = textureLoad(prof, q, 0);
    if z <= 0.0 { return 0.0; }
    let uv = (vec2<f32>(q) + 0.5) / vec2<f32>(taille);
    let m = u.monde_de_clip * vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, z, 1.0);
    let c = (m.xy / m.w - u.voile.xy) / 1000.0 - 0.5;
    let t = vec2<i32>(floor(c));
    let f = smoothstep(vec2(0.35), vec2(0.65), fract(c));
    let terre = smoothstep(1.0, 6.0, m.z / m.w - u.s.w);
    let sud = mix(grisee(t, terre), grisee(t + vec2(1, 0), terre), f.x);
    let nord = mix(grisee(t + vec2(0, 1), terre), grisee(t + vec2(1, 1), terre), f.x);
    return u.voile.z * mix(sud, nord, f.y) * visible(q, u.s.x / z);
}

// Force du brouillard sur ce que montre le pixel `p`, de couleur `centre`.
fn voiler(centre: vec4<f32>, p: vec2<i32>) -> f32 {
    // Un feu se voit de loin : ses flammes gardent leur couleur sous le brouillard.
    // Orange, ou presque blanches là où elles se superposent.
    let ecart = centre.r - centre.b;
    let flamme = max(smoothstep(0.25, 0.6, ecart), smoothstep(0.65, 0.9, centre.r) * smoothstep(0.01, 0.08, ecart));
    return brouillard(p) * saturate(centre.a) * (1.0 - flamme);
}

// Ni palette ni contours : l'image telle quelle, sous le brouillard de guerre (le même qu'en OKLab, à peu de chose près).
@fragment
fn nue(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = min(vec2<i32>(in.position.xy) * i32(u.echelle.x) / 100, monde() - 1);
    let c = textureLoad(ecran, p, 0);
    let voile = voiler(c, p);
    let gris = vec3(dot(c.rgb, vec3(0.2126, 0.7152, 0.0722)));
    return vec4(mix(c.rgb, gris, 0.75 * voile) * (1.0 - 0.39 * voile), 1.0);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let n = i32(u.r.x);
    let cel = vec2<i32>(in.position.xy) * i32(u.echelle.x) / 100 / n;
    let base = cel * n;
    let q = max(n / 4, 0);
    let lim = monde() - 1;
    let centre = textureLoad(ecran, min(base + vec2(n / 2), lim), 0);
    // Ce que les nuages et les fumées laissent voir de la scène ici (alpha de `volumes_compose.wesl` ; 1 sans eux) : le
    // brouillard de guerre et les contours sont ceux du sol, ils ne se dessinent pas sur ce qui passe devant lui.
    let clair = saturate(centre.a);
    let voile = voiler(centre, base + vec2(n / 2));
    // Échantillons distincts : un seul quand le pixel d'art fait un pixel (réglage retenu),
    // les quatre tomberaient sur le même (couleur et vote de palette faits quatre fois).
    let m = select(4, 1, n == 1);
    var e: array<vec3<f32>, 4>;
    var moy = vec3(0.0);
    for (var i = 0; i < m; i++) {
        let o = vec2(i & 1, i >> 1) * max((n + 1) / 2, 1) + vec2(q);
        e[i] = oklab(textureLoad(ecran, min(base + min(o, vec2(n - 1)), lim), 0).rgb);
        moy += e[i];
    }
    moy /= f32(m);
    var c = moy;
    if u.r.y > 0.5 {
        if u.r.w > 0.0 {
            let p = proches(moy);
            var bayer = array<f32, 16>(0., 8., 2., 10., 12., 4., 14., 6., 3., 11., 1., 9., 15., 7., 13., 5.);
            let seuil = (bayer[(cel.x & 3) + (cel.y & 3) * 4] + 0.5) / 16.0;
            c = u.lab[select(i32(p.x), i32(p.y), seuil < u.r.w * p.z / max(p.z + p.w, 1e-5))].xyz;
        } else {
            var id: array<i32, 4>;
            for (var i = 0; i < m; i++) { id[i] = proche(e[i]); }
            var best = id[0]; var score = 0;
            for (var i = 0; i < m; i++) {
                var k = 0;
                for (var j = 0; j < m; j++) { if id[i] == id[j] { k++; } }
                if k > score { score = k; best = id[i]; }
            }
            c = u.lab[best].xyz;
        }
    }
    c = mix(moy, c, u.s.z);
    // Contour : ce pixel est nettement devant un voisin.
    if u.r.z > 0.0 {
        let ce = base + vec2(n / 2);
        let d = dist(ce);
        var saut = 0.0;
        var derriere = vec2(0);
        for (var i = 0; i < 4; i++) {
            let s = vec2(select(0, select(-n, n, i == 0), i < 2), select(0, select(-n, n, i == 2), i >= 2));
            let a = dist(ce + s); let b = dist(ce - s);
            // Courbure : une pente régulière ne fait pas de contour.
            let ici = min(a - d, a + b - 2.0 * d);
            if ici > saut { saut = ici; derriere = s; }
        }
        // La brume efface le contour avec ce qu'il entoure : il la recouvrirait, tracé après elle.
        var bord = smoothstep(0.012, 0.03, saut / d) * step(d, 2500.0) * visible(ce, d);
        // La crête d'une vague devant la suivante : de l'eau devant de l'eau.
        if bord > 0.0 && u.voile.w > 0.0 && vague(ce) && vague(ce + derriere) { bord = 0.0; }
        c = vec3(c.x * (1.0 - 0.34 * bord * clair * u.r.z), c.yz);
    }
    // Brouillard de guerre : presque sans couleur, et un peu plus sombre (il se voit sans les couleurs).
    c = vec3(c.x * (1.0 - 0.15 * voile), c.yz * (1.0 - 0.75 * voile));
    return vec4(max(rgb(c), vec3(0.0)), 1.0);
}
