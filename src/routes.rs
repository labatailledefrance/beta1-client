//! Routes en **rubans**, carrefours et **ponts** (C-09, porté de P-28).
//!
//! Chaque morceau de route de la tile devient une bande de sommets tous les [`PAS`] m. Son
//! altitude est le relief lissé le long de la route ; sur un ouvrage, celle de la BD TOPO (le
//! tablier, altitude inconnue comblée par la chaîne), raccordée aux routes au sol par une rampe.
//! Le relief est ensuite **aplani** sous la chaussée et un peu au-delà, ce qui dessine déblais et
//! remblais ; le serveur garde le relief de l'IGN.
//!
//! Ce qui demande de voir plus loin qu'une tile vient de la chaîne, rangé dans la tile : les
//! bouts de chaque tronçon (marge du carrefour, feux, STOP, cédez-le-passage, passage piéton),
//! les zones de la ligne axiale, la surface de chaque carrefour, les tabliers entiers des ponts.
//! Les nombres de l'IISR (unité u, largeurs par défaut) et ceux des ouvrages (profil en long,
//! tabliers, piles, têtes de tunnel, voies ferrées) viennent de l'affichage ([`Marquage`], mod
//! `base`) ; le shader `routes.wesl` trace les lignes. Ne restent ici que ceux du maillage.
//!
//! Le mobilier et les panneaux au bord des rues sont dans [`mobilier`].
//!
//! Analogie : la tile transmet la recette de la route (les values d'un chart), le client la rend.

use std::collections::{BTreeSet, HashMap};

use beta1_common::affichage::mobilier::Element;
use beta1_common::affichage::{Affichage, Marquage, Ouvrages};
use beta1_common::tile::codes::{DECK_RAILWAY, OCC_SALT, OCC_SEA, ZONE_SOLID, ZONE_WARNING};
use beta1_common::tile::sections::{Bridge, Deck, Geometry, Junction, Network, Railway, Road};

use crate::relief::{COTE, MER, Maillage, Sol};

pub mod dessus;
pub mod mobilier;

/// Profils de marquage (`uv_b.x`), lus par le shader.
pub mod profil {
    /// Route empierrée, chemin : gravier, sans marquage.
    pub const TERRE: f32 = 0.0;
    /// Rue, en agglomération, à double sens.
    pub const RUE: f32 = 1.0;
    /// Route hors agglomération, à double sens.
    pub const ROUTE: f32 = 2.0;
    /// Chaussée d'une route à chaussées séparées, à sens unique.
    pub const SEPAREE: f32 = 3.0;
    /// Bretelle.
    pub const BRETELLE: f32 = 4.0;
    /// Anneau d'un giratoire.
    pub const GIRATOIRE: f32 = 5.0;
    /// Rue à sens unique.
    pub const SENS_UNIQUE: f32 = 6.0;
    /// Chaussée d'autoroute (bande d'arrêt d'urgence à droite), à sens unique.
    pub const AUTOROUTE: f32 = 7.0;
    /// Voie ferrée : ballast, traverses, rails (`uv_b.y` : nombre de voies × 100 + demi-largeur).
    pub const RAIL: f32 = 8.0;
    /// Surface d'un carrefour : chaussée sans marquage.
    pub const CARREFOUR: f32 = 9.0;
    /// Béton : tablier, garde-corps, piles, têtes de tunnel.
    pub const BETON: f32 = 10.0;
    /// Pièce d'un grand ouvrage, à la teinte du sommet.
    pub const PEINT: f32 = 11.0;
    /// Aérodrome : piste et ses marquages, voies de circulation, aires ([`crate::tarmac`] ; `uv` : le long de l'axe depuis
    /// le milieu, écart à l'axe ; couleur : la longueur de la piste, 0 sans marquages).
    pub const PISTE: f32 = 12.0;
}

/// Ce que l'affichage du serveur règle des routes.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Reglages {
    /// Nombres du marquage et des ouvrages.
    pub marquage: Marquage,
    /// Ponts d'un grand ouvrage, qui a ses propres piles ([`crate::grands_ouvrages`]).
    pub grands_ouvrages: BTreeSet<u64>,
    /// Mobilier et signalisation.
    pub mobilier: Vec<Element>,
}

impl Reglages {
    /// Réglages de l'affichage reçu.
    pub fn new(a: &Affichage) -> Reglages {
        Reglages {
            marquage: a.marquage().clone(),
            grands_ouvrages: a.grands_ouvrages().iter().flat_map(|o| o.ponts.iter().copied()).collect(),
            mobilier: a.mobilier().to_vec(),
        }
    }
}

/// En deçà, une altitude de la BD TOPO est inconnue (elle vaut −1000).
const ALTITUDE_INCONNUE: f32 = -500.0;
/// Écart des sommets le long d'un ruban (m).
const PAS: f32 = 2.0;
/// Le ruban au-dessus de son profil (m).
const DESSUS: f32 = 0.05;
/// L'accotement au-dessus du profil (m) : sous la surface des carrefours et sous toute chaussée, qui le recouvrent là
/// où deux routes se rejoignent.
const DESSUS_ACCOTEMENT: f32 = 0.0;
/// Le gravier d'un chemin au-dessus du profil (m) : l'enrobé d'une route ou d'un carrefour le recouvre aussi.
const DESSUS_CHEMIN: f32 = 0.01;
/// La surface d'un carrefour au-dessus de son relief aplani (m) : sous les rubans.
const DESSUS_CARREFOUR: f32 = 0.02;
/// Le relief aplani sous le profil (m).
const DESSOUS: f32 = 0.15;
/// Le relief aplani au-delà du bord de la chaussée (m) : une maille du relief (4 m) et un peu
/// plus, sinon le relief dépasse le ruban entre deux nœuds.
const DEBORD: f32 = 4.5;
/// Longueur d'une tranche de tablier (m) : il suit la pente de la chaussée.
const TRANCHE: f32 = 8.0;
/// Demi-côté d'une tile (m).
const DEMI_TILE: f32 = beta1_common::geo::TILE_SIZE / 2.0;

/// Routes d'une tile, en maillages locaux à son centre.
#[derive(Debug, Default, Clone)]
pub struct Routes {
    /// Rubans des routes et des voies ferrées, surfaces des carrefours : sans ombre portée.
    pub rubans: Maillage,
    /// Têtes de tunnel : portent une ombre.
    pub ouvrages: Maillage,
    /// Ponts entiers, par identifiant : chacun dessiné une fois, par une seule tile.
    pub ponts: Vec<(u64, Maillage)>,
    /// Leurs tabliers, pour y poser ce qui les passe.
    pub dessus: Vec<dessus::Dessus>,
    /// Mobilier et panneaux au bord des rues.
    pub mobilier: Vec<mobilier::Pose>,
}

