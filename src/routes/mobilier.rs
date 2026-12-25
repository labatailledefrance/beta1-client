//! Mobilier et signalisation au bord des rues (G-06, C-09) : lampadaires, bancs, abribus et
//! poubelles semés le long des rues par hachage, comme les arbres ; feux, STOP, cédez-le-passage
//! et sens interdits là où les tiles disent les marques des carrefours. Sans effet en jeu.
//!
//! Les éléments et leurs nombres viennent de l'affichage (mod `base`) ; les règles sont ici. Les
//! places d'une rue se comptent sur le tronçon entier : elles se suivent d'une tile à l'autre.

use std::collections::HashMap;

use beta1_common::affichage::mobilier::{self as codes, Element, Lumiere, Place};
use beta1_common::rng::{hash3, uniform};
use beta1_common::tile::codes::{MARK_CROSSING, MARK_GIVE_WAY, MARK_SIGNALS, MARK_STOP};
use beta1_common::tile::sections::{Building, Road};

use super::{Ruban, dans_la_tile, metres};
use crate::relief::Sol;

/// Un élément posé : rang dans le mobilier de l'affichage, pied (m, local à la tile), cap de son
/// modèle (rad, sens direct depuis l'est).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub element: u8,
    pub pied: [f32; 3],
    pub cap: f32,
}

impl Pose {
    /// Sa lampe, si l'élément `e` qu'il montre en a une (G-04) : où elle est (m, local à la tile), sa lumière.
    pub fn lampe(&self, e: &Element) -> Option<([f32; 3], Lumiere)> {
        let l = e.lumiere?;
        let (vers, avance) = (self.cap + f32::from(e.face).to_radians(), metres(l.avance));
        let [x, y, z] = self.pied;
        Some(([x + vers.cos() * avance, y + vers.sin() * avance, z + metres(l.hauteur)], l))
    }
}

/// Longueur libre de tout élément semé aux abords d'un carrefour (m).
const DEGAGEMENT: f32 = 4.0;
/// Écart au moins entre deux éléments d'un même côté (m).
const ECART: f32 = 2.5;
/// Libre au bord d'une autre chaussée (m).
const BORD: f32 = 0.2;
/// Libre au pied d'un mur (m).
const MUR: f32 = 0.3;
/// Côté d'une maille de la recherche des autres chaussées (m) : la plus large y tient avec sa voisine.
const MAILLE: f32 = 16.0;
/// Libre de part et d'autre d'un passage piéton, avant la ligne des feux (m) : comme le shader des routes.
const AUTOUR_DU_PASSAGE: f32 = 2.5;

/// Natures de route bordées de mobilier : à une ou à deux chaussées.
const RUES: [u8; 2] = [1, 2];
/// Anneau d'un giratoire : ni sens interdit, ni panneau.
const GIRATOIRE: u8 = 4;

/// Tirage de 0 à 1 d'une place : tronçon, élément, rang.
fn tirage(id: u64, element: usize, rang: u32) -> f32 {
    uniform(hash3(id, element as u64, u64::from(rang)))
}

/// Une route et son ruban.
#[derive(Clone, Copy)]
struct Voie<'a> {
    route: &'a Road,
    ruban: &'a Ruban,
}

impl Voie<'_> {
    /// Point de l'axe à l'abscisse `s` du tronçon et direction de la numérisation ; `None` hors du morceau.
    fn axe(&self, s: f32) -> Option<([f32; 2], [f32; 2])> {
        let r = self.ruban;
        let i = r.s.partition_point(|&x| x <= s);
        if i == 0 || i >= r.s.len() {
            return None;
        }
        let (a, b, l) = (r.pts[i - 1], r.pts[i], (r.s[i] - r.s[i - 1]).max(1e-3));
        let t = (s - r.s[i - 1]) / l;
        let d = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
        Some(([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t], d))
    }

    /// On y arrive au bout `k` (0 : le début du tronçon).
    fn arrivee(&self, k: usize) -> bool {
        self.route.direction != [1, 2][k]
    }

    /// On ne peut qu'en sortir au bout `k` : par là, elle est en sens interdit.
    fn interdite(&self, k: usize) -> bool {
        self.route.direction == [2, 1][k] && self.route.nature != GIRATOIRE
    }

    /// Abscisse à `d` m du bout `k`, et sens de la marche vers ce bout (+1 : celui de la numérisation).
    fn depuis(&self, k: usize, d: f32) -> (f32, f32) {
        if k == 0 { (d, -1.0) } else { (self.ruban.total - d, 1.0) }
    }

    /// Les deux bouts libres d'éléments semés.
    fn libre(&self) -> [f32; 2] {
        let bout = |k: usize| self.ruban.bouts[k].0 + if self.ruban.bouts[k].0 > 0.0 { DEGAGEMENT } else { 0.0 };
        [bout(0), self.ruban.total - bout(1)]
    }
}

