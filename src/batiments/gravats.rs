//! Gravats au sol d'un bâtiment effondré (B-02) : les cases de 2 m que le serveur ferme
//! ([`beta1_common::gravats`], même calcul). Autour du tas qui reste sur l'emprise
//! ([`super::ruine`]), des débris jusqu'au bord de ces cases : on voit où l'on ne passe pas. Sur
//! celles que le génie a dégagées, plus rien.

use std::collections::BTreeMap;
use std::sync::Arc;

use beta1_common::emprise::CASE;
use beta1_common::geo::TileId;
use beta1_common::piste::tiles_autour;
use beta1_common::protocol::Plages;
use beta1_common::tile::sections::{Building, GRID};

use super::masse::{Couleur, suie};
use super::ruine::alea_point;
use super::trousse::{P2, P3, dedans};
use crate::relief::{Maillage, Sol};

/// Hauteur des débris (m) au milieu d'une case, au plus, et entre quatre cases de gravats.
const MILIEU: f32 = 0.9;
const COIN: f32 = 0.6;
/// Au bord des cases libres, ils finissent sous le sol (m).
const ENTERRE: f32 = 0.05;

/// Une case : sa tile et son indice (`j * 500 + i`).
pub type CaseTile = (TileId, u32);

/// Ce que le client sait des gravats.
#[derive(Debug, Clone, Default)]
pub struct Eboulis {
    /// Étalement autour de l'emprise, en part de la hauteur (catalogue) ; `None` : un bâtiment
    /// effondré ne laisse rien au sol.
    pub etalement: Option<f32>,
    /// Cases dégagées par le génie, par tile.
    pub degagees: Arc<BTreeMap<TileId, Plages>>,
}

impl Eboulis {
    /// Le génie a dégagé cette case.
    pub fn degagee(&self, (t, k): CaseTile) -> bool {
        self.degagees.get(&t).is_some_and(|p| p.contient(k))
    }

    /// Cases de la tile `id` et de ses voisines, dégagées ici ou dans `autre`, pas dans les deux.
    pub fn differences(&self, autre: &Eboulis, id: TileId) -> Vec<CaseTile> {
        let mut out = Vec::new();
        if Arc::ptr_eq(&self.degagees, &autre.degagees) {
            return out;
        }
        for t in tiles_autour(id) {
            let (a, b) = (self.degagees.get(&t), autre.degagees.get(&t));
            if a != b {
                let cases = a.into_iter().chain(b).flat_map(Plages::cases).map(|k| (t, k));
                out.extend(cases.filter(|c| self.degagee(*c) != autre.degagee(*c)));
            }
        }
        out
    }

    /// Gravats du bâtiment de rang `i` de la tile `tile`.
    pub fn gravats(&self, tile: TileId, bats: &[Building], i: u32) -> Gravats {
        let cases = self.etalement.map(|e| beta1_common::gravats::cases(tile, bats, i as usize, e)).unwrap_or_default();
        let degagee = |c: CaseTile| (locale(tile, c), self.degagee(c));
        Gravats { etat: cases.iter().map(|c| degagee(*c)).collect(), cases }
    }
}

/// Case comptée depuis le coin sud-ouest de la tile du bâtiment : ses gravats débordent sur les
/// voisines.
type Case = [i32; 2];

fn locale(tile: TileId, (t, k): CaseTile) -> Case {
    let (g, k) = (GRID as i32, k as i32);
    [(t.ix - tile.ix) * g + k % g, (t.iy - tile.iy) * g + k / g]
}

/// Coin sud-ouest d'une case (m, repère de la tile).
fn point([i, j]: Case) -> P2 {
    [i as f32 * CASE - 500.0, j as f32 * CASE - 500.0]
}

/// Case où tombe un point.
fn case(p: P3) -> Case {
    [p[0], p[1]].map(|v| ((v + 500.0) / CASE).floor() as i32)
}

