//! Traces de l'éclair d'une explosion nucléaire (G-05), en logique pure. L'arme éclate trop haut pour creuser un
//! cratère : le point zéro se reconnaît à son sol roussi, aux ombres que l'éclair y a laissées derrière les
//! bâtiments, aux murs noircis du côté de l'explosion et aux arbres calcinés.
//!
//! Analogie : une photographie. Le sol est la pellicule, la boule de feu le flash ; ce qui se trouvait devant
//! laisse son ombre. Tout se calcule de la fluence reçue ([`beta1_common::nucleaire`]) : le serveur n'envoie que
//! l'explosion.
//!
//! La boule de feu est large : les ombres sont nettes au pied des murs et fondent en s'en éloignant ([`BOULE`]).

use beta1_common::geo::{Pos, TileId};
use beta1_common::nucleaire::{CAL_CM2, Explosion};
use beta1_common::tile::codes::{OCC_SALT, OCC_SEA, OCC_WATER};

use crate::batiments::Bati;
use crate::relief::{Maillage, Sol};
use crate::sol::{self, COTE, PAS};

/// Visibilité (m) des traces : elles ne changent pas avec le temps qu'il fait quand on les regarde.
const VISIBILITE: f32 = 20_000.0;
/// Fluence (cal/cm²) où le sol et les murs commencent à roussir, et celle où ils sont charbonnés.
const ROUSSI: [f32; 2] = [12.0, 120.0];
/// Fluence (cal/cm²) qui calcine un arbre sur pied, sans attendre l'incendie.
const CALCINE: f32 = 40.0;
/// Part de sa lumière que perd un mur charbonné.
const SUIE: f32 = 0.7;
/// Longueur d'ombre cherchée au plus (m).
const OMBRE_MAX: f32 = 200.0;
/// Relief négligé dans une ombre (m) : une pente ne se fait pas d'ombre à elle-même.
const MARGE: f32 = 0.3;
/// Points de la boule de feu, en rayons : écart de côté, écart en hauteur. Une case voit de zéro à quatre d'entre
/// eux, d'où la pénombre.
const BOULE: [[f32; 2]; 4] = [[0.0, 0.8], [0.0, -0.8], [0.8, 0.0], [-0.8, 0.0]];

/// Une explosion qui a eu lieu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eclair {
    lois: Explosion,
    pied: Pos,
    /// Rayon de la boule de feu quand elle rayonne le plus (m).
    boule: f32,
}

impl Eclair {
    pub fn new(lois: Explosion, pied: Pos) -> Eclair {
        Eclair { lois, pied, boule: lois.rayon_boule(lois.t_max()) }
    }

    /// Fluence (cal/cm²) reçue face à l'explosion, à `d` m du point zéro.
    fn dose(&self, d: f32) -> f32 {
        self.lois.fluence(self.lois.oblique(d), VISIBILITE) / CAL_CM2
    }

    /// Vecteur du point `p` de la tile vers le point zéro (m).
    fn vers(&self, tile: TileId, p: [f32; 2]) -> [f32; 2] {
        Pos { tile, local: p }.vector_to(self.pied)
    }

    /// L'explosion marque-t-elle la tile, ne serait-ce qu'à un coin ?
    fn marque(&self, tile: TileId) -> bool {
        let v = self.vers(tile, [0.0, 0.0]);
        let ecart = [0, 1].map(|k| (v[k].abs() - 500.0).max(0.0));
        self.dose(ecart[0].hypot(ecart[1])) > ROUSSI[0]
    }

    /// Part de la boule de feu que voit la case `k` du relevé (0 à 1), au centre `p`.
    fn vue(&self, tile: TileId, r: &Releve, k: usize, p: [f32; 2]) -> f32 {
        let v = self.vers(tile, p);
        let d = v[0].hypot(v[1]).max(1.0);
        let (u, z) = ([v[0] / d, v[1] / d], r.sol[k]);
        let voit = |[cote, haut]: [f32; 2]| {
            let but = [v[0] - u[1] * cote * self.boule, v[1] + u[0] * cote * self.boule];
            let l = but[0].hypot(but[1]).max(1.0);
            let monte = (self.lois.hauteur + haut * self.boule).max(1.0) / l;
            let portee = ((r.max - z) / monte).min(OMBRE_MAX);
            let mut au_long = (1u16..).map(|n| f32::from(n) * PAS).take_while(|s| *s <= portee);
            // Hors de la tile, plus rien ne cache l'éclair.
            !au_long.any(|s| {
                let c = case([p[0] + but[0] / l * s, p[1] + but[1] / l * s]);
                c.is_some_and(|c| r.dessus[c] > z + s * monte + MARGE)
            })
        };
        BOULE.into_iter().filter(|b| voit(*b)).count() as f32 / BOULE.len() as f32
    }
}

