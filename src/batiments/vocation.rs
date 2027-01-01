//! Bâtiments à occuper (LOCATIONS, B-02) : lequel, parmi ceux d'une tile, est la gare, le port ou l'hôpital que la carte
//! désigne. Il prend le modèle de sa vocation ([`super::lieux`]) au lieu de celui d'un immeuble ordinaire.
//!
//! Comme un sélecteur de Service : le lieu dit son type et sa place, on cherche derrière lui le bâtiment qui le sert.
//! Beaucoup n'en ont pas (un barrage, un camp vide) : [`Sieges::choisir`] n'en rend alors aucun.

use std::collections::BTreeMap;

use beta1_common::batiment::emprise;
use beta1_common::lieux::CATEGORIES;
use beta1_common::tile::codes::PLACE_KINDS;
use beta1_common::tile::sections::{Building, Geometry, Place};

use super::famille::Famille;
use super::trousse::{P2, dedans, dist};
use super::{ANNEXE, Portee, RELIGIEUX, RESIDENTIEL};

/// Ce pour quoi un bâtiment se tient.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Vocation {
    /// Mairie : reprise, et non gardée.
    Mairie,
    /// Gare.
    Gare,
    /// Port, gare maritime.
    Port,
    /// Hôpital.
    Hopital,
    /// Base, camp ou dépôt militaire.
    Militaire,
    /// Aérodrome, base aérienne.
    Aerien,
    /// Centrale nucléaire.
    Centrale,
    /// Barrage hydroélectrique.
    Barrage,
    /// Raffinerie, dépôt de carburant.
    Petrole,
    /// Usine d'armement.
    Armement,
    /// Usine d'eau potable.
    Eau,
    /// Centre de transmissions de la Marine.
    Transmissions,
}

/// Le bâtiment d'un lieu a son centre au plus à cette distance de sa place (m), s'il est dans son emprise…
const DANS: f32 = 300.0;
/// … et dans l'emprise d'un aérodrome, où l'aérogare est loin du milieu des pistes.
const DANS_L_AERODROME: f32 = 1_500.0;
/// Hors de toute emprise, le bord du bâtiment est au plus à cette distance de la place (m).
const A_COTE: f32 = 150.0;
/// Un lieu et l'emprise de la tile qui le porte ont le même milieu, à cet écart près (m) : l'arrondi.
const MEME_PLACE: f32 = 2.0;
/// Emprise d'un abri, trop petit pour servir (m²).
const ABRI: f32 = 20.0;

impl Vocation {
    /// Toutes, dans l'ordre de l'encyclopédie.
    pub const TOUTES: [Vocation; 12] = [
        Vocation::Mairie,
        Vocation::Gare,
        Vocation::Port,
        Vocation::Hopital,
        Vocation::Militaire,
        Vocation::Aerien,
        Vocation::Centrale,
        Vocation::Barrage,
        Vocation::Petrole,
        Vocation::Armement,
        Vocation::Eau,
        Vocation::Transmissions,
    ];