/// Où se dresse le signal de rang `signal` au bout `k` : distance au bout (m), et s'il s'adresse à qui
/// arriverait en sens interdit.
fn place_signal(v: &Voie, k: usize, signal: u8, passage: f32) -> Option<(f32, bool)> {
    let (marge, marques) = v.ruban.bouts[k];
    // Sans surface de carrefour, le bout est une impasse ou la suite d'une même route.
    if marge <= 0.0 {
        return None;
    }
    let marque = |m: u8| (marques & m != 0 && v.arrivee(k)).then_some((marge, false));
    let grande = |importance: u8| v.arrivee(k) && v.route.importance <= importance && RUES.contains(&v.route.nature);
    match signal {
        codes::FEUX => {
            let passage = if marques & MARK_CROSSING != 0 { passage + AUTOUR_DU_PASSAGE } else { 0.0 };
            marque(MARK_SIGNALS).map(|(d, x)| (d + passage, x))
        }
        codes::STOP => marque(MARK_STOP),
        codes::CEDEZ => marque(MARK_GIVE_WAY),
        codes::SENS_INTERDIT => v.interdite(k).then_some((marge, true)),
        // Hors agglomération, aucune marque à son bout alors qu'elle croise une autre route.
        codes::PRIORITE => {
            let sans_marque = marques & (MARK_SIGNALS | MARK_STOP | MARK_GIVE_WAY) == 0;
            (!v.route.urban && sans_marque && grande(4)).then_some((marge, false))
        }
        codes::DIRECTION => (v.route.urban && grande(3)).then_some((marge, false)),
        _ => None,
    }
}

/// Ce qui a déjà été posé au bord d'un morceau : abscisse et côté (vrai : à droite de la numérisation).
type Bord = Vec<(f32, bool)>;

/// Semis d'une tile.
struct Semis<'a> {
    sol: &'a Sol,
    rubans: &'a [Ruban],
    /// Points des chaussées et voies ferrées au sol par maille : (ruban, point).
    mailles: HashMap<(i32, i32), Vec<(u32, u32)>>,
    poses: Vec<Pose>,
}