/// Case de 2 m sous le point `p` de la tile ; `None` : hors d'elle.
fn case(p: [f32; 2]) -> Option<usize> {
    let [i, j] = p.map(|x| ((x + 500.0) / PAS).floor());
    let dedans = |x: f32| x >= 0.0 && x < COTE as f32;
    (dedans(i) && dedans(j)).then(|| j as usize * COTE + i as usize)
}

/// Part de roussi (0 à 1) sous une fluence (cal/cm²) : elle suit son logarithme, comme l'œil.
fn roussi(dose: f32) -> f32 {
    let [debut, plein] = ROUSSI;
    let x = ((dose.max(1e-3) / debut).ln() / (plein / debut).ln()).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Altitudes d'une tile, case par case : le sol, et le toit des bâtiments par-dessus.
struct Releve {
    sol: Vec<f32>,
    dessus: Vec<f32>,
    max: f32,
}

impl Releve {
    fn new(sol: &Sol, bati: Option<&Bati>) -> Releve {
        let au_sol: Vec<f32> = (0..COTE * COTE).map(|k| sol.altitude(sol::centre(k % COTE, k / COTE))).collect();
        let mut dessus = au_sol.clone();
        for b in bati.iter().flat_map(|b| &b.bats) {
            let h = bati.map_or(0.0, |x| x.repli.hauteur(b));
            for k in b.polygons.iter().flat_map(|p| sol::couvertes(p)) {
                dessus[k] = dessus[k].max(au_sol[k] + h);
            }
        }
        let max = dessus.iter().copied().fold(f32::MIN, f32::max);
        Releve { sol: au_sol, dessus, max }
    }

    /// Un bâtiment couvre la case.
    fn couverte(&self, k: usize) -> bool {
        self.dessus[k] > self.sol[k]
    }

    /// Roussi des cases sous les murs : celui de leurs voisines dehors, sinon le pied des murs porterait un liseré.
    fn prolonger(&self, trace: &mut [u8]) {
        for k in (0..COTE * COTE).filter(|k| self.couverte(*k)) {
            let (i, j) = (k % COTE, k / COTE);
            let voisines = [
                (i > 0).then(|| k - 1),
                (i + 1 < COTE).then_some(k + 1),
                (j > 0).then(|| k - COTE),
                (j + 1 < COTE).then_some(k + COTE),
            ];
            let dehors = voisines.into_iter().flatten().filter(|v| !self.couverte(*v));
            let (n, somme) = dehors.fold((0u32, 0u32), |(n, s), v| (n + 1, s + u32::from(trace[v])));
            trace[k] = somme.checked_div(n).unwrap_or(0) as u8;
        }
    }
}

/// Ce que les explosions passées ont laissé sur une tile.
#[derive(Debug, Clone, PartialEq)]
pub struct Traces {
    tile: TileId,
    eclairs: Vec<Eclair>,
}

impl Traces {
    /// Traces sur la tile des `eclairs` qui l'atteignent ; `None` : aucun.
    pub fn new(tile: TileId, eclairs: &[Eclair]) -> Option<Traces> {
        let eclairs: Vec<Eclair> = eclairs.iter().filter(|e| e.marque(tile)).copied().collect();
        (!eclairs.is_empty()).then_some(Traces { tile, eclairs })
    }

    /// Roussi du sol, un octet par case de 2 m (ligne 0 au sud), rien sur l'eau. Quelques dizaines de millisecondes
    /// en ville : à faire en tâche de fond.
    pub fn au_sol(&self, sol: &Sol, bati: Option<&Bati>, occupation: &[u8]) -> Vec<u8> {
        let r = Releve::new(sol, bati);
        let eau = |k: usize| occupation.get(k).is_none_or(|o| o & (OCC_SEA | OCC_SALT | OCC_WATER) != 0);
        let dose = |k: usize| {
            let p = sol::centre(k % COTE, k / COTE);
            let recue = |e: &Eclair| {
                let v = e.vers(self.tile, p);
                let d = e.dose(v[0].hypot(v[1]));
                // Trop faible pour marquer, même ajoutée à d'autres : l'ombre ne se cherche pas.
                if d < 0.1 * ROUSSI[0] { 0.0 } else { d * e.vue(self.tile, &r, k, p) }
            };
            self.eclairs.iter().map(recue).sum::<f32>()
        };
        let octet = |k: usize| if eau(k) || r.couverte(k) { 0 } else { (roussi(dose(k)) * 255.0).round() as u8 };
        let mut trace: Vec<u8> = (0..COTE * COTE).map(octet).collect();
        r.prolonger(&mut trace);
        trace
    }

    /// Noircit ce qui regardait l'explosion, murs et toits d'un maillage de la tile ; le reste garde sa couleur.
    pub fn noircir(&self, m: &mut Maillage) {
        for ((p, n), c) in m.positions.iter().zip(&m.normales).zip(&mut m.couleurs) {
            let recue = |e: &Eclair| {
                let v = e.vers(self.tile, [p[0], p[1]]);
                let d = v[0].hypot(v[1]);
                let face = (n[0] * v[0] + n[1] * v[1] + n[2] * e.lois.hauteur) / e.lois.oblique(d).max(1.0);
                e.dose(d) * face.max(0.0)
            };
            let reste = 1.0 - SUIE * roussi(self.eclairs.iter().map(recue).sum());
            *c = [c[0] * reste, c[1] * reste, c[2] * reste, c[3]];
        }
    }

    /// L'éclair a-t-il calciné un arbre au point `p` de la tile ?
    pub fn calcine(&self, p: [f32; 2]) -> bool {
        let dose = |e: &Eclair| {
            let v = e.vers(self.tile, p);
            e.dose(v[0].hypot(v[1]))
        };
        self.eclairs.iter().map(dose).sum::<f32>() >= CALCINE
    }
}

/// Niveaux réduits d'une trace, à la suite de la pleine taille, et leur nombre : de loin, le sol ne scintille pas.
pub fn niveaux(trace: Vec<u8>) -> (Vec<u8>, u32) {
    let (mut octets, mut cote, mut debut, mut n) = (trace, COTE, 0, 1);
    while cote > 1 {
        let demi = cote / 2;
        let moyenne = |k: usize| {
            let k = debut + 2 * (k / demi) * cote + 2 * (k % demi);
            [k, k + 1, k + cote, k + cote + 1].into_iter().map(|k| u32::from(octets[k])).sum::<u32>() / 4
        };
        let reduit: Vec<u8> = (0..demi * demi).map(|k| moyenne(k) as u8).collect();
        debut = octets.len();
        octets.extend(reduit);
        (cote, n) = (demi, n + 1);
    }
    (octets, n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batiments::tests::{bat, plat_a, rect};

    const TILE: TileId = TileId { ix: 146, iy: 6840 };

    /// Trois cents kilotonnes à 1 500 m, à `ouest` m à l'ouest du centre de la tile.
    fn eclair(ouest: f32) -> Eclair {
        Eclair::new(Explosion::new(300.0, 1500.0), Pos { tile: TILE, local: [0.0, 0.0] }.offset([-ouest, 0.0]))
    }

    fn traces(ouest: f32) -> Traces {
        Traces::new(TILE, &[eclair(ouest)]).unwrap()
    }

    #[test]
    fn le_roussi_decroit_avec_la_distance() {
        assert!(roussi(eclair(0.0).dose(0.0)) > 0.99, "charbonné sous l'explosion");
        let r = [1000.0, 3000.0, 4500.0].map(|d| roussi(eclair(0.0).dose(d)));
        assert!(r[0] > r[1] && r[1] > r[2] && r[2] > 0.0, "{r:?}");
        assert!(Traces::new(TILE, &[eclair(20_000.0)]).is_none(), "trop loin : aucune trace");
        assert!(Traces::new(TILE, &[]).is_none());
        // Un coin suffit : le centre de la tile est trop loin, son bord ouest non.
        let limite = (0..200).map(|k| k as f32 * 100.0).find(|d| eclair(0.0).dose(*d) <= ROUSSI[0]).unwrap();
        assert!(eclair(limite + 300.0).marque(TILE) && !eclair(limite + 700.0).marque(TILE));
    }

    #[test]
    fn un_batiment_laisse_son_ombre_a_l_oppose_du_point_zero() {
        // Vingt mètres de côté, neuf de haut, à trois kilomètres : l'ombre est pleine jusqu'à 14 m du mur, puis fond
        // jusqu'à 24 m, d'un quart de la boule de feu à toute.
        let bati = Bati::new(vec![bat(1, rect(-10.0, -10.0, 20.0, 20.0))]);
        let mut occupation = vec![0u8; COTE * COTE];
        let lac = case([101.0, 101.0]).unwrap();
        occupation[lac] = OCC_WATER;
        let t = traces(3000.0).au_sol(&plat_a(0), Some(&bati), &occupation);
        let en = |x: f32, y: f32| t[case([x, y]).unwrap()];
        assert!(en(-13.0, 1.0) > 100, "face à l'explosion : roussi");
        assert_eq!(en(13.0, 1.0), 0, "au pied du mur, de l'autre côté : intact");
        let penombre = [21.0, 25.0, 29.0, 61.0].map(|x| en(x, 1.0));
        assert_eq!(penombre[0], 0, "l'ombre pleine");
        assert!(penombre.windows(2).all(|p| p[0] < p[1]), "puis la pénombre, de plus en plus claire : {penombre:?}");
        assert!(en(61.0, 1.0) > 100 && en(13.0, 41.0) > 100, "au-delà, et à côté : roussi");
        assert_eq!(t[lac], 0, "rien sur l'eau");
        assert_eq!(en(9.0, 1.0), 0, "sous le mur à l'ombre : comme dehors");
        assert!(en(-9.0, 1.0) > 100, "sous le mur éclairé : comme dehors");
        // Sans bâtiment, un sol plat est roussi partout ; hors des données, rien.
        let nu = traces(3000.0).au_sol(&plat_a(0), None, &vec![0; COTE * COTE]);
        assert!(nu.iter().all(|o| *o > 100));
        assert!(traces(3000.0).au_sol(&plat_a(0), None, &[]).iter().all(|o| *o == 0));
    }

    #[test]
    fn seul_ce_qui_regarde_l_explosion_noircit() {
        let mut m = Maillage {
            positions: vec![[0.0; 3]; 3],
            normales: vec![[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            couleurs: vec![[0.5, 0.5, 0.5, 0.25]; 3],
            ..Default::default()
        };
        traces(3000.0).noircir(&mut m);
        let clair = |k: usize| m.couleurs[k][0];
        assert_eq!(clair(1), 0.5, "le mur opposé garde sa couleur");
        assert!(clair(0) < clair(2) && clair(2) < 0.5, "mur en face, puis toit : {} et {}", clair(0), clair(2));
        assert!(m.couleurs.iter().all(|c| c[3] == 0.25), "la couche du grain ne change pas");
    }

    #[test]
    fn les_arbres_proches_sont_calcines() {
        assert!(traces(1000.0).calcine([0.0, 0.0]) && !traces(4800.0).calcine([0.0, 0.0]));
        // Deux explosions s'ajoutent.
        let deux = Traces::new(TILE, &[eclair(4200.0), eclair(-4200.0)]).unwrap();
        assert!(!traces(4200.0).calcine([0.0, 0.0]) && deux.calcine([0.0, 0.0]));
    }

    #[test]
    fn niveaux_reduits() {
        let (octets, n) = niveaux(vec![200; COTE * COTE]);
        let cotes = [500, 250, 125, 62, 31, 15, 7, 3, 1];
        assert_eq!((n as usize, octets.len()), (cotes.len(), cotes.iter().map(|c| c * c).sum()));
        assert!(octets.iter().all(|o| *o == 200));
    }
}