    /// Sa catégorie de lieux ([`CATEGORIES`]).
    pub fn categorie(self) -> &'static str {
        match self {
            Vocation::Mairie => "mairies",
            Vocation::Gare => "gares",
            Vocation::Port => "ports",
            Vocation::Hopital => "hopitaux",
            Vocation::Militaire => "militaire",
            Vocation::Aerien => "aerien",
            Vocation::Centrale => "cnpe",
            Vocation::Barrage => "barrages",
            Vocation::Petrole => "raffineries",
            Vocation::Armement => "armement",
            Vocation::Eau => "eau",
            Vocation::Transmissions => "ctm",
        }
    }

    /// Nom de son bâtiment, et le bâtiment type de l'encyclopédie ([`crate::exemples`]) qui le montre.
    pub fn fiche(self) -> (&'static str, &'static str) {
        match self {
            Vocation::Mairie => ("Mairie", "mairie"),
            Vocation::Gare => ("Gare", "gare"),
            Vocation::Port => ("Capitainerie", "port"),
            Vocation::Hopital => ("Hôpital", "hopital"),
            Vocation::Militaire => ("Base militaire", "base-militaire"),
            Vocation::Aerien => ("Aérodrome", "aerodrome"),
            Vocation::Centrale => ("Centrale nucléaire", "centrale"),
            Vocation::Barrage => ("Usine de barrage", "barrage"),
            Vocation::Petrole => ("Raffinerie", "raffinerie"),
            Vocation::Armement => ("Usine d'armement", "usine-d-armement"),
            Vocation::Eau => ("Usine d'eau potable", "usine-d-eau"),
            Vocation::Transmissions => ("Centre de transmissions", "centre-de-transmissions"),
        }
    }

    /// Celle dont le bâtiment type porte cet identifiant.
    pub fn du_type(id: &str) -> Option<Vocation> {
        Vocation::TOUTES.into_iter().find(|v| v.fiche().1 == id)
    }

    /// Celle des lieux de la catégorie `code` ; `None` : une base avancée, une poche, la catégorie d'un mod.
    pub fn de_categorie(code: u8) -> Option<Vocation> {
        let c = CATEGORIES.get(usize::from(code))?;
        Vocation::TOUTES.into_iter().find(|v| v.categorie() == *c)
    }

    /// Types de lieux des tiles qui en donnent l'emprise ([`PLACE_KINDS`]).
    fn emprises(self) -> &'static [&'static str] {
        match self {
            Vocation::Mairie => &["Mairie"],
            Vocation::Gare => &["Gare"],
            Vocation::Port => &["Port", "Gare maritime"],
            Vocation::Hopital => &["Hôpital"],
            Vocation::Militaire => &["Enceinte militaire"],
            // Une base aérienne militaire est une enceinte.
            Vocation::Aerien => &["Aérodrome", "Enceinte militaire"],
            Vocation::Centrale => &["Centrale électrique (CNPE)"],
            Vocation::Barrage => &["Barrage"],
            Vocation::Petrole => &["Dépôt d'hydrocarbures"],
            Vocation::Eau => &["Usine de production d'eau potable"],
            Vocation::Armement | Vocation::Transmissions => &[],
        }
    }

    /// Emprise (m²) au-delà de laquelle un bâtiment n'est pas plus à sa place qu'un autre : une capitainerie n'est pas
    /// le plus grand hangar du port. À ce compte égal, le plus proche.
    fn assez_grand(self) -> f32 {
        match self {
            Vocation::Barrage | Vocation::Transmissions => 400.0,
            Vocation::Port => 800.0,
            Vocation::Aerien | Vocation::Petrole | Vocation::Eau => 1_000.0,
            Vocation::Militaire => 1_500.0,
            Vocation::Mairie | Vocation::Gare | Vocation::Hopital | Vocation::Centrale | Vocation::Armement => 4_000.0,
        }
    }
}

/// Un lieu à occuper dans une tile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LieuDit {
    /// Ce qu'il est.
    pub vocation: Vocation,
    /// Où il est (m, repère de la tile).
    pub pos: P2,
}

/// Bâtiments d'une tile qui servent un lieu à occuper, par rang.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sieges(BTreeMap<u32, LieuDit>);

impl Sieges {
    /// Un seul bâtiment, qui sert : celui de l'encyclopédie.
    pub fn seul(vocation: Vocation) -> Sieges {
        Sieges([(0, LieuDit { vocation, pos: [0.0; 2] })].into())
    }

    /// Ceux d'une tile : ses mairies, que ses emprises disent, puis ses autres lieux, qu'on ne connaît qu'une fois ceux
    /// de la carte reçus.
    pub fn choisir(c: &Choix<'_>, lieux: &[LieuDit]) -> Sieges {
        let mut s = Sieges::default();
        for l in c.places.iter().filter(|l| Vocation::Mairie.est(l)) {
            if let Some((i, pos)) = c.mairie(&l.geometry).zip(milieu(&l.geometry)) {
                s.0.insert(i, LieuDit { vocation: Vocation::Mairie, pos });
            }
        }
        for l in lieux.iter().filter(|l| l.vocation != Vocation::Mairie) {
            if let Some(i) = c.batiment(l, &s) {
                s.0.insert(i, *l);
            }
        }
        s
    }

