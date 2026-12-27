//! Garnisons des lieux (LOCATIONS, règles communes), en logique pure : qui doit tenir un lieu, combien y sont
//! d'après le serveur, et ce qu'on en dit. Le serveur en juge ; le client lit le même type au catalogue.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, TypeLieu};
use beta1_common::geo::Pos;
use beta1_common::lieux::{CATEGORIES, Lieux};

use crate::textes::Textes;

/// Gardes par lieu : (catégorie, rang dans sa catégorie) → personnes, d'après le serveur.
pub type Presents = BTreeMap<(u8, u32), u16>;

/// Types des lieux d'une carte, trouvés une fois pour toutes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Types(Vec<Option<u16>>);

impl Types {
    /// Le type de chaque lieu de `lieux`.
    pub fn new(c: &Catalogue, lieux: &Lieux) -> Types {
        let rang = |id: &str| c.lieux().iter().position(|t| t.id == id).map(|k| k as u16);
        Types(lieux.lieux().iter().map(|l| rang(&c.type_lieu(l)?.id)).collect())
    }

    /// Ce sont ceux de `lieux`, ou de lieux aussi nombreux.
    pub fn sont_ceux_de(&self, lieux: &Lieux) -> bool {
        self.0.len() == lieux.lieux().len()
    }

    /// Le type du lieu `k`, s'il en a un.
    pub fn genre<'a>(&self, c: &'a Catalogue, k: usize) -> Option<&'a TypeLieu> {
        c.lieux().get(usize::from((*self.0.get(k)?)?))
    }

    /// Où en est la garde du lieu `k` ; `None` : il s'utilise sans garnison.
    pub fn garde<'a>(&self, c: &'a Catalogue, lieux: &Lieux, presents: &Presents, k: usize) -> Option<Garde<'a>> {
        let genre = self.genre(c, k)?;
        let il_faut = if lieux.lieux().get(k)?.d_office() { 0 } else { genre.garnison };
        let la = lieux.rang(k).and_then(|r| presents.get(&r)).copied().unwrap_or(0);
        Some(Garde { genre, la, il_faut })
    }

    /// La base aérienne où est `p` : la plus proche dont l'emprise le couvre, comme le serveur la choisit.
    pub fn base<'a>(&self, c: &'a Catalogue, lieux: &Lieux, presents: &Presents, p: Pos) -> Option<Garde<'a>> {
        let aerien = CATEGORIES.iter().position(|c| *c == "aerien")? as u8;
        let ici = crate::lieux::de(lieux, aerien).filter_map(|(k, l)| {
            let (g, d) = (self.garde(c, lieux, presents, k)?, l.pos.distance(p));
            (d <= g.genre.rayon).then_some((d, g))
        });
        ici.min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }

    /// On entretient les aéronefs en `p` : dans l'emprise d'une base tenue qui le fait, comme le serveur en juge.
    pub fn entretient(&self, c: &Catalogue, lieux: &Lieux, presents: &Presents, p: Pos) -> bool {
        self.ceux(c, |t| t.entretien).into_iter().any(|k| {
            let ici = |g: &Garde| lieux.lieux()[k].pos.distance(p) <= g.genre.rayon;
            self.garde(c, lieux, presents, k).is_some_and(|g| g.tenu() && ici(&g))
        })
    }

    /// Lieux dont `garder` retient le type.
    pub fn ceux(&self, c: &Catalogue, garder: impl Fn(&TypeLieu) -> bool) -> Vec<usize> {
        let sien = |t: &Option<u16>| t.is_some_and(|t| garder(&c.lieux()[usize::from(t)]));
        self.0.iter().enumerate().filter(|(_, t)| sien(t)).map(|(k, _)| k).collect()
    }
}

/// Garde d'un lieu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Garde<'a> {
    /// Type du lieu.
    pub genre: &'a TypeLieu,
    /// Personnes qui le gardent.
    pub la: u16,
    /// Personnes qu'il lui faut ; 0 : tenu d'office, outre-mer.
    pub il_faut: u16,
}

impl Garde<'_> {
    /// Le lieu sert.
    pub fn tenu(&self) -> bool {
        self.la >= self.il_faut
    }

    /// Part de la garnison qui y est, dans [0, 1].
    pub fn part(&self) -> f32 {
        if self.tenu() { 1.0 } else { f32::from(self.la) / f32::from(self.il_faut) }
    }

    /// Où elle en est : « tenu, garnison de 12 », « à garder : 4/10 (Sapeur, Ouvrier) ».
    pub fn phrase(&self, c: &Catalogue, t: &Textes) -> String {
        match (self.tenu(), self.il_faut) {
            (true, 0) => "tenu par ses habitants".to_owned(),
            (true, _) => format!("tenu, garnison de {}", self.la),
            (false, n) => format!("à garder : {}/{n} ({})", self.la, qui(self.genre, c, t)),
        }
    }
}

