//! Chargeurs des soldats à pied, comptés sur les tirs reçus : quand un soldat recharge, pour le montrer (E-01). Le serveur
//! ne le dit pas, mais chez lui une arme tire tout son chargeur avant d'en changer, jamais moins.
//!
//! Un compte commencé au milieu d'un chargeur est faux (partie rejointe, soldat hors de vue un moment). Un coup qui part
//! pendant le rechargement supposé le trahit : on ne montre alors plus rien jusqu'à une pause assez longue pour en être un.
//!
//! Seules comptent les armes individuelles à balles, d'au moins [`PETIT`] coups. Un tireur couché ([`couche`]) recharge sans
//! se relever : rien à montrer.

use std::collections::HashMap;

use beta1_common::catalogue::{Catalogue, TypeArme};
use beta1_common::geo::TileId;
use beta1_common::protocol::{TICKS_PER_SECOND, TirVue, UniteVue};

/// Un fusil de chasse se recharge cartouche par cartouche : le geste ne lui va pas.
const PETIT: u16 = 5;
/// Une arme d'au moins autant de coups est une mitrailleuse, sur son bipied.
const BIPIED: u16 = 100;
/// Au-delà de cette vitesse (m/s), un projectile n'est pas lancé à la main.
const A_LA_MAIN: f32 = 60.0;
/// Un coup part d'un soldat à moins de cela (m).
const TIREUR: f32 = 1.0;
/// Part du rechargement du catalogue sous laquelle aucune arme n'est rechargée (le serveur en tire 0,85 à 1,25 fois).
const AU_MOINS: f32 = 0.8;
/// Le dernier coup se voit partir avant le geste (s).
const DERNIER_COUP: f32 = 0.3;
/// Durée du geste, entre ces bornes (s) : il ne traîne pas parce que l'arme est longue à recharger.
const DUREE: [f32; 2] = [1.8, 4.0];
/// Ticks sans un coup au bout desquels le compte est oublié.
const OUBLI: u64 = 600 * TICKS_PER_SECOND as u64;

/// Le chargeur d'une arme.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Chargeur {
    /// Coups tirés ; `None` : on ne sait pas.
    tires: Option<u16>,
    /// Tick du dernier.
    dernier: u64,
}

impl Chargeur {
    /// Un coup de `arme` part au tick `tick`.
    fn coup(&mut self, arme: &TypeArme, tick: u64) {
        let pause = tick.saturating_sub(self.dernier) as f32 / TICKS_PER_SECOND as f32;
        self.tires = match self.tires {
            Some(n) if n < arme.chargeur => Some(n + 1),
            _ => (pause >= arme.rechargement * AU_MOINS).then_some(1),
        };
        self.dernier = tick;
    }

    /// Où en est le rechargement de `arme` à l'instant `t` (s, à l'heure du serveur), en 1/256.
    fn recharge(&self, arme: &TypeArme, t: f64) -> Option<u8> {
        if self.tires != Some(arme.chargeur) {
            return None;
        }
        let depuis = (t - crate::extrapolation::secondes(self.dernier)) as f32 - DERNIER_COUP;
        let duree = (arme.rechargement * AU_MOINS - DERNIER_COUP).clamp(DUREE[0], DUREE[1]);
        (0.0..duree).contains(&depuis).then(|| (depuis / duree * 256.0) as u8)
    }
}

/// Les chargeurs, par soldat et arme.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chargeurs(HashMap<(u32, u16), Chargeur>);

impl Chargeurs {
    /// Compte les coups `tirs` du tick `tick`.
    pub fn compter(&mut self, c: &Catalogue, unites: &[UniteVue], tirs: &[TirVue], tick: u64) {
        let mut coups = tirs.iter().filter(|t| t.hauteur == 0).filter_map(|t| Some((t, a_montrer(c, t)?))).peekable();
        if coups.peek().is_none() {
            return;
        }
        let mut a_pied: HashMap<TileId, Vec<&UniteVue>> = HashMap::new();
        for u in unites.iter().filter(|u| u.vehicule.is_none()) {
            a_pied.entry(u.pos.tile).or_default().push(u);
        }
        for (t, arme) in coups {
            let Some(n) = a_pied.get(&t.de.tile).and_then(|l| tireur(c, l, t)) else { continue };
            let neuf = Chargeur { tires: Some(0), dernier: tick };
            self.0.entry((n, t.arme)).or_insert(neuf).coup(arme, tick);
        }
        self.0.retain(|_, x| tick.saturating_sub(x.dernier) < OUBLI);
    }

    /// Les soldats qui rechargent à l'instant `t` (s, à l'heure du serveur), et où ils en sont, en 1/256.
    pub fn rechargent(&self, c: &Catalogue, t: f64) -> HashMap<u32, u8> {
        let part = |(&(n, a), x): (&(u32, u16), &Chargeur)| Some((n, x.recharge(c.armes().get(usize::from(a))?, t)?));
        self.0.iter().filter_map(part).collect()
    }
}