    /// Ce pour quoi le bâtiment `i` se tient.
    pub fn vocation(&self, i: u32) -> Option<Vocation> {
        self.0.get(&i).map(|l| l.vocation)
    }

    /// Le lieu que sert le bâtiment `i` : sa place.
    pub fn lieu(&self, i: u32) -> Option<P2> {
        self.0.get(&i).map(|l| l.pos)
    }

    /// Le bâtiment du lieu placé en `pos`.
    pub fn de(&self, pos: P2) -> Option<u32> {
        let la = self.0.iter().map(|(i, l)| (*i, dist(l.pos, pos))).filter(|(_, d)| *d <= MEME_PLACE);
        la.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    /// Rangs des bâtiments.
    pub fn rangs(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.keys().copied()
    }
}

/// De quoi choisir les bâtiments des lieux d'une tile.
pub struct Choix<'a> {
    /// Ses bâtiments.
    pub bats: &'a [Building],
    /// Leur place.
    pub portees: &'a [Portee],
    /// Ceux qu'un monument habille, croissants : leur modèle est déjà le leur.
    pub habilles: &'a [u32],
    /// Les emprises de ses lieux.
    pub places: &'a [Place],
}

impl Choix<'_> {
    /// Un bâtiment en dur, ni annexe ni édifice remarquable, qui garde son modèle.
    fn sert(&self, k: usize) -> bool {
        let b = &self.bats[k];
        !b.light && b.usage1 != ANNEXE && Famille::de_nature(b.nature).is_none()
    }

    /// Bâtiment d'une mairie : le plus grand de sa zone, ou celui sous son point.
    fn mairie(&self, zone: &Geometry) -> Option<u32> {
        let dedans = |k: usize| match zone {
            Geometry::Point(q) => contient(&self.bats[k], *q),
            _ => couvre(zone, self.portees[k].centre),
        };
        let taille = |k: &usize| emprise(&self.bats[*k]);
        let siens = (0..self.bats.len()).filter(|k| self.sert(*k) && dedans(*k));
        siens.max_by(|a, b| taille(a).total_cmp(&taille(b))).map(|k| k as u32)
    }

    /// Bâtiment du lieu `l`, hors de ceux qui en servent déjà un autre : le plus grand de son emprise, celui qui est sur
    /// sa place, sinon le plus proche qui ne soit ni une maison ni une église.
    fn batiment(&self, l: &LieuDit, pris: &Sieges) -> Option<u32> {
        let libre = |k: &usize| {
            let i = *k as u32;
            self.sert(*k)
                && emprise(&self.bats[*k]) >= ABRI
                && pris.vocation(i).is_none()
                && self.habilles.binary_search(&i).is_err()
        };
        let libres: Vec<usize> = (0..self.bats.len()).filter(libre).collect();
        let loin = |k: usize| dist(self.portees[k].centre, l.pos);
        let bord = |k: usize| loin(k) - self.portees[k].rayon;
        let taille = |k: usize| emprise(&self.bats[k]).min(l.vocation.assez_grand());
        let portee = if l.vocation == Vocation::Aerien { DANS_L_AERODROME } else { DANS };
        let zone = self.places.iter().find(|p| l.vocation.est(p) && place_de(&p.geometry, l.pos)).map(|p| &p.geometry);
        let dans = |k: &usize| loin(*k) <= portee && zone.is_some_and(|z| couvre(z, self.portees[*k].centre));
        let tous = || libres.iter().copied();
        let plus_grand = |a: &usize, b: &usize| taille(*a).total_cmp(&taille(*b)).then(loin(*b).total_cmp(&loin(*a)));
        let a_cote = |k: &usize| !matches!(self.bats[*k].usage1, RESIDENTIEL | RELIGIEUX) && bord(*k) <= A_COTE;
        let choisi = tous().filter(dans).max_by(plus_grand);
        let choisi = choisi.or_else(|| tous().find(|k| contient(&self.bats[*k], l.pos)));
        let choisi = choisi.or_else(|| tous().filter(a_cote).min_by(|a, b| bord(*a).total_cmp(&bord(*b))));
        choisi.map(|k| k as u32)
    }
}

