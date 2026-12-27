//! Ce qu'on fait d'une construction : un chantier à bâtir, une construction endommagée à réparer,
//! une construction à démonter ; sa part faite et ce qu'elle attend, en mots, pour la liste des
//! chantiers, les barres de progression et les pictogrammes.

use beta1_common::protocol::{
    BATIE, C_BATISSEURS, C_BLOQUE, C_DEMONTAGE, C_MATERIAUX, C_OCCUPEE, ConstructionVue, INTACTE,
};

/// Ce que des bâtisseurs ont à faire d'une construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ouvrage {
    /// Un chantier à bâtir.
    Chantier,
    /// Une construction bâtie dont la barre de vie est entamée.
    Reparation,
    /// Une construction à démonter, bâtie ou non.
    Demontage,
}

impl Ouvrage {
    /// `None` : bâtie, intacte et à garder.
    pub(crate) fn de(c: &ConstructionVue) -> Option<Ouvrage> {
        if c.drapeaux & C_DEMONTAGE != 0 {
            Some(Ouvrage::Demontage)
        } else if c.avancement != BATIE {
            Some(Ouvrage::Chantier)
        } else if c.vie < INTACTE {
            Some(Ouvrage::Reparation)
        } else {
            None
        }
    }

    fn nom(self) -> &'static str {
        match self {
            Ouvrage::Chantier => "Chantier",
            Ouvrage::Reparation => "Réparation",
            Ouvrage::Demontage => "Démontage",
        }
    }
}

/// Part faite, de 0 à 255 : le chantier bâti, la barre de vie rendue, le travail défait.
fn part(c: &ConstructionVue) -> u8 {
    match Ouvrage::de(c) {
        Some(Ouvrage::Demontage) => BATIE - c.avancement,
        Some(Ouvrage::Reparation) => c.vie,
        Some(Ouvrage::Chantier) | None => c.avancement,
    }
}

/// Un ouvrage qui avance.
pub(crate) const EN_TRAVAUX: &str = "en travaux";

/// Ce qui se passe sur un ouvrage, en mots.
fn travaux(c: &ConstructionVue) -> &'static str {
    if c.drapeaux & C_MATERIAUX != 0 {
        "attend une livraison"
    } else if c.drapeaux & C_OCCUPEE != 0 {
        "emprise occupée"
    } else if c.drapeaux & C_BATISSEURS != 0 {
        "attend les bâtisseurs"
    } else {
        EN_TRAVAUX
    }
}

/// Des bâtisseurs y travaillent en ce moment, et rien ne les arrête.
pub(crate) fn avance(c: &ConstructionVue) -> bool {
    Ouvrage::de(c).is_some() && travaux(c) == EN_TRAVAUX
}

/// État d'un ouvrage, en mots.
pub(crate) fn etat_ouvrage(c: &ConstructionVue) -> String {
    let nom = Ouvrage::de(c).map_or("Bâtie", Ouvrage::nom);
    let bloque = if c.drapeaux & C_BLOQUE != 0 { " · bloqué" } else { "" };
    format!("{nom} · {} % · {}{bloque}", u32::from(part(c)) * 100 / 255, travaux(c))
}

/// Barre de progression d'une construction : son nom, sa part (0 à 100) et ce qui s'y passe ;
/// endommagée, sans personne pour la réparer, sa barre de vie. `None` : rien à y faire.
pub(crate) fn barre(c: &ConstructionVue) -> Option<(&'static str, f32, Option<&'static str>)> {
    let o = Ouvrage::de(c)?;
    let part = f32::from(part(c)) / 255.0 * 100.0;
    if o == Ouvrage::Reparation && c.drapeaux & C_BATISSEURS != 0 {
        return Some(("Barre de vie", part, None));
    }
    Some((o.nom(), part, Some(travaux(c))))
}