/// L'arme d'où part `t`, si c'est une arme individuelle qui tire une balle : ni canon, ni roquette, ni flammes, ni eau.
fn balle<'a>(c: &'a Catalogue, t: &TirVue) -> Option<&'a TypeArme> {
    let arme = c.armes().get(usize::from(t.arme)).filter(|a| !a.tourelle && a.indirect.is_none())?;
    let m = arme.munitions.get(usize::from(t.munition))?;
    (m.rayon_effet == 0.0 && !m.incendiaire && m.extinction.is_none()).then_some(arme)
}

/// Une arme qui se tire à plat ventre : sur bipied, ou servie à deux.
fn appuyee(a: &TypeArme) -> bool {
    a.servie.is_some() || a.chargeur >= BIPIED
}

/// L'arme d'où part `t`, si l'on montre son rechargement.
fn a_montrer<'a>(c: &'a Catalogue, t: &TirVue) -> Option<&'a TypeArme> {
    balle(c, t).filter(|a| a.chargeur >= PETIT && a.rechargement > 0.0 && !appuyee(a))
}

/// Le coup `t` part-il d'une arme qui se tire à plat ventre ?
pub fn couche(c: &Catalogue, t: &TirVue) -> bool {
    balle(c, t).is_some_and(appuyee)
}

/// Le coup `t` part-il d'une arme à bande, qu'un second peut lui passer ?
pub fn a_bande(c: &Catalogue, t: &TirVue) -> bool {
    balle(c, t).is_some_and(|a| a.chargeur >= BIPIED)
}

/// Le second du soldat d'où part `t`, d'une arme servie à deux : à côté de lui, celui que le serveur a dû choisir (D-02),
/// d'abord qui porte ses bandes, puis le plus proche ; `None` : il tire seul.
pub fn second(c: &Catalogue, unites: &[UniteVue], t: &TirVue) -> Option<u32> {
    let portee = balle(c, t)?.servie?.portee;
    let loin = |u: &UniteVue| u.pos.distance(t.de);
    let autour: Vec<&UniteVue> = unites.iter().filter(|u| u.vehicule.is_none() && loin(u) <= portee).collect();
    let tireur = tireur(c, &autour, t)?;
    if !autour.iter().any(|u| u.numero == tireur && u.secondee) {
        return None;
    }
    let sans_bandes = |u: &UniteVue| {
        let armes = c.unites().get(usize::from(u.genre)).map_or(&[][..], |g| g.armes.as_slice());
        !armes.iter().any(|d| d.arme.0 == t.arme && d.a_passer)
    };
    let autres = autour.into_iter().filter(|u| u.numero != tireur);
    let choisi = autres.min_by(|a, b| sans_bandes(a).cmp(&sans_bandes(b)).then(loin(a).total_cmp(&loin(b))));
    choisi.map(|u| u.numero)
}

/// Le coup `t` part-il d'un lance-roquettes à un coup, qu'un homme seul tire sur l'épaule ?
pub fn epaule(c: &Catalogue, t: &TirVue) -> bool {
    let roquette = |a: &TypeArme| {
        a.munitions.get(usize::from(t.munition)).is_some_and(|m| m.rayon_effet > 0.0 && m.vitesse > A_LA_MAIN)
    };
    let seul = |a: &&TypeArme| !a.tourelle && a.indirect.is_none() && a.servie.is_none() && a.chargeur == 1;
    c.armes().get(usize::from(t.arme)).filter(seul).is_some_and(roquette)
}