impl<'a> Semis<'a> {
    fn new(sol: &'a Sol, rubans: &'a [Ruban]) -> Semis<'a> {
        let mut mailles: HashMap<_, Vec<_>> = HashMap::new();
        for (i, r) in rubans.iter().enumerate().filter(|(_, r)| r.au_sol) {
            for (k, p) in r.pts.iter().enumerate() {
                mailles.entry(maille(*p)).or_default().push((i as u32, k as u32));
            }
        }
        Semis { sol, rubans, mailles, poses: Vec::new() }
    }

    /// Hors de toute chaussée et de toute voie ferrée, dans la tile.
    fn degage(&self, p: [f32; 2]) -> bool {
        let (i, j) = maille(p);
        let autour = (-1..=1).flat_map(|di| (-1..=1).map(move |dj| (i + di, j + dj)));
        dans_la_tile(p)
            && autour.filter_map(|m| self.mailles.get(&m)).flatten().all(|&(r, k)| {
                let r = &self.rubans[r as usize];
                let q = r.pts[k as usize];
                (q[0] - p[0]).hypot(q[1] - p[1]) >= r.demi + BORD
            })
    }

    /// Pose l'élément `e` au bord de `v`, à droite de qui y roule dans le sens `sens` à l'abscisse `s` ;
    /// il fait face à la chaussée, ou au conducteur.
    fn poser(&mut self, v: &Voie, bord: &mut Bord, (rang, e): (usize, &Element), (s, sens): (f32, f32)) {
        let Some((axe, d)) = v.axe(s) else { return };
        let droite = sens > 0.0;
        if bord.iter().any(|&(x, cote)| cote == droite && (x - s).abs() < ECART) {
            return;
        }
        let marche = d.map(|x| x * sens);
        let dehors = [marche[1], -marche[0]];
        let recul = v.ruban.demi + metres(e.recul);
        let p = [axe[0] + dehors[0] * recul, axe[1] + dehors[1] * recul];
        if !self.degage(p) {
            return;
        }
        let vers = if matches!(e.place, Place::Signal { .. }) { marche } else { dehors };
        let cap = (-vers[1]).atan2(-vers[0]) - f32::from(e.face).to_radians();
        self.poses.push(Pose { element: rang as u8, pied: [p[0], p[1], self.sol.altitude(p)], cap });
        bord.push((s, droite));
    }

    /// Signal au bout `k` d'une route.
    fn signaler(&mut self, v: &Voie, bord: &mut Bord, (rang, e): (usize, &Element), k: usize, passage: f32) {
        let Place::Signal { signal, avance } = e.place else { return };
        let Some((d, contresens)) = place_signal(v, k, signal, passage) else { return };
        let d = d + metres(avance);
        let autre = v.ruban.bouts[1 - k].0;
        if d + autre > v.ruban.total || tirage(v.route.id, rang, k as u32) * 100.0 >= f32::from(e.part) {
            return;
        }
        let (s, sens) = v.depuis(k, d);
        self.poser(v, bord, (rang, e), (s, if contresens { -sens } else { sens }));
    }

    /// Élément semé tout le long d'une rue.
    fn border(&mut self, v: &Voie, bord: &mut Bord, (rang, e): (usize, &Element)) {
        let Place::Rue { ecart, largeur_min, deux_cotes, importance } = e.place else { return };
        let (r, largeur) = (v.route, 2.0 * v.ruban.demi);
        if !r.urban || !RUES.contains(&r.nature) || r.importance > importance || largeur < metres(largeur_min) {
            return;
        }
        // Le bord droit d'une chaussée séparée ; sinon un côté tiré au sort, ou les deux en quinconce.
        let sens = |direct| if direct { 1.0 } else { -1.0 };
        let cotes = match r.direction {
            1 | 2 if r.nature == 1 => vec![sens(r.direction == 1)],
            _ if largeur >= metres(deux_cotes) => vec![1.0, -1.0],
            _ => vec![sens(tirage(r.id, rang, u32::MAX) < 0.5)],
        };
        let [de, a] = v.libre();
        let (longueur, morceau) = (a - de, [v.ruban.s[0], v.ruban.s[v.ruban.s.len() - 1]]);
        for (c, &sens) in cotes.iter().enumerate() {
            // Une rue plus courte que l'écart en reçoit un de temps en temps.
            let n = (longueur / metres(ecart) + tirage(r.id, rang, u32::MAX - 1 - c as u32)).floor();
            if n < 1.0 {
                continue;
            }
            let (pas, decalage) = (longueur / n, if cotes.len() == 1 { 0.5 } else { 0.25 + 0.5 * c as f32 });
            let place = |i: f32| de + pas * (i + decalage);
            // Les seules places du morceau : le tronçon peut faire des kilomètres.
            let premiere = ((morceau[0] - de) / pas - decalage).ceil().max(0.0);
            let places = (premiere as u32..n as u32).map(|i| (i, place(i as f32)));
            for (i, s) in places.take_while(|&(_, s)| s <= morceau[1]) {
                if tirage(r.id, rang, 2 * i + c as u32) * 100.0 < f32::from(e.part) {
                    self.poser(v, bord, (rang, e), (s, sens));
                }
            }
        }
    }
}

/// Maille d'un point.
fn maille(p: [f32; 2]) -> (i32, i32) {
    ((p[0] / MAILLE).floor() as i32, (p[1] / MAILLE).floor() as i32)
}

/// Mobilier et signaux d'une tile, hors de ses chaussées : d'abord les signaux, puis ce qui se sème, dans
/// l'ordre de l'affichage. `rubans` : ceux des `routes`, dans le même ordre, puis des voies ferrées ;
/// `passage` : longueur d'un passage piéton (m).
pub(super) fn semer(routes: &[&Road], rubans: &[Ruban], mobilier: &[Element], passage: f32, sol: &Sol) -> Vec<Pose> {
    if mobilier.is_empty() {
        return Vec::new();
    }
    let mut semis = Semis::new(sol, rubans);
    for v in routes.iter().zip(rubans).map(|(route, ruban)| Voie { route, ruban }).filter(|v| v.ruban.au_sol) {
        let mut bord = Bord::new();
        for e in mobilier.iter().enumerate() {
            for k in 0..2 {
                semis.signaler(&v, &mut bord, e, k, passage);
            }
        }
        for e in mobilier.iter().enumerate() {
            semis.border(&v, &mut bord, e);
        }
    }
    semis.poses
}