impl Vocation {
    /// L'emprise `p` d'une tile peut être celle d'un de ses lieux.
    fn est(self, p: &Place) -> bool {
        PLACE_KINDS.get(usize::from(p.kind)).is_some_and(|k| self.emprises().contains(k))
    }
}

/// Le point est dans l'emprise du bâtiment.
fn contient(b: &Building, q: P2) -> bool {
    b.polygons.iter().filter_map(|p| p.first()).any(|r| dedans(q, r))
}

/// Le point est dans l'emprise d'un lieu.
fn couvre(zone: &Geometry, q: P2) -> bool {
    match zone {
        Geometry::Polygons(p) => p.iter().filter_map(|p| p.first()).any(|r| dedans(q, r)),
        _ => false,
    }
}

/// Milieu d'une emprise, où la chaîne place son lieu sur la carte : la moyenne de ses sommets.
fn milieu(zone: &Geometry) -> Option<P2> {
    let points: Vec<P2> = match zone {
        Geometry::Point(p) => vec![*p],
        Geometry::Lines(l) => l.iter().flatten().map(|p| [p[0], p[1]]).collect(),
        Geometry::Polygons(p) => p.iter().filter_map(|p| p.first()).flatten().copied().collect(),
        Geometry::Empty => return None,
    };
    let n = points.len().max(1) as f32;
    let somme = points.iter().fold([0.0, 0.0], |s, p| [s[0] + p[0], s[1] + p[1]]);
    (!points.is_empty()).then(|| [somme[0] / n, somme[1] / n])
}