/// Gravats d'un bâtiment effondré.
#[derive(Debug, Clone, Default)]
pub struct Gravats {
    /// Ses cases.
    pub cases: Vec<CaseTile>,
    /// Les mêmes, dans le repère de sa tile ; vrai : dégagée.
    etat: BTreeMap<Case, bool>,
}

impl Gravats {
    fn pleine(&self, c: Case) -> bool {
        self.etat.get(&c) == Some(&false)
    }

    fn degagee(&self, c: Case) -> bool {
        self.etat.get(&c) == Some(&true)
    }

    /// Ajoute les débris des cases qui débordent des murs du bâtiment `b` : un petit tas par case,
    /// d'un seul tenant de l'une à l'autre, à ras de terre au bord des cases libres.
    pub fn etaler(&self, m: &mut Maillage, b: &Building, sol: &Sol, teinte: Couleur) {
        let coin = |c: Case| -> P3 {
            let (p, [i, j]) = (point(c), c);
            let entre_gravats = [[i, j], [i - 1, j], [i, j - 1], [i - 1, j - 1]].into_iter().all(|c| self.pleine(c));
            let h = if entre_gravats { COIN * (0.3 + 0.7 * alea_point(b.id, p)) } else { -ENTERRE };
            [p[0], p[1], sol.altitude(p) + h]
        };
        for &[i, j] in self.etat.keys().filter(|c| self.pleine(**c)) {
            let tour = [[i, j], [i + 1, j], [i + 1, j + 1], [i, j + 1]].map(coin);
            if tour.iter().all(|p| dans_les_murs(b, [p[0], p[1]])) {
                continue;
            }
            // Le sommet, écarté du milieu : des tas, pas un quadrillage.
            let p = point([i, j]);
            let [x, y, h] = [1, 2, 3].map(|k| alea_point(b.id ^ k, p));
            let s = [p[0] + CASE * (0.25 + 0.5 * x), p[1] + CASE * (0.25 + 0.5 * y)];
            let sommet = [s[0], s[1], sol.altitude(s) + MILIEU * (0.3 + 0.7 * h)];
            for k in 0..4 {
                let f = [tour[k], tour[(k + 1) % 4], sommet];
                let clair = 0.7 + 0.5 * alea_point(b.id ^ (4 + k as u64), p);
                m.face(&f, &f.map(|p| [p[0], p[1]]), suie(teinte, clair));
            }
        }
    }

    /// Retire de la ruine `m` ce qui est sur une case dégagée, coupé au bord des cases.
    pub fn degager(&self, m: Maillage) -> Maillage {
        if !self.etat.values().any(|d| *d) {
            return m;
        }
        let mut out = Maillage::default();
        for t in m.indices.as_chunks::<3>().0 {
            let s: Vec<Sommet> = t.iter().map(|&k| Sommet::de(&m, k as usize)).collect();
            let cases: Vec<Case> = s.iter().map(|s| case(s.p)).collect();
            let bornes = |a: usize| {
                let (bas, haut) = cases.iter().fold((i32::MAX, i32::MIN), |(b, h), c| (b.min(c[a]), h.max(c[a])));
                bas..=haut
            };
            let (is, js) = (bornes(0), bornes(1));
            if !is.clone().any(|i| js.clone().any(|j| self.degagee([i, j]))) {
                poser(&mut out, &s);
                continue;
            }
            for i in is {
                let ([x0, _], [x1, _]) = (point([i, 0]), point([i + 1, 0]));
                let bande = couper(&couper(&s, 0, x0, 1.0), 0, x1, -1.0);
                for j in js.clone().filter(|j| !self.degagee([i, *j])) {
                    let ([_, y0], [_, y1]) = (point([0, j]), point([0, j + 1]));
                    poser(&mut out, &couper(&couper(&bande, 1, y0, 1.0), 1, y1, -1.0));
                }
            }
        }
        out
    }
}

/// Le point est dans l'emprise, pas dans une cour.
fn dans_les_murs(b: &Building, p: P2) -> bool {
    b.polygons.iter().any(|a| a.first().is_some_and(|r| dedans(p, r)) && !a[1..].iter().any(|r| dedans(p, r)))
}

