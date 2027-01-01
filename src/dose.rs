//! Quantité d'un lot à charger (D-03) : de quoi la régler au curseur, d'un pas à l'autre, jusqu'à ce qui tient encore dans
//! un des véhicules choisis. Un lot s'ajoute à ce qu'ils portent déjà : réglé sous le plein, il laisse la place d'un autre.

use beta1_common::catalogue::{Catalogue, Fret, IdRessource, UniteCompte};
use beta1_common::protocol::CargaisonVue;

use crate::nombres::{nombre, quantite};

/// Pas du curseur, environ, d'un bout à l'autre.
const PAS: f32 = 100.0;

/// Un lot et la quantité qu'en prendra chaque véhicule choisi.
#[derive(Debug, Clone, PartialEq)]
pub struct Dose {
    pub depot: u32,
    pub ressource: u16,
    /// Ceux qui le prennent.
    pub porteurs: Vec<u32>,
    /// Ce que le plus vide d'entre eux peut en prendre, sans dépasser ce qu'a le dépôt.
    max: f32,
    /// D'un cran du curseur au suivant.
    pas: f32,
    quantite: f32,
}

impl Dose {
    /// Réglée au plein ; `None` : plus de place, ou plus rien au dépôt.
    pub fn nouvelle((depot, ressource): (u32, u16), porteurs: Vec<u32>, max: f32, unite: UniteCompte) -> Option<Dose> {
        // Ce qui se compte à la pièce ne se coupe pas.
        let max = if unite == UniteCompte::Piece { max.floor() } else { max };
        (max > 0.0).then(|| Dose { depot, ressource, porteurs, max, pas: pas(max), quantite: max })
    }

    /// Met le curseur à la place `x`, de 0 à 1 : au compte rond le plus proche, ou au plein s'il l'est davantage.
    pub fn placer(&mut self, x: f32) {
        let q = x * self.max;
        let rond = (q / self.pas).round() * self.pas;
        self.regler(if self.max - q < (q - rond).abs() { self.max } else { rond });
    }

    /// Avance ou recule d'un pas, sur un compte rond.
    pub fn avancer(&mut self, sens: f32) {
        let crans = self.quantite / self.pas;
        let cran = if sens > 0.0 { (crans + 1e-3).floor() + 1.0 } else { (crans - 1e-3).ceil() - 1.0 };
        self.regler(cran * self.pas);
    }

    /// Jamais zéro : l'ordre le lirait comme le plein.
    fn regler(&mut self, q: f32) {
        self.quantite = q.clamp(self.pas.min(self.max), self.max);
    }

    /// La place du curseur, de 0 à 1.
    pub fn place(&self) -> f32 {
        self.quantite / self.max
    }

    /// Ce que dit l'ordre ; 0 : le plein, même si le dépôt en reçoit d'ici là.
    pub fn voulue(&self) -> f32 {
        if self.quantite >= self.max { 0.0 } else { self.quantite }
    }

    /// La quantité en mots, sa masse si elle ne se compte pas en kilogrammes, et pour combien de véhicules.
    pub fn dite(&self, c: &Catalogue) -> String {
        let t = c.ressource(IdRessource(self.ressource));
        let unite = t.map(|t| t.unite);
        let mut dit = quantite(self.quantite, unite);
        if let Some(t) = t.filter(|t| t.unite != UniteCompte::Kilogramme && t.masse > 0.0) {
            let kg = t.masse * self.quantite;
            let masse = if kg >= 1000.0 { format!("{} t", nombre(kg / 1000.0)) } else { format!("{} kg", nombre(kg)) };
            dit += &format!(" ({masse})");
        }
        if self.porteurs.len() > 1 {
            dit += &format!(", pour chacun des {}", self.porteurs.len());
        }
        dit
    }
}

/// Le compte rond (1, 2 ou 5, puis des zéros) qui fait environ [`PAS`] pas jusqu'à `max` ; 1 au moins.
fn pas(max: f32) -> f32 {
    let vise = (max / PAS).max(1.0);
    let dizaine = 10_f32.powf(vise.log10().floor());
    let rond = [1.0, 2.0, 5.0].map(|x| x * dizaine).into_iter().find(|x| *x >= vise * 0.999);
    rond.unwrap_or(10.0 * dizaine)
}