/// Mètres d'un nombre de l'affichage (mm).
fn metres(mm: u32) -> f32 {
    mm as f32 / 1000.0
}

/// Demi-largeur (m) du ballast de `voies` voies ferrées.
fn demi_ballast(voies: u32, m: &Marquage) -> f32 {
    let [ballast, entraxe] = m.ouvrages.rails.map(metres);
    (ballast + entraxe * (voies.max(1) - 1) as f32) / 2.0
}

/// Demi-largeur (m) d'un tablier, sans ses accotements : la chaussée ou le ballast qu'il porte.
fn demi_tablier(d: &Deck, m: &Marquage) -> f32 {
    if d.nature == DECK_RAILWAY { demi_ballast(d.width_dm, m) } else { largeur(d.nature, d.width_dm, m) / 2.0 }
}

/// Largeur (m) d'une chaussée : celle de la BD TOPO (au moins la largeur minimale), sinon celle
/// de sa nature.
fn largeur(nature: u8, width_dm: u32, m: &Marquage) -> f32 {
    if width_dm > 0 {
        return (width_dm as f32 / 10.0).max(m.largeur_min as f32 / 1000.0);
    }
    m.largeurs.get(usize::from(nature)).map_or(5.0, |&l| l as f32 / 1000.0)
}

/// Profil de marquage d'une route.
fn profil_de(r: &Road) -> f32 {
    let sens_unique = matches!(r.direction, 1 | 2);
    match r.nature {
        0 if sens_unique => profil::AUTOROUTE,
        1 if sens_unique => profil::SEPAREE,
        0 | 1 => profil::ROUTE,
        3 => profil::BRETELLE,
        4 => profil::GIRATOIRE,
        5 | 6 => profil::TERRE,
        _ if sens_unique => profil::SENS_UNIQUE,
        _ if r.urban => profil::RUE,
        _ => profil::ROUTE,
    }
}

/// Unité u des lignes (m, IISR 7e partie, art. 113-1 C) : autoroutes, chaussées séparées et
/// bretelles ; routes importantes (importance 1 et 2) ; autres ; pistes cyclables.
fn unite(r: &Road, m: &Marquage) -> f32 {
    let k = match (r.nature, r.importance) {
        (0 | 1 | 3, _) => 0,
        (10, _) => 3,
        (_, 1 | 2) => 1,
        _ => 2,
    };
    m.unites[k] as f32 / 1000.0
}

/// Une route retenue : densifiée, son profil en long fixé.
struct Ruban {
    /// Points de l'axe (m, local à la tile), tous les [`PAS`] m au plus.
    pts: Vec<[f32; 2]>,
    /// Altitude de l'axe en chaque point (m).
    z: Vec<f32>,
    /// Abscisse de chaque point sur le tronçon entier (m) : les marquages se suivent d'une tile
    /// à l'autre.
    s: Vec<f32>,
    /// Demi-largeur de la chaussée (m).
    demi: f32,
    profil: f32,
    /// Au sol (aplanir le relief), ou sur un ouvrage.
    au_sol: bool,
    /// Longueur du tronçon entier (m).
    total: f32,
    /// Marge sans marquage (m) et marques transversales, au début et à la fin du tronçon.
    bouts: [(f32, u8); 2],
    /// Ligne axiale en chaque point : 0 discontinue, 1 continue, 2 annonce.
    axe: Vec<u8>,
    /// Unité u des lignes (m).
    u: f32,
    /// Sens inverse de la numérisation : l'écart à l'axe est retourné (la gauche du conducteur).
    inverse: bool,
}

/// Clé d'un point, au décimètre.
fn cle(p: [f32; 2]) -> (i32, i32) {
    ((p[0] * 10.0).round() as i32, (p[1] * 10.0).round() as i32)
}

/// Densifie une polyligne : un point tous les [`PAS`] m au plus ; `z` interpolée.
fn densifier(pts: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let l = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = (l / PAS).ceil().max(1.0) as usize;
        for k in 0..n {
            let t = k as f32 / n as f32;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]);
        }
    }
    out.extend(pts.last());
    out
}

/// Abscisses cumulées d'une polyligne, à partir de `debut`.
fn abscisses(pts: &[[f32; 2]], debut: f32) -> Vec<f32> {
    let mut s = vec![debut; pts.len()];
    for i in 1..pts.len() {
        s[i] = s[i - 1] + (pts[i][0] - pts[i - 1][0]).hypot(pts[i][1] - pts[i - 1][1]);
    }
    s
}

/// Moyenne glissante d'un profil en long sur ± `demi` m.
fn lisser(s: &[f32], z: &[f32], demi: f32) -> Vec<f32> {
    let n = z.len();
    let (mut a, mut b, mut somme) = (0usize, 0usize, 0.0f64);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        while b < n && s[b] <= s[i] + demi {
            somme += f64::from(z[b]);
            b += 1;
        }
        while s[a] < s[i] - demi {
            somme -= f64::from(z[a]);
            a += 1;
        }
        out.push((somme / (b - a) as f64) as f32);
    }
    out
}

/// Ligne axiale en chaque abscisse, d'après les zones du tronçon.
fn axe(r: &Road, s: &[f32]) -> Vec<u8> {
    s.iter()
        .map(|&x| {
            let dm = (x * 10.0) as u32;
            match r.zones.iter().find(|z| dm >= z.from_dm && dm < z.to_dm).map(|z| z.kind) {
                Some(ZONE_SOLID) => 1,
                Some(ZONE_WARNING) => 2,
                _ => 0,
            }
        })
        .collect()
}

/// Ruban d'une route de la tile.
fn ruban_route(r: &Road, m: &Marquage, sol: &Sol) -> Ruban {
    let d = densifier(&r.points);
    let pts: Vec<[f32; 2]> = d.iter().map(|p| [p[0], p[1]]).collect();
    let s = abscisses(&pts, r.offset_dm as f32 / 10.0);
    let au_sol = r.level == 0;
    let z = if au_sol {
        lisser(&s, &pts.iter().map(|&p| sol.altitude(p)).collect::<Vec<_>>(), metres(m.ouvrages.lissage))
    } else if d.iter().any(|p| p[2] < ALTITUDE_INCONNUE) {
        // Altitude restée inconnue (la chaîne n'a rien trouvé) : la droite entre les bouts.
        let (za, zb) = (sol.altitude(pts[0]), sol.altitude(pts[pts.len() - 1]));
        let (s0, l) = (s[0], (s[s.len() - 1] - s[0]).max(1e-3));
        s.iter().map(|&x| za + (zb - za) * (x - s0) / l).collect()
    } else {
        d.iter().map(|p| p[2]).collect()
    };
    let axe = if profil_de(r) == profil::ROUTE { axe(r, &s) } else { Vec::new() };
    let bout = |k: usize| (r.ends[k].margin_dm as f32 / 10.0, r.ends[k].marks);
    Ruban {
        pts,
        z,
        s,
        demi: largeur(r.nature, r.width_dm, m) / 2.0,
        profil: profil_de(r),
        au_sol,
        total: r.length_dm as f32 / 10.0,
        bouts: [bout(0), bout(1)],
        axe,
        u: unite(r, m),
        inverse: r.direction == 2,
    }
}