/// Un sommet d'un maillage de bâtiment.
#[derive(Debug, Clone, Copy)]
struct Sommet {
    p: P3,
    normale: P3,
    couleur: Couleur,
    uv: P2,
    uv_b: P2,
}

impl Sommet {
    fn de(m: &Maillage, k: usize) -> Sommet {
        Sommet { p: m.positions[k], normale: m.normales[k], couleur: m.couleurs[k], uv: m.uv[k], uv_b: m.uv_b[k] }
    }

    /// Point à la part `s` du chemin vers `o`, sur la même face : seuls la place et le repère du
    /// grain y changent.
    fn vers(&self, o: &Sommet, s: f32) -> Sommet {
        let entre = |a: f32, b: f32| a + s * (b - a);
        Sommet {
            p: [0, 1, 2].map(|k| entre(self.p[k], o.p[k])),
            uv: [0, 1].map(|k| entre(self.uv[k], o.uv[k])),
            ..*self
        }
    }
}

/// Part d'un polygone convexe d'un côté d'une limite est-ouest (`axe` 0) ou nord-sud (1) : au-delà
/// de `v` (`sens` 1) ou en deçà (-1).
fn couper(l: &[Sommet], axe: usize, v: f32, sens: f32) -> Vec<Sommet> {
    let ecart = |s: &Sommet| sens * (s.p[axe] - v);
    let mut out = Vec::with_capacity(l.len() + 1);
    for (k, a) in l.iter().enumerate() {
        let b = &l[(k + 1) % l.len()];
        let (da, db) = (ecart(a), ecart(b));
        if da >= 0.0 {
            out.push(*a);
        }
        if da * db < 0.0 {
            out.push(a.vers(b, da / (da - db)));
        }
    }
    out
}

/// Ajoute un polygone convexe, dans le sens où il est donné.
fn poser(m: &mut Maillage, l: &[Sommet]) {
    if l.len() < 3 {
        return;
    }
    let i0 = m.positions.len() as u32;
    for s in l {
        m.positions.push(s.p);
        m.normales.push(s.normale);
        m.couleurs.push(s.couleur);
        m.uv.push(s.uv);
        m.uv_b.push(s.uv_b);
    }
    m.indices.extend((1..l.len() as u32 - 1).flat_map(|k| [i0, i0 + k, i0 + k + 1]));
}

#[cfg(test)]
mod tests {
    use super::super::tests::{bat, plat_a, rect};
    use super::*;

    const T: TileId = TileId { ix: 146, iy: 6837 };

    /// Étalement d'essai, et ces cases (m, coin sud-ouest) dégagées.
    fn eboulis(degagees: &[[i32; 2]]) -> Eboulis {
        let mut k: Vec<u32> = degagees.iter().map(|[x, y]| ((y + 500) / 2 * 500 + (x + 500) / 2) as u32).collect();
        k.sort_unstable();
        let plages = (!k.is_empty()).then(|| (T, Plages::depuis(k)));
        Eboulis { etalement: Some(0.3), degagees: Arc::new(plages.into_iter().collect()) }
    }

    /// Aire (m²) d'un maillage vu d'en haut, sur la case de coin sud-ouest (`x`, `y`).
    fn couverte(m: &Maillage, [x, y]: [f32; 2]) -> f32 {
        let sur = |t: &[u32; 3]| {
            let s: Vec<Sommet> = t.iter().map(|&k| Sommet::de(m, k as usize)).collect();
            let l = couper(&couper(&couper(&couper(&s, 0, x, 1.0), 0, x + 2.0, -1.0), 1, y, 1.0), 1, y + 2.0, -1.0);
            let croix = |k: usize| {
                let (a, b) = (l[k].p, l[(k + 1) % l.len()].p);
                a[0] * b[1] - a[1] * b[0]
            };
            ((0..l.len()).map(croix).sum::<f32>() / 2.0).abs()
        };
        m.indices.as_chunks::<3>().0.iter().map(sur).sum()
    }

