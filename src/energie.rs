//! Électricité et eau des régions (G-04), en logique pure : ce que le serveur dit des centrales et des groupes
//! électrogènes, lu avec les communes et les lieux de la publication.
//!
//! Une centrale en marche donne le courant à toute sa région ; un lieu tenu d'une région éteinte vit sur ses
//! groupes, ou ne sert pas ; une usine d'eau en service donne l'eau aux communes qu'elle dessert. Sans centrale ou
//! sans usine (l'outre-mer), une commune en a d'office.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, IdRessource, Redemarrage};
use beta1_common::communes::{Commune, Communes};
use beta1_common::geo::Pos;
use beta1_common::lieux::{CATEGORIES, Lieux};
use beta1_common::protocol::{EN_MARCHE, SecoursVue};

use crate::textes::Textes;

/// Centrales et groupes électrogènes, d'après le serveur.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Energie {
    /// Étape de chaque centrale, dans l'ordre de `communes.bin`.
    centrales: Vec<u8>,
    /// Lieux tenus des régions éteintes, (catégorie, rang dans sa catégorie) : leurs groupes tournent.
    secours: BTreeMap<(u8, u32), bool>,
    /// Monte quand une centrale avance ou démarre.
    pub version: u64,
}

impl Energie {
    /// Prend le dernier état envoyé.
    pub fn recevoir(&mut self, centrales: Vec<u8>, secours: &[SecoursVue]) {
        self.secours = secours.iter().map(|s| ((s.categorie, s.rang), s.groupes)).collect();
        if self.centrales != centrales {
            (self.centrales, self.version) = (centrales, self.version + 1);
        }
    }

    /// Où en est la centrale de rang `k`.
    pub fn centrale(&self, k: usize) -> Etape {
        match self.centrales.get(k).copied().unwrap_or(0) {
            0 => Etape::Arret,
            EN_MARCHE => Etape::EnMarche,
            x => Etape::Redemarre(f32::from(x) / f32::from(EN_MARCHE - 1)),
        }
    }

    /// Les centrales qui redémarrent : où, et la part déjà faite.
    pub fn redemarrages<'a>(&'a self, communes: &'a Communes) -> impl Iterator<Item = (Pos, f32)> + 'a {
        communes.centrales().iter().enumerate().filter_map(|(k, c)| match self.centrale(k) {
            Etape::Redemarre(part) => Some((c.pos, part)),
            _ => None,
        })
    }

    /// Le courant d'un lieu tenu : (catégorie, rang dans sa catégorie).
    pub fn courant(&self, lieu: (u8, u32)) -> Courant {
        match self.secours.get(&lieu) {
            None => Courant::Reseau,
            Some(true) => Courant::Groupes,
            Some(false) => Courant::Sans,
        }
    }

    /// D'où vient le courant de la commune `c`.
    pub fn region<'a>(&self, communes: &'a Communes, c: &Commune) -> Region<'a> {
        let k = c.centrale.map(|k| k as usize);
        let centrale = k.and_then(|k| Some((communes.centrales().get(k)?.nom.as_str(), self.centrale(k))));
        centrale.map_or(Region::Office, |(nom, etape)| Region::Centrale { nom, etape })
    }
}

/// Où en est une centrale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Etape {
    /// À l'arrêt, comme au départ.
    Arret,
    /// Elle redémarre : la part déjà faite, dans ]0, 1[ ; elle attend si le carburant ou sa garnison manque.
    Redemarre(f32),
    /// En marche, pour toujours.
    EnMarche,
}

impl Etape {
    /// Part du redémarrage déjà faite, dans [0, 1].
    pub fn part(self) -> f32 {
        match self {
            Etape::Arret => 0.0,
            Etape::Redemarre(p) => p,
            Etape::EnMarche => 1.0,
        }
    }

    fn mots(self) -> String {
        match self {
            Etape::Arret => "à l'arrêt".to_owned(),
            Etape::Redemarre(p) => format!("redémarrage à {} %", (p * 100.0).floor()),
            Etape::EnMarche => "en marche".to_owned(),
        }
    }