/// Ruban de ballast d'une voie ferrée de la tile, au sol ou sur ouvrage.
fn ruban_voie(v: &Railway, m: &Marquage, sol: &Sol) -> Ruban {
    let d = densifier(&v.points);
    let pts: Vec<[f32; 2]> = d.iter().map(|p| [p[0], p[1]]).collect();
    let s = abscisses(&pts, v.offset_dm as f32 / 10.0);
    let z = if v.level == 0 || d.iter().any(|p| p[2] < ALTITUDE_INCONNUE) {
        lisser(&s, &pts.iter().map(|&p| sol.altitude(p)).collect::<Vec<_>>(), metres(m.ouvrages.lissage))
    } else {
        d.iter().map(|p| p[2]).collect()
    };
    let voies = v.tracks.max(1);
    Ruban {
        pts,
        z,
        total: s[s.len() - 1],
        s,
        demi: demi_ballast(u32::from(voies), m),
        profil: profil::RAIL,
        au_sol: v.level == 0,
        bouts: [(0.0, 0); 2],
        axe: Vec::new(),
        u: f32::from(voies) / 1000.0,
        inverse: false,
    }
}

/// Routes, carrefours et ponts d'une tile ; aplanit le relief sous les chaussées.
pub fn construire(
    reseau: &Network,
    ponts: &[Bridge],
    carrefours: &[Junction],
    reglages: &Reglages,
    occupation: Option<&[u8]>,
    sol: &mut Sol,
) -> Routes {
    let m = &reglages.marquage;
    let routes: Vec<&Road> = reseau
        .roads
        .iter()
        .filter(|r| !r.fictive && r.level >= 0 && r.points.len() >= 2 && (r.nature <= 6 || r.nature == 10))
        .collect();
    // Le relief creusé sous les ponts d'abord : une route qui passe dessous suit le fond, pas le
    // remblai que le relief de l'IGN garde parfois.
    creuser_sous_ponts(sol, ponts);
    let mut rubans: Vec<Ruban> = routes.iter().map(|r| ruban_route(r, m, sol)).collect();
    let voies = reseau.railways.iter().filter(|v| v.level >= 0 && v.points.len() >= 2);
    rubans.extend(voies.map(|v| ruban_voie(v, m, sol)));
    // Rampes : une route ou une voie au sol qui touche le bout d'un tablier part de son altitude.
    let tabliers: HashMap<(i32, i32), f32> = ponts
        .iter()
        .flat_map(|p| &p.decks)
        .filter(|d| d.points.len() >= 2)
        .flat_map(|d| [d.points[0], d.points[d.points.len() - 1]])
        .filter(|p| p[2] > ALTITUDE_INCONNUE)
        .map(|p| (cle([p[0], p[1]]), p[2]))
        .collect();
    for r in rubans.iter_mut().filter(|r| r.au_sol) {
        rampes(r, &tabliers, metres(m.ouvrages.rampe));
    }
    sol_sur_la_carte(sol, ponts, occupation);
    let accotement = metres(m.accotement);
    aplanir(sol, &rubans, accotement);
    let surfaces: Vec<(Vec<[f32; 2]>, f32)> =
        carrefours.iter().filter(|c| c.level == 0).filter_map(|c| aplanir_carrefour(sol, c)).collect();
    let mut out = Routes::default();
    for r in &rubans {
        ruban(&mut out.rubans, r, accotement);
    }
    for (contour, z) in &surfaces {
        surface(&mut out.rubans, contour, *z, chemins_seuls(contour, &rubans));
    }
    tetes_de_tunnel(&mut out.ouvrages, reseau, &rubans, m);
    out.ponts = ponts.iter().filter_map(|p| Some((p.id, pont(p, reglages, sol)?))).collect();
    out.dessus = dessus::relever(ponts, reglages);
    out.mobilier = mobilier::semer(&routes, &rubans, &reglages.mobilier, metres(m.passage[0]), sol);
    out
}

/// Raccorde les bouts d'une route au sol aux tabliers qu'ils touchent, sur `rampe` m.
fn rampes(r: &mut Ruban, tabliers: &HashMap<(i32, i32), f32>, rampe: f32) {
    let n = r.pts.len();
    let (s0, s1) = (r.s[0], r.s[n - 1]);
    for k in 0..2 {
        let i0 = if k == 0 { 0 } else { n - 1 };
        let Some(&zt) = tabliers.get(&cle(r.pts[i0])) else { continue };
        let ecart = zt - r.z[i0];
        for i in 0..n {
            let d = if k == 0 { r.s[i] - s0 } else { s1 - r.s[i] };
            if d < rampe {
                r.z[i] += ecart * (1.0 - d / rampe);
            }
        }
    }
}

/// Axe principal d'un anneau : centre, direction de la longueur, étendues le long de l'axe et
/// en travers.
fn axe_principal(ext: &[[f32; 2]]) -> ([f32; 2], [f32; 2], [f32; 2], [f32; 2]) {
    let n = ext.len() as f32;
    let c = ext.iter().fold([0.0f32; 2], |a, q| [a[0] + q[0] / n, a[1] + q[1] / n]);
    let (mut sxx, mut syy, mut sxy) = (0.0f32, 0.0f32, 0.0f32);
    for q in ext {
        let (x, y) = (q[0] - c[0], q[1] - c[1]);
        sxx += x * x;
        syy += y * y;
        sxy += x * y;
    }
    let ang = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let axe = [ang.cos(), ang.sin()];
    let travers = [-axe[1], axe[0]];
    let proj = |q: [f32; 2], d: [f32; 2]| (q[0] - c[0]) * d[0] + (q[1] - c[1]) * d[1];
    let (mut a, mut t) = ([f32::MAX, f32::MIN], [f32::MAX, f32::MIN]);
    for q in ext {
        a = [a[0].min(proj(*q, axe)), a[1].max(proj(*q, axe))];
        t = [t[0].min(proj(*q, travers)), t[1].max(proj(*q, travers))];
    }
    (c, axe, a, t)
}

/// Altitude du sol posé sur la mer sous un pont (m) : juste au-dessus de la carte de fond (0 m),
/// qui y dessine la route du pont ; le sol, de la classe de l'eau (la chaîne la range sous les
/// tabliers), la recouvre.
const SUR_LA_CARTE: f32 = 0.05;