/// Le soldat de `a_pied` d'où part `t` : le plus proche qui a cette arme.
fn tireur(c: &Catalogue, a_pied: &[&UniteVue], t: &TirVue) -> Option<u32> {
    let a_l_arme = |u: &UniteVue| {
        let armes = c.unites().get(usize::from(u.genre)).map_or(&[][..], |g| g.armes.as_slice());
        armes.iter().any(|d| d.arme.0 == t.arme && !d.a_passer)
    };
    let pres = a_pied.iter().copied().map(|u| (u.pos.distance(t.de), u)).filter(|(d, u)| *d < TIREUR && a_l_arme(u));
    pres.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, u)| u.numero)
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::catalogue::{Dotation, IdArme, MunitionArme};
    use beta1_common::geo::Pos;

    use super::*;
    use crate::commandement::tests::{BREST, contenu, u};
    use crate::pompiers::tests::lance_incendie;

    /// Rangs des armes de [`armes`].
    pub(crate) const FUSIL: u16 = 0;
    pub(crate) const LANCE: u16 = 1;
    pub(crate) const MITRAILLEUSE: u16 = 2;
    pub(crate) const ROQUETTES: u16 = 3;
    const FUSILIER: u16 = 1;

    /// Le catalogue d'essai et quatre armes : un fusil de dix coups (3 s à recharger), une lance à incendie et une
    /// mitrailleuse, que porte le fusilier, et un lance-roquettes.
    pub(crate) fn armes() -> Catalogue {
        let lance = lance_incendie();
        let balle = MunitionArme { extinction: None, vitesse: 900.0, efficacite: 1.0, ..lance.munitions[0] };
        let arme = |id: &str, chargeur| TypeArme {
            id: id.into(),
            munitions: vec![balle],
            rafale: [1, 1],
            touche_pres: 0.5,
            chargeur,
            rechargement: 3.0,
            ..lance.clone()
        };
        let mut x = contenu();
        let roquette = MunitionArme { rayon_effet: 4.0, vitesse: 220.0, ..balle };
        let roquettes = TypeArme { munitions: vec![roquette], ..arme("roquettes", 1) };
        x.armes = vec![arme("fusil", 10), lance.clone(), arme("mitrailleuse", 200), roquettes];
        let dotation = |k| Dotation { arme: IdArme(k), coups: [500, 0, 0, 0], a_passer: false };
        x.unites[usize::from(FUSILIER)].armes = [FUSIL, LANCE, MITRAILLEUSE].map(dotation).to_vec();
        Catalogue::new(x).unwrap()
    }

    /// Un coup de l'arme `arme`, de `de` à `loin` m à l'est, au sol.
    pub(crate) fn coup(de: Pos, loin: f32, arme: u16) -> TirVue {
        TirVue::new(de, 0.0, de.offset([loin, 0.0]), false, arme, 0).unwrap()
    }

    /// Un coup de `arme` par seconde, du tick 100, `n` fois : les chargeurs, et le tick du dernier.
    fn tirer(c: &Catalogue, chargeurs: &mut Chargeurs, arme: u16, n: u64) -> u64 {
        let s = u64::from(TICKS_PER_SECOND);
        for k in 0..n {
            chargeurs.compter(c, &[u(7, FUSILIER, [0.0; 2])], &[coup(BREST, 50.0, arme)], 100 + k * s);
        }
        100 + (n - 1) * s
    }

    fn a(tick: u64, plus: f64) -> f64 {
        crate::extrapolation::secondes(tick) + plus
    }

    #[test]
    fn il_recharge_au_bout_du_chargeur() {
        let (c, mut x) = (armes(), Chargeurs::default());
        let t = tirer(&c, &mut x, FUSIL, 9);
        assert!(x.rechargent(&c, a(t, 1.0)).is_empty(), "il lui reste un coup");
        let mut x = Chargeurs::default();
        let t = tirer(&c, &mut x, FUSIL, 10);
        assert!(x.rechargent(&c, a(t, 0.1)).is_empty(), "le dernier coup part");
        let part = |plus| x.rechargent(&c, a(t, plus)).get(&7).copied();
        assert!(part(0.4).is_some_and(|p| p < 30));
        assert!(part(2.2).is_some_and(|p| p > 200));
        assert_eq!(part(3.0), None, "rechargé");
    }

    #[test]
    fn un_compte_faux_se_reprend_a_la_premiere_longue_pause() {
        let (c, mut x) = (armes(), Chargeurs::default());
        let t = tirer(&c, &mut x, FUSIL, 11);
        assert!(x.rechargent(&c, a(t, 0.5)).is_empty(), "il a tiré pendant son rechargement : le compte est faux");
        let soldat = [u(7, FUSILIER, [0.0; 2])];
        for k in 0..10 {
            x.compter(&c, &soldat, &[coup(BREST, 50.0, FUSIL)], t + 60 + 20 * k);
        }
        assert!(x.rechargent(&c, a(t + 240, 0.5)).contains_key(&7), "compté de nouveau depuis la pause");
    }

    #[test]
    fn ni_la_lance_ni_la_mitrailleuse_ni_un_autre_soldat() {
        let (c, mut x) = (armes(), Chargeurs::default());
        tirer(&c, &mut x, LANCE, 20);
        tirer(&c, &mut x, MITRAILLEUSE, 200);
        // Trop loin de tout soldat : un autre a tiré, hors de vue.
        x.compter(&c, &[u(7, FUSILIER, [4.0, 0.0])], &[coup(BREST, 50.0, FUSIL)], 100);
        assert!(x.0.is_empty());
        assert!(couche(&c, &coup(BREST, 50.0, MITRAILLEUSE)));
        assert!(!couche(&c, &coup(BREST, 50.0, FUSIL)) && !couche(&c, &coup(BREST, 50.0, LANCE)));
        assert!(a_bande(&c, &coup(BREST, 50.0, MITRAILLEUSE)) && !a_bande(&c, &coup(BREST, 50.0, FUSIL)));
    }

    #[test]
    fn un_compte_sans_suite_s_oublie() {
        let (c, mut x) = (armes(), Chargeurs::default());
        let t = tirer(&c, &mut x, FUSIL, 1);
        x.compter(&c, &[u(8, FUSILIER, [0.0; 2])], &[coup(BREST, 50.0, FUSIL)], t + OUBLI);
        assert_eq!(x.0.keys().collect::<Vec<_>>(), [&(8, FUSIL)]);
    }
}