/// Pictogramme de la cause d'un ouvrage bloqué (`icones/chantiers/<id>.png`) : il lui manque
/// des matériaux qu'aucun dépôt à portée n'a, son emprise est occupée, ou il n'avance plus depuis
/// 2 min (ses bâtisseurs en nombre insuffisant) ; `None` sinon.
pub(crate) fn cause_blocage(c: &ConstructionVue) -> Option<&'static str> {
    if !c.ouverte() {
        None
    } else if c.drapeaux & C_MATERIAUX != 0 {
        Some("materiaux")
    } else if c.drapeaux & C_OCCUPEE != 0 {
        Some("emprise-occupee")
    } else if c.drapeaux & C_BLOQUE != 0 {
        Some("batisseurs")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chantier(avancement: u8, drapeaux: u8) -> ConstructionVue {
        ConstructionVue { numero: 1, genre: 0, local: [0.0; 2], cap: 0, niveau: 0, avancement, drapeaux, vie: INTACTE }
    }

    #[test]
    fn causes_des_blocages() {
        let c = |drapeaux| chantier(3, drapeaux);
        // En file, sans bâtisseur : pas bloqué ; sans avancer depuis 2 min, si.
        assert_eq!(cause_blocage(&c(C_BATISSEURS)), None);
        assert_eq!(cause_blocage(&c(C_BATISSEURS | C_BLOQUE)), Some("batisseurs"));
        assert_eq!(cause_blocage(&c(C_MATERIAUX)), Some("materiaux"));
        assert_eq!(cause_blocage(&c(C_OCCUPEE | C_BLOQUE)), Some("emprise-occupee"));
        assert_eq!(cause_blocage(&chantier(BATIE, 0)), None);
        assert!(etat_ouvrage(&c(C_MATERIAUX | C_BLOQUE)).ends_with("attend une livraison · bloqué"));
        // Une réparation sans matériaux à portée est bloquée comme un chantier.
        let abimee = ConstructionVue { vie: 100, ..chantier(BATIE, C_MATERIAUX) };
        assert_eq!(cause_blocage(&abimee), Some("materiaux"));
    }

    #[test]
    fn etats_des_ouvrages() {
        assert_eq!(etat_ouvrage(&chantier(51, 0)), "Chantier · 20 % · en travaux");
        assert_eq!(etat_ouvrage(&chantier(51, C_MATERIAUX | C_BATISSEURS)), "Chantier · 20 % · attend une livraison");
        // Un démontage avance quand le travail se défait.
        assert_eq!(
            etat_ouvrage(&chantier(BATIE, C_DEMONTAGE | C_BATISSEURS)),
            "Démontage · 0 % · attend les bâtisseurs"
        );
        assert_eq!(etat_ouvrage(&chantier(51, C_DEMONTAGE)), "Démontage · 80 % · en travaux");
    }

    #[test]
    fn barres_des_constructions() {
        assert_eq!(barre(&chantier(BATIE, 0)), None, "bâtie et intacte");
        let abimee = |drapeaux| ConstructionVue { vie: 51, ..chantier(BATIE, drapeaux) };
        assert_eq!(barre(&abimee(C_BATISSEURS)), Some(("Barre de vie", 20.0, None)));
        assert_eq!(barre(&abimee(0)), Some(("Réparation", 20.0, Some(EN_TRAVAUX))));
        assert_eq!(barre(&chantier(0, 0)), Some(("Chantier", 0.0, Some(EN_TRAVAUX))));
    }

    #[test]
    fn un_ouvrage_avance_quand_rien_ne_l_arrete() {
        assert!(avance(&chantier(0, 0)) && avance(&chantier(51, 0)));
        assert!(avance(&chantier(BATIE, C_DEMONTAGE)), "un démontage aussi");
        assert!(!avance(&chantier(BATIE, 0)), "bâtie, intacte");
        for arret in [C_MATERIAUX, C_OCCUPEE, C_BATISSEURS] {
            assert!(!avance(&chantier(51, arret)));
        }
    }
}