/// Le relief de l'IGN garde parfois le tablier des grands ponts : sous l'emprise d'un pont, chaque
/// nœud prend l'altitude la plus basse relevée de part et d'autre de l'ouvrage (l'eau, le fond de
/// la vallée), s'il est plus haut ; sur la mer, juste au-dessus de la carte ([`SUR_LA_CARTE`]).
fn creuser_sous_ponts(sol: &mut Sol, ponts: &[Bridge]) {
    let pas = crate::relief::PAS;
    let mut a_poser: Vec<(usize, f32)> = Vec::new();
    for p in ponts {
        let Geometry::Polygons(polys) = &p.geometry else { continue };
        for poly in polys {
            let Some(ext) = poly.first().filter(|e| e.len() >= 3) else { continue };
            let (c, axe, a, t) = axe_principal(ext);
            let travers = [-axe[1], axe[0]];
            let marge = 6.0;
            let n = |v: f32| (((v + DEMI_TILE) / pas).floor().max(0.0) as usize).min(COTE - 1);
            let (xs, ys): (Vec<f32>, Vec<f32>) = ext.iter().map(|q| (q[0], q[1])).unzip();
            let (x0, x1) =
                (xs.iter().copied().fold(f32::MAX, f32::min) - pas, xs.iter().copied().fold(f32::MIN, f32::max) + pas);
            let (y0, y1) =
                (ys.iter().copied().fold(f32::MAX, f32::min) - pas, ys.iter().copied().fold(f32::MIN, f32::max) + pas);
            if x1 < -DEMI_TILE || x0 > DEMI_TILE || y1 < -DEMI_TILE || y0 > DEMI_TILE {
                continue;
            }
            for j in n(y0)..=n(y1) {
                for i in n(x0)..=n(x1) {
                    let q = [i as f32 * pas - DEMI_TILE, j as f32 * pas - DEMI_TILE];
                    let (da, dt) = (
                        (q[0] - c[0]) * axe[0] + (q[1] - c[1]) * axe[1],
                        (q[0] - c[0]) * travers[0] + (q[1] - c[1]) * travers[1],
                    );
                    if da < a[0] || da > a[1] || dt < t[0] - pas || dt > t[1] + pas {
                        continue;
                    }
                    let cote_de =
                        |tt: f32| [c[0] + axe[0] * da + travers[0] * tt, c[1] + axe[1] * da + travers[1] * tt];
                    let bas = sol.altitude(cote_de(t[0] - marge)).min(sol.altitude(cote_de(t[1] + marge)));
                    let k = j * COTE + i;
                    if sol.alt[k] > bas + 1.0 {
                        a_poser.push((k, bas));
                    }
                }
            }
        }
    }
    for (k, z) in a_poser {
        sol.alt[k] = sol.alt[k].min(z);
    }
}

/// Sous les tabliers, sur la mer : les nœuds des cases d'eau salée que la chaîne y range (la
/// liste `water` des ponts) passent juste au-dessus de la carte ([`SUR_LA_CARTE`]).
fn sol_sur_la_carte(sol: &mut Sol, ponts: &[Bridge], occupation: Option<&[u8]>) {
    let Some(occ) = occupation else { return };
    let pas = crate::relief::PAS;
    for &c in ponts.iter().flat_map(|p| &p.water) {
        let c = c as usize;
        if occ.get(c).is_none_or(|o| o & (OCC_SEA | OCC_SALT) == 0) {
            continue;
        }
        // Case de 2 m (i, j) : les nœuds de 4 m qui la bordent, et un de plus autour (la carte
        // dessine la route du pont un peu plus large que l'emprise).
        let (x0, y0) = ((c % 500) as f32 * 2.0, (c / 500) as f32 * 2.0);
        let n = |v: f32| (v / pas) as usize;
        for j in n(y0).saturating_sub(1)..=(n(y0 + 2.0) + 1).min(COTE - 1) {
            for i in n(x0).saturating_sub(1)..=(n(x0 + 2.0) + 1).min(COTE - 1) {
                sol.alt[j * COTE + i] = SUR_LA_CARTE;
            }
        }
    }
}

/// Aplanit le relief sous les chaussées au sol : chaque nœud à moins de la demi-largeur plus
/// l'accotement et [`DEBORD`] d'un axe prend l'altitude de la route la plus proche, un peu dessous.
fn aplanir(sol: &mut Sol, rubans: &[Ruban], accotement: f32) {
    let pas = crate::relief::PAS;
    let mut meilleur: HashMap<usize, (f32, f32)> = HashMap::new();
    for r in rubans.iter().filter(|r| r.au_sol) {
        let portee = r.demi + accotement + DEBORD;
        for i in 0..r.pts.len().saturating_sub(1) {
            let (a, b) = (r.pts[i], r.pts[i + 1]);
            let (x0, x1) = (a[0].min(b[0]) - portee, a[0].max(b[0]) + portee);
            let (y0, y1) = (a[1].min(b[1]) - portee, a[1].max(b[1]) + portee);
            let n = |v: f32| (((v + DEMI_TILE) / pas).floor().max(0.0) as usize).min(COTE - 1);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l2 = (dx * dx + dy * dy).max(1e-6);
            for j in n(y0)..=n(y1) {
                for k in n(x0)..=n(x1) {
                    let q = [k as f32 * pas - DEMI_TILE, j as f32 * pas - DEMI_TILE];
                    let t = (((q[0] - a[0]) * dx + (q[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
                    let d = (q[0] - a[0] - dx * t).hypot(q[1] - a[1] - dy * t);
                    if d > portee {
                        continue;
                    }
                    let z = r.z[i] + (r.z[i + 1] - r.z[i]) * t - DESSOUS;
                    let e = meilleur.entry(j * COTE + k).or_insert((f32::MAX, z));
                    if d < e.0 {
                        *e = (d, z);
                    }
                }
            }
        }
    }
    // Ordre des clés indifférent : chaque nœud reçoit une seule valeur.
    for (k, (_, z)) in meilleur {
        sol.alt[k] = z;
    }
}

/// Ce que `garde` retient d'un polygone convexe : là où elle est positive (Sutherland-Hodgman).
pub(crate) fn couper(points: &[[f32; 2]], garde: impl Fn([f32; 2]) -> f32) -> Vec<[f32; 2]> {
    let mut v = Vec::with_capacity(points.len() + 1);
    for (k, &a) in points.iter().enumerate() {
        let b = points[(k + 1) % points.len()];
        let (ga, gb) = (garde(a), garde(b));
        if ga >= 0.0 {
            v.push(a);
        }
        if (ga > 0.0 && gb < 0.0) || (ga < 0.0 && gb > 0.0) {
            let t = ga / (ga - gb);
            v.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    v
}

/// Contour d'un carrefour coupé au carré de la tile : chaque tile dessine sa part, sans trou ni recouvrement.
fn couper_a_la_tile(contour: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let cotes = [(0, 1.0f32), (0, -1.0), (1, 1.0), (1, -1.0)];
    cotes.into_iter().fold(contour.to_vec(), |pts, (axe, signe)| couper(&pts, |p| DEMI_TILE - signe * p[axe]))
}

/// Point dans un polygone convexe (sens direct).
fn dans_convexe(c: &[[f32; 2]], q: [f32; 2]) -> bool {
    (0..c.len()).all(|i| {
        let (a, b) = (c[i], c[(i + 1) % c.len()]);
        (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]) >= 0.0
    })
}

/// Surface d'un carrefour (sa part dans la tile) et son altitude : la moyenne du relief aplani à
/// ses sommets ; le relief y est mis à plat, un peu dessous.
fn aplanir_carrefour(sol: &mut Sol, c: &Junction) -> Option<(Vec<[f32; 2]>, f32)> {
    let contour = couper_a_la_tile(&c.outline);
    if contour.len() < 3 {
        return None;
    }
    let z = contour.iter().map(|&p| sol.altitude(p)).sum::<f32>() / contour.len() as f32 + DESSOUS;
    let pas = crate::relief::PAS;
    let n = |v: f32| (((v + DEMI_TILE) / pas).floor().max(0.0) as usize).min(COTE - 1);
    let (x0, x1) = contour.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p[0]), m.1.max(p[0])));
    let (y0, y1) = contour.iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p[1]), m.1.max(p[1])));
    for j in n(y0)..=n(y1) {
        for i in n(x0)..=n(x1) {
            let q = [i as f32 * pas - DEMI_TILE, j as f32 * pas - DEMI_TILE];
            if dans_convexe(&contour, q) {
                let k = j * COTE + i;
                sol.alt[k] = sol.alt[k].min(z - DESSOUS);
            }
        }
    }
    Some((contour, z))
}

