//! Production des usines et des raffineries (A-09), arrivages des ports d'outre-mer (G-03), en logique pure : ce
//! que fait chaque site d'après le serveur, ce qu'il pourrait faire d'après le catalogue, et ce qu'on en dit.
//!
//! Un site tenu travaille lot après lot : il prend ses matières aux dépôts de son emprise et y laisse ses
//! produits. Le serveur en juge ; l'ordre de produire ne s'adresse à aucune unité.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, IdRessource, Recette, TypeLieu};
use beta1_common::geo::Pos;
use beta1_common::lieux::Lieu;
use beta1_common::protocol::{Consigne, EtatProduction, ProductionVue, TICKS_PER_SECOND};

use crate::commandement::duree;
use crate::textes::Textes;

/// Un site : sa catégorie de lieux, son rang dans celle-ci.
pub type Cle = (u8, u32);

/// Ce que fait chaque site, d'après le serveur.
pub type Productions = BTreeMap<Cle, ProductionVue>;

/// Durée d'un jour (s).
const JOUR: f32 = 86_400.0;

/// Nom de ce que fait une recette : « Obus explosifs de 155 mm ».
pub fn nom(c: &Catalogue, t: &Textes, recette: u16) -> String {
    c.recettes().get(usize::from(recette)).map_or_else(String::new, |r| t.texte(&format!("recette-{}", r.id)))
}

/// Des quantités à la suite : « 2 000 kg d'acier, 400 kg d'explosifs ».
pub fn lots(l: &[(IdRessource, f32)], c: &Catalogue, t: &Textes) -> String {
    let mots: Vec<String> = l.iter().map(|&(r, q)| t.compte(c, r, q)).collect();
    mots.join(", ")
}

/// Ce que prend un lot, ce qu'il donne, et en combien de temps.
fn detail(r: &Recette, c: &Catalogue, t: &Textes) -> String {
    format!("{} donnent {} · {}", lots(&r.intrants, c, t), lots(&r.produits, c, t), duree(r.duree))
}

/// Part faite du lot en cours, dans [0, 1].
pub fn part(v: &ProductionVue) -> f32 {
    f32::from(v.avancement) / f32::from(u8::MAX)
}

/// Ce qui arrête un lot en cours, en deux mots ; `None` : il avance, ou le site n'est pas tenu.
pub fn arret(v: &ProductionVue) -> Option<&'static str> {
    match v.etat {
        EtatProduction::Manque(_) => Some("attend ses matières"),
        EtatProduction::SansCourant => Some("sans courant"),
        EtatProduction::Marche | EtatProduction::SansGarnison => None,
    }
}

/// Où en est un site : « Carburants : 45 % · 3 lots faits », « Carburants : arrêté à 45 %, pétrole brut à
/// livrer sur place ».
pub fn phrase(v: &ProductionVue, c: &Catalogue, t: &Textes) -> String {
    let pourcent = (part(v) * 100.0).floor();
    let etat = match v.etat {
        EtatProduction::Marche => format!("{pourcent} %"),
        EtatProduction::SansGarnison => "attend sa garnison".to_owned(),
        EtatProduction::SansCourant => format!("arrêté à {pourcent} %, sans courant"),
        EtatProduction::Manque(r) => {
            format!("arrêté à {pourcent} %, à livrer sur place : {}", t.nom_ressource(c, IdRessource(r)))
        }
    };
    let faits = match v.lots {
        0 => String::new(),
        1 => " · 1 lot fait".to_owned(),
        n => format!(" · {n} lots faits"),
    };
    format!("{} : {etat}{faits}", nom(c, t, v.recette))
}

/// Dans combien de temps arrive le prochain arrivage d'un port d'outre-mer : le premier est au début de la partie.
pub fn prochain_arrivage(genre: &TypeLieu, tick: u64) -> Option<String> {
    let periode = f64::from(genre.arrivages.as_ref()?.periode);
    let reste = (periode - (tick as f64 / f64::from(TICKS_PER_SECOND)) % periode) as f32;
    Some(format!("prochain arrivage dans {}", if reste < JOUR { duree(reste) } else { jours(reste) }))
}

/// Une durée d'un jour au moins : « 13 j 4 h ».
fn jours(s: f32) -> String {
    let heures = (s / 3_600.0).floor() as u32;
    format!("{} j {} h", heures / 24, heures % 24)
}

/// Une recette qu'un site sait faire.
#[derive(Debug, Clone, PartialEq)]
pub struct Choix {
    /// Son indice dans celles du catalogue.
    pub recette: u16,
    /// Ce qu'elle fait.
    pub nom: String,
    /// Ce qu'un lot prend, donne et dure.
    pub detail: String,
}

/// Un site tenu, tel que le panneau Logistique le montre.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub cle: Cle,
    pub pos: Pos,
    /// Son nom, et ce qu'il est : « KNDS France Tarbes · Usine de munitions ».
    pub nom: String,
    /// Ce qu'il fait, d'après le serveur.
    pub vue: Option<ProductionVue>,
    /// La même chose, en mots.
    pub etat: String,
    /// Ce qu'il sait faire, par ordre alphabétique.
    pub choix: Vec<Choix>,
}

impl Site {
    /// Le site `cle` qu'est le lieu `l`, de type `genre`.
    pub fn new(cle: Cle, l: &Lieu, genre: &TypeLieu, vue: Option<&ProductionVue>, c: &Catalogue, t: &Textes) -> Site {
        let choix = genre.recettes.iter().filter_map(|&k| {
            let r = c.recette(k)?;
            Some(Choix { recette: k.0, nom: nom(c, t, k.0), detail: detail(r, c, t) })
        });
        let mut choix: Vec<Choix> = choix.collect();
        choix.sort_by(|a, b| a.nom.cmp(&b.nom));
        let sorte = t.texte(&format!("lieu-{}", genre.id));
        Site {
            cle,
            pos: l.pos,
            nom: if l.nom.is_empty() { sorte } else { format!("{} · {sorte}", l.nom) },
            vue: vue.copied(),
            etat: vue.map_or_else(|| "Ne produit rien".to_owned(), |v| phrase(v, c, t)),
            choix,
        }
    }