/// Ce qu'un véhicule de fret `f`, qui porte déjà `cargaison`, peut encore prendre de `r` : comme le serveur, à ceci près
/// qu'un liquide est dit tenir dans la citerne ou sur le plateau, au mieux. Le serveur arrête au plein.
pub fn place(c: &Catalogue, f: &Fret, cargaison: Option<&CargaisonVue>, r: u16) -> f32 {
    let Some(t) = c.ressource(IdRessource(r)) else { return 0.0 };
    let vide = c.emballages().and_then(|e| e.conteneur).and_then(|x| c.ressource(x.vide));
    let (mut masse, mut volume, mut liquides) = (0.0, 0.0, 0.0);
    if let Some(x) = cargaison {
        for &(k, q) in &x.lots {
            let Some(t) = c.ressource(IdRessource(k)) else { continue };
            masse += t.masse * q;
            if f.citerne > 0.0 && t.unite == UniteCompte::Litre {
                liquides += q;
            } else {
                volume += t.volume * q;
            }
        }
        for k in &x.conteneurs {
            let dedans = k.contenu.iter().filter_map(|&(r, q)| Some(c.ressource(IdRessource(r))?.masse * q));
            let (tare, encombre) = vide.map_or((0.0, 0.0), |t| (t.masse, t.volume));
            masse += k.nombre as f32 * (tare + dedans.sum::<f32>());
            volume += k.nombre as f32 * encombre;
        }
    }
    let libre = |place: f32, unite: f32| if unite > 0.0 { place / unite } else { f32::INFINITY };
    let plateau = libre(f.volume - volume, t.volume);
    let lieu = if t.unite == UniteCompte::Litre { plateau.max(f.citerne - liquides) } else { plateau };
    libre(f.masse - masse, t.masse).min(lieu).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::catalogue::{Contenu, TypeRessource};

    /// De l'acier (kg), du gazole (L), des obus (pièce).
    fn catalogue() -> Catalogue {
        let r = |id: &str, unite, masse, volume| TypeRessource { id: id.into(), unite, masse, volume, feu: 0.0 };
        let ressources = vec![
            r("acier", UniteCompte::Kilogramme, 1.0, 0.5),
            r("gazole", UniteCompte::Litre, 0.8, 1.0),
            r("obus", UniteCompte::Piece, 40.0, 50.0),
        ];
        Catalogue::new(Contenu { ressources, ..Default::default() }).unwrap()
    }

    fn a_bord(lots: &[(u16, f32)]) -> CargaisonVue {
        CargaisonVue { numero: 1, lots: lots.to_vec(), emballes: vec![], conteneurs: vec![] }
    }

    #[test]
    fn un_lot_laisse_la_place_d_un_autre() {
        let c = catalogue();
        let camion = Fret { masse: 10_000.0, volume: 8_000.0, citerne: 0.0, debit: 50.0, levage: 0.0 };
        assert_eq!(place(&c, &camion, None, 0), 10_000.0, "limité par sa masse");
        assert_eq!(place(&c, &camion, None, 2), 160.0, "par son volume");
        let acier = a_bord(&[(0, 4_000.0)]);
        assert_eq!(place(&c, &camion, Some(&acier), 0), 6_000.0);
        assert_eq!(place(&c, &camion, Some(&acier), 2), 120.0);
        assert_eq!(place(&c, &camion, Some(&a_bord(&[(0, 10_000.0)])), 2), 0.0, "plein");
        // Un liquide va dans la citerne, qui n'encombre pas le plateau.
        let citerne = Fret { citerne: 5_000.0, volume: 0.0, ..camion };
        assert_eq!(place(&c, &citerne, None, 1), 5_000.0);
        assert_eq!(place(&c, &citerne, Some(&a_bord(&[(1, 2_000.0)])), 1), 3_000.0);
    }

    #[test]
    fn le_curseur_va_de_compte_rond_en_compte_rond() {
        assert_eq!([7.0, 100.0, 160.0, 4_321.0, 10_000.0, 60_000.0].map(pas), [1.0, 1.0, 2.0, 50.0, 100.0, 1_000.0]);
        let dose = |r, max, unite| Dose::nouvelle((3, r), vec![1, 2], max, unite);
        let mut d = dose(0, 4_321.0, UniteCompte::Kilogramme).unwrap();
        assert_eq!((d.voulue(), d.place()), (0.0, 1.0), "le plein d'abord");
        d.avancer(-1.0);
        assert_eq!(d.voulue(), 4_300.0);
        d.avancer(-1.0);
        assert_eq!(d.voulue(), 4_250.0);
        d.placer(0.5);
        assert_eq!(d.voulue(), 2_150.0);
        d.placer(0.0);
        assert_eq!(d.voulue(), 50.0, "jamais zéro, qui dirait le plein");
        d.avancer(-1.0);
        assert_eq!(d.voulue(), 50.0);
        d.placer(1.0);
        assert_eq!(d.voulue(), 0.0, "au bout, le plein, même s'il n'est pas un compte rond");
        d.placer(0.995);
        assert_eq!(d.voulue(), 4_300.0);
        // À la pièce : jamais une moitié ; rien qui tienne, pas de réglage.
        let mut d = dose(2, 2.7, UniteCompte::Piece).unwrap();
        d.placer(0.5);
        assert_eq!((d.voulue(), d.dite(&catalogue())), (1.0, "1 (40 kg), pour chacun des 2".to_owned()));
        assert_eq!(dose(2, 0.7, UniteCompte::Piece), None);
        assert_eq!(dose(0, 0.0, UniteCompte::Kilogramme), None);
    }
}