/// Retire ce qui est dans un bâtiment ou contre son mur : les rues anciennes n'ont pas de trottoir.
pub fn hors_des_murs(poses: &mut Vec<Pose>, bats: &[Building]) {
    let mut mailles: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, p) in poses.iter().enumerate() {
        mailles.entry(maille([p.pied[0], p.pied[1]])).or_default().push(i);
    }
    let mut pris = vec![false; poses.len()];
    for anneau in bats.iter().flat_map(|b| &b.polygons).filter_map(|p| p.first()) {
        let borne = |k: usize, f: fn(f32, f32) -> f32, z: f32| anneau.iter().map(|q| q[k]).fold(z, f);
        let min = maille([borne(0, f32::min, f32::MAX) - MUR, borne(1, f32::min, f32::MAX) - MUR]);
        let max = maille([borne(0, f32::max, f32::MIN) + MUR, borne(1, f32::max, f32::MIN) + MUR]);
        for m in (min.0..=max.0).flat_map(|i| (min.1..=max.1).map(move |j| (i, j))) {
            for &i in mailles.get(&m).into_iter().flatten() {
                let [x, y, _] = poses[i].pied;
                pris[i] |= touche(anneau, [x, y]);
            }
        }
    }
    let mut pris = pris.into_iter();
    poses.retain(|_| !pris.next().unwrap_or(false));
}