/// Seuls des chemins ont un bout dans le carrefour `contour`.
fn chemins_seuls(contour: &[[f32; 2]], rubans: &[Ruban]) -> bool {
    let au_sol = rubans.iter().filter(|r| r.au_sol && r.profil != profil::RAIL);
    let y_aboutit = |r: &&Ruban| [r.pts.first(), r.pts.last()].into_iter().flatten().any(|p| dans_convexe(contour, *p));
    let mut branches = au_sol.filter(y_aboutit).peekable();
    branches.peek().is_some() && branches.all(|r| r.profil == profil::TERRE)
}

/// Surface plate d'un carrefour, en éventail depuis son centre : de gravier (`chemins`) ou d'enrobé.
fn surface(m: &mut Maillage, contour: &[[f32; 2]], z: f32, chemins: bool) {
    let n = contour.len() as f32;
    let c = contour.iter().fold([0.0f32; 2], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n]);
    let base = m.positions.len() as u32;
    for p in std::iter::once(&c).chain(contour) {
        m.positions.push([p[0], p[1], z + DESSUS_CARREFOUR]);
        m.normales.push([0.0, 0.0, 1.0]);
        m.uv.push([0.0, 0.0]);
        m.uv_b.push([profil::CARREFOUR, f32::from(u8::from(chemins))]);
        m.couleurs.push([0.0; 4]);
    }
    let k = contour.len() as u32;
    for i in 0..k {
        m.indices.extend_from_slice(&[base, base + 1 + i, base + 1 + (i + 1) % k]);
    }
}

/// Le ruban d'une route. Au sol, ses accotements sont une bande à part, plus bas que toute chaussée : à un carrefour,
/// ceux de l'une ne dépassent pas sur l'autre. Sur un ouvrage, le tablier passe trop près : une seule bande.
fn ruban(m: &mut Maillage, r: &Ruban, accotement: f32) {
    let bord = r.demi + accotement;
    if r.au_sol && r.profil != profil::RAIL {
        bande(m, r, bord, DESSUS_ACCOTEMENT);
        bande(m, r, r.demi, if r.profil == profil::TERRE { DESSUS_CHEMIN } else { DESSUS });
    } else {
        bande(m, r, bord, DESSUS);
    }
}

/// Une bande le long d'un ruban, à `bord` m de part et d'autre de l'axe et à `dessus` m de son profil : deux sommets
/// (gauche, droite) par point.
fn bande(m: &mut Maillage, r: &Ruban, bord: f32, dessus: f32) {
    let n = r.pts.len();
    if n < 2 {
        return;
    }
    let base = m.positions.len() as u32;
    for i in 0..n {
        let (a, b) = (r.pts[i.saturating_sub(1)], r.pts[(i + 1).min(n - 1)]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-6);
        let g = [-dy / l, dx / l];
        let z = r.z[i] + dessus;
        for cote in [1.0f32, -1.0] {
            m.positions.push([r.pts[i][0] + g[0] * bord * cote, r.pts[i][1] + g[1] * bord * cote, z]);
            m.normales.push([0.0, 0.0, 1.0]);
            let t = if r.inverse { -bord * cote } else { bord * cote };
            m.uv.push([r.s[i], t]);
            // Demi-largeur et unité u, ensemble : u en mm × 100 + demi-largeur (m).
            m.uv_b.push([r.profil, (r.u * 1000.0).round() * 100.0 + r.demi]);
            let (g0, g1) =
                (r.bouts[0].0 + 1000.0 * f32::from(r.bouts[0].1), r.bouts[1].0 + 1000.0 * f32::from(r.bouts[1].1));
            m.couleurs.push([r.total, g0, g1, f32::from(r.axe.get(i).copied().unwrap_or(0))]);
        }
    }
    for i in 0..n as u32 - 1 {
        let (a, b, c, d) = (base + 2 * i, base + 2 * i + 1, base + 2 * i + 2, base + 2 * i + 3);
        // Sens direct vu d'en haut : gauche, droite, droite suivante ; gauche, droite suivante, gauche suivante.
        m.indices.extend_from_slice(&[a, b, d, a, d, c]);
    }
}

/// Têtes de tunnel : où une route au sol rejoint une route sous terre.
fn tetes_de_tunnel(o: &mut Maillage, reseau: &Network, rubans: &[Ruban], m: &Marquage) {
    let souterrains: std::collections::HashSet<(i32, i32)> = reseau
        .roads
        .iter()
        .filter(|r| r.level < 0 && r.points.len() >= 2)
        .flat_map(|r| [r.points[0], r.points[r.points.len() - 1]])
        .map(|p| cle([p[0], p[1]]))
        .collect();
    for r in rubans.iter().filter(|r| r.au_sol && r.profil != profil::RAIL) {
        let n = r.pts.len();
        for (i, j) in [(0, 1.min(n - 1)), (n - 1, n.saturating_sub(2))] {
            if souterrains.contains(&cle(r.pts[i])) {
                let demi = r.demi + metres(m.accotement);
                tete_de_tunnel(o, r.pts[i], r.pts[j], r.z[i], demi, m.ouvrages.tunnel.map(metres));
            }
        }
    }
}