    /// Ce qu'en dit la bulle de la centrale : tenue par sa garnison, ce qu'il lui faut encore.
    pub fn phrase(self, r: Option<&Redemarrage>, tenue: bool, c: &Catalogue, t: &Textes) -> String {
        match r.filter(|_| tenue && self != Etape::EnMarche) {
            Some(r) => {
                let reste = t.compte(c, r.ressource, r.quantite * (1.0 - self.part()));
                format!("{} : encore {reste} à livrer sur place", self.mots())
            }
            None => self.mots(),
        }
    }
}

/// D'où un lieu tenu tient son courant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Courant {
    /// Du réseau de sa région.
    Reseau,
    /// De ses groupes électrogènes.
    Groupes,
    /// De rien : il ne sert pas.
    Sans,
}

impl Courant {
    /// Ce qu'en dit la bulle du lieu ; ses groupes brûlent `carburant`.
    pub fn phrase(self, carburant: IdRessource, c: &Catalogue, t: &Textes) -> String {
        match self {
            Courant::Reseau => "alimenté par sa région".to_owned(),
            Courant::Groupes => "sur ses groupes électrogènes".to_owned(),
            Courant::Sans => format!("sans courant : {} à livrer sur place", t.nom_ressource(c, carburant)),
        }
    }
}

/// D'où une commune tient son courant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Region<'a> {
    /// D'office, sans centrale à redémarrer.
    Office,
    /// De la centrale de sa région.
    Centrale { nom: &'a str, etape: Etape },
}

impl Region<'_> {
    /// Elle a le courant.
    pub fn alimentee(self) -> bool {
        matches!(self, Region::Office | Region::Centrale { etape: Etape::EnMarche, .. })
    }

    fn phrase(self) -> String {
        match self {
            Region::Office => "électricité assurée".to_owned(),
            Region::Centrale { nom, etape: Etape::EnMarche } => format!("électricité : {nom}"),
            Region::Centrale { nom, etape } => format!("sans électricité : {nom}, {}", etape.mots()),
        }
    }
}

/// Étiquette d'une commune sur la couche « Électricité » ; `eau` : elle a l'eau du robinet, une fois connu.
pub fn etiquette(nom: &str, region: Region, eau: Option<bool>) -> String {
    let eau = eau.map_or("", |e| if e { "\neau potable au robinet" } else { "\nsans eau au robinet" });
    format!("{nom}\n{}{eau}", region.phrase())
}

/// Centrales et usines d'eau de la publication, retrouvées parmi les lieux de la carte.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reseaux {
    /// Rang, dans `communes.bin`, de la centrale qu'est un lieu.
    centrales: BTreeMap<usize, usize>,
    /// Lieu de chaque usine d'eau.
    usines: Vec<Option<usize>>,
}