    /// Elle ne fait pas encore tout ce qu'elle pourrait : le joueur a de quoi choisir.
    pub fn a_choisir(&self) -> bool {
        self.choix.iter().any(|x| self.vue.is_none_or(|v| v.recette != x.recette))
    }
}

/// L'ordre : le site `cle` fait `recette`, ou s'arrête.
pub fn ordre((categorie, rang): Cle, recette: Option<u16>) -> (Vec<u32>, Consigne) {
    (Vec::new(), Consigne::Produire { categorie, rang, recette })
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::catalogue::{Arrivages, IdRecette, TypeRessource};

    use super::*;
    use crate::commandement::tests::{BREST, contenu};
    use crate::garnisons::tests::{genre, lieu};

    /// Un catalogue dont une usine sait faire deux recettes, l'une des deux ressources avec l'autre.
    pub(crate) fn catalogue() -> Catalogue {
        let mut x = contenu();
        // Triées par identifiant, comme le catalogue les range.
        x.ressources.push(TypeRessource { id: "zinc".into(), ..x.ressources[0].clone() });
        let recette = |id: &str, de: u16, a: u16| Recette {
            id: id.into(),
            intrants: vec![(IdRessource(de), 60.0)],
            produits: vec![(IdRessource(a), 30.0)],
            duree: 3_600.0,
        };
        x.recettes = vec![recette("aller", 0, 1), recette("retour", 1, 0)];
        let usine = TypeLieu { recettes: vec![IdRecette(0), IdRecette(1)], ..genre("usine", "armement", &[], 10) };
        let arrivages = Some(Arrivages { periode: 14.0 * JOUR, stocks: vec![(IdRessource(0), 500.0)] });
        // Triés par identifiant, comme le catalogue les range.
        x.lieux = vec![TypeLieu { arrivages, ..genre("port", "ports", &[], 100) }, usine];
        Catalogue::new(x).unwrap()
    }

    fn vue(etat: EtatProduction, avancement: u8, lots: u32) -> ProductionVue {
        ProductionVue { categorie: 11, rang: 0, recette: 0, etat, avancement, lots }
    }

    #[test]
    fn un_site_dit_ou_il_en_est() {
        let (c, t) = (catalogue(), Textes::default());
        assert_eq!(phrase(&vue(EtatProduction::Marche, 128, 0), &c, &t), "recette-aller : 50 %");
        let brut = t.nom_ressource(&c, IdRessource(0));
        assert_eq!(
            phrase(&vue(EtatProduction::Manque(0), 51, 3), &c, &t),
            format!("recette-aller : arrêté à 20 %, à livrer sur place : {brut} · 3 lots faits")
        );
        assert_eq!(arret(&vue(EtatProduction::SansCourant, 0, 0)), Some("sans courant"));
        assert_eq!(arret(&vue(EtatProduction::Marche, 9, 0)), None);
    }

    #[test]
    fn un_site_dit_ce_qu_il_sait_faire() {
        let (c, t) = (catalogue(), Textes::default());
        let l = lieu("armement", BREST, "Tarbes");
        let genre = c.lieux().iter().find(|x| x.id == "usine").unwrap();
        let s = Site::new((11, 0), &l, genre, None, &c, &t);
        assert_eq!((s.nom.as_str(), s.etat.as_str()), ("Tarbes · lieu-usine", "Ne produit rien"));
        let noms: Vec<&str> = s.choix.iter().map(|x| x.nom.as_str()).collect();
        assert_eq!(noms, ["recette-aller", "recette-retour"]);
        let (brut, fini) = (t.compte(&c, IdRessource(0), 60.0), t.compte(&c, IdRessource(1), 30.0));
        assert_eq!(s.choix[0].detail, format!("{brut} donnent {fini} · ≈ 1 h 00"));
        assert!(s.a_choisir());
        // Une seule recette, déjà en cours : rien à choisir.
        let seule = TypeLieu { recettes: vec![IdRecette(0)], ..genre.clone() };
        let v = vue(EtatProduction::Marche, 0, 0);
        assert!(!Site::new((11, 0), &l, &seule, Some(&v), &c, &t).a_choisir());
    }

    #[test]
    fn un_port_dit_quand_vient_le_prochain_arrivage() {
        let c = catalogue();
        let port = c.lieux().iter().find(|x| x.id == "port").unwrap();
        let apres = |heures: u64| prochain_arrivage(port, heures * 3_600 * u64::from(TICKS_PER_SECOND)).unwrap();
        assert_eq!(apres(20), "prochain arrivage dans 13 j 4 h");
        assert_eq!(apres(14 * 24 - 5), "prochain arrivage dans ≈ 5 h 00");
        assert_eq!(apres(14 * 24 + 20), "prochain arrivage dans 13 j 4 h", "de nouveau");
        assert_eq!(prochain_arrivage(&genre("port", "ports", &[], 100), 0), None);
    }

    #[test]
    fn l_ordre_ne_va_a_aucune_unite() {
        let (unites, consigne) = ordre((11, 4), None);
        assert_eq!(consigne, Consigne::Produire { categorie: 11, rang: 4, recette: None });
        assert!(unites.is_empty() && crate::state::ordre(unites, consigne).is_some());
    }
}