/// Tête de tunnel générique en `p`, la route venant de `vers` : deux piédroits et un linteau de
/// béton, en travers de la chaussée. `tete` : hauteur, épaisseur, débord, linteau (m).
fn tete_de_tunnel(m: &mut Maillage, p: [f32; 2], vers: [f32; 2], z: f32, demi: f32, tete: [f32; 4]) {
    let (dx, dy) = (vers[0] - p[0], vers[1] - p[1]);
    let l = dx.hypot(dy).max(1e-3);
    let (a, t) = ([dx / l, dy / l], [-dy / l, dx / l]);
    let [h, e, deb, linteau] = tete;
    let pt = |da: f32, dt: f32| [p[0] + a[0] * da + t[0] * dt, p[1] + a[1] * da + t[1] * dt];
    let (w0, w1) = (demi, demi + deb);
    for cote in [1.0f32, -1.0] {
        let (u, v) = (w0 * cote, w1 * cote);
        let (u, v) = (u.min(v), u.max(v));
        pave(m, [pt(0.0, u), pt(e, u), pt(e, v), pt(0.0, v)], z - 2.0, z + h);
    }
    pave(m, [pt(0.0, -w1), pt(e, -w1), pt(e, w1), pt(0.0, w1)], z + h - linteau, z + h);
}

/// Ajoute un quadrilatère de béton (sens direct vu de sa normale) ; `piece` : tablier, flanc,
/// dessous, garde-corps, pile.
fn quad(m: &mut Maillage, p: [[f32; 3]; 4], piece: f32) {
    facette(m, p, [profil::BETON, piece], [0.0, 0.0, 0.0, 1.0]);
}