impl Reseaux {
    /// Chaque centrale, chaque usine est le lieu de sa catégorie le plus proche, comme au serveur : quelques usines
    /// n'ont pas de nom, donc pas de lieu à elles.
    pub fn new(communes: &Communes, lieux: &Lieux) -> Reseaux {
        let proche = |categorie: u8, p: Pos| {
            let distances = crate::lieux::de(lieux, categorie).map(|(k, l)| (l.pos.distance(p), k));
            distances.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, k)| k)
        };
        let centrales = communes.centrales().iter().enumerate();
        let eau = CATEGORIES.iter().position(|c| *c == "eau").map_or(u8::MAX, |k| k as u8);
        Reseaux {
            centrales: centrales.filter_map(|(k, c)| Some((proche(c.categorie, c.pos)?, k))).collect(),
            usines: communes.usines().iter().map(|u| proche(eau, u.pos)).collect(),
        }
    }

    /// Rang de la centrale qu'est le lieu `k`, s'il en est une.
    pub fn centrale(&self, k: usize) -> Option<usize> {
        self.centrales.get(&k).copied()
    }

    /// Lieu de l'usine d'eau de rang `k`.
    pub fn usine(&self, k: u32) -> Option<usize> {
        self.usines.get(k as usize).copied().flatten()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::communes::{Centrale, Usine};

    use super::*;
    use crate::commandement::tests::{BREST, contenu};
    use crate::garnisons::tests::lieu;

    /// Deux communes : la première dépend de la centrale 0 et de l'usine 0, la seconde de rien.
    pub(crate) fn communes() -> Communes {
        let commune = |code, d: f32, k: Option<u32>| Commune {
            code,
            nom: format!("Commune {code}"),
            mairie: Some(BREST.offset([d, 0.0])),
            centrale: k,
            usine: k,
            voisines: vec![],
        };
        let cnpe = lieu("cnpe", BREST.offset([300.0, 0.0]), "Brennilis");
        let centrale = Centrale { categorie: cnpe.categorie, pos: cnpe.pos, nom: cnpe.nom };
        let usine = Usine { pos: BREST.offset([0.0, 200.0]), nom: "Moulin Blanc".into() };
        Communes::new(vec![centrale], vec![usine], vec![commune(29_019, 0.0, Some(0)), commune(97_411, 400.0, None)])
            .unwrap()
    }

    #[test]
    fn une_region_s_allume_avec_sa_centrale() {
        let communes = communes();
        let mut e = Energie::default();
        let region = |e: &Energie, code| {
            let r = e.region(&communes, communes.commune(code).unwrap());
            (r.alimentee(), etiquette("Brest", r, None))
        };
        assert_eq!(region(&e, 29_019), (false, "Brest\nsans électricité : Brennilis, à l'arrêt".to_owned()));
        assert_eq!(region(&e, 97_411), (true, "Brest\nélectricité assurée".to_owned()), "d'office");
        e.recevoir(vec![EN_MARCHE / 5 * 2], &[]);
        assert_eq!(region(&e, 29_019), (false, "Brest\nsans électricité : Brennilis, redémarrage à 40 %".to_owned()));
        let ou: Vec<Pos> = e.redemarrages(&communes).map(|x| x.0).collect();
        assert_eq!(ou, [communes.centrales()[0].pos]);
        let version = e.version;
        e.recevoir(vec![EN_MARCHE], &[]);
        assert_eq!(e.redemarrages(&communes).count(), 0);
        assert_eq!(region(&e, 29_019), (true, "Brest\nélectricité : Brennilis".to_owned()));
        assert!(e.version > version, "les couches se repeignent");
        let version = e.version;
        e.recevoir(vec![EN_MARCHE], &[SecoursVue { categorie: 12, rang: 3, groupes: false }]);
        assert_eq!(e.version, version, "aucune région n'a changé");
        assert_eq!((e.courant((12, 3)), e.courant((12, 4))), (Courant::Sans, Courant::Reseau));
        assert_eq!(etiquette("Brest", Region::Office, Some(false)), "Brest\nélectricité assurée\nsans eau au robinet");
    }

    #[test]
    fn une_centrale_dit_ce_qu_il_lui_manque() {
        let c = Catalogue::new(contenu()).unwrap();
        let t = Textes::default();
        let r = Redemarrage { ressource: IdRessource(0), quantite: 1000.0, duree: 60.0 };
        let reste = t.compte(&c, IdRessource(0), 750.0);
        let quart = Etape::Redemarre(0.25);
        assert_eq!(
            quart.phrase(Some(&r), true, &c, &t),
            format!("redémarrage à 25 % : encore {reste} à livrer sur place")
        );
        assert_eq!(quart.phrase(Some(&r), false, &c, &t), "redémarrage à 25 %", "sans garnison, rien n'y arrive");
        assert_eq!(Etape::EnMarche.phrase(Some(&r), true, &c, &t), "en marche");
    }

    #[test]
    fn chaque_centrale_et_chaque_usine_a_son_lieu() {
        let communes = communes();
        let lieux = Lieux::new(vec![
            lieu("cnpe", BREST.offset([300.0, 0.0]), "Brennilis"),
            lieu("barrages", BREST.offset([300.0, 0.0]), "Barrage"),
            lieu("eau", BREST.offset([0.0, 230.0]), "Usine voisine"),
            lieu("eau", BREST.offset([0.0, 700.0]), "Usine lointaine"),
        ])
        .unwrap();
        let r = Reseaux::new(&communes, &lieux);
        let k = |nom: &str| lieux.lieux().iter().position(|l| l.nom == nom).unwrap();
        assert_eq!((r.centrale(k("Brennilis")), r.centrale(k("Barrage"))), (Some(0), None));
        assert_eq!((r.usine(0), r.usine(1)), (Some(k("Usine voisine")), None));
    }
}