/// C'est l'emprise du lieu placé en `pos` : il est en son milieu, ou dedans.
fn place_de(zone: &Geometry, pos: P2) -> bool {
    milieu(zone).is_some_and(|m| dist(m, pos) <= MEME_PLACE) || couvre(zone, pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batiments::tests::{bat, plat_a, rect, style};
    use crate::batiments::{Bati, INDUSTRIEL};

    fn place(genre: &str, geometry: Geometry) -> Place {
        let kind = PLACE_KINDS.iter().position(|k| *k == genre).unwrap() as u8;
        Place { kind, id: 1, name: String::new(), detail: String::new(), geometry }
    }

    fn zone(genre: &str, contour: Vec<P2>) -> Place {
        place(genre, Geometry::Polygons(vec![vec![contour]]))
    }

    fn lieu(vocation: Vocation, pos: P2) -> LieuDit {
        LieuDit { vocation, pos }
    }

    /// Quatre bâtiments de bureaux alignés tous les 30 m, de plus en plus longs.
    fn rangee() -> Vec<Building> {
        let un = |k: u64| Building { usage1: INDUSTRIEL, ..bat(k, rect(k as f32 * 30.0, 0.0, 12.0 + k as f32, 9.0)) };
        (0..4).map(un).collect()
    }

    fn rangs(b: &Bati) -> Vec<u32> {
        b.sieges.rangs().collect()
    }

    #[test]
    fn categories_et_emprises_connues() {
        for v in Vocation::TOUTES {
            let code = CATEGORIES.iter().position(|c| *c == v.categorie()).unwrap();
            assert_eq!(Vocation::de_categorie(code as u8), Some(v));
            assert_eq!(Vocation::du_type(v.fiche().1), Some(v));
            assert!(v.emprises().iter().all(|e| PLACE_KINDS.contains(e)), "{v:?}");
        }
        assert_eq!(Vocation::de_categorie(u8::MAX), None);
        let fob = CATEGORIES.iter().position(|c| *c == "fob").unwrap();
        assert_eq!(Vocation::de_categorie(fob as u8), None, "une base avancée n'a pas de bâtiment à elle");
    }

    #[test]
    fn mairies_de_la_tile() {
        let mut bats = rangee();
        bats[2].usage1 = ANNEXE;
        // Une parcelle sur les trois premiers : le plus grand, hors annexe. Le quatrième est une gare, que la carte ne
        // dit pas encore.
        let places = [zone("Mairie", rect(-5.0, -5.0, 85.0, 20.0)), zone("Gare", rect(85.0, -5.0, 40.0, 20.0))];
        let bati = Bati::new(bats.clone()).avec_lieux(&places, &[]);
        assert_eq!(rangs(&bati), [1]);
        let (sol, st) = (plat_a(0), style());
        let famille = |b: &Bati, i| b.etudier(i, &sol, &st)[0].f;
        assert_eq!(famille(&bati, 1), Famille::Mairie);
        assert!(bati.est_mairie(1) && famille(&bati, 0) != Famille::Mairie);
        // Un point sur un bâtiment, un autre dans un pré.
        let points = [[95.0, 4.0], [300.0, 300.0]].map(|p| place("Mairie", Geometry::Point(p)));
        assert_eq!(rangs(&Bati::new(bats).avec_lieux(&points, &[])), [3]);
    }

    #[test]
    fn le_plus_grand_de_son_emprise() {
        let places = [zone("Gare", rect(25.0, -5.0, 90.0, 20.0))];
        let pos = [70.0, 5.0];
        let avec = |places: &[Place], l| Bati::new(rangee()).avec_lieux(places, &[l]);
        let bati = avec(&places, lieu(Vocation::Gare, pos));
        assert_eq!((rangs(&bati), bati.lieu(3), bati.du_lieu(pos)), (vec![3], Some(pos), Some(3)));
        assert_eq!(bati.etudier(3, &plat_a(0), &style())[0].f, Famille::Lieu(Vocation::Gare));
        // L'emprise d'un autre genre de lieu ne dit rien : le plus proche.
        assert_eq!(rangs(&avec(&places, lieu(Vocation::Hopital, pos))), [2]);
        // Un aérodrome : l'aérogare est loin du milieu des pistes.
        let places = [zone("Aérodrome", rect(-400.0, -450.0, 850.0, 900.0))];
        assert_eq!(rangs(&avec(&places, lieu(Vocation::Aerien, [-380.0, -400.0]))), [3]);
    }

    #[test]
    fn a_defaut_celui_d_a_cote() {
        let avec = |bats: Vec<Building>, l: &[LieuDit]| rangs(&Bati::new(bats).avec_lieux(&[], l));
        // Sous la place ; à 60 m ; trop loin.
        assert_eq!(avec(rangee(), &[lieu(Vocation::Port, [33.0, 4.0])]), [1]);
        assert_eq!(avec(rangee(), &[lieu(Vocation::Port, [-60.0, 4.0])]), [0]);
        assert_eq!(avec(rangee(), &[lieu(Vocation::Port, [-400.0, 4.0])]), [0u32; 0]);
        // Ni une maison, ni un hangar ouvert, ni une église.
        let mut bats = rangee();
        (bats[0].usage1, bats[1].light, bats[2].nature) = (RESIDENTIEL, true, 2);
        assert_eq!(avec(bats, &[lieu(Vocation::Port, [-20.0, 4.0])]), [3]);
        // Deux lieux ne se partagent pas un bâtiment.
        let deux = [lieu(Vocation::Port, [5.0, 4.0]), lieu(Vocation::Militaire, [6.0, 4.0])];
        let bati = Bati::new(rangee()).avec_lieux(&[], &deux);
        assert_eq!((bati.du_lieu([5.0, 4.0]), bati.du_lieu([6.0, 4.0])), (Some(0), Some(1)));
    }

    #[test]
    fn un_monument_garde_son_modele() {
        let l = [lieu(Vocation::Militaire, [33.0, 4.0])];
        let bati = Bati::new(rangee()).avec_monuments(&[1].into()).avec_lieux(&[], &l);
        assert_eq!(rangs(&bati), [0]);
    }

    #[test]
    fn un_lieu_se_detaille_de_loin_et_reste_au_loin() {
        let petit = Building { height_dm: Some(40), ..bat(0, rect(0.0, 0.0, 8.0, 8.0)) };
        let ordinaire = Bati::new(vec![petit.clone()]);
        let port = Bati::new(vec![petit]).avec_lieux(&[], &[lieu(Vocation::Port, [4.0, 4.0])]);
        assert!(port.portees[0].portee > 2.0 * ordinaire.portees[0].portee);
        assert_eq!(port.portee_max, port.portees[0].portee);
        assert!(port.lointain(0) && !ordinaire.lointain(0));
    }
}