/// Ajoute un quadrilatère (sens direct vu de sa normale) ; `uv_b` : son profil et sa précision,
/// `couleur` : linéaire, lue par le seul profil [`profil::PEINT`].
pub(crate) fn facette(m: &mut Maillage, p: [[f32; 3]; 4], uv_b: [f32; 2], couleur: [f32; 4]) {
    let u = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let v = [p[3][0] - p[0][0], p[3][1] - p[0][1], p[3][2] - p[0][2]];
    let c = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let l = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt().max(1e-6);
    let base = m.positions.len() as u32;
    for q in p {
        m.positions.push(q);
        m.normales.push([c[0] / l, c[1] / l, c[2] / l]);
        m.uv.push([q[0], q[2]]);
        m.uv_b.push(uv_b);
        m.couleurs.push(couleur);
    }
    m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Un pavé de béton de base `b` (quatre coins, sens direct vu d'en haut), de `z0` à `z1`.
fn pave(m: &mut Maillage, b: [[f32; 2]; 4], z0: f32, z1: f32) {
    let h = |p: [f32; 2], z: f32| [p[0], p[1], z];
    quad(m, [h(b[0], z1), h(b[1], z1), h(b[2], z1), h(b[3], z1)], 4.0);
    for k in 0..4 {
        let (a, c) = (b[k], b[(k + 1) % 4]);
        quad(m, [h(a, z0), h(c, z0), h(c, z1), h(a, z1)], 4.0);
    }
}

/// Dans la tile (m, local) ?
fn dans_la_tile(p: [f32; 2]) -> bool {
    p[0].abs() <= DEMI_TILE && p[1].abs() <= DEMI_TILE
}

/// Un pont entier, dessiné depuis ses tabliers : la chaussée ou le ballast de chaque tronçon
/// porté (axe, largeur, altitude), garde-corps de part et d'autre, piles réparties le long de
/// l'ouvrage jusqu'au relief (C-09). Hors de la tile, le relief est inconnu : la pile descend au
/// niveau de la mer, cachée sous le sol. Sans tronçon porté : rien, l'emprise n'a pas d'altitude.
/// Un grand ouvrage a ses propres piles : ici, son seul tablier.
fn pont(p: &Bridge, reglages: &Reglages, sol: &Sol) -> Option<Maillage> {
    let m = &reglages.marquage;
    let mut o = Maillage::default();
    for d in p.decks.iter().filter(|d| d.points.len() >= 2 && d.points.iter().all(|q| q[2] > ALTITUDE_INCONNUE)) {
        let axe = Axe::new(&d.points);
        if axe.total() < 2.0 {
            continue;
        }
        let demi = demi_tablier(d, m) + metres(m.accotement);
        // Tranches de tablier, qui suivent la pente de la chaussée.
        let tranches = (axe.total() / TRANCHE).ceil().max(1.0) as usize;
        for k in 0..tranches {
            let x = |k: usize| axe.total() * k as f32 / tranches as f32;
            tranche(&mut o, axe.point_a(x(k)), axe.point_a(x(k + 1)), demi, &m.ouvrages);
        }
        if !reglages.grands_ouvrages.contains(&p.id) {
            piles(&mut o, &axe, demi, sol, &m.ouvrages);
        }
    }
    (!o.indices.is_empty()).then_some(o)
}

/// Axe d'un tablier, densifié : points (z du tablier) et abscisses.
struct Axe {
    pts: Vec<[f32; 3]>,
    s: Vec<f32>,
}

/// Un point de l'axe d'un tablier : position, altitude, normale (vers la gauche).
type PointAxe = ([f32; 2], f32, [f32; 2]);

impl Axe {
    fn new(points: &[[f32; 3]]) -> Axe {
        let pts = densifier(points);
        let s = abscisses(&pts.iter().map(|q| [q[0], q[1]]).collect::<Vec<_>>(), 0.0);
        Axe { pts, s }
    }

    fn total(&self) -> f32 {
        self.s[self.s.len() - 1]
    }

    /// Point à l'abscisse `x`.
    fn point_a(&self, x: f32) -> PointAxe {
        let s = &self.s;
        let k = s.partition_point(|&v| v < x).clamp(1, s.len() - 1);
        let t = ((x - s[k - 1]) / (s[k] - s[k - 1]).max(1e-6)).clamp(0.0, 1.0);
        let (a, b) = (self.pts[k - 1], self.pts[k]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-6);
        ([a[0] + dx * t, a[1] + dy * t], a[2] + (b[2] - a[2]) * t, [-dy / l, dx / l])
    }
}

/// Une tranche de tablier entre deux points de l'axe : dessus (sous le ruban de la chaussée),
/// flancs, dessous, et un garde-corps de chaque côté.
fn tranche(o: &mut Maillage, (p0, z0, n0): PointAxe, (p1, z1, n1): PointAxe, demi: f32, ouv: &Ouvrages) {
    let (tablier, [hauteur, epaisseur]) = (metres(ouv.tablier), ouv.garde_corps.map(metres));
    let b0 = |t: f32, z: f32| [p0[0] + n0[0] * t, p0[1] + n0[1] * t, z];
    let b1 = |t: f32, z: f32| [p1[0] + n1[0] * t, p1[1] + n1[1] * t, z];
    let (d0, d1) = (z0 - 0.02, z1 - 0.02);
    let (s0, s1) = (z0 - tablier, z1 - tablier);
    quad(o, [b0(-demi, d0), b1(-demi, d1), b1(demi, d1), b0(demi, d0)], 0.0);
    quad(o, [b0(-demi, s0), b1(-demi, s1), b1(-demi, z1), b0(-demi, z0)], 1.0);
    quad(o, [b1(demi, s1), b0(demi, s0), b0(demi, z0), b1(demi, z1)], 1.0);
    quad(o, [b0(demi, s0), b1(demi, s1), b1(-demi, s1), b0(-demi, s0)], 2.0);
    let (h0, h1) = (z0 + hauteur, z1 + hauteur);
    for (t, e) in [(-demi, epaisseur), (demi, -epaisseur)] {
        quad(o, [b0(t, z0), b1(t, z1), b1(t, h1), b0(t, h0)], 3.0);
        quad(o, [b1(t + e, z1), b0(t + e, z0), b0(t + e, h0), b1(t + e, h1)], 3.0);
        quad(o, [b0(t, h0), b1(t, h1), b1(t + e, h1), b0(t + e, h0)], 3.0);
    }
}

/// Piles : une par portée, du dessous du tablier au relief.
fn piles(o: &mut Maillage, axe: &Axe, demi: f32, sol: &Sol, ouv: &Ouvrages) {
    let travees = (axe.total() / metres(ouv.portee)).round().max(1.0) as usize;
    let [min, max] = ouv.pile_bornes.map(metres);
    // La part est en millièmes.
    let largeur_pile = (2.0 * demi * metres(ouv.pile_part)).clamp(min, max);
    for k in 1..travees {
        let (c, z, n) = axe.point_a(axe.total() * k as f32 / travees as f32);
        let haut = z - metres(ouv.tablier);
        let bas = if dans_la_tile(c) { sol.altitude(c).max(MER) - 2.0 } else { MER - 2.0 };
        if haut - bas < 1.0 {
            continue;
        }
        let (e, l) = (metres(ouv.pile) / 2.0, largeur_pile / 2.0);
        let a = [n[1], -n[0]];
        let coin = |da: f32, dt: f32| [c[0] + a[0] * da + n[0] * dt, c[1] + a[1] * da + n[1] * dt];
        pave(o, [coin(-e, -l), coin(e, -l), coin(e, l), coin(-e, l)], bas, haut);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::tile::codes::{MARK_GIVE_WAY, ZONE_SOLID};
    use beta1_common::tile::sections::{Cycle, Deck, LineZone, RoadEnd};

    use super::*;

    pub fn sol_plat(z: f32) -> Sol {
        Sol { alt: vec![z; COTE * COTE], couleurs: vec![[0; 3]; COTE * COTE] }
    }

    pub fn route(points: Vec<[f32; 3]>, nature: u8, level: i8) -> Road {
        Road {
            id: 1,
            nature,
            importance: 3,
            level,
            width_dm: 60,
            lanes: 2,
            speed: 80,
            class: 254,
            cycle: [Cycle::default(); 2],
            bus: 254,
            offset_dm: 1000,
            length_dm: 4000,
            ends: [RoadEnd::default(), RoadEnd { margin_dm: 45, marks: MARK_GIVE_WAY }],
            zones: vec![LineZone { from_dm: 1500, to_dm: 2000, kind: ZONE_SOLID }],
            points,
            ..Road::default()
        }
    }

    #[test]
    fn ruban_marques_et_relief_aplani() {
        let mut sol = sol_plat(10.0);
        let r = route(vec![[-100.0, 0.0, 0.0], [100.0, 0.0, 0.0]], 2, 0);
        let reseau = Network { roads: vec![r], railways: Vec::new() };
        let out = construire(&reseau, &[], &[], &Reglages::default(), None, &mut sol);
        let rb = &out.rubans;
        assert_eq!(rb.positions.len(), 2 * 2 * 101, "un point tous les 2 m, deux sommets par point et par bande");
        // Abscisse du tronçon : 100 m au début du morceau.
        assert!((rb.uv[0][0] - 100.0).abs() < 1e-3 && (rb.uv[200][0] - 300.0).abs() < 1e-3);
        // Longueur du tronçon, marge et marque de la fin, zone continue de 150 à 200 m.
        assert_eq!(rb.couleurs[0][0], 400.0);
        assert!((rb.couleurs[0][2] - (4.5 + 1000.0 * f32::from(MARK_GIVE_WAY))).abs() < 1e-3);
        let axe: Vec<f32> = rb.couleurs[202..].iter().step_by(2).map(|c| c[3]).collect();
        assert_eq!((axe[0], axe[30], axe[60]), (0.0, 1.0, 0.0));
        // Le relief aplani sous la chaussée, un peu dessous.
        assert!((sol.altitude([0.0, 0.0]) - (10.0 - DESSOUS)).abs() < 1e-3);
        // L'accotement déborde de la chaussée (6 m), et passe dessous.
        let [accotement, chaussee] = [100, 302].map(|k: usize| rb.positions[k]);
        assert!((accotement[1] - 3.8).abs() < 1e-3 && (chaussee[1] - 3.0).abs() < 1e-3, "{accotement:?} {chaussee:?}");
        assert!((chaussee[2] - (10.0 + DESSUS)).abs() < 1e-3);
        assert!(accotement[2] < 10.0 + DESSUS_CARREFOUR, "sous la surface d'un carrefour");
    }

    #[test]
    fn pont_entier_et_rampe() {
        let mut sol = sol_plat(0.0);
        let deck = Deck { road: 7, nature: 2, width_dm: 70, points: vec![[-200.0, 0.0, 20.0], [700.0, 0.0, 20.0]] };
        let p = Bridge { id: 99, crosses: 1, roads: 1, carried: vec![7], decks: vec![deck], ..Bridge::default() };
        // Une route au sol qui arrive au bout du tablier.
        let r = route(vec![[-300.0, 0.0, 0.0], [-200.0, 0.0, 0.0]], 2, 0);
        let out = construire(
            &Network { roads: vec![r], railways: Vec::new() },
            &[p],
            &[],
            &Reglages::default(),
            None,
            &mut sol,
        );
        assert_eq!(out.ponts.len(), 1);
        let (id, m) = &out.ponts[0];
        assert_eq!(*id, 99);
        // Le pont entier, même hors de la tile (jusqu'à x = 700) ; ses piles descendent sous la mer.
        assert!(m.positions.iter().any(|q| q[0] > 650.0));
        assert!(m.positions.iter().any(|q| q[2] < MER - 1.0));
        // On s'y tient sur toute sa longueur, et le sol dessous reste le sol.
        let porte = |x: f32| dessus::porte(&out.dessus, [x, 2.0], None, || false);
        assert!([-199.0, 0.0, 499.0].iter().all(|&x| porte(x) == Some(20.0 + DESSUS)) && porte(-210.0).is_none());
        assert!(sol.altitude([0.0, 0.0]) <= 0.0);
        // La rampe monte au tablier.
        let z_bout = out.rubans.positions[out.rubans.positions.len() - 1][2];
        assert!((z_bout - (20.0 + DESSUS)).abs() < 1e-3, "{z_bout}");
    }

    #[test]
    fn pont_ferroviaire_et_nombres_de_l_affichage() {
        let mut sol = sol_plat(0.0);
        // Deux voies sur un viaduc de 64 m, à 20 m ; une voie au sol arrive à son bout.
        let deck =
            Deck { road: 7, nature: DECK_RAILWAY, width_dm: 2, points: vec![[0.0, 0.0, 20.0], [64.0, 0.0, 20.0]] };
        let p = Bridge { id: 5, railways: 1, decks: vec![deck], ..Bridge::default() };
        let v = Railway { id: 8, tracks: 2, points: vec![[-100.0, 0.0, 0.0], [0.0, 0.0, 0.0]], ..Railway::default() };
        let mut m = Marquage::default();
        m.ouvrages.garde_corps = [3_000, 250];
        m.ouvrages.portee = 16_000;
        let reseau = Network { roads: Vec::new(), railways: vec![v] };
        let mut reglages = Reglages { marquage: m, ..Reglages::default() };
        let out = construire(&reseau, std::slice::from_ref(&p), &[], &reglages, None, &mut sol);
        let (_, pont) = &out.ponts[0];
        let max = |f: fn(&[f32; 3]) -> f32| pont.positions.iter().map(f).fold(f32::MIN, f32::max);
        // Largeur : ballast de deux voies (3,2 + 4,5 m) et les accotements (0,8 m de chaque côté).
        assert!((max(|q| q[1]) - (3.85 + 0.8)).abs() < 1e-3);
        // Le garde-corps suit l'affichage ; trois piles pour quatre travées de 16 m.
        assert!((max(|q| q[2]) - 23.0).abs() < 1e-3);
        let pieds = pont.positions.iter().filter(|q| q[2] < 0.0).count();
        assert_eq!(pieds, 3 * 4 * 2, "quatre faces par pile, deux sommets au pied de chacune");
        // Pont d'un grand ouvrage : son tablier, sans les piles générées.
        reglages.grands_ouvrages.insert(5);
        let seul = construire(&reseau, &[p], &[], &reglages, None, &mut sol_plat(0.0));
        assert!(seul.ponts[0].1.positions.iter().all(|q| q[2] > 18.0));
        // La voie au sol monte au viaduc.
        let z_bout = out.rubans.positions[out.rubans.positions.len() - 1][2];
        assert!((z_bout - (20.0 + DESSUS)).abs() < 1e-3, "{z_bout}");
    }

    #[test]
    fn sol_au_dessus_de_la_carte_sous_un_pont_en_mer() {
        // La case (250, 250) est de la mer sous le pont ; (10, 10) de l'eau douce.
        let mut sol = sol_plat(MER);
        let mut occ = vec![0u8; 500 * 500];
        occ[250 * 500 + 250] = OCC_SEA;
        occ[10 * 500 + 10] = beta1_common::tile::codes::OCC_WATER;
        let p = Bridge { id: 1, water: vec![10 * 500 + 10, 250 * 500 + 250], ..Bridge::default() };
        sol_sur_la_carte(&mut sol, &[p], Some(&occ));
        assert_eq!(sol.alt[125 * COTE + 125], SUR_LA_CARTE);
        assert_eq!(sol.alt[124 * COTE + 124], SUR_LA_CARTE, "un nœud de plus autour");
        assert_eq!(sol.alt[5 * COTE + 5], MER, "l'eau douce garde son relief");
    }

    #[test]
    fn un_croisement_de_chemins_reste_en_gravier() {
        let chemin = |vers: [f32; 2]| route(vec![[0.0, 0.0, 0.0], [vers[0], vers[1], 0.0]], 6, 0);
        let croisement = |autres: Vec<Road>| {
            let mut roads = vec![chemin([80.0, 0.0]), chemin([-80.0, 0.0])];
            roads.extend(autres);
            let j = Junction {
                id: 1,
                flags: 0,
                level: 0,
                outline: vec![[-5.0, -3.0], [5.0, -3.0], [5.0, 3.0], [-5.0, 3.0]],
            };
            let reseau = Network { roads, railways: Vec::new() };
            let rb = construire(&reseau, &[], &[j], &Reglages::default(), None, &mut sol_plat(5.0)).rubans;
            let surface = rb.uv_b.iter().position(|b| b[0] == profil::CARREFOUR).unwrap();
            let plus_haut = |p: f32| {
                let du_profil = rb.positions.iter().zip(&rb.uv_b).filter(|(_, b)| b[0] == p).map(|(q, _)| q[2]);
                du_profil.fold(f32::MIN, f32::max)
            };
            (rb.uv_b[surface][1], rb.positions[surface][2], plus_haut(profil::TERRE), plus_haut(profil::ROUTE))
        };
        let (gravier, z, chemins, _) = croisement(vec![chemin([0.0, 80.0])]);
        assert_eq!(gravier, 1.0);
        assert!(chemins < z, "{chemins} sous {z}");
        // Une route y passe : son enrobé recouvre le bout des chemins.
        let (gravier, z, chemins, route) = croisement(vec![route(vec![[0.0, 0.0, 0.0], [0.0, 80.0, 0.0]], 2, 0)]);
        assert_eq!(gravier, 0.0);
        assert!(chemins < z && z < route, "{chemins}, {z}, {route}");
    }

    #[test]
    fn carrefour_coupe_a_la_tile() {
        let c = couper_a_la_tile(&[[480.0, -10.0], [520.0, -10.0], [520.0, 10.0], [480.0, 10.0]]);
        assert!(c.iter().all(|p| p[0] <= 500.0));
        assert_eq!(c.len(), 4);
        assert!(couper_a_la_tile(&[[600.0, 0.0], [700.0, 0.0], [650.0, 50.0]]).is_empty());
        let mut sol = sol_plat(5.0);
        let j = Junction {
            id: 1,
            flags: 0,
            level: 0,
            outline: vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]],
        };
        let out = construire(&Network::default(), &[], &[j], &Reglages::default(), None, &mut sol);
        assert_eq!(out.rubans.positions.len(), 5);
        assert_eq!(out.rubans.uv_b[0][0], profil::CARREFOUR);
        assert!(out.rubans.positions.iter().all(|p| (p[2] - (5.0 + DESSOUS + DESSUS_CARREFOUR)).abs() < 1e-3));
        assert!((sol.altitude([0.0, 0.0]) - 5.0).abs() < 1e-3);
    }
}