/// `p` est dans l'anneau, ou à moins de [`MUR`] de lui.
fn touche(anneau: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut dedans = false;
    for (k, a) in anneau.iter().enumerate() {
        let b = anneau[(k + 1) % anneau.len()];
        let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        if (a[1] > p[1]) != (b[1] > p[1]) && q[0] < d[0] * q[1] / d[1] {
            dedans = !dedans;
        }
        let t = ((q[0] * d[0] + q[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-6)).clamp(0.0, 1.0);
        if (q[0] - d[0] * t).hypot(q[1] - d[1] * t) < MUR {
            return true;
        }
    }
    dedans
}

#[cfg(test)]
mod tests {
    use beta1_common::tile::sections::{Network, Railway, RoadEnd};

    use super::super::tests::{route, sol_plat};
    use super::super::{Reglages, construire};
    use super::*;
    use crate::batiments::tests::{bat, rect};
    use bevy::math::Vec2;

    fn element(modele: &str, place: Place) -> Element {
        Element { id: modele.into(), modele: modele.into(), face: 0, recul: 600, part: 100, place, lumiere: None }
    }

    fn rue(ecart: u32, deux_cotes: u32) -> Place {
        Place::Rue { ecart, largeur_min: 4_000, deux_cotes, importance: 5 }
    }

    /// Une rue de 6 m de large d'ouest en est, de x = -200 à 200, un carrefour à chaque bout.
    fn ville(direction: u8, marques: [u8; 2]) -> Road {
        let ends = marques.map(|marks| RoadEnd { margin_dm: 60, marks });
        Road {
            direction,
            urban: true,
            offset_dm: 0,
            length_dm: 4000,
            ends,
            zones: vec![],
            ..route(vec![[-200.0, 0.0, 0.0], [200.0, 0.0, 0.0]], 2, 0)
        }
    }

    fn poser(routes: Vec<Road>, railways: Vec<Railway>, mobilier: Vec<Element>) -> Vec<Pose> {
        let reglages = Reglages { mobilier, ..Reglages::default() };
        construire(&Network { roads: routes, railways }, &[], &[], &reglages, None, &mut sol_plat(10.0)).mobilier
    }

    #[test]
    fn lampadaires_le_long_d_une_rue() {
        let un = poser(vec![ville(0, [0, 0])], vec![], vec![element("lampadaire", rue(30_000, 9_000))]);
        assert!((12..=13).contains(&un.len()), "380 m à 30 m d'écart : {}", un.len());
        let y = un[0].pied[1];
        assert!((y.abs() - 3.6).abs() < 1e-3 && un.iter().all(|p| p.pied[1] == y), "un seul côté : {un:?}");
        assert!(un.iter().all(|p| p.pied[0].abs() < 190.0), "pas dans les carrefours");
        // Sa crosse au-dessus de la chaussée.
        let vers = Vec2::from_angle(un[0].cap);
        assert!((vers.y + y.signum()).abs() < 1e-5 && vers.x.abs() < 1e-5);
        assert_eq!(un, poser(vec![ville(0, [0, 0])], vec![], vec![element("lampadaire", rue(30_000, 9_000))]));

        let deux = poser(vec![ville(0, [0, 0])], vec![], vec![element("lampadaire", rue(30_000, 6_000))]);
        assert!(deux.iter().any(|p| p.pied[1] > 0.0) && deux.iter().any(|p| p.pied[1] < 0.0));
        // Hors agglomération, sur une petite rue ou une rue étroite : rien.
        for r in [
            Road { urban: false, ..ville(0, [0, 0]) },
            Road { importance: 6, ..ville(0, [0, 0]) },
            Road { width_dm: 35, ..ville(0, [0, 0]) },
        ] {
            assert!(poser(vec![r], vec![], vec![element("lampadaire", rue(30_000, 6_000))]).is_empty());
        }
    }

    #[test]
    fn le_mobilier_suit_d_une_tile_a_l_autre() {
        let e = || vec![element("lampadaire", rue(30_000, 6_000))];
        let entier = poser(vec![ville(0, [0, 0])], vec![], e());
        let morceau = |de: f32, a: f32| {
            let points = vec![[de, 0.0, 0.0], [a, 0.0, 0.0]];
            poser(vec![Road { offset_dm: ((de + 200.0) * 10.0) as u32, points, ..ville(0, [0, 0]) }], vec![], e())
        };
        let mut x: Vec<f32> = [morceau(-200.0, 7.0), morceau(7.0, 200.0)].concat().iter().map(|p| p.pied[0]).collect();
        let mut attendu: Vec<f32> = entier.iter().map(|p| p.pied[0]).collect();
        x.sort_by(f32::total_cmp);
        attendu.sort_by(f32::total_cmp);
        assert_eq!(x.len(), attendu.len());
        assert!(x.iter().zip(&attendu).all(|(a, b)| (a - b).abs() < 0.01));
    }

    #[test]
    fn signaux_des_bouts() {
        let signal = |id: &str, signal, avance| element(id, Place::Signal { signal, avance });
        let tous = || {
            vec![
                signal("feu", codes::FEUX, 0),
                signal("interdit", codes::SENS_INTERDIT, 0),
                signal("stop", codes::STOP, 500),
            ]
        };
        let p = poser(vec![ville(0, [MARK_STOP, MARK_SIGNALS | MARK_CROSSING])], vec![], tous());
        let vus: Vec<u8> = p.iter().map(|p| p.element).collect();
        assert_eq!(vus, [0, 2]);
        // Qui roule vers l'est voit le feu à sa droite, au sud, tourné vers lui ; avant le passage piéton.
        assert!((p[0].pied[0] - (200.0 - 6.0 - 2.5 - AUTOUR_DU_PASSAGE)).abs() < 0.01 && p[0].pied[1] < -3.0);
        assert!(Vec2::from_angle(p[0].cap).distance(Vec2::NEG_X) < 1e-5);
        // Vers l'ouest, le STOP au nord.
        assert!((p[1].pied[0] - (-200.0 + 6.5)).abs() < 0.01 && p[1].pied[1] > 3.0);
        assert!(Vec2::from_angle(p[1].cap).distance(Vec2::X) < 1e-5);

        // En sens unique vers l'est : on n'y entre pas par l'est, et rien n'arrive à l'ouest.
        let p = poser(vec![ville(1, [MARK_STOP, 0])], vec![], tous());
        assert_eq!(p.len(), 1);
        assert!(p[0].element == 1 && p[0].pied[0] > 190.0 && p[0].pied[1] > 3.0, "{p:?}");
        assert!(Vec2::from_angle(p[0].cap).distance(Vec2::X) < 1e-5, "face au carrefour");
    }

    #[test]
    fn rien_dans_un_batiment_ni_contre_son_mur() {
        let p = |x: f32, y: f32| Pose { element: 0, pied: [x, y, 0.0], cap: 0.0 };
        let mut poses = vec![p(-5.0, 2.0), p(5.0, 2.0), p(20.0, 9.9), p(20.0, 10.2), p(20.0, 11.0), p(60.0, 5.0)];
        hors_des_murs(&mut poses, &[bat(1, rect(0.0, 0.0, 40.0, 10.0))]);
        assert_eq!(poses, [p(-5.0, 2.0), p(20.0, 11.0), p(60.0, 5.0)]);
    }

    #[test]
    fn rien_sur_une_autre_chaussee_ni_sur_une_voie_ferree() {
        // Une contre-allée au nord et une voie ferrée au sud, au ras de la rue.
        let e = || vec![element("lampadaire", rue(30_000, 6_000))];
        let bis = Road { id: 2, urban: false, points: vec![[-200.0, 6.0, 0.0], [200.0, 6.0, 0.0]], ..ville(0, [0, 0]) };
        let voie =
            Railway { id: 3, tracks: 1, points: vec![[-200.0, -4.0, 0.0], [200.0, -4.0, 0.0]], ..Railway::default() };
        let nord = poser(vec![ville(0, [0, 0])], vec![voie.clone()], e());
        assert!(!nord.is_empty() && nord.iter().all(|p| p.pied[1] > 0.0));
        assert!(poser(vec![ville(0, [0, 0]), bis], vec![voie], e()).is_empty());
    }
}