/// Qui compte dans la garnison d'un type de lieu : ses régiments, sinon ses métiers.
pub fn qui(genre: &TypeLieu, c: &Catalogue, t: &Textes) -> String {
    if !genre.regiments.is_empty() {
        return t.noms_regiments(c, &genre.regiments);
    }
    let metiers: Vec<String> = genre.unites.iter().map(|u| t.nom_unite(c, u.0)).collect();
    if metiers.is_empty() { "à pied".to_owned() } else { metiers.join(", ") }
}

/// Garnison d'une catégorie de lieux, pour ceux que leur nom ne distingue pas ; 0 : sans.
pub fn exigee(c: &Catalogue, categorie: &str) -> u16 {
    let k = CATEGORIES.iter().position(|x| *x == categorie);
    let sien = |t: &&TypeLieu| Some(usize::from(t.categorie)) == k && t.noms.is_empty();
    c.lieux().iter().find(sien).map_or(0, |t| t.garnison)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, contenu};
    use beta1_common::catalogue::IdUnite;
    use beta1_common::geo::{TileId, ZONE_STRIDE};
    use beta1_common::lieux::Lieu;

    /// Un type de lieu tenu par l'unité 1 du catalogue d'essai.
    pub(crate) fn genre(id: &str, categorie: &str, noms: &[&str], garnison: u16) -> TypeLieu {
        TypeLieu {
            id: id.into(),
            categorie: CATEGORIES.iter().position(|c| *c == categorie).unwrap() as u8,
            noms: noms.iter().map(|n| (*n).to_owned()).collect(),
            rayon: 500.0,
            garnison,
            unites: vec![IdUnite(1)],
            regiments: vec![],
            instruction: false,
            atelier: None,
            entretien: id == "aerodrome",
            logement: 0,
            redemarrage: None,
            groupes: None,
            recettes: vec![],
            emploi: None,
            arrivages: None,
            escale: None,
        }
    }

    pub(crate) fn lieu(categorie: &str, pos: Pos, nom: &str) -> Lieu {
        Lieu { categorie: CATEGORIES.iter().position(|c| *c == categorie).unwrap() as u8, pos, nom: nom.into() }
    }

    fn catalogue() -> Catalogue {
        let mut x = contenu();
        x.lieux = vec![genre("aerodrome", "aerien", &[], 10), genre("aeroport", "aerien", &["aéroport"], 100)];
        Catalogue::new(x).unwrap()
    }

    #[test]
    fn la_garde_d_un_lieu() {
        let c = catalogue();
        let outre_mer = Pos { tile: TileId { ix: BREST.tile.ix + ZONE_STRIDE, ..BREST.tile }, ..BREST };
        let lieux = Lieux::new(vec![
            lieu("aerien", BREST, "Aérodrome"),
            lieu("aerien", BREST.offset([600.0, 0.0]), "Aéroport de Brest"),
            lieu("aerien", outre_mer, "Aéroport"),
            lieu("gares", BREST, "Gare"),
        ])
        .unwrap();
        let types = Types::new(&c, &lieux);
        let k = |nom: &str| lieux.lieux().iter().position(|l| l.nom == nom).unwrap();
        let mut presents = Presents::from([(lieux.rang(k("Aérodrome")).unwrap(), 4)]);
        let g = types.garde(&c, &lieux, &presents, k("Aérodrome")).unwrap();
        assert_eq!((g.la, g.il_faut, g.tenu(), g.part()), (4, 10, false, 0.4));
        assert_eq!(
            g.phrase(&c, &Textes::default()),
            format!("à garder : 4/10 ({})", Textes::default().nom_unite(&c, 1))
        );
        presents.insert(lieux.rang(k("Aérodrome")).unwrap(), 12);
        let g = types.garde(&c, &lieux, &presents, k("Aérodrome")).unwrap();
        assert_eq!((g.tenu(), g.phrase(&c, &Textes::default())), (true, "tenu, garnison de 12".to_owned()));
        let g = types.garde(&c, &lieux, &presents, k("Aéroport")).unwrap();
        assert_eq!((g.il_faut, g.tenu(), g.part()), (0, true, 1.0), "outre-mer, tenu d'office");
        assert_eq!(types.garde(&c, &lieux, &presents, k("Gare")), None);
        // La base d'un point : la plus proche dont l'emprise le couvre.
        let base = |x: f32| types.base(&c, &lieux, &presents, BREST.offset([x, 0.0])).map(|g| g.il_faut);
        assert_eq!((base(100.0), base(400.0), base(1200.0)), (Some(10), Some(100), None));
        // On n'entretient les aéronefs qu'à l'aérodrome, dont la garnison est là ; pas à l'aéroport, sans la sienne.
        let entretient = |x: f32| types.entretient(&c, &lieux, &presents, BREST.offset([x, 0.0]));
        assert_eq!((entretient(100.0), entretient(1000.0)), (true, false));
        assert_eq!((exigee(&c, "aerien"), exigee(&c, "gares")), (10, 0));
    }
}