    #[test]
    fn des_debris_sur_chaque_case_fermee_autour_des_murs() {
        // 9 m de haut : 2,7 m de débris, une case tout autour.
        let b = bat(1, rect(0.0, 0.0, 10.0, 8.0));
        let g = eboulis(&[]).gravats(T, std::slice::from_ref(&b), 0);
        assert_eq!(g.cases.len(), 7 * 6);
        let mut m = Maillage::default();
        g.etaler(&mut m, &b, &plat_a(1000), [0.5; 4]);
        for p in [[-2.0, 0.0], [10.0, 6.0], [4.0, 8.0], [-2.0, -2.0]] {
            assert!((couverte(&m, p) - 4.0).abs() < 1e-3, "case {p:?}");
        }
        assert!(couverte(&m, [12.0, 0.0]) < 1e-3 && couverte(&m, [4.0, 4.0]) < 1e-3, "ni au-delà, ni sous le tas");
        // Bas, et à ras de terre au bord.
        assert!(m.positions.iter().all(|p| (10.0 - ENTERRE - 1e-3..10.0 + MILIEU + 1e-3).contains(&p[2])));
        assert!(m.positions.iter().filter(|p| p[0] < -1.999).all(|p| p[2] < 10.0));
        // Sans règle au catalogue, rien.
        assert!(Eboulis::default().gravats(T, &[b], 0).cases.is_empty());
    }

    #[test]
    fn une_case_degagee_est_nue() {
        let b = bat(1, rect(0.0, 0.0, 10.0, 8.0));
        let libres = [[4, 4], [4, 6], [4, 8]];
        let g = eboulis(&libres).gravats(T, std::slice::from_ref(&b), 0);
        // Un toit plat et un mur, pour ruine.
        let mut ruine = Maillage::default();
        let toit = [[0.0, 0.0, 12.0], [10.0, 0.0, 12.0], [10.0, 8.0, 12.0], [0.0, 8.0, 12.0]];
        ruine.face(&toit, &toit.map(|p| [p[0], p[1]]), [0.5; 4]);
        let mut m = g.degager(ruine.clone());
        g.etaler(&mut m, &b, &plat_a(1000), [0.5; 4]);
        for p in libres.map(|p| p.map(|v| v as f32)) {
            assert!(couverte(&m, p) < 1e-3, "case {p:?}");
        }
        assert!((couverte(&m, [2.0, 4.0]) - 4.0).abs() < 1e-3 && (couverte(&m, [6.0, 8.0]) - 4.0).abs() < 1e-3);
        // Le repère du grain suit : la place d'un point coupé.
        assert!(m.positions.iter().zip(&m.uv).all(|(p, t)| (p[0] - t[0]).abs() + (p[1] - t[1]).abs() < 1e-3));
        assert!(m.positions.len() == m.uv_b.len() && m.positions.len() == m.couleurs.len());
        // Rien de dégagé : la ruine telle quelle.
        let intacte = eboulis(&[]).gravats(T, &[b], 0).degager(ruine.clone());
        assert_eq!(intacte.positions, ruine.positions);
    }

    #[test]
    fn cases_qui_changent_autour_d_une_tile() {
        let (rien, une, deux) = (eboulis(&[]), eboulis(&[[4, 4]]), eboulis(&[[4, 4], [6, 4]]));
        assert!(une.differences(&une.clone(), T).is_empty());
        assert_eq!(rien.differences(&une, T).len(), 1);
        assert_eq!(deux.differences(&une, T), rien.differences(&eboulis(&[[6, 4]]), T));
        // Les gravats débordent d'une tile sur l'autre ; plus loin, non.
        let a = |n| TileId { ix: T.ix + n, iy: T.iy };
        assert_eq!((rien.differences(&une, a(1)).len(), rien.differences(&une, a(2)).len()), (1, 0));
    }
}
